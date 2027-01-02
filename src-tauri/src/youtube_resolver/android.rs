use super::policy::Operation;
use crate::tasks::Slot;
use jni::{
    Env, JavaVM, jni_sig, jni_str,
    objects::{JClass, JString, JValue},
    refs::Global,
};
use serde::Deserialize;
use std::sync::OnceLock;
use tokio::sync::Semaphore;

static BRIDGE: OnceLock<(JavaVM, Global<JClass<'static>>)> = OnceLock::new();
static BACKGROUND: Semaphore = Semaphore::const_new(1);
static PLAYBACK: Semaphore = Semaphore::const_new(1);

// A timed-out JNI call can still be running on the blocking pool.
pub(super) async fn wait_until_idle(group: Slot) {
    if group != Slot::Explicit {
        drop(PLAYBACK.acquire().await);
    }
    if group != Slot::Playback {
        drop(BACKGROUND.acquire().await);
    }
}

pub(crate) fn init(env: &mut Env<'_>, extractor: JClass<'_>) -> jni::errors::Result<()> {
    if BRIDGE.get().is_none() {
        let _ = BRIDGE.set((env.get_java_vm()?, env.new_global_ref(extractor)?));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Response {
    Output { output: String },
    Error { error: String },
}

pub(super) async fn run(operation: &str, arguments: &[&str]) -> Result<String, String> {
    let automatic = !matches!(
        operation,
        "search" | "search-artists" | "channel-videos" | "version"
    );
    run_on(&BACKGROUND, automatic, operation, arguments).await
}

pub(super) async fn yt_dlp(
    args: &[String],
    operation: Option<Operation>,
) -> Result<String, String> {
    let playback = matches!(operation, Some(Operation::Playback | Operation::Prebuffer));
    let automatic = matches!(
        operation,
        Some(
            Operation::Download | Operation::Analysis | Operation::VideoText | Operation::Metadata
        )
    );
    let lane = if playback { &PLAYBACK } else { &BACKGROUND };
    let arguments = args.iter().map(String::as_str).collect::<Vec<_>>();
    run_on(lane, automatic, "yt-dlp", &arguments).await
}

pub(super) async fn resolve_playback(id: &str) -> Result<String, String> {
    run_on(&PLAYBACK, false, "resolve", &[id]).await
}

async fn run_on(
    workers: &'static Semaphore,
    automatic: bool,
    operation: &str,
    arguments: &[&str],
) -> Result<String, String> {
    let input = serde_json::to_string(arguments).map_err(|error| error.to_string())?;
    let operation = operation.to_owned();
    tokio::time::timeout(super::bridge_timeout(&operation), async move {
        let permit = workers.acquire().await.map_err(|error| error.to_string())?;
        // A detached automatic call must keep both foreground lanes occupied.
        let playback = if automatic {
            Some(
                PLAYBACK
                    .acquire()
                    .await
                    .map_err(|error| error.to_string())?,
            )
        } else {
            None
        };
        tokio::task::spawn_blocking(move || {
            let _playback = playback;
            let _permit = permit;
            call_java(&operation, &input)
        })
        .await
        .map_err(|error| error.to_string())?
    })
    .await
    .map_err(|_| "The Android YouTube extractor timed out".to_owned())?
}

fn call_java(operation: &str, input: &str) -> Result<String, String> {
    let (vm, class) = BRIDGE
        .get()
        .ok_or("The Android YouTube extractor is not initialized")?;
    let result = vm
        .attach_current_thread_for_scope(|env| -> jni::errors::Result<_> {
            let class = env.new_local_ref(class)?;
            let operation = env.new_string(operation)?;
            let input = env.new_string(input)?;
            let result = env.call_static_method(
                &class,
                jni_str!("run"),
                jni_sig!((JString, JString) -> JString),
                &[JValue::Object(&operation), JValue::Object(&input)],
            );
            if env.exception_check() {
                env.exception_clear();
            }
            let output = env.cast_local::<JString>(result?.l()?)?;
            output.try_to_string(env)
        })
        .map_err(|error| format!("Android extractor bridge: {error}"))?;
    match serde_json::from_str(&result).map_err(|error| error.to_string())? {
        Response::Output { output } if output.len() <= 8 * 1024 * 1024 => Ok(output),
        Response::Output { .. } => Err("The metadata response is too large".into()),
        Response::Error { error } => Err(error),
    }
}
