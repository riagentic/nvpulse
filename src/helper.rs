//! The root side: `gpu-pulse --apply <uuid> <op>…`, started by the app
//! through `pkexec`. It trusts nothing it is given: it parses the words,
//! finds the GPU by UUID, checks every op against what that GPU reports
//! and applies them through NVML. One line per op on stdout; exit 1 if any
//! failed.
use crate::tune::{BOOT, BOOT_CLEAR, BOOT_SET, FLAG, Op, parse_args};

/// The effective uid in a `/proc/<pid>/status` (`Uid: real effective saved fs`).
fn euid(status: &str) -> Option<u32> {
    status.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().nth(1)?.parse().ok()
}

/// The process runs as root.
pub fn is_root() -> bool {
    euid(&std::fs::read_to_string("/proc/self/status").unwrap_or_default()) == Some(0)
}

/// Run as the helper (`args[0]` one of `tune::FLAGS`); the exit code.
pub fn main(args: &[String]) -> i32 {
    let (flag, rest) = args.split_first().map_or(("", &[][..]), |(f, r)| (f.as_str(), r));
    let parsed = match flag {
        BOOT if rest.is_empty() => Ok(None),
        BOOT_CLEAR => match rest {
            [uuid] => parse_args(&[uuid.clone(), "reset-gpu".into()]).map(|(u, _)| Some((u, vec![]))),
            _ => Err("--boot-clear takes one GPU UUID".into()),
        },
        FLAG | BOOT_SET => parse_args(rest).map(Some),
        _ => Err(format!("unknown use: {args:?}")),
    };
    let target = match parsed {
        Ok(v) => v,
        Err(e) => {
            eprintln!("gpu-pulse {flag}: {e}");
            return 2;
        }
    };
    if !is_root() {
        eprintln!("gpu-pulse {flag}: needs root (run it through pkexec or sudo)");
        return 2;
    }
    let done = match (flag, target) {
        (FLAG, Some((uuid, ops))) => apply(&uuid, &ops, true),
        (BOOT_SET | BOOT_CLEAR, Some((uuid, ops))) => boot_set(&uuid, &ops),
        _ => run_boot(),
    };
    match done {
        Ok(lines) => {
            lines.iter().for_each(|l| println!("{l}"));
            i32::from(lines.iter().any(|l| l.starts_with("failed")))
        }
        Err(e) => {
            eprintln!("gpu-pulse {flag}: {e}");
            1
        }
    }
}

/// Save GPU `uuid`'s boot settings (checked against the GPU first), and
/// the copy of this binary and the unit that apply them; none left: remove all.
fn boot_set(uuid: &str, ops: &[Op]) -> Result<Vec<String>, String> {
    use crate::boot::*;
    use std::fs;
    let e = |what: &'static str| move |err: std::io::Error| format!("{what}: {err}");
    if !ops.is_empty() {
        let checked = apply(uuid, ops, false)?;
        if let Some(bad) = checked.iter().find(|l| l.starts_with("failed")) {
            return Err(bad.clone());
        }
    }
    let conf = set(&fs::read_to_string(CONF).unwrap_or_default(), uuid, ops);
    let systemctl = |args: &[&str]| std::process::Command::new("systemctl").args(args).status().is_ok_and(|s| s.success());
    if entries(&conf).is_empty() {
        _ = systemctl(&["disable", UNIT_NAME]);
        for f in [CONF, UNIT, BIN, MARK, SKIPPED] {
            _ = fs::remove_file(f);
        }
        _ = systemctl(&["daemon-reload"]);
        return Ok(vec!["ok: nothing is applied at boot any more".into()]);
    }
    for dir in [BIN, CONF, MARK].map(|p| std::path::Path::new(p).parent().unwrap_or(std::path::Path::new("/"))) {
        fs::create_dir_all(dir).map_err(e("make the folder"))?;
    }
    // The binary: copied beside, then renamed over, so a running boot never sees half of it.
    let me = std::env::current_exe().map_err(e("find this program"))?;
    let part = format!("{BIN}.new");
    fs::copy(&me, &part).map_err(e("copy the program"))?;
    fs::set_permissions(&part, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(e("set the copy's mode"))?;
    fs::rename(&part, BIN).map_err(e("place the program"))?;
    fs::write(CONF, conf).map_err(e("write the settings"))?;
    fs::write(UNIT, unit()).map_err(e("write the unit"))?;
    _ = fs::remove_file(SKIPPED);
    _ = fs::remove_file(MARK);
    if !(systemctl(&["daemon-reload"]) && systemctl(&["enable", UNIT_NAME])) {
        return Err("systemctl could not enable the boot unit".into());
    }
    Ok(vec![format!("ok: saved for boot: {}", ops.iter().map(Op::label).collect::<Vec<_>>().join(", "))])
}

/// At boot: apply every saved line, unless the last boot crashed after doing so.
fn run_boot() -> Result<Vec<String>, String> {
    use crate::boot::*;
    use std::fs;
    match decide(std::path::Path::new(MARK).exists(), std::path::Path::new(SKIPPED).exists()) {
        Boot::StillSkipped => return Ok(vec!["skipped: boot settings are paused since a crash; save them again to resume".into()]),
        Boot::Skip => {
            _ = fs::write(SKIPPED, "");
            _ = fs::remove_file(MARK);
            return Ok(vec!["skipped: the last boot did not finish applying; boot settings are paused".into()]);
        }
        Boot::Apply => {}
    }
    fs::write(MARK, "").map_err(|err| format!("mark: {err}"))?;
    let mut out = vec![];
    for (uuid, ops) in entries(&fs::read_to_string(CONF).unwrap_or_default()) {
        match apply(&uuid, &ops, true) {
            Ok(lines) => out.extend(lines),
            Err(err) => out.push(format!("failed: {uuid}: {err}")),
        }
    }
    out.iter().for_each(|l| println!("{l}"));
    std::thread::sleep(SETTLE);
    _ = fs::remove_file(MARK);
    Ok(vec![])
}

/// Check `ops` against GPU `uuid`, and set them when `set`; one line each.
fn apply(uuid: &str, ops: &[Op], set: bool) -> Result<Vec<String>, String> {
    use nvml_wrapper::Nvml;
    use nvml_wrapper::enum_wrappers::device::ComputeMode;
    use nvml_wrapper::enums::device::GpuLockedClocksSetting;
    let nvml = Nvml::builder()
        .lib_path(std::ffi::OsStr::new("libnvidia-ml.so.1"))
        .init()
        .or_else(|_| Nvml::init())
        .map_err(|e| format!("NVML: {e}"))?;
    let mut d = nvml.device_by_uuid(uuid).map_err(|e| format!("no GPU {uuid}: {e}"))?;
    let index = d.index().unwrap_or(0);
    let gpu = crate::probe::nv::info(&nvml, index, &d);
    let mut out = Vec::with_capacity(ops.len());
    for op in ops {
        let done = op.check(&gpu).and_then(|()| {
            if !set {
                return Ok(());
            }
            let r = match *op {
                Op::Persistence(on) => d.set_persistent(on),
                Op::PowerLimit(w) => d.set_power_management_limit(w * 1000),
                Op::LockGpu(a, b) => {
                    d.set_gpu_locked_clocks(GpuLockedClocksSetting::Numeric { min_clock_mhz: a, max_clock_mhz: b })
                }
                Op::ResetGpu => d.reset_gpu_locked_clocks(),
                Op::LockMem(a, b) => d.set_mem_locked_clocks(a, b),
                Op::ResetMem => d.reset_mem_locked_clocks(),
                Op::ComputeMode(m) => d.set_compute_mode(match m {
                    2 => ComputeMode::Prohibited,
                    3 => ComputeMode::ExclusiveProcess,
                    _ => ComputeMode::Default,
                }),
                Op::Fan(p) => (0..gpu.fans).try_for_each(|f| match p {
                    Some(p) => d.set_fan_speed(f, p),
                    None => d.set_default_fan_speed(f),
                }),
                Op::Offsets(g, m) => d.set_gpc_clock_vf_offset(g).and_then(|()| d.set_mem_clock_vf_offset(m)),
                Op::Accounting(on) => d.set_accounting(on),
                Op::ClearJobs => d.clear_accounting_pids(),
            };
            r.map_err(|e| e.to_string())
        });
        out.push(match done {
            Ok(()) => format!("ok: {}", op.label()),
            Err(e) => format!("failed: {}: {e}", op.label()),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_bad_words_before_anything_else() {
        let run = |a: &[&str]| main(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(run(&["--apply", "not-a-uuid", "reset-gpu"]), 2);
        assert_eq!(run(&["--apply", "GPU-1", "chmod=777"]), 2);
        assert_eq!(run(&["--boot", "extra"]), 2);
        assert_eq!(run(&["--boot-clear"]), 2);
        assert_eq!(run(&["--boot-clear", "GPU-1", "x"]), 2);
        assert_eq!(run(&["--wipe"]), 2);
    }

    #[test]
    fn root_is_the_effective_uid() {
        assert_eq!(euid("Name:\tx\nUid:\t1000\t0\t0\t0\n"), Some(0), "setuid: effective root");
        assert_eq!(euid("Uid:\t0\t1000\t1000\t1000\n"), Some(1000));
        assert_eq!(euid("Name:\tx\n"), None);
    }
}
