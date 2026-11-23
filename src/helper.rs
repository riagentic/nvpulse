//! The root side: `gpu-pulse --apply <uuid> <op>…`, started by the app
//! through `pkexec`. It trusts nothing it is given: it parses the words,
//! finds the GPU by UUID, checks every op against what that GPU reports
//! and applies them through NVML. One line per op on stdout; exit 1 if any
//! failed.
use crate::tune::{Op, parse_args};

/// The effective uid in a `/proc/<pid>/status` (`Uid: real effective saved fs`).
fn euid(status: &str) -> Option<u32> {
    status.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().nth(1)?.parse().ok()
}

/// The process runs as root.
pub fn is_root() -> bool {
    euid(&std::fs::read_to_string("/proc/self/status").unwrap_or_default()) == Some(0)
}

/// Run as the helper; the process's exit code.
pub fn main(args: &[String]) -> i32 {
    let (uuid, ops) = match parse_args(args) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("gpu-pulse --apply: {e}");
            return 2;
        }
    };
    if !is_root() {
        eprintln!("gpu-pulse --apply: needs root (run it through pkexec or sudo)");
        return 2;
    }
    match apply(&uuid, &ops) {
        Ok(lines) => {
            let failed = lines.iter().any(|l| l.starts_with("failed"));
            lines.iter().for_each(|l| println!("{l}"));
            i32::from(failed)
        }
        Err(e) => {
            eprintln!("gpu-pulse --apply: {e}");
            1
        }
    }
}

/// Apply `ops` to GPU `uuid`: each checked, then set; one line each.
fn apply(uuid: &str, ops: &[Op]) -> Result<Vec<String>, String> {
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
        assert_eq!(main(&["not-a-uuid".into(), "reset-gpu".into()]), 2);
        assert_eq!(main(&["GPU-1".into(), "chmod=777".into()]), 2);
    }

    #[test]
    fn root_is_the_effective_uid() {
        assert_eq!(euid("Name:\tx\nUid:\t1000\t0\t0\t0\n"), Some(0), "setuid: effective root");
        assert_eq!(euid("Uid:\t0\t1000\t1000\t1000\n"), Some(1000));
        assert_eq!(euid("Name:\tx\n"), None);
    }
}
