//! yt-dlp negotiates tokens within a single request. Only a provider name
//! crosses the process boundary, never a token, visitor ID or cookie.
use super::{Operation, Tools, java_root};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::process::Command;

#[derive(Clone, Default)]
pub(super) struct Preferences(Arc<Mutex<HashMap<Operation, &'static str>>>);

impl Preferences {
    pub(super) fn configure(
        &self,
        child: &mut Command,
        tools: &Tools,
        operation: Operation,
        args: &[String],
    ) {
        let Some(root) = tools.newpipe_root.as_deref() else {
            child.args(args);
            return;
        };
        let root = java_root(root);
        let plugins = root.join("pot-plugins");
        let node = root.join("pot/node.exe");
        let server = root.join("pot/server");
        let Some(reset) = args.iter().position(|arg| arg == "--no-plugin-dirs") else {
            child.args(args);
            return;
        };
        if !plugins.is_dir() || !node.is_file() || !server.join("build/generate_once.js").is_file()
        {
            child.args(args);
            return;
        }
        let preferred = self
            .0
            .lock()
            .ok()
            .and_then(|map| map.get(&operation).copied())
            .unwrap_or("bgutil");
        child
            .env("RESONANCE_POT_PREFERRED", preferred)
            .args(&args[..=reset])
            .arg("--plugin-dirs")
            .arg(plugins)
            .arg("--js-runtimes")
            .arg(format!("node:{}", node.display()))
            .arg("--extractor-args")
            .arg(format!(
                "youtubepot-bgutilscript:server_home={}",
                server.display()
            ))
            .args(&args[reset + 1..]);
    }

    pub(super) fn record(&self, operation: Operation, stderr: &[u8]) {
        let winner = stderr.rsplit(|byte| *byte == b'\n').find_map(|line| {
            match line.strip_suffix(b"\r").unwrap_or(line) {
                b"resonance-pot:bgutil" => Some("bgutil"),
                b"resonance-pot:wpc" => Some("wpc"),
                _ => None,
            }
        });
        if let Some(provider) = winner
            && let Ok(mut map) = self.0.lock()
        {
            map.insert(operation, provider);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn order_is_scoped_to_each_operation_and_only_accepts_known_markers() {
        let state = Preferences::default();
        state.record(
            Operation::Playback,
            b"resonance-pot:bgutil\nresonance-pot:wpc\r\n",
        );
        state.record(
            Operation::Playback,
            b"resonance-pot:other\nwarning: resonance-pot:bgutil",
        );
        let root = tempfile::tempdir().unwrap();
        let tools = Tools::bundled(root.path());
        let args = super::super::base_args();
        let command = |operation| {
            let mut child = Command::new(&tools.yt_dlp);
            state.configure(&mut child, &tools, operation, &args);
            child
        };
        assert_eq!(
            command(Operation::Playback).as_std().get_args().count(),
            args.len()
        );
        fs::create_dir_all(root.path().join("pot-plugins")).unwrap();
        fs::create_dir_all(root.path().join("pot/server/build")).unwrap();
        fs::write(root.path().join("pot/node.exe"), []).unwrap();
        fs::write(root.path().join("pot/server/build/generate_once.js"), []).unwrap();
        for (operation, expected) in [
            (Operation::Playback, "wpc"),
            (Operation::Download, "bgutil"),
        ] {
            let child = command(operation);
            let env = child
                .as_std()
                .get_envs()
                .find(|(key, _)| *key == "RESONANCE_POT_PREFERRED")
                .unwrap();
            assert_eq!(env.1.unwrap(), expected);
            let args = child.as_std().get_args().collect::<Vec<_>>();
            assert_eq!(args[1], "--no-plugin-dirs");
            assert_eq!(args[2], "--plugin-dirs");
        }
    }
}
