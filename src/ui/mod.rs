//! The window: GPUs on the left, the chosen GPU's page on the right.
mod cuda;
mod events;
mod fleet;
mod hardware;
mod history;
mod memory;
mod overview;
mod performance;
mod processes;
mod settings;
mod thermals;
mod tuning;
pub mod widgets;

use crate::live::{INFOS, PAUSED, SYSTEM, at, info, use_sampler};
use crate::model::{self, Sev, pct, throttle_reasons, throttle_worst};
use crate::prefs::{FLEET, PAGES, PrefsCalls as _, Ui, part, prefs, use_live};
use aio::kit::{EmptyState, GlobalKeys, ToastHost, use_global_key};
use aio::ui::prelude::*;
use widgets::tone;

/// Settings dialog open.
pub static SETTINGS: Global<bool> = Global::new(|| false);

/// The GPU shown: the chosen one while it exists, else the first.
fn shown() -> u32 {
    let n = INFOS.with(Vec::len) as u32;
    let g = part(|p| &p.gpu).get();
    if g < n { g } else { 0 }
}

pub fn fahrenheit() -> bool {
    part(|p| &p.fahrenheit).get()
}

pub fn deg(c: u32) -> String {
    model::temp(c, fahrenheit())
}

#[component]
pub fn App() -> View {
    use_live();
    use_sampler();
    let light = part(|p| &p.light);
    let theme = aio::kit::theme_css(aio::hue!());
    rsx! {
        style { {aio::use_css!(!light.get(), &theme; "assets/style.css")} }
        GlobalKeys {
            Keys {}
            ToastHost {}
            if SYSTEM.with(|s| s.error.is_some()) {
                div { class: "nodriver",
                    EmptyState { icon: "⚠", title: "No NVIDIA GPU to show",
                        description: SYSTEM.with(|s| s.error.clone().unwrap_or_default()),
                        action: rsx! { button { class: "btn", "data-t": "demo", onclick: |_| crate::live::start_demo(), "Show a demo with simulated GPUs" } } }
                }
            } else {
                div { class: "app",
                    Side {}
                    main { class: "main",
                        for (g, page) in [(shown(), part(|p| &p.page).get())] {
                            div { key: "{g}-{page}", class: "host",
                                if page == FLEET {
                                    fleet::Fleet {}
                                } else {
                                    Page { g, page: page.clone() }
                                }
                            }
                        }
                    }
                }
            }
            settings::Settings {}
        }
    }
}

/// Keys: 1–9 pages, 0 all GPUs, [ ] GPUs, p pauses, , settings. Not Space:
/// on a focused button it would also press the button.
#[component]
fn Keys() -> View {
    let go = |n: usize| move |_| _ = act!(show(shown(), PAGES[n].0.to_string()));
    use_global_key("1", go(0));
    use_global_key("2", go(1));
    use_global_key("3", go(2));
    use_global_key("4", go(3));
    use_global_key("5", go(4));
    use_global_key("6", go(5));
    use_global_key("7", go(6));
    use_global_key("8", go(7));
    use_global_key("9", go(8));
    use_global_key("0", |_| _ = act!(show(shown(), FLEET.to_string())));
    let step = |d: i64| {
        let n = INFOS.with(Vec::len) as i64;
        if n > 0 {
            let g = (shown() as i64 + d).rem_euclid(n) as u32;
            _ = act!(show(g, gpu_page()));
        }
    };
    use_global_key("]", move |_| step(1));
    use_global_key("[", move |_| step(-1));
    use_global_key("p", |_| PAUSED.update(|p| *p = !*p));
    use_global_key(",", |_| SETTINGS.set(true));
    rsx! {}
}

#[component]
fn Side() -> View {
    rsx! {
        aside { class: "side",
            div { class: "brand",
                svg { view_box: "0 0 32 32", class: "logo", "aria-hidden": "true",
                    rect { x: "3", y: "3", width: "26", height: "26", rx: "7" }
                    path { d: "M8 19h4l2-7 4 12 2-5h4" }
                }
                div { b { "nvpulse" } small { "NVIDIA GPUs on Linux" } }
            }
            if INFOS.with(Vec::len) > 1 {
                button { class: if part(|p| &p.page).get() == FLEET { "fleet-btn on" } else { "fleet-btn" }, "data-t": "fleet",
                    title: "Every GPU side by side (0)",
                    onclick: move |_| _ = act!(show(shown(), FLEET.to_string())),
                    "▦ All GPUs" }
            }
            nav { class: "gpus", "aria-label": "GPUs",
                for i in INFOS.with(|v| v.iter().map(|g| g.index).collect::<Vec<_>>()) {
                    GpuCard { key: "{i}", g: i }
                }
            }
            div { class: "sys",
                div { span { "Driver" } b { {SYSTEM.with(|s| s.driver.clone())} } }
                div { span { "CUDA" } b { {SYSTEM.with(|s| s.cuda.clone())} } }
                div { span { "NVML" } b { {SYSTEM.with(|s| s.nvml.clone())} } }
            }
            div { class: "side-foot",
                button { class: if PAUSED.get() { "icon-btn on" } else { "icon-btn" }, "data-t": "pause",
                    title: "Pause or resume sampling (P)",
                    onclick: move |_| PAUSED.update(|p| *p = !*p),
                    if PAUSED.get() { "▶ Resume" } else { "❚❚ Pause" }
                }
                button { class: "icon-btn", "data-t": "open-settings", title: "Settings (,)",
                    onclick: move |_| SETTINGS.set(true), "⚙ Settings" }
            }
            div { class: if PAUSED.get() { "pulse paused" } else { "pulse" },
                i {}
                span { if PAUSED.get() { "Paused" } else { "Live · every {part(|p| &p.interval_ms)} ms" } }
                if crate::live::is_demo() && !aio::paths::in_sandbox() {
                    span { class: "chip t-warn", title: "Simulated GPUs: nothing here is real, and nothing is changed", "Demo" }
                }
            }
        }
    }
}

/// A GPU in the side list: its load at a glance; a click shows it.
#[component]
fn GpuCard(g: u32) -> View {
    let util = move || at(g, |s| s.util_gpu.unwrap_or(0) as f64).unwrap_or(0.0);
    let vram = move || at(g, |s| s.mem_pct()).unwrap_or(0.0);
    rsx! {
        button { class: if shown() == g && part(|p| &p.page).get() != FLEET { "gpu-card on" } else { "gpu-card" }, "data-t": "gpu-{g}",
            onclick: move |_| _ = act!(show(g, gpu_page())),
            div { class: "gc-head",
                span { class: "gc-idx", "{g}" }
                b { {info(g, |i| i.name.replace("NVIDIA ", "")).unwrap_or_default()} }
            }
            div { class: "gc-row",
                div { class: "mini t-{tone(util(), 70.0, 95.0)}",
                    svg { view_box: "0 0 36 36",
                        circle { class: "track", cx: "18", cy: "18", r: "15", "pathLength": "100" }
                        circle { class: "fill", cx: "18", cy: "18", r: "15", "pathLength": "100",
                            "stroke-dasharray": "{util():.1} 100", transform: "rotate(-90 18 18)" }
                    }
                    span { "{util():.0}%" }
                }
                div { class: "gc-nums",
                    span { class: "t-{temp_tone(g)}", {at(g, |s| s.temp.map(deg)).flatten().unwrap_or("—".into())} }
                    span { {at(g, |s| s.power.map(model::watts)).flatten().unwrap_or("—".into())} }
                }
            }
            div { class: "gc-vram",
                div { class: "bar t-{tone(vram(), 80.0, 95.0)}", i { style: "width: {vram():.1}%" } }
                small { {at(g, |s| format!("{} / {}", model::bytes(s.mem_used + s.mem_reserved), model::bytes(s.mem_total()))).unwrap_or_default()} }
            }
        }
    }
}

/// What `wh` cost at the price set ("costs 0.60 €"); none without a price.
fn price(wh: f64) -> Option<String> {
    let p = prefs();
    model::cost(wh, p.price_milli, &p.currency).map(|c| format!("costs {c}"))
}

/// The page a GPU opens on: the one shown, or its overview after All GPUs.
fn gpu_page() -> String {
    let page = prefs().page.clone();
    if page == FLEET { "overview".into() } else { page }
}

/// A temperature's tone against the GPU's slowdown point and the alert.
pub fn temp_tone(g: u32) -> &'static str {
    let t = at(g, |s| s.temp).flatten().unwrap_or(0) as f64;
    let alert = part(|p| &p.alert_temp).get() as f64;
    let slow = info(g, |i| i.t_slowdown).flatten().map_or(alert + 10.0, |v| v as f64);
    tone(t, alert - 8.0, alert.min(slow))
}

#[component]
fn Page(g: u32, page: String) -> View {
    rsx! {
        Head { g }
        Alerts { g }
        nav { class: "tabs", role: "tablist", "aria-label": "Pages",
            for (i, (id, label)) in PAGES.iter().enumerate() {
                button { key: "{id}", role: "tab", "data-t": "tab-{id}",
                    class: if page == *id { "tab on" } else { "tab" },
                    "aria-selected": "{page == *id}",
                    onclick: move |_| _ = act!(show(g, id.to_string())),
                    "{label}"
                    if i < 9 { kbd { "{i + 1}" } }
                }
            }
        }
        div { class: "page", "data-t": "page-{page}",
            {match page.as_str() {
                "memory" => rsx! { memory::Memory { g } },
                "processes" => rsx! { processes::Processes { g } },
                "cuda" => rsx! { cuda::Cuda { g } },
                "performance" => rsx! { performance::Performance { g } },
                "thermals" => rsx! { thermals::Thermals { g } },
                "hardware" => rsx! { hardware::Hardware { g } },
                "tuning" => rsx! { tuning::Tuning { g } },
                "events" => rsx! { events::Events { g } },
                "history" => rsx! { history::HistoryPage { g } },
                _ => rsx! { overview::Overview { g } },
            }}
        }
    }
}

/// The GPU's name and what state it is in, as chips.
#[component]
fn Head(g: u32) -> View {
    let worst = move || at(g, |s| s.throttle.and_then(throttle_worst)).flatten();
    rsx! {
        header { class: "head",
            div {
                h1 { {info(g, |i| i.name.clone()).unwrap_or_default()} }
                p { class: "muted mono", {info(g, |i| format!("GPU {} · {} · {}", i.index, i.bus_id, i.uuid)).unwrap_or_default()} }
            }
            div { class: "chips",
                span { class: "chip", {info(g, |i| i.arch.clone()).unwrap_or_default()} }
                span { class: "chip", title: "Performance state: P0 is the fastest, P8 and up rest",
                    {at(g, |s| s.pstate.map(|p| format!("P{p}"))).flatten().unwrap_or("P?".into())} }
                span { class: "chip", title: "PCIe link now",
                    {at(g, |s| model::link(s.pcie_gen, s.pcie_width)).unwrap_or_default()} }
                span { class: match worst() {
                        Some(Sev::Bad) => "chip t-bad",
                        Some(Sev::Warn) => "chip t-warn",
                        Some(Sev::Info) => "chip t-info",
                        _ => "chip t-ok",
                    },
                    title: {at(g, |s| throttle_reasons(s.throttle.unwrap_or(0)).iter().map(|r| r.1).collect::<Vec<_>>().join("\n")).unwrap_or_default()},
                    {match worst() {
                        None => "Clocks free".to_string(),
                        Some(Sev::Idle) => "Idle".to_string(),
                        _ => at(g, |s| throttle_reasons(s.throttle.unwrap_or(0)).into_iter().filter(|r| r.2 != Sev::Idle).map(|r| r.0).collect::<Vec<_>>().join(" · ")).unwrap_or_default(),
                    }}
                }
                if at(g, |s| s.persistence == Some(true)).unwrap_or(false) {
                    span { class: "chip t-info", "Persistence" }
                }
                if at(g, |s| s.display_active == Some(true)).unwrap_or(false) {
                    span { class: "chip", "Display" }
                }
            }
        }
    }
}

/// Warnings that matter now: too hot, slowed by hardware.
#[component]
fn Alerts(g: u32) -> View {
    let hot = move || {
        let alert = part(|p| &p.alert_temp).get();
        at(g, |s| s.temp.filter(|t| *t >= alert)).flatten()
    };
    let hw = move || at(g, |s| s.throttle.is_some_and(|m| throttle_worst(m) == Some(Sev::Bad))).unwrap_or(false);
    let near = move || at(g, |s| s.power_pct().filter(|p| *p >= 98.0)).flatten();
    rsx! {
        if hot().is_some() {
            div { class: "alert t-bad", role: "alert", "data-t": "alert-hot",
                b { "Hot: " } "{hot().map(deg).unwrap_or_default()} is at or above your alert of {deg(part(|p| &p.alert_temp).get())}." }
        }
        if hw() {
            div { class: "alert t-bad", role: "alert",
                b { "Hardware slowdown: " } "the GPU is cutting its clocks to protect itself. Check cooling and power." }
        }
        if near().is_some() {
            div { class: "alert t-warn",
                b { "At the power limit: " } "clocks are held back by the power cap ({near().unwrap_or(0.0):.0} %)." }
        }
    }
}

/// Share of `now` in `max`, 0 when either is unknown.
pub fn share(now: Option<u32>, max: Option<u32>) -> f64 {
    match (now, max) {
        (Some(n), Some(m)) => pct(n as u64, m as u64),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aio::testing::TestUi;

    #[test]
    fn every_gpu_is_listed_and_every_page_opens() {
        let mut ui = TestUi::new(App);
        assert!(ui.present("gpu-0") && ui.present("gpu-1"), "both simulated GPUs");
        assert!(ui.present("page-overview"));
        for (id, _) in PAGES {
            ui.click(&format!("tab-{id}"));
            assert!(ui.present(&format!("page-{id}")), "{id} opens");
        }
        ui.click("fleet");
        assert!(ui.present("page-fleet") && ui.text("fleet-table").contains("Simulated GPU 1"), "both GPUs side by side");
        ui.click("gpu-0");
        assert!(ui.present("page-overview"), "a GPU opens on its overview after All GPUs");
        ui.click("gpu-1");
        ui.click("tab-memory");
        assert!(ui.text("stat-Processes").contains('1'), "GPU 1 runs one process");
        ui.expect_cell(&Ui, "GPU 1 memory kept", |p| p.gpu == 1 && p.page == "memory");
    }

    #[test]
    fn processes_filter_and_settings_change_the_period() {
        let mut ui = TestUi::new(App);
        ui.click("tab-processes");
        ui.click("all-gpus");
        assert!(ui.text("procs").contains("python3") && ui.text("procs").contains("Xorg"));
        ui.type_text("find", "pyth");
        assert!(!ui.text("procs").contains("Xorg"), "filtered out");
        ui.type_text("find", "nothing-like-this");
        assert!(ui.present("no-procs"));

        ui.click("open-settings");
        ui.select("interval", "500");
        ui.click("fahrenheit");
        ui.expect_cell(&Ui, "period and unit kept", |p| p.interval_ms == 500 && p.fahrenheit);
        ui.click("close-settings");
        ui.click("tab-thermals");
        let chart = ui.text("chart-Temperature");
        assert!(chart.contains("°F") && !chart.contains("°C"), "the chart, its axis and its marks in °F: {chart}");
    }

    #[test]
    fn keys_switch_pages_but_not_while_typing() {
        let mut ui = TestUi::new(App);
        ui.press("tab-overview", "2");
        assert!(ui.present("page-memory"), "2: Memory");
        ui.press("tab-memory", "0");
        assert!(ui.present("page-fleet"), "0: all GPUs");
        ui.press("fleet", "8");
        assert!(ui.present("page-tuning"), "8: Tuning");
        ui.type_text("profile-name", "Night 2");
        ui.press("profile-name", "3");
        assert!(ui.present("page-tuning"), "keys typed into a box stay in it");
        assert!(ui.value("profile-name").starts_with("Night 2"));
    }

    #[test]
    fn profiles_save_the_current_settings_and_demo_gpus_change_nothing() {
        let mut ui = TestUi::new(App);
        ui.click("tab-tuning");
        assert!(ui.present("preset-Stock") && ui.present("preset-Max"), "presets from the GPU's limits");
        assert!(ui.disabled("save-profile"), "no name yet");
        ui.type_text("profile-name", "Night");
        ui.click("save-profile");
        ui.expect_cell(&Ui, "a profile with the current power limit", |p| {
            p.profiles.len() == 1 && p.profiles[0].name == "Night" && p.profiles[0].ops.iter().any(|o| o.starts_with("power-limit="))
        });
        assert!(ui.text("profiles").contains("Night"));
        assert_eq!(ui.value("profile-name"), "", "the box clears");
        ui.click("preset-Quiet");
        ui.expect_cell(&Ui, "a demo GPU: nothing applied, nothing logged", |p| p.changes.is_empty());
    }

    #[test]
    fn the_cuda_page_shows_what_each_app_is_made_of_and_its_runs() {
        let mut ui = TestUi::new(App);
        ui.click("gpu-1");
        ui.press("gpu-1", "4");
        assert!(ui.present("page-cuda"), "4: CUDA");
        ui.until_contains("cuda-apps", "PyTorch");
        let apps = ui.text("cuda-apps");
        assert!(apps.contains("python3") && apps.contains("12.8.90") && apps.contains("CUDA_VISIBLE_DEVICES=1"), "{apps}");
        ui.until_contains("jobs", "done");
        assert!(ui.text("jobs").contains("python3"), "a job is named by the app seen running");

        ui.click("gpu-0");
        ui.click("tab-cuda");
        assert!(ui.present("no-cuda"), "GPU 0 runs only graphics");
        ui.until_contains("acct-off", "Turn on accounting");
        ui.click("acct-on");
        ui.expect_cell(&Ui, "a demo GPU: nothing applied, nothing logged", |p| p.changes.is_empty());
    }

    #[test]
    fn the_hot_alert_follows_the_threshold() {
        let mut ui = TestUi::new(App);
        assert!(!ui.present("alert-hot"), "the simulated GPU runs cool");
        ui.run(|| act!(set_alert(40)));
        ui.settle();
        assert!(ui.present("alert-hot"), "40 °C is below the simulated GPU's heat");
    }
}
