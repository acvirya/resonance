#[cfg(windows)]
fn main() {
    tauri_app_lib::bilibili_resolver::login_probe::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The Bilibili login probe requires Windows WebView2.");
}
