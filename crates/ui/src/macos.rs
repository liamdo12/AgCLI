//! Small macOS bindings GPUI does not provide.

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceFlagsState(state_id: i32) -> u64;
}

/// Which Option keys are down right now: (left, right). macOS keeps the
/// device-dependent bits (NX_DEVICELALTKEYMASK / NX_DEVICERALTKEYMASK) that GPUI's
/// single `alt` flag drops.
pub fn option_keys() -> Option<(bool, bool)> {
    #[cfg(target_os = "macos")]
    {
        const HID_SYSTEM_STATE: i32 = 1;
        const LEFT_OPTION: u64 = 0x20;
        const RIGHT_OPTION: u64 = 0x40;
        // SAFETY: reads the current modifier flags; no arguments besides the state id.
        let flags = unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) };
        Some((flags & LEFT_OPTION != 0, flags & RIGHT_OPTION != 0))
    }
    #[cfg(not(target_os = "macos"))]
    None
}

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

/// Bounces the Dock icon once (no-op while the app is active).
pub fn request_user_attention() {
    #[cfg(target_os = "macos")]
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};
        let app = NSApplication::sharedApplication(mtm);
        app.requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }
}
