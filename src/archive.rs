//! The long history: per GPU, one row of averages a minute, kept 30 days
//! in its own SQLite file (`history.db` beside the app's state); and CSV.
use crate::model::{History, Sample};
use aio::db::{Db, Opts, Sql};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const KEEP_DAYS: i64 = 30;
const MINUTE: i64 = 60_000;

/// The columns kept: name in the file and in CSV.
pub const COLS: [&str; 8] = ["gpu_util", "sm_activity", "vram_gib", "temp_c", "power_w", "clock_mhz", "fan_pct", "mem_ctl_util"];

/// One GPU's averages over one minute; NaN where it couldn't tell.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub gpu: String,
    /// The minute's start, ms since the epoch.
    pub t: i64,
    pub v: [f64; COLS.len()],
}

fn values(s: &Sample) -> [f64; COLS.len()] {
    let f = |v: Option<u32>| v.map_or(f64::NAN, f64::from);
    [
        f(s.util_gpu),
        s.gpm[1].map_or(f64::NAN, f64::from),
        if s.mem_total() == 0 { f64::NAN } else { (s.mem_used + s.mem_reserved) as f64 / (1u64 << 30) as f64 },
        f(s.temp),
        s.power.map_or(f64::NAN, |p| p as f64 / 1000.0),
        f(s.clk[0]),
        f(s.fan_avg()),
        f(s.util_mem),
    ]
}

/// A row as a sample, so the live charts can draw it.
pub fn to_sample(r: &Row) -> Sample {
    let u = |v: f64| v.is_finite().then(|| v.round() as u32);
    Sample {
        t: r.t,
        util_gpu: u(r.v[0]),
        gpm: [None, r.v[1].is_finite().then_some(r.v[1] as f32), None, None, None, None, None, None, None],
        mem_used: if r.v[2].is_finite() { (r.v[2] * (1u64 << 30) as f64) as u64 } else { 0 },
        temp: u(r.v[3]),
        power: r.v[4].is_finite().then(|| (r.v[4] * 1000.0) as u32),
        clk: [u(r.v[5]), None, None, None],
        fan_pct: u(r.v[6]).into_iter().collect(),
        util_mem: u(r.v[7]),
        ..Default::default()
    }
}

/// Rows as one `History`, for the charts.
pub fn history(rows: &[Row]) -> History {
    let mut h = History::default();
    rows.iter().for_each(|r| h.push(&to_sample(r), usize::MAX));
    h
}

/// Sums samples into per-minute averages.
#[derive(Default)]
pub struct Rollup {
    minute: i64,
    acc: BTreeMap<String, [(f64, u32); COLS.len()]>,
}

impl Rollup {
    /// Add one tick (`gpus[i]` names `now[i]`); the rows of a minute that ended.
    pub fn add(&mut self, gpus: &[String], now: &[Sample]) -> Vec<Row> {
        let Some(t) = now.first().map(|s| s.t - s.t.rem_euclid(MINUTE)) else { return vec![] };
        let done = if t != self.minute { self.flush() } else { vec![] };
        self.minute = t;
        // A lost GPU (or one with no UUID) adds nothing: no minute of zeros.
        for (gpu, s) in gpus.iter().zip(now).filter(|(g, s)| !s.lost && !g.is_empty()) {
            let acc = self.acc.entry(gpu.clone()).or_insert([(0.0, 0); COLS.len()]);
            for (a, v) in acc.iter_mut().zip(values(s)) {
                if v.is_finite() {
                    *a = (a.0 + v, a.1 + 1);
                }
            }
        }
        done
    }

    fn flush(&mut self) -> Vec<Row> {
        let t = self.minute;
        std::mem::take(&mut self.acc)
            .into_iter()
            .map(|(gpu, acc)| Row { gpu, t, v: acc.map(|(sum, n)| if n == 0 { f64::NAN } else { sum / n as f64 }) })
            .collect()
    }
}

/// The energy the rows add up to, Wh (a row: its average power for a minute).
pub fn energy_wh(rows: &[Row]) -> f64 {
    rows.iter().map(|r| r.v[4]).filter(|w| w.is_finite()).sum::<f64>() / 60.0
}

/// Rows as CSV: a header, then a line per row, times in UTC (RFC 3339).
pub fn csv(rows: &[Row]) -> String {
    let mut out = format!("gpu,time,{}\n", COLS.join(","));
    for r in rows {
        let time = chrono::DateTime::from_timestamp_millis(r.t).map(|t| t.to_rfc3339()).unwrap_or_default();
        let vals: Vec<String> = r.v.iter().map(|v| if v.is_finite() { format!("{v:.2}") } else { String::new() }).collect();
        out.push_str(&format!("{},{time},{}\n", r.gpu, vals.join(",")));
    }
    out
}

/// The live window as CSV: one line per sample, every charted metric.
pub fn csv_live(gpu: &str, h: &History) -> String {
    use crate::model::{HELD_WRAP, M};
    let held = M::HeldPower as usize..=M::HeldRel as usize;
    let names: Vec<String> = M::ALL.iter().map(|m| if held.contains(&(*m as usize)) { format!("{m:?}_s_mod_{HELD_WRAP}") } else { format!("{m:?}") }).collect();
    let mut out = format!("gpu,time,{}\n", names.join(","));
    for (i, t) in h.t.iter().enumerate() {
        let time = chrono::DateTime::from_timestamp_millis(*t).map(|t| t.to_rfc3339()).unwrap_or_default();
        let vals: Vec<String> = h.cols.iter().map(|c| c.get(i).filter(|v| v.is_finite()).map(|v| format!("{v}")).unwrap_or_default()).collect();
        out.push_str(&format!("{gpu},{time},{}\n", vals.join(",")));
    }
    out
}

// ---------- The file ----------

static DB: OnceLock<Option<Db>> = OnceLock::new();
static DEMO_DB: OnceLock<Option<Db>> = OnceLock::new();

/// The history file, opened once; none in a test world or if it can't open.
/// The demo's simulated GPUs keep theirs in memory, never in the person's file.
fn db() -> Option<&'static Db> {
    let open = |path: std::path::PathBuf| Db::open(path, Opts::default()).inspect_err(|e| eprintln!("[history] can't open: {e}")).ok();
    match crate::live::is_demo() {
        true => DEMO_DB.get_or_init(|| open(":memory:".into())),
        false => DB.get_or_init(|| (!aio::paths::in_sandbox()).then(|| aio::paths::app_dirs().ok()).flatten().and_then(|d| open(d.data.join("history.db")))),
    }
    .as_ref()
}

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS minutes (gpu TEXT NOT NULL, t INTEGER NOT NULL, gpu_util REAL, sm_activity REAL, \
     vram_gib REAL, temp_c REAL, power_w REAL, clock_mhz REAL, fan_pct REAL, mem_ctl_util REAL, PRIMARY KEY (gpu, t)) WITHOUT ROWID";

/// The minute prune finds old rows by time without reading the whole table.
const BY_TIME: &str = "CREATE INDEX IF NOT EXISTS minutes_t ON minutes (t)";

fn sql(v: f64) -> Sql {
    if v.is_finite() { Sql::Real(v) } else { Sql::Null }
}

fn insert() -> String {
    format!("INSERT OR REPLACE INTO minutes (gpu, t, {}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)", COLS.join(", "))
}

fn params(r: Row) -> Vec<Sql> {
    [Sql::Text(r.gpu), Sql::Integer(r.t)].into_iter().chain(r.v.into_iter().map(sql)).collect()
}

/// Keep `rows`, and drop what is older than `KEEP_DAYS`.
pub async fn write(rows: Vec<Row>) {
    let Some(db) = db() else { return };
    if rows.is_empty() {
        return;
    }
    let cutoff = rows[0].t - KEEP_DAYS * 24 * 60 * MINUTE;
    let mut batch = vec![(SCHEMA.to_string(), vec![]), (BY_TIME.to_string(), vec![])];
    batch.extend(rows.into_iter().map(|r| (insert(), params(r))));
    batch.push(("DELETE FROM minutes WHERE t < ?1".into(), vec![Sql::Integer(cutoff)]));
    if let Err(e) = db.batch(batch).await {
        eprintln!("[history] write failed: {e}");
    }
}

/// GPU `gpu`'s rows since `since` (ms), oldest first.
pub async fn read(gpu: String, since: i64) -> Result<Vec<Row>, String> {
    let Some(db) = db() else { return Ok(vec![]) };
    db.execute(SCHEMA, vec![]).await.map_err(|e| e.to_string())?;
    let q = format!("SELECT t, {} FROM minutes WHERE gpu = ?1 AND t >= ?2 ORDER BY t", COLS.join(", "));
    let got = db.query(&q, vec![Sql::Text(gpu.clone()), Sql::Integer(since)]).await.map_err(|e| e.to_string())?;
    let num = |v: &Sql| match v {
        Sql::Real(f) => *f,
        Sql::Integer(i) => *i as f64,
        _ => f64::NAN,
    };
    Ok(got
        .rows
        .iter()
        .map(|r| {
            let t = match r.first() {
                Some(Sql::Integer(t)) => *t,
                _ => 0,
            };
            let mut v = [f64::NAN; COLS.len()];
            v.iter_mut().zip(&r[1..]).for_each(|(slot, x)| *slot = num(x));
            Row { gpu: gpu.clone(), t, v }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: i64, util: u32) -> Sample {
        Sample { t, util_gpu: Some(util), temp: Some(50), power: Some(10_000), mem_used: 1 << 30, ..Default::default() }
    }

    #[test]
    fn a_minute_becomes_one_row_of_averages() {
        let mut r = Rollup::default();
        let gpus = ["GPU-a".to_string()];
        assert!(r.add(&gpus, &[s(60_000, 10)]).is_empty());
        assert!(r.add(&gpus, &[s(90_000, 30)]).is_empty(), "same minute");
        let rows = r.add(&gpus, &[s(120_000, 99)]);
        assert_eq!(rows.len(), 1, "the first minute ended");
        let row = &rows[0];
        assert_eq!((row.gpu.as_str(), row.t), ("GPU-a", 60_000));
        assert_eq!(row.v[0], 20.0, "average load");
        assert_eq!(row.v[2], 1.0, "1 GiB");
        assert_eq!(row.v[4], 10.0, "10 W");
        assert!(row.v[1].is_nan(), "no SM activity read");
    }

    #[test]
    fn rows_round_trip_into_charts_and_csv() {
        let row = Row { gpu: "GPU-a".into(), t: 0, v: [20.0, f64::NAN, 1.5, 50.0, 10.0, 2100.0, 30.0, 4.0] };
        let back = to_sample(&row);
        assert_eq!((back.util_gpu, back.temp, back.power, back.fan_avg()), (Some(20), Some(50), Some(10_000), Some(30)));
        assert_eq!(history(&[row.clone(), row.clone()]).len(), 2);
        assert_eq!(energy_wh(&[row.clone(), row.clone()]), 20.0 / 60.0, "two minutes at 10 W");
        let text = csv(&[row]);
        assert_eq!(text.lines().next(), Some("gpu,time,gpu_util,sm_activity,vram_gib,temp_c,power_w,clock_mhz,fan_pct,mem_ctl_util"));
        assert_eq!(text.lines().nth(1), Some("GPU-a,1970-01-01T00:00:00+00:00,20.00,,1.50,50.00,10.00,2100.00,30.00,4.00"));
    }

    #[test]
    fn the_file_keeps_rows_and_reads_them_back() {
        // The real file path is the app's; here the same SQL on a memory db.
        aio::rt().block_on(async {
            let db = Db::open(":memory:", Opts::default()).unwrap();
            db.execute(SCHEMA, vec![]).await.unwrap();
            let row = Row { gpu: "GPU-a".into(), t: 60_000, v: [1.0, f64::NAN, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0] };
            db.execute(&insert(), params(row)).await.unwrap();
            let got = db.query("SELECT sm_activity, power_w FROM minutes", vec![]).await.unwrap();
            assert_eq!(got.rows[0], vec![Sql::Null, Sql::Real(4.0)], "NaN is stored as NULL");
        });
    }
}
