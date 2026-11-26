//! The live readings: sampled off the UI thread on the person's period,
//! kept in the views' globals (a reading a second is no state worth saving).
use crate::events::{self, GpuEvent};
use crate::model::{History, Info, Sample, System};
use crate::probe::{self, Probe};
use aio::ui::prelude::*;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

pub static SYSTEM: Global<System> = Global::new(System::default);
pub static INFOS: Global<Vec<Info>> = Global::new(Vec::new);
/// The newest sample of each GPU.
pub static NOW: Global<Vec<Sample>> = Global::new(Vec::new);
pub static HIST: Global<Vec<History>> = Global::new(Vec::new);
/// The saved history shown on the History page (one GPU, one range).
pub static ARCHIVE: Global<History> = Global::new(History::default);
/// Paused: the readings stop moving (the sampling too).
pub static PAUSED: Global<bool> = Global::new(|| false);
/// Errors the driver reported while the app ran, newest first (the newest `MAX_EVENTS`).
pub static LIVE_EVENTS: Global<Vec<GpuEvent>> = Global::new(Vec::new);
const MAX_EVENTS: usize = 1_000;
/// The watcher listens to at least one GPU (the views' copy of `LISTENING`).
pub static WATCHING: Global<bool> = Global::new(|| false);
/// The alerts on now (`events::alerts`' state).
static ACTIVE: Global<events::Active> = Global::new(events::Active::new);

/// Events the watcher thread heard, waiting for the next tick.
static HEARD: Mutex<Vec<GpuEvent>> = Mutex::new(Vec::new());
/// Per-minute averages on their way to the history file.
static ROLLUP: Mutex<Option<crate::archive::Rollup>> = Mutex::new(None);

/// The tray's text last set.
static TOOLTIP: Mutex<String> = Mutex::new(String::new());
/// The watcher thread listens (it registered with at least one GPU).
static LISTENING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The tray's "Pause or resume" item.
pub fn toggle_pause() {
    PAUSED.update(|p| *p = !*p);
}

/// One probe for the process: the driver's handle is opened once.
static PROBE: LazyLock<Mutex<Box<dyn Probe>>> = LazyLock::new(|| Mutex::new(probe::open()));

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn take(got: Vec<Sample>, keep: usize) {
    HIST.update(|h| {
        h.resize_with(got.len(), History::default);
        h.iter_mut().zip(&got).for_each(|(h, s)| h.push(s, keep));
    });
    let prefs = crate::prefs::prefs();
    let (on, new) = INFOS.with(|i| events::alerts(&ACTIVE.get_untracked(), &got, i, prefs.alert_temp, prefs.fahrenheit));
    ACTIVE.set(on);
    if prefs.notify {
        new.into_iter().for_each(notify);
    }
    heard();
    {
        let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        got.iter().flat_map(|s| &s.procs).for_each(|p| _ = names.insert(p.pid, p.name.clone()));
        if names.len() > 10_000 {
            names.clear(); // pids wrap; a long run forgets the oldest names
        }
    }
    tray_text(&got, prefs.fahrenheit);
    let gpus: Vec<String> = INFOS.with(|i| i.iter().map(|g| g.uuid.clone()).collect());
    let done = ROLLUP.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).add(&gpus, &got);
    if !done.is_empty() {
        aio::rt().spawn(crate::archive::write(done));
    }
    NOW.set(got);
}

/// The errors the watcher heard since the last call: listed and notified.
/// Runs while paused too: an error is never held back.
fn heard() {
    let listening = LISTENING.load(std::sync::atomic::Ordering::Relaxed);
    if WATCHING.get_untracked() != listening {
        WATCHING.set(listening);
    }
    let heard: Vec<GpuEvent> = std::mem::take(&mut *HEARD.lock().unwrap_or_else(|e| e.into_inner()));
    if heard.is_empty() {
        return;
    }
    if crate::prefs::prefs().notify {
        for e in &heard {
            let (what, _) = events::xid(e.code.unwrap_or(0));
            notify(events::Alert { tag: format!("ev:{}:{}", e.gpu, e.kind), title: format!("GPU error: {}", e.kind), body: what.into() });
        }
    }
    LIVE_EVENTS.update(|v| {
        v.splice(0..0, heard.into_iter().rev());
        v.truncate(MAX_EVENTS);
    });
}

/// Show `a` on the desktop (nothing when there is no window: tests, a server).
fn notify(a: events::Alert) {
    if !aio::paths::in_sandbox() {
        let n = aio_shell::desktop::Notice { title: a.title, body: a.body, tag: Some(a.tag), ..Default::default() };
        aio::rt().spawn(async move { _ = aio_shell::desktop::notify(&n).await });
    }
}

/// The tray's tooltip: each GPU's load, temperature and power.
fn tray_text(now: &[Sample], fahrenheit: bool) {
    let o = |v: Option<u32>, f: &dyn Fn(u32) -> String| v.map_or("—".into(), f);
    let text = now
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if s.lost {
                return format!("GPU {i}: not answering");
            }
            format!("GPU {i}: {} · {} · {}", o(s.util_gpu, &|u| format!("{u}%")), o(s.temp, &|t| crate::model::temp(t, fahrenheit)), o(s.power, &crate::model::watts))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut last = TOOLTIP.lock().unwrap_or_else(|e| e.into_inner());
    if *last != text && !aio::paths::in_sandbox() {
        aio_shell::desktop::tooltip(&format!("nvpulse\n{text}"));
        *last = text;
    }
}

/// Listen for the driver's error events on every GPU, on a thread of its
/// own (NVML's wait blocks); what it hears waits in `HEARD`.
fn watch_events() {
    use nvml_wrapper::bitmasks::event::EventTypes;
    use nvml_wrapper::enums::event::XidError;
    let watch = || -> Option<()> {
        let nvml = nvml_wrapper::Nvml::init().ok()?;
        let mut set = nvml.create_event_set().ok()?;
        let wanted = EventTypes::CRITICAL_XID_ERROR | EventTypes::SINGLE_BIT_ECC_ERROR | EventTypes::DOUBLE_BIT_ECC_ERROR;
        // A GPU that can't be watched is skipped; the others still are. On a
        // failure the driver drops the whole set: a new one, with those that worked.
        let mut ok = vec![];
        for d in (0..nvml.device_count().ok()?).filter_map(|i| nvml.device_by_index(i).ok()) {
            let types = d.supported_event_types().map_or(EventTypes::empty(), |t| t & wanted);
            if types.is_empty() {
                continue;
            }
            set = match d.register_events(types, set) {
                Ok(s) => {
                    ok.push((d, types));
                    s
                }
                Err(_) => ok.iter().try_fold(nvml.create_event_set().ok()?, |s, (d, t)| d.register_events(*t, s).ok())?,
            };
        }
        let any = !ok.is_empty();
        LISTENING.store(any, std::sync::atomic::Ordering::Relaxed);
        loop {
            match set.wait(5_000) {
                Ok(e) => {
                    let (kind, code) = match (e.event_type, e.event_data) {
                        (t, Some(XidError::Value(x))) if t.contains(EventTypes::CRITICAL_XID_ERROR) => (format!("Xid {x}"), Some(x)),
                        (t, _) if t.contains(EventTypes::DOUBLE_BIT_ECC_ERROR) => ("ECC double-bit".into(), Some(48)),
                        (t, _) if t.contains(EventTypes::SINGLE_BIT_ECC_ERROR) => ("ECC single-bit".into(), Some(92)),
                        _ => ("Xid (unknown)".into(), None),
                    };
                    let gpu = e.device.pci_info().map(|p| p.bus_id).unwrap_or_default();
                    let ev = GpuEvent { at: now_ms(), gpu, kind, code, said: String::new(), source: "live" };
                    HEARD.lock().unwrap_or_else(|e| e.into_inner()).push(ev);
                }
                Err(nvml_wrapper::error::NvmlError::Timeout) => {}
                Err(_) => std::thread::sleep(Duration::from_secs(5)),
            }
        }
    };
    // One watcher for the process, however many windows mount; none for the
    // demo (its GPUs are made up: this machine's errors are no part of it).
    static STARTED: std::sync::Once = std::sync::Once::new();
    if !aio::paths::in_sandbox() && !is_demo() {
        STARTED.call_once(|| _ = std::thread::Builder::new().name("gpu-events".into()).spawn(move || _ = watch()));
    }
}

/// In the root, once: reads the GPUs now, then every `interval_ms`.
pub fn use_sampler() {
    once(|| {
        let mut p = PROBE.lock().unwrap_or_else(|e| e.into_inner());
        SYSTEM.set(p.system());
        INFOS.set(p.infos());
        take(p.sample(now_ms()), crate::prefs::prefs().keep());
        watch_events();
    });
    task(|| async {
        let mut next = aio::time::Instant::now();
        loop {
            let prefs = crate::prefs::prefs();
            // A period from the last tick's start, not its end: the read's own
            // time doesn't stretch it (the charts keep `keep()` samples for the window).
            next = (next + Duration::from_millis(prefs.interval_ms.max(100) as u64)).max(aio::time::Instant::now());
            aio::time::sleep_until(next).await;
            if PAUSED.get_untracked() {
                heard();
                continue;
            }
            let read = aio::rt().spawn_blocking(|| PROBE.lock().unwrap_or_else(|e| e.into_inner()).sample(now_ms()));
            if let Ok(got) = read.await {
                take(got, crate::prefs::prefs().keep());
            }
        }
    });
}

/// Show the simulated GPUs instead (no driver here, and asked for a demo).
pub fn start_demo() {
    let mut p = PROBE.lock().unwrap_or_else(|e| e.into_inner());
    *p = probe::demo();
    HIST.set(vec![]);
    INFOS.set(p.infos());
    take(p.sample(now_ms()), crate::prefs::prefs().keep());
    SYSTEM.set(p.system());
}

/// GPU `g`'s accounting and jobs, read off the UI thread.
pub async fn jobs(g: u32) -> crate::model::Jobs {
    aio::rt().spawn_blocking(move || PROBE.lock().unwrap_or_else(|e| e.into_inner()).jobs(g)).await.unwrap_or_default()
}

/// Each app's CUDA side, read off the UI thread (from `/proc`: the probe,
/// and its lock the sampler waits on, only for the demo's made-up apps).
pub async fn inside(pids: Vec<u32>) -> Vec<(u32, crate::cuda::Inside)> {
    let read = move || match is_demo() {
        true => {
            let p = PROBE.lock().unwrap_or_else(|e| e.into_inner());
            pids.into_iter().map(|pid| (pid, p.inside(pid))).collect()
        }
        false => pids.into_iter().map(|pid| (pid, crate::cuda::read(pid))).collect(),
    };
    aio::rt().spawn_blocking(read).await.unwrap_or_default()
}

/// App names seen while sampling, by pid: a finished job keeps its name.
static NAMES: Mutex<std::collections::BTreeMap<u32, String>> = Mutex::new(std::collections::BTreeMap::new());

/// App `pid`'s name, as last seen.
pub fn name_of(pid: u32) -> Option<String> {
    NAMES.lock().unwrap_or_else(|e| e.into_inner()).get(&pid).cloned()
}

/// Simulated GPUs are shown.
pub fn is_demo() -> bool {
    probe::DEMO.load(std::sync::atomic::Ordering::Relaxed)
}

/// A value from GPU `g`'s newest sample; read in a hole, it follows it.
pub fn at<T>(g: u32, f: impl FnOnce(&Sample) -> T) -> Option<T> {
    NOW.with(|v| v.get(g as usize).map(f))
}

/// A value from GPU `g`'s static info.
pub fn info<T>(g: u32, f: impl FnOnce(&Info) -> T) -> Option<T> {
    INFOS.with(|v| v.get(g as usize).map(f))
}

/// A value from GPU `g`'s history.
pub fn hist<T>(g: u32, f: impl FnOnce(&History) -> T) -> Option<T> {
    HIST.with(|v| v.get(g as usize).map(f))
}
