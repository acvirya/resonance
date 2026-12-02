use super::{
    CHUNK_SAMPLES, PROFILE, Result,
    analysis::{Chunk, MAX_CHUNKS, POOLED, Probes},
    settings::{self, Settings},
    store::{self, Job},
};
use crate::{
    catalogue::Catalogue,
    downloads::Downloads,
    persistence::{err, now},
};
use half::f16;
use ort::{ep, session::Session, value::Tensor};
use rusqlite::{Connection, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Output, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::{Manager, Runtime};
use tokio::sync::{Notify, OnceCell};

const PROBE_HASH: &str = "1b331a9899c3ed8febfc3558ddd6dd8462ab885401052f0db43b94c0a14d7e13";
const GRAPH_FP16_HASH: &str = "695fc067c671eea4242a75155bf82a5d6a3f3351e3154127b7eea1cdd87a128f";
const GRAPH_FP32_HASH: &str = "fc89af0ee940f3d27554df41e5926f4f9d83bff4564f514ecef8f6ab9516f9c6";
const ORT_LIBRARY: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else {
    "libonnxruntime.so"
};
const CUDA_LIBRARIES: [&str; 2] = if cfg!(windows) {
    [
        "onnxruntime_providers_cuda.dll",
        "onnxruntime_providers_shared.dll",
    ]
} else {
    [
        "libonnxruntime_providers_cuda.so",
        "libonnxruntime_providers_shared.so",
    ]
};

fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut shell = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        shell.creation_flags(0x08000000);
    }
    shell
}

fn hash(path: &Path) -> Result<String> {
    let mut file = BufReader::with_capacity(128 * 1024, File::open(path).map_err(err)?);
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest).map_err(err)?;
    Ok(format!("{:x}", digest.finalize()))
}

struct Decoder {
    process: Child,
    stdout: ChildStdout,
}

impl Decoder {
    fn open(ffmpeg: &Path, file: &Path) -> Result<Self> {
        let mut process = command(ffmpeg)
            .args(["-nostdin", "-v", "error", "-xerror", "-threads", "1", "-i"])
            .arg(file)
            .args([
                "-map",
                "0:a:0",
                "-ac",
                "1",
                "-ar",
                "24000",
                "-c:a",
                "pcm_f32le",
                "-f",
                "f32le",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(err)?;
        let stdout = process
            .stdout
            .take()
            .ok_or("Cannot open decoded audio pipe")?;
        Ok(Self { process, stdout })
    }

    fn chunk(&mut self) -> Result<Option<Vec<f32>>> {
        let mut bytes = vec![0; CHUNK_SAMPLES * 4];
        let mut read = 0;
        while read < bytes.len() {
            let size = self.stdout.read(&mut bytes[read..]).map_err(err)?;
            if size == 0 {
                break;
            }
            read += size;
        }
        if read < bytes.len() && !self.process.wait().map_err(err)?.success() {
            return Err("FFmpeg could not decode the complete audio".into());
        }
        if read % 4 != 0 {
            return Err("Invalid decoded audio sample".into());
        }
        Ok((read != 0).then(|| {
            bytes[..read]
                .chunks_exact(4)
                .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
                .collect()
        }))
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Model {
    session: Session,
    probes: Probes,
    cuda: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ModelConfig {
    threads: usize,
    cuda: bool,
}

impl Model {
    fn open(root: &Path, config: ModelConfig) -> Result<Self> {
        let probe_file = root.join("probes.json");
        if hash(&probe_file)? != PROBE_HASH {
            return Err("MERT probe integrity check failed".into());
        }
        let probes = serde_json::from_reader(File::open(probe_file).map_err(err)?).map_err(err)?;
        let library = root.join(ORT_LIBRARY);
        if !library.is_file() {
            return Err("The desktop ONNX Runtime package is missing".into());
        }
        ort::init_from(&library).map_err(err)?.commit();
        if config.cuda
            && let Ok(session) = Self::open_cuda(root, config.threads)
        {
            return Ok(Self {
                session,
                probes,
                cuda: true,
            });
        }
        let cpu = root.join("mert-fp32.onnx");
        if hash(&cpu)? != GRAPH_FP32_HASH {
            return Err("MERT CPU graph integrity check failed".into());
        }
        let session = Session::builder()
            .map_err(err)?
            .with_intra_threads(config.threads)
            .map_err(err)?
            .commit_from_file(cpu)
            .map_err(err)?;
        Ok(Self {
            session,
            probes,
            cuda: false,
        })
    }

    fn open_cuda(root: &Path, threads: usize) -> Result<Session> {
        let graph = root.join("mert-fp16.onnx");
        if hash(&graph)? != GRAPH_FP16_HASH {
            return Err("MERT GPU graph integrity check failed".into());
        }
        let provider = ep::CUDA::default()
            .with_tf32(false)
            .with_conv_algorithm_search(ep::cuda::ConvAlgorithmSearch::Heuristic)
            .build()
            .error_on_failure();
        Session::builder()
            .map_err(err)?
            .with_intra_threads(threads)
            .map_err(err)?
            .with_execution_providers([provider])
            .map_err(err)?
            .commit_from_file(graph)
            .map_err(err)
    }

    fn backend(&self) -> &'static str {
        if self.cuda { "CUDA FP16" } else { "CPU FP32" }
    }

    fn infer(&mut self, chunks: Vec<Vec<f32>>) -> Result<Vec<Chunk>> {
        let length = chunks.first().ok_or("No audio samples")?.len();
        let batch = chunks.len();
        let width = length.max(400);
        let values = chunks.into_iter().flat_map(|mut samples| {
            let mean = samples.iter().sum::<f32>() / length as f32;
            let variance = samples.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / length as f32;
            let divisor = (variance + 1e-7).sqrt();
            samples.iter_mut().for_each(|x| *x = (*x - mean) / divisor);
            samples.resize(width, 0.);
            samples
        });
        let output = if self.cuda {
            let tensor = Tensor::from_array((
                [batch, width],
                values.map(f16::from_f32).collect::<Vec<_>>(),
            ))
            .map_err(err)?;
            self.session
                .run(ort::inputs!["waveform"=>tensor])
                .map_err(err)?
        } else {
            let tensor =
                Tensor::from_array(([batch, width], values.collect::<Vec<_>>())).map_err(err)?;
            self.session
                .run(ort::inputs!["waveform"=>tensor])
                .map_err(err)?
        };
        let (shape, pooled) = output
            .get("pooled")
            .ok_or("Missing MERT output")?
            .try_extract_tensor::<f32>()
            .map_err(err)?;
        if shape.as_ref() != [batch as i64, 5, 768] || pooled.iter().any(|x| !x.is_finite()) {
            return Err("Invalid MERT output tensor".into());
        }
        Ok(pooled
            .chunks_exact(POOLED)
            .map(|slice| Chunk {
                samples: length,
                pooled: slice.to_vec(),
            })
            .collect())
    }
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Status {
    pub phase: String,
    pub current: Option<String>,
    pub backend: Option<String>,
    pub gpu_fallback: bool,
    pub completed_chunks: usize,
    pub cooldown_until: Option<i64>,
    pub thermal_telemetry: bool,
    pub error: Option<String>,
}

#[derive(Default)]
struct Budget {
    since: Option<Instant>,
    resume_at: Option<Instant>,
}

impl Budget {
    fn check(
        &mut self,
        settings: &Settings,
        battery: Option<u8>,
        temperature: Option<u8>,
        now: Instant,
    ) -> Option<(&'static str, Option<Duration>)> {
        if self.resume_at.is_some_and(|time| time > now) {
            return Some(("Cooling down", self.resume_at.map(|time| time - now)));
        }
        self.resume_at = None;
        if battery.is_some_and(|percent| percent < settings.minimum_battery) {
            return Some(("Waiting for battery level", None));
        }
        let cooldown = match temperature {
            Some(degrees) if degrees >= settings.maximum_temperature => {
                Some(settings.thermal_cooldown_seconds)
            }
            None if self.since.is_some_and(|since| {
                now.duration_since(since)
                    >= Duration::from_secs(settings.max_inference_seconds.into())
            }) =>
            {
                Some(settings.inference_cooldown_seconds)
            }
            _ => None,
        };
        if let Some(seconds) = cooldown {
            let pause = Duration::from_secs(seconds.into());
            self.resume_at = Some(now + pause);
            self.since = None;
            return Some(("Cooling down", Some(pause)));
        }
        None
    }
}

#[cfg(windows)]
fn battery() -> Option<u8> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // The function initializes this stack-allocated Win32 status structure.
    (unsafe { GetSystemPowerStatus(&mut status) } != 0
        && status.ACLineStatus == 0
        && status.BatteryLifePercent <= 100)
        .then_some(status.BatteryLifePercent)
}

#[cfg(target_os = "linux")]
fn battery() -> Option<u8> {
    std::fs::read_dir("/sys/class/power_supply")
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if std::fs::read_to_string(path.join("status")).ok()?.trim() != "Discharging" {
                return None;
            }
            std::fs::read_to_string(path.join("capacity"))
                .ok()?
                .trim()
                .parse::<u8>()
                .ok()
        })
        .min()
}

#[derive(Default)]
struct Thermal {
    sampled: Option<Instant>,
    value: Option<u8>,
}

fn gpu_query(field: &str) -> Command {
    let mut query = command("nvidia-smi");
    query.args([
        "--id=0",
        &format!("--query-gpu={field}"),
        "--format=csv,noheader,nounits",
    ]);
    query.stderr(Stdio::null());
    query
}

fn gpu_value(output: Output) -> Option<String> {
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?;
    let value = value.trim();
    (!value.is_empty() && value != "[N/A]").then(|| value.to_owned())
}

fn gpu_metric(metric: &str) -> Option<u64> {
    gpu_query(metric)
        .output()
        .ok()
        .and_then(gpu_value)
        .and_then(|value| value.parse().ok())
}

impl Thermal {
    fn temperature(&mut self, cuda: bool) -> Option<u8> {
        if self
            .sampled
            .is_some_and(|time| time.elapsed() < Duration::from_secs(10))
        {
            return self.value;
        }
        self.sampled = Some(Instant::now());
        self.value = if cuda {
            // Query the same device index as the default CUDA execution provider.
            gpu_metric("temperature.gpu").and_then(|value| u8::try_from(value).ok())
        } else {
            cpu_temperature()
        };
        self.value
    }
}

#[cfg(windows)]
fn process_memory() -> Option<u64> {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    counters.cb = std::mem::size_of_val(&counters) as u32;
    // The handle is for this process and the provided buffer has the requested size.
    (unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) } != 0)
        .then_some(counters.WorkingSetSize as u64)
}

#[cfg(target_os = "linux")]
fn process_memory() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()
        .map(|kb| kb * 1024)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BenchmarkSample {
    chunks: usize,
    chunks_per_second: f64,
    p95_chunk_completion_ms: f64,
    peak_worker_ram_bytes: Option<u64>,
    peak_device_vram_bytes: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Benchmark {
    backend: &'static str,
    recommended: usize,
    samples: Vec<BenchmarkSample>,
    stopped: Option<String>,
}

#[cfg(windows)]
fn cpu_temperature() -> Option<u8> {
    None
}

#[cfg(target_os = "linux")]
fn cpu_temperature() -> Option<u8> {
    std::fs::read_dir("/sys/class/thermal")
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let sensor = std::fs::read_to_string(path.join("type"))
                .ok()?
                .to_lowercase();
            if !sensor.contains("cpu") && !sensor.contains("x86_pkg") {
                return None;
            }
            let milli = std::fs::read_to_string(path.join("temp"))
                .ok()?
                .trim()
                .parse::<i64>()
                .ok()?;
            u8::try_from(milli / 1000).ok()
        })
        .max()
}

pub(crate) struct Worker {
    root: PathBuf,
    ffmpeg: PathBuf,
    pub(super) wake: Notify,
    force: AtomicBool,
    active: AtomicBool,
    cancel: AtomicBool,
    status: Mutex<Status>,
    budget: Mutex<Budget>,
    model: Mutex<Option<(ModelConfig, Model)>>,
    gpu_device: OnceCell<Option<String>>,
}

impl Worker {
    pub(crate) fn new(mut root: PathBuf, ffmpeg: PathBuf) -> Arc<Self> {
        if let Some(path) = runtime_override() {
            root = path;
        }
        Arc::new(Self {
            root,
            ffmpeg,
            wake: Notify::new(),
            force: false.into(),
            active: false.into(),
            cancel: false.into(),
            status: Mutex::new(Status::default()),
            budget: Mutex::new(Budget::default()),
            model: Mutex::new(None),
            gpu_device: OnceCell::new(),
        })
    }

    pub(super) fn available(&self) -> bool {
        self.root.join("probes.json").is_file()
            && self.root.join("mert-fp32.onnx").is_file()
            && self.root.join(ORT_LIBRARY).is_file()
    }

    pub(super) fn gpu_package_available(&self) -> bool {
        self.available()
            && self.root.join("mert-fp16.onnx").is_file()
            && CUDA_LIBRARIES
                .iter()
                .all(|library| self.root.join(library).is_file())
    }

    pub(super) async fn gpu_device(&self) -> Option<&str> {
        self.gpu_device
            .get_or_init(|| async {
                let mut query = tokio::process::Command::from(gpu_query("name"));
                query.kill_on_drop(true);
                tokio::time::timeout(Duration::from_secs(3), query.output())
                    .await
                    .ok()?
                    .ok()
                    .and_then(gpu_value)
            })
            .await
            .as_deref()
    }

    async fn model_config(&self, settings: &Settings) -> ModelConfig {
        ModelConfig {
            threads: settings.cpu_threads,
            cuda: settings.prefer_gpu
                && self.gpu_package_available()
                && self.gpu_device().await.is_some(),
        }
    }

    pub(super) fn status(&self) -> Status {
        self.status
            .lock()
            .map(|status| status.clone())
            .unwrap_or_default()
    }

    fn display(&self, phase: &str, error: Option<String>) {
        if let Ok(mut status) = self.status.lock() {
            status.phase = phase.into();
            status.error = error;
            if phase != "Analysing audio" {
                status.current = None;
                status.completed_chunks = 0;
            }
        }
    }

    pub(super) fn run_now(&self) {
        if !self.active.load(Ordering::Acquire) {
            self.force.store(true, Ordering::Release);
        }
        self.wake.notify_one();
    }

    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        self.force.store(false, Ordering::Release);
        self.wake.notify_one();
    }

    pub(crate) fn start<R: Runtime>(
        self: Arc<Self>,
        app: tauri::AppHandle<R>,
        catalogue: Catalogue,
    ) {
        tauri::async_runtime::spawn(async move {
            let mut drain = false;
            let mut resume_schedule_at = 0;
            loop {
                if self.active.load(Ordering::Acquire) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                let current = catalogue
                    .run(|catalogue| {
                        let time = now();
                        let more = store::maintain(&catalogue, time)?;
                        let db = catalogue.connect()?;
                        let settings = Settings::read(&db)?;
                        let ready = store::ready(&db, time)?;
                        let deadline = settings::get(&db, settings::NEXT_RUN)?
                            .and_then(|n| n.parse().ok())
                            .unwrap_or_else(|| settings.schedule.next(time));
                        Ok((settings, ready, deadline, more, time))
                    })
                    .await;
                let wait = match current {
                    Ok((settings, ready, deadline, more, time)) => {
                        if self.cancel.swap(false, Ordering::AcqRel) {
                            drain = false;
                            resume_schedule_at = settings.schedule.next(time).max(time + 60_000);
                        }
                        if !settings.extraction_enabled || !self.available() {
                            drain = false;
                            self.force.store(false, Ordering::Release);
                            let phase = if settings.extraction_enabled {
                                "Model package unavailable"
                            } else {
                                "Extraction paused"
                            };
                            self.display(phase, None);
                            self.release_model();
                        } else {
                            let requested = self.force.swap(false, Ordering::AcqRel);
                            if requested {
                                resume_schedule_at = 0;
                            }
                            if time >= resume_schedule_at
                                && settings
                                    .schedule
                                    .due(time, deadline, ready, requested || drain)
                            {
                                // A benchmark and the extraction worker share one inference budget.
                                if self
                                    .active
                                    .compare_exchange(
                                        false,
                                        true,
                                        Ordering::AcqRel,
                                        Ordering::Acquire,
                                    )
                                    .is_ok()
                                {
                                    drain = true;
                                    let result =
                                        self.process(&app, &catalogue, settings.clone()).await;
                                    self.active.store(false, Ordering::Release);
                                    if let Err(error) = result {
                                        self.display("Extraction delayed", Some(error));
                                    }
                                } else if requested {
                                    self.force.store(true, Ordering::Release);
                                }
                            } else if ready == 0 && (time >= deadline || drain) {
                                drain = false;
                                let next = settings.schedule.next(time);
                                if !matches!(settings.schedule, settings::Schedule::Ready { .. }) {
                                    let _ = catalogue
                                        .run(move |cat| {
                                            settings::put(
                                                &cat.connect()?,
                                                settings::NEXT_RUN,
                                                &next.to_string(),
                                            )
                                        })
                                        .await;
                                }
                                self.display("Waiting for audio", None);
                                self.release_model();
                            } else {
                                self.display("Waiting for schedule", None);
                                self.release_model();
                            }
                        }
                        if more {
                            Duration::from_millis(200)
                        } else if drain {
                            Duration::from_secs(2)
                        } else {
                            Duration::from_secs(10)
                        }
                    }
                    Err(error) => {
                        self.display("Extraction delayed", Some(error));
                        Duration::from_secs(15)
                    }
                };
                tokio::select! {_ = self.wake.notified()=>{},_ = tokio::time::sleep(wait)=>{}}
            }
        });
    }

    fn release_model(&self) {
        if let Ok(mut model) = self.model.try_lock() {
            *model = None;
        }
    }

    pub(super) async fn benchmark(self: Arc<Self>, catalogue: &Catalogue) -> Result<Benchmark> {
        if !self.available() {
            return Err("The desktop MERT package is unavailable".into());
        }
        if self
            .active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("Wait for the current analysis or cancel it before benchmarking".into());
        }
        self.cancel.store(false, Ordering::Release);
        self.display("Benchmarking inference", None);
        let result = async {
            let settings = catalogue.run(|cat| Settings::read(&cat.connect()?)).await?;
            let config = self.model_config(&settings).await;
            let worker = self.clone();
            tokio::task::spawn_blocking(move || worker.run_benchmark(&settings, config))
                .await
                .map_err(err)?
        }
        .await;
        self.active.store(false, Ordering::Release);
        self.display("Benchmark finished", result.as_ref().err().cloned());
        self.wake.notify_one();
        result
    }

    fn run_benchmark(&self, settings: &Settings, config: ModelConfig) -> Result<Benchmark> {
        self.release_model();
        if self.check_budget(settings, None)? {
            return Err(self.status().phase);
        }
        let mut model = Model::open(&self.root, config)?;
        self.show_backend(&model, config);
        let backend = model.backend();
        let mut results = Benchmark {
            backend,
            recommended: 1,
            samples: Vec::new(),
            stopped: None,
        };
        let fixture: Vec<f32> = (0..CHUNK_SAMPLES)
            .map(|i| {
                let time = i as f32 / 24_000.;
                (time * 220. * std::f32::consts::TAU).sin() * 0.25
                    + (time * 330. * std::f32::consts::TAU).sin() * 0.125
            })
            .collect();
        let mut thermal = Thermal::default();
        let max = if model.cuda && gpu_metric("memory.total").is_some_and(|mb| mb >= 5_500) {
            4
        } else {
            2
        };
        for chunks in 1..=max {
            let cuda = model.cuda;
            let blocked = |thermal: &mut Thermal| -> Result<Option<String>> {
                if self.cancel.load(Ordering::Acquire) {
                    return Ok(Some("Benchmark cancelled".into()));
                }
                Ok(self
                    .check_budget(settings, thermal.temperature(cuda))?
                    .then(|| self.status().phase))
            };
            if let Some(reason) = blocked(&mut thermal)? {
                results.stopped = Some(reason);
                break;
            }
            self.mark_inference()?;
            // Model creation and this first batch at each shape are excluded.
            if let Err(error) = model.infer(vec![fixture.clone(); chunks]) {
                results.stopped = Some(format!(
                    "Configuration with {chunks} chunks failed: {error}"
                ));
                break;
            }
            let mut elapsed = Duration::ZERO;
            let mut timings = Vec::new();
            let mut peak_ram = process_memory();
            let mut peak_vram = model
                .cuda
                .then(|| gpu_metric("memory.used"))
                .flatten()
                .map(|mib| mib * 1024 * 1024);
            for _ in 0..5 {
                if let Some(reason) = blocked(&mut thermal)? {
                    results.stopped = Some(reason);
                    break;
                }
                let input = vec![fixture.clone(); chunks];
                let start = Instant::now();
                if let Err(error) = model.infer(input) {
                    results.stopped = Some(format!(
                        "Configuration with {chunks} chunks failed: {error}"
                    ));
                    break;
                }
                let completion = start.elapsed();
                elapsed += completion;
                timings.extend(std::iter::repeat_n(
                    completion.as_secs_f64() * 1000.,
                    chunks,
                ));
                peak_ram = peak_ram.max(process_memory());
                if model.cuda {
                    peak_vram =
                        peak_vram.max(gpu_metric("memory.used").map(|mib| mib * 1024 * 1024));
                }
            }
            if results.stopped.is_some() {
                break;
            }
            timings.sort_unstable_by(f64::total_cmp);
            let p95_chunk_completion_ms = timings[(timings.len() * 95).div_ceil(100) - 1];
            results.samples.push(BenchmarkSample {
                chunks,
                chunks_per_second: timings.len() as f64 / elapsed.as_secs_f64(),
                p95_chunk_completion_ms,
                peak_worker_ram_bytes: peak_ram,
                peak_device_vram_bytes: peak_vram,
            });
        }
        if let Some(best) = results
            .samples
            .iter()
            .map(|point| point.chunks_per_second)
            .reduce(f64::max)
        {
            results.recommended = results
                .samples
                .iter()
                .find(|point| point.chunks_per_second >= best * 0.95)
                .unwrap()
                .chunks;
        }
        Ok(results)
    }

    async fn process<R: Runtime>(
        self: &Arc<Self>,
        app: &tauri::AppHandle<R>,
        catalogue: &Catalogue,
        settings: Settings,
    ) -> Result<()> {
        let known_temperature = self.status().thermal_telemetry.then_some(0);
        if self.check_budget(&settings, known_temperature)? {
            return Ok(());
        }
        let Some(job) = catalogue
            .run(|cat| store::claim(&cat.connect()?, now()))
            .await?
        else {
            return Ok(());
        };
        let temp = if job.temporary && job.sha.is_none() {
            self.display("Downloading for analysis", None);
            let downloads = app.state::<Downloads>();
            let transfer =
                tokio::time::timeout(Duration::from_secs(900), downloads.analysis_audio(&job.id));
            tokio::pin!(transfer);
            loop {
                tokio::select! {
                    result=&mut transfer=>break result.map_err(|_|"Temporary download timed out".into()).and_then(|r|r),
                    _=tokio::time::sleep(Duration::from_millis(500))=>{
                        if self.cancel.load(Ordering::Acquire) {break Ok(None);}
                    }
                }
            }
        } else {
            Ok(None)
        };
        let config = self.model_config(&settings).await;
        let worker = self.clone();
        catalogue
            .run(move |cat| {
                match temp.and_then(|temp| {
                    if worker.cancel.load(Ordering::Acquire) {
                        return Ok(false);
                    }
                    worker.extract(&cat, &job, temp, &settings, config)
                }) {
                    Ok(true) => Ok(()),
                    Ok(false) => store::stop_job(&cat.connect()?, &job, None),
                    Err(error) => {
                        store::stop_job(&cat.connect()?, &job, Some(&error))?;
                        Err(error)
                    }
                }
            })
            .await
    }

    fn check_budget(&self, settings: &Settings, temperature: Option<u8>) -> Result<bool> {
        let now_instant = Instant::now();
        let block =
            self.budget
                .lock()
                .map_err(err)?
                .check(settings, battery(), temperature, now_instant);
        let mut status = self.status.lock().map_err(err)?;
        status.thermal_telemetry = temperature.is_some();
        status.cooldown_until = None;
        if let Some((reason, remaining)) = block {
            status.phase = reason.into();
            status.cooldown_until = remaining.map(|time| now() + time.as_millis() as i64);
            return Ok(true);
        }
        Ok(false)
    }

    fn mark_inference(&self) -> Result<()> {
        self.budget
            .lock()
            .map_err(err)?
            .since
            .get_or_insert_with(Instant::now);
        Ok(())
    }

    fn show_backend(&self, model: &Model, config: ModelConfig) {
        if let Ok(mut status) = self.status.lock() {
            status.backend = Some(model.backend().into());
            status.gpu_fallback = config.cuda && !model.cuda;
        }
    }

    fn extract(
        &self,
        cat: &Catalogue,
        job: &Job,
        temp: Option<tempfile::NamedTempFile>,
        settings: &Settings,
        config: ModelConfig,
    ) -> Result<bool> {
        let durable = store::durable(cat, &job.id)?;
        let (sha, path) = match (durable, temp.as_ref()) {
            (Some((sha, path)), _) => (sha, path),
            (None, Some(file)) => (hash(file.path())?, file.path().to_path_buf()),
            _ => {
                let db = cat.connect()?;
                db.execute(
                    "INSERT OR IGNORE INTO feature_dirty(youtube_id) VALUES(?1)",
                    [&job.id],
                )
                .map_err(err)?;
                return Err("The complete audio is no longer available".into());
            }
        };
        if job.sha.as_ref().is_some_and(|value| value != &sha) {
            return Err("The analysis source changed".into());
        }
        // A durable object can disappear during Delete Download. Publication performs the final validation.
        let mut decoder = Decoder::open(&self.ffmpeg, &path)?;
        let mut model_slot = self.model.lock().map_err(err)?;
        if model_slot
            .as_ref()
            .is_none_or(|(cached, _)| *cached != config)
        {
            *model_slot = None;
            *model_slot = Some((config, Model::open(&self.root, config)?));
        }
        let model = &mut model_slot.as_mut().unwrap().1;
        self.show_backend(model, config);
        let mut thermal = Thermal::default();
        let backend = model.backend();
        let db = cat.connect()?;
        let mut chunks = load_progress(&db, job, &sha, backend)?;
        for _ in 0..chunks.len() {
            if decoder.chunk()?.is_none() {
                return Err("Analysis checkpoint exceeds audio length".into());
            }
        }
        let mut checkpoint = chunks.len();
        let mut tail = None;
        let mut reached_end = false;
        loop {
            if self.cancel.load(Ordering::Acquire)
                || !Settings::read(&db)?.extraction_enabled
                || self.check_budget(settings, thermal.temperature(model.cuda))?
            {
                save_progress(cat, job, &sha, backend, checkpoint, &chunks[checkpoint..])?;
                return Ok(false);
            }
            let mut batch = Vec::new();
            for _ in 0..if reached_end {
                0
            } else {
                settings.concurrent_chunks
            } {
                match decoder.chunk()? {
                    Some(chunk) if chunk.len() == CHUNK_SAMPLES => batch.push(chunk),
                    Some(chunk) => {
                        tail = Some(chunk);
                        reached_end = true;
                        break;
                    }
                    None => {
                        reached_end = true;
                        break;
                    }
                }
            }
            if batch.is_empty() {
                if let Some(tail) = tail.take() {
                    self.mark_inference()?;
                    chunks.extend(model.infer(vec![tail])?);
                }
                break;
            }
            self.mark_inference()?;
            chunks.extend(model.infer(batch)?);
            if chunks.len() > MAX_CHUNKS {
                return Err("Audio analysis supports up to two hours per track".into());
            }
            if chunks.len() - checkpoint >= 32 {
                save_progress(cat, job, &sha, backend, checkpoint, &chunks[checkpoint..])?;
                checkpoint = chunks.len();
            }
            if let Ok(mut status) = self.status.lock() {
                status.phase = "Analysing audio".into();
                status.current = Some(job.id.clone());
                status.completed_chunks = chunks.len();
                status.error = None;
            }
        }
        if self.cancel.load(Ordering::Acquire) || !Settings::read(&db)?.extraction_enabled {
            save_progress(cat, job, &sha, backend, checkpoint, &chunks[checkpoint..])?;
            return Ok(false);
        }
        let output = model.probes.score(&chunks)?;
        if self.cancel.load(Ordering::Acquire) {
            return Ok(false);
        }
        store::publish(cat, job, &sha, output)?;
        Ok(true)
    }
}

fn runtime_override() -> Option<PathBuf> {
    #[cfg(any(debug_assertions, feature = "test-tools"))]
    {
        std::env::var_os("RESONANCE_MERT_PACKAGE")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    }
    #[cfg(not(any(debug_assertions, feature = "test-tools")))]
    {
        None
    }
}

fn load_progress(db: &Connection, job: &Job, sha: &str, backend: &str) -> Result<Vec<Chunk>> {
    let mut query = db
        .prepare(
            "SELECT samples,pooled FROM feature_progress WHERE youtube_id=?1
        AND profile=?2 AND audio_sha=?3 AND backend=?4 ORDER BY chunk_index LIMIT ?5",
        )
        .map_err(err)?;
    let rows = query
        .query_map(
            params![job.id, PROFILE, sha, backend, MAX_CHUNKS as i64],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)),
        )
        .map_err(err)?;
    let mut chunks = Vec::new();
    for row in rows {
        let (samples, blob) = row.map_err(err)?;
        if samples != CHUNK_SAMPLES as i64 || blob.len() != POOLED * 4 {
            break;
        }
        chunks.push(Chunk {
            samples: samples as usize,
            pooled: blob
                .chunks_exact(4)
                .map(|n| f32::from_le_bytes(n.try_into().unwrap()))
                .collect(),
        });
    }
    Ok(chunks)
}

fn save_progress(
    catalogue: &Catalogue,
    job: &Job,
    sha: &str,
    backend: &str,
    offset: usize,
    chunks: &[Chunk],
) -> Result<()> {
    if chunks.is_empty()
        || catalogue
            .storage()
            .ensure_space((chunks.len() * POOLED * 8) as u64)
            .is_err()
    {
        return Ok(());
    }
    let mut db = catalogue.connect()?;
    // Keep each write transaction short even after a long inference period.
    for (page, batch) in chunks.chunks(16).enumerate() {
        let tx = db.transaction().map_err(err)?;
        {
            let mut insert=tx.prepare_cached("INSERT OR REPLACE INTO feature_progress
                SELECT ?1,?2,?3,?4,?5,?6,?7 WHERE EXISTS(
                  SELECT 1 FROM feature_jobs WHERE youtube_id=?1 AND profile=?2 AND audio_sha IS ?8 AND state='running')")
                .map_err(err)?;
            for (index, chunk) in batch
                .iter()
                .enumerate()
                .filter(|(_, chunk)| chunk.samples == CHUNK_SAMPLES)
            {
                let bytes = chunk
                    .pooled
                    .iter()
                    .flat_map(|value| value.to_le_bytes())
                    .collect::<Vec<_>>();
                insert
                    .execute(params![
                        job.id,
                        PROFILE,
                        sha,
                        backend,
                        (offset + page * 16 + index) as i64,
                        chunk.samples as i64,
                        bytes,
                        job.sha
                    ])
                    .map_err(err)?;
            }
        }
        tx.commit().map_err(err)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duration_and_temperature_cooldown_cannot_be_bypassed() {
        let settings = Settings::default();
        let start = Instant::now();
        let mut budget = Budget {
            since: Some(start),
            resume_at: None,
        };
        assert_eq!(
            budget.check(&settings, Some(49), None, start).unwrap().0,
            "Waiting for battery level"
        );
        assert!(
            budget
                .check(&settings, Some(50), None, start + Duration::from_secs(299))
                .is_none()
        );
        assert!(
            budget
                .check(&settings, None, None, start + Duration::from_secs(300))
                .is_some()
        );
        assert!(
            budget
                .check(&settings, None, Some(30), start + Duration::from_secs(359))
                .is_some()
        );
        assert!(
            budget
                .check(&settings, None, Some(80), start + Duration::from_secs(360))
                .is_some()
        );
        assert!(
            budget
                .check(&settings, None, Some(78), start + Duration::from_secs(420))
                .is_none()
        );
    }
}
