use std::sync::Mutex;
use tauri::{
    Emitter, Manager,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_notification::NotificationExt;

const FULL_MINIMUM: (f64, f64) = (320., 480.);
const MINI_MINIMUM: (f64, f64) = (320., 260.);
const MINI_SIZE: (f64, f64) = (520., 280.);

#[derive(Clone, Copy, Default, serde::Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum CloseBehavior {
    #[default]
    Tray,
    Quit,
}

#[derive(Default)]
pub struct DesktopState {
    full_window: Mutex<Option<FullWindow>>,
    close_behavior: Mutex<CloseBehavior>,
    pub shortcut_errors: Mutex<Vec<String>>,
}

#[derive(Clone, Copy)]
struct FullWindow {
    size: tauri::PhysicalSize<u32>,
    maximized: bool,
}

impl DesktopState {
    pub fn hide_on_close(&self) -> bool {
        *self
            .close_behavior
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            == CloseBehavior::Tray
    }
}

#[tauri::command]
pub fn set_close_behavior(
    state: tauri::State<'_, DesktopState>,
    behavior: CloseBehavior,
) -> Result<(), String> {
    *state.close_behavior.lock().map_err(|e| e.to_string())? = behavior;
    Ok(())
}

pub fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let items = [
        ("show", "Open Resonance"),
        ("toggle", "Play / Pause"),
        ("previous", "Previous"),
        ("next", "Next"),
        ("stop", "Stop"),
        ("quit", "Quit"),
    ]
    .into_iter()
    .map(|(id, text)| MenuItem::with_id(app, id, text, true, None::<&str>))
    .collect::<tauri::Result<Vec<_>>>()?;
    let refs: Vec<&dyn tauri::menu::IsMenuItem<_>> = items.iter().map(|i| i as _).collect();
    let menu = Menu::with_items(app, &refs)?;
    let mut tray = TrayIconBuilder::with_id("resonance")
        .tooltip("Resonance")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "quit" => app.exit(0),
            action => {
                let _ = app.emit("media-control", action);
            }
        });
    #[cfg(windows)]
    {
        tray = with_windows_tray_clicks(tray, menu.clone());
    }
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.handle().plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, shortcut, event| {
                if event.state() != ShortcutState::Pressed {
                    return;
                }
                let action = [
                    (Code::MediaPlayPause, "toggle"),
                    (Code::MediaTrackNext, "next"),
                    (Code::MediaTrackPrevious, "previous"),
                    (Code::MediaStop, "stop"),
                ]
                .into_iter()
                .find(|(code, _)| shortcut == &Shortcut::new(None, *code));
                if let Some((_, action)) = action {
                    let _ = app.emit("media-control", action);
                }
            })
            .build(),
    )?;
    for code in [
        Code::MediaPlayPause,
        Code::MediaTrackNext,
        Code::MediaTrackPrevious,
        Code::MediaStop,
    ] {
        if let Err(error) = app.global_shortcut().register(Shortcut::new(None, code)) {
            app.state::<DesktopState>()
                .shortcut_errors
                .lock()
                .unwrap()
                .push(error.to_string());
        }
    }
    Ok(())
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg(windows)]
#[derive(Default)]
struct TrayClicks {
    pending: Option<u64>,
    sequence: u64,
    ignore_release: bool,
}

#[cfg(windows)]
impl TrayClicks {
    fn left_release(&mut self) -> Option<u64> {
        if std::mem::take(&mut self.ignore_release) {
            return None;
        }
        self.sequence = self.sequence.wrapping_add(1);
        self.pending = Some(self.sequence);
        self.pending
    }

    fn double_click(&mut self) {
        self.pending = None;
        self.ignore_release = true;
    }

    fn open_menu(&mut self, sequence: u64) -> bool {
        if self.pending != Some(sequence) {
            return false;
        }
        self.pending = None;
        true
    }
}

#[cfg(windows)]
fn with_windows_tray_clicks(
    tray: TrayIconBuilder<tauri::Wry>,
    menu: Menu<tauri::Wry>,
) -> TrayIconBuilder<tauri::Wry> {
    use std::{sync::Arc, time::Duration};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
    // SAFETY: GetDoubleClickTime reads a Windows setting and takes no pointers.
    let delay = Duration::from_millis(u64::from(unsafe {
        windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime()
    }));
    let clicks = Arc::new(Mutex::new(TrayClicks::default()));
    tray.show_menu_on_left_click(false)
        .on_tray_icon_event(move |icon, event| {
            let app = icon.app_handle();
            match event {
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    clicks
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .double_click();
                    show_main(app);
                }
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Down,
                    ..
                } => {
                    clicks
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .ignore_release = false;
                }
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                } => {
                    let ticket = clicks
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .left_release();
                    let Some(ticket) = ticket else { return };
                    let (app, clicks, menu) = (app.clone(), clicks.clone(), menu.clone());
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(delay).await;
                        let handle = app.clone();
                        let _ = app.run_on_main_thread(move || {
                            if !clicks
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .open_menu(ticket)
                            {
                                return;
                            }
                            if let Some(window) = handle.get_webview_window("main")
                                && let Ok(origin) = window.inner_position()
                            {
                                let _ = window.popup_menu_at(
                                    &menu,
                                    tauri::PhysicalPosition::new(
                                        position.x as i32 - origin.x,
                                        position.y as i32 - origin.y,
                                    ),
                                );
                            }
                        });
                    });
                }
                TrayIconEvent::Click {
                    button: MouseButton::Right,
                    ..
                } => {
                    clicks.lock().unwrap_or_else(|e| e.into_inner()).pending = None;
                }
                _ => {}
            }
        })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopStatus {
    mini: bool,
    shortcut_errors: Vec<String>,
}

#[tauri::command]
pub fn desktop_status(state: tauri::State<'_, DesktopState>) -> Result<DesktopStatus, String> {
    Ok(DesktopStatus {
        mini: state
            .full_window
            .lock()
            .map_err(|e| e.to_string())?
            .is_some(),
        shortcut_errors: state
            .shortcut_errors
            .lock()
            .map_err(|e| e.to_string())?
            .clone(),
    })
}

#[tauri::command]
pub fn toggle_mini_player(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, DesktopState>,
) -> Result<bool, String> {
    let mut previous = state.full_window.lock().map_err(|e| e.to_string())?;
    if let Some(full) = *previous {
        if window.is_maximized().map_err(|e| e.to_string())? {
            window.unmaximize().map_err(|e| e.to_string())?;
        }
        window
            .set_min_size(Some(tauri::LogicalSize::<f64>::from(FULL_MINIMUM)))
            .map_err(|e| e.to_string())?;
        window.set_size(full.size).map_err(|e| e.to_string())?;
        window.set_always_on_top(false).map_err(|e| e.to_string())?;
        if full.maximized {
            window.maximize().map_err(|e| e.to_string())?;
        }
        *previous = None;
    } else {
        let maximized = window.is_maximized().map_err(|e| e.to_string())?;
        if maximized {
            window.unmaximize().map_err(|e| e.to_string())?;
        }
        // Capture the restored size so exiting mini mode preserves Restore as well as Maximize.
        let size = window.inner_size().map_err(|e| e.to_string())?;
        window
            .set_min_size(Some(tauri::LogicalSize::<f64>::from(MINI_MINIMUM)))
            .map_err(|e| e.to_string())?;
        window
            .set_size(tauri::LogicalSize::<f64>::from(MINI_SIZE))
            .map_err(|e| e.to_string())?;
        window.set_always_on_top(true).map_err(|e| e.to_string())?;
        *previous = Some(FullWindow { size, maximized });
    }
    Ok(previous.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn double_click_suppresses_both_single_click_menu_requests() {
        let mut clicks = TrayClicks::default();
        let first = clicks.left_release().unwrap();
        clicks.double_click();
        assert!(clicks.left_release().is_none());
        assert!(!clicks.open_menu(first));
        let next = clicks.left_release().unwrap();
        assert!(clicks.open_menu(next));
        assert!(!clicks.open_menu(next));
    }

    #[test]
    fn close_behavior_defaults_to_tray_and_accepts_only_supported_policies() {
        let state = DesktopState::default();
        assert!(state.hide_on_close());
        *state.close_behavior.lock().unwrap() = serde_json::from_str("\"quit\"").unwrap();
        assert!(!state.hide_on_close());
        *state.close_behavior.lock().unwrap() = serde_json::from_str("\"tray\"").unwrap();
        assert!(state.hide_on_close());
        assert!(serde_json::from_str::<CloseBehavior>("\"invalid\"").is_err());
    }
    #[test]
    fn window_configuration_and_mode_constraints_fit_the_responsive_player() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let window = &config["app"]["windows"][0];
        assert_eq!(window["decorations"], false);
        assert_eq!(window["minWidth"].as_f64(), Some(FULL_MINIMUM.0));
        assert_eq!(window["minHeight"].as_f64(), Some(FULL_MINIMUM.1));
        assert!(window["width"].as_f64().unwrap() >= FULL_MINIMUM.0);
        assert!(window["height"].as_f64().unwrap() >= FULL_MINIMUM.1);
        assert!(MINI_SIZE.0 >= MINI_MINIMUM.0 && MINI_SIZE.1 >= MINI_MINIMUM.1);
        assert!(MINI_MINIMUM.1 >= 228.); // Header + all four compact player rows.
    }

    #[test]
    fn custom_title_bar_has_native_window_control_permissions() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let permissions = capability["permissions"].as_array().unwrap();
        for permission in ["minimize", "toggle-maximize", "close", "start-dragging"] {
            assert!(permissions.contains(&serde_json::json!(format!(
                "core:window:allow-{permission}"
            ))));
        }
    }
}

#[tauri::command]
pub fn notify_track(app: tauri::AppHandle, title: String, artist: String) -> Result<(), String> {
    if app
        .get_webview_window("main")
        .is_some_and(|w| w.is_focused().unwrap_or(false))
    {
        return Ok(());
    }
    app.notification()
        .builder()
        .title(title)
        .body(artist)
        .show()
        .map_err(|e| e.to_string())
}
