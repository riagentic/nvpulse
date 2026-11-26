//! Changing the GPU: power limit, persistence, clock locks, compute mode,
//! fans and offsets. Each change shows its exact command first, asks for
//! the password through the desktop (root applies it), and is logged.
use super::widgets::Panel;
use crate::live::{INFOS, at, info};
use crate::model;
use crate::prefs::{PrefsCalls as _, Ui, part};
use crate::tune::{self, Op, compute_mode_name};
use aio::kit::{Opt, Select, Switch, Tone, toast};
use aio::ui::prelude::*;

/// A change is running (the password dialog may be open).
static BUSY: Global<bool> = Global::new(|| false);
/// A change is running: buttons that start another wait.
pub(super) fn busy() -> bool {
    BUSY.get()
}

/// What is applied at boot (read again after each change).
static BOOT: Global<crate::boot::Status> = Global::new(crate::boot::status);

fn uuid(g: u32) -> String {
    info(g, |i| i.uuid.clone()).unwrap_or_default()
}

/// Check `op`, run it off the UI thread, say how it went and log it.
pub(super) fn apply(g: u32, op: Op) {
    apply_all(g, vec![op], None);
}

/// Check `ops`, apply them in one go (one password), say how it went and
/// log it, as `name` when they are a profile.
fn apply_all(g: u32, ops: Vec<Op>, name: Option<String>) {
    let Some(gpu) = INFOS.with(|v| v.get(g as usize).cloned()) else { return };
    if let Some(e) = ops.iter().find_map(|o| o.check(&gpu).err()) {
        toast(e, Tone::Error);
        return;
    }
    let what = name.map_or_else(|| ops.iter().map(Op::label).collect::<Vec<_>>().join(", "), |n| format!("Profile {n}"));
    run(g, what, move || tune::run(&gpu.uuid, &ops));
}

/// Save profile `ops` as GPU `g`'s boot settings: a profile with none this
/// version knows saves nothing (it would stop applying any).
fn profile_at_boot(g: u32, ops: Vec<Op>) {
    match ops.is_empty() {
        true => _ = toast("This profile has no settings this version knows: nothing saved", Tone::Error),
        false => at_boot(g, ops),
    }
}

/// Save `ops` as GPU `g`'s boot settings (none: stop applying any).
fn at_boot(g: u32, ops: Vec<Op>) {
    let Some(gpu) = INFOS.with(|v| v.get(g as usize).cloned()) else { return };
    let what = if ops.is_empty() { "Nothing at boot".to_string() } else { format!("At boot: {}", ops.iter().map(Op::label).collect::<Vec<_>>().join(", ")) };
    run(g, what, move || tune::boot_set(&gpu.uuid, &ops));
}

/// Run `job` (it asks for the password) off the UI thread; toast and log `what`.
fn run(g: u32, what: String, job: impl FnOnce() -> Result<String, String> + Send + 'static) {
    if crate::live::is_demo() {
        _ = toast(format!("{what}: a demo GPU, nothing changed"), Tone::Info);
        return;
    }
    BUSY.set(true);
    spawn_forever(async move {
        let done = aio::rt().spawn_blocking(job).await.unwrap_or_else(|e| Err(e.to_string()));
        BOOT.set(crate::boot::status());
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
pub(super) fn Cmd(g: u32, op: Prop<Op>) -> View {
    rsx! {
        code { class: "cmd-line", {tune::shell_line(&uuid(g), &[op.get()])} }
    }
}

fn num(s: &str) -> Option<u32> {
    s.trim().parse().ok()
}

#[component]
pub fn Tuning(g: u32) -> View {
    let gpu = INFOS.with(|v| v.get(g as usize).cloned()).unwrap_or_default();
    let (pmin, pmax) = tune::watt_range(&gpu).unwrap_or((0, 0));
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
    // A field that isn't a number gives no op: its button waits, nothing is guessed.
    let offsets = move || goff.with(|g| g.trim().parse::<i32>().ok()).zip(moff.with(|m| m.trim().parse::<i32>().ok())).map(|(g, m)| Op::Offsets(g, m));
    let lock_gpu = move || num(&glo.read()).zip(num(&ghi.read())).map(|(a, b)| Op::LockGpu(a, b));
    let lock_mem = move || num(&mlo.read()).zip(num(&mhi.read())).map(|(a, b)| Op::LockMem(a, b));
    rsx! {
        Profiles { g }
        div { class: "alert t-info",
            b { "Careful: " }
            "these change how the GPU runs until the driver reloads or the machine reboots. "
            "They need administrator rights: your desktop asks for your password, then nvpulse applies the change through the driver."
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
                            let d = info(g, |i| i.power_default.map(|mw| (mw + 500) / 1000)).flatten().unwrap_or(pmax).clamp(pmin, pmax);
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
                    label { "Lowest" input { onkeydown: |e| aio::kit::field_key(&e), r#type: "number", "data-t": "gpu-lo", value: "{glo}", oninput: move |e| glo.set(e.value()) } }
                    label { "Highest" input { onkeydown: |e| aio::kit::field_key(&e), r#type: "number", "data-t": "gpu-hi", value: "{ghi}", oninput: move |e| ghi.set(e.value()) } }
                }
                Cmd { g, op: lock_gpu().unwrap_or(Op::ResetGpu) }
                div { class: "actions",
                    button { class: "btn primary", disabled: busy() || lock_gpu().is_none(), onclick: move |_| lock_gpu().into_iter().for_each(|op| apply(g, op)), "Lock" }
                    button { class: "btn", disabled: busy(), onclick: move |_| apply(g, Op::ResetGpu), "Unlock" }
                }
            }
            Panel { title: "Lock memory clocks",
                p { class: "muted", {format!("Hold the memory clock in a range ({mmin}–{mmax} MHz).")} }
                div { class: "pair",
                    label { "Lowest" input { onkeydown: |e| aio::kit::field_key(&e), r#type: "number", value: "{mlo}", oninput: move |e| mlo.set(e.value()) } }
                    label { "Highest" input { onkeydown: |e| aio::kit::field_key(&e), r#type: "number", value: "{mhi}", oninput: move |e| mhi.set(e.value()) } }
                }
                Cmd { g, op: lock_mem().unwrap_or(Op::ResetMem) }
                div { class: "actions",
                    button { class: "btn primary", disabled: busy() || lock_mem().is_none(), onclick: move |_| lock_mem().into_iter().for_each(|op| apply(g, op)), "Lock" }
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
                    p { class: "muted", "A fixed speed stays until you set Automatic (or reboot). Too low a speed overheats the GPU: it then slows itself down." }
                    Cmd { g, op: Op::Fan(Some(fan.get())) }
                    div { class: "actions",
                        button { class: "btn primary", disabled: busy(), onclick: move |_| apply(g, Op::Fan(Some(fan.get()))), "Fix speed" }
                        button { class: "btn", disabled: busy(), onclick: move |_| apply(g, Op::Fan(None)), "Automatic" }
                    }
                }
            }
            Panel { title: "Clock offsets",
                p { class: "muted", {format!("Overclock or underclock every performance level. Allowed: graphics {}, memory {} MHz. Raise in small steps and test under load.",
                    model::opt(gpu.offset_range[0], |(a, b)| format!("{a:+}…{b:+}")), model::opt(gpu.offset_range[1], |(a, b)| format!("{a:+}…{b:+}")))} }
                div { class: "pair",
                    label { "Graphics (MHz)" input { onkeydown: |e| aio::kit::field_key(&e), r#type: "number", step: "15", value: "{goff}", oninput: move |e| goff.set(e.value()) } }
                    label { "Memory (MHz)" input { onkeydown: |e| aio::kit::field_key(&e), r#type: "number", step: "50", value: "{moff}", oninput: move |e| moff.set(e.value()) } }
                }
                Cmd { g, op: offsets().unwrap_or(Op::Offsets(0, 0)) }
                div { class: "actions",
                    button { class: "btn primary", disabled: busy() || offsets().is_none(), onclick: move |_| offsets().into_iter().for_each(|op| apply(g, op)), "Apply" }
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
                            span { class: "mono muted", {super::events::when(c.at)} }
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

fn labels(ops: &[Op]) -> String {
    ops.iter().map(Op::label).collect::<Vec<_>>().join(" · ")
}

/// Ready-made and saved sets of settings: apply in one go, or at every boot.
#[component]
fn Profiles(g: u32) -> View {
    let gpu = INFOS.with(|v| v.get(g as usize).cloned()).unwrap_or_default();
    let id = gpu.uuid.clone();
    let name = signal(String::new);
    let presets = tune::presets(&gpu);
    let saved = part(|p| &p.profiles);
    let mine = memo(move || {
        saved.with(|v| {
            v.iter()
                .filter(|p| p.gpu == id)
                .map(|p| (p.name.clone(), p.ops.iter().filter_map(|w| Op::parse(w).ok()).collect::<Vec<_>>()))
                .collect::<Vec<_>>()
        })
    });
    let id = gpu.uuid.clone();
    let boot = memo(move || BOOT.with(|b| b.entries.iter().find(|(u, _)| *u == id).map(|(_, o)| o.clone())));
    let id = gpu.uuid.clone();
    rsx! {
        section { class: "panel",
            header { h3 { "Profiles" } }
            if BOOT.with(|b| b.paused.contains(&id)) {
                div { class: "alert t-bad", "data-t": "boot-skipped",
                    b { "Boot settings are paused: " }
                    "a boot did not stay up for two minutes after applying them, so the next boots skip them. Save this GPU's again to resume them." }
            }
            p { class: "muted", {match boot.get() {
                Some(ops) => format!("Applied at every boot: {}", labels(&ops)),
                None => "Nothing is applied at boot: the GPU starts with the driver's defaults.".into(),
            }} }
            div { class: "presets",
                for (pname, what, ops) in presets {
                    div { key: "{pname}", class: "preset",
                        b { "{pname}" }
                        span { class: "muted", "{what}" }
                        small { class: "mono", {labels(&ops)} }
                        div { class: "actions",
                            button { class: "btn primary", "data-t": "preset-{pname}", disabled: busy(),
                                onclick: { let ops = ops.clone(); move |_| apply_all(g, ops.clone(), Some(pname.to_string())) }, "Apply" }
                            button { class: "btn", disabled: busy(), onclick: { let ops = ops.clone(); move |_| at_boot(g, ops.clone()) }, "At boot" }
                        }
                    }
                }
            }
            if !mine.with(Vec::is_empty) {
                ul { class: "log profiles", "data-t": "profiles",
                    for (pname, ops) in mine.get() {
                        li { key: "{pname}", class: "ok",
                            b { "{pname}" }
                            span { class: "said", title: "{labels(&ops)}", {labels(&ops)} }
                            span { class: "actions",
                                button { class: "link-btn", disabled: busy(), onclick: { let (n, o) = (pname.clone(), ops.clone()); move |_| apply_all(g, o.clone(), Some(n.clone())) }, "Apply" }
                                button { class: "link-btn", disabled: busy(), onclick: { let o = ops.clone(); move |_| profile_at_boot(g, o.clone()) }, "At boot" }
                                button { class: "link-btn danger", onclick: { let (n, u) = (pname.clone(), id.clone()); move |_| _ = act!(delete_profile(n.clone(), u.clone())) }, "Delete" }
                            }
                        }
                    }
                }
            }
            div { class: "save-profile",
                input { onkeydown: |e| aio::kit::field_key(&e), class: "search", "data-t": "profile-name", aria_label: "Profile name", placeholder: "Name, e.g. Night render",
                    value: "{name}", oninput: move |e| name.set(e.value()) }
                button { class: "btn", "data-t": "save-profile", disabled: name.with(|n| n.trim().is_empty()),
                    title: "Power limit, persistence, compute mode, offsets and fans as they are now (clock locks can't be read back)",
                    onclick: move |_| {
                        let ops = at(g, |s| INFOS.with(|v| v.get(g as usize).map(|i| tune::current(s, i)))).flatten().unwrap_or_default();
                        let words = ops.iter().map(Op::arg).collect::<Vec<_>>();
                        if act!(save_profile(name.get(), uuid(g), words)).is_some() {
                            name.set(String::new());
                        }
                    },
                    "Save current settings" }
                if boot.get().is_some() {
                    button { class: "btn", "data-t": "boot-off", disabled: busy(), onclick: move |_| at_boot(g, vec![]), "Stop applying at boot" }
                }
            }
        }
    }
}
