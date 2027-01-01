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

fn main() {
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .try_init();
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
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
                    while let Some(cmd) = tray::next() {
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
