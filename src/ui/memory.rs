//! Where the VRAM goes: each process's share, what the driver holds, what
//! is free, over time; and the memory system's facts.
use super::widgets::{Chart, Kv, Meter, Panel, Stat, line, tone};
use crate::live::{at, info};
use crate::model::{self, M, Sample, pct};
use aio::ui::prelude::*;

const PALETTE: [&str; 8] = ["--c1", "--c2", "--c3", "--c4", "--c6", "--c7", "--c8", "--c5"];

/// One slice of the VRAM bar.
#[derive(Clone, Debug, PartialEq)]
struct Slice {
    key: String,
    /// The owning process; none for the driver's, unattributed and free parts.
    pid: Option<u32>,
    label: String,
    sub: String,
    bytes: u64,
    color: &'static str,
}

/// The VRAM split into slices, biggest process first; then what no process
/// accounts for, the driver's reserve, and the free rest.
fn slices(s: &Sample) -> Vec<Slice> {
    let mut procs: Vec<_> = s.procs.iter().filter(|p| p.mem.unwrap_or(0) > 0).collect();
    procs.sort_by_key(|p| std::cmp::Reverse(p.mem));
    let mut out: Vec<Slice> = procs
        .iter()
        .enumerate()
        .map(|(i, p)| Slice {
            key: p.pid.to_string(),
            pid: Some(p.pid),
            label: p.name.clone(),
            sub: format!("pid {} · {} · {}", p.pid, p.kind, p.user),
            bytes: p.mem.unwrap_or(0),
            color: PALETTE[i % PALETTE.len()],
        })
        .collect();
    out.push(Slice {
        key: "other".into(),
        pid: None,
        label: "Not attributed".into(),
        sub: "driver contexts, other containers, processes NVML can't name".into(),
        bytes: s.mem_other(),
        color: "--c-other",
    });
    out.push(Slice {
        key: "reserved".into(),
        pid: None,
        label: "Reserved".into(),
        sub: "set aside by the driver and firmware".into(),
        bytes: s.mem_reserved,
        color: "--c-reserved",
    });
    out.push(Slice { key: "free".into(), pid: None, label: "Free".into(), sub: String::new(), bytes: s.mem_free, color: "--c-free" });
    out
}

#[component]
pub fn Memory(g: u32) -> View {
    let parts = memo(move || at(g, slices).unwrap_or_default());
    let total = move || at(g, |s| s.mem_total()).unwrap_or(0);
    rsx! {
        div { class: "stats",
            Stat { label: "Total", value: model::bytes(total()), sub: info(g, |i| model::opt(i.bus_width, |b| format!("{b}-bit bus"))).unwrap_or_default() }
            Stat { label: "In use", value: at(g, |s| model::bytes(s.mem_used + s.mem_reserved)).unwrap_or_default(),
                sub: at(g, |s| format!("{:.1}% of VRAM", s.mem_pct())).unwrap_or_default() }
            Stat { label: "Free", value: at(g, |s| model::bytes(s.mem_free)).unwrap_or_default() }
            Stat { label: "Processes", value: at(g, |s| s.procs.len().to_string()).unwrap_or_default(),
                sub: at(g, |s| format!("{} attributed", model::bytes(s.procs.iter().filter_map(|p| p.mem).sum()))).unwrap_or_default() }
            Stat { label: "Memory controller", value: at(g, |s| model::opt(s.util_mem, |v| format!("{v}%"))).unwrap_or_default(),
                sub: "time spent reading or writing VRAM" }
            Stat { label: "Memory clock", value: at(g, |s| model::opt(s.clk[2], |c| format!("{c} MHz"))).unwrap_or_default(),
                sub: info(g, |i| model::opt(i.max_clk[2], |c| format!("max {c} MHz"))).unwrap_or_default() }
        }
        Panel { title: "VRAM map",
            div { class: "vmap", role: "img", "aria-label": "VRAM by owner",
                for sl in parts.get() {
                    i { key: "{sl.key}", style: "flex-grow: {sl.bytes}; background: var({sl.color})",
                        title: "{sl.label}: {model::bytes(sl.bytes)}" }
                }
            }
            div { class: "vlegend",
                for sl in parts.get() {
                    div { key: "{sl.key}", class: "vl",
                        i { style: "background: var({sl.color})" }
                        div { b { "{sl.label}" } small { "{sl.sub}" } }
                        span { class: "mono", "{model::bytes(sl.bytes)}" }
                        span { class: "muted mono", {format!("{:.1}%", pct(sl.bytes, total()))} }
                    }
                }
            }
            p { class: "note",
                "The GPU's memory is private to each process: no tool can read what is inside it without being that process. "
                "This map is the deepest view the driver gives: who owns each part, and how much."
            }
        }
        div { class: "charts",
            Chart { g, title: "VRAM used", unit: " GiB", digits: 2,
                top: info(g, |i| i.mem_total as f32 / (1u64 << 30) as f32),
                lines: vec![line(M::Vram, "Used", "--c2")] }
            Chart { g, title: "Memory controller load", unit: "%", top: Some(100.0f32),
                lines: vec![line(M::MemCtl, "Busy", "--c6")] }
        }
        div { class: "cols",
            Panel { title: "BAR1 aperture",
                Meter { label: "CPU-visible window into VRAM",
                    value: at(g, |s| pct(s.bar1_used.unwrap_or(0), info(g, |i| i.bar1_total.unwrap_or(0)).unwrap_or(0))).unwrap_or(0.0),
                    text: at(g, |s| format!("{} / {}", model::opt(s.bar1_used, model::bytes), info(g, |i| model::opt(i.bar1_total, model::bytes)).unwrap_or_default())).unwrap_or_default(),
                    tone: "info" }
                p { class: "note", "Resizable BAR maps all of VRAM here; a small window (256 MiB) means it is off in the firmware." }
            }
            Panel { title: "Reliability",
                Kv { rows: vec![
                    ("ECC", info(g, |i| model::opt(i.ecc, |e| if e { "on".into() } else { "off".into() })).unwrap_or_default()),
                    ("ECC errors (since boot)", at(g, |s| model::opt(s.ecc_errors, |e| e.to_string())).unwrap_or_default()),
                    ("Reserved by driver", at(g, |s| model::bytes(s.mem_reserved)).unwrap_or_default()),
                    ("Not attributed", at(g, |s| model::bytes(s.mem_other())).unwrap_or_default()),
                ] }
            }
        }
        Panel { title: "VRAM by process",
            div { class: "rows",
                for sl in parts.get().into_iter().filter(|s| s.pid.is_some()) {
                    Meter { key: "{sl.key}", label: format!("{} · {}", sl.label, sl.sub),
                        value: pct(sl.bytes, total()), text: model::bytes(sl.bytes), tone: tone(pct(sl.bytes, total()), 50.0, 80.0) }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Proc;

    #[test]
    fn the_map_is_biggest_first_and_sums_to_the_total() {
        let p = |pid, mb: u64| Proc { pid, name: format!("p{pid}"), mem: Some(mb << 20), ..Default::default() };
        let s = Sample {
            mem_used: 3000 << 20,
            mem_free: 1000 << 20,
            mem_reserved: 100 << 20,
            procs: vec![p(1, 500), p(2, 2000), Proc { pid: 3, ..Default::default() }],
            ..Default::default()
        };
        let sl = slices(&s);
        let keys: Vec<_> = sl.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["2", "1", "other", "reserved", "free"], "a process with no VRAM has no slice");
        assert_eq!(sl.iter().map(|s| s.bytes).sum::<u64>(), s.mem_total());
        assert_eq!(sl[2].bytes, 500 << 20, "used minus what the processes hold");
    }
}
