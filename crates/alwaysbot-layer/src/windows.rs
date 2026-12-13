//! Windows: the few system calls AlwaysBot needs there.

use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

/// Seconds since the last key press or pointer move in this session, as
/// Windows counts them for its own idle features. Which key or where the
/// pointer went is never known. 0 when Windows does not say.
pub fn seconds_since_input() -> f64 {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a properly sized LASTINPUTINFO that lives for the
    // call; Windows only writes `dwTime`.
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return 0.0;
    }
    // SAFETY: GetTickCount takes nothing and only returns a number.
    let now = unsafe { GetTickCount() };
    // Both wrap around after 49.7 days; the difference still holds.
    f64::from(now.wrapping_sub(info.dwTime)) / 1000.0
}
