//! The live readings: sampled off the UI thread on the person's period,
//! kept in the views' globals (a reading a second is no state worth saving).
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
/// Paused: the readings stop moving (the sampling too).
pub static PAUSED: Global<bool> = Global::new(|| false);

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
    NOW.set(got);
}

/// In the root, once: reads the GPUs now, then every `interval_ms`.
pub fn use_sampler() {
    once(|| {
        let mut p = PROBE.lock().unwrap_or_else(|e| e.into_inner());
        SYSTEM.set(p.system());
        INFOS.set(p.infos());
        take(p.sample(now_ms()), crate::prefs::prefs().keep());
    });
    task(|| async {
        loop {
            let prefs = crate::prefs::prefs();
            aio::time::sleep(Duration::from_millis(prefs.interval_ms.max(100) as u64)).await;
            if PAUSED.get_untracked() {
                continue;
            }
            let read = aio::rt().spawn_blocking(|| PROBE.lock().unwrap_or_else(|e| e.into_inner()).sample(now_ms()));
            if let Ok(got) = read.await {
                take(got, crate::prefs::prefs().keep());
            }
        }
    });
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
