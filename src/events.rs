//! GPU trouble: the driver's error reports (Xid) from the kernel log and
//! from NVML as they happen, and the alerts worth a desktop notification.
use crate::model::{Info, Sample, Sev, throttle_worst};
use std::collections::BTreeMap;

/// One error the driver reported.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuEvent {
    /// ms since the epoch.
    pub at: i64,
    /// The GPU: its PCI bus ("0000:01:00") or UUID.
    pub gpu: String,
    /// "Xid 79", "ECC double-bit"…
    pub kind: String,
    pub code: Option<u64>,
    /// The driver's own words, when it gave some.
    pub said: String,
    /// "kernel log" or "live".
    pub source: &'static str,
}

/// What an Xid means and how bad it is, from NVIDIA's Xid catalogue (the
/// common ones; others are named by number).
pub fn xid(code: u64) -> (&'static str, Sev) {
    match code {
        8 => ("GPU stopped responding to a channel (timeout)", Sev::Warn),
        13 => ("Graphics engine exception: usually an application bug", Sev::Warn),
        31 => ("GPU memory page fault: usually an application bug", Sev::Warn),
        32 => ("Invalid or corrupted push buffer stream", Sev::Warn),
        38 => ("Driver firmware error", Sev::Bad),
        43 => ("GPU stopped processing: an application was reset", Sev::Info),
        45 => ("Preemptive cleanup after an application ended or was killed", Sev::Info),
        48 => ("Double-bit ECC error: memory corruption", Sev::Bad),
        56 => ("Display engine error", Sev::Warn),
        57 => ("Error programming video memory interface", Sev::Bad),
        61 | 62 => ("Internal micro-controller error", Sev::Bad),
        63 => ("ECC page retirement or row remap recorded", Sev::Warn),
        64 => ("ECC page retirement or row remap failed", Sev::Bad),
        68 => ("Video processor exception", Sev::Warn),
        69 => ("Graphics engine class error", Sev::Warn),
        74 => ("NVLink error", Sev::Bad),
        79 => ("GPU has fallen off the bus: power, PCIe slot or hardware fault", Sev::Bad),
        92 => ("High single-bit ECC error rate", Sev::Warn),
        94 => ("Contained ECC error: the affected application must restart", Sev::Warn),
        95 => ("Uncontained ECC error: the GPU needs a reset", Sev::Bad),
        109 => ("Context switch timeout", Sev::Warn),
        119 | 120 => ("GSP firmware timeout or error", Sev::Bad),
        _ => ("See NVIDIA's Xid catalogue", Sev::Warn),
    }
}

/// Two PCI addresses name the same GPU: compared by domain, bus and device
/// as numbers ("00000000:01:00.0" from NVML, "0000:01:00" from the kernel).
pub fn same_bus(a: &str, b: &str) -> bool {
    let key = |s: &str| -> Option<[u32; 3]> {
        let mut p = s.split('.').next()?.rsplitn(3, ':').map(|x| u32::from_str_radix(x, 16).ok());
        let (dev, bus, domain) = (p.next()??, p.next()??, p.next().unwrap_or(Some(0))?);
        Some([domain, bus, dev])
    };
    key(a).is_some() && key(a) == key(b)
}

/// The journal's command for the driver's Xid lines (newest 500, all boots).
pub const JOURNAL: &[&str] = &["journalctl", "-k", "-g", "NVRM: Xid", "-o", "short-unix", "--no-pager", "-n", "500"];

/// One `journalctl -o short-unix` line of an Xid:
/// `1700000000.123456 host kernel: NVRM: Xid (PCI:0000:01:00): 79, pid=…, GPU has fallen off the bus.`
pub fn kernel_line(line: &str) -> Option<GpuEvent> {
    let (secs, rest) = line.split_once(' ')?;
    let at = (secs.parse::<f64>().ok()? * 1000.0) as i64;
    let rest = &rest[rest.find("NVRM: Xid")? + "NVRM: Xid".len()..];
    let gpu = rest.split_once("(PCI:").and_then(|(_, r)| r.split_once(')')).map_or("", |(p, _)| p).to_string();
    let after = rest.split_once("):").map_or(rest, |(_, r)| r).trim();
    let (num, said) = after.split_once(',').unwrap_or((after, ""));
    let code: u64 = num.trim().parse().ok()?;
    Some(GpuEvent { at, gpu, kind: format!("Xid {code}"), code: Some(code), said: said.trim().to_string(), source: "kernel log" })
}

/// The Xid lines in `journal`, newest first.
pub fn kernel_events(journal: &str) -> Vec<GpuEvent> {
    let mut v: Vec<GpuEvent> = journal.lines().filter_map(kernel_line).collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.at));
    v
}

/// The Xid errors in the kernel log, all boots; empty if it can't be read.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_kernel_log() -> Result<Vec<GpuEvent>, String> {
    if aio::paths::in_sandbox() {
        return Ok(vec![]); // a test reads no host log
    }
    if crate::probe::DEMO.load(std::sync::atomic::Ordering::Relaxed) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        return Ok(demo_log(now));
    }
    let out = std::process::Command::new(JOURNAL[0]).args(&JOURNAL[1..]).output().map_err(|e| format!("journalctl: {e}"))?;
    journal_said(out.status.code(), &String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr))
}

/// The demo's kernel log (the simulated GPUs' buses), `now` in epoch seconds:
/// never this machine's own.
pub fn demo_log(now: u64) -> Vec<GpuEvent> {
    // The demo's finished job (pid 990) ended on a page fault 5 h ago.
    let lines = [
        (5 * 3600 + 1, "0000:02:00): 31, pid=990, name=python3, MMU Fault: ENGINE GRAPHICS"),
        (5 * 3600, "0000:02:00): 43, pid=990, name=python3, Ch 00000010"),
        (6 * 86400, "0000:01:00): 13, pid=1337, name=blender, Graphics Exception"),
    ];
    kernel_events(&lines.map(|(ago, l)| format!("{}.000000 demo kernel: NVRM: Xid (PCI:{l}", now.saturating_sub(ago))).join("\n"))
}

/// What journalctl's answer means. Exit 1 with nothing said: no match. A
/// journal this user may not read is an error, never "no GPU errors".
pub fn journal_said(code: Option<i32>, out: &str, err: &str) -> Result<Vec<GpuEvent>, String> {
    let denied = ["not seeing messages", "insufficient permissions", "No journal files"].iter().any(|d| err.contains(d));
    match code {
        _ if denied && !out.contains("NVRM") => {
            Err("this user can't read the kernel log: join the adm or systemd-journal group, then sign in again".into())
        }
        Some(0) => Ok(kernel_events(out)),
        Some(1) if err.trim().is_empty() || denied => Ok(kernel_events(out)),
        _ => Err(format!("journalctl: {}", err.trim())),
    }
}

/// Live and kernel-log events, newest first: a kernel line of an error
/// already heard live (same GPU, same code, within 5 s) is left out.
pub fn merge(live: Vec<GpuEvent>, kernel: Vec<GpuEvent>) -> Vec<GpuEvent> {
    let seen = |k: &GpuEvent| live.iter().any(|l| l.code == k.code && same_bus(&l.gpu, &k.gpu) && (l.at - k.at).abs() < 5_000);
    let kernel: Vec<GpuEvent> = kernel.into_iter().filter(|k| !seen(k)).collect();
    let mut v: Vec<GpuEvent> = live.into_iter().chain(kernel).collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.at));
    v
}

/// A notification to show: `tag` replaces an older one with the same tag.
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub tag: String,
    pub title: String,
    pub body: String,
}

/// Degrees under the alert at which a hot alert clears, so a temperature
/// wavering around the line alerts once.
pub const HYSTERESIS: u32 = 3;

/// How long an alert stays on after its cause was last seen (ms): a
/// slowdown bit that flickers, or a reading that fails once, alerts once.
pub const HOLD_MS: i64 = 30_000;

/// The alerts on: each tag with when its cause was last seen (ms).
pub type Active = BTreeMap<String, i64>;

/// The alerts raised now: those true in `now` that weren't on in `active`.
/// Returns what is on after `now`, and the new alerts.
pub fn alerts(active: &Active, now: &[Sample], infos: &[Info], alert_c: u32, fahrenheit: bool) -> (Active, Vec<Alert>) {
    let deg = |c: u32| crate::model::temp(c, fahrenheit);
    let t = now.iter().map(|s| s.t).max().unwrap_or(0);
    let mut on: Active = active.iter().filter(|(_, seen)| t - **seen < HOLD_MS).map(|(k, v)| (k.clone(), *v)).collect();
    let mut new = vec![];
    for (i, s) in now.iter().enumerate() {
        let name = infos.get(i).map_or_else(|| format!("GPU {i}"), |g| format!("GPU {i} · {}", g.name));
        let hot = format!("hot:{i}");
        let line = if on.contains_key(&hot) { alert_c.saturating_sub(HYSTERESIS - 1) } else { alert_c };
        if let Some(c) = s.temp.filter(|c| *c >= line) {
            if on.insert(hot.clone(), s.t).is_none() {
                new.push(Alert { tag: hot, title: format!("{name} is hot: {}", deg(c)), body: format!("At or above your alert of {}.", deg(alert_c)) });
            }
        } else if s.temp.is_some() {
            on.remove(&hot); // read and cooled: cleared at once
        }
        let slow = format!("slow:{i}");
        if s.throttle.and_then(throttle_worst) == Some(Sev::Bad) && on.insert(slow.clone(), s.t).is_none() {
            new.push(Alert {
                tag: slow,
                title: format!("{name} is slowing itself down"),
                body: "Hardware slowdown: too hot or a power brake. Check cooling and power.".into(),
            });
        }
    }
    (on, new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_xid_lines_parse() {
        let log = "1700000000.250000 ws kernel: NVRM: Xid (PCI:0000:01:00): 79, pid=1234, name=python3, GPU has fallen off the bus.\n\
                   1700000100.000000 ws kernel: NVRM: Xid (PCI:0000:02:00): 13, Graphics Exception: ESR 0x404600\n\
                   1700000200.000000 ws kernel: something else entirely\n";
        let v = kernel_events(log);
        assert_eq!(v.len(), 2, "only Xid lines");
        assert_eq!((v[0].code, v[0].gpu.as_str(), v[0].at), (Some(13), "0000:02:00", 1_700_000_100_000), "newest first");
        assert_eq!(v[1].said, "pid=1234, name=python3, GPU has fallen off the bus.");
        assert_eq!(v[1].kind, "Xid 79");
        assert_eq!(kernel_line("garbage"), None);
    }

    #[test]
    fn pci_addresses_match_across_tools() {
        assert!(same_bus("00000000:01:00.0", "0000:01:00"));
        assert!(!same_bus("00000000:01:00.0", "0000:02:00"));
        assert!(same_bus("00000000:0A:00.0", "0000:0a:00"));
        assert!(!same_bus("", ""));
        assert!(!same_bus("00000001:01:00.0", "0000:01:00"), "another PCI domain");
        assert!(same_bus("00000001:01:00.0", "0001:01:00"));
    }

    #[test]
    fn xid_codes_have_meanings() {
        assert_eq!(xid(79).1, Sev::Bad);
        assert!(xid(13).0.contains("application"));
        assert_eq!(xid(9999).0, "See NVIDIA's Xid catalogue");
    }

    #[test]
    fn an_error_heard_live_is_not_listed_twice() {
        let e = |at: i64, gpu: &str, source: &'static str| GpuEvent { at, gpu: gpu.into(), kind: "Xid 79".into(), code: Some(79), said: String::new(), source };
        let v = merge(vec![e(10_000, "00000000:01:00.0", "live")], vec![e(9_000, "0000:01:00", "kernel log"), e(1_000, "0000:01:00", "kernel log")]);
        assert_eq!(v.iter().map(|x| (x.at, x.source)).collect::<Vec<_>>(), [(10_000, "live"), (1_000, "kernel log")]);
    }

    #[test]
    fn the_demo_log_is_made_up_and_parses() {
        let v = demo_log(1_800_000_000);
        assert_eq!(v.iter().map(|e| e.code).collect::<Vec<_>>(), [Some(43), Some(31), Some(13)], "newest first: the reset after the fault");
        assert!(v.iter().all(|e| e.gpu.starts_with("0000:0") && e.at < 1_800_000_000_000));
    }

    #[test]
    fn a_journal_this_user_cant_read_is_no_all_clear() {
        assert_eq!(journal_said(Some(1), "", ""), Ok(vec![]), "exit 1, silent: nothing matched");
        let hint = "Hint: You are currently not seeing messages from other users and the system.";
        assert!(journal_said(Some(0), "", hint).is_err());
        assert!(journal_said(Some(1), "", hint).is_err());
        assert!(journal_said(Some(1), "", "journalctl: invalid option -- 'g'").is_err());
        let line = "1700000000.250000 ws kernel: NVRM: Xid (PCI:0000:01:00): 79, GPU has fallen off the bus.";
        assert_eq!(journal_said(Some(0), line, hint).map(|v| v.len()), Ok(1), "what it could read is shown");
    }

    #[test]
    fn alerts_fire_once_and_clear_below_the_hysteresis() {
        let s = |t: u32, thr: u64| Sample { temp: Some(t), throttle: Some(thr), ..Default::default() };
        let (on, new) = alerts(&Active::new(), &[s(86, 0)], &[], 85, false);
        assert_eq!(new.len(), 1);
        assert!(new[0].title.contains("86°C"));
        let (on, new) = alerts(&on, &[s(88, 0)], &[], 85, false);
        assert!(new.is_empty(), "still hot: no second alert");
        let (on, new) = alerts(&on, &[s(84, 0)], &[], 85, false);
        assert!(new.is_empty() && on.contains_key("hot:0"), "within the hysteresis: still on");
        let (on, _) = alerts(&on, &[s(80, 0)], &[], 85, false);
        assert!(on.is_empty(), "cooled: cleared");
        let (_, new) = alerts(&on, &[s(86, 0)], &[], 85, true);
        assert_eq!(new.len(), 1, "hot again: a new alert");
        assert!(new[0].title.ends_with("187°F"), "in the unit the person picked");
        let (on, new) = alerts(&Active::new(), &[s(50, 0x40)], &[], 85, false);
        assert_eq!((on.len(), new[0].tag.as_str()), (1, "slow:0"), "hardware thermal slowdown");
    }

    #[test]
    fn a_flicker_or_a_missed_reading_alerts_once() {
        let s = |t: i64, c: Option<u32>, thr: u64| Sample { t, temp: c, throttle: Some(thr), ..Default::default() };
        let (on, new) = alerts(&Active::new(), &[s(0, Some(90), 0x40)], &[], 85, false);
        assert_eq!(new.len(), 2, "hot and slowing down");
        let (on, new) = alerts(&on, &[s(1_000, None, 0)], &[], 85, false);
        assert!(new.is_empty() && on.len() == 2, "no reading, bit clear: both held");
        let (on, new) = alerts(&on, &[s(2_000, Some(90), 0x40)], &[], 85, false);
        assert!(new.is_empty(), "back within the hold: no second alert");
        let (on, _) = alerts(&on, &[s(2_000 + HOLD_MS, Some(90), 0)], &[], 85, false);
        assert_eq!(on.keys().collect::<Vec<_>>(), ["hot:0"], "the bit stayed clear past the hold: slowdown cleared");
        let (on, _) = alerts(&on, &[s(3_000 + HOLD_MS, Some(70), 0)], &[], 85, false);
        assert!(on.is_empty(), "read and cooled: cleared at once");
    }
}
