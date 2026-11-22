fn main() {
    // Rebuild the native resources when a bundled icon changes.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build();
    // TaskDialogIndirect also requires v6 controls in Windows test executables and probes.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        for target in ["tests", "examples"] {
            println!("cargo:rustc-link-arg-{target}=/MANIFEST:EMBED");
            println!(
                "cargo:rustc-link-arg-{target}=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
            );
        }
    }
}
