//! Small macOS bindings GPUI does not provide.

#[cfg(target_os = "macos")]
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn EnableSecureEventInput() -> i32;
    fn DisableSecureEventInput() -> i32;
}

/// Secure Keyboard Entry: while on, other apps cannot observe keystrokes.
/// Calls must be balanced, which the caller guarantees by tracking the state.
pub fn set_secure_keyboard_entry(on: bool) {
    #[cfg(target_os = "macos")]
    // SAFETY: Carbon functions without arguments; enable/disable calls are balanced by
    // the caller, which only toggles when the tracked state changes.
    unsafe {
        let status = if on {
            EnableSecureEventInput()
        } else {
            DisableSecureEventInput()
        };
        if status != 0 {
            tracing::warn!(status, on, "secure keyboard entry call failed");
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = on;
}
