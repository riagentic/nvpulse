//! The driver's error reports: from the kernel log (every boot) and heard
//! live while the app runs, each with what it means.
use super::widgets::Panel;
use crate::events::{merge, read_kernel_log, same_bus, xid};
use crate::live::{INFOS, LIVE_EVENTS, WATCHING, info};
use crate::model::Sev;
use aio::kit::Switch;
use aio::ui::prelude::*;

/// "2026-11-23 14:05:09", local time.
pub fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

#[component]
pub fn Events(g: u32) -> View {
    let all = signal(|| false);
    let log = resource(|| async { aio::rt().spawn_blocking(read_kernel_log).await.unwrap_or_else(|e| Err(e.to_string())) });
    let bus = info(g, |i| i.bus_id.clone()).unwrap_or_default();
    let rows = memo(move || {
        let mut v = merge(LIVE_EVENTS.get(), log.get().and_then(Result::ok).unwrap_or_default());
        v.retain(|e| all.get() || same_bus(&e.gpu, &bus) || e.gpu.is_empty());
        v
    });
    let sev_class = |code: Option<u64>| match code.map(|c| xid(c).1) {
        Some(Sev::Bad) => "chip small t-bad",
        Some(Sev::Info) => "chip small t-info",
        _ => "chip small t-warn",
    };
    rsx! {
        div { class: "toolbar",
            div { class: "chips",
                span { class: if WATCHING.get() { "chip t-ok" } else { "chip" },
                    title: "NVML tells the app of each error as it happens",
                    if WATCHING.get() { "Live watch on" } else { "Live watch off" } }
                span { class: "chip", {match log.get() {
                    None => "Reading the kernel log…".to_string(),
                    Some(Ok(_)) => "Kernel log read".to_string(),
                    Some(Err(e)) => format!("Kernel log unreadable: {e}"),
                }} }
            }
            div { class: "actions",
                if INFOS.with(Vec::len) > 1 {
                    Switch { "data-t": "events-all", label: "All GPUs", checked: all.get(), onchange: move |on| all.set(on) }
                }
                button { class: "btn", "data-t": "reload-events", onclick: move |_| log.restart(), "Reload" }
            }
        }
        Panel { title: "Errors the driver reported",
            if rows.with(Vec::is_empty) {
                p { class: "empty", "data-t": "no-events", {match log.get() {
                    Some(Ok(_)) => "No GPU errors: the kernel log has no Xid reports, and none came in since the app started. 👍",
                    None => "None came in since the app started; reading the kernel log…",
                    Some(Err(_)) => "None came in since the app started, but the kernel log couldn't be read: earlier errors may be missing.",
                }} }
            } else {
                div { class: "table-wrap",
                    table { class: "procs events", "data-t": "events",
                        thead { tr { th { "When" } th { "GPU" } th { "Error" } th { "What it means" } th { "Driver said" } th { "From" } } }
                        tbody {
                            for (i, e) in rows.get().into_iter().enumerate() {
                                tr { key: "{e.at}-{i}",
                                    td { class: "mono", {when(e.at)} }
                                    td { class: "mono", "{e.gpu}" }
                                    td { span { class: sev_class(e.code), "{e.kind}" } }
                                    td { {xid(e.code.unwrap_or(0)).0} }
                                    td { class: "cmd mono", title: "{e.said}", "{e.said}" }
                                    td { class: "muted", "{e.source}" }
                                }
                            }
                        }
                    }
                }
            }
        }
        p { class: "note",
            "An Xid is the driver's error number. Application bugs (13, 31, 43, 45) are common and harmless to the GPU. "
            "Repeated hardware errors (48, 79, 94, 95, 119) point at power, cooling, the PCIe slot or a failing card."
        }
    }
}
