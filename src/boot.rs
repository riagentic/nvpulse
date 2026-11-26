//! Settings applied at every boot, in the fewest places root needs: the
//! program's copy in libexec (where a service may run it), its settings and
//! crash marker in `/var/lib/nvpulse` (where it may write) and the systemd
//! unit that runs `nvpulse --boot`. Crash guard: a marker set while applying
//! and for two minutes after; found at the next boot, every GPU's boot settings
//! are paused (any of them may be why) until that GPU's are saved again.
use crate::tune::Op;

pub const BIN: &str = "/usr/local/libexec/nvpulse/nvpulse";
pub const CONF: &str = "/var/lib/nvpulse/boot.conf";
pub const UNIT: &str = "/etc/systemd/system/nvpulse-boot.service";
pub const UNIT_NAME: &str = "nvpulse-boot.service";
/// Set while applying and for `SETTLE` after; still there at boot: the last one crashed.
pub const MARK: &str = "/var/lib/nvpulse/applying";
/// The paused GPUs, one UUID a line; a GPU leaves it when its settings are saved again.
pub const SKIPPED: &str = "/var/lib/nvpulse/skipped";
pub const SETTLE: std::time::Duration = std::time::Duration::from_secs(120);

/// The systemd unit.
pub fn unit() -> String {
    format!(
        "[Unit]\nDescription=nvpulse: apply saved GPU settings\nWants=nvidia-persistenced.service\nAfter=systemd-modules-load.service nvidia-persistenced.service\n\n\
         [Service]\nType=simple\nExecStart={BIN} --boot\n\n[Install]\nWantedBy=multi-user.target\n"
    )
}

/// The conf's lines: each GPU and its ops; a line that doesn't parse is left out.
pub fn entries(conf: &str) -> Vec<(String, Vec<Op>)> {
    conf.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| crate::tune::parse_args(&l.split_whitespace().map(String::from).collect::<Vec<_>>()).ok())
        .collect()
}

/// `conf` with GPU `uuid`'s line set to `ops` (none: removed).
pub fn set(conf: &str, uuid: &str, ops: &[Op]) -> String {
    let mut out: Vec<String> = entries(conf)
        .into_iter()
        .filter(|(u, _)| u != uuid)
        .map(|(u, o)| line(&u, &o))
        .collect();
    if !ops.is_empty() {
        out.push(line(uuid, ops));
    }
    let mut text = "# nvpulse: applied at boot by nvpulse-boot.service. One GPU a line.\n".to_string();
    out.iter().for_each(|l| text.push_str(&format!("{l}\n")));
    text
}

fn line(uuid: &str, ops: &[Op]) -> String {
    std::iter::once(uuid.to_string()).chain(ops.iter().map(Op::arg)).collect::<Vec<_>>().join(" ")
}

/// The saved GPUs paused in `SKIPPED` (`None`: no file). Left empty by 1.0.34: all of them.
pub fn paused(skipped: Option<&str>, conf: &[(String, Vec<Op>)]) -> Vec<String> {
    let listed = |u: &str| skipped.is_some_and(|t| t.trim().is_empty() || t.lines().any(|l| l.trim() == u));
    conf.iter().map(|(u, _)| u.clone()).filter(|u| listed(u)).collect()
}

/// `paused` without GPU `uuid`, as `SKIPPED`'s text (empty: remove the file).
pub fn resume(paused: &[String], uuid: &str) -> String {
    paused.iter().filter(|u| *u != uuid).map(|u| format!("{u}\n")).collect()
}

/// What a boot does, given whether the last one left its marker.
#[derive(Debug, PartialEq)]
pub enum Boot {
    /// Apply these GPUs' settings: the saved ones not paused.
    Apply(Vec<(String, Vec<Op>)>),
    /// The last boot crashed while applying or soon after: any GPU may be why, so pause them all.
    Pause(Vec<String>),
}

pub fn decide(marked: bool, conf: Vec<(String, Vec<Op>)>, paused: &[String]) -> Boot {
    match marked {
        true => Boot::Pause(conf.into_iter().map(|(u, _)| u).collect()),
        false => Boot::Apply(conf.into_iter().filter(|(u, _)| !paused.contains(u)).collect()),
    }
}

/// What the app shows about boot settings (files anyone may read).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub entries: Vec<(String, Vec<Op>)>,
    /// GPUs whose boot settings are paused since a crash.
    pub paused: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn status() -> Status {
    if aio::paths::in_sandbox() {
        return Status::default();
    }
    let entries = entries(&std::fs::read_to_string(CONF).unwrap_or_default());
    let paused = paused(std::fs::read_to_string(SKIPPED).ok().as_deref(), &entries);
    Status { entries, paused }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_conf_keeps_one_line_per_gpu() {
        let c = set("", "GPU-a", &[Op::PowerLimit(120), Op::Fan(None)]);
        let c = set(&c, "GPU-b", &[Op::Persistence(true)]);
        let c = set(&c, "GPU-a", &[Op::PowerLimit(100)]);
        let e = entries(&c);
        assert_eq!(e, vec![("GPU-b".into(), vec![Op::Persistence(true)]), ("GPU-a".into(), vec![Op::PowerLimit(100)])]);
        assert_eq!(entries(&set(&c, "GPU-a", &[])).len(), 1, "no ops: the line goes");
        assert_eq!(entries("# note\nGPU-x rm=-rf\nGPU-y fan=auto\n").len(), 1, "a bad line is left out");
    }

    #[test]
    fn a_crash_pauses_every_gpu_and_a_save_resumes_only_its_own() {
        let conf = entries(&set(&set("", "GPU-a", &[Op::Persistence(true)]), "GPU-b", &[Op::Fan(None)]));
        assert_eq!(decide(false, conf.clone(), &[]), Boot::Apply(conf.clone()));
        assert_eq!(decide(true, conf.clone(), &[]), Boot::Pause(vec!["GPU-a".into(), "GPU-b".into()]), "the marker survived: the last boot crashed");
        let all = paused(Some("GPU-a\nGPU-b\n"), &conf);
        assert_eq!(paused(Some(""), &conf), all, "1.0.34's empty file pauses all");
        assert_eq!(paused(None, &conf), Vec::<String>::new());
        assert_eq!(paused(Some("GPU-gone\nGPU-b\n"), &conf), vec!["GPU-b".to_string()], "only saved GPUs");
        let left = resume(&all, "GPU-a");
        assert_eq!(left, "GPU-b\n");
        assert_eq!(decide(false, conf.clone(), &paused(Some(&left), &conf)), Boot::Apply(conf[..1].to_vec()));
        assert_eq!(resume(&paused(Some(&left), &conf), "GPU-b"), "", "none left: the file goes");
        assert!(unit().contains(&format!("ExecStart={BIN} --boot")));
    }
}
