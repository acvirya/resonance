use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::Command;

pub(crate) async fn capture<'a>(
    program: &Path,
    args: impl IntoIterator<Item = &'a String>,
    directory: Option<&Path>,
    timeout: Duration,
) -> Result<String, String> {
    let mut child = Command::new(program);
    child.stdin(Stdio::null()).kill_on_drop(true).args(args);
    #[cfg(windows)]
    child.creation_flags(0x08000000);
    if let Some(directory) = directory {
        child.current_dir(directory);
    }
    let output = tokio::time::timeout(timeout, child.output())
        .await
        .map_err(|_| format!("The process timed out after {} seconds", timeout.as_secs()))?
        .map_err(|e| {
            format!(
                "Could not start the bundled tool {}: {e}.",
                program.display()
            )
        })?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(2000)
            .collect());
    }
    if output.stdout.len() > 8 * 1024 * 1024 {
        return Err("The metadata response is too large".into());
    }
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}
