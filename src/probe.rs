//! Where the numbers come from: NVML (the driver's own library, loaded at
//! run time) on a real machine, a simulated pair of GPUs in tests.
use crate::model::{Info, Job, Jobs, Proc, Sample, System};

/// A source of GPU readings.
pub trait Probe: Send {
    fn system(&self) -> System;
    fn infos(&self) -> Vec<Info>;
    /// One sample per GPU, stamped `now` (ms since the epoch).
    fn sample(&mut self, now: i64) -> Vec<Sample>;
    /// GPU `g`'s accounting and its jobs.
    fn jobs(&mut self, g: u32) -> Jobs;
    /// App `pid`'s CUDA side (its libraries and settings).
    fn inside(&self, pid: u32) -> crate::cuda::Inside {
        #[cfg(not(target_arch = "wasm32"))]
        return crate::cuda::read(pid);
        #[cfg(target_arch = "wasm32")]
        crate::cuda::Inside::default()
    }
}

/// Simulated GPUs are shown in place of real ones (asked for, or a test).
pub static DEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set (to anything) to start on the simulated GPUs.
pub const DEMO_ENV: &str = "NVPULSE_DEMO";

/// The simulated GPUs, and `DEMO` set.
pub fn demo() -> Box<dyn Probe> {
    DEMO.store(true, std::sync::atomic::Ordering::Relaxed);
    Box::new(Sim::default())
}

/// The probe for this run: simulated in a test world or when asked for, NVML elsewhere.
pub fn open() -> Box<dyn Probe> {
    if aio::paths::in_sandbox() || std::env::var_os(DEMO_ENV).is_some() {
        return demo();
    }
    #[cfg(not(target_arch = "wasm32"))]
    return nv::open();
    #[cfg(target_arch = "wasm32")]
    Box::new(Sim::default())
}

// ---------- Simulated ----------

/// Two GPUs whose load moves on a fixed, repeatable wave: a desktop and a training run.
#[derive(Default)]
pub struct Sim {
    tick: u32,
    /// The newest sample's time (ms): the demo's jobs end and start before it.
    now: i64,
}

impl Probe for Sim {
    fn jobs(&mut self, g: u32) -> Jobs {
        let (gib, hour) = (1u64 << 30, 3_600_000);
        // The running one started 3 h ago; the one before crashed 5 h ago (the demo log's Xid 31).
        let list = match g {
            0 => vec![],
            _ => vec![
                Job { pid: 1001, running: true, start: self.now - 3 * hour, gpu: Some(88), mem: Some(53), peak: Some(gib * 176 / 10), ..Default::default() },
                Job { pid: 990, start: self.now - 5 * hour - 600_000, ms: 600_000, gpu: Some(85), mem: Some(60), peak: Some(18 * gib), ..Default::default() },
            ],
        };
        Jobs { on: Some(g != 0), list }
    }

    fn inside(&self, pid: u32) -> crate::cuda::Inside {
        use crate::cuda::{Inside, LIBS, Lib};
        let lib = |stem: &str, v: Option<&str>| {
            let k = LIBS.iter().find(|k| k.0 == stem).expect("a known library");
            Lib { name: k.1, what: k.2, version: v.map(String::from) }
        };
        match pid {
            1001 => Inside {
                runtime: Some("12.8.90".into()),
                libs: vec![lib("libcudart", Some("12.8.90")), lib("libcuda", Some("595.99.02")), lib("libcublas", Some("12.8.5.5")), lib("libtorch_cuda", None)],
                env: vec![("CUDA_VISIBLE_DEVICES".into(), "1".into())],
                error: None,
            },
            _ => Inside { error: Some("another user's app: only what the driver says".into()), ..Default::default() },
        }
    }

    fn system(&self) -> System {
        System { driver: "595.99.02".into(), cuda: "13.2".into(), nvml: "13.595.99".into(), error: None }
    }

    fn infos(&self) -> Vec<Info> {
        (0..2)
            .map(|i| Info {
                index: i,
                name: format!("Simulated GPU {i}"),
                uuid: format!("GPU-0000000{i}-sim"),
                arch: "Blackwell".into(),
                compute_cap: "12.0".into(),
                bus_id: format!("00000000:0{}:00.0", i + 1),
                cores: Some(8960),
                bus_width: Some(192),
                mem_total: 24 << 30,
                max_clk: [Some(2617), Some(2617), Some(14001), Some(2347)],
                pcie_max_gen: Some(5),
                pcie_max_width: Some(16),
                pcie_max_speed: Some(32000),
                power_min: Some(80_000),
                power_max: Some(145_000),
                power_default: Some(145_000),
                t_shutdown: Some(98),
                t_slowdown: Some(95),
                t_gpu_max: Some(93),
                fans: 1,
                fan_range: Some((30, 100)),
                offset_range: [Some((-500, 1000)), Some((-1000, 3000))],
                gfx_clocks: vec![2617, 1500, 210],
                mem_clocks: vec![14001, 810, 405],
                ..Default::default()
            })
            .collect()
    }

    fn sample(&mut self, now: i64) -> Vec<Sample> {
        self.tick += 1;
        self.now = now;
        let t = self.tick as f32;
        let gib = |tenths: u64| (tenths << 30) / 10;
        // GPU 0 runs a desktop, light and uneven; GPU 1 a training run, busy,
        // with a short dip every two minutes (a checkpoint saved).
        let wave = [
            9.0 + 5.0 * (t / 9.0).sin() + 3.0 * (t * 0.7).sin(),
            if self.tick % 120 < 8 { 16.0 } else { 91.0 + 4.0 * (t / 6.0).sin() + 2.0 * (t * 1.3).sin() },
        ];
        (0..2u32)
            .map(|i| {
                let util = wave[i as usize].clamp(0.0, 100.0) as u32;
                let busy = util >= 20;
                let proc = |pid, name: &str, cmd: &str, kind, mem, sm| Proc {
                    pid,
                    name: name.into(),
                    cmd: cmd.into(),
                    user: "ada".into(),
                    kind,
                    mem: Some(mem),
                    sm: Some(sm),
                    ..Default::default()
                };
                let (used, procs) = match i {
                    0 => (gib(14), vec![proc(1000, "Xorg", "/usr/lib/xorg/Xorg :0", "G", gib(6), util * 6 / 10), proc(1010, "firefox", "/usr/lib/firefox/firefox", "G", gib(4), util * 4 / 10)]),
                    _ => (gib(182), vec![proc(1001, "python3", "python3 train.py --epochs 40", "C", gib(175), util)]),
                };
                let fan = if i == 0 { 30 + util / 4 } else { 35 + util * 45 / 100 };
                Sample {
                    t: now,
                    util_gpu: Some(util),
                    util_mem: Some(util * 6 / 10),
                    util_enc: Some(0),
                    util_dec: Some(if i == 0 { 12 } else { 0 }),
                    mem_used: used,
                    mem_free: (24 << 30) - used,
                    mem_reserved: 0,
                    temp: Some(if i == 0 { 42 + util / 4 } else { 45 + util * 3 / 10 }),
                    fan_pct: vec![fan],
                    fan_rpm: vec![900 + fan * 25],
                    fan_manual: vec![false],
                    power: Some(if i == 0 { 18_000 + util * 900 } else { 22_000 + util * 1150 }),
                    power_limit: Some(145_000),
                    power_enforced: Some(145_000),
                    // mJ since the driver loaded: a few hours' worth, then about a second's per sample.
                    energy: Some(3_600_000 * [200, 950][i as usize] + [25_000, 110_000][i as usize] * self.tick as u64),
                    clk: [Some(210 + util * 24), Some(210 + util * 24), Some(if busy { 14001 } else { 810 }), Some(1000 + util * 8)],
                    pstate: Some(if busy { 0 } else { 8 }),
                    throttle: Some(if util < 5 { 0x1 } else { 0 }),
                    pcie_tx: Some(util * 100),
                    pcie_rx: Some(util * 300),
                    pcie_gen: Some(if busy { 5 } else { 1 }),
                    pcie_width: Some(16),
                    persistence: Some(false),
                    compute_mode: Some("Default"),
                    gpm: [Some(util as f32), Some(util as f32 * 0.8), Some(util as f32 * 0.5), Some(util as f32 * 0.3), Some(util as f32 * 0.4), Some(util as f32 * 0.6), Some(0.0), Some(0.0), Some(1.0)],
                    held: [Some(self.tick as u64 * 100_000_000), Some(0), Some(0), Some(0), Some(self.tick as u64 * 500_000_000), Some(0)],
                    procs,
                    ..Default::default()
                }
            })
            .collect()
    }
}

// ---------- NVML ----------

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod nv {
    use super::*;
    use crate::model;
    use nvml_wrapper::enum_wrappers::device::{
        Clock, ComputeMode, EccCounter, MemoryError, PcieUtilCounter, TemperatureSensor, TemperatureThreshold,
    };
    use nvml_wrapper::enums::device::{FanControlPolicy, UsedGpuMemory};
    use nvml_wrapper::{Device, Nvml};
    use std::collections::BTreeMap;

    const CLOCKS: [Clock; 4] = [Clock::Graphics, Clock::SM, Clock::Memory, Clock::Video];

    pub fn open() -> Box<dyn Probe> {
        // nvml-wrapper 0.13 loads the runtime library (libnvidia-ml.so.1), not the dev package's .so.
        match Nvml::init() {
            // Kept for the process's life: GPM samples borrow it from one tick to the next.
            Ok(nvml) => Box::new(Nv::new(Box::leak(Box::new(nvml)))),
            Err(e) => Box::new(Missing(format!("NVML could not start: {e}. Is the NVIDIA driver installed and loaded?"))),
        }
    }

    /// No driver: one system line that says why, and no GPUs.
    struct Missing(String);

    impl Probe for Missing {
        fn system(&self) -> System {
            System { error: Some(self.0.clone()), ..Default::default() }
        }
        fn infos(&self) -> Vec<Info> {
            vec![]
        }
        fn sample(&mut self, _: i64) -> Vec<Sample> {
            vec![]
        }
        fn jobs(&mut self, _: u32) -> Jobs {
            Jobs::default()
        }
    }

    /// A GPM sample and when it was taken.
    type Gpm = (std::time::Instant, nvml_wrapper::GpmSample<'static>);

    struct Nv {
        nvml: &'static Nvml,
        /// Per GPU: the GPM sample counters are measured from, and the last counters.
        gpm_prev: Vec<Option<Gpm>>,
        gpm_last: Vec<[Option<f32>; crate::model::GPM.len()]>,
        count: u32,
        /// Per GPU: the newest process-utilization timestamp seen (µs).
        seen: Vec<u64>,
        /// Per GPU: what never changes while the driver runs (fan count, ECC, GPM).
        fixed: Vec<(u32, bool, bool)>,
        passwd: String,
    }

    impl Nv {
        fn new(nvml: &'static Nvml) -> Self {
            let count = nvml.device_count().unwrap_or(0);
            let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
            let fixed = (0..count)
                .map(|i| {
                    nvml.device_by_index(i).map_or((0, false, false), |d| {
                        let ecc = d.is_ecc_enabled().is_ok_and(|e| e.currently_enabled);
                        (d.num_fans().unwrap_or(0), ecc, d.gpm_support().unwrap_or(false))
                    })
                })
                .collect();
            let gpm_prev = (0..count).map(|_| None).collect();
            let gpm_last = vec![Default::default(); count as usize];
            Self { nvml, gpm_prev, gpm_last, count, seen: vec![0; count as usize], fixed, passwd }
        }

        fn dev(&self, i: u32) -> Option<Device<'static>> {
            self.nvml.device_by_index(i).ok()
        }
    }

    fn s(r: Result<String, nvml_wrapper::error::NvmlError>) -> String {
        r.unwrap_or_default()
    }

    impl Probe for Nv {
        fn jobs(&mut self, g: u32) -> Jobs {
            let Some(d) = self.dev(g) else { return Jobs::default() };
            let on = d.is_accounting_enabled().ok();
            let mut pids = if on == Some(true) { d.accounting_pids().unwrap_or_default() } else { vec![] };
            pids.sort_unstable();
            pids.dedup();
            let mut list: Vec<Job> = pids
                .into_iter()
                .filter_map(|pid| {
                    let s = d.accounting_stats_for(pid).ok()?;
                    Some(Job {
                        pid,
                        running: s.is_running,
                        start: (s.start_time / 1000) as i64,
                        ms: s.time,
                        gpu: s.gpu_utilization,
                        mem: s.memory_utilization,
                        peak: s.max_memory_usage,
                    })
                })
                .collect();
            list.sort_by_key(|j| std::cmp::Reverse(j.start));
            Jobs { on, list }
        }

        fn system(&self) -> System {
            let cuda = self.nvml.sys_cuda_driver_version().ok().map(|v| {
                format!("{}.{}", nvml_wrapper::cuda_driver_version_major(v), nvml_wrapper::cuda_driver_version_minor(v))
            });
            System {
                driver: s(self.nvml.sys_driver_version()),
                cuda: cuda.unwrap_or_default(),
                nvml: s(self.nvml.sys_nvml_version()),
                error: (self.count == 0).then(|| "The driver answers but sees no NVIDIA GPU.".into()),
            }
        }

        fn infos(&self) -> Vec<Info> {
            // One per GPU, a lost one too: every list lines up by NVML index.
            (0..self.count)
                .map(|i| self.dev(i).map_or_else(|| Info { index: i, name: format!("GPU {i} (not answering)"), ..Default::default() }, |d| info(self.nvml, i, &d)))
                .collect()
        }

        /// Every GPU at once, each on its own thread: a PCIe read without
        /// GPM waits 20 ms on the driver, so one after another adds up.
        fn sample(&mut self, now: i64) -> Vec<Sample> {
            let prev = std::mem::take(&mut self.gpm_prev);
            // What the threads share (the GPM samples, not shareable, move into them).
            let (nvml, fixed, seen, passwd, last) = (self.nvml, &self.fixed, &self.seen, &self.passwd, &self.gpm_last);
            // Per GPU: its sample and process-utilization stamp, and the GPM sample to keep.
            type Read = (Option<(Sample, u64)>, Option<Gpm>);
            let read: Vec<Read> = std::thread::scope(|sc| {
                let jobs: Vec<_> = prev
                    .into_iter()
                    .enumerate()
                    .map(|(i, prev)| {
                        sc.spawn(move || {
                            let Ok(d) = nvml.device_by_index(i as u32) else { return (None, None) };
                            let (fans, ecc, gpm) = fixed[i];
                            let next = gpm.then(|| d.gpm_sample().ok().map(|s| (std::time::Instant::now(), s))).flatten();
                            // GPM needs a long window (its counters read 0 under ~1 s on
                            // some GPUs): too short, keep the older sample and let it grow,
                            // showing the last counters meanwhile. Too long (a pause) or
                            // this read failed: start over, with no counters this tick.
                            let (mut x, keep) = match (prev, next) {
                                (Some(a), Some(b)) if (GPM_MIN..=GPM_MAX).contains(&(b.0 - a.0)) => {
                                    let mut x = sample(&d, now, fans, ecc, false);
                                    deep(nvml, &a.1, &b.1, &mut x);
                                    (x, Some(b))
                                }
                                (Some(a), Some(b)) if b.0 - a.0 < GPM_MIN => (Sample { gpm: last[i], ..sample(&d, now, fans, ecc, true) }, Some(a)),
                                (_, b) => (sample(&d, now, fans, ecc, true), b),
                            };
                            let (procs, seen) = procs(&d, seen[i], passwd);
                            x.procs = procs;
                            (Some((x, seen)), keep)
                        })
                    })
                    .collect();
                jobs.into_iter().map(|j| j.join().unwrap_or((None, None))).collect()
            });
            let mut out = Vec::with_capacity(read.len());
            for (i, (r, gpm)) in read.into_iter().enumerate() {
                self.gpm_prev.push(gpm);
                // A GPU that didn't answer keeps its place, marked lost.
                match r {
                    Some((x, seen)) => {
                        self.seen[i] = seen;
                        self.gpm_last[i] = x.gpm;
                        out.push(x);
                    }
                    None => out.push(Sample { t: now, lost: true, ..Default::default() }),
                }
            }
            out
        }
    }

    /// The offset range NVML allows for one clock domain (not wrapped by
    /// nvml-wrapper: asked of the library directly).
    fn offset_range(
        f: unsafe fn(&nvml_wrapper_sys::bindings::NvmlLib, nvml_wrapper_sys::bindings::nvmlDevice_t, *mut i32, *mut i32) -> u32,
        nvml: &Nvml,
        d: &Device,
    ) -> Option<(i32, i32)> {
        let (mut lo, mut hi) = (0i32, 0i32);
        // SAFETY: `d` is a live handle of `nvml`; both outputs are plain ints.
        let code = unsafe { f(nvml.lib(), d.handle(), &mut lo, &mut hi) };
        (code == 0 && lo < hi).then_some((lo, hi))
    }

    /// The graphics clocks GPU `d` offers at memory clock `mem`. Asked of NVML
    /// directly: the wrapper takes INSUFFICIENT_SIZE as success and hands back
    /// 128 zeros when a GPU has more steps (Blackwell has hundreds).
    fn gfx_clocks(nvml: &Nvml, d: &Device, mem: u32) -> Vec<u32> {
        let mut buf = vec![0u32; 2048];
        let mut n = buf.len() as u32;
        // SAFETY: `d` is a live handle of `nvml`; `buf` has room for `n` clocks.
        let code = unsafe { nvml.lib().nvmlDeviceGetSupportedGraphicsClocks(d.handle(), mem, &mut n, buf.as_mut_ptr()) };
        if code != 0 {
            return vec![];
        }
        buf.truncate(n as usize);
        buf
    }

    pub(crate) fn info(nvml: &Nvml, index: u32, d: &Device) -> Info {
        let pci = d.pci_info().ok();
        let limits = d.power_management_limit_constraints().ok();
        let th = |t| d.temperature_threshold(t).ok();
        let top_mem = d.supported_memory_clocks().ok().and_then(|v| v.into_iter().max());
        let acoustic = match (
            th(TemperatureThreshold::AcousticMin),
            th(TemperatureThreshold::AcousticCurr),
            th(TemperatureThreshold::AcousticMax),
        ) {
            (Some(a), Some(b), Some(c)) => Some((a, b, c)),
            _ => None,
        };
        Info {
            index,
            name: s(d.name()),
            uuid: s(d.uuid()),
            serial: s(d.serial()),
            vbios: s(d.vbios_version()),
            part_number: s(d.board_part_number()),
            brand: d.brand().map(|b| format!("{b:?}")).unwrap_or_default(),
            arch: d.architecture().map(|a| a.to_string()).unwrap_or_default(),
            compute_cap: d.cuda_compute_capability().map(|c| format!("{}.{}", c.major, c.minor)).unwrap_or_default(),
            bus_id: pci.as_ref().map(|p| p.bus_id.clone()).unwrap_or_default(),
            pci_id: pci.as_ref().map(|p| format!("{:04x}:{:04x}", p.pci_device_id & 0xffff, p.pci_device_id >> 16)).unwrap_or_default(),
            subsys_id: pci.as_ref().and_then(|p| p.pci_sub_system_id).map(|v| format!("{v:08x}")).unwrap_or_default(),
            inforom: s(d.info_rom_image_version()),
            gsp: s(d.gsp_firmware_version()),
            minor: d.minor_number().ok(),
            irq: d.irq_num().ok(),
            numa: d.numa_node_id().ok(),
            multi_gpu_board: d.is_multi_gpu_board().ok(),
            cores: d.num_cores().ok(),
            bus_width: d.memory_bus_width().ok(),
            mem_total: d.memory_info().map(|m| m.total).unwrap_or(0),
            bar1_total: d.bar1_memory_info().ok().map(|b| b.total),
            max_clk: CLOCKS.map(|c| d.max_clock_info(c).ok()),
            pcie_max_gen: d.max_pcie_link_gen().ok(),
            pcie_max_width: d.max_pcie_link_width().ok(),
            pcie_max_speed: d.max_pcie_link_speed().ok().and_then(|s| s.as_integer()),
            power_min: limits.as_ref().map(|l| l.min_limit),
            power_max: limits.as_ref().map(|l| l.max_limit),
            power_default: d.power_management_limit_default().ok(),
            t_shutdown: th(TemperatureThreshold::Shutdown),
            t_slowdown: th(TemperatureThreshold::Slowdown),
            t_gpu_max: th(TemperatureThreshold::GpuMax),
            t_mem_max: th(TemperatureThreshold::MemoryMax),
            t_acoustic: acoustic,
            fans: d.num_fans().unwrap_or(0),
            fan_range: d.min_max_fan_speed().ok(),
            ecc: d.is_ecc_enabled().ok().map(|e| e.currently_enabled),
            gfx_clocks: top_mem.map(|m| gfx_clocks(nvml, d, m)).unwrap_or_default(),
            mem_clocks: d.supported_memory_clocks().unwrap_or_default(),
            offset_range: [
                offset_range(nvml_wrapper_sys::bindings::NvmlLib::nvmlDeviceGetGpcClkMinMaxVfOffset, nvml, d),
                offset_range(nvml_wrapper_sys::bindings::NvmlLib::nvmlDeviceGetMemClkMinMaxVfOffset, nvml, d),
            ],
        }
    }

    /// GPM's counters are the difference of two samples at least this far apart.
    const GPM_MIN: std::time::Duration = std::time::Duration::from_millis(900);
    /// … and at most this far: 3 of the longest sampling periods, past it the counters span a pause.
    const GPM_MAX: std::time::Duration = std::time::Duration::from_millis(3 * crate::prefs::INTERVALS[crate::prefs::INTERVALS.len() - 1] as u64);

    /// The GPM counters between two samples, into `x`: `GPM`'s, and PCIe
    /// traffic (MiB/s), which replaces NVML's 20 ms-per-read counter.
    fn deep(nvml: &Nvml, a: &nvml_wrapper::GpmSample, b: &nvml_wrapper::GpmSample, x: &mut Sample) {
        use nvml_wrapper::enums::gpm::GpmMetricId::*;
        let ids = [GraphicsUtil, SmUtil, SmOccupancy, AnyTensorUtil, DramBwUtil, Fp32Util, Fp16Util, Fp64Util, IntegerUtil, PcieTxPerSec, PcieRxPerSec];
        let Ok(got) = nvml_wrapper::gpm::gpm_metrics_get(nvml, a, b, &ids) else { return };
        let v: Vec<Option<f64>> = got.into_iter().map(|r| r.ok().map(|m| m.value).filter(|v| v.is_finite())).collect();
        for (i, slot) in x.gpm.iter_mut().enumerate() {
            *slot = v.get(i).copied().flatten().map(|p| p.clamp(0.0, 100.0) as f32);
        }
        let kbs = |mib: Option<f64>| mib.map(|m| (m * 1048.576) as u32);
        x.pcie_tx = kbs(v.get(9).copied().flatten()).or(x.pcie_tx);
        x.pcie_rx = kbs(v.get(10).copied().flatten()).or(x.pcie_rx);
    }

    fn sample(d: &Device, now: i64, fans: u32, ecc_on: bool, pcie: bool) -> Sample {
        // TX and RX each wait 20 ms on the driver: read side by side, and
        // only without GPM, which counts them for free.
        let (pcie_tx, pcie_rx) = if !pcie {
            (None, None)
        } else {
            std::thread::scope(|sc| {
                let tx = sc.spawn(|| d.pcie_throughput(PcieUtilCounter::Send).ok());
                let rx = d.pcie_throughput(PcieUtilCounter::Receive).ok();
                (tx.join().ok().flatten(), rx)
            })
        };
        use nvml_wrapper::enum_wrappers::device::PerformancePolicy as P;
        let held = [P::Power, P::Thermal, P::SyncBoost, P::BoardLimit, P::LowUtilization, P::Reliability]
            .map(|p| d.violation_status(p).ok().map(|v| v.violation_time));
        let util = d.utilization_rates().ok();
        let mem = d.memory_info().ok();
        let enc = d.encoder_stats().ok();
        let fan: Vec<(u32, u32, bool)> = (0..fans)
            .filter_map(|f| {
                let manual = d.fan_control_policy(f).ok() == Some(FanControlPolicy::Manual);
                Some((d.fan_speed(f).ok()?, d.fan_speed_rpm(f).unwrap_or(0), manual))
            })
            .collect();
        Sample {
            t: now,
            lost: false,
            util_gpu: util.as_ref().map(|u| u.gpu),
            util_mem: util.as_ref().map(|u| u.memory),
            util_enc: d.encoder_utilization().ok().map(|u| u.utilization),
            util_dec: d.decoder_utilization().ok().map(|u| u.utilization),
            mem_used: mem.as_ref().map_or(0, |m| m.used),
            mem_free: mem.as_ref().map_or(0, |m| m.free),
            mem_reserved: mem.as_ref().map_or(0, |m| m.reserved),
            bar1_used: d.bar1_memory_info().ok().map(|b| b.used),
            temp: d.temperature(TemperatureSensor::Gpu).ok(),
            // Per fan that answers, its three reads together (0 RPM: unknown), so they line up.
            fan_pct: fan.iter().map(|f| f.0).collect(),
            fan_rpm: fan.iter().map(|f| f.1).collect(),
            fan_manual: fan.iter().map(|f| f.2).collect(),
            power: d.power_usage().ok(),
            power_limit: d.power_management_limit().ok(),
            power_enforced: d.enforced_power_limit().ok(),
            energy: d.total_energy_consumption().ok(),
            clk: CLOCKS.map(|c| d.clock_info(c).ok()),
            offset: [d.gpc_clock_vf_offset().ok(), d.mem_clock_vf_offset().ok()],
            pstate: d.performance_state().ok().map(|p| p.as_c()),
            throttle: d.current_throttle_reasons().ok().map(|r| r.bits()),
            pcie_tx,
            pcie_rx,
            pcie_gen: d.current_pcie_link_gen().ok(),
            pcie_width: d.current_pcie_link_width().ok(),
            pcie_replays: d.pcie_replay_counter().ok(),
            persistence: d.is_in_persistent_mode().ok(),
            compute_mode: d.compute_mode().ok().map(|m| match m {
                ComputeMode::Default => "Default",
                ComputeMode::ExclusiveThread => "Exclusive thread",
                ComputeMode::Prohibited => "Prohibited",
                ComputeMode::ExclusiveProcess => "Exclusive process",
            }),
            display_active: d.is_display_active().ok(),
            enc_sessions: enc.as_ref().map(|e| e.session_count),
            enc_fps: enc.as_ref().map(|e| e.average_fps),
            enc_latency: enc.as_ref().map(|e| e.average_latency),
            ecc_errors: ecc_on.then(|| {
                [MemoryError::Corrected, MemoryError::Uncorrected]
                    .into_iter()
                    .filter_map(|k| d.total_ecc_errors(k, EccCounter::Volatile).ok())
                    .sum()
            }),
            gpm: Default::default(),
            held,
            procs: vec![],
        }
    }

    /// The GPU's processes, compute and graphics merged by pid, with their
    /// recent utilization; and the newest utilization timestamp seen.
    fn procs(d: &Device, seen: u64, passwd: &str) -> (Vec<Proc>, u64) {
        let mut by: BTreeMap<u32, Proc> = BTreeMap::new();
        for (list, kind) in [(d.running_compute_processes(), "C"), (d.running_graphics_processes(), "G")] {
            for p in list.unwrap_or_default() {
                let mem = match p.used_gpu_memory {
                    UsedGpuMemory::Used(b) => Some(b),
                    UsedGpuMemory::Unavailable => None,
                };
                let e = by.entry(p.pid).or_insert_with(|| Proc { pid: p.pid, kind, ..Default::default() });
                if e.kind != kind {
                    e.kind = "C+G";
                }
                e.mem = match (e.mem, mem) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
            }
        }
        let mut newest = seen;
        // No sample since the last read is an idle process (NotFound): 0 %.
        // A GPU that can't tell at all leaves them unknown.
        let utils = match d.process_utilization_stats(seen) {
            Ok(v) => Some(v),
            Err(nvml_wrapper::error::NvmlError::NotFound) => Some(vec![]),
            Err(_) => None,
        };
        if utils.is_some() {
            for p in by.values_mut() {
                (p.sm, p.mem_util, p.enc, p.dec) = (Some(0), Some(0), Some(0), Some(0));
            }
        }
        // The newest sample per pid since the last read (NVML's order is its own).
        let mut utils = utils.unwrap_or_default();
        utils.sort_by_key(|u| u.timestamp);
        for u in utils {
            newest = newest.max(u.timestamp);
            if let Some(p) = by.get_mut(&u.pid) {
                p.sm = Some(u.sm_util);
                p.mem_util = Some(u.mem_util);
                p.enc = Some(u.enc_util);
                p.dec = Some(u.dec_util);
            }
        }
        for p in by.values_mut() {
            let dir = format!("/proc/{}", p.pid);
            p.name = std::fs::read_to_string(format!("{dir}/comm")).map(|n| n.trim().to_string()).unwrap_or_default();
            p.cmd = std::fs::read(format!("{dir}/cmdline")).map(|c| model::cmdline(&c)).unwrap_or_default();
            p.user = std::fs::read_to_string(format!("{dir}/status"))
                .ok()
                .and_then(|st| model::status_uid(&st))
                .map(|uid| model::passwd_name(passwd, uid).unwrap_or_else(|| uid.to_string()))
                .unwrap_or_default();
            if p.name.is_empty() {
                p.name = if p.cmd.is_empty() { "(hidden)".into() } else { p.cmd.clone() };
            }
        }
        (by.into_values().collect(), newest)
    }
}
