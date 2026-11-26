//! Changing a GPU's settings. Each change is a checked `Op`; the app hands
//! a list of them, as `key=value` words, to its own binary run as root
//! (`nvpulse --apply <uuid> <op>…` through `pkexec`), which checks them
//! again against the GPU and applies them through NVML (`helper`). One path
//! for every setting: X11 or Wayland, no Coolbits, no other tool.
use crate::model::Info;

/// The first argument that makes the binary the root helper: apply now.
pub const FLAG: &str = "--apply";
/// Save GPU `<uuid>`'s boot settings (`--boot-set <uuid> <op>…`) or remove them (`--boot-clear <uuid>`).
pub const BOOT_SET: &str = "--boot-set";
pub const BOOT_CLEAR: &str = "--boot-clear";
/// Run by the boot unit: apply the saved settings.
pub const BOOT: &str = "--boot";
/// Every first argument the helper answers.
pub const FLAGS: [&str; 4] = [FLAG, BOOT_SET, BOOT_CLEAR, BOOT];

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Persistence(bool),
    /// Watts.
    PowerLimit(u32),
    /// MHz, min..=max.
    LockGpu(u32, u32),
    ResetGpu,
    LockMem(u32, u32),
    ResetMem,
    /// 0 default, 2 prohibited, 3 exclusive process.
    ComputeMode(u32),
    /// Percent, all fans; `None` gives the fans back to the driver.
    Fan(Option<u32>),
    /// MHz offsets: graphics, memory.
    Offsets(i32, i32),
    /// Per-app accounting (kept while the driver stays loaded).
    Accounting(bool),
    /// Forget the accounted apps.
    ClearJobs,
}

pub fn compute_mode_name(m: u32) -> &'static str {
    match m {
        0 => "Default",
        2 => "Prohibited",
        3 => "Exclusive process",
        _ => "Unknown",
    }
}

fn pair<T: std::str::FromStr>(v: &str) -> Option<(T, T)> {
    let (a, b) = v.split_once(',')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

impl Op {
    /// What it does, for the change log.
    pub fn label(&self) -> String {
        match self {
            Op::Persistence(on) => format!("Persistence mode {}", if *on { "on" } else { "off" }),
            Op::PowerLimit(w) => format!("Power limit {w} W"),
            Op::LockGpu(a, b) => format!("GPU clocks locked {a}–{b} MHz"),
            Op::ResetGpu => "GPU clocks unlocked".into(),
            Op::LockMem(a, b) => format!("Memory clocks locked {a}–{b} MHz"),
            Op::ResetMem => "Memory clocks unlocked".into(),
            Op::ComputeMode(m) => format!("Compute mode {}", compute_mode_name(*m)),
            Op::Fan(Some(p)) => format!("Fans fixed at {p}%"),
            Op::Fan(None) => "Fans back to automatic".into(),
            Op::Offsets(g, m) => format!("Clock offsets: graphics {g:+} MHz, memory {m:+} MHz"),
            Op::Accounting(on) => format!("Accounting mode {}", if *on { "on" } else { "off" }),
            Op::ClearJobs => "Accounted apps cleared".into(),
        }
    }

    /// The word the helper takes for it.
    pub fn arg(&self) -> String {
        match self {
            Op::Persistence(on) => format!("persistence={}", u8::from(*on)),
            Op::PowerLimit(w) => format!("power-limit={w}"),
            Op::LockGpu(a, b) => format!("lock-gpu={a},{b}"),
            Op::ResetGpu => "reset-gpu".into(),
            Op::LockMem(a, b) => format!("lock-mem={a},{b}"),
            Op::ResetMem => "reset-mem".into(),
            Op::ComputeMode(m) => format!("compute-mode={m}"),
            Op::Fan(Some(p)) => format!("fan={p}"),
            Op::Fan(None) => "fan=auto".into(),
            Op::Offsets(g, m) => format!("offsets={g},{m}"),
            Op::Accounting(on) => format!("accounting={}", u8::from(*on)),
            Op::ClearJobs => "clear-jobs".into(),
        }
    }

    /// The op a word names; anything else is refused, saying which.
    pub fn parse(word: &str) -> Result<Op, String> {
        let (k, v) = word.split_once('=').unwrap_or((word, ""));
        let op = match (k, v) {
            ("persistence", "1") => Some(Op::Persistence(true)),
            ("persistence", "0") => Some(Op::Persistence(false)),
            ("power-limit", w) => w.parse().ok().map(Op::PowerLimit),
            ("lock-gpu", v) => pair(v).map(|(a, b)| Op::LockGpu(a, b)),
            ("reset-gpu", "") => Some(Op::ResetGpu),
            ("lock-mem", v) => pair(v).map(|(a, b)| Op::LockMem(a, b)),
            ("reset-mem", "") => Some(Op::ResetMem),
            ("compute-mode", m) => m.parse().ok().map(Op::ComputeMode),
            ("fan", "auto") => Some(Op::Fan(None)),
            ("fan", p) => p.parse().ok().map(|p| Op::Fan(Some(p))),
            ("offsets", v) => pair(v).map(|(g, m)| Op::Offsets(g, m)),
            ("accounting", "1") => Some(Op::Accounting(true)),
            ("accounting", "0") => Some(Op::Accounting(false)),
            ("clear-jobs", "") => Some(Op::ClearJobs),
            _ => None,
        };
        op.ok_or_else(|| format!("not a setting: {word:?}"))
    }

    /// Refuses a value the GPU can't take, saying why.
    /// A range the GPU doesn't report refuses the value: the driver is never the only guard.
    pub fn check(&self, gpu: &Info) -> Result<(), String> {
        fn within<T: PartialOrd + std::fmt::Display>(v: T, range: Option<(T, T)>, what: &str) -> Result<(), String> {
            match range {
                None => Err(format!("this GPU doesn't report its {what} range")),
                Some((lo, hi)) if v < lo || v > hi => Err(format!("{what} must be {lo}–{hi}")),
                _ => Ok(()),
            }
        }
        match *self {
            Op::PowerLimit(w) => within(w, watt_range(gpu), "power limit (W)"),
            Op::LockGpu(a, b) | Op::LockMem(a, b) if a > b => Err("the lowest clock is above the highest".into()),
            Op::LockGpu(_, b) => within(b, gpu.max_clk[0].map(|m| (0, m)), "GPU clock (MHz)"),
            Op::LockMem(_, b) => within(b, gpu.max_clk[2].map(|m| (0, m)), "memory clock (MHz)"),
            Op::ComputeMode(m) if ![0, 2, 3].contains(&m) => Err(format!("no compute mode {m}")),
            Op::Fan(Some(_)) if gpu.fans == 0 => Err("this GPU has no fan to set".into()),
            Op::Fan(Some(p)) => within(p, gpu.fan_range, "fan speed (%)"),
            Op::Offsets(g, m) => {
                within(g, gpu.offset_range[0], "graphics offset (MHz)")?;
                within(m, gpu.offset_range[1], "memory offset (MHz)")
            }
            _ => Ok(()),
        }
    }
}

/// The whole watts the GPU's power limit may be set to: its milliwatt range, rounded inward.
pub fn watt_range(gpu: &Info) -> Option<(u32, u32)> {
    gpu.power_min.zip(gpu.power_max).map(|(lo, hi)| (lo.div_ceil(1000), hi / 1000)).filter(|(lo, hi)| lo <= hi)
}

/// Ready-made sets for `gpu`: name, what it does, its ops.
pub fn presets(gpu: &Info) -> Vec<(&'static str, &'static str, Vec<Op>)> {
    let Some((lo, hi)) = watt_range(gpu) else { return vec![] };
    let fans = if gpu.fans > 0 { vec![Op::Fan(None)] } else { vec![] };
    let offsets = if gpu.offset_range.iter().all(Option::is_some) { vec![Op::Offsets(0, 0)] } else { vec![] };
    let mut out = vec![];
    if let Some(d) = gpu.power_default.map(|mw| ((mw + 500) / 1000).clamp(lo, hi)) {
        let stock = [vec![Op::PowerLimit(d), Op::ResetGpu, Op::ResetMem], offsets, fans.clone()].concat();
        out.push(("Stock", "the factory power limit, clocks free, no offsets, automatic fans", stock));
        let quiet = (d * 7 / 10).max(lo);
        out.push(("Quiet", "70 % power: cooler and quieter, a little slower", [vec![Op::PowerLimit(quiet)], fans].concat()));
    }
    out.push(("Max", "the highest power limit, driver kept loaded", vec![Op::PowerLimit(hi), Op::Persistence(true)]));
    out
}

/// GPU settings as they are now, as ops (clock locks NVML can't read back).
pub fn current(s: &crate::model::Sample, gpu: &Info) -> Vec<Op> {
    let mut out = vec![];
    // Rounded into the range `check` allows: saved as it is now, it applies again.
    let into = |v: u32, r: Option<(u32, u32)>| r.map_or(v, |(lo, hi)| v.clamp(lo, hi));
    if let Some(l) = s.power_limit {
        out.push(Op::PowerLimit(into((l + 500) / 1000, watt_range(gpu))));
    }
    if let Some(p) = s.persistence {
        out.push(Op::Persistence(p));
    }
    if let Some(m) = s.compute_mode.and_then(|n| [0, 2, 3].into_iter().find(|m| compute_mode_name(*m) == n)) {
        out.push(Op::ComputeMode(m));
    }
    if let [Some(g), Some(m)] = s.offset {
        out.push(Op::Offsets(g, m));
    }
    match (gpu.fans > 0, s.fan_manual.iter().any(|m| *m), s.fan_avg()) {
        (false, ..) | (true, true, None) => {}
        (true, false, _) => out.push(Op::Fan(None)),
        (true, true, Some(p)) => out.push(Op::Fan(Some(into(p, gpu.fan_range)))),
    }
    // A setting whose range the GPU doesn't report would be refused when applied.
    out.retain(|op| op.check(gpu).is_ok());
    out
}

/// The helper's arguments for `ops` on GPU `uuid`.
pub fn argv(uuid: &str, ops: &[Op]) -> Vec<String> {
    [FLAG.to_string(), uuid.to_string()].into_iter().chain(ops.iter().map(Op::arg)).collect()
}

/// The command as a person would type it.
pub fn shell_line(uuid: &str, ops: &[Op]) -> String {
    format!("sudo nvpulse {}", argv(uuid, ops).join(" "))
}

/// The helper's words for `args` (after `FLAG`): the GPU and its ops.
pub fn parse_args(args: &[String]) -> Result<(String, Vec<Op>), String> {
    let (uuid, words) = args.split_first().ok_or("which GPU? give its UUID")?;
    if !uuid.starts_with("GPU-") || !uuid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("not a GPU UUID: {uuid:?}"));
    }
    if words.is_empty() {
        return Err("nothing to apply".into());
    }
    let ops = words.iter().map(|w| Op::parse(w)).collect::<Result<Vec<_>, _>>()?;
    Ok((uuid.clone(), ops))
}

/// The program to start the helper with: the AppImage file when running
/// from one (root can't enter its user-mounted image), else this binary.
/// `APPIMAGE` alone isn't proof: an app started from another AppImage inherits it.
#[cfg(not(target_arch = "wasm32"))]
fn helper_exe() -> Result<std::path::PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| format!("can't find this program: {e}"))?;
    match (std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR")) {
        (Some(img), Some(dir)) if me.starts_with(&dir) => Ok(img.into()),
        _ => Ok(me),
    }
}

/// Apply `ops` to GPU `uuid` now: as root through `pkexec` (the desktop
/// asks for the password), directly when already root. The helper's words.
#[cfg(not(target_arch = "wasm32"))]
pub fn run(uuid: &str, ops: &[Op]) -> Result<String, String> {
    run_helper(argv(uuid, ops))
}

/// Save `ops` as GPU `uuid`'s boot settings (none: remove them), as root.
#[cfg(not(target_arch = "wasm32"))]
pub fn boot_set(uuid: &str, ops: &[Op]) -> Result<String, String> {
    let flag = if ops.is_empty() { BOOT_CLEAR } else { BOOT_SET };
    run_helper([flag.to_string(), uuid.to_string()].into_iter().chain(ops.iter().map(Op::arg)).collect())
}

#[cfg(not(target_arch = "wasm32"))]
fn run_helper(args: Vec<String>) -> Result<String, String> {
    if aio::paths::in_sandbox() {
        return Err("a test changes no GPU".into());
    }
    let exe = helper_exe()?;
    let mut cmd = if crate::helper::is_root() {
        std::process::Command::new(&exe)
    } else {
        let mut c = std::process::Command::new("pkexec");
        c.arg(&exe);
        c
    };
    let out = cmd.args(args).output().map_err(|e| format!("pkexec: {e}"))?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    let (said, err) = (text(&out.stdout), text(&out.stderr));
    match out.status.code() {
        Some(0) => Ok(said),
        // pkexec: 126 the dialog was dismissed, 127 not authorized (or no such program: then it says so).
        Some(126) => Err("Authorization was cancelled.".into()),
        Some(127) if err.is_empty() || err.contains("Not authorized") => Err("Not authorized to change GPU settings.".into()),
        _ => Err([err, said].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")),
    }
}

/// Ask process `pid` to end (SIGTERM), as the person running the app; only
/// while its command line is still `cmd` (a pid reused since is left alone).
#[cfg(not(target_arch = "wasm32"))]
pub fn terminate(pid: u32, cmd: &str) -> Result<(), String> {
    let now = std::fs::read(format!("/proc/{pid}/cmdline")).map(|c| crate::model::cmdline(&c)).unwrap_or_default();
    if now != cmd {
        return Err("it already ended".into());
    }
    let out = std::process::Command::new("kill").args(["-TERM", &pid.to_string()]).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu() -> Info {
        Info {
            power_min: Some(80_000),
            power_max: Some(145_000),
            max_clk: [Some(2617), None, Some(14001), None],
            fans: 1,
            fan_range: Some((30, 100)),
            offset_range: [Some((-500, 1000)), Some((-1000, 3000))],
            ..Default::default()
        }
    }

    #[test]
    fn values_outside_the_gpus_range_are_refused() {
        let g = gpu();
        assert!(Op::PowerLimit(120).check(&g).is_ok());
        assert_eq!(Op::PowerLimit(200).check(&g).unwrap_err(), "power limit (W) must be 80–145");
        assert!(Op::LockGpu(2000, 1000).check(&g).is_err(), "min above max");
        assert!(Op::LockGpu(210, 3000).check(&g).is_err(), "above the GPU's top clock");
        assert!(Op::LockGpu(210, 2617).check(&g).is_ok());
        assert!(Op::LockMem(405, 20000).check(&g).is_err());
        assert!(Op::ComputeMode(1).check(&g).is_err(), "mode 1 is gone from the driver");
        assert!(Op::Fan(Some(10)).check(&g).is_err(), "below the fan's minimum");
        assert!(Op::Fan(Some(50)).check(&Info { fans: 0, ..g.clone() }).is_err(), "no fan");
        assert!(Op::Fan(None).check(&g).is_ok());
        assert!(Op::Offsets(200, 1000).check(&g).is_ok());
        assert_eq!(Op::Offsets(1500, 0).check(&g).unwrap_err(), "graphics offset (MHz) must be -500–1000");
        assert!(Op::Offsets(0, -2000).check(&g).is_err());
        let unknown = Info { fans: 1, ..Default::default() };
        for op in [Op::PowerLimit(4_295_047), Op::LockGpu(0, 99_999), Op::LockMem(0, 99_999), Op::Offsets(900, 0), Op::Fan(Some(0))] {
            assert!(op.check(&unknown).is_err(), "no range known: refused, {op:?}");
        }
        let odd = Info { power_min: Some(80_500), power_max: Some(145_900), ..g };
        assert_eq!(watt_range(&odd), Some((81, 145)), "rounded inward: 80 W is below the real minimum");
        assert!(Op::PowerLimit(80).check(&odd).is_err());
    }

    #[test]
    fn presets_and_the_current_state_stay_inside_the_gpus_limits() {
        let g = Info { power_default: Some(145_000), ..gpu() };
        let p = presets(&g);
        let names: Vec<_> = p.iter().map(|x| x.0).collect();
        assert_eq!(names, ["Stock", "Quiet", "Max"]);
        assert!(p.iter().all(|(_, _, ops)| ops.iter().all(|o| o.check(&g).is_ok())), "every preset is valid");
        assert_eq!(p[1].2[0], Op::PowerLimit(101), "70 % of 145 W");
        assert!(presets(&Info::default()).is_empty(), "no limits known: nothing to offer");
        let s = crate::model::Sample {
            power_limit: Some(120_000),
            persistence: Some(true),
            compute_mode: Some("Exclusive process"),
            offset: [Some(100), Some(-50)],
            fan_pct: vec![60],
            fan_manual: vec![true],
            ..Default::default()
        };
        assert_eq!(current(&s, &g), [Op::PowerLimit(120), Op::Persistence(true), Op::ComputeMode(3), Op::Offsets(100, -50), Op::Fan(Some(60))]);
        let blind = Info { power_min: None, fan_range: None, offset_range: [None, Some((-1000, 3000))], ..g.clone() };
        assert_eq!(current(&s, &blind), [Op::Persistence(true), Op::ComputeMode(3)], "no reported range: left out");
        let odd = Info { power_min: Some(80_500), ..g };
        let low = crate::model::Sample { power_limit: Some(80_500), fan_pct: vec![20], ..s };
        let now = current(&low, &odd);
        assert_eq!((&now[0], &now[4]), (&Op::PowerLimit(81), &Op::Fan(Some(30))), "at the minimums: rounded into the range");
        assert!(now.iter().all(|o| o.check(&odd).is_ok()), "saved as it is, it applies again");
    }

    #[test]
    fn every_op_round_trips_through_its_word() {
        let all = [
            Op::Persistence(true),
            Op::Persistence(false),
            Op::PowerLimit(120),
            Op::LockGpu(210, 2000),
            Op::ResetGpu,
            Op::LockMem(405, 14001),
            Op::ResetMem,
            Op::ComputeMode(3),
            Op::Fan(Some(60)),
            Op::Fan(None),
            Op::Offsets(-100, 500),
            Op::Accounting(true),
            Op::Accounting(false),
            Op::ClearJobs,
        ];
        for op in all {
            assert_eq!(Op::parse(&op.arg()), Ok(op.clone()), "{}", op.arg());
        }
    }

    #[test]
    fn the_helper_takes_only_a_uuid_and_known_words() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (uuid, ops) = parse_args(&a(&["GPU-2dc7-ab", "power-limit=120", "fan=auto"])).unwrap();
        assert_eq!((uuid.as_str(), ops), ("GPU-2dc7-ab", vec![Op::PowerLimit(120), Op::Fan(None)]));
        for bad in [
            &["GPU-1"][..],
            &["0", "reset-gpu"],
            &["GPU-1;rm", "reset-gpu"],
            &["GPU-1", "power-limit=abc"],
            &["GPU-1", "power-limit=-5"],
            &["GPU-1", "persistence=yes"],
            &["GPU-1", "reset-gpu=1"],
            &["GPU-1", "/bin/sh"],
        ] {
            assert!(parse_args(&a(bad)).is_err(), "{bad:?}");
        }
        assert!(parse_args(&[]).is_err());
        assert_eq!(shell_line("GPU-1", &[Op::PowerLimit(120)]), "sudo nvpulse --apply GPU-1 power-limit=120");
    }
}
