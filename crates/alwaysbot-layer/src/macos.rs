//! Where the windows on a Mac's screens are, from Core Graphics' window
//! list. Reading where windows are and who owns them needs no permission;
//! only their titles would (screen recording), and those are not read.

use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{
    CGEvent, CGEventSource, CGEventSourceStateID, CGEventType, CGWindowListCopyWindowInfo,
    CGWindowListOption,
};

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
const PROCESS_PLAYING: u32 = u32::from_be_bytes(*b"piro");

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

/// A program that uses sound now, as Core Audio counts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioProcess {
    pub pid: i32,
    /// Its bundle id, such as `us.zoom.xos`, when it has one.
    pub bundle: Option<String>,
    /// Records from a microphone.
    pub recording: bool,
    /// Plays sound.
    pub playing: bool,
}

/// A program that records from a microphone now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub pid: i32,
    /// Its bundle id, when it has one.
    pub bundle: Option<String>,
}

/// The programs that use sound now, recording or playing. Needs macOS 14
/// or newer, which added the list of processes; older systems give an
/// error. No permission is asked and no audio is read.
pub fn audio_processes() -> Result<Vec<AudioProcess>, String> {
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
        return Err("this macOS does not list which programs use sound; \
                    macOS 14 or newer does"
            .to_string());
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
        .filter_map(|process| {
            let recording = value::<u32>(process, PROCESS_RECORDING).unwrap_or(0) != 0;
            let playing = value::<u32>(process, PROCESS_PLAYING).unwrap_or(0) != 0;
            if !recording && !playing {
                return None;
            }
            Some(AudioProcess {
                pid: value::<i32>(process, PROCESS_PID)?,
                bundle: bundle_id(process),
                recording,
                playing,
            })
        })
        .collect())
}

/// The programs that record from a microphone now (see
/// [`audio_processes`]).
pub fn recording() -> Result<Vec<Recording>, String> {
    Ok(audio_processes()?
        .into_iter()
        .filter(|p| p.recording)
        .map(|p| Recording {
            pid: p.pid,
            bundle: p.bundle,
        })
        .collect())
}

// ----------------------------------------------------------------- cameras

#[link(name = "CoreMediaIO", kind = "framework")]
extern "C" {
    fn CMIOObjectGetPropertyDataSize(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const std::ffi::c_void,
        size: *mut u32,
    ) -> i32;
    fn CMIOObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const std::ffi::c_void,
        size: u32,
        used: *mut u32,
        data: *mut std::ffi::c_void,
    ) -> i32;
}

const CMIO_DEVICES: u32 = u32::from_be_bytes(*b"dev#");
const CMIO_RUNNING_SOMEWHERE: u32 = u32::from_be_bytes(*b"gone");

/// Whether any program has a camera running now. Core Media IO says so for
/// each camera without any permission; it does not say which program.
pub fn camera_in_use() -> Result<bool, String> {
    let mut size = 0u32;
    // SAFETY: only writes the list's size in bytes into `size`.
    let status = unsafe {
        CMIOObjectGetPropertyDataSize(
            SYSTEM_OBJECT,
            &address(CMIO_DEVICES),
            0,
            std::ptr::null(),
            &mut size,
        )
    };
    if status != 0 {
        return Err(format!("the cameras could not be listed ({status})"));
    }
    let mut devices = vec![0u32; size as usize / std::mem::size_of::<u32>()];
    let mut used = 0u32;
    // SAFETY: `devices` has room for `size` bytes of object ids.
    let status = unsafe {
        CMIOObjectGetPropertyData(
            SYSTEM_OBJECT,
            &address(CMIO_DEVICES),
            0,
            std::ptr::null(),
            (devices.len() * std::mem::size_of::<u32>()) as u32,
            &mut used,
            devices.as_mut_ptr().cast(),
        )
    };
    if status != 0 {
        return Err(format!("the cameras could not be listed ({status})"));
    }
    devices.truncate(used as usize / std::mem::size_of::<u32>());
    Ok(devices.into_iter().any(|device| {
        let mut running = 0u32;
        let mut used = 0u32;
        // SAFETY: `running` is a writable u32 and Core Media IO writes at
        // most the size given.
        let status = unsafe {
            CMIOObjectGetPropertyData(
                device,
                &address(CMIO_RUNNING_SOMEWHERE),
                0,
                std::ptr::null(),
                std::mem::size_of::<u32>() as u32,
                &mut used,
                (&mut running as *mut u32).cast(),
            )
        };
        status == 0 && running != 0
    }))
}

// -------------------------------------------------------------------- load

extern "C" {
    fn mach_host_self() -> u32;
    fn host_statistics(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    fn sysctlbyname(
        name: *const std::ffi::c_char,
        old: *mut std::ffi::c_void,
        old_size: *mut usize,
        new: *mut std::ffi::c_void,
        new_size: usize,
    ) -> i32;
}

const HOST_CPU_LOAD_INFO: i32 = 3;

/// The processor's busy and total time so far, in ticks, over all cores.
/// Two readings give the share of time spent busy between them.
pub fn cpu_ticks() -> Option<(u64, u64)> {
    static HOST: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    // SAFETY: takes no arguments; the port is kept for the process's life.
    let host = *HOST.get_or_init(|| unsafe { mach_host_self() });
    // User, system, idle, nice.
    let mut ticks = [0i32; 4];
    let mut count = ticks.len() as u32;
    // SAFETY: `ticks` has room for `count` integers, which is the size of
    // HOST_CPU_LOAD_INFO.
    let status =
        unsafe { host_statistics(host, HOST_CPU_LOAD_INFO, ticks.as_mut_ptr(), &mut count) };
    if status != 0 || count < 4 {
        return None;
    }
    let ticks = ticks.map(|t| u64::from(t as u32));
    let busy = ticks[0] + ticks[1] + ticks[3];
    Some((busy, busy + ticks[2]))
}

/// A sysctl value of a fixed size.
fn sysctl<T: Copy + Default>(name: &std::ffi::CStr) -> Option<T> {
    let mut value = T::default();
    let mut size = std::mem::size_of::<T>();
    // SAFETY: `value` is a writable `T` of `size` bytes; sysctl writes at
    // most that much and reports how much it wrote.
    let status = unsafe {
        sysctlbyname(
            name.as_ptr(),
            (&mut value as *mut T).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && size == std::mem::size_of::<T>()).then_some(value)
}

/// The swap file's size and use, as `vm.swapusage` gives them.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SwapUsage {
    total: u64,
    available: u64,
    used: u64,
    page_size: u32,
    /// A `boolean_t`, which is an int.
    encrypted: u32,
}

/// The shares of memory and swap in use, each from 0 to 1. Memory in use
/// is what macOS does not count as available (`kern.memorystatus_level` is
/// the share still available, the figure behind memory pressure).
pub fn memory() -> Option<(f64, f64)> {
    let available: i32 = sysctl(c"kern.memorystatus_level")?;
    let memory = (1.0 - f64::from(available) / 100.0).clamp(0.0, 1.0);
    let swap = sysctl::<SwapUsage>(c"vm.swapusage")
        .filter(|s| s.total > 0)
        .map_or(0.0, |s| (s.used as f64 / s.total as f64).clamp(0.0, 1.0));
    Some((memory, swap))
}

// ------------------------------------------------------------- window level

/// `NSStatusWindowLevel`: above the Dock (20) and ordinary floating
/// windows (3), below menus, alerts and the screen saver.
const ABOVE_DOCK: isize = 25;

/// Puts a window above the Dock, so a pet on the screen's bottom edge stays
/// in sight and can be clicked when an auto-hiding Dock slides up over it.
/// `ns_window` is the window's `NSWindow`, as the window toolkit hands it
/// out. Call it on the main thread.
pub fn float_above_dock(ns_window: *mut std::ffi::c_void) -> Result<(), String> {
    if ns_window.is_null() {
        return Err("the window has no NSWindow".to_string());
    }
    // SAFETY: the pointer is a live NSWindow from the window toolkit, and
    // `setLevel:` takes an NSInteger and returns nothing.
    unsafe {
        let window = &*(ns_window as *const objc2::runtime::AnyObject);
        let _: () = objc2::msg_send![window, setLevel: ABOVE_DOCK];
    }
    Ok(())
}

/// Seconds since the last key press, click or pointer move anywhere in this
/// login session. Only the time is told, never what was pressed, and no
/// permission is needed.
pub fn seconds_since_input() -> f64 {
    // kCGAnyInputEventType: every kind of input.
    const ANY_INPUT: CGEventType = CGEventType(u32::MAX);
    CGEventSource::seconds_since_last_event_type(
        CGEventSourceStateID::CombinedSessionState,
        ANY_INPUT,
    )
}

/// What macOS has decided about this app and the microphone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicAccess {
    /// macOS has not asked yet. It asks the first time the microphone is
    /// opened, but only if the app was built with permission to ask.
    NotAsked,
    /// Turned off by a device policy (parental controls, management).
    Restricted,
    /// The user said no, or turned it off in System Settings.
    Denied,
    Allowed,
}

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVMediaTypeAudio: *const objc2::runtime::AnyObject;
}

/// Whether this app may use the microphone, from AVFoundation. Asking does
/// not show macOS's prompt. `None` when AVFoundation cannot say.
pub fn microphone_access() -> Option<MicAccess> {
    let class = objc2::runtime::AnyClass::get(c"AVCaptureDevice")?;
    // SAFETY: AVMediaTypeAudio is a constant NSString exported by
    // AVFoundation, and authorizationStatusForMediaType: takes such a
    // string and returns an NSInteger.
    let status: isize = unsafe {
        let media = AVMediaTypeAudio;
        if media.is_null() {
            return None;
        }
        objc2::msg_send![class, authorizationStatusForMediaType: media]
    };
    match status {
        0 => Some(MicAccess::NotAsked),
        1 => Some(MicAccess::Restricted),
        2 => Some(MicAccess::Denied),
        3 => Some(MicAccess::Allowed),
        _ => None,
    }
}
