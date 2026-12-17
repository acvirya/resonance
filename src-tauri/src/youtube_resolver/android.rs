use jni::{
    Env, JavaVM, jni_sig, jni_str,
    objects::{JClass, JString, JValue},
    refs::Global,
};
use serde::Deserialize;
use std::{sync::OnceLock, time::Duration};
use tokio::sync::Semaphore;

static BRIDGE: OnceLock<(JavaVM, Global<JClass<'static>>)> = OnceLock::new();
static WORKERS: Semaphore = Semaphore::const_new(3);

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
    let input = serde_json::to_string(arguments).map_err(|error| error.to_string())?;
    let operation = operation.to_owned();
    tokio::time::timeout(Duration::from_secs(90), async move {
        let permit = WORKERS.acquire().await.map_err(|error| error.to_string())?;
        tokio::task::spawn_blocking(move || {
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
        .map_err(|error| format!("Android NewPipe bridge: {error}"))?;
    match serde_json::from_str(&result).map_err(|error| error.to_string())? {
        Response::Output { output } if output.len() <= 8 * 1024 * 1024 => Ok(output),
        Response::Output { .. } => Err("The metadata response is too large".into()),
        Response::Error { error } => Err(error),
    }
}
