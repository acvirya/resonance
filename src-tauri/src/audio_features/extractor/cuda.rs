use super::Result;
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

// Only use the NVIDIA installation directories. Never append the library, download,
// or working directory to the process-wide search path.
fn installation(base: &Path, prefix: &str, required: &str) -> Option<PathBuf> {
    let mut versions = std::fs::read_dir(base)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let suffix = name.to_str()?.strip_prefix(prefix)?;
            let version = suffix
                .split('.')
                .map(str::parse::<u32>)
                .collect::<std::result::Result<Vec<_>, _>>()
                .ok()?;
            Some((version, entry.path().join("bin")))
        })
        .collect::<Vec<_>>();
    versions.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().find_map(|(_, bin)| {
        [bin.join("12.8"), bin.join("12"), bin]
            .into_iter()
            .find(|dir| dir.join(required).is_file())
    })
}

fn preload(dir: &Path, names: &[&str]) -> Result<()> {
    for name in names {
        let path = dir.join(name);
        let wide = path
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        // Keep the module loaded for the lifetime of ONNX Runtime. LoadLibraryExW
        // takes a nul-terminated path and resolves dependencies beside the DLL or in System32.
        let handle = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if handle.is_null() {
            return Err(format!(
                "Could not load {name}. {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

fn load_from(program_files: &Path) -> Result<()> {
    let toolkit = installation(
        &program_files.join(r"NVIDIA GPU Computing Toolkit\CUDA"),
        "v12.",
        "cudart64_12.dll",
    );
    let cudnn = installation(&program_files.join(r"NVIDIA\CUDNN"), "v9.", "cudnn64_9.dll");
    if let Some(bin) = toolkit.as_ref() {
        preload(
            bin,
            &[
                "cudart64_12.dll",
                "cublasLt64_12.dll",
                "cublas64_12.dll",
                "cufft64_11.dll",
                "nvrtc64_120_0.dll",
                "nvJitLink_120_0.dll",
            ],
        )?;
    }
    if let Some(bin) = cudnn.as_ref() {
        preload(
            bin,
            &[
                "cudnn64_9.dll",
                "cudnn_graph64_9.dll",
                "cudnn_ops64_9.dll",
                "cudnn_cnn64_9.dll",
                "cudnn_heuristic64_9.dll",
                "cudnn_engines_precompiled64_9.dll",
                "cudnn_engines_runtime_compiled64_9.dll",
                "cudnn_adv64_9.dll",
            ],
        )?;
    }
    Ok(())
}

pub(super) fn select_runtime(primary: PathBuf, ffmpeg: &Path) -> PathBuf {
    let Some(directory) = ffmpeg.parent().filter(|path| path.is_absolute()) else {
        return primary;
    };
    let directory = directory.join("directml");
    if !directory.is_dir() || cuda_available() {
        return primary;
    }
    let libraries = [
        (
            "onnxruntime.dll",
            "f5131591edac6b0a8090d0e329040a49319d7a689cb5b465235fbf7030fa8027",
        ),
        (
            "onnxruntime_providers_shared.dll",
            "3b27e1417d12b73a6a34d80414c083e359e092d2f0ce572d7e67be8cdbe9e825",
        ),
        (
            "DirectML.dll",
            "9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1",
        ),
    ];
    if libraries
        .iter()
        .any(|(file, hash)| super::verify_library(&directory.join(file), hash).is_err())
        || preload(&directory, &["DirectML.dll"]).is_err()
    {
        return primary;
    }
    directory.join("onnxruntime.dll")
}

fn cuda_available() -> bool {
    load().is_ok()
        && ["cublasLt64_12.dll", "cudnn64_9.dll"].iter().all(|name| {
            let wide = name.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
            // Inspect modules already loaded from the trusted toolkit directories.
            !unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(wide.as_ptr()) }
                .is_null()
        })
}

pub(super) fn load() -> Result<()> {
    static LOADED: OnceLock<Result<()>> = OnceLock::new();
    LOADED
        .get_or_init(|| {
            let root = PathBuf::from(
                std::env::var_os("ProgramFiles").ok_or("Missing Program Files directory")?,
            );
            if !root.is_absolute() {
                return Err("Invalid Program Files directory".into());
            }
            load_from(&root)
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chooses_latest_compatible_toolkit() {
        let root = tempfile::tempdir().unwrap();
        for version in ["v12.8", "v12.10", "v13.0"] {
            let bin = root.path().join(version).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(bin.join("cudart64_12.dll"), []).unwrap();
        }
        assert_eq!(
            installation(root.path(), "v12.", "cudart64_12.dll"),
            Some(root.path().join("v12.10").join("bin"))
        );
    }

    #[test]
    fn installed_directml_inference() {
        let Some(root) = std::env::var_os("RESONANCE_TEST_MERT_PATH") else {
            return;
        };
        let Some(tools) = std::env::var_os("RESONANCE_TEST_DIRECTML_TOOLS") else {
            return;
        };
        let model = super::super::Model::open(
            Path::new(&root),
            super::super::ModelConfig {
                prefer_gpu: true,
                threads: 4,
            },
            &Path::new(&tools).join("ffmpeg.exe"),
        )
        .unwrap();
        assert_eq!(model.backend(), "DirectML FP32", "{:?}", model.gpu_error);
    }

    #[test]
    fn installed_cuda_inference() {
        let Some(root) = std::env::var_os("RESONANCE_TEST_MERT_PATH") else {
            return;
        };
        if let Some(program_files) = std::env::var_os("RESONANCE_TEST_CUDA_ROOT") {
            let dir = Path::new(&program_files);
            assert!(
                installation(
                    &dir.join(r"NVIDIA GPU Computing Toolkit\CUDA"),
                    "v12.",
                    "cudart64_12.dll"
                )
                .is_some()
            );
            load_from(dir).unwrap();
        }
        let mut model = super::super::Model::open(
            Path::new(&root),
            super::super::ModelConfig {
                prefer_gpu: true,
                threads: 4,
            },
            Path::new("ffmpeg"),
        )
        .unwrap();
        assert!(model.cuda, "{:?}", model.gpu_error);
        let batch = super::super::Batch::prepare(vec![vec![0.; super::super::CHUNK_SAMPLES]], true);
        assert_eq!(model.infer(batch).unwrap().len(), 1);
    }
}
