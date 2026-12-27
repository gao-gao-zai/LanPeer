//! Windows 11 compositor-native window rounding for LanPeer's custom chrome.
//! No transparency, fixed pixel clip, subclassing, or global OS setting.
use std::ffi::c_void;
use tauri::{Manager, Runtime};

// DwmSetWindowAttribute is available on Windows 10 and 11; the corner
// preference attribute itself is supported starting Windows 11 build 22000.
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: *mut c_void,
        attribute: u32,
        value: *const c_void,
        value_size: u32,
    ) -> i32;
}
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_ROUND: i32 = 2;

pub(crate) fn configure<R: Runtime>(app: &tauri::App<R>) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    // Tauri/Tao's shadow frame supplies a native non-client edge which
    // helps Windows 11 round undecorated windows. Preserve resize/snap.
    let _ = window.set_shadow(true);
    if let Ok(hwnd) = window.hwnd() {
        let preference = DWMWCP_ROUND;
        // SAFETY: hwnd belongs to the live main WebViewWindow, and
        // preference is a correctly sized read-only enum value valid
        // for the duration of the synchronous system call.
        let _result = unsafe {
            DwmSetWindowAttribute(
                hwnd.0.cast(),
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&preference as *const i32).cast(),
                std::mem::size_of_val(&preference) as u32,
            )
        };
        // Win10/remote/unsupported compositors may decline the preference.
        // Leave native geometry and accessibility intact; Windows decides
        // when snapped/maximized windows are square, and scales the corners.
    }
}
