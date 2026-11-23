//! Changing a GPU's settings: each change is a checked `Op`, turned into
//! the one command that does it. Driver settings need root, so they run
//! through `pkexec` (the desktop asks for the password); fan and offset
//! settings go through `nvidia-settings` on X11 and need Coolbits.
use crate::model::Info;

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
    /// MHz offsets: graphics, memory transfer rate.
    Offsets(i32, i32),
}

/// Who runs a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum As {
    Root,
    User,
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
        }
    }

    /// Refuses a value the GPU can't take, saying why.
    pub fn check(&self, gpu: &Info) -> Result<(), String> {
        let within = |v: u32, lo: Option<u32>, hi: Option<u32>, what: &str| match (lo, hi) {
            (Some(lo), Some(hi)) if v < lo || v > hi => Err(format!("{what} must be {lo}–{hi}")),
            _ => Ok(()),
        };
        match *self {
            Op::PowerLimit(w) => within(w * 1000, gpu.power_min, gpu.power_max, "power limit (mW)"),
            Op::LockGpu(a, b) | Op::LockMem(a, b) if a > b => Err("the lowest clock is above the highest".into()),
            Op::LockGpu(_, b) => within(b, Some(0), gpu.max_clk[0], "GPU clock (MHz)"),
            Op::LockMem(_, b) => within(b, Some(0), gpu.max_clk[2], "memory clock (MHz)"),
            Op::ComputeMode(m) if ![0, 2, 3].contains(&m) => Err(format!("no compute mode {m}")),
            Op::Fan(Some(p)) => within(p, gpu.fan_range.map(|r| r.0).or(Some(0)), gpu.fan_range.map(|r| r.1).or(Some(100)), "fan speed (%)"),
            Op::Offsets(g, m) if !(-1000..=1500).contains(&g) || !(-2000..=3000).contains(&m) => {
                Err("offsets out of range: graphics −1000…+1500, memory −2000…+3000 MHz".into())
            }
            _ => Ok(()),
        }
    }

    /// The program and its arguments for GPU `gpu` (whose fans are
    /// nvidia-settings' `fans`: numbered across all GPUs), and who must run it.
    pub fn command(&self, gpu: u32, fans: std::ops::Range<u32>) -> (As, Vec<String>) {
        let smi = |args: &[String]| {
            let mut v = vec!["nvidia-smi".to_string(), "-i".into(), gpu.to_string()];
            v.extend_from_slice(args);
            (As::Root, v)
        };
        let s = |x: &str| x.to_string();
        let settings = |attrs: Vec<String>| {
            let mut v = vec![s("nvidia-settings")];
            for a in attrs {
                v.push(s("-a"));
                v.push(a);
            }
            (As::User, v)
        };
        match *self {
            Op::Persistence(on) => smi(&[s("-pm"), s(if on { "1" } else { "0" })]),
            Op::PowerLimit(w) => smi(&[s("-pl"), w.to_string()]),
            Op::LockGpu(a, b) => smi(&[s("-lgc"), format!("{a},{b}")]),
            Op::ResetGpu => smi(&[s("-rgc")]),
            Op::LockMem(a, b) => smi(&[s("-lmc"), format!("{a},{b}")]),
            Op::ResetMem => smi(&[s("-rmc")]),
            Op::ComputeMode(m) => smi(&[s("-c"), m.to_string()]),
            Op::Fan(Some(p)) => settings(
                std::iter::once(format!("[gpu:{gpu}]/GPUFanControlState=1"))
                    .chain(fans.map(|f| format!("[fan:{f}]/GPUTargetFanSpeed={p}")))
                    .collect(),
            ),
            Op::Fan(None) => settings(vec![format!("[gpu:{gpu}]/GPUFanControlState=0")]),
            Op::Offsets(g, m) => settings(vec![
                format!("[gpu:{gpu}]/GPUGraphicsClockOffsetAllPerformanceLevels={g}"),
                format!("[gpu:{gpu}]/GPUMemoryTransferRateOffsetAllPerformanceLevels={m}"),
            ]),
        }
    }
}

pub fn compute_mode_name(m: u32) -> &'static str {
    match m {
        0 => "Default",
        2 => "Prohibited",
        3 => "Exclusive process",
        _ => "Unknown",
    }
}

/// The same command as it would be typed, for the person to read or copy.
pub fn shell_line(who: As, argv: &[String]) -> String {
    let quoted = argv.iter().map(|a| if a.contains([' ', '[', ']']) { format!("'{a}'") } else { a.clone() });
    let line = quoted.collect::<Vec<_>>().join(" ");
    if who == As::Root { format!("sudo {line}") } else { line }
}

/// Run `op` on GPU `gpu` now; the command's own words on failure.
#[cfg(not(target_arch = "wasm32"))]
pub fn run(op: &Op, gpu: u32, fans: std::ops::Range<u32>) -> Result<String, String> {
    let (who, argv) = op.command(gpu, fans);
    let mut cmd = match who {
        // pkexec asks through the desktop's agent; root already: no need.
        As::Root if !is_root() => {
            let mut c = std::process::Command::new("pkexec");
            c.args(&argv);
            c
        }
        _ => {
            let mut c = std::process::Command::new(&argv[0]);
            c.args(&argv[1..]);
            c
        }
    };
    let out = cmd.output().map_err(|e| format!("{}: {e}", argv[0]))?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
    // nvidia-settings exits 0 even when an attribute was refused: it says so.
    let refused = stdout.contains("ERROR") || stderr.contains("ERROR");
    match (out.status.success() && !refused, out.status.code()) {
        (true, _) => Ok(if stdout.is_empty() { "done".into() } else { stdout }),
        (false, Some(126 | 127)) if who == As::Root => Err("Authorization was cancelled or refused.".into()),
        _ => Err([stderr, stdout].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn is_root() -> bool {
    std::fs::read_to_string("/proc/self/status").ok().and_then(|s| crate::model::status_uid(&s)) == Some(0)
}

/// Ask process `pid` to end (SIGTERM), as the person running the app.
#[cfg(not(target_arch = "wasm32"))]
pub fn terminate(pid: u32) -> Result<(), String> {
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
            fan_range: Some((30, 100)),
            ..Default::default()
        }
    }

    #[test]
    fn values_outside_the_gpus_range_are_refused() {
        let g = gpu();
        assert!(Op::PowerLimit(120).check(&g).is_ok());
        assert_eq!(Op::PowerLimit(200).check(&g).unwrap_err(), "power limit (mW) must be 80000–145000");
        assert!(Op::LockGpu(2000, 1000).check(&g).is_err(), "min above max");
        assert!(Op::LockGpu(210, 3000).check(&g).is_err(), "above the GPU's top clock");
        assert!(Op::LockGpu(210, 2617).check(&g).is_ok());
        assert!(Op::LockMem(405, 20000).check(&g).is_err());
        assert!(Op::ComputeMode(1).check(&g).is_err(), "mode 1 is gone from the driver");
        assert!(Op::Fan(Some(10)).check(&g).is_err(), "below the fan's minimum");
        assert!(Op::Fan(None).check(&g).is_ok());
        assert!(Op::Offsets(200, 1000).check(&g).is_ok());
        assert!(Op::Offsets(5000, 0).check(&g).is_err());
    }

    #[test]
    fn each_op_is_one_exact_command() {
        let line = |op: Op| {
            let (who, argv) = op.command(1, 2..4);
            shell_line(who, &argv)
        };
        assert_eq!(line(Op::PowerLimit(120)), "sudo nvidia-smi -i 1 -pl 120");
        assert_eq!(line(Op::Persistence(true)), "sudo nvidia-smi -i 1 -pm 1");
        assert_eq!(line(Op::LockGpu(210, 2000)), "sudo nvidia-smi -i 1 -lgc 210,2000");
        assert_eq!(line(Op::ResetMem), "sudo nvidia-smi -i 1 -rmc");
        assert_eq!(line(Op::ComputeMode(3)), "sudo nvidia-smi -i 1 -c 3");
        assert_eq!(
            line(Op::Fan(Some(60))),
            "nvidia-settings -a '[gpu:1]/GPUFanControlState=1' -a '[fan:2]/GPUTargetFanSpeed=60' -a '[fan:3]/GPUTargetFanSpeed=60'"
        );
        assert_eq!(line(Op::Fan(None)), "nvidia-settings -a '[gpu:1]/GPUFanControlState=0'");
        assert_eq!(Op::Offsets(100, -200).label(), "Clock offsets: graphics +100 MHz, memory -200 MHz");
    }
}
