//! Changing the GPU: power limit, persistence, clock locks, compute mode,
//! fans and offsets. Each change shows its exact command first, asks for
//! the password through the desktop when it needs root, and is logged.
use super::widgets::Panel;
use crate::live::{INFOS, at, info};
use crate::model;
use crate::prefs::{PrefsCalls as _, Ui, part};
use crate::tune::{self, Op, compute_mode_name};
use aio::kit::{Opt, Select, Switch, Tone, toast};
use aio::ui::prelude::*;

/// A change is running (the password dialog may be open).
static BUSY: Global<bool> = Global::new(|| false);

/// nvidia-settings numbers fans across all GPUs: GPU `g`'s are after the others'.
fn fans_of(g: u32) -> std::ops::Range<u32> {
    INFOS.with(|v| {
        let start: u32 = v.iter().take(g as usize).map(|i| i.fans).sum();
        start..start + v.get(g as usize).map_or(0, |i| i.fans)
    })
}

/// Check `op`, run it off the UI thread, say how it went and log it.
fn apply(g: u32, op: Op) {
    let Some(gpu) = INFOS.with(|v| v.get(g as usize).cloned()) else { return };
    if let Err(e) = op.check(&gpu) {
        toast(e, Tone::Error);
        return;
    }
    BUSY.set(true);
    let fans = fans_of(g);
    spawn_forever(async move {
        let what = op.label();
        let done = aio::rt().spawn_blocking(move || tune::run(&op, g, fans)).await.unwrap_or_else(|e| Err(e.to_string()));
        match &done {
            Ok(_) => _ = toast(format!("{what}: done"), Tone::Success),
            Err(e) => _ = toast(format!("{what}: {e}"), Tone::Error),
        }
        let (ok, said) = match done {
            Ok(s) => (true, s),
            Err(e) => (false, e),
        };
        _ = act!(record(g, what, ok, said));
        BUSY.set(false);
    });
}

/// The command a change runs, as typed.
#[component]
fn Cmd(g: u32, op: Prop<Op>) -> View {
    rsx! {
        code { class: "cmd-line", {let (who, argv) = op.get().command(g, fans_of(g)); tune::shell_line(who, &argv)} }
    }
}

fn num(s: &str) -> Option<u32> {
    s.trim().parse().ok()
}

#[component]
pub fn Tuning(g: u32) -> View {
    let gpu = INFOS.with(|v| v.get(g as usize).cloned()).unwrap_or_default();
    let (pmin, pmax) = (gpu.power_min.unwrap_or(0) / 1000, gpu.power_max.unwrap_or(0) / 1000);
    let watts = signal(|| at(g, |s| s.power_limit.unwrap_or(0) / 1000).unwrap_or(pmax));
    let clocks = |v: &[u32], max: Option<u32>| (v.iter().min().copied().unwrap_or(0), v.iter().max().copied().or(max).unwrap_or(0));
    let (gmin, gmax) = clocks(&gpu.gfx_clocks, gpu.max_clk[0]);
    let (mmin, mmax) = clocks(&gpu.mem_clocks, gpu.max_clk[2]);
    let glo = signal(move || gmin.to_string());
    let ghi = signal(move || gmax.to_string());
    let mlo = signal(move || mmin.to_string());
    let mhi = signal(move || mmax.to_string());
    let mode = signal(move || {
        let now = at(g, |s| s.compute_mode).flatten().unwrap_or("Default");
        [0u32, 2, 3].into_iter().find(|m| compute_mode_name(*m) == now).unwrap_or(0).to_string()
    });
    let (fmin, fmax) = gpu.fan_range.unwrap_or((0, 100));
    let fan = signal(move || at(g, |s| s.fan_avg().unwrap_or(fmin)).unwrap_or(fmin).max(fmin));
    let goff = signal(|| at(g, |s| s.offset[0].unwrap_or(0)).unwrap_or(0).to_string());
    let moff = signal(|| at(g, |s| s.offset[1].unwrap_or(0)).unwrap_or(0).to_string());
    let off = move |s: Signal<String>| s.with(|v| v.trim().parse::<i32>().unwrap_or(0));
    let busy = move || BUSY.get();
    let lock_gpu = move || match (num(&glo.read()), num(&ghi.read())) {
        (Some(a), Some(b)) => Op::LockGpu(a, b),
        _ => Op::ResetGpu,
    };
    let lock_mem = move || match (num(&mlo.read()), num(&mhi.read())) {
        (Some(a), Some(b)) => Op::LockMem(a, b),
        _ => Op::ResetMem,
    };
    rsx! {
        div { class: "alert t-info",
            b { "Careful: " }
            "these change how the GPU runs until the next reboot (persistence and compute mode until the driver reloads). "
            "Driver settings need administrator rights: your desktop will ask for your password."
        }
        div { class: "tune-grid",
            Panel { title: "Power limit",
                div { class: "range",
                    input { r#type: "range", "data-t": "power-range", aria_label: "Power limit in watts", min: "{pmin}", max: "{pmax}", step: "1",
                        value: "{watts}", oninput: move |e| watts.set(num(&e.value()).unwrap_or(pmax)) }
                    b { class: "mono", "{watts} W" }
                }
                p { class: "muted", {format!("Allowed {pmin}–{pmax} W · default {} · now {}",
                    model::opt(gpu.power_default, model::watts), at(g, |s| model::opt(s.power_limit, model::watts)).unwrap_or_default())} }
                Cmd { g, op: Op::PowerLimit(watts.get()) }
                div { class: "actions",
                    button { class: "btn primary", "data-t": "apply-power", disabled: busy() || pmax == 0,
                        onclick: move |_| apply(g, Op::PowerLimit(watts.get())), "Apply" }
                    button { class: "btn", disabled: busy() || gpu.power_default.is_none(),
                        onclick: move |_| {
                            let d = info(g, |i| i.power_default.unwrap_or(0) / 1000).unwrap_or(0);
                            watts.set(d);
                            apply(g, Op::PowerLimit(d));
                        },
                        "Back to default" }
                }
            }
            Panel { title: "Persistence mode",
                p { class: "muted", "Keeps the driver loaded with no program running: faster starts, steady clocks, a few watts more at rest." }
                Switch { "data-t": "persistence", label: "Keep the driver loaded", disabled: busy(),
                    checked: at(g, |s| s.persistence == Some(true)).unwrap_or(false),
                    onchange: move |on| apply(g, Op::Persistence(on)) }
                Cmd { g, op: Op::Persistence(!at(g, |s| s.persistence == Some(true)).unwrap_or(false)) }
            }
            Panel { title: "Lock GPU clocks",
                p { class: "muted", {format!("Hold the graphics clock in a range ({gmin}–{gmax} MHz). Steady clocks for benchmarks, cooler and quieter capped low.")} }
                div { class: "pair",
                    label { "Lowest" input { r#type: "number", "data-t": "gpu-lo", value: "{glo}", oninput: move |e| glo.set(e.value()) } }
                    label { "Highest" input { r#type: "number", "data-t": "gpu-hi", value: "{ghi}", oninput: move |e| ghi.set(e.value()) } }
                }
                Cmd { g, op: lock_gpu() }
                div { class: "actions",
                    button { class: "btn primary", disabled: busy(), onclick: move |_| apply(g, lock_gpu()), "Lock" }
                    button { class: "btn", disabled: busy(), onclick: move |_| apply(g, Op::ResetGpu), "Unlock" }
                }
            }
            Panel { title: "Lock memory clocks",
                p { class: "muted", {format!("Hold the memory clock in a range ({mmin}–{mmax} MHz).")} }
                div { class: "pair",
                    label { "Lowest" input { r#type: "number", value: "{mlo}", oninput: move |e| mlo.set(e.value()) } }
                    label { "Highest" input { r#type: "number", value: "{mhi}", oninput: move |e| mhi.set(e.value()) } }
                }
                Cmd { g, op: lock_mem() }
                div { class: "actions",
                    button { class: "btn primary", disabled: busy(), onclick: move |_| apply(g, lock_mem()), "Lock" }
                    button { class: "btn", disabled: busy(), onclick: move |_| apply(g, Op::ResetMem), "Unlock" }
                }
            }
            Panel { title: "Compute mode",
                p { class: "muted", {format!("Now: {}. Who may run CUDA work on this GPU.", at(g, |s| s.compute_mode.unwrap_or("—")).unwrap_or("—"))} }
                Select { "data-t": "compute-mode", aria_label: "Compute mode", value: mode.get(), onchange: move |v| mode.set(v),
                    options: [0u32, 2, 3].into_iter().map(|m| Opt { label: compute_mode_name(m).into(), ..Opt::from(m.to_string().as_str()) }).collect::<Vec<_>>() }
                Cmd { g, op: Op::ComputeMode(num(&mode.read()).unwrap_or(0)) }
                div { class: "actions",
                    button { class: "btn primary", disabled: busy(), onclick: move |_| apply(g, Op::ComputeMode(num(&mode.read()).unwrap_or(0))), "Apply" }
                }
            }
            Panel { title: "Fans",
                if gpu.fans == 0 {
                    p { class: "empty", "No fan the driver controls." }
                } else {
                    div { class: "range",
                        input { r#type: "range", "data-t": "fan-range", aria_label: "Fan speed in percent", min: "{fmin}", max: "{fmax}", step: "1", value: "{fan}",
                            oninput: move |e| fan.set(num(&e.value()).unwrap_or(fmin)) }
                        b { class: "mono", "{fan}%" }
                    }
                    p { class: "muted", "Needs X11 and Coolbits (bit 4) in the X config. A fixed speed stays until you set Automatic." }
                    Cmd { g, op: Op::Fan(Some(fan.get())) }
                    div { class: "actions",
                        button { class: "btn primary", disabled: busy(), onclick: move |_| apply(g, Op::Fan(Some(fan.get()))), "Fix speed" }
                        button { class: "btn", disabled: busy(), onclick: move |_| apply(g, Op::Fan(None)), "Automatic" }
                    }
                }
            }
            Panel { title: "Clock offsets",
                p { class: "muted", "Overclock or underclock every performance level. Needs X11 and Coolbits (bit 8). Raise in small steps and test." }
                div { class: "pair",
                    label { "Graphics (MHz)" input { r#type: "number", step: "15", value: "{goff}", oninput: move |e| goff.set(e.value()) } }
                    label { "Memory (MHz)" input { r#type: "number", step: "50", value: "{moff}", oninput: move |e| moff.set(e.value()) } }
                }
                Cmd { g, op: Op::Offsets(off(goff), off(moff)) }
                div { class: "actions",
                    button { class: "btn primary", disabled: busy(), onclick: move |_| apply(g, Op::Offsets(off(goff), off(moff))), "Apply" }
                    button { class: "btn", disabled: busy(), onclick: move |_| { goff.set("0".into()); moff.set("0".into()); apply(g, Op::Offsets(0, 0)) }, "Reset to 0" }
                }
            }
        }
        Changes {}
    }
}

/// The log of changes made from the app, newest first.
#[component]
fn Changes() -> View {
    let changes = part(|p| &p.changes);
    rsx! {
        section { class: "panel",
            header {
                h3 { "Change log" }
                if !changes.with(Vec::is_empty) {
                    button { class: "link-btn", "data-t": "clear-log", onclick: move |_| _ = act!(clear_changes()), "Clear" }
                }
            }
            if changes.with(Vec::is_empty) {
                p { class: "empty", "Nothing changed yet. Every change made here is listed with what the driver said." }
            } else {
                ul { class: "log",
                    for (i, c) in changes.get().into_iter().enumerate() {
                        li { key: "{c.at}-{i}", class: if c.ok { "ok" } else { "bad" },
                            span { class: "mono muted", {when(c.at)} }
                            span { class: "chip small", "GPU {c.gpu}" }
                            b { "{c.what}" }
                            span { class: "said", title: "{c.said}", "{c.said}" }
                        }
                    }
                }
            }
        }
    }
}

/// "2026-11-23 14:05:09" in local time.
fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}
