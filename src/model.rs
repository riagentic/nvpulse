//! What the app knows about each GPU, as plain data: no driver types leak
//! past `probe`. Everything here is pure and tested.

/// The driver stack, read once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct System {
    pub driver: String,
    pub cuda: String,
    pub nvml: String,
    /// Why no GPU could be read (no driver, no permission).
    pub error: Option<String>,
}

/// What a GPU is: read once at start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub index: u32,
    pub name: String,
    pub uuid: String,
    pub serial: String,
    pub vbios: String,
    pub part_number: String,
    pub brand: String,
    pub arch: String,
    pub compute_cap: String,
    pub bus_id: String,
    pub pci_id: String,
    pub subsys_id: String,
    pub inforom: String,
    pub gsp: String,
    pub minor: Option<u32>,
    pub irq: Option<u32>,
    pub numa: Option<u32>,
    pub multi_gpu_board: Option<bool>,
    pub cores: Option<u32>,
    pub bus_width: Option<u32>,
    pub mem_total: u64,
    pub bar1_total: Option<u64>,
    /// Max clocks, MHz: graphics, SM, memory, video.
    pub max_clk: [Option<u32>; 4],
    pub pcie_max_gen: Option<u32>,
    pub pcie_max_width: Option<u32>,
    /// MT/s per lane.
    pub pcie_max_speed: Option<u32>,
    /// Power limits, mW.
    pub power_min: Option<u32>,
    pub power_max: Option<u32>,
    pub power_default: Option<u32>,
    /// Temperature thresholds, °C.
    pub t_shutdown: Option<u32>,
    pub t_slowdown: Option<u32>,
    pub t_gpu_max: Option<u32>,
    pub t_mem_max: Option<u32>,
    pub t_acoustic: Option<(u32, u32, u32)>,
    pub fans: u32,
    pub fan_range: Option<(u32, u32)>,
    pub ecc: Option<bool>,
    /// Graphics clocks the GPU supports at its top memory clock, MHz.
    pub gfx_clocks: Vec<u32>,
    pub mem_clocks: Vec<u32>,
    /// The clock offsets the GPU takes, MHz: graphics, memory.
    pub offset_range: [Option<(i32, i32)>; 2],
}

/// One process using a GPU.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    pub cmd: String,
    pub user: String,
    /// `C` compute, `G` graphics, `C+G` both.
    pub kind: &'static str,
    pub mem: Option<u64>,
    pub sm: Option<u32>,
    pub mem_util: Option<u32>,
    pub enc: Option<u32>,
    pub dec: Option<u32>,
}

/// One app's run on a GPU, as accounting mode keeps it (also after it ended).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub pid: u32,
    pub running: bool,
    /// ms since the epoch.
    pub start: i64,
    /// How long it ran, ms (finished jobs; running: 0).
    pub ms: u64,
    /// Average GPU and memory-controller load over its life, %.
    pub gpu: Option<u32>,
    pub mem: Option<u32>,
    /// The most VRAM it held, bytes.
    pub peak: Option<u64>,
}

impl Job {
    /// How long it ran, or has run so far (ms).
    pub fn ran(&self, now: i64) -> u64 {
        if self.running { (now - self.start).max(0) as u64 } else { self.ms }
    }
}

/// A GPU's accounting: on, off or not supported (`None`), and its jobs, newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Jobs {
    pub on: Option<bool>,
    pub list: Vec<Job>,
}

/// What a GPU does now: read every tick. `None`: the GPU can't tell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// ms since the epoch.
    pub t: i64,
    /// The GPU didn't answer this time (fell off the bus…): every reading empty.
    pub lost: bool,
    pub util_gpu: Option<u32>,
    pub util_mem: Option<u32>,
    pub util_enc: Option<u32>,
    pub util_dec: Option<u32>,
    pub mem_used: u64,
    pub mem_free: u64,
    pub mem_reserved: u64,
    pub bar1_used: Option<u64>,
    pub temp: Option<u32>,
    /// Per fan: speed %, RPM.
    pub fan_pct: Vec<u32>,
    pub fan_rpm: Vec<u32>,
    pub fan_manual: Vec<bool>,
    /// mW.
    pub power: Option<u32>,
    pub power_limit: Option<u32>,
    pub power_enforced: Option<u32>,
    /// mJ since the driver loaded.
    pub energy: Option<u64>,
    /// Current clocks, MHz: graphics, SM, memory, video.
    pub clk: [Option<u32>; 4],
    /// Clock offsets, MHz: graphics, memory.
    pub offset: [Option<i32>; 2],
    pub pstate: Option<u32>,
    pub throttle: Option<u64>,
    /// KB/s.
    pub pcie_tx: Option<u32>,
    pub pcie_rx: Option<u32>,
    pub pcie_gen: Option<u32>,
    pub pcie_width: Option<u32>,
    pub pcie_replays: Option<u32>,
    pub persistence: Option<bool>,
    pub compute_mode: Option<&'static str>,
    pub display_active: Option<bool>,
    pub enc_sessions: Option<u32>,
    pub enc_fps: Option<u32>,
    pub enc_latency: Option<u32>,
    pub ecc_errors: Option<u64>,
    /// GPM deep counters, % (see `GPM`): what the SMs and memory really do.
    pub gpm: [Option<f32>; GPM.len()],
    /// Time the clocks were held back, ns since the driver loaded, by reason (see `HELD`).
    pub held: [Option<u64>; HELD.len()],
    pub procs: Vec<Proc>,
}

impl Sample {
    pub fn mem_total(&self) -> u64 {
        self.mem_used + self.mem_free + self.mem_reserved
    }

    pub fn mem_pct(&self) -> f64 {
        pct(self.mem_used + self.mem_reserved, self.mem_total())
    }

    pub fn fan_avg(&self) -> Option<u32> {
        (!self.fan_pct.is_empty()).then(|| self.fan_pct.iter().sum::<u32>() / self.fan_pct.len() as u32)
    }

    pub fn power_pct(&self) -> Option<f64> {
        Some(pct(self.power? as u64, self.power_enforced.or(self.power_limit)? as u64))
    }

    /// VRAM held by no listed process: the driver, the display, other
    /// containers, what NVML can't attribute.
    pub fn mem_other(&self) -> u64 {
        let listed: u64 = self.procs.iter().filter_map(|p| p.mem).sum();
        self.mem_used.saturating_sub(listed)
    }
}

/// The GPM counters kept: name and what it means.
pub const GPM: [(&str, &str); 9] = [
    ("Graphics engine", "time the graphics or compute engine had work"),
    ("SM activity", "share of the SMs busy, averaged over time: the real load"),
    ("SM occupancy", "warps resident on the SMs against the most they hold"),
    ("Tensor cores", "time the SMs ran any tensor-core instruction"),
    ("Memory bandwidth", "share of the VRAM bandwidth in use"),
    ("FP32", "time the SMs ran single-precision math"),
    ("FP16", "time the SMs ran half-precision math"),
    ("FP64", "time the SMs ran double-precision math"),
    ("Integer", "time the SMs ran integer math"),
];

/// NVML's performance policies whose held-back time it counts: name, meaning.
pub const HELD: [(&str, &str); 6] = [
    ("Power", "held under the power limit"),
    ("Thermal", "held back by temperature"),
    ("Sync boost", "held with other GPUs of a sync-boost group"),
    ("Board limit", "held by the board's own limits"),
    ("Low utilization", "kept low because there was little work"),
    ("Reliability", "held by the board's reliability limits"),
];

pub fn pct(part: u64, whole: u64) -> f64 {
    if whole == 0 { 0.0 } else { part as f64 * 100.0 / whole as f64 }
}

// ---------- Throttle reasons ----------

/// How bad a clock limit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sev {
    Idle,
    Info,
    Warn,
    Bad,
}

/// NVML's clock event reasons: bit, short name, what it means, severity.
pub const THROTTLE: &[(u64, &str, &str, Sev)] = &[
    (0x1, "Idle", "Nothing to do: clocks rest low", Sev::Idle),
    (0x2, "App clocks", "Application clocks setting caps the clocks", Sev::Info),
    (0x4, "SW power cap", "Power draw reached the power limit", Sev::Warn),
    (0x8, "HW slowdown", "Hardware slowdown: too hot or power brake", Sev::Bad),
    (0x10, "Sync boost", "Held with other GPUs in a sync-boost group", Sev::Info),
    (0x20, "SW thermal", "Driver slows the GPU: temperature limit", Sev::Warn),
    (0x40, "HW thermal", "Hardware thermal slowdown: too hot", Sev::Bad),
    (0x80, "Power brake", "External power brake asserted", Sev::Bad),
    (0x100, "Display clock", "Display clock setting caps the clocks", Sev::Info),
];

/// The reasons set in `mask`, in table order.
pub fn throttle_reasons(mask: u64) -> Vec<(&'static str, &'static str, Sev)> {
    THROTTLE.iter().filter(|r| mask & r.0 != 0).map(|r| (r.1, r.2, r.3)).collect()
}

/// The worst reason set; `None` when the clocks are free.
pub fn throttle_worst(mask: u64) -> Option<Sev> {
    let order = |s: &Sev| match s {
        Sev::Idle => 0,
        Sev::Info => 1,
        Sev::Warn => 2,
        Sev::Bad => 3,
    };
    throttle_reasons(mask).into_iter().map(|r| r.2).max_by_key(order)
}

// ---------- Units ----------

const KIB: f64 = 1024.0;

pub fn bytes(b: u64) -> String {
    let b = b as f64;
    match b {
        _ if b >= KIB * KIB * KIB => format!("{:.2} GiB", b / (KIB * KIB * KIB)),
        _ if b >= KIB * KIB => format!("{:.0} MiB", b / (KIB * KIB)),
        _ if b >= KIB => format!("{:.0} KiB", b / KIB),
        _ => format!("{b:.0} B"),
    }
}

pub fn mib(b: u64) -> String {
    format!("{} MiB", b / (1024 * 1024))
}

/// KB/s as a rate.
pub fn rate(kbs: u32) -> String {
    let k = kbs as f64;
    match k {
        _ if k >= 1_000_000.0 => format!("{:.2} GB/s", k / 1_000_000.0),
        _ if k >= 1_000.0 => format!("{:.1} MB/s", k / 1_000.0),
        _ => format!("{k:.0} KB/s"),
    }
}

/// Watts: a tenth below 100 W, whole above (a tenth of 300 W is noise, and too wide for a gauge).
pub fn watts(mw: u32) -> String {
    match mw {
        ..99_950 => format!("{:.1} W", mw as f64 / 1000.0),
        _ => format!("{:.0} W", mw as f64 / 1000.0),
    }
}

pub fn temp(c: u32, fahrenheit: bool) -> String {
    if fahrenheit { format!("{:.0}°F", c as f64 * 9.0 / 5.0 + 32.0) } else { format!("{c}°C") }
}

/// What `wh` watt-hours cost at `price_milli` thousandths of `currency`
/// a kWh; none when no price is set.
pub fn cost(wh: f64, price_milli: u32, currency: &str) -> Option<String> {
    (price_milli > 0).then(|| {
        let c = wh / 1000.0 * price_milli as f64 / 1000.0;
        let n = if c > 0.0 && c < 0.005 { "< 0.01".to_string() } else { format!("{c:.2}") };
        format!("{n} {currency}").trim_end().to_string()
    })
}

/// Millijoules as watt-hours.
pub fn wh(mj: u64) -> f64 {
    mj as f64 / 3_600_000.0
}

/// A price typed as "0.30" or "0,30", as thousandths (300); none if it isn't one.
pub fn parse_price(s: &str) -> Option<u32> {
    let v: f64 = s.trim().replace(',', ".").parse().ok()?;
    (v.is_finite() && (0.0..=100.0).contains(&v)).then(|| (v * 1000.0).round() as u32)
}

pub fn energy(mj: u64) -> String {
    let wh = mj as f64 / 3_600_000.0;
    if wh >= 1000.0 { format!("{:.2} kWh", wh / 1000.0) } else { format!("{wh:.1} Wh") }
}

pub fn opt<T>(v: Option<T>, f: impl Fn(T) -> String) -> String {
    v.map_or_else(|| "—".into(), f)
}

/// "Gen 4 ×16"
pub fn link(gen_: Option<u32>, width: Option<u32>) -> String {
    match (gen_, width) {
        (Some(g), Some(w)) => format!("Gen {g} ×{w}"),
        (Some(g), None) => format!("Gen {g}"),
        (None, Some(w)) => format!("×{w}"),
        _ => "—".into(),
    }
}

/// One-way PCIe bandwidth, GB/s, from the per-lane rate (MT/s) and width,
/// with each generation's line encoding.
pub fn pcie_bw(mts: u32, width: u32) -> f64 {
    let enc = if mts <= 5000 { 8.0 / 10.0 } else { 128.0 / 130.0 };
    mts as f64 * enc * width as f64 / 8.0 / 1000.0
}

pub fn ago(secs: i64) -> String {
    match secs {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

// ---------- /proc ----------

/// `/proc/<pid>/cmdline`: NUL-separated words, joined by spaces, with what
/// looks like a secret masked: the value of a secret-named option
/// (`--api-key x`, `--token=x`, `HF_TOKEN=x`) and a password in a URL.
pub fn cmdline(raw: &[u8]) -> String {
    const MASK: &str = "•••";
    let secret = |name: &str| crate::cuda::SECRET.iter().any(|s| name.to_ascii_uppercase().contains(s));
    let mut hide_next = false;
    let mut out = vec![];
    for w in raw.split(|b| *b == 0).filter(|w| !w.is_empty()).map(String::from_utf8_lossy) {
        let hide = std::mem::take(&mut hide_next) && !w.starts_with('-');
        out.push(match w.split_once('=') {
            _ if hide => MASK.to_string(),
            Some((k, _)) if secret(k) => format!("{k}={MASK}"),
            _ => {
                hide_next = w.starts_with('-') && secret(&w);
                url_password(&w).unwrap_or_else(|| w.into_owned())
            }
        });
    }
    out.join(" ")
}

/// `w` with a URL's password masked (`https://me:pw@host` → `https://me:•••@host`); `None`: none in it.
fn url_password(w: &str) -> Option<String> {
    let start = w.find("://")? + 3;
    let host = start + w[start..].find(['/', '?', '#']).unwrap_or(w.len() - start);
    let at = start + w[start..host].rfind('@')?;
    let colon = start + w[start..at].find(':')?;
    Some(format!("{}•••{}", &w[..=colon], &w[at..]))
}

/// The real uid from `/proc/<pid>/status`.
pub fn status_uid(status: &str) -> Option<u32> {
    status.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().next()?.parse().ok()
}

/// The name `/etc/passwd` gives `uid`.
pub fn passwd_name(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|l| {
        let mut f = l.split(':');
        let name = f.next()?;
        (f.nth(1)?.parse::<u32>().ok()? == uid).then(|| name.to_string())
    })
}

// ---------- History ----------

/// The metrics kept over time, one series each. `Vram` counts the
/// driver's reserve too, as every "in use" figure does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum M {
    Gpu,
    MemCtl,
    Enc,
    Dec,
    Vram,
    Temp,
    Fan,
    Power,
    Limit,
    ClkGfx,
    ClkMem,
    ClkSm,
    ClkVideo,
    Tx,
    Rx,
    SmActive,
    SmOcc,
    Tensor,
    Dram,
    /// Held-back seconds since the driver loaded, by `HELD` reason.
    HeldPower,
    HeldThermal,
    HeldSync,
    HeldBoard,
    HeldLow,
    HeldRel,
}

pub const METRICS: usize = 25;

impl M {
    /// The value this metric takes in `s`; NaN where the GPU can't tell.
    pub fn of(self, s: &Sample) -> f32 {
        let f = |v: Option<u32>| v.map_or(f32::NAN, |v| v as f32);
        match self {
            M::Gpu => f(s.util_gpu),
            M::MemCtl => f(s.util_mem),
            M::Enc => f(s.util_enc),
            M::Dec => f(s.util_dec),
            // No memory read (a lost sample, a failed query): a gap, not 0 GiB.
            M::Vram if s.mem_total() == 0 => f32::NAN,
            M::Vram => ((s.mem_used + s.mem_reserved) as f64 / (1024.0 * 1024.0 * 1024.0)) as f32,
            M::Temp => f(s.temp),
            M::Fan => f(s.fan_avg()),
            M::Power => s.power.map_or(f32::NAN, |p| p as f32 / 1000.0),
            M::Limit => s.power_enforced.or(s.power_limit).map_or(f32::NAN, |p| p as f32 / 1000.0),
            M::ClkGfx => f(s.clk[0]),
            M::ClkSm => f(s.clk[1]),
            M::ClkMem => f(s.clk[2]),
            M::ClkVideo => f(s.clk[3]),
            M::Tx => s.pcie_tx.map_or(f32::NAN, |k| k as f32 / 1000.0),
            M::Rx => s.pcie_rx.map_or(f32::NAN, |k| k as f32 / 1000.0),
            M::SmActive => s.gpm[1].unwrap_or(f32::NAN),
            M::SmOcc => s.gpm[2].unwrap_or(f32::NAN),
            M::Tensor => s.gpm[3].unwrap_or(f32::NAN),
            M::Dram => s.gpm[4].unwrap_or(f32::NAN),
            M::HeldPower | M::HeldThermal | M::HeldSync | M::HeldBoard | M::HeldLow | M::HeldRel => {
                let i = self as usize - M::HeldPower as usize;
                s.held[i].map_or(f32::NAN, |ns| (ns as f64 / 1e9 % HELD_WRAP) as f32)
            }
        }
    }

    pub const ALL: [M; METRICS] = [
        M::Gpu,
        M::MemCtl,
        M::Enc,
        M::Dec,
        M::Vram,
        M::Temp,
        M::Fan,
        M::Power,
        M::Limit,
        M::ClkGfx,
        M::ClkMem,
        M::ClkSm,
        M::ClkVideo,
        M::Tx,
        M::Rx,
        M::SmActive,
        M::SmOcc,
        M::Tensor,
        M::Dram,
        M::HeldPower,
        M::HeldThermal,
        M::HeldSync,
        M::HeldBoard,
        M::HeldLow,
        M::HeldRel,
    ];

    /// The held-back metric of `HELD` reason `i`.
    pub fn held(i: usize) -> M {
        M::ALL[M::HeldPower as usize + i]
    }
}

/// Held-back seconds are kept modulo this: an f32 of months of seconds
/// steps by whole seconds, one of at most 18 h by under 10 ms.
pub const HELD_WRAP: f64 = 65_536.0;

/// The share of the time from the first to the last finite point that a
/// held-back seconds counter (modulo `HELD_WRAP`) grew: how much of the window it covers, %.
pub fn share_of_window(t: &[i64], secs: &[f32]) -> Option<f64> {
    let pts: Vec<(i64, f32)> = t.iter().copied().zip(secs.iter().copied()).filter(|p| p.1.is_finite()).collect();
    let ((t0, a), (t1, b)) = (*pts.first()?, *pts.last()?);
    let grew = (b as f64 - a as f64).rem_euclid(HELD_WRAP);
    (t1 > t0).then(|| (grew * 1000.0 / (t1 - t0) as f64 * 100.0).min(100.0))
}

/// A GPU's recent samples as columns: one `Vec<f32>` per metric, plus times.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    pub t: Vec<i64>,
    pub cols: Vec<Vec<f32>>,
}

impl History {
    /// Add `s`, keeping at most `keep` samples.
    pub fn push(&mut self, s: &Sample, keep: usize) {
        if self.cols.len() != METRICS {
            self.cols = vec![Vec::new(); METRICS];
        }
        self.t.push(s.t);
        for m in M::ALL {
            self.cols[m as usize].push(m.of(s));
        }
        let over = self.t.len().saturating_sub(keep.max(2));
        if over > 0 {
            self.t.drain(..over);
            self.cols.iter_mut().for_each(|c| _ = c.drain(..over));
        }
    }

    pub fn col(&self, m: M) -> &[f32] {
        self.cols.get(m as usize).map_or(&[], Vec::as_slice)
    }

    pub fn len(&self) -> usize {
        self.t.len()
    }

    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }
}

/// Min, mean and max of the finite values; `None` if there are none.
pub fn stats(v: &[f32]) -> Option<(f32, f32, f32)> {
    let (mut lo, mut hi, mut sum, mut n) = (f32::MAX, f32::MIN, 0.0f64, 0u32);
    for &x in v.iter().filter(|x| x.is_finite()) {
        lo = lo.min(x);
        hi = hi.max(x);
        sum += x as f64;
        n += 1;
    }
    (n > 0).then(|| (lo, (sum / n as f64) as f32, hi))
}

/// A "nice" axis top at or above `v`: 1, 2, 2.5 or 5 times a power of ten.
pub fn nice_max(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        return 1.0;
    }
    let p = 10f32.powf(v.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * p).find(|c| *c >= v * 0.999).unwrap_or(10.0 * p)
}

/// At most about `max` points: each run of points becomes its lowest and
/// highest, in their order (peaks stay; a run with none: a gap).
pub fn thin(v: &[f32], max: usize) -> std::borrow::Cow<'_, [f32]> {
    if v.len() <= max.max(4) {
        return v.into();
    }
    let k = v.len().div_ceil(max.max(4) / 2);
    let mut out = Vec::with_capacity(max + 2);
    for run in v.chunks(k) {
        let fin = run.iter().enumerate().filter(|(_, x)| x.is_finite());
        let lo = fin.clone().min_by(|a, b| a.1.total_cmp(b.1));
        let hi = fin.max_by(|a, b| a.1.total_cmp(b.1));
        match (lo, hi) {
            (Some(lo), Some(hi)) if lo.0 <= hi.0 => out.extend([*lo.1, *hi.1]),
            (Some(lo), Some(hi)) => out.extend([*hi.1, *lo.1]),
            _ => out.push(f32::NAN),
        }
    }
    out.into()
}

/// An SVG path through `v`, scaled into `w`×`h` with `top` at the top;
/// a gap (NaN) breaks the line. `area` closes it down to the bottom.
pub fn path(v: &[f32], top: f32, w: f32, h: f32, area: bool) -> String {
    use std::fmt::Write;
    let v = &thin(v, (2.0 * w) as usize)[..];
    let n = v.len();
    if n < 2 || top.is_nan() || top <= 0.0 {
        return String::new();
    }
    let dx = w / (n - 1) as f32;
    let y = |x: f32| h - (x / top).clamp(0.0, 1.0) * h;
    let mut d = String::with_capacity(n * 12);
    let mut run: Option<(f32, f32)> = None; // first x, last x of the current run
    let close = |d: &mut String, run: Option<(f32, f32)>| {
        if let (true, Some((x0, x1))) = (area, run) {
            _ = write!(d, "L{x1:.1},{h:.1}L{x0:.1},{h:.1}Z");
        }
    };
    for (i, &x) in v.iter().enumerate() {
        let px = i as f32 * dx;
        if !x.is_finite() {
            close(&mut d, run.take());
            continue;
        }
        let op = if run.is_some() { 'L' } else { 'M' };
        _ = write!(d, "{op}{px:.1},{:.1}", y(x));
        run = Some((run.map_or(px, |r| r.0), px));
    }
    close(&mut d, run);
    d
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_job_runs_until_now_or_for_what_it_ran() {
        let j = Job { start: 1_000, ms: 500, ..Default::default() };
        assert_eq!(j.ran(9_000), 500, "finished: its own time");
        assert_eq!(Job { running: true, ..j }.ran(9_000), 8_000, "running: so far");
    }


    #[test]
    fn energy_costs_at_the_price_set() {
        assert_eq!(cost(2000.0, 300, "€"), Some("0.60 €".into()), "2 kWh at 0.30");
        assert_eq!(cost(2000.0, 300, ""), Some("0.60".into()));
        assert_eq!(cost(2000.0, 0, "€"), None, "no price: no cost");
        assert_eq!(cost(4.0, 300, "€"), Some("< 0.01 €".into()), "a little is not nothing");
        assert_eq!((parse_price("0,305"), parse_price(" 0.3 "), parse_price("x"), parse_price("-1")), (Some(305), Some(300), None, None));
        assert_eq!(wh(3_600_000), 1.0);
    }

    use super::*;

    fn sample(t: i64, gpu: u32) -> Sample {
        Sample { t, util_gpu: Some(gpu), mem_used: 2 << 30, mem_free: 6 << 30, ..Default::default() }
    }

    #[test]
    fn units_read_as_people_write_them() {
        assert_eq!(bytes(3 << 30), "3.00 GiB");
        assert_eq!(bytes(512 << 20), "512 MiB");
        assert_eq!(bytes(100), "100 B");
        assert_eq!(rate(1_500), "1.5 MB/s");
        assert_eq!(rate(2_500_000), "2.50 GB/s");
        assert_eq!(watts(51_234), "51.2 W");
        assert_eq!((watts(99_949), watts(99_950), watts(132_450)), ("99.9 W".into(), "100 W".into(), "132 W".into()));
        assert_eq!(temp(100, true), "212°F");
        assert_eq!(temp(58, false), "58°C");
        assert_eq!(energy(3_600_000), "1.0 Wh");
        assert_eq!(energy(7_200_000_000), "2.00 kWh");
        assert_eq!(link(Some(5), Some(16)), "Gen 5 ×16");
        assert_eq!(opt(None::<u32>, |v| v.to_string()), "—");
        assert_eq!(ago(3725), "1h 2m");
    }

    #[test]
    fn pcie_bandwidth_follows_each_generations_encoding() {
        assert!((pcie_bw(2500, 16) - 4.0).abs() < 0.01, "gen1 8b/10b");
        assert!((pcie_bw(32000, 16) - 63.0).abs() < 0.1, "gen5 128b/130b");
    }

    #[test]
    fn throttle_masks_decode_worst_first() {
        assert_eq!(throttle_worst(0), None);
        assert_eq!(throttle_worst(0x1), Some(Sev::Idle));
        assert_eq!(throttle_worst(0x4 | 0x40), Some(Sev::Bad));
        let names: Vec<_> = throttle_reasons(0x4 | 0x20).into_iter().map(|r| r.0).collect();
        assert_eq!(names, ["SW power cap", "SW thermal"]);
    }

    #[test]
    fn proc_files_parse() {
        assert_eq!(cmdline(b"python\0train.py\0--fast\0"), "python train.py --fast");
        let long: Vec<f32> = (0..43_200).map(|i| if i == 20_000 { 99.0 } else { (i % 7) as f32 }).collect();
        let t = thin(&long, 2000);
        assert!(t.len() <= 2002 && t.contains(&99.0), "30 days of minutes: ~2000 points, the peak kept");
        assert_eq!(thin(&[1.0, 2.0], 2000).len(), 2, "short: as is");
        assert!(path(&[1.0, 2.0, 3.0], 0.0, 100.0, 50.0, false).is_empty(), "no top: no NaN path");
        assert_eq!(cmdline(b"srv\0--api-key\0sk-1\0--port\08080\0"), "srv --api-key ••• --port 8080");
        assert_eq!(cmdline(b"srv\0--token=abc\0HF_TOKEN=x\0-v\0"), "srv --token=••• HF_TOKEN=••• -v");
        assert_eq!(cmdline(b"git\0clone\0https://me:pw@host.example/r.git\0"), "git clone https://me:•••@host.example/r.git");
        assert_eq!(cmdline(b"curl\0https://host.example/a@b\0"), "curl https://host.example/a@b", "an @ in the path is no password");
        assert_eq!(cmdline(b"x\0--password\0--verbose\0"), "x --password --verbose", "a flag after it is no value");
        assert_eq!(status_uid("Name:\tx\nUid:\t1000\t1000\t1000\t1000\n"), Some(1000));
        let pw = "root:x:0:0:root:/root:/bin/sh\nada:x:1000:1000::/home/ada:/bin/sh\n";
        assert_eq!(passwd_name(pw, 1000).as_deref(), Some("ada"));
        assert_eq!(passwd_name(pw, 7), None);
    }

    #[test]
    fn memory_shares_add_up() {
        let mut s = sample(0, 1);
        s.mem_reserved = 1 << 30;
        s.procs = vec![Proc { mem: Some(1 << 30), ..Default::default() }, Proc::default()];
        assert_eq!(s.mem_total(), 9 << 30);
        assert_eq!(s.mem_other(), 1 << 30, "used minus what processes hold");
        assert!((s.mem_pct() - 100.0 / 3.0).abs() < 0.01);
        assert_eq!(Sample { fan_pct: vec![30, 50], ..s.clone() }.fan_avg(), Some(40));
        assert_eq!(s.power_pct(), None, "no power reading");
    }

    #[test]
    fn history_keeps_the_newest_and_gaps_stay_gaps() {
        let mut h = History::default();
        for i in 0..10 {
            h.push(&sample(i, i as u32 * 10), 4);
        }
        assert_eq!(h.t, [6, 7, 8, 9]);
        assert_eq!(h.col(M::Gpu), [60.0, 70.0, 80.0, 90.0]);
        assert!(h.col(M::Temp).iter().all(|x| x.is_nan()), "no temperature read");
        assert_eq!(stats(h.col(M::Gpu)), Some((60.0, 75.0, 90.0)));
        assert_eq!(stats(h.col(M::Temp)), None);
    }

    #[test]
    fn vram_without_a_memory_read_is_a_gap() {
        assert!(M::Vram.of(&Sample::default()).is_nan(), "lost or unread: not 0 GiB");
        assert_eq!(M::Vram.of(&sample(0, 0)), 2.0);
    }

    #[test]
    fn metrics_are_listed_in_their_own_order() {
        assert!(M::ALL.iter().enumerate().all(|(i, m)| *m as usize == i), "ALL[i] is metric i");
        assert_eq!(M::held(1), M::HeldThermal);
    }

    #[test]
    fn held_time_is_a_share_of_the_window() {
        // 10 s window; the counter grew 2.5 s: held 25 % of the time.
        assert_eq!(share_of_window(&[0, 5_000, 10_000], &[100.0, 101.0, 102.5]), Some(25.0));
        assert_eq!(share_of_window(&[0, 10_000], &[f32::NAN, 1.0]), None, "one point is no window");
        assert_eq!(share_of_window(&[0, 1_000], &[0.0, 9.0]), Some(100.0), "never above all of it");
        assert_eq!(share_of_window(&[0, 10_000], &[65_535.0, 4.0]), Some(50.0), "across the wrap");
        let at = |ns: u64| Sample { held: [None, None, None, None, Some(ns), None], ..Default::default() };
        let days_200 = 200 * 86_400 * 1_000_000_000;
        let (a, b) = (M::HeldLow.of(&at(days_200)), M::HeldLow.of(&at(days_200 + 250_000_000)));
        assert!(((b - a) - 0.25).abs() < 0.01, "a quarter second after 200 days still shows: {}", b - a);
    }

    #[test]
    fn axes_and_paths() {
        assert_eq!(nice_max(73.0), 100.0);
        assert_eq!(nice_max(180.0), 200.0);
        assert_eq!(nice_max(21.0), 25.0);
        assert_eq!(nice_max(0.0), 1.0);
        assert_eq!(path(&[0.0, 10.0], 10.0, 100.0, 50.0, false), "M0.0,50.0L100.0,0.0");
        assert_eq!(path(&[5.0, f32::NAN, 5.0, 5.0], 10.0, 30.0, 10.0, false), "M0.0,5.0M20.0,5.0L30.0,5.0");
        assert_eq!(path(&[0.0, 10.0], 10.0, 10.0, 10.0, true), "M0.0,10.0L10.0,0.0L10.0,10.0L0.0,10.0Z");
        assert_eq!(path(&[1.0], 1.0, 1.0, 1.0, false), "", "one point is no line");
    }
}
