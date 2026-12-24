use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    System::Threading::{GetCurrentProcess, OpenProcessToken},
    UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW},
};

pub(crate) fn elevated() -> Option<bool> {
    let mut token: HANDLE = std::ptr::null_mut();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut bytes = 0;
    // The token is owned by this function and closed on both query outcomes.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut bytes,
        );
        CloseHandle(token);
        (ok != 0).then_some(elevation.TokenIsElevated != 0)
    }
}

fn rejection(elevation: Option<bool>) -> Option<&'static str> {
    match elevation {
        Some(false) => None,
        Some(true) => Some("Start Resonance without administrator privileges."),
        None => Some("Resonance could not verify the current Windows privileges."),
    }
}

pub(crate) fn allow_startup() -> bool {
    let Some(message) = rejection(elevated()) else {
        return true;
    };
    show_error(message);
    false
}

pub(crate) fn show_error(message: &str) {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(message).as_ptr(),
            wide("Resonance").as_ptr(),
            MB_ICONERROR,
        );
    }
}

#[test]
fn only_a_verified_standard_token_can_start() {
    assert!(rejection(Some(false)).is_none());
    assert!(rejection(Some(true)).is_some());
    assert!(rejection(None).is_some());
    let actual = elevated().expect("Windows token query must succeed");
    assert_eq!(rejection(Some(actual)).is_some(), actual);
}
