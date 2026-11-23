//! Everything at a glance: six gauges, the six charts that matter, the
//! busiest processes.
use super::widgets::{Chart, Gauge, line, tone};
use super::{deg, share, temp_tone};
use crate::live::{at, info};
use crate::model::{self, M};
use aio::ui::prelude::*;

#[component]
pub fn Overview(g: u32) -> View {
    let gib = info(g, |i| i.mem_total as f32 / (1u64 << 30) as f32);
    let temp_marks = move || {
        info(g, |i| {
            [(i.t_slowdown, "slowdown"), (i.t_gpu_max, "max")]
                .into_iter()
                .filter_map(|(v, n)| v.map(|v| (v as f32, format!("{n} {v}°C"))))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
    };
    rsx! {
        div { class: "gauges",
            Gauge { label: "GPU load", value: at(g, |s| s.util_gpu.unwrap_or(0) as f64).unwrap_or(0.0),
                text: at(g, |s| model::opt(s.util_gpu, |v| format!("{v}%"))).unwrap_or_default(),
                sub: at(g, |s| format!("memory ctl {}", model::opt(s.util_mem, |v| format!("{v}%")))).unwrap_or_default(),
                tone: at(g, |s| tone(s.util_gpu.unwrap_or(0) as f64, 80.0, 98.0)).unwrap_or("ok") }
            Gauge { label: "VRAM", value: at(g, |s| s.mem_pct()).unwrap_or(0.0),
                text: at(g, |s| format!("{:.0}%", s.mem_pct())).unwrap_or_default(),
                sub: at(g, |s| format!("{} of {}", model::bytes(s.mem_used + s.mem_reserved), model::bytes(s.mem_total()))).unwrap_or_default(),
                tone: at(g, |s| tone(s.mem_pct(), 80.0, 95.0)).unwrap_or("ok") }
            Gauge { label: "Temperature",
                value: share(at(g, |s| s.temp).flatten(), info(g, |i| i.t_slowdown.or(Some(100))).flatten()),
                text: at(g, |s| s.temp.map(deg)).flatten().unwrap_or("—".into()),
                sub: info(g, |i| i.t_slowdown.map(|t| format!("slowdown at {}", deg(t)))).flatten().unwrap_or_default(),
                tone: temp_tone(g) }
            Gauge { label: "Power", value: at(g, |s| s.power_pct().unwrap_or(0.0)).unwrap_or(0.0),
                text: at(g, |s| s.power.map(model::watts)).flatten().unwrap_or("—".into()),
                sub: at(g, |s| s.power_enforced.or(s.power_limit).map(|l| format!("limit {}", model::watts(l)))).flatten().unwrap_or_default(),
                tone: at(g, |s| tone(s.power_pct().unwrap_or(0.0), 90.0, 99.0)).unwrap_or("ok") }
            Gauge { label: "Fan", value: at(g, |s| s.fan_avg().unwrap_or(0) as f64).unwrap_or(0.0),
                text: at(g, |s| s.fan_avg().map(|f| format!("{f}%"))).flatten().unwrap_or("passive".into()),
                sub: at(g, |s| s.fan_rpm.first().map(|r| format!("{r} RPM"))).flatten().unwrap_or_default(),
                tone: at(g, |s| tone(s.fan_avg().unwrap_or(0) as f64, 75.0, 95.0)).unwrap_or("ok") }
            Gauge { label: "Clock", value: share(at(g, |s| s.clk[0]).flatten(), info(g, |i| i.max_clk[0]).flatten()),
                text: at(g, |s| model::opt(s.clk[0], |c| format!("{c}"))).unwrap_or_default(),
                sub: info(g, |i| model::opt(i.max_clk[0], |c| format!("MHz · max {c}"))).unwrap_or_default(),
                tone: "info" }
        }
        div { class: "charts",
            Chart { g, title: "Utilization", unit: "%", top: Some(100.0f32),
                lines: vec![line(M::Gpu, "GPU", "--c1"), line(M::MemCtl, "Memory ctl", "--c2"), line(M::Enc, "Encoder", "--c3"), line(M::Dec, "Decoder", "--c4")] }
            Chart { g, title: "VRAM used", unit: " GiB", top: gib, digits: 2,
                lines: vec![line(M::Vram, "Used", "--c2")] }
            Chart { g, title: "Temperature", unit: "°C", marks: temp_marks(),
                lines: vec![line(M::Temp, "GPU core", "--c5")] }
            Chart { g, title: "Power", unit: " W", digits: 1,
                marks: at(g, |s| s.power_enforced.or(s.power_limit).map(|l| vec![(l as f32 / 1000.0, format!("limit {}", model::watts(l)))])).flatten().unwrap_or_default(),
                lines: vec![line(M::Power, "Draw", "--c4")] }
            Chart { g, title: "Clocks", unit: " MHz",
                top: info(g, |i| i.max_clk[0].map(|c| model::nice_max(c as f32))).flatten(),
                lines: vec![line(M::ClkGfx, "Graphics", "--c1"), line(M::ClkSm, "SM", "--c6"), line(M::ClkVideo, "Video", "--c3")] }
            Chart { g, title: "PCIe traffic", unit: " MB/s", digits: 1,
                lines: vec![line(M::Rx, "To GPU (RX)", "--c2"), line(M::Tx, "From GPU (TX)", "--c1")] }
        }
        section { class: "panel",
            header { h3 { "Busiest processes" } }
            super::processes::ProcTable { g, limit: 6 }
        }
    }
}
