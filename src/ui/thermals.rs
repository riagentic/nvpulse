//! Heat and cooling: the temperature against the GPU's own limits, each
//! fan, and how both moved.
use super::widgets::{Chart, Gauge, Kv, Meter, Panel, line, tone};
use super::{deg, share, temp_tone};
use crate::live::{at, info};
use crate::model::{self, M};
use aio::ui::prelude::*;

#[component]
pub fn Thermals(g: u32) -> View {
    let marks = move || {
        let alert = crate::prefs::part(|p| &p.alert_temp).get();
        let mut m = info(g, |i| {
            [(i.t_slowdown, "slowdown"), (i.t_shutdown, "shutdown"), (i.t_gpu_max, "max operating")]
                .into_iter()
                .filter_map(|(v, n)| v.map(|v| (v as f32, format!("{n} {}", deg(v)))))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
        m.push((alert as f32, format!("your alert {}", deg(alert))));
        m
    };
    let fans = move || at(g, |s| s.fan_pct.len()).unwrap_or(0);
    rsx! {
        div { class: "cols",
            Panel { title: "Temperature",
                div { class: "thermo",
                    Gauge { label: "GPU core",
                        value: share(at(g, |s| s.temp).flatten(), info(g, |i| i.t_shutdown.or(Some(100))).flatten()),
                        text: at(g, |s| s.temp.map(deg)).flatten().unwrap_or("—".into()),
                        sub: info(g, |i| i.t_slowdown.map(|t| to_slowdown(at(g, |s| s.temp).flatten(), t))).flatten().unwrap_or_default(),
                        tone: temp_tone(g) }
                    Kv { rows: vec![
                        ("Now", at(g, |s| model::opt(s.temp, deg)).unwrap_or_default()),
                        ("Max operating", info(g, |i| model::opt(i.t_gpu_max, deg)).unwrap_or_default()),
                        ("Slowdown", info(g, |i| model::opt(i.t_slowdown, deg)).unwrap_or_default()),
                        ("Shutdown", info(g, |i| model::opt(i.t_shutdown, deg)).unwrap_or_default()),
                        ("Memory max", info(g, |i| model::opt(i.t_mem_max, deg)).unwrap_or_default()),
                        ("Acoustic target", info(g, |i| model::opt(i.t_acoustic, |(lo, cur, hi)| format!("{} ({}–{})", deg(cur), deg(lo), deg(hi)))).unwrap_or_default()),
                        ("Lowest in view", crate::live::hist(g, |h| model::stats(h.col(M::Temp)).map(|s| deg(s.0 as u32))).flatten().unwrap_or("—".into())),
                        ("Highest in view", crate::live::hist(g, |h| model::stats(h.col(M::Temp)).map(|s| deg(s.2 as u32))).flatten().unwrap_or("—".into())),
                    ] }
                }
            }
            Panel { title: "Fans",
                if fans() == 0 {
                    p { class: "empty", "This GPU has no fan the driver controls: it is cooled by the case or the server's airflow." }
                } else {
                    div { class: "rows",
                        for f in 0..fans() {
                            Meter { key: "{f}", label: format!("Fan {f}{}", if at(g, |s| s.fan_manual.get(f) == Some(&true)).unwrap_or(false) { " · manual" } else { " · auto" }),
                                value: at(g, |s| s.fan_pct.get(f).copied().unwrap_or(0) as f64).unwrap_or(0.0),
                                text: at(g, |s| format!("{}%{}", s.fan_pct.get(f).copied().unwrap_or(0), s.fan_rpm.get(f).filter(|r| **r > 0).map(|r| format!(" · {r} RPM")).unwrap_or_default())).unwrap_or_default(),
                                mark: info(g, |i| i.fan_range.map(|r| r.0 as f64)).flatten(),
                                tone: at(g, |s| tone(s.fan_pct.get(f).copied().unwrap_or(0) as f64, 75.0, 95.0)).unwrap_or("ok") }
                        }
                    }
                    p { class: "note", {info(g, |i| model::opt(i.fan_range, |(lo, hi)| format!("The fans run between {lo}% and {hi}%; the mark is the lowest speed they spin at."))).unwrap_or_default()} }
                }
            }
        }
        div { class: "charts",
            Chart { g, title: "Temperature", unit: "°C", marks: marks(), height: 220,
                lines: vec![line(M::Temp, "GPU core", "--c5")] }
            Chart { g, title: "Fan speed", unit: "%", top: Some(100.0f32),
                lines: vec![line(M::Fan, "Fans (average)", "--c3")] }
            Chart { g, title: "Heat source: power", unit: " W", digits: 1,
                lines: vec![line(M::Power, "Draw", "--c4")] }
        }
    }
}

/// How far `now` is from the slowdown point `limit`, in the person's unit.
fn to_slowdown(now: Option<u32>, limit: u32) -> String {
    let Some(n) = now else { return "— below slowdown".into() };
    let (gap, side) = if n > limit { (n - limit, "above") } else { (limit - n, "below") };
    let gap = if super::fahrenheit() { format!("{:.0}°F", gap as f64 * 9.0 / 5.0) } else { format!("{gap}°C") };
    format!("{gap} {side} slowdown")
}
