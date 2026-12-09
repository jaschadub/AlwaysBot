//! Where the windows on a Mac's screens are, from Core Graphics' window
//! list. Reading where windows are and who owns them needs no permission;
//! only their titles would (screen recording), and those are not read.

use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{CGEvent, CGWindowListCopyWindowInfo, CGWindowListOption};

/// A window that shows on a screen, in points from the top left corner of
/// the main screen.
#[derive(Debug, Clone, PartialEq)]
pub struct OnScreen {
    /// The window's number, which stays the same while it is moved.
    pub id: u64,
    /// The process that owns it.
    pub pid: i64,
    /// 0 for ordinary windows; the menu bar, the Dock and floating panels
    /// sit on higher layers.
    pub layer: i64,
    /// 0 for a window that cannot be seen.
    pub alpha: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

type Info = CFDictionary<CFString, CFType>;

fn number(info: &Info, key: &'static str) -> Option<f64> {
    let value = info.get(&CFString::from_static_str(key))?;
    value.downcast::<CFNumber>().ok()?.as_f64()
}

fn read(info: &Info) -> Option<OnScreen> {
    let bounds = info
        .get(&CFString::from_static_str("kCGWindowBounds"))?
        .downcast::<CFDictionary>()
        .ok()?;
    // SAFETY: Core Graphics documents a window's bounds as a dictionary
    // from the strings X, Y, Width and Height to numbers.
    let bounds: &Info = unsafe { bounds.cast_unchecked() };
    Some(OnScreen {
        id: number(info, "kCGWindowNumber")? as u64,
        pid: number(info, "kCGWindowOwnerPID")? as i64,
        layer: number(info, "kCGWindowLayer").unwrap_or(0.0) as i64,
        alpha: number(info, "kCGWindowAlpha").unwrap_or(1.0),
        x: number(bounds, "X")?,
        y: number(bounds, "Y")?,
        width: number(bounds, "Width")?,
        height: number(bounds, "Height")?,
    })
}

/// The windows on the screens now, from the frontmost to the backmost.
/// Empty when Core Graphics gives no list.
pub fn windows() -> Vec<OnScreen> {
    let options =
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, 0) else {
        return Vec::new();
    };
    let infos: Vec<CFRetained<CFType>> = {
        // SAFETY: Core Graphics documents the window list as an array of
        // dictionaries, which are Core Foundation objects.
        let list = unsafe { list.cast_unchecked::<CFType>() };
        list.to_vec()
    };
    infos
        .into_iter()
        .filter_map(|info| info.downcast::<CFDictionary>().ok())
        .filter_map(|info| {
            // SAFETY: each window's dictionary has string keys and Core
            // Foundation values.
            let info: &Info = unsafe { info.cast_unchecked() };
            read(info)
        })
        .collect()
}

/// Where the mouse pointer is, in points from the top left corner of the
/// main screen, like [`windows`]. Needs no permission.
pub fn pointer() -> Option<(f64, f64)> {
    let event = CGEvent::new(None)?;
    let point = CGEvent::location(Some(&event));
    Some((point.x, point.y))
}

// ------------------------------------------------------------ microphones

/// Core Audio's address of a property.
#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const std::ffi::c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const std::ffi::c_void,
        size: *mut u32,
        data: *mut std::ffi::c_void,
    ) -> i32;
}

const SYSTEM_OBJECT: u32 = 1;
const SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
const PROCESS_LIST: u32 = u32::from_be_bytes(*b"prs#");
const PROCESS_PID: u32 = u32::from_be_bytes(*b"ppid");
const PROCESS_BUNDLE: u32 = u32::from_be_bytes(*b"pbid");
const PROCESS_RECORDING: u32 = u32::from_be_bytes(*b"piri");

fn address(selector: u32) -> Address {
    Address {
        selector,
        scope: SCOPE_GLOBAL,
        element: 0,
    }
}

/// A fixed-size property of a Core Audio object.
fn value<T: Copy + Default>(object: u32, selector: u32) -> Option<T> {
    let mut data = T::default();
    let mut size = std::mem::size_of::<T>() as u32;
    // SAFETY: `data` is a valid, writable `T` of `size` bytes, and Core
    // Audio writes at most `size` bytes.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &address(selector),
            0,
            std::ptr::null(),
            &mut size,
            (&mut data as *mut T).cast(),
        )
    };
    (status == 0 && size as usize == std::mem::size_of::<T>()).then_some(data)
}

/// A process's bundle id, such as `us.zoom.xos`.
fn bundle_id(process: u32) -> Option<String> {
    let raw: usize = value(process, PROCESS_BUNDLE)?;
    let pointer = std::ptr::NonNull::new(raw as *mut CFString)?;
    // SAFETY: Core Audio hands out the bundle id as a CFString the caller
    // owns (a +1 reference), so it is released when this goes away.
    let string = unsafe { CFRetained::from_raw(pointer) };
    Some(string.to_string()).filter(|s| !s.is_empty())
}

/// A program that records from a microphone now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub pid: i32,
    /// Its bundle id, when it has one.
    pub bundle: Option<String>,
}

/// The programs that record from a microphone now, as Core Audio counts
/// them. Needs macOS 14 or newer, which added the list of processes; older
/// systems give an error. No permission is asked and no audio is read.
pub fn recording() -> Result<Vec<Recording>, String> {
    let mut size = 0u32;
    // SAFETY: only writes the list's size in bytes into `size`.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            SYSTEM_OBJECT,
            &address(PROCESS_LIST),
            0,
            std::ptr::null(),
            &mut size,
        )
    };
    if status != 0 {
        return Err(
            "this macOS does not list which programs use the microphone; \
                    macOS 14 or newer does"
                .to_string(),
        );
    }
    let mut ids = vec![0u32; size as usize / std::mem::size_of::<u32>()];
    let mut size = (ids.len() * std::mem::size_of::<u32>()) as u32;
    // SAFETY: `ids` has room for `size` bytes of object ids.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &address(PROCESS_LIST),
            0,
            std::ptr::null(),
            &mut size,
            ids.as_mut_ptr().cast(),
        )
    };
    if status != 0 {
        return Err(format!("Core Audio would not list its programs ({status})"));
    }
    ids.truncate(size as usize / std::mem::size_of::<u32>());
    Ok(ids
        .into_iter()
        .filter(|&process| value::<u32>(process, PROCESS_RECORDING).unwrap_or(0) != 0)
        .filter_map(|process| {
            Some(Recording {
                pid: value::<i32>(process, PROCESS_PID)?,
                bundle: bundle_id(process),
            })
        })
        .collect())
}
