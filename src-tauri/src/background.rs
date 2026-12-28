//! Keeps Greenroom useful without a window: the tray icon, notifications and opening the window
//! again. The downloads themselves run in [`crate::transfers`].

use crate::commands::{self, AppState};
use crate::transfers::{Event, Overview};
use crate::xbox::log;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{async_runtime, App, AppHandle, Manager, RunEvent, WebviewWindowBuilder, WindowEvent, Wry};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::Notify;

/// The login item passes this to start Greenroom without a window.
pub const FLAG: &str = "--background";
const MAIN: &str = "main";
const TRAY: &str = "greenroom";
/// Partial downloads are removed before the app exits, if that doesn't take longer than this.
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);

struct Tray {
    status: MenuItem<Wry>,
    back_up: MenuItem<Wry>,
    shown: Option<Overview>,
}

#[derive(Default)]
pub struct Background {
    /// Where the open window listens for download updates.
    watcher: Mutex<Option<Channel<Event>>>,
    /// The user is looking at the window.
    focused: AtomicBool,
    /// Only one window may open at a time.
    opening: tokio::sync::Mutex<()>,
    tray: Mutex<Option<Tray>>,
    /// The tray may show something old.
    stale: Notify,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn started_hidden(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().any(|arg| arg == FLAG)
}

/// Closing the window leaves Greenroom running.
fn stays_running(app: &AppHandle) -> bool {
    app.state::<AppState>().config().background
}

/// Opens the window, or only the tray icon at login, and resumes backups.
pub fn start(app: &mut App, updated: bool) -> tauri::Result<()> {
    let handle = app.handle().clone();
    // An update restarts Greenroom with its old arguments, but then the user is waiting for it.
    let hidden = stays_running(&handle) && !updated && started_hidden(std::env::args());
    if hidden {
        log::write("started in the background");
        #[cfg(target_os = "macos")]
        app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    } else {
        open_window(&handle)?;
    }
    // On macOS the plugin would look for clicks twice a second for as long as a notification is
    // listed. There, a click activates Greenroom like opening it again does.
    #[cfg(not(target_os = "macos"))]
    {
        let opener = handle.clone();
        let _ = app.notification().on_action(move |_| show(&opener));
    }
    if cfg!(all(target_os = "linux", not(debug_assertions))) {
        commands::renew_login_item(&handle);
    }
    update_tray(&handle);
    async_runtime::spawn(refresh_tray(handle.clone()));
    async_runtime::spawn(app.state::<AppState>().transfers.clone().run());
    async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        if state.service.restore().await.is_none() {
            return;
        }
        if let Err(error) = state.transfers.start().await {
            log::write(format!("backup: could not start ({error})"));
            if hidden {
                notify(&handle, &error.to_string());
            }
        }
    });
    Ok(())
}

pub fn on_event(app: &AppHandle, event: RunEvent) {
    match event {
        RunEvent::WindowEvent { label, event, .. } => on_window_event(app, &label, &event),
        // Without a code the last window was closed. Quitting and restarting have one.
        RunEvent::ExitRequested { code: None, api, .. } if stays_running(app) => api.prevent_exit(),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } if app.get_webview_window(MAIN).is_none() => show(app),
        RunEvent::Exit => {
            let transfers = app.state::<AppState>().transfers.clone();
            // In its own task, so the timeout works even when a drive doesn't answer.
            let stopped = async_runtime::spawn(async move { transfers.shutdown().await });
            let _ = async_runtime::block_on(async { tokio::time::timeout(EXIT_TIMEOUT, stopped).await });
        }
        _ => {}
    }
}

fn on_window_event(app: &AppHandle, label: &str, event: &WindowEvent) {
    let state = app.state::<Background>();
    match event {
        WindowEvent::Focused(focused) if label == MAIN => {
            state.focused.store(*focused, Ordering::Relaxed);
            // The change in `open_window` can get lost while a second copy of Greenroom quits.
            #[cfg(target_os = "macos")]
            if *focused {
                let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
            }
        }
        WindowEvent::Destroyed => {
            if label == MAIN {
                state.focused.store(false, Ordering::Relaxed);
                *lock(&state.watcher) = None;
            }
            if app.webview_windows().is_empty() && stays_running(app) {
                log::write("window closed, still running in the background");
                #[cfg(target_os = "macos")]
                let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
        }
        _ => {}
    }
}

/// Another copy of Greenroom was started; it hands over to this one.
pub fn on_second_start(app: &AppHandle, args: Vec<String>) {
    if !started_hidden(args) {
        show(app);
    }
}

/// Brings the window to the front, opening it if needed.
pub fn show(app: &AppHandle) {
    let app = app.clone();
    // Windows can't create a window from an event handler, so this always runs as a task.
    async_runtime::spawn(async move {
        let state = app.state::<Background>();
        let _opening = state.opening.lock().await;
        if let Err(error) = open_window(&app) {
            log::write(format!("window: could not open ({error})"));
        }
    });
}

fn open_window(app: &AppHandle) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Regular)?;
    if let Some(window) = app.get_webview_window(MAIN) {
        window.unminimize()?;
        window.show()?;
        return window.set_focus();
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN);
    let config = config.ok_or(tauri::Error::WindowNotFound)?;
    let window = WebviewWindowBuilder::from_config(app, config)?.build()?;
    window.set_focus()
}

/// Starts sending updates to the window, beginning with everything known so far.
pub fn attach(app: &AppHandle, updates: Channel<Event>, snapshot: Event) {
    let _ = updates.send(snapshot);
    *lock(&app.state::<Background>().watcher) = Some(updates);
}

/// Passes on what changed: to the window, the tray and, unless the user is looking, the desktop.
pub fn report(app: &AppHandle, event: Event) {
    let state = app.state::<Background>();
    if let Event::Notice { text, .. } = &event {
        if !state.focused.load(Ordering::Relaxed) {
            notify(app, text);
        }
    }
    if let Some(updates) = lock(&state.watcher).as_ref() {
        let _ = updates.send(event);
    }
    state.stale.notify_one();
}

fn notify(app: &AppHandle, text: &str) {
    let notification = app.notification().builder().title("Greenroom").body(text);
    if let Err(error) = notification.show() {
        log::write(format!("notification failed ({error})"));
    }
}

/// Shows or removes the tray icon to match the settings.
pub fn update_tray(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let wanted = stays_running(&handle);
        let state = handle.state::<Background>();
        let mut tray = lock(&state.tray);
        if wanted && tray.is_none() {
            match build_tray(&handle) {
                Ok(built) => *tray = Some(built),
                // Opening Greenroom again brings the window back without a tray, too.
                Err(error) => log::write(format!("tray: could not create ({error})")),
            }
        } else if !wanted && tray.take().is_some() {
            handle.remove_tray_by_id(TRAY);
        }
        drop(tray);
        state.stale.notify_one();
    });
}

fn build_tray(app: &AppHandle) -> tauri::Result<Tray> {
    let item = |id, text, enabled| MenuItem::with_id(app, id, text, enabled, None::<&str>);
    let status = item("tray-status", "Greenroom", false)?;
    let back_up = item("tray-back-up", "Back up now", false)?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &PredefinedMenuItem::separator(app)?,
            &item("tray-open", "Open Greenroom", true)?,
            &item("tray-folder", "Open captures folder", true)?,
            &back_up,
            &PredefinedMenuItem::separator(app)?,
            &item("tray-quit", "Quit Greenroom", true)?,
        ],
    )?;
    let tray = TrayIconBuilder::with_id(TRAY)
        .menu(&menu)
        .tooltip("Greenroom")
        .show_menu_on_left_click(cfg!(target_os = "macos"));
    #[cfg(target_os = "macos")]
    let tray = tray.icon_templated(tauri::include_image!("icons/tray.png"));
    #[cfg(not(target_os = "macos"))]
    let tray = tray.icon(tauri::include_image!("icons/64x64.png"));
    tray.build(app)?;
    Ok(Tray {
        status,
        back_up,
        shown: None,
    })
}

/// Keeps the tray's status line up to date, at most once a second.
async fn refresh_tray(app: AppHandle) {
    loop {
        app.state::<Background>().stale.notified().await;
        // Not on the main thread, because a slow drive can hold this up.
        let overview = app.state::<AppState>().transfers.overview();
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let state = handle.state::<Background>();
            let mut tray = lock(&state.tray);
            let Some(tray) = tray
                .as_mut()
                .filter(|tray| tray.shown.as_ref() != Some(&overview))
            else {
                return;
            };
            if let Err(error) = show_overview(&handle, tray, &overview) {
                log::write(format!("tray: could not update ({error})"));
            }
            tray.shown = Some(overview);
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

fn show_overview(app: &AppHandle, tray: &Tray, overview: &Overview) -> tauri::Result<()> {
    let percent = overview.percent.map(|percent| format!("{percent}%"));
    let line = match &percent {
        Some(percent) => format!("{} ({percent})", overview.text),
        None => overview.text.clone(),
    };
    tray.status.set_text(&line)?;
    tray.back_up.set_enabled(overview.backing_up)?;
    if let Some(icon) = app.tray_by_id(TRAY) {
        icon.set_tooltip(Some(format!("Greenroom: {line}")))?;
        #[cfg(target_os = "macos")]
        icon.set_title(percent)?;
    }
    Ok(())
}

pub fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "tray-open" => show(app),
        "tray-folder" => {
            let app = app.clone();
            // A disconnected drive can take a while to answer.
            async_runtime::spawn_blocking(move || {
                if let Err(error) = commands::open_folder(&app, None) {
                    notify(&app, &error.to_string());
                }
            });
        }
        "tray-back-up" => {
            let transfers = app.state::<AppState>().transfers.clone();
            async_runtime::spawn(async move { transfers.back_up_now().await });
        }
        "tray-quit" => app.exit(0),
        _ => {}
    }
}

pub fn on_tray_event(app: &AppHandle, event: TrayIconEvent) {
    let clicked = matches!(
        event,
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
    );
    // On macOS a click opens the menu.
    if clicked && !cfg!(target_os = "macos") {
        show(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_login_item_starts_without_a_window() {
        let args = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert!(started_hidden(args(&["greenroom", FLAG])));
        assert!(!started_hidden(args(&["greenroom"])));
        assert!(!started_hidden(args(&["greenroom", "--background-color"])));
    }
}
