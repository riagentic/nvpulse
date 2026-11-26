//! The app's own settings, in a dialog: how often to read, how much to
//! keep, units, theme, the temperature alert.
use super::SETTINGS;
use crate::prefs::{INTERVALS, PrefsCalls as _, Ui, WINDOWS, part};
use aio::kit::{Field, Modal, Opt, Select, Switch, Tone, toast};
use aio::ui::prelude::*;

fn window_label(s: u32) -> String {
    match s / 60 {
        1 => "1 minute".into(),
        m if m < 60 => format!("{m} minutes"),
        _ => format!("{} hour", s / 3600),
    }
}

#[component]
pub fn Settings() -> View {
    let interval = part(|p| &p.interval_ms);
    let window = part(|p| &p.window_s);
    let f = part(|p| &p.fahrenheit);
    let light = part(|p| &p.light);
    let alert = part(|p| &p.alert_temp);
    let currency = part(|p| &p.currency);
    let price = part(|p| &p.price_milli);
    let shown_price = move || if price.get() == 0 { String::new() } else { format!("{}", price.get() as f64 / 1000.0) };
    rsx! {
        Modal { open: SETTINGS.get(), title: "Settings", onclose: move |_| SETTINGS.set(false),
            footer: rsx! { button { class: "btn primary", "data-t": "close-settings", onclick: move |_| SETTINGS.set(false), "Done" } },
            div { class: "settings",
                Field { label: "Read the GPUs every", hint: "Faster shows more detail and costs a little CPU.",
                    Select { "data-t": "interval", value: interval.get().to_string(),
                        onchange: move |v: String| _ = act!(set_interval(v.parse().unwrap_or(1000))),
                        options: INTERVALS.iter().map(|ms| Opt { label: if *ms < 1000 { format!("{ms} ms") } else { format!("{} s", ms / 1000) }, ..Opt::from(ms.to_string().as_str()) }).collect::<Vec<_>>() }
                }
                Field { label: "Charts show the last",
                    Select { "data-t": "window", value: window.get().to_string(),
                        onchange: move |v: String| _ = act!(set_window(v.parse().unwrap_or(300))),
                        options: WINDOWS.iter().map(|s| Opt { label: window_label(*s), ..Opt::from(s.to_string().as_str()) }).collect::<Vec<_>>() }
                }
                Field { label: "Warn me at",
                    hint: "A banner shows when a GPU reaches this temperature.",
                    div { class: "range",
                        input { r#type: "range", "data-t": "alert", aria_label: "Alert temperature", min: "40", max: "110", step: "1", value: "{alert}",
                            oninput: move |e| _ = act!(set_alert(e.value().parse().unwrap_or(85))) }
                        b { class: "mono", {super::deg(alert.get())} }
                    }
                }
                Field { label: "Electricity price, a kWh", hint: "Shows what the GPUs' energy costs. Empty: off.",
                    div { class: "price",
                        input { onkeydown: |e| aio::kit::field_key(&e), class: "search", "data-t": "price", aria_label: "Price a kWh", inputmode: "decimal", placeholder: "0.30",
                            value: shown_price(),
                            onchange: move |e| match crate::model::parse_price(&e.value()).or(e.value().trim().is_empty().then_some(0)) {
                                Some(m) => _ = act!(set_price(m, currency.get())),
                                None => _ = toast("A price is a number like 0.30", Tone::Error),
                            } }
                        input { onkeydown: |e| aio::kit::field_key(&e), class: "search", "data-t": "currency", aria_label: "Currency", placeholder: "€", maxlength: "4",
                            value: "{currency}", onchange: move |e| _ = act!(set_price(price.get(), e.value())) }
                    }
                }
                Switch { "data-t": "notify", label: "Desktop notifications (alerts, GPU errors)", checked: part(|p| &p.notify).get(),
                    onchange: move |on| _ = act!(set_notify(on)) }
                Switch { "data-t": "fahrenheit", label: "Fahrenheit", checked: f.get(), onchange: move |on| _ = act!(set_fahrenheit(on)) }
                Switch { "data-t": "light", label: "Light theme", checked: light.get(), onchange: move |on| _ = act!(set_light(on)) }
                div { class: "keys-help",
                    h4 { "Keys" }
                    p { kbd { "1" } "–" kbd { "9" } " pages · " kbd { "0" } " all GPUs · " kbd { "[" } " " kbd { "]" } " previous / next GPU · " kbd { "P" } " pause · " kbd { "," } " settings" }
                }
                p { class: "note", "data-t": "trademarks", "NVIDIA, CUDA and GeForce are trademarks of NVIDIA Corporation. nvpulse is not affiliated with or endorsed by NVIDIA." }
            }
        }
    }
}
