use super::{
    CHUNK_SAMPLES, PROFILE, Result,
    analysis::{Chunk, MAX_CHUNKS, POOLED, Probes},
    settings::{self, Settings},
    store::{self, Job, is_disk_full},
    tagging::inference::Mood,
};
use crate::{
    catalogue::Catalogue,
    downloads::Downloads,
    persistence::{err, now},
};
#[cfg(windows)]
mod cuda;
mod input;

use input::{Batch, Decoder, Waveform};
use ort::ep::ExecutionProvider;
use ort::{ep, session::Session, value::Tensor};
use rusqlite::{Connection, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex, mpsc::RecvTimeoutError},
    time::{Duration, Instant},
};
use tauri::{Manager, Runtime};
use tokio::sync::Notify;

const PROBE_HASH: &str = "1b331a9899c3ed8febfc3558ddd6dd8462ab885401052f0db43b94c0a14d7e13";
const MOOD_HASH: &str = "7999a89b6832a3561409f0547a5dec64280cd1114b4d89a673bf92d95284f98f";
const GRAPH_FP16_HASH: &str = "695fc067c671eea4242a75155bf82a5d6a3f3351e3154127b7eea1cdd87a128f";
const GRAPH_FP32_HASH: &str = "fc89af0ee940f3d27554df41e5926f4f9d83bff4564f514ecef8f6ab9516f9c6";
const ORT_LIBRARY: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else {
    "libonnxruntime.so"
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

#[cfg(windows)]
fn verify_library(path: &Path, expected: &str) -> Result<()> {
    if hash(path)? != expected {
        return Err("ONNX Runtime integrity check failed".into());
    }
    Ok(())
}

fn open_mood(root: &Path) -> Result<Option<Mood>> {
    let bytes = match std::fs::read(root.join("mood-probe.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(err(error)),
    };
    if format!("{:x}", Sha256::digest(&bytes)) != MOOD_HASH {
        return Err("MERT mood probe integrity check failed".into());
    }
    let mood: Mood = serde_json::from_slice(&bytes).map_err(err)?;
    mood.validate()?;
    Ok(Some(mood))
}

struct Model {
    session: Session,
    probes: Arc<Probes>,
    cuda: bool,
    backend: &'static str,
    gpu_error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ModelConfig {
    threads: usize,
    prefer_gpu: bool,
}

impl Model {
    fn open(root: &Path, config: ModelConfig, ffmpeg: &Path) -> Result<Self> {
        let probe_file = root.join("probes.json");
        if hash(&probe_file)? != PROBE_HASH {
            return Err("MERT probe integrity check failed".into());
        }
        let probes: Arc<Probes> =
            Arc::new(serde_json::from_reader(File::open(probe_file).map_err(err)?).map_err(err)?);
        let library = root.join(ORT_LIBRARY);
        if !library.is_file() {
            return Err("The desktop ONNX Runtime package is missing".into());
        }
        #[cfg(windows)]
        verify_library(
            &library,
            "415ec6dc86464ba88cb2172a34d795c6c1040652e7a97d66802ba4f12ef62feb",
        )?;
        // ORT loads only one native runtime per process. Decide before the first
        // session, even when the user initially requests CPU-only inference.
        #[cfg(windows)]
        let library = cuda::select_runtime(library, ffmpeg);
        #[cfg(not(windows))]
        let _ = ffmpeg;
        ort::init_from(&library).map_err(err)?.commit();
        let cpu = root.join("mert-fp32.onnx");
        if hash(&cpu)? != GRAPH_FP32_HASH {
            return Err("MERT CPU graph integrity check failed".into());
        }

        let mut gpu_error = None;
        if config.prefer_gpu {
            let try_session = |session: Result<Session>, backend, cuda| {
                let mut model = Self {
                    session: session?,
                    probes: probes.clone(),
                    cuda,
                    backend,
                    gpu_error: None,
                };
                model.infer(Batch::prepare(vec![vec![0.; CHUNK_SAMPLES]], cuda))?;
                Ok::<_, String>(model)
            };
            if ep::CUDA::default().is_available().unwrap_or(false) {
                match try_session(Self::open_cuda(root, config.threads), "CUDA FP16", true) {
                    Ok(model) => return Ok(model),
                    Err(error) => gpu_error = Some(error.chars().take(400).collect()),
                }
            }
            let mut providers = Vec::new();
            macro_rules! candidate {
                ($name:literal, $provider:expr) => {{
                    let provider = $provider;
                    if provider.supported_by_platform() && provider.is_available().unwrap_or(false)
                    {
                        providers.push(($name, provider.build().error_on_failure()));
                    }
                }};
            }
            candidate!("DirectML FP32", ep::DirectML::default());
            candidate!("MIGraphX FP32", ep::MIGraphX::default());
            candidate!("ROCm FP32", ep::ROCm::default());
            candidate!("WebGPU FP32", ep::WebGPU::default());
            for (name, provider) in providers {
                let session = (|| {
                    Session::builder()
                        .map_err(err)?
                        .with_intra_threads(config.threads)
                        .map_err(err)?
                        .with_parallel_execution(false)
                        .map_err(err)?
                        .with_memory_pattern(false)
                        .map_err(err)?
                        .with_execution_providers([provider])
                        .map_err(err)?
                        .commit_from_file(&cpu)
                        .map_err(err)
                })();
                match try_session(session, name, false) {
                    Ok(model) => return Ok(model),
                    Err(error) => gpu_error = Some(error.chars().take(400).collect()),
                }
            }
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
            backend: "CPU FP32",
            gpu_error,
        })
    }

    fn open_cuda(root: &Path, threads: usize) -> Result<Session> {
        let graph = root.join("mert-fp16.onnx");
        if hash(&graph)? != GRAPH_FP16_HASH {
            return Err("MERT GPU graph integrity check failed".into());
        }
        #[cfg(windows)]
        {
            verify_library(
                &root.join("onnxruntime_providers_shared.dll"),
                "4a2439106e19e70d7de6fae28f2d31c056c3f7f946c1f762b67d7f3ca61f78c1",
            )?;
            verify_library(
                &root.join("onnxruntime_providers_cuda.dll"),
                "65559264a0ac1a90ea8c734c0eef25ac039ced79550ad5ab2ee307a39df81b9a",
            )?;
        }
        #[cfg(windows)]
        cuda::load()?;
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
        self.backend
    }

    fn infer(&mut self, batch: Batch) -> Result<Vec<Chunk>> {
        let waveform = match batch.waveform {
            Waveform::Cuda(values) => Tensor::from_array((batch.shape, values))
                .map_err(err)?
                .upcast(),
            Waveform::Cpu(values) => Tensor::from_array((batch.shape, values))
                .map_err(err)?
                .upcast(),
        };
        let output = self
            .session
            .run(ort::inputs!["waveform" => waveform])
            .map_err(err)?;
        let (shape, pooled) = output
            .get("pooled")
            .ok_or("Missing MERT output")?
            .try_extract_tensor::<f32>()
            .map_err(err)?;
        if shape.as_ref() != [batch.shape[0] as i64, 5, 768]
            || pooled.iter().any(|x| !x.is_finite())
        {
            return Err("Invalid MERT output tensor".into());
        }
        Ok(pooled
            .as_chunks::<POOLED>()
            .0
            .iter()
            .map(|slice| Chunk {
                samples: batch.samples,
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
    pub gpu_error: Option<String>,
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
    fn remaining(&self, now: Instant) -> Option<Duration> {
        self.resume_at
            .and_then(|time| time.checked_duration_since(now))
            .filter(|time| !time.is_zero())
    }

    fn check(
        &mut self,
        settings: &Settings,
        battery: Option<u8>,
        temperature: Option<u8>,
        now: Instant,
    ) -> Option<(&'static str, Option<Duration>)> {
        if let Some(remaining) = self.remaining(now) {
            return Some(("Cooling down", Some(remaining)));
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
    sample: Option<(Instant, bool, Option<u8>)>,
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
        if let Some((time, gpu, value)) = self.sample
            && gpu == cuda
            && time.elapsed() < Duration::from_secs(10)
        {
            return value;
        }
        let value = if cuda {
            // Query the same device index as the default CUDA execution provider.
            gpu_metric("temperature.gpu").and_then(|value| u8::try_from(value).ok())
        } else {
            cpu_temperature()
        };
        self.sample = Some((Instant::now(), cuda, value));
        value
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Extraction,
    Benchmark,
}

enum Poll {
    Busy,
    Paused,
    Start,
    NoAudio,
    WaitingForConnection,
    Waiting,
}

#[derive(Default)]
struct RunControl {
    active: Option<Work>,
    requested: bool,
    draining: bool,
    manual: bool,
    cancelling: bool,
    postpone: bool,
    resume_schedule_at: i64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Controls {
    running: bool,
    can_run: bool,
    can_cancel: bool,
    can_benchmark: bool,
}

impl RunControl {
    fn controls(&self, available: bool, eligible: bool, blocked: bool) -> Controls {
        let busy = self.active.is_some() || self.requested || self.draining;
        let idle = !busy && available && !blocked;
        Controls {
            running: busy,
            can_run: idle && eligible,
            can_cancel: busy && !self.cancelling,
            can_benchmark: idle,
        }
    }

    fn cancel(&mut self) {
        self.postpone |= self.requested || self.draining || self.active == Some(Work::Extraction);
        self.requested = false;
        self.draining = false;
        self.manual = false;
        self.cancelling = self.active.is_some();
    }

    fn finish(&mut self) {
        self.active = None;
        self.cancelling = false;
    }

    fn poll(
        &mut self,
        available: bool,
        settings: &Settings,
        time: i64,
        deadline: i64,
        ready: u64,
    ) -> Poll {
        if self.active.is_some() {
            return Poll::Busy;
        }
        if !available {
            self.requested = false;
            self.draining = false;
            self.manual = false;
            return Poll::Paused;
        }
        if std::mem::take(&mut self.postpone) {
            self.resume_schedule_at = settings.schedule.next(time).max(time + 60_000);
        }
        if std::mem::take(&mut self.requested) {
            self.resume_schedule_at = 0;
            self.draining = true;
            self.manual = true;
        }
        if !settings.extraction_enabled && !self.manual {
            self.draining = false;
            return Poll::Paused;
        }
        if time >= self.resume_schedule_at
            && settings.schedule.due(time, deadline, ready, self.draining)
        {
            self.draining = true;
            self.active = Some(Work::Extraction);
            return Poll::Start;
        }
        if ready == 0 && (time >= deadline || self.draining) {
            self.draining = false;
            self.manual = false;
            return Poll::NoAudio;
        }
        Poll::Waiting
    }
}

pub(crate) struct Worker {
    root: PathBuf,
    ffmpeg: PathBuf,
    pub(super) wake: Notify,
    run: Mutex<RunControl>,
    status: Mutex<Status>,
    budget: Mutex<Budget>,
    thermal: Mutex<Thermal>,
    model: Mutex<Option<(ModelConfig, Model)>>,
    mood: Result<Option<Mood>>,
}

impl Worker {
    pub(crate) fn new(mut root: PathBuf, ffmpeg: PathBuf) -> Arc<Self> {
        if let Some(path) = runtime_override() {
            root = path;
        }
        let mood = open_mood(&root);
        Arc::new(Self {
            root,
            ffmpeg,
            wake: Notify::new(),
            run: Mutex::new(RunControl::default()),
            status: Mutex::new(Status::default()),
            budget: Mutex::new(Budget::default()),
            thermal: Mutex::new(Thermal::default()),
            model: Mutex::new(None),
            mood,
        })
    }

    pub(super) fn available(&self) -> bool {
        self.root.join("probes.json").is_file()
            && self.root.join("mert-fp32.onnx").is_file()
            && self.root.join(ORT_LIBRARY).is_file()
    }

    pub(super) fn tagging_available(&self) -> bool {
        self.available() && self.mood.as_ref().is_ok_and(Option::is_some)
    }

    pub(super) fn tagging_error(&self) -> Option<&str> {
        self.mood.as_ref().err().map(String::as_str)
    }

    fn model_config(&self, settings: &Settings) -> ModelConfig {
        ModelConfig {
            threads: settings.cpu_threads,
            prefer_gpu: settings.prefer_gpu,
        }
    }

    pub(super) fn status(&self) -> Status {
        self.status
            .lock()
            .map(|status| status.clone())
            .unwrap_or_default()
    }

    pub(super) fn snapshot(
        &self,
        settings: &Settings,
        ready: bool,
        next_run: Option<i64>,
    ) -> Result<(Status, Controls, Option<i64>)> {
        let (cooldown, battery_low) = self.safety_limits(settings)?;
        let run = self.run.lock().map_err(err)?;
        let controls = run.controls(self.available(), ready, cooldown.is_some() || battery_low);
        let mut status = self.status();
        status.cooldown_until = cooldown.map(|remaining| now() + remaining.as_millis() as i64);
        let phase = if run.cancelling {
            Some("Cancelling after the current operation")
        } else if cooldown.is_some() {
            Some("Cooling down")
        } else if battery_low && run.active.is_none() {
            Some("Waiting for battery level")
        } else if run.requested {
            Some("Starting extraction")
        } else if run.active.is_none()
            && matches!(
                status.phase.as_str(),
                "Cooling down" | "Waiting for battery level"
            )
        {
            Some("Waiting for schedule")
        } else {
            None
        };
        if let Some(phase) = phase {
            status.phase = phase.into();
        }
        let next_run = next_run.map(|next| next.max(run.resume_schedule_at));
        Ok((status, controls, next_run))
    }

    fn safety_limits(&self, settings: &Settings) -> Result<(Option<Duration>, bool)> {
        let cooldown = self.budget.lock().map_err(err)?.remaining(Instant::now());
        let battery_low = battery().is_some_and(|charge| charge < settings.minimum_battery);
        Ok((cooldown, battery_low))
    }

    fn ensure_safe(&self, settings: &Settings) -> Result<()> {
        match self.safety_limits(settings)? {
            (Some(_), _) => Err("Wait for the safety cooldown to finish".into()),
            (_, true) => Err("Connect to power or wait for the minimum battery level".into()),
            _ => Ok(()),
        }
    }

    fn cancelled(&self) -> bool {
        self.run.lock().map_or(true, |run| run.cancelling)
    }

    fn extraction_allowed(&self, db: &Connection) -> Result<bool> {
        let (cancelling, manual) = {
            let run = self.run.lock().map_err(err)?;
            (run.cancelling, run.manual)
        };
        Ok(!cancelling && (manual || Settings::read(db)?.extraction_enabled))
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

    pub(super) fn run_now(&self, settings: &Settings, ready: bool) -> Result<()> {
        self.ensure_safe(settings)?;
        let mut run = self.run.lock().map_err(err)?;
        if !run.controls(self.available(), ready, false).can_run {
            return Err(
                "Run now requires an idle extractor and at least one eligible ready track".into(),
            );
        }
        run.requested = true;
        Ok(())
    }

    pub(super) fn cancel(&self) {
        if let Ok(mut run) = self.run.lock() {
            run.cancel();
        }
        self.wake.notify_one();
    }

    pub(crate) fn start<R: Runtime>(
        self: Arc<Self>,
        app: tauri::AppHandle<R>,
        catalogue: Catalogue,
    ) {
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            let tagging = self.tagging_available();
            let mut task = None;
            let mut connection = crate::network::subscribe();
            loop {
                let current = catalogue
                    .run(move |catalogue| {
                        let time = now();
                        let more = store::maintain(&catalogue, time, tagging)?;
                        let db = catalogue.connect()?;
                        let settings = Settings::read(&db)?;
                        let ready = store::ready(&db, time, tagging)?;
                        let waiting = ready == 0 && store::waiting_for_connection(&db, tagging)?;
                        let deadline = settings::get(&db, settings::NEXT_RUN)?
                            .and_then(|n| n.parse().ok())
                            .unwrap_or_else(|| settings.schedule.next(time));
                        Ok((settings, ready, deadline, more, time, waiting))
                    })
                    .await;
                let wait = match current {
                    Ok((settings, ready, deadline, more, time, waiting)) => {
                        let poll = match self.run.lock() {
                            Ok(mut run) => {
                                if waiting
                                    && run.draining
                                    && !run.postpone
                                    && self.available()
                                    && (settings.extraction_enabled || run.manual)
                                {
                                    Poll::WaitingForConnection
                                } else {
                                    run.poll(self.available(), &settings, time, deadline, ready)
                                }
                            }
                            Err(_) => break,
                        };
                        if !matches!(poll, Poll::Start) {
                            let outcome = if matches!(poll, Poll::WaitingForConnection) {
                                "ended"
                            } else if matches!(poll, Poll::NoAudio) {
                                "completed"
                            } else {
                                "cancelled"
                            };
                            finish_extraction(&mut task, outcome);
                        }
                        match poll {
                            Poll::Busy => {}
                            Poll::Paused => {
                                let phase = if settings.extraction_enabled {
                                    "Model package unavailable"
                                } else {
                                    "Automatic extraction is off"
                                };
                                self.display(phase, None);
                                self.release_model();
                            }
                            Poll::Start => {
                                let result =
                                    self.process(&app, &catalogue, settings, &mut task).await;
                                match &result {
                                    Ok(true) => {
                                        if let Some(job) = &task {
                                            job.track_completed();
                                        }
                                    }
                                    Ok(false) => finish_extraction(&mut task, "cancelled"),
                                    Err(error) if crate::network::is_transport(error) => {
                                        finish_extraction(&mut task, "ended")
                                    }
                                    Err(_) => finish_extraction(&mut task, "failed"),
                                }
                                if let Ok(mut run) = self.run.lock() {
                                    run.finish();
                                } else {
                                    break;
                                }
                                match result {
                                    Ok(true) => continue,
                                    Ok(false) => {}
                                    Err(error) if is_disk_full(&error) => {
                                        self.display("Waiting for disk space", Some(error));
                                    }
                                    Err(error) => self.display("Extraction delayed", Some(error)),
                                }
                            }
                            Poll::NoAudio => {
                                let next = settings.schedule.next(time);
                                if settings.extraction_enabled
                                    && time >= deadline
                                    && !matches!(
                                        settings.schedule,
                                        settings::Schedule::Ready { .. }
                                    )
                                {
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
                            }
                            Poll::WaitingForConnection => {
                                self.display("Waiting for connection", None);
                                self.release_model();
                            }
                            Poll::Waiting => {
                                self.display("Waiting for schedule", None);
                                self.release_model();
                            }
                        }
                        let drain = self.run.lock().is_ok_and(|run| run.draining);
                        if matches!(poll, Poll::WaitingForConnection)
                            || self.status().phase == "Waiting for disk space"
                        {
                            Duration::from_secs(15)
                        } else if more {
                            Duration::from_millis(200)
                        } else if drain {
                            Duration::from_secs(2)
                        } else {
                            Duration::from_secs(10)
                        }
                    }
                    Err(error) => {
                        finish_extraction(&mut task, "failed");
                        self.display("Extraction delayed", Some(error));
                        Duration::from_secs(15)
                    }
                };
                tokio::select! {
                    _ = self.wake.notified() => {},
                    _ = tokio::time::sleep(wait) => {},
                    _ = connection.changed() => {
                        if *connection.borrow() {
                            let _ = catalogue.run(|cat| {
                                cat.connect()?.execute(
                                    "UPDATE feature_jobs SET retry_at=0 WHERE state='ready' AND error='Waiting for connection'",
                                    [],
                                ).map_err(err)?;
                                Ok(())
                            }).await;
                        }
                    }
                }
            }
        });
    }

    fn release_model(&self) {
        if let Ok(mut model) = self.model.try_lock() {
            *model = None;
        }
    }

    pub(super) async fn benchmark(
        self: Arc<Self>,
        app: &tauri::AppHandle,
        catalogue: &Catalogue,
    ) -> Result<Benchmark> {
        let settings = catalogue.run(|cat| Settings::read(&cat.connect()?)).await?;
        self.ensure_safe(&settings)?;
        {
            let mut run = self.run.lock().map_err(err)?;
            if !run.controls(self.available(), false, false).can_benchmark {
                return Err(
                    "An idle extractor and the desktop MERT package are required to benchmark"
                        .into(),
                );
            }
            run.active = Some(Work::Benchmark);
        }
        self.display("Benchmarking inference", None);
        let result = async {
            let config = self.model_config(&settings);
            let worker = self.clone();
            let task = crate::tasks::begin(app, "audio_features.benchmark");
            tokio::task::spawn_blocking(move || {
                let _task = task;
                worker.run_benchmark(&settings, config)
            })
            .await
            .map_err(err)?
        }
        .await;
        self.run.lock().map_err(err)?.finish();
        self.display("Benchmark finished", result.as_ref().err().cloned());
        self.wake.notify_one();
        result
    }

    fn run_benchmark(&self, settings: &Settings, config: ModelConfig) -> Result<Benchmark> {
        self.release_model();
        if self.check_budget(settings, None)? {
            return Err(self.status().phase);
        }
        let mut model = Model::open(&self.root, config, &self.ffmpeg)?;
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
                if self.cancelled() {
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
            if let Err(error) = model.infer(Batch::prepare(vec![fixture.clone(); chunks], cuda)) {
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
                let input = Batch::prepare(vec![fixture.clone(); chunks], cuda);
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
        task: &mut Option<crate::tasks::Job>,
    ) -> Result<bool> {
        let known_temperature = self.status().thermal_telemetry.then_some(0);
        if self.check_budget(&settings, known_temperature)? {
            return Ok(false);
        }
        let tagging = self.tagging_available();
        let Some(job) = catalogue
            .run(move |cat| {
                cat.storage().ensure_space(0)?;
                store::claim(&cat.connect()?, now(), tagging)
            })
            .await?
        else {
            return Ok(false);
        };
        if task.is_none() {
            *task = crate::tasks::begin(app, "audio_features.extract");
        }
        let parent = task.as_ref().map(crate::tasks::Job::id);
        let temp = self.temporary_audio(app, catalogue, &job, parent).await;
        let config = self.model_config(&settings);
        let worker = self.clone();
        let job = Arc::new(job);
        let claimed = job.clone();
        let result = catalogue
            .run(move |cat| {
                if worker.cancelled() {
                    Ok(false)
                } else {
                    worker.extract(&cat, &claimed, temp, &settings, config)
                }
            })
            .await;
        if !matches!(result, Ok(true)) {
            if let Err(error) = &result
                && !(job.temporary && crate::network::is_transport(error))
            {
                crate::diagnostics::report(
                    app,
                    "Audio feature extraction",
                    error,
                    Some(job.id.as_str()),
                );
            }
            self.settle_job(catalogue, job, result.as_ref().err().map(String::as_str))
                .await;
        }
        result
    }

    async fn settle_job(&self, catalogue: &Catalogue, job: Arc<Job>, error: Option<&str>) {
        let mut retry = Duration::from_secs(2);
        loop {
            let job = job.clone();
            let error = error.map(str::to_owned);
            match catalogue
                .run(move |cat| store::stop_job(&cat.connect()?, &job, error.as_deref()))
                .await
            {
                Ok(()) => return,
                Err(failure) => {
                    self.display("Recovering extraction queue", Some(failure));
                    tokio::time::sleep(retry).await;
                    retry = (retry * 2).min(Duration::from_secs(30));
                }
            }
        }
    }

    async fn temporary_audio<R: Runtime>(
        &self,
        app: &tauri::AppHandle<R>,
        catalogue: &Catalogue,
        job: &Job,
        parent: Option<u64>,
    ) -> Result<Option<tempfile::NamedTempFile>> {
        if !job.temporary || job.sha.is_some() || self.cancelled() {
            return Ok(None);
        }
        let id = job.id.clone();
        let local = catalogue
            .run(move |cat| Ok(store::durable(&cat, &id)?.is_some()))
            .await?;
        if local || self.cancelled() {
            return Ok(None);
        }

        self.display("Downloading for analysis", None);
        let downloads = app.state::<Downloads>();
        let transfer = tokio::time::timeout(
            Duration::from_secs(900),
            downloads.analysis_audio(&job.id, parent),
        );
        tokio::pin!(transfer);
        loop {
            tokio::select! {
                result = &mut transfer => return result.map_err(|_| "Temporary download timed out")?,
                _ = tokio::time::sleep(Duration::from_millis(500)) => {
                    if self.cancelled() {
                        return Ok(None);
                    }
                }
            }
        }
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
            status.gpu_fallback = config.prefer_gpu && model.backend == "CPU FP32";
            status.gpu_error = model.gpu_error.clone();
        }
    }

    fn extract(
        &self,
        cat: &Catalogue,
        job: &Job,
        temp: Result<Option<tempfile::NamedTempFile>>,
        settings: &Settings,
        config: ModelConfig,
    ) -> Result<bool> {
        let (sha, path) = extraction_source(cat, &job.id, &temp)?;
        if job.sha.as_ref().is_some_and(|value| value != &sha) {
            return Err("The analysis source changed".into());
        }
        // A durable object can disappear during Delete Download. Publication performs the final validation.
        let decoder = Decoder::open(&self.ffmpeg, &path)?;
        let mut model_slot = self.model.lock().map_err(err)?;
        if model_slot
            .as_ref()
            .is_none_or(|(cached, _)| *cached != config)
        {
            *model_slot = None;
            *model_slot = Some((config, Model::open(&self.root, config, &self.ffmpeg)?));
        }
        let model = &mut model_slot.as_mut().unwrap().1;
        self.show_backend(model, config);
        let mut thermal = self.thermal.lock().map_err(err)?;
        let backend = model.backend();
        let db = cat.connect()?;
        let mut chunks = load_progress(&db, job, &sha, backend)?;
        let mut checkpoint = chunks.len();
        let completed = decoder.stream(
            checkpoint,
            settings.concurrent_chunks,
            model.cuda,
            |input| loop {
                if self.cancelled() {
                    return Ok(false);
                }
                let batch = match input.recv_timeout(Duration::from_millis(200)) {
                    Ok(batch) => batch?,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return Ok(true),
                };
                if !self.extraction_allowed(&db)? {
                    return Ok(false);
                }
                if self.check_budget(settings, thermal.temperature(model.cuda))? {
                    *thermal = Thermal::default();
                    return Ok(false);
                }
                self.mark_inference()?;
                chunks.extend(model.infer(batch)?);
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
            },
        )?;
        if !completed || !self.extraction_allowed(&db)? {
            save_progress(cat, job, &sha, backend, checkpoint, &chunks[checkpoint..])?;
            return Ok(false);
        }
        let mood = self.mood.as_ref().ok().and_then(Option::as_ref);
        let reuse = job.tag_only && job.sha.as_deref() == Some(sha.as_str());
        let (output, tags) = model.probes.score(&chunks, mood, reuse)?;
        if self.cancelled() {
            return Ok(false);
        }
        store::publish(cat, job, &sha, output, tags)?;
        Ok(true)
    }
}

fn finish_extraction(task: &mut Option<crate::tasks::Job>, state: &'static str) {
    if let Some(job) = task.take() {
        job.status(state, None);
    }
}

fn extraction_source(
    cat: &Catalogue,
    id: &str,
    temporary: &Result<Option<tempfile::NamedTempFile>>,
) -> Result<(String, PathBuf)> {
    // A playback download may have finished since the worker claimed this job.
    if let Some(asset) = store::durable(cat, id)? {
        return Ok(asset);
    }
    if let Some(file) = temporary.as_ref().map_err(Clone::clone)? {
        return Ok((hash(file.path())?, file.path().to_path_buf()));
    }
    cat.connect()?
        .execute(
            "INSERT OR IGNORE INTO feature_dirty(youtube_id) VALUES(?1)",
            [id],
        )
        .map_err(err)?;
    Err("The complete audio is no longer available".into())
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
            "SELECT chunk_index,samples,pooled FROM feature_progress WHERE youtube_id=?1
        AND profile=?2 AND audio_sha=?3 AND backend=?4 ORDER BY chunk_index LIMIT ?5",
        )
        .map_err(err)?;
    let rows = query
        .query_map(
            params![job.id, PROFILE, sha, backend, MAX_CHUNKS as i64],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            },
        )
        .map_err(err)?;
    let mut chunks = Vec::new();
    for row in rows {
        let (index, samples, blob) = row.map_err(err)?;
        // Another backend can replace only part of a checkpoint. The decoder
        // skips a prefix of the input, so later rows cannot fill a gap in it.
        if index != chunks.len() as i64
            || samples != CHUNK_SAMPLES as i64
            || blob.len() != POOLED * 4
        {
            break;
        }
        chunks.push(Chunk {
            samples: samples as usize,
            pooled: blob
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(f32::from_le_bytes)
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
    if chunks.is_empty() {
        return Ok(());
    }
    catalogue
        .storage()
        .ensure_space((chunks.len() * POOLED * 8) as u64)?;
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
    #[test]
    #[cfg(windows)]
    fn modified_runtime_is_rejected_before_loading() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(verify_library(file.path(), "invalid").is_err());
    }

    #[test]
    fn mood_probe_can_be_absent_and_rejects_content_with_the_wrong_hash() {
        let root = tempfile::tempdir().unwrap();
        assert!(open_mood(root.path()).unwrap().is_none());
        std::fs::write(root.path().join("mood-probe.json"), b"{}").unwrap();
        assert!(matches!(
            open_mood(root.path()),
            Err(error) if error == "MERT mood probe integrity check failed"
        ));
    }

    use super::*;

    #[tokio::test]
    async fn retries_a_failed_queue_write_without_restarting_the_worker() {
        let root = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(root.path()).unwrap();
        let worker = Worker::new(root.path().into(), "ffmpeg".into());
        let db = catalogue.connect().unwrap();
        let id = "track000001";
        db.execute(
            "INSERT INTO tracks(youtube_id,json,title,artist,album,duration)
             VALUES(?1,'{}','Song','','',30)",
            [id],
        )
        .unwrap();
        db.execute(
            "INSERT INTO feature_jobs(youtube_id,profile,state,attempts)
             VALUES(?1,?2,'ready',2)",
            params![id, PROFILE],
        )
        .unwrap();
        let job = Arc::new(store::claim(&db, now(), false).unwrap().unwrap());
        db.execute_batch(
            "CREATE TRIGGER test_disk_full BEFORE UPDATE ON feature_jobs
             BEGIN SELECT RAISE(ABORT,'database or disk is full'); END;",
        )
        .unwrap();
        let settle = worker.settle_job(
            &catalogue,
            job.clone(),
            Some("There is not enough space on the disk. (os error 112)"),
        );
        let remove_fault = async {
            tokio::time::timeout(Duration::from_secs(10), async {
                while worker.status().phase != "Recovering extraction queue" {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            assert_eq!(store::ready(&db, i64::MAX, false).unwrap(), 0);
            db.execute_batch("DROP TRIGGER test_disk_full").unwrap();
        };
        tokio::time::timeout(Duration::from_secs(15), async {
            tokio::join!(settle, remove_fault);
        })
        .await
        .unwrap();
        let retry = store::claim(&db, i64::MAX, false).unwrap().unwrap();
        assert_eq!(retry.id, job.id);
        assert_eq!(retry.attempts, 2);
        let mut retry = retry;
        retry.temporary = true;
        store::stop_job(&db, &retry, Some("Network disconnected")).unwrap();
        assert!(store::waiting_for_connection(&db, false).unwrap());
        let retry = store::claim(&db, i64::MAX, false).unwrap().unwrap();
        assert_eq!(retry.attempts, 2);
        store::stop_job(&db, &retry, Some("Unsupported audio")).unwrap();
        assert_eq!(store::ready(&db, i64::MAX, false).unwrap(), 0);
    }

    #[test]
    fn uses_a_local_asset_published_after_a_temporary_download_fails() {
        let root = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(root.path()).unwrap();
        let id = "track000001";
        catalogue
            .connect()
            .unwrap()
            .execute(
                "INSERT INTO tracks(youtube_id,json,title,artist,album,duration)
                 VALUES(?1,'{}','Song','','',30)",
                [id],
            )
            .unwrap();
        let storage = catalogue.storage();
        let failure = Err("Temporary download timed out".into());
        assert_eq!(
            extraction_source(&catalogue, id, &failure).unwrap_err(),
            "Temporary download timed out"
        );

        let staged = storage.stage().unwrap();
        std::fs::write(staged.path(), b"saved audio").unwrap();
        let asset = storage
            .publish(id, staged.path(), "wav", "audio/wav", false, 0, None)
            .unwrap();

        let (sha, path) = extraction_source(&catalogue, id, &failure).unwrap();
        assert_eq!(sha, asset.sha256);
        assert_eq!(std::fs::read(path).unwrap(), b"saved audio");
    }

    #[test]
    fn resumes_only_the_contiguous_prefix_for_the_current_backend() {
        let root = tempfile::tempdir().unwrap();
        let catalogue = Catalogue::new(root.path()).unwrap();
        let db = catalogue.connect().unwrap();
        let id = "track000001";
        db.execute(
            "INSERT INTO tracks(youtube_id,json,title,artist,album,duration)
             VALUES(?1,'{}','Song','','',30)",
            [id],
        )
        .unwrap();
        let job = Job {
            id: id.into(),
            sha: Some("audio".into()),
            temporary: false,
            tag_only: false,
            attempts: 0,
        };
        db.execute(
            "INSERT INTO feature_jobs(youtube_id,profile,audio_sha,state) VALUES(?1,?2,'audio','running')",
            params![id, PROFILE],
        )
        .unwrap();
        for (index, backend) in [(0, "cpu"), (1, "cuda"), (2, "cpu")] {
            db.execute(
                "INSERT INTO feature_progress VALUES(?1,?2,'audio',?3,?4,?5,zeroblob(?6))",
                params![
                    id,
                    PROFILE,
                    backend,
                    index,
                    CHUNK_SAMPLES as i64,
                    (POOLED * 4) as i64
                ],
            )
            .unwrap();
        }

        assert_eq!(load_progress(&db, &job, "audio", "cpu").unwrap().len(), 1);
        assert!(
            load_progress(&db, &job, "audio", "cuda")
                .unwrap()
                .is_empty()
        );
        db.execute("UPDATE feature_progress SET backend='cpu'", [])
            .unwrap();
        assert_eq!(load_progress(&db, &job, "audio", "cpu").unwrap().len(), 3);
    }

    #[test]
    fn run_now_drains_ready_jobs_even_when_automatic_extraction_is_off() {
        let settings = Settings {
            schedule: settings::Schedule::Ready { count: 10 },
            ..Settings::default()
        };
        let mut run = RunControl::default();
        assert!(matches!(run.poll(true, &settings, 0, 500, 2), Poll::Paused));
        assert!(run.controls(true, true, false).can_run);
        run.requested = true;
        assert!(matches!(run.poll(true, &settings, 1, 500, 2), Poll::Start));
        assert!(run.manual && run.controls(true, true, false).can_cancel);
        run.finish();
        assert!(matches!(run.poll(true, &settings, 2, 500, 1), Poll::Start));
        run.finish();
        assert!(matches!(
            run.poll(true, &settings, 3, 500, 0),
            Poll::NoAudio
        ));
        assert!(!run.manual && !run.controls(true, false, false).can_run);
        assert!(matches!(run.poll(true, &settings, 4, 500, 2), Poll::Paused));
    }

    #[test]
    fn cancelling_a_cooldown_stops_the_drain_but_preserves_the_safety_gate() {
        let settings = Settings {
            extraction_enabled: true,
            ..Settings::default()
        };
        let mut run = RunControl {
            requested: true,
            ..RunControl::default()
        };
        let mut budget = Budget::default();
        let start = Instant::now();
        assert!(matches!(run.poll(true, &settings, 0, 500, 5), Poll::Start));
        budget.check(&settings, None, Some(settings.maximum_temperature), start);
        run.finish();
        assert!(run.controls(true, true, true).can_cancel);
        assert!(!run.controls(true, true, true).can_run);
        run.cancel();
        assert!(matches!(
            run.poll(true, &settings, 500, 500, 5),
            Poll::Waiting
        ));
        let controls = run.controls(true, true, budget.remaining(start).is_some());
        assert!(!controls.can_cancel && !controls.can_run && !controls.can_benchmark);
        let expiry = start + Duration::from_secs(settings.thermal_cooldown_seconds.into());
        assert!(
            run.controls(true, true, budget.remaining(expiry).is_some())
                .can_run
        );
        run.requested = true;
        assert!(matches!(
            run.poll(true, &settings, 501, 500, 1),
            Poll::Start
        ));
    }

    #[test]
    fn cancelling_an_active_benchmark_reserves_the_worker_until_it_stops() {
        let mut run = RunControl {
            active: Some(Work::Benchmark),
            ..RunControl::default()
        };
        assert!(run.controls(true, false, false).can_cancel);
        run.cancel();
        let controls = run.controls(true, true, false);
        assert!(!controls.can_cancel && !controls.can_run && !controls.can_benchmark);
        assert!(!run.postpone);
        run.finish();
        assert!(run.controls(true, false, false).can_benchmark);
        assert!(!run.controls(true, false, false).can_run);
        assert!(run.controls(true, true, false).can_run);
    }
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
