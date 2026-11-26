//! What a CUDA app is made of, read from outside: the GPU libraries it
//! loaded (`/proc/<pid>/maps`) and its CUDA settings (`/proc/<pid>/environ`);
//! and its jobs, as NVML's accounting mode keeps them.

/// A GPU library an app loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lib {
    pub name: &'static str,
    /// What it is for, in a few words.
    pub what: &'static str,
    /// From the file name (`libcublas.so.12.8.5.5`: "12.8.5.5").
    pub version: Option<String>,
}

/// One app's CUDA side.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inside {
    /// The CUDA runtime's version (`libcudart`), when it loaded one.
    pub runtime: Option<String>,
    pub libs: Vec<Lib>,
    /// CUDA settings from its environment (only known, harmless names).
    pub env: Vec<(String, String)>,
    /// Why nothing could be read (another user's app…).
    pub error: Option<String>,
}

/// Library file stem → name, what it is for. The CUDA runtime is the app's own copy of CUDA.
pub const LIBS: &[(&str, &str, &str)] = &[
    ("libcudart", "CUDA runtime", "the app's own CUDA version"),
    ("libcuda", "CUDA driver API", "talks to the driver"),
    ("libcublas", "cuBLAS", "matrix math"),
    ("libcublasLt", "cuBLASLt", "fast matrix multiply"),
    ("libcudnn", "cuDNN", "neural-network layers"),
    ("libnvinfer", "TensorRT", "optimized inference"),
    ("libnccl", "NCCL", "talks between GPUs"),
    ("libcufft", "cuFFT", "Fourier transforms"),
    ("libcurand", "cuRAND", "random numbers"),
    ("libcusparse", "cuSPARSE", "sparse matrices"),
    ("libcusolver", "cuSOLVER", "linear algebra solvers"),
    ("libnvrtc", "NVRTC", "compiles kernels while running"),
    ("libnvJitLink", "nvJitLink", "links kernels while running"),
    ("libcupti", "CUPTI", "a profiler is hooked in"),
    ("libnvToolsExt", "NVTX", "marks ranges for profilers"),
    ("libnvjpeg", "nvJPEG", "JPEG on the GPU"),
    ("libnvcuvid", "NVDEC", "video decoding"),
    ("libnvidia-encode", "NVENC", "video encoding"),
    ("libtorch_cuda", "PyTorch", "deep learning framework"),
    ("libtensorflow_framework", "TensorFlow", "deep learning framework"),
    ("xla_extension", "JAX / XLA", "deep learning compiler"),
    ("libonnxruntime_providers_cuda", "ONNX Runtime", "model inference"),
    ("libggml-cuda", "ggml (llama.cpp)", "local LLM inference"),
    ("libctranslate2", "CTranslate2", "transformer inference"),
];

/// Environment names worth showing: CUDA's own, and frameworks' GPU knobs.
const ENV_PREFIXES: &[&str] = &["CUDA_", "PYTORCH_CUDA_", "PYTORCH_NVML_", "TF_GPU_", "TF_FORCE_GPU_", "XLA_PYTHON_CLIENT_", "NCCL_", "GGML_CUDA_"];
const ENV_NAMES: &[&str] = &["NVIDIA_VISIBLE_DEVICES", "NVIDIA_DRIVER_CAPABILITIES"];
/// A name with one of these could hold a secret, or a path or address of
/// this machine (`CUDA_CACHE_PATH`, `NCCL_COMM_ID`): never shown.
pub const SECRET: &[&str] = &["KEY", "TOKEN", "SECRET", "PASS", "AUTH", "CRED"];
const PRIVATE: &[&str] = &["PATH", "DIR", "FILE", "HOST", "ADDR", "IFNAME", "PORT", "COMM_ID", "URL"];

/// A library file's stem and version: `/x/libcudart-d0da41ae.so.11.0` → ("libcudart", "11.0").
pub fn split_lib(path: &str) -> Option<(&str, Option<String>)> {
    let file = path.rsplit('/').next()?;
    let (stem, rest) = file.split_once(".so")?;
    let version = rest.strip_prefix('.').filter(|v| !v.is_empty() && v.split('.').all(|p| p.parse::<u32>().is_ok()));
    // Wheels add a hash to a bundled copy's name: libcudart-d0da41ae.
    let stem = match stem.rsplit_once('-') {
        Some((s, h)) if h.len() == 8 && h.chars().all(|c| c.is_ascii_hexdigit()) => s,
        _ => stem,
    };
    Some((stem, version.map(String::from)))
}

/// The known GPU libraries in a `maps` file, each once, in `LIBS`' order.
pub fn libs(maps: &str) -> Vec<Lib> {
    let found: std::collections::BTreeMap<&str, Option<String>> = maps
        .lines()
        .filter_map(|l| l.split_whitespace().nth(5))
        .filter_map(split_lib)
        .filter(|(stem, _)| LIBS.iter().any(|k| k.0 == *stem))
        .collect();
    LIBS.iter().filter_map(|(stem, name, what)| found.get(stem).map(|v| Lib { name, what, version: v.clone() })).collect()
}

/// The CUDA settings in an `environ` file (NUL-separated), sorted, each
/// name once (the first, as `getenv` reads it); secrets and paths never.
pub fn env(environ: &[u8]) -> Vec<(String, String)> {
    let mut out = std::collections::BTreeMap::new();
    environ
        .split(|b| *b == 0)
        .filter_map(|kv| std::str::from_utf8(kv).ok()?.split_once('='))
        .filter(|(k, _)| ENV_NAMES.contains(k) || ENV_PREFIXES.iter().any(|p| k.starts_with(p)))
        .filter(|(k, _)| !SECRET.iter().chain(PRIVATE).any(|s| k.contains(s)))
        .for_each(|(k, v)| _ = out.entry(k.to_string()).or_insert_with(|| v.to_string()));
    out.into_iter().collect()
}

/// How an app's CUDA runtime fits the driver's CUDA version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// At most what the driver supports.
    Yes,
    /// A newer minor of the driver's major: it runs (CUDA's minor version
    /// compatibility), but code compiled at run time (PTX) and the newest calls fail.
    Minor,
    /// A newer major: it doesn't run.
    No,
}

/// "12.8.90" against "13.2": how the runtime fits the driver.
/// `None` when either can't be read.
pub fn runtime_fits(runtime: &str, driver_cuda: &str) -> Option<Fit> {
    let mm = |v: &str| {
        let mut p = v.split('.').map(|x| x.parse::<u32>().ok());
        Some((p.next()??, p.next().flatten().unwrap_or(0)))
    };
    let (r, d) = (mm(runtime)?, mm(driver_cuda)?);
    Some(match () {
        _ if r <= d => Fit::Yes,
        _ if r.0 == d.0 => Fit::Minor,
        _ => Fit::No,
    })
}

/// Read app `pid`'s CUDA side from `/proc`.
#[cfg(not(target_arch = "wasm32"))]
pub fn read(pid: u32) -> Inside {
    let at = |f: &str| format!("/proc/{pid}/{f}");
    let why = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "another user's app: only what the driver says".to_string(),
        std::io::ErrorKind::NotFound => "the app ended".to_string(),
        _ => e.to_string(),
    };
    // Bytes, not UTF-8: one odd file name in the map must not hide the rest.
    match std::fs::read(at("maps")).map(|b| String::from_utf8_lossy(&b).into_owned()) {
        Ok(maps) => {
            let libs = libs(&maps);
            let runtime = libs.iter().find(|l| l.name == "CUDA runtime").and_then(|l| l.version.clone());
            Inside { runtime, libs, env: std::fs::read(at("environ")).map(|e| env(&e)).unwrap_or_default(), error: None }
        }
        Err(e) => Inside { error: Some(why(e)), ..Default::default() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_names_give_their_versions() {
        assert_eq!(split_lib("/usr/lib/libcublas.so.12.8.5.5"), Some(("libcublas", Some("12.8.5.5".into()))));
        assert_eq!(split_lib("/site/nvidia/libcudart-d0da41ae.so.11.0"), Some(("libcudart", Some("11.0".into()))));
        assert_eq!(split_lib("/x/libggml-cuda.so.0.22.0"), Some(("libggml-cuda", Some("0.22.0".into()))));
        assert_eq!(split_lib("/torch/lib/libtorch_cuda.so"), Some(("libtorch_cuda", None)));
        assert_eq!(split_lib("/x/libfoo.so.1.2-beta"), Some(("libfoo", None)));
        assert_eq!(split_lib("[heap]"), None);
    }

    #[test]
    fn maps_name_each_gpu_library_once() {
        let maps = "7f00-7f01 r--p 0 08:01 1 /opt/b/libcudart.so.12.8.90\n\
                    7f01-7f02 r-xp 0 08:01 1 /opt/b/libcudart.so.12.8.90\n\
                    7f02-7f03 r--p 0 08:01 2 /usr/lib/libcuda.so.595.99.02\n\
                    7f03-7f04 r--p 0 08:01 3 /opt/b/libggml-cuda.so.0.22.0\n\
                    7f04-7f05 r--p 0 08:01 4 /usr/lib/libc.so.6\n\
                    7f05-7f06 rw-p 0 00:00 0\n";
        let names: Vec<_> = libs(maps).iter().map(|l| l.name).collect();
        assert_eq!(names, ["CUDA runtime", "CUDA driver API", "ggml (llama.cpp)"]);
        assert_eq!(libs(maps)[0].version.as_deref(), Some("12.8.90"));
    }

    #[test]
    fn only_cuda_settings_and_never_secrets() {
        let e = b"HOME=/home/a\0CUDA_VISIBLE_DEVICES=1\0NVIDIA_API_KEY=x\0CUDA_AUTH_TOKEN=y\0PYTORCH_CUDA_ALLOC_CONF=expandable_segments:True\0\
                  CUDA_CACHE_PATH=/home/a/.nv\0NCCL_COMM_ID=10.0.0.1:1234\0CUDA_VISIBLE_DEVICES=0\0\0";
        assert_eq!(env(e), [("CUDA_VISIBLE_DEVICES".into(), "1".into()), ("PYTORCH_CUDA_ALLOC_CONF".into(), "expandable_segments:True".into())]);
    }

    #[test]
    fn a_runtime_newer_than_the_driver_does_not_fit() {
        assert_eq!(runtime_fits("12.8.90", "13.2"), Some(Fit::Yes));
        assert_eq!(runtime_fits("13.2.1", "13.2"), Some(Fit::Yes));
        assert_eq!(runtime_fits("13.3", "13.2"), Some(Fit::Minor), "same major: runs, without PTX");
        assert_eq!(runtime_fits("14.0", "13.2"), Some(Fit::No));
        assert_eq!(runtime_fits("12", "x"), None);
    }
}
