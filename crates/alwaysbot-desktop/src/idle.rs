//! Whether the user is away from the keyboard and mouse, so the pet keeps
//! its big stunts for a desktop nobody is using. The desktop says so in
//! its own way: on Wayland the compositor sends idle notices
//! (ext-idle-notify), on X11 the screen saver extension counts the time
//! since the last input, and on a Mac the window server and on Windows the
//! system do the same.
//! None hands over a single key or pointer
//! position: only "idle" or "active". Where neither is there, nothing is
//! known and the pet carries on as it always did.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// No key or pointer input for this long counts as idle.
pub const IDLE_AFTER: Duration = Duration::from_secs(30);

const UNKNOWN: u8 = 0;
const ACTIVE: u8 = 1;
const IDLE: u8 = 2;

/// What the desktop last said, shared with the thread that listens to it.
#[derive(Debug, Clone, Default)]
pub struct Watch(Arc<AtomicU8>);

impl Watch {
    /// Starts listening to the desktop on a thread of its own.
    pub fn start(on_wayland: bool) -> Self {
        let watch = Self::default();
        let shared = watch.clone();
        let started = std::thread::Builder::new()
            .name("idle".into())
            .spawn(move || listen(on_wayland, &shared));
        if started.is_err() {
            eprintln!("Pet mode: could not watch for an idle desktop.");
        }
        watch
    }

    /// `Some(true)` when the user has been away for [`IDLE_AFTER`],
    /// `Some(false)` while they use the computer, `None` when the desktop
    /// does not say.
    pub fn idle(&self) -> Option<bool> {
        match self.0.load(Ordering::Relaxed) {
            ACTIVE => Some(false),
            IDLE => Some(true),
            _ => None,
        }
    }

    fn set(&self, idle: bool) {
        self.0
            .store(if idle { IDLE } else { ACTIVE }, Ordering::Relaxed);
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn forget(&self) {
        self.0.store(UNKNOWN, Ordering::Relaxed);
    }
}

#[cfg(target_os = "linux")]
fn listen(on_wayland: bool, watch: &Watch) {
    let found = if on_wayland {
        wayland::listen(watch)
    } else {
        x11::listen(watch)
    };
    if let Err(why) = found {
        eprintln!("Pet mode: no idle notices from this desktop ({why}); stunts as usual.");
    }
    watch.forget();
}

/// On a Mac the window server tells how long ago the last input came.
#[cfg(target_os = "macos")]
fn listen(_on_wayland: bool, watch: &Watch) {
    loop {
        let away = alwaysbot_layer::macos::seconds_since_input();
        watch.set(away >= IDLE_AFTER.as_secs_f64());
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Windows tells how long ago the last input came, like a Mac.
#[cfg(windows)]
fn listen(_on_wayland: bool, watch: &Watch) {
    loop {
        let away = alwaysbot_layer::windows::seconds_since_input();
        watch.set(away >= IDLE_AFTER.as_secs_f64());
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn listen(_on_wayland: bool, _watch: &Watch) {}

#[cfg(target_os = "linux")]
mod wayland {
    use super::{Watch, IDLE_AFTER};
    use wayland_client::globals::{registry_queue_init, GlobalListContents};
    use wayland_client::protocol::{wl_registry, wl_seat};
    use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
    use wayland_protocols::ext::idle_notify::v1::client::{
        ext_idle_notification_v1::{self, ExtIdleNotificationV1},
        ext_idle_notifier_v1::ExtIdleNotifierV1,
    };

    struct Listener {
        watch: Watch,
    }

    /// Listens until the connection to the compositor ends. Errors when
    /// the compositor has no idle notices.
    pub fn listen(watch: &Watch) -> Result<(), String> {
        let connection = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let (globals, mut queue) =
            registry_queue_init::<Listener>(&connection).map_err(|e| e.to_string())?;
        let handle = queue.handle();
        let seat: wl_seat::WlSeat = globals
            .bind(&handle, 1..=1, ())
            .map_err(|e| e.to_string())?;
        let notifier: ExtIdleNotifierV1 = globals
            .bind(&handle, 1..=2, ())
            .map_err(|e| e.to_string())?;
        let timeout = IDLE_AFTER.as_millis() as u32;
        // Version 2 counts only input, so an app that keeps the screen on
        // (a video player, say) does not hide that the user is away; the
        // pet hears about playing media on its own.
        let _notice = if notifier.version() >= 2 {
            notifier.get_input_idle_notification(timeout, &seat, &handle, ())
        } else {
            notifier.get_idle_notification(timeout, &seat, &handle, ())
        };
        let mut listener = Listener {
            watch: watch.clone(),
        };
        // In use until the compositor says otherwise.
        watch.set(false);
        loop {
            if let Err(why) = queue.blocking_dispatch(&mut listener) {
                return Err(why.to_string());
            }
        }
    }

    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Listener {
        fn event(
            _: &mut Self,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<wl_seat::WlSeat, ()> for Listener {
        fn event(
            _: &mut Self,
            _: &wl_seat::WlSeat,
            _: wl_seat::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ExtIdleNotifierV1, ()> for Listener {
        fn event(
            _: &mut Self,
            _: &ExtIdleNotifierV1,
            _: <ExtIdleNotifierV1 as Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ExtIdleNotificationV1, ()> for Listener {
        fn event(
            listener: &mut Self,
            _: &ExtIdleNotificationV1,
            event: ext_idle_notification_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                ext_idle_notification_v1::Event::Idled => listener.watch.set(true),
                ext_idle_notification_v1::Event::Resumed => listener.watch.set(false),
                _ => {}
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use super::{Watch, IDLE_AFTER};
    use std::time::Duration;
    use x11rb::connection::Connection;
    use x11rb::protocol::screensaver::ConnectionExt;

    const LOOK_EVERY: Duration = Duration::from_secs(2);

    /// Asks the X server every few seconds how long it has been since the
    /// last input. Errors when there is no X server or no screen saver
    /// extension.
    pub fn listen(watch: &Watch) -> Result<(), String> {
        let (connection, number) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let root = connection.setup().roots[number].root;
        connection
            .screensaver_query_version(1, 1)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        loop {
            let info = connection
                .screensaver_query_info(root)
                .map_err(|e| e.to_string())?
                .reply()
                .map_err(|e| e.to_string())?;
            let away = Duration::from_millis(u64::from(info.ms_since_user_input));
            watch.set(away >= IDLE_AFTER);
            std::thread::sleep(LOOK_EVERY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_knows_nothing_until_the_desktop_says() {
        let watch = Watch::default();
        assert_eq!(watch.idle(), None);
        watch.set(false);
        assert_eq!(watch.idle(), Some(false));
        watch.set(true);
        assert_eq!(watch.idle(), Some(true));
        watch.forget();
        assert_eq!(watch.idle(), None);
    }
}
