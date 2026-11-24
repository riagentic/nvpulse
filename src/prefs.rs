//! What the app keeps between runs: the person's choices and the log of
//! settings they changed. Live readings never come here: they are the
//! view's (`live`), as they change every second and are worth nothing later.
use aio::{ensure, reject};

pub const PAGES: &[(&str, &str)] = &[
    ("overview", "Overview"),
    ("memory", "Memory"),
    ("processes", "Processes"),
    ("cuda", "CUDA"),
    ("performance", "Performance"),
    ("thermals", "Thermals"),
    ("hardware", "Hardware"),
    ("tuning", "Tuning"),
    ("events", "Events"),
    ("history", "History"),
];
/// The page with every GPU side by side.
pub const FLEET: &str = "fleet";
pub const INTERVALS: &[u32] = &[250, 500, 1000, 2000, 5000];
pub const WINDOWS: &[u32] = &[60, 300, 900, 1800, 3600];

/// One change made to a GPU, and how it went.
#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub at: i64,
    pub gpu: u32,
    pub what: String,
    pub ok: bool,
    pub said: String,
}

pub const KEEP_CHANGES: usize = 200;
pub const MAX_PROFILES: usize = 50;

/// A named set of settings for one GPU (by UUID), as the helper's words.
#[aio::data]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub gpu: String,
    pub ops: Vec<String>,
}

#[aio::cell(persist, coalesce, custom_default, id = "prefs")]
pub struct Prefs {
    /// Sampling period, ms.
    pub interval_ms: u32,
    /// How much history the charts show, s.
    pub window_s: u32,
    pub fahrenheit: bool,
    pub light: bool,
    /// °C at which the app warns.
    pub alert_temp: u32,
    /// Desktop notifications for alerts and GPU errors.
    pub notify: bool,
    pub gpu: u32,
    pub page: String,
    pub changes: Vec<Change>,
    pub profiles: Vec<Profile>,
    /// Electricity price a kWh, in thousandths of `currency`; 0: not set.
    pub price_milli: u32,
    pub currency: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            interval_ms: 1000,
            window_s: 300,
            fahrenheit: false,
            light: false,
            alert_temp: 85,
            notify: true,
            gpu: 0,
            page: "overview".into(),
            changes: vec![],
            profiles: vec![],
            price_milli: 0,
            currency: String::new(),
        }
    }
}

#[aio::methods]
impl Prefs {
    pub fn set_interval(&mut self, ms: u32) -> aio::Result {
        ensure!(INTERVALS.contains(&ms), "sampling period must be one of {INTERVALS:?} ms");
        self.interval_ms = ms;
        Ok(())
    }

    pub fn set_window(&mut self, s: u32) -> aio::Result {
        ensure!(WINDOWS.contains(&s), "history window must be one of {WINDOWS:?} s");
        self.window_s = s;
        Ok(())
    }

    pub fn set_fahrenheit(&mut self, on: bool) {
        self.fahrenheit = on;
    }

    pub fn set_light(&mut self, on: bool) {
        self.light = on;
    }

    /// The electricity price: `milli` thousandths of `currency` a kWh (0: none).
    pub fn set_price(&mut self, milli: u32, currency: String) -> aio::Result {
        ensure!(milli <= 100_000, "a price must be at most 100 a kWh");
        let currency = currency.trim().to_string();
        ensure!(currency.chars().count() <= 4, "a currency is at most 4 characters, like € or USD");
        (self.price_milli, self.currency) = (milli, currency);
        Ok(())
    }

    pub fn set_notify(&mut self, on: bool) {
        self.notify = on;
    }

    pub fn set_alert(&mut self, c: u32) -> aio::Result {
        ensure!((40..=110).contains(&c), "alert temperature must be 40–110 °C");
        self.alert_temp = c;
        Ok(())
    }

    /// Show `page` of GPU `gpu`.
    pub fn show(&mut self, gpu: u32, page: String) -> aio::Result {
        if page != FLEET && !PAGES.iter().any(|p| p.0 == page) {
            reject!("no page {page}");
        }
        (self.gpu, self.page) = (gpu, page);
        Ok(())
    }

    /// Note a change made to GPU `gpu`; the newest `KEEP_CHANGES` stay.
    pub fn record(&mut self, cx: &aio::Cx, gpu: u32, what: String, ok: bool, said: String) {
        self.changes.insert(0, Change { at: cx.now(), gpu, what, ok, said });
        self.changes.truncate(KEEP_CHANGES);
    }

    pub fn clear_changes(&mut self) {
        self.changes.clear();
    }

    /// Save (or replace) GPU `gpu`'s profile `name`.
    pub fn save_profile(&mut self, name: String, gpu: String, ops: Vec<String>) -> aio::Result {
        let name = name.trim().to_string();
        ensure!(!name.is_empty() && name.chars().count() <= 40, "a profile needs a name of 1–40 characters");
        ensure!(!ops.is_empty(), "a profile needs at least one setting");
        if let Some(bad) = ops.iter().find_map(|o| crate::tune::Op::parse(o).err()) {
            reject!("{bad}");
        }
        self.profiles.retain(|p| !(p.name == name && p.gpu == gpu));
        ensure!(self.profiles.len() < MAX_PROFILES, "at most {MAX_PROFILES} profiles");
        self.profiles.push(Profile { name, gpu, ops });
        Ok(())
    }

    pub fn delete_profile(&mut self, name: String, gpu: String) {
        self.profiles.retain(|p| !(p.name == name && p.gpu == gpu));
    }

    /// Samples the charts keep for the window at this period.
    #[derived]
    pub fn keep(&self) -> usize {
        (self.window_s as usize * 1000 / self.interval_ms.max(1) as usize).max(2)
    }
}

aio::client!(Prefs, prefs);

#[cfg(test)]
mod tests {
    use super::*;
    use aio::testing::TestCells;

    #[test]
    fn choices_are_checked_and_kept() {
        let mut t = TestCells::new();
        let p = t.cell::<Prefs>();
        assert_eq!(p.state().interval_ms, 1000, "a fresh app samples every second");
        assert_eq!(p.state().keep(), 300);
        p.set_interval(500).unwrap();
        p.set_window(60).unwrap();
        assert_eq!(p.state().keep(), 120);
        assert!(p.set_interval(3).is_err());
        assert!(p.set_window(7).is_err());
        assert!(p.set_alert(200).is_err());
        assert!(p.show(1, "nope".into()).is_err());
        p.show(1, "memory".into()).unwrap();
        assert_eq!((p.state().gpu, p.state().page.as_str()), (1, "memory"));
        assert_eq!(p.state().interval_ms, 500, "a refusal changed nothing");
        p.set_price(305, " € ".into()).unwrap();
        assert_eq!((p.state().price_milli, p.state().currency.as_str()), (305, "€"));
        assert!(p.set_price(1, "dollars".into()).is_err());
    }

    #[test]
    fn profiles_are_checked_named_and_replaced() {
        let mut t = TestCells::new();
        let p = t.cell::<Prefs>();
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        p.save_profile(" Night ".into(), "GPU-a".into(), words(&["power-limit=90"])).unwrap();
        p.save_profile("Night".into(), "GPU-a".into(), words(&["power-limit=100", "fan=auto"])).unwrap();
        p.save_profile("Night".into(), "GPU-b".into(), words(&["power-limit=80"])).unwrap();
        let s = p.state();
        assert_eq!(s.profiles.len(), 2, "same name and GPU: replaced; another GPU: its own");
        assert_eq!(s.profiles[0].ops, ["power-limit=100", "fan=auto"]);
        assert!(p.save_profile("".into(), "GPU-a".into(), words(&["fan=auto"])).is_err());
        assert!(p.save_profile("x".into(), "GPU-a".into(), words(&[])).is_err());
        assert!(p.save_profile("x".into(), "GPU-a".into(), words(&["format=disk"])).is_err());
        p.delete_profile("Night".into(), "GPU-b".into()).unwrap();
        assert_eq!(p.state().profiles.len(), 1);
    }

    #[test]
    fn the_change_log_keeps_the_newest_first() {
        let mut t = TestCells::new();
        let p = t.cell::<Prefs>();
        for i in 0..KEEP_CHANGES + 5 {
            p.record(0, format!("change {i}"), true, String::new()).unwrap();
        }
        let s = p.state();
        assert_eq!(s.changes.len(), KEEP_CHANGES);
        assert_eq!(s.changes[0].what, format!("change {}", KEEP_CHANGES + 4));
        p.clear_changes().unwrap();
        assert!(p.state().changes.is_empty());
    }
}
