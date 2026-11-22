//! Exercises the actual packaged Java runtime rather than the extractor fixture.
#[cfg(windows)]
#[tokio::test]
#[ignore = "requires npm run tools:prepare; no network required"]
async fn newpipe_loads_from_verbatim_paths_and_install_folders_with_spaces() {
    use std::path::Path;
    use tauri_app_lib::youtube_resolver::{Tools, YoutubeResolver};

    fn copy_tree(source: &Path, destination: &Path) {
        std::fs::create_dir_all(destination).unwrap();
        for entry in std::fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            let target = destination.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let tools = Tools::default();
    let source = tools.newpipe_root.as_ref().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let installed = directory.path().join("Resonance Music Install");
    for folder in ["newpipe", "jre"] {
        copy_tree(&source.join(folder), &installed.join(folder));
    }
    for root in [
        source.canonicalize().unwrap(),
        installed.canonicalize().unwrap(),
    ] {
        assert!(root.to_string_lossy().starts_with(r"\\?\"));
        let status = YoutubeResolver::new(Tools {
            newpipe_root: Some(root.clone()),
            ..tools.clone()
        })
        .diagnostics()
        .await;
        let status = serde_json::to_value(status).unwrap();
        assert!(
            status["newpipe"]["Ok"].is_string(),
            "{}: {status}",
            root.display()
        );
    }
}
