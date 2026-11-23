//! Every GPU side by side: one row per figure, one column per GPU, totals,
//! and charts with a line per GPU.
use super::widgets::{Chart, Line, Stat};
use crate::live::{INFOS, NOW};
use crate::model::{self, M, Sample, throttle_reasons};
use aio::ui::prelude::*;

const COLORS: [&str; 8] = ["--c1", "--c2", "--c3", "--c4", "--c5", "--c6", "--c7", "--c8"];
const NAMES: [&str; 8] = ["GPU 0", "GPU 1", "GPU 2", "GPU 3", "GPU 4", "GPU 5", "GPU 6", "GPU 7"];

/// One line per GPU (the first eight) of metric `m`.
fn lines(m: M) -> Vec<Line> {
    (0..INFOS.with(Vec::len).min(8)).map(|i| Line { m, label: NAMES[i], color: COLORS[i], gpu: Some(i as u32) }).collect()
}

/// The comparison rows: a name, and a value per GPU.
fn rows(now: &[Sample], f: bool) -> Vec<(&'static str, Vec<String>)> {
    let o = |v: Option<u32>, s: &dyn Fn(u32) -> String| model::opt(v, s);
    let each = |g: &dyn Fn(&Sample) -> String| now.iter().map(g).collect::<Vec<_>>();
    vec![
        ("GPU load", each(&|s| o(s.util_gpu, &|v| format!("{v}%")))),
        ("SM activity", each(&|s| model::opt(s.gpm[1], |v| format!("{v:.1}%")))),
        ("VRAM in use", each(&|s| format!("{} ({:.0}%)", model::bytes(s.mem_used + s.mem_reserved), s.mem_pct()))),
        ("Temperature", each(&|s| o(s.temp, &|t| model::temp(t, f)))),
        ("Power", each(&|s| format!("{} / {}", o(s.power, &model::watts), o(s.power_enforced.or(s.power_limit), &model::watts)))),
        ("Graphics clock", each(&|s| o(s.clk[0], &|c| format!("{c} MHz")))),
        ("Memory clock", each(&|s| o(s.clk[2], &|c| format!("{c} MHz")))),
        ("Fan", each(&|s| s.fan_avg().map_or("—".into(), |v| format!("{v}%")))),
        ("Performance state", each(&|s| o(s.pstate, &|p| format!("P{p}")))),
        ("PCIe link", each(&|s| model::link(s.pcie_gen, s.pcie_width))),
        ("Clock limits", each(&|s| {
            let r: Vec<_> = throttle_reasons(s.throttle.unwrap_or(0)).into_iter().map(|r| r.0).collect();
            if r.is_empty() { "free".into() } else { r.join(", ") }
        })),
        ("Processes", each(&|s| s.procs.len().to_string())),
    ]
}

#[component]
pub fn Fleet() -> View {
    let names = memo(|| INFOS.with(|v| v.iter().map(|i| format!("{} · {}", i.index, i.name.replace("NVIDIA ", ""))).collect::<Vec<_>>()));
    let sum = |f: fn(&Sample) -> u64| NOW.with(|n| n.iter().map(f).sum::<u64>());
    rsx! {
        header { class: "head",
            div {
                h1 { "All GPUs" }
                p { class: "muted", {format!("{} GPUs side by side", INFOS.with(Vec::len))} }
            }
        }
        div { class: "page", "data-t": "page-fleet",
            div { class: "stats",
                Stat { label: "Power, all GPUs", value: model::watts(sum(|s| s.power.unwrap_or(0) as u64) as u32),
                    sub: format!("limit {}", model::watts(sum(|s| s.power_enforced.or(s.power_limit).unwrap_or(0) as u64) as u32)) }
                Stat { label: "VRAM, all GPUs", value: model::bytes(sum(|s| s.mem_used + s.mem_reserved)),
                    sub: format!("of {}", model::bytes(sum(Sample::mem_total))) }
                Stat { label: "Energy since driver load", value: model::energy(sum(|s| s.energy.unwrap_or(0))),
                    sub: super::price(model::wh(sum(|s| s.energy.unwrap_or(0)))).unwrap_or_default() }
                Stat { label: "Processes", value: sum(|s| s.procs.len() as u64).to_string() }
            }
            section { class: "panel",
                div { class: "table-wrap",
                    table { class: "procs fleet", "data-t": "fleet-table",
                        thead { tr {
                            th {}
                            for n in names.get() { th { key: "{n}", "{n}" } }
                        } }
                        tbody {
                            for (name, vals) in NOW.with(|n| rows(n, super::fahrenheit())) {
                                tr { key: "{name}",
                                    td { class: "muted", "{name}" }
                                    for (i, v) in vals.into_iter().enumerate() { td { key: "{i}", class: "mono", "{v}" } }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "charts",
                Chart { g: 0, title: "GPU load", unit: "%", top: Some(100.0f32), lines: lines(M::Gpu) }
                Chart { g: 0, title: "Temperature", unit: "°C", lines: lines(M::Temp) }
                Chart { g: 0, title: "Power", unit: " W", digits: 1, lines: lines(M::Power) }
                Chart { g: 0, title: "VRAM in use", unit: " GiB", digits: 2, lines: lines(M::Vram) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_row_has_a_value_per_gpu() {
        let now = [Sample { temp: Some(50), ..Default::default() }, Sample { util_gpu: Some(7), ..Default::default() }];
        let r = rows(&now, true);
        assert!(r.iter().all(|(_, v)| v.len() == 2));
        let get = |name: &str| r.iter().find(|x| x.0 == name).unwrap().1.clone();
        assert_eq!(get("Temperature"), ["122°F", "—"]);
        assert_eq!(get("GPU load"), ["—", "7%"]);
        assert_eq!(get("Clock limits"), ["free", "free"]);
    }
}
