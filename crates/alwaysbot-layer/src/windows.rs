//! Windows: the few system calls AlwaysBot needs there.

use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetCursorPos, GetShellWindow, GetWindowLongW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE,
    SW_SHOWNORMAL, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

/// A visible frame in physical desktop pixels. Only our own windows need
/// a title, to distinguish the settings and other panels from the pet.
pub struct Frame {
    pub id: u64,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub own_title: Option<String>,
}

/// Topmost first. Collect handles before querying any individual window.
pub fn frames() -> Vec<Frame> {
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        // SAFETY: EnumWindows calls us synchronously with the vector below.
        unsafe { &mut *(data as *mut Vec<HWND>) }.push(hwnd);
        1
    }
    let mut handles = Vec::<HWND>::new();
    // SAFETY: the vector lives until enumeration returns, and the callback
    // has exclusive access to it for the duration of each call.
    unsafe { EnumWindows(Some(visit), std::ptr::from_mut(&mut handles) as LPARAM) };
    handles.into_iter().filter_map(frame).collect()
}

fn frame(hwnd: HWND) -> Option<Frame> {
    // SAFETY: these calls accept a window handle and report failure if the
    // window has since closed. All output buffers have the indicated sizes.
    unsafe {
        if hwnd == GetShellWindow() || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return None;
        }
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if style & (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) != 0 {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        match String::from_utf16_lossy(&class[..n as usize]).as_str() {
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => return None,
            _ => {}
        }
        // Windows on other virtual desktops can still be marked visible.
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            std::ptr::from_mut(&mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }
        // GetWindowRect includes invisible resize borders. Prefer the
        // painted frame so the pet's feet touch the visible top edge.
        let mut rect = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            std::ptr::from_mut(&mut rect).cast(),
            size_of::<RECT>() as u32,
        ) < 0
            && GetWindowRect(hwnd, &mut rect) == 0
        {
            return None;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, &mut pid) == 0 {
            return None;
        }
        let own_title = (pid == std::process::id()).then(|| {
            let mut title = [0u16; 128];
            let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            String::from_utf16_lossy(&title[..n as usize])
        });
        Some(Frame {
            id: hwnd as usize as u64,
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
            own_title,
        })
    }
}

/// Bottom of the usable part of the primary monitor, in desktop pixels.
pub fn work_bottom() -> Option<i32> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the primary screen contains (0, 0). The output buffer has
    // the size declared in cbSize and is read only on success.
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        (GetMonitorInfoW(monitor, &mut info) != 0).then_some(info.rcWork.bottom)
    }
}

/// Pointer position while carrying the pet, in physical desktop pixels.
pub fn pointer() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    // SAFETY: point is writable and lives through the call.
    (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
}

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

/// The clipboard format for UTF-16 text (`CF_UNICODETEXT`).
const UNICODE_TEXT: u32 = 13;

/// Puts `text` on the clipboard. `owner` is one of our own windows; without
/// one, Windows would refuse the text. False when another program holds the
/// clipboard, which seldom lasts, or there is no memory for it.
pub fn copy_text(owner: isize, text: &str) -> bool {
    // Windows ends lines with both, and the text with a zero; one inside
    // the text would cut it short.
    let lines = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let wide: Vec<u16> = lines
        .encode_utf16()
        .filter(|&unit| unit != 0)
        .chain([0])
        .collect();
    // SAFETY: the memory is as large as `wide` and is written only while
    // locked. Once SetClipboardData took it, it is the system's; until then
    // it is ours to free. The clipboard is closed on every way out.
    unsafe {
        if OpenClipboard(owner as HWND) == 0 {
            return false;
        }
        let memory = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(wide.as_slice()));
        let mut taken = false;
        if !memory.is_null() {
            let to = GlobalLock(memory).cast::<u16>();
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), to, wide.len());
                GlobalUnlock(memory);
                taken = EmptyClipboard() != 0 && !SetClipboardData(UNICODE_TEXT, memory).is_null();
            }
            if !taken {
                GlobalFree(memory);
            }
        }
        CloseClipboard();
        taken
    }
}

/// Opens a web address, file or folder with the program Windows uses for
/// it. There is no command line, so nothing in `target` is read as one.
pub fn open(target: &str) -> std::io::Result<()> {
    if target.contains('\0') {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    }
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (verb, target) = (wide("open"), wide(&plain_path(target)));
    // What opens it may need COM, set up the way the shell wants it, which
    // the calling thread may not have.
    let opened = std::thread::spawn(move || {
        // SAFETY: both strings end in a zero and outlive the call, the other
        // pointers may be null, and COM is closed only if it was opened.
        unsafe {
            let com = CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            );
            let result = ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            ) as isize;
            let error = std::io::Error::last_os_error();
            if com >= 0 {
                CoUninitialize();
            }
            // Above 32 it worked, by its documentation.
            if result > 32 {
                Ok(())
            } else {
                Err(error)
            }
        }
    });
    opened
        .join()
        .unwrap_or_else(|_| Err(std::io::Error::other("the opener stopped")))
}

/// A full path as Rust gives it (`\\?\C:\x`, `\\?\UNC\server\x`) the
/// way programs write it: many do not open the other form.
fn plain_path(target: &str) -> String {
    match target.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => rest.to_string(),
        },
        None => target.to_string(),
    }
}

/// Whether the process `id` runs as the same user as this one. Any doubt,
/// such as a process this user may not ask about, is a no.
pub fn runs_as_this_user(id: u32) -> bool {
    // SAFETY: a null handle is a failure and is not used; a good one is
    // closed once. The handle of this process itself needs no closing.
    unsafe {
        let other = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if other.is_null() {
            return false;
        }
        let users = user_of(other).zip(user_of(GetCurrentProcess()));
        CloseHandle(other);
        users.is_some_and(|(a, b)| {
            let sid = |user: &Vec<u64>| (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            EqualSid(sid(&a), sid(&b)) != 0
        })
    }
}

/// The `TOKEN_USER` of a process, in memory aligned for it.
///
/// # Safety
///
/// `process` must be an open process handle.
unsafe fn user_of(process: HANDLE) -> Option<Vec<u64>> {
    // SAFETY: the buffer is as long as said, and the token is closed once.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        // A user's identifier is at most 68 bytes.
        let mut user = vec![0u64; 32];
        let (size, mut used) = (std::mem::size_of_val(user.as_slice()) as u32, 0);
        let fine = GetTokenInformation(token, TokenUser, user.as_mut_ptr().cast(), size, &mut used);
        CloseHandle(token);
        (fine != 0).then_some(user)
    }
}

#[cfg(test)]
mod tests {
    use super::{plain_path, runs_as_this_user};

    #[test]
    fn this_process_runs_as_this_user() {
        assert!(runs_as_this_user(std::process::id()));
        assert!(!runs_as_this_user(0));
    }

    #[test]
    fn full_paths_are_written_the_usual_way() {
        assert_eq!(plain_path(r"\\?\C:\Notes\a.md"), r"C:\Notes\a.md");
        assert_eq!(plain_path(r"\\?\UNC\nas\notes"), r"\\nas\notes");
        assert_eq!(
            plain_path("https://example.org/?a=1&b=2"),
            "https://example.org/?a=1&b=2"
        );
    }
}
