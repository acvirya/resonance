fn main() {
    // Rebuild the native resources when a bundled icon changes.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build();
    // MockRuntime pulls in TaskDialogIndirect; Windows test executables need v6 controls too.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-tests=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
}
