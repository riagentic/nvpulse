//! The saved history: a minute's averages per row, up to 30 days, drawn
//! with the live charts; and both histories as CSV.
use super::widgets::{Chart, line};
use crate::archive::{self, KEEP_DAYS};
use crate::live::{ARCHIVE, hist, info};
use crate::model::{History, M};
use aio::kit::{Opt, Select, Tone, toast};
use aio::ui::prelude::*;

const RANGES: [(&str, &str, i64); 4] = [("6h", "6 hours", 6), ("24h", "24 hours", 24), ("7d", "7 days", 24 * 7), ("30d", "30 days", 24 * KEEP_DAYS)];

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Ask where to save `text` (suggesting `name`), then write it there.
fn save(name: String, text: String) {
    spawn_forever(async move {
        let ask = aio_shell::page::Save {
            title: "Export as CSV".into(),
            suggest: Some(name),
            filters: vec![("CSV".into(), vec!["csv".into()])],
        };
        match aio_shell::page::save(&ask).await {
            Ok(Some(path)) => {
                let to = path.clone();
                match aio::rt().spawn_blocking(move || std::fs::write(to, text)).await.map_err(std::io::Error::other).and_then(|r| r) {
                    Ok(()) => _ = toast(format!("Saved {path}"), Tone::Success),
                    Err(e) => _ = toast(format!("Could not write {path}: {e}"), Tone::Error),
                }
            }
            Ok(None) => {}
            Err(e) => _ = toast(format!("No save dialog: {e}"), Tone::Error),
        }
    });
}

#[component]
pub fn HistoryPage(g: u32) -> View {
    let range = signal(|| "24h".to_string());
    let uuid = info(g, |i| i.uuid.clone()).unwrap_or_default();
    let hours = move || RANGES.iter().find(|r| r.0 == range.read().as_str()).map_or(24, |r| r.2);
    let id = uuid.clone();
    let rows = resource(move || {
        let (gpu, since) = (id.clone(), now_ms() - hours() * 3_600_000);
        async move { archive::read(gpu, since).await }
    });
    effect(move || ARCHIVE.set(rows.get().and_then(Result::ok).map_or_else(History::default, |r| archive::history(&r))));
    let count = move || rows.get().and_then(Result::ok).map_or(0, |r| r.len());
    let live_id = uuid.clone();
    rsx! {
        div { class: "toolbar",
            div { class: "actions",
                Select { "data-t": "range", aria_label: "History range", value: range.get(), onchange: move |v| range.set(v),
                    options: RANGES.iter().map(|r| Opt { label: format!("Last {}", r.1), ..Opt::from(r.0) }).collect::<Vec<_>>() }
                span { class: "muted", {match rows.get().filter(|_| !rows.pending()) {
                    None => "Reading…".to_string(),
                    Some(Err(e)) => format!("Can't read the history: {e}"),
                    Some(Ok(r)) => {
                        let wh = archive::energy_wh(&r);
                        let cost = super::price(wh).map(|c| format!(", {c}")).unwrap_or_default();
                        format!("{} minutes recorded · {}{}", r.len(), crate::model::energy((wh * 3_600_000.0) as u64), cost)
                    }
                }} }
            }
            div { class: "actions",
                button { class: "btn", "data-t": "export-range", disabled: count() == 0 || rows.pending(),
                    onclick: move |_| {
                        let text = archive::csv(&rows.get().and_then(Result::ok).unwrap_or_default());
                        save(format!("gpu{g}-history-{}.csv", range.get()), text);
                    },
                    "Export this range (CSV)" }
                button { class: "btn", "data-t": "export-live",
                    onclick: move |_| {
                        let text = hist(g, |h| archive::csv_live(&live_id, h)).unwrap_or_default();
                        save(format!("gpu{g}-live.csv"), text);
                    },
                    "Export the live window (CSV)" }
                button { class: "btn", onclick: move |_| rows.restart(), "Reload" }
            }
        }
        if count() < 2 {
            p { class: "empty", "data-t": "no-history",
                "The history fills in as nvpulse runs: one row of averages a minute, kept 30 days. Leave it in the tray to record." }
        } else {
            div { class: "charts",
                Chart { g, archive: true, title: "GPU load", unit: "%", top: Some(100.0f32), lines: vec![line(M::Gpu, "GPU", "--c1"), line(M::SmActive, "SM activity", "--c6"), line(M::MemCtl, "Memory ctl", "--c2")] }
                Chart { g, archive: true, title: "Temperature", unit: "°C", lines: vec![line(M::Temp, "GPU core", "--c5")] }
                Chart { g, archive: true, title: "Fan speed", unit: "%", top: Some(100.0f32), lines: vec![line(M::Fan, "Fans", "--c3")] }
                Chart { g, archive: true, title: "Power", unit: " W", digits: 1, lines: vec![line(M::Power, "Draw", "--c4")] }
                Chart { g, archive: true, title: "VRAM in use", unit: " GiB", digits: 2, lines: vec![line(M::Vram, "Used", "--c2")] }
                Chart { g, archive: true, title: "Graphics clock", unit: " MHz", lines: vec![line(M::ClkGfx, "Graphics", "--c1")] }
            }
        }
        p { class: "note", "Averages per minute while the app ran; minutes it was closed are left out, so the charts join across them. Times in CSV are UTC." }
    }
}
