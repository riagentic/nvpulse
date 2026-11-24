//! Settings applied at every boot, in the fewest places root needs: the
//! program's copy in libexec (where a service may run it), its settings and
//! crash marker in `/var/lib/nvscope` (where it may write) and the systemd
//! unit that runs `nvscope --boot`. Crash guard: a marker set while applying
//! and for two minutes after; found at the next boot, the boot settings are
//! skipped (and stay skipped) until they are saved again.
use crate::tune::Op;

pub const BIN: &str = "/usr/local/libexec/nvscope/nvscope";
pub const CONF: &str = "/var/lib/nvscope/boot.conf";
pub const UNIT: &str = "/etc/systemd/system/nvscope-boot.service";
pub const UNIT_NAME: &str = "nvscope-boot.service";
/// Set while applying and for `SETTLE` after; still there at boot: the last one crashed.
pub const MARK: &str = "/var/lib/nvscope/applying";
/// Set when a boot skipped the settings; cleared by saving them again.
pub const SKIPPED: &str = "/var/lib/nvscope/skipped";
pub const SETTLE: std::time::Duration = std::time::Duration::from_secs(120);

/// The systemd unit.
pub fn unit() -> String {
    format!(
        "[Unit]\nDescription=nvscope: apply saved GPU settings\nWants=nvidia-persistenced.service\nAfter=systemd-modules-load.service nvidia-persistenced.service\n\n\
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
    let mut text = "# nvscope: applied at boot by nvscope-boot.service. One GPU a line.\n".to_string();
    out.iter().for_each(|l| text.push_str(&format!("{l}\n")));
    text
}

fn line(uuid: &str, ops: &[Op]) -> String {
    std::iter::once(uuid.to_string()).chain(ops.iter().map(Op::arg)).collect::<Vec<_>>().join(" ")
}

/// What a boot does, given whether the last one left its marker.
#[derive(Debug, PartialEq, Eq)]
pub enum Boot {
    Apply,
    /// The last boot crashed while applying or soon after: skip, and remember it.
    Skip,
    /// Skipped before and not saved again since: keep skipping.
    StillSkipped,
}

pub fn decide(marked: bool, skipped: bool) -> Boot {
    match (marked, skipped) {
        (_, true) => Boot::StillSkipped,
        (true, false) => Boot::Skip,
        (false, false) => Boot::Apply,
    }
}

/// What the app shows about boot settings (files anyone may read).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub entries: Vec<(String, Vec<Op>)>,
    pub skipped: bool,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn status() -> Status {
    if aio::paths::in_sandbox() {
        return Status::default();
    }
    Status {
        entries: entries(&std::fs::read_to_string(CONF).unwrap_or_default()),
        skipped: std::path::Path::new(SKIPPED).exists(),
    }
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
    fn a_crash_after_applying_pauses_boot_settings() {
        assert_eq!(decide(false, false), Boot::Apply);
        assert_eq!(decide(true, false), Boot::Skip, "the marker survived: the last boot crashed");
        assert_eq!(decide(false, true), Boot::StillSkipped);
        assert!(unit().contains(&format!("ExecStart={BIN} --boot")));
    }
}
