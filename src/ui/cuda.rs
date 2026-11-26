//! CUDA from outside: which apps use it on this GPU, the CUDA version and
//! GPU libraries each brought, its CUDA settings; and, with accounting on,
//! every app's run, finished ones too.
use super::tuning::{Cmd, apply};
use super::widgets::{Panel, Stat};
use crate::cuda::{Fit, Inside, runtime_fits};
use crate::live::{SYSTEM, at, inside, jobs, name_of};
use crate::model::{self, Jobs, Proc};
use crate::tune::Op;
use aio::ui::prelude::*;
use std::time::Duration;

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// GPU `g`'s apps with a CUDA context, most VRAM first.
fn cuda_procs(g: u32) -> Vec<Proc> {
    let mut v: Vec<Proc> = at(g, |s| s.procs.iter().filter(|p| p.kind.contains('C')).cloned().collect()).unwrap_or_default();
    v.sort_by_key(|p| std::cmp::Reverse(p.mem.unwrap_or(0)));
    v
}

/// A tone and words for an app's runtime against the driver's CUDA.
fn runtime_tone(runtime: &str, driver: &str) -> (&'static str, &'static str) {
    match runtime_fits(runtime, driver) {
        Some(Fit::Yes) => ("chip small t-ok", "the driver supports it"),
        Some(Fit::Minor) => ("chip small t-warn", "newer than the driver: it runs, but code compiled at run time (PTX) and the newest features need a driver update"),
        Some(Fit::No) => ("chip small t-bad", "newer than the driver supports: update the driver"),
        None => ("chip small", ""),
    }
}

#[component]
pub fn Cuda(g: u32) -> View {
    let procs = memo(move || cuda_procs(g));
    let pids = memo(move || procs.with(|v| v.iter().map(|p| p.pid).collect::<Vec<_>>()));
    let tick = signal(|| 0u32);
    task(move || async move {
        loop {
            aio::time::sleep(Duration::from_secs(5)).await;
            tick.update(|t| *t += 1);
        }
    });
    // Read again when the apps change, and every 5 s: a framework loads
    // libraries (cuBLAS, cuDNN) only when first used.
    let insides = resource(move || {
        tick.get();
        let p = pids.get();
        async move { inside(p).await }
    });
    let acct = resource(move || {
        tick.get();
        async move { jobs(g).await }
    });
    let driver = SYSTEM.with(|s| s.cuda.clone());
    let of = move |pid: u32| insides.get().and_then(|v| v.into_iter().find(|(p, _)| *p == pid).map(|(_, i)| i)).unwrap_or_default();
    let mem = move || procs.with(|v| v.iter().filter_map(|p| p.mem).sum::<u64>());
    let state = move || match acct.get().map(|j| j.on) {
        None => "Reading…",
        Some(Some(true)) => "On",
        Some(Some(false)) => "Off",
        Some(None) => "Not supported",
    };
    rsx! {
        div { class: "stats",
            Stat { label: "CUDA the driver supports", value: if driver.is_empty() { "—".to_string() } else { driver.clone() },
                sub: "apps may use this version or older" }
            Stat { label: "CUDA apps on this GPU", value: procs.with(Vec::len).to_string() }
            Stat { label: "Their VRAM", value: model::bytes(mem()) }
            Stat { label: "Accounting mode", value: state(), sub: "keeps every app's run, finished ones too" }
        }
        Panel { title: "CUDA apps",
            if procs.with(Vec::is_empty) {
                p { class: "empty", "data-t": "no-cuda", "No app uses CUDA on this GPU now." }
            } else {
                div { class: "table-wrap",
                    table { class: "procs cuda", "data-t": "cuda-apps",
                        thead { tr {
                            th { "PID" } th { "App" } th { "User" } th { class: "num", "VRAM" } th { class: "num", "SM" }
                            th { "CUDA runtime" } th { "GPU libraries" } th { "CUDA settings" }
                        } }
                        tbody {
                            for p in procs.get() {
                                tr { key: "{p.pid}", {cells(p.clone(), of(p.pid), &driver)} }
                            }
                        }
                    }
                }
            }
            p { class: "note",
                "Read from outside, without touching the apps: the libraries each one loaded and its CUDA settings. "
                "Another user's app shows only what the driver tells. Settings that could hold a secret are never shown." }
        }
        {accounting(g, acct.get().unwrap_or_default(), acct.get().is_none())}
    }
}

/// The runtime cell: its class, its title and its text.
fn runtime_cell(i: &Inside, driver: &str) -> (String, String, String) {
    match (&i.runtime, &i.error) {
        (Some(v), _) => {
            let (class, why) = runtime_tone(v, driver);
            (class.into(), why.into(), v.clone())
        }
        (None, Some(_)) => ("muted".into(), String::new(), "—".into()),
        (None, None) if i.libs.iter().any(|l| l.name == "CUDA driver API") => {
            ("muted".into(), "no libcudart file: the runtime is built into the app, or it calls the driver directly".into(), "linked in".into())
        }
        (None, None) => ("muted".into(), "no CUDA library loaded: a Vulkan or OpenGL compute context".into(), "not CUDA".into()),
    }
}

/// One app's cells: a plain function, so they follow `inside` as it arrives.
fn cells(p: Proc, inside: Inside, driver: &str) -> View {
    let (rclass, rwhy, rtext) = runtime_cell(&inside, driver);
    let libs: Vec<(String, &'static str)> = inside
        .libs
        .iter()
        .filter(|l| l.name != "CUDA runtime")
        .map(|l| (l.version.as_ref().map_or_else(|| l.name.to_string(), |v| format!("{} {v}", l.name)), l.what))
        .collect();
    let env = inside.env.clone();
    let error = inside.error.clone();
    rsx! {
            td { class: "mono", "{p.pid}" }
            td { b { "{p.name}" } }
            td { "{p.user}" }
            td { class: "mono num", {model::opt(p.mem, model::mib)} }
            td { class: "mono num", {model::opt(p.sm, |v| format!("{v}%"))} }
            td { span { class: rclass, title: rwhy, "{rtext}" } }
            td {
                if let Some(e) = error.clone() {
                    span { class: "muted", "{e}" }
                } else {
                    div { class: "chips left",
                        for (label, what) in libs.clone() {
                            span { key: "{label}", class: "chip small", title: what, "{label}" }
                        }
                    }
                }
            }
            td {
                div { class: "chips left",
                    for (k, v) in env.clone() {
                        span { key: "{k}", class: "chip small mono", title: "{k}={v}", "{k}={v}" }
                    }
                }
            }
    }
}

/// The accounting panel: a plain function, so it follows each read.
fn accounting(g: u32, acct: Jobs, loading: bool) -> View {
    let now = now_ms();
    let on = acct.on;
    rsx! {
        Panel { title: "Every app's run (accounting mode)",
            {match on {
                _ if loading => rsx! { p { class: "muted", "Reading…" } },
                None => rsx! { p { class: "empty", "data-t": "acct-unsupported", "This GPU doesn't keep per-app accounting." } },
                Some(false) => rsx! {
                    div { class: "acct-off", "data-t": "acct-off",
                        p { "Turn it on and the driver keeps each CUDA app's run: when it started, how long it ran, its average load and its peak VRAM. "
                            "Finished apps stay listed (up to 4000), so you can see what ran overnight." }
                        Cmd { g, op: Op::Accounting(true) }
                        div { class: "actions",
                            button { class: "btn primary", "data-t": "acct-on", disabled: super::tuning::busy(), onclick: move |_| apply(g, Op::Accounting(true)), "Turn on accounting" }
                        }
                    }
                },
                Some(true) => rsx! {
                    if acct.list.is_empty() {
                        p { class: "empty", "data-t": "no-jobs", "No app has used CUDA on this GPU since accounting was turned on." }
                    } else {
                        div { class: "table-wrap",
                            table { class: "procs", "data-t": "jobs",
                                thead { tr {
                                    th { "PID" } th { "App" } th { "Started" } th { class: "num", "Ran" }
                                    th { class: "num", "Avg GPU load" } th { class: "num", "Avg memory load" } th { class: "num", "Peak VRAM" } th { "" }
                                } }
                                tbody {
                                    for j in acct.list.iter().cloned() {
                                        tr { key: "{j.pid}-{j.start}",
                                            td { class: "mono", "{j.pid}" }
                                            td { b { {name_of(j.pid).unwrap_or_else(|| "—".into())} } }
                                            td { class: "mono", {super::events::when(j.start)} }
                                            td { class: "mono num", {model::ago((j.ran(now) / 1000) as i64)} }
                                            td { class: "mono num", {model::opt(j.gpu, |v| format!("{v}%"))} }
                                            td { class: "mono num", {model::opt(j.mem, |v| format!("{v}%"))} }
                                            td { class: "mono num", {model::opt(j.peak, model::mib)} }
                                            td { span { class: if j.running { "chip small t-ok" } else { "chip small" }, if j.running { "running" } else { "done" } } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "actions",
                        button { class: "btn", "data-t": "acct-clear", disabled: super::tuning::busy(), onclick: move |_| apply(g, Op::ClearJobs), "Clear the list" }
                        button { class: "btn", "data-t": "acct-off-btn", disabled: super::tuning::busy(), onclick: move |_| apply(g, Op::Accounting(false)), "Turn off accounting" }
                    }
                    p { class: "note", "Loads are averages over each app's whole run. Accounting stays on until the driver unloads or the machine restarts: "
                        "turn on persistence mode (Tuning) so it isn't lost while no app runs." }
                },
            }}
        }
    }
}
