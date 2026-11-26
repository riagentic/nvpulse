//! What the GPU is, every fact the driver gives, grouped; and the whole
//! report as text to copy.
use super::widgets::{Kv, Panel};
use crate::live::{SYSTEM, at, info};
use crate::model::{self, Info, Sample, System};
use aio::kit::{Tone, toast};
use aio::ui::prelude::*;

type Rows = Vec<(&'static str, String)>;

fn yes(v: Option<bool>) -> String {
    model::opt(v, |b| if b { "yes".into() } else { "no".into() })
}

fn text(s: &str) -> String {
    if s.is_empty() { "—".into() } else { s.to_string() }
}

/// The groups of facts, by name.
pub fn groups(i: &Info, s: &Sample, sys: &System, fahrenheit: bool) -> Vec<(&'static str, Rows)> {
    let deg = |t: u32| model::temp(t, fahrenheit);
    let n = |v: Option<u32>| model::opt(v, |v| v.to_string());
    let mhz = |v: Option<u32>| model::opt(v, |v| format!("{v} MHz"));
    vec![
        ("Identity", vec![
            ("Name", text(&i.name)),
            ("Brand", text(&i.brand)),
            ("Architecture", text(&i.arch)),
            ("Index", i.index.to_string()),
            ("UUID", text(&i.uuid)),
            ("Serial", text(&i.serial)),
            ("Board part number", text(&i.part_number)),
            ("Multi-GPU board", yes(i.multi_gpu_board)),
        ]),
        ("Compute", vec![
            ("CUDA compute capability", text(&i.compute_cap)),
            ("CUDA cores", n(i.cores)),
            ("Compute mode", s.compute_mode.unwrap_or("—").into()),
            ("Persistence mode", yes(s.persistence)),
            ("Display attached", yes(s.display_active)),
        ]),
        ("Memory", vec![
            ("VRAM", model::bytes(i.mem_total)),
            ("Bus width", model::opt(i.bus_width, |b| format!("{b} bit"))),
            ("BAR1 aperture", model::opt(i.bar1_total, model::bytes)),
            ("ECC", yes(i.ecc)),
            ("Max memory clock", mhz(i.max_clk[2])),
            ("Memory clocks offered", i.mem_clocks.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", ")),
        ]),
        ("Clocks", vec![
            ("Max graphics", mhz(i.max_clk[0])),
            ("Max SM", mhz(i.max_clk[1])),
            ("Max video", mhz(i.max_clk[3])),
            ("Graphics clocks offered", match (i.gfx_clocks.iter().min(), i.gfx_clocks.iter().max()) {
                (Some(lo), Some(hi)) => format!("{lo}–{hi} MHz, {} steps", i.gfx_clocks.len()),
                _ => "—".into(),
            }),
        ]),
        ("PCI", vec![
            ("Bus ID", text(&i.bus_id)),
            ("Device ID", text(&i.pci_id)),
            ("Subsystem ID", text(&i.subsys_id)),
            ("Max link", model::link(i.pcie_max_gen, i.pcie_max_width)),
            ("Link now", model::link(s.pcie_gen, s.pcie_width)),
            ("Max lane rate", model::opt(i.pcie_max_speed, |v| format!("{v} MT/s"))),
            ("IRQ", n(i.irq)),
            ("NUMA node", n(i.numa)),
            ("Device minor (/dev/nvidiaN)", n(i.minor)),
        ]),
        ("Power & thermal limits", vec![
            ("Power limit range", format!("{} – {}", model::opt(i.power_min, model::watts), model::opt(i.power_max, model::watts))),
            ("Default power limit", model::opt(i.power_default, model::watts)),
            ("Slowdown", model::opt(i.t_slowdown, deg)),
            ("Shutdown", model::opt(i.t_shutdown, deg)),
            ("Max operating", model::opt(i.t_gpu_max, deg)),
            ("Fans", i.fans.to_string()),
        ]),
        ("Firmware & driver", vec![
            ("VBIOS", text(&i.vbios)),
            ("InfoROM image", text(&i.inforom)),
            ("GSP firmware", text(&i.gsp)),
            ("Driver", text(&sys.driver)),
            ("CUDA driver API", text(&sys.cuda)),
            ("NVML", text(&sys.nvml)),
        ]),
    ]
}

/// Rows that name this one card, left out of a report meant for others.
const PRIVATE: [&str; 2] = ["UUID", "Serial"];

/// The groups as plain text, for a bug report or a forum post (without the card's serial and UUID).
pub fn report(groups: &[(&'static str, Rows)]) -> String {
    let mut out = String::new();
    for (name, rows) in groups {
        out.push_str(&format!("## {name}\n"));
        for (k, v) in rows.iter().filter(|(k, _)| !PRIVATE.contains(k)) {
            out.push_str(&format!("{k:<28} {v}\n"));
        }
        out.push('\n');
    }
    out
}

#[component]
pub fn Hardware(g: u32) -> View {
    let all = memo(move || {
        let sys = SYSTEM.with(Clone::clone);
        info(g, |i| at(g, |s| groups(i, s, &sys, super::fahrenheit()))).flatten().unwrap_or_default()
    });
    rsx! {
        div { class: "toolbar",
            span { class: "muted", "Everything the driver tells about this GPU." }
            button { class: "btn", "data-t": "copy-report",
                onclick: move |_| {
                    let text = report(&all.get());
                    let js = format!("navigator.clipboard.writeText({})", aio::serde_json::to_string(&text).unwrap_or_default());
                    _ = eval(&js);
                    toast("Copied the hardware report", Tone::Success);
                },
                "Copy as text"
            }
        }
        div { class: "hw-grid",
            for (name, rows) in all.get() {
                Panel { key: "{name}", title: name, Kv { rows } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_every_group_and_marks_the_unknown() {
        let i = Info { name: "GPU".into(), cores: Some(8960), ..Default::default() };
        let g = groups(&i, &Sample::default(), &System::default(), false);
        let r = report(&g);
        assert!(r.starts_with("## Identity\nName                         GPU\n"));
        assert!(r.contains("CUDA cores                   8960"));
        assert!(r.contains("Brand                        —"), "unknown shows as a dash");
        assert!(!r.contains("Serial") && !r.contains("UUID"), "nothing that names this card");
        assert_eq!(r.matches("## ").count(), g.len());
    }
}
