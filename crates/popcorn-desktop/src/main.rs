#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod client;
mod services;
mod state;
mod telemetry;
mod theme;
mod tray;
mod views;

use gpui_kit::*;
use state::{Command, TrayCommand};
use std::time::Duration;

fn open(
    cx: &mut App,
    tx: client::Sender,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<views::Desktop>)>> {
    let bounds = Bounds::centered(None, size(px(1180.), px(780.)), cx);
    gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(900.), px(620.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Popcorn".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        cx,
        move |window, cx| cx.new(|cx| views::Desktop::new(tx, window, cx)),
    )
}

fn ensure_node_running() {
    use std::net::{SocketAddr, TcpStream};
    let addr: SocketAddr = ([127, 0, 0, 1], 7410).into();
    if TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let node = dir.join(format!("popcorn-node{}", std::env::consts::EXE_SUFFIX));
    if !node.is_file() {
        return;
    }
    let mut cmd = std::process::Command::new(&node);
    cmd.current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000200);
    }
    let _ = cmd.spawn();
}

#[cfg(target_os = "windows")]
mod instance {
    use std::{
        io,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr::null_mut,
    };

    type Handle = *mut std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(attributes: Handle, owner: i32, name: *const u16) -> Handle;
        fn CreateEventW(attributes: Handle, manual: i32, initial: i32, name: *const u16) -> Handle;
        fn ReleaseMutex(mutex: Handle) -> i32;
        fn SetEvent(event: Handle) -> i32;
        fn WaitForSingleObject(handle: Handle, timeout: u32) -> u32;
        fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
        fn QueryFullProcessImageNameW(
            process: Handle,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn AllowSetForegroundWindow(process_id: u32) -> i32;
        fn EnumWindows(
            callback: unsafe extern "system" fn(Handle, isize) -> i32,
            data: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(window: Handle, id: *mut u32) -> u32;
    }

    // Include hidden tray windows. Never grant foreground rights to every
    // process on the desktop when the primary cannot be identified.
    fn allow_foreground() {
        use std::os::windows::ffi::OsStrExt;
        unsafe extern "system" fn visit(window: Handle, data: isize) -> i32 {
            const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
            // SAFETY: EnumWindows invokes us synchronously while exe is alive.
            // The process handle stays open through the image check and grant.
            unsafe {
                let exe = &*(data as *const std::path::PathBuf);
                let mut pid = 0;
                if GetWindowThreadProcessId(window, &mut pid) == 0 || pid == std::process::id() {
                    return 1;
                }
                let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if raw.is_null() {
                    return 1;
                }
                let process = OwnedHandle::from_raw_handle(raw);
                let mut path = [0u16; 32768];
                let mut len = path.len() as u32;
                if QueryFullProcessImageNameW(
                    process.as_raw_handle(),
                    0,
                    path.as_mut_ptr(),
                    &mut len,
                ) != 0
                    && exe
                        .as_os_str()
                        .encode_wide()
                        .eq(path.iter().take(len as usize).copied())
                {
                    AllowSetForegroundWindow(pid);
                    return 0;
                }
                1
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            // SAFETY: the callback only borrows exe for this call.
            unsafe {
                EnumWindows(visit, std::ptr::from_ref(&exe) as isize);
            }
        }
    }

    pub struct Guard {
        mutex: OwnedHandle,
        event: OwnedHandle,
        // Mutex ownership belongs to the UI thread.
        _thread: std::marker::PhantomData<std::rc::Rc<()>>,
    }

    impl Guard {
        pub fn acquire() -> io::Result<Option<Self>> {
            let mutex_name: Vec<_> = "Local\\PopcornDesktopSingleInstance\0"
                .encode_utf16()
                .collect();
            let event_name: Vec<_> = "Local\\PopcornDesktopShowWindow\0".encode_utf16().collect();
            // SAFETY: both names are terminated. Successful Create calls transfer
            // one non-null handle each, including when opening an existing object.
            unsafe {
                let event = CreateEventW(null_mut(), 0, 0, event_name.as_ptr());
                if event.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let event = OwnedHandle::from_raw_handle(event);
                let mutex = CreateMutexW(null_mut(), 0, mutex_name.as_ptr());
                if mutex.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let mutex = OwnedHandle::from_raw_handle(mutex);
                // Elect an owner even if another launch still holds a reference
                // to the previous instance's mutex after shutdown or a crash.
                match WaitForSingleObject(mutex.as_raw_handle(), 0) {
                    0 | 0x80 => Ok(Some(Self {
                        mutex,
                        event,
                        _thread: Default::default(),
                    })),
                    258 => {
                        // Foreground permission is best effort; always request a wake.
                        allow_foreground();
                        if SetEvent(event.as_raw_handle()) == 0 {
                            return Err(io::Error::last_os_error());
                        }
                        Ok(None)
                    }
                    _ => Err(io::Error::last_os_error()),
                }
            }
        }

        pub fn wake_requested(&self) -> bool {
            // SAFETY: the guard keeps the auto-reset event open throughout the wait.
            unsafe { WaitForSingleObject(self.event.as_raw_handle(), 0) == 0 }
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: only the acquiring thread can own and drop this guard.
            unsafe {
                ReleaseMutex(self.mutex.as_raw_handle());
            }
        }
    }
}

fn write_crash(dir: &std::path::Path, line: u32, column: u32, source: &str) -> std::io::Result<()> {
    use std::{fs, io::Write};
    fs::create_dir_all(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || services::is_link(&meta) {
        return Ok(());
    }
    // Publish only the latest crash. Never open the old log for writing,
    // even if it has been replaced with a hard link.
    let tmp = dir.join(format!(".desktop-crash-{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.write(true).create_new(true).open(&tmp)?;
    let result = writeln!(
        file,
        "{} {} {:.128}:{line}:{column}",
        chrono::Utc::now().to_rfc3339(),
        services::VERSION,
        source
    );
    drop(file);
    result
        .and_then(|()| fs::rename(&tmp, dir.join("desktop-crash.log")))
        .inspect_err(|_| {
            let _ = fs::remove_file(tmp);
        })
}

fn install_panic_hook() {
    let dir = services::data_dir();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(dir) = &dir {
            let (line, column, source) = info.location().map_or((0, 0, "?"), |loc| {
                (
                    loc.line(),
                    loc.column(),
                    loc.file().rsplit(['/', '\\']).next().unwrap_or("?"),
                )
            });
            let _ = write_crash(dir, line, column, source);
        }
        previous(info);
    }));
}

#[cfg(windows)]
fn set_shell_identity() {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
    }
    let id: Vec<_> = "PetalNet.Popcorn\0".encode_utf16().collect();
    // SAFETY: the UTF-16 string is terminated and live for this synchronous call.
    unsafe { SetCurrentProcessExplicitAppUserModelID(id.as_ptr()) };
}

fn main() {
    #[cfg(windows)]
    set_shell_identity();
    install_panic_hook();
    #[cfg(target_os = "windows")]
    let instance = match instance::Guard::acquire() {
        Ok(Some(guard)) => guard,
        Ok(None) => return,
        Err(e) => {
            eprintln!("Desktop instance initialization failed: {e}");
            std::process::exit(1);
        }
    };
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .try_init();
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    ensure_node_running();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.text_system()
                .add_fonts(vec![
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/PublicSans.ttf")),
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/PublicSans-SemiBold.ttf")),
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/PublicSans-Bold.ttf")),
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/JetBrainsMono.ttf")),
                    std::borrow::Cow::Borrowed(include_bytes!(
                        "../assets/JetBrainsMono-SemiBold.ttf"
                    )),
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/JetBrainsMono-Bold.ttf")),
                ])
                .expect("Bundled fonts");

            let tray = tray::install()
                .map_err(|e| eprintln!("Tray unavailable: {e}"))
                .ok();
            cx.set_quit_mode(if tray.is_some() {
                QuitMode::Explicit
            } else {
                QuitMode::LastWindowClosed
            });
            let (tx, rx) = client::start();
            let _ = tx.send(Command::CheckUpdate { silent: true });
            let first = open(cx, tx.clone());
            cx.spawn(async move |cx| {
                let _tray = tray;
                let mut current = first.await.ok();
                let mut update = services::UpdateState::Checking;
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(80))
                        .await;
                    #[cfg(target_os = "windows")]
                    let wake = instance.wake_requested().then_some(TrayCommand::Open);
                    #[cfg(not(target_os = "windows"))]
                    let wake = None;
                    for cmd in wake.into_iter().chain(std::iter::from_fn(tray::next)) {
                        match cmd {
                            TrayCommand::Quit => {
                                cx.update(|cx| cx.quit());
                                return;
                            }
                            TrayCommand::Open => {
                                let visible = cx.update(|cx| {
                                    cx.activate(true);
                                    current.as_ref().is_some_and(|(handle, _)| {
                                        handle.update(cx, |_, w, _| w.activate_window()).is_ok()
                                    })
                                });
                                if !visible {
                                    current = cx.update(|cx| open(cx, tx.clone())).await.ok();
                                    if let Some((_, view)) = &current {
                                        cx.update(|cx| {
                                            view.update(cx, |v, cx| {
                                                v.restore_update(update.clone(), cx)
                                            })
                                        });
                                    }
                                    let _ = tx.send(Command::Refresh);
                                }
                            }
                            _ => {
                                let _ = tx.send(Command::Control(cmd));
                            }
                        }
                    }
                    for event in rx.try_iter() {
                        if let client::Event::UpdateState(state) = &event {
                            update = state.clone();
                        }
                        if let Some((_, view)) = &current {
                            cx.update(|cx| view.update(cx, |v, cx| v.receive(event, cx)));
                        }
                    }
                    cx.update(|cx| {
                        if cx.windows().is_empty() {
                            current = None
                        }
                    });
                }
            })
            .detach();
        });
}

#[cfg(test)]
mod crash_tests {
    use super::write_crash;
    #[test]
    fn crash_log_replaces_links_without_writing_through_them() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("popcorn-crash-test-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let log = dir.join("desktop-crash.log");
        let other = dir.join("other");
        std::fs::write(&other, "untouched")?;
        std::fs::hard_link(&other, &log)?;
        write_crash(&dir, 1, 2, "main.rs")?;
        write_crash(&dir, 3, 4, "main.rs")?;
        assert_eq!(std::fs::read_to_string(other)?, "untouched");
        let entry = std::fs::read_to_string(log)?;
        assert_eq!(entry.lines().count(), 1);
        assert!(entry.ends_with("main.rs:3:4\n"));
        std::fs::remove_dir_all(dir)
    }
}
