//! How fast the GPU runs and what holds it back: clocks, limits, power,
//! the PCIe link and the video engines.
use super::share;
use super::widgets::{Chart, Kv, Meter, Panel, Stat, line, tone};
use crate::live::{at, hist, info};
use crate::model::{self, GPM, HELD, M, Sev, THROTTLE};
use aio::ui::prelude::*;

const CLOCK_NAMES: [&str; 4] = ["Graphics", "SM", "Memory", "Video"];

#[component]
pub fn Performance(g: u32) -> View {
    rsx! {
        div { class: "stats",
            Stat { label: "Performance state", value: at(g, |s| model::opt(s.pstate, |p| format!("P{p}"))).unwrap_or_default(),
                sub: "P0 fastest · P8 and up resting" }
            Stat { label: "Power draw", value: at(g, |s| model::opt(s.power, model::watts)).unwrap_or_default(),
                sub: at(g, |s| s.power_pct().map(|p| format!("{p:.0}% of the limit"))).flatten().unwrap_or_default() }
            Stat { label: "Energy since driver load", value: at(g, |s| model::opt(s.energy, model::energy)).unwrap_or_default(),
                sub: at(g, |s| s.energy.and_then(|e| super::price(model::wh(e)))).flatten().unwrap_or_default() }
            Stat { label: "Graphics offset", value: at(g, |s| model::opt(s.offset[0], |o| format!("{o:+} MHz"))).unwrap_or_default() }
            Stat { label: "Memory offset", value: at(g, |s| model::opt(s.offset[1], |o| format!("{o:+} MHz"))).unwrap_or_default() }
        }
        div { class: "cols",
            Panel { title: "Clocks",
                div { class: "rows",
                    for (i, name) in CLOCK_NAMES.into_iter().enumerate() {
                        Meter { key: "{name}", label: name.to_string(),
                            value: share(at(g, |s| s.clk[i]).flatten(), info(g, |x| x.max_clk[i]).flatten()),
                            text: format!("{} / {}", at(g, |s| model::opt(s.clk[i], |c| c.to_string())).unwrap_or_default(),
                                info(g, |x| model::opt(x.max_clk[i], |c| format!("{c} MHz"))).unwrap_or_default()),
                            tone: "info" }
                    }
                }
            }
            Panel { title: "What limits the clocks",
                ul { class: "reasons",
                    for (bit, name, what, sev) in THROTTLE.iter().copied() {
                        li { key: "{bit}",
                            class: if at(g, |s| s.throttle.unwrap_or(0) & bit != 0).unwrap_or(false) {
                                match sev { Sev::Bad => "on t-bad", Sev::Warn => "on t-warn", Sev::Idle => "on t-ok", Sev::Info => "on t-info" }
                            } else { "" },
                            i {}
                            b { "{name}" }
                            span { "{what}" }
                        }
                    }
                }
            }
        }
        if at(g, |s| s.gpm.iter().any(Option::is_some)).unwrap_or(false) {
            div { class: "cols",
                Panel { title: "Inside the GPU (GPM counters)",
                    div { class: "rows",
                        for (i, (name, what)) in GPM.into_iter().enumerate() {
                            Meter { key: "{name}", label: format!("{name} · {what}"),
                                value: at(g, |s| s.gpm[i].unwrap_or(0.0) as f64).unwrap_or(0.0),
                                text: at(g, |s| model::opt(s.gpm[i], |v| format!("{v:.1}%"))).unwrap_or_default(),
                                tone: "info" }
                        }
                    }
                    p { class: "note", "GPU load above only says the GPU had some work; SM activity and occupancy say how much of the chip it used." }
                }
                Chart { g, title: "Inside the GPU", unit: "%", top: Some(100.0f32), digits: 1, height: 260,
                    lines: vec![line(M::SmActive, "SM activity", "--c1"), line(M::SmOcc, "SM occupancy", "--c6"),
                        line(M::Tensor, "Tensor cores", "--c3"), line(M::Dram, "Memory bandwidth", "--c2")] }
            }
        }
        Panel { title: "Time held back",
            div { class: "table-wrap",
                table { class: "procs", "data-t": "held",
                    thead { tr { th { "Reason" } th { "Since the driver loaded" } th { class: "num", "Share of the chart's window" } } }
                    tbody {
                        for (i, (name, what)) in HELD.into_iter().enumerate() {
                            tr { key: "{name}",
                                td { b { "{name}" } " " span { class: "muted", "{what}" } }
                                td { class: "mono", {at(g, |s| model::opt(s.held[i], |ns| model::ago((ns / 1_000_000_000) as i64))).unwrap_or_default()} }
                                td { class: "num",
                                    {hist(g, |h| model::share_of_window(&h.t, h.col(M::held(i)))).flatten().map_or("—".into(), |p| format!("{p:.1}%"))} }
                            }
                        }
                    }
                }
            }
            p { class: "note", "How long the driver kept the clocks below what they could reach, and why. A growing power or thermal share under load means the GPU could run faster with more power or cooling." }
        }
        div { class: "charts",
            Chart { g, title: "Graphics & SM clocks", unit: " MHz",
                top: info(g, |i| i.max_clk[0].map(|c| model::nice_max(c as f32))).flatten(),
                lines: vec![line(M::ClkGfx, "Graphics", "--c1"), line(M::ClkSm, "SM", "--c6")] }
            Chart { g, title: "Memory clock", unit: " MHz",
                top: info(g, |i| i.max_clk[2].map(|c| model::nice_max(c as f32))).flatten(),
                lines: vec![line(M::ClkMem, "Memory", "--c2")] }
            Chart { g, title: "Power", unit: " W", digits: 1,
                lines: vec![line(M::Power, "Draw", "--c4"), line(M::Limit, "Limit", "--c-limit")] }
            Chart { g, title: "PCIe traffic", unit: " MB/s", digits: 1,
                lines: vec![line(M::Rx, "To GPU (RX)", "--c2"), line(M::Tx, "From GPU (TX)", "--c1")] }
        }
        div { class: "cols",
            Panel { title: "Power",
                Meter { label: "Draw against the enforced limit", value: at(g, |s| s.power_pct().unwrap_or(0.0)).unwrap_or(0.0),
                    text: at(g, |s| format!("{} / {}", model::opt(s.power, model::watts), model::opt(s.power_enforced.or(s.power_limit), model::watts))).unwrap_or_default(),
                    tone: at(g, |s| tone(s.power_pct().unwrap_or(0.0), 90.0, 99.0)).unwrap_or("ok") }
                Kv { rows: vec![
                    ("Limit set", at(g, |s| model::opt(s.power_limit, model::watts)).unwrap_or_default()),
                    ("Limit enforced", at(g, |s| model::opt(s.power_enforced, model::watts)).unwrap_or_default()),
                    ("Default limit", info(g, |i| model::opt(i.power_default, model::watts)).unwrap_or_default()),
                    ("Allowed range", info(g, |i| format!("{} – {}", model::opt(i.power_min, model::watts), model::opt(i.power_max, model::watts))).unwrap_or_default()),
                ] }
            }
            Panel { title: "PCIe link",
                Meter { label: "Link generation now / max",
                    value: share(at(g, |s| s.pcie_gen).flatten(), info(g, |i| i.pcie_max_gen).flatten()),
                    text: format!("{} / {}", at(g, |s| model::link(s.pcie_gen, s.pcie_width)).unwrap_or_default(),
                        info(g, |i| model::link(i.pcie_max_gen, i.pcie_max_width)).unwrap_or_default()),
                    tone: "info" }
                Kv { rows: vec![
                    ("Max bandwidth (each way)", info(g, |i| match (i.pcie_max_speed, i.pcie_max_width) {
                        (Some(s), Some(w)) => format!("{:.1} GB/s", model::pcie_bw(s, w)),
                        _ => "—".into(),
                    }).unwrap_or_default()),
                    ("To GPU (RX)", at(g, |s| model::opt(s.pcie_rx, model::rate)).unwrap_or_default()),
                    ("From GPU (TX)", at(g, |s| model::opt(s.pcie_tx, model::rate)).unwrap_or_default()),
                    ("Replays (link errors fixed)", at(g, |s| model::opt(s.pcie_replays, |r| r.to_string())).unwrap_or_default()),
                ] }
                p { class: "note", "An idle GPU drops to a slower link to save power: Gen 1 at rest is normal." }
            }
        }
        div { class: "cols",
            Panel { title: "Video engines",
                div { class: "rows",
                    Meter { label: "Encoder (NVENC)", value: at(g, |s| s.util_enc.unwrap_or(0) as f64).unwrap_or(0.0),
                        text: at(g, |s| model::opt(s.util_enc, |v| format!("{v}%"))).unwrap_or_default(), tone: "info" }
                    Meter { label: "Decoder (NVDEC)", value: at(g, |s| s.util_dec.unwrap_or(0) as f64).unwrap_or(0.0),
                        text: at(g, |s| model::opt(s.util_dec, |v| format!("{v}%"))).unwrap_or_default(), tone: "info" }
                }
                Kv { rows: vec![
                    ("Encoder sessions", at(g, |s| model::opt(s.enc_sessions, |v| v.to_string())).unwrap_or_default()),
                    ("Average encode FPS", at(g, |s| model::opt(s.enc_fps, |v| v.to_string())).unwrap_or_default()),
                    ("Average encode latency", at(g, |s| model::opt(s.enc_latency, |v| format!("{v} µs"))).unwrap_or_default()),
                ] }
            }
            Chart { g, title: "Video engines", unit: "%", top: Some(100.0f32),
                lines: vec![line(M::Enc, "Encoder", "--c3"), line(M::Dec, "Decoder", "--c4")] }
        }
    }
}
