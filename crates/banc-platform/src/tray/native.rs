use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::run_return::EventLoopExtRunReturn;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};

use super::{Tray, TrayError, TrayStatus};

enum UserEvent {
    Status(TrayStatus),
    Menu(MenuEvent),
    /// A click on the icon itself, on Windows.
    #[cfg(windows)]
    Open,
    Quit,
}

pub(super) fn run<S, F>(
    tray: Tray,
    interval: Duration,
    status: S,
    mut open: impl FnMut() + 'static,
) -> Result<(), TrayError>
where
    S: FnMut() -> F + Send + 'static,
    F: Future<Output = TrayStatus>,
{
    let failed = |e: &dyn std::fmt::Display| TrayError::Failed(e.to_string());
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        // An icon in the menu bar, none in the Dock.
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }

    let proxy = event_loop.create_proxy();
    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let _ = menu_proxy.send_event(UserEvent::Menu(event));
    })));
    #[cfg(windows)]
    open_on_click(proxy.clone());
    watch(proxy, interval, status);

    let pixels = if cfg!(target_os = "macos") {
        tray.mask_rgba
    } else {
        tray.icon_rgba
    };
    let icon = Icon::from_rgba(pixels, tray.icon_size, tray.icon_size).map_err(|e| failed(&e))?;
    let line = MenuItem::new("…", false, None);
    let open_item = MenuItem::new(&tray.open_label, true, None);
    let quit_item = MenuItem::new(&tray.quit_label, true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &line,
        &PredefinedMenuItem::separator(),
        &open_item,
        &quit_item,
    ])
    .map_err(|e| failed(&e))?;

    let mut icon_slot = None;
    let mut setup = Some((icon, menu));
    let mut error = None;
    event_loop.run_return(|event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            // macOS wants the icon created once the loop runs.
            Event::NewEvents(StartCause::Init) => {
                if let Some((icon, menu)) = setup.take() {
                    let builder = TrayIconBuilder::new();
                    #[cfg(target_os = "macos")]
                    let builder = builder.with_icon_templated(icon);
                    #[cfg(not(target_os = "macos"))]
                    let builder = builder.with_icon(icon).with_menu_on_left_click(false);
                    match builder
                        .with_menu(Box::new(menu))
                        .with_tooltip("Banc")
                        .build()
                    {
                        Ok(created) => {
                            #[cfg(windows)]
                            crate::notify::set_window(created.window_handle());
                            icon_slot = Some(created);
                        }
                        Err(e) => {
                            error = Some(failed(&e));
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                }
            }
            Event::UserEvent(UserEvent::Status(status)) => {
                if let Some((open, quit)) = status.labels {
                    open_item.set_text(open);
                    quit_item.set_text(quit);
                }
                line.set_text(&status.line);
                line.set_enabled(status.notice.is_some());
                if let Some(icon) = &icon_slot {
                    let _ = icon.set_tooltip(Some(format!("Banc: {}", status.line)));
                    // Windows has no text next to its icons: ignored there.
                    icon.set_title(Some(status.notice.unwrap_or_default()));
                }
            }
            Event::UserEvent(UserEvent::Menu(event)) => {
                if event.id == open_item.id() || event.id == line.id() {
                    open();
                } else if event.id == quit_item.id() {
                    *control_flow = ControlFlow::Exit;
                }
            }
            #[cfg(windows)]
            Event::UserEvent(UserEvent::Open) => open(),
            Event::UserEvent(UserEvent::Quit) => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    });
    #[cfg(windows)]
    crate::notify::set_window(std::ptr::null_mut());
    drop(icon_slot);
    error.map_or(Ok(()), Err)
}

/// Windows opens a program with a left click on its icon, and shows its menu
/// with a right click. On macOS any click shows the menu.
#[cfg(windows)]
fn open_on_click(proxy: EventLoopProxy<UserEvent>) {
    use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let _ = proxy.send_event(UserEvent::Open);
        }
    }));
}

/// Background thread: the status every `interval`, and the OS's request to
/// stop.
fn watch<S, F>(proxy: EventLoopProxy<UserEvent>, interval: Duration, mut status: S)
where
    S: FnMut() -> F + Send + 'static,
    F: Future<Output = TrayStatus>,
{
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = super::tick(&mut ticker) => {
                        let status = status().await;
                        if proxy.send_event(UserEvent::Status(status)).is_err() {
                            return;
                        }
                    }
                    _ = crate::signal::shutdown() => {
                        let _ = proxy.send_event(UserEvent::Quit);
                        return;
                    }
                }
            }
        });
    });
}
