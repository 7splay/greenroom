//! Tauri commands: thin wrappers around [`XboxService`].

use crate::background;
use crate::config::{Config, BACKUP_FOLDER_FILE, CONFIG_FILE};
use crate::downloads::{self, Preferences};
use crate::keymap::{KeymapData, KEYMAP_FILE};
use crate::stream;
use crate::transfers::{Event, Live, Selection, Transfers};
use crate::xbox::captures::{Capture, CaptureChunk, CaptureKind, PageCursor};
use crate::xbox::consoles::Console;
use crate::xbox::games::{Achievement, Game, TitleDetail};
use crate::xbox::profile::Profile;
use crate::xbox::remote::{CommandSent, InstallEvent, InstalledApp, OperationStatus};
use crate::xbox::service::{Account, XboxService};
use crate::xbox::{log, xal, Error, Result};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::oneshot;

const LOGIN_LABEL: &str = "login";

pub struct AppState {
    pub service: Arc<XboxService>,
    pub transfers: Arc<Transfers<Live>>,
    config: Arc<Mutex<Config>>,
    pub keymap: Mutex<KeymapData>,
    login: Mutex<Option<oneshot::Sender<Result<String>>>>,
}

impl AppState {
    /// `downloads` is the system Downloads folder; `report` hears about every download update.
    pub fn new(
        service: XboxService,
        downloads: Option<PathBuf>,
        report: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        let config = Arc::new(Mutex::new(Config::load(service.store())));
        let keymap = KeymapData::load(service.store());
        let service = Arc::new(service);
        let live = Live {
            service: service.clone(),
            config: config.clone(),
            downloads,
        };
        Self {
            service,
            transfers: Transfers::new(live, report),
            config,
            keymap: Mutex::new(keymap),
            login: Mutex::new(None),
        }
    }

    pub fn config(&self) -> Config {
        self.config.lock().map(|c| c.clone()).unwrap_or_default()
    }

    fn save_backup_folder(&self, folder: Option<String>) -> Result<()> {
        let mut slot = self.config.lock().unwrap_or_else(|e| e.into_inner());
        self.service.store().save(BACKUP_FOLDER_FILE, &folder)?;
        slot.backup_directory = folder;
        Ok(())
    }

    /// Changes settings in place, so nothing else that changes at the same time is lost.
    pub fn update_config(&self, change: impl FnOnce(&mut Config)) -> Result<()> {
        let mut slot = self.config.lock().unwrap_or_else(|e| e.into_inner());
        let mut config = slot.clone();
        change(&mut config);
        self.service.store().save(CONFIG_FILE, &config)?;
        *slot = config;
        Ok(())
    }

    pub fn keymap(&self) -> KeymapData {
        self.keymap.lock().map(|k| k.clone()).unwrap_or_default()
    }

    pub fn save_keymap(&self, keymap: KeymapData) -> Result<KeymapData> {
        let clean = keymap.sanitize();
        self.service.store().save(KEYMAP_FILE, &clean)?;
        if let Ok(mut slot) = self.keymap.lock() {
            *slot = clean.clone();
        }
        Ok(clean)
    }
}

/// Hands the login outcome to the waiting `sign_in` call (first one wins).
pub fn deliver_login(app: &AppHandle, outcome: Result<String>) {
    let sender = app
        .state::<AppState>()
        .login
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if let Some(sender) = sender {
        let _ = sender.send(outcome);
    }
}

fn is_redirect(url: &url::Url) -> bool {
    url.scheme().eq_ignore_ascii_case(xal::REDIRECT_SCHEME)
}

/// Opens the Microsoft login page in its own window (with no Tauri capabilities) and waits for
/// the `ms-xal-…://auth` redirect, which is intercepted before the webview tries to load it.
/// Shares the app's persistent webview store so Remote Play reuses the Microsoft session; signing
/// out clears webview browsing data.
#[tauri::command]
pub async fn sign_in(app: AppHandle, state: State<'_, AppState>) -> Result<Account> {
    log::write("sign-in started");
    if let Some(existing) = app.get_webview_window(LOGIN_LABEL) {
        let _ = existing.set_focus();
        return Err(Error::msg("A sign-in window is already open."));
    }
    let url = state.service.begin_sign_in().await?;
    let (sender, receiver) = oneshot::channel();
    *state
        .login
        .lock()
        .map_err(|_| Error::msg("Sign-in state is unavailable."))? = Some(sender);

    let handle = app.clone();
    let window = WebviewWindowBuilder::new(&app, LOGIN_LABEL, WebviewUrl::External(url.clone()))
        .title("Sign in with Microsoft")
        .inner_size(480.0, 720.0)
        .on_navigation(move |target| {
            if is_redirect(target) {
                deliver_login(&handle, Ok(target.to_string()));
                return false;
            }
            true
        })
        .build()
        .map_err(|e| Error::Message(format!("Could not open the sign-in window: {e}")))?;
    log::write(format!(
        "login window opened host={}",
        url.host_str().unwrap_or("-")
    ));
    let closer = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            deliver_login(&closer, Err(Error::Canceled));
        }
    });

    let outcome = receiver.await.unwrap_or(Err(Error::Canceled));
    if let Some(window) = app.get_webview_window(LOGIN_LABEL) {
        let _ = window.destroy();
    }
    match outcome {
        Ok(redirect) => {
            let account = state.service.complete_sign_in(&redirect).await?;
            log::write("sign-in complete");
            if let Err(error) = state.transfers.start().await {
                log::write(format!("backup: could not start ({error})"));
            }
            Ok(account)
        }
        Err(error) => {
            log::write("sign-in canceled (window closed)");
            state.service.cancel_sign_in().await;
            Err(error)
        }
    }
}

#[tauri::command]
pub async fn restore(state: State<'_, AppState>) -> Result<Option<Account>> {
    Ok(state.service.restore().await)
}

#[tauri::command]
pub async fn account(state: State<'_, AppState>) -> Result<Option<Account>> {
    Ok(state.service.account().await)
}

#[tauri::command]
pub async fn sign_out(app: AppHandle, state: State<'_, AppState>) -> Result<()> {
    // Stop first, so no download complains about the missing account.
    state.transfers.stop();
    let signed_out = state.service.sign_out().await;
    // Something may have started them again in between.
    state.transfers.stop();
    for (label, window) in app.webview_windows() {
        if label.starts_with("stream-") {
            let _ = window.close();
        }
    }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.clear_all_browsing_data();
    }
    signed_out
}

/// One page of clips or screenshots; pass the returned `next` to load more.
#[tauri::command]
pub async fn capture_page(
    state: State<'_, AppState>,
    kind: CaptureKind,
    cursor: Option<PageCursor>,
) -> Result<CaptureChunk> {
    // The UI refreshes both kinds together, so one of them is enough to look at the files.
    let refreshing = cursor.is_none() && kind == CaptureKind::Clip;
    let page = state
        .service
        .capture_page(kind, &cursor.unwrap_or_default())
        .await?;
    let (transfers, items) = (state.transfers.clone(), page.items.clone());
    // The page doesn't wait for this, because the drive may be slow.
    tauri::async_runtime::spawn(async move {
        transfers.observe(&items).await;
        if refreshing {
            transfers.refresh_files_if_idle().await;
        }
    });
    Ok(page)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteFailure {
    pub id: String,
    pub message: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteOutcome {
    pub deleted: Vec<String>,
    pub failed: Vec<DeleteFailure>,
}

/// Deletes captures one by one. The UI only calls this after the user confirmed.
#[tauri::command]
pub async fn delete_captures(state: State<'_, AppState>, captures: Vec<Capture>) -> Result<DeleteOutcome> {
    if captures.len() > 200 {
        return Err(Error::msg("Delete at most 200 captures at a time."));
    }
    let mut outcome = DeleteOutcome {
        deleted: Vec::new(),
        failed: Vec::new(),
    };
    for capture in captures {
        match state.service.delete_capture(&capture).await {
            Ok(()) => outcome.deleted.push(capture.id),
            Err(error @ (Error::SignInRequired(_) | Error::Canceled)) => return Err(error),
            Err(error) => outcome.failed.push(DeleteFailure {
                id: capture.id,
                message: error.to_string(),
            }),
        }
    }
    log::write(format!(
        "delete captures: deleted={} failed={}",
        outcome.deleted.len(),
        outcome.failed.len()
    ));
    state.transfers.forget(&outcome.deleted).await;
    Ok(outcome)
}

#[tauri::command]
pub async fn profile(state: State<'_, AppState>) -> Result<Profile> {
    state.service.profile().await
}

/// UI events for the debug log (image failures, navigation). Redacted like every other line.
#[tauri::command]
pub fn log_ui(line: String) {
    log::write(format!("ui: {}", line.chars().take(400).collect::<String>()));
}

/// Capture with a valid media link (refetched when the old one expired).
#[tauri::command]
pub async fn fresh_capture(state: State<'_, AppState>, capture: Capture) -> Result<Capture> {
    state.service.fresh_capture(&capture).await
}

/// Streams downloads and backup status to the window, starting with everything known so far.
#[tauri::command]
pub async fn watch_downloads(
    app: AppHandle,
    state: State<'_, AppState>,
    updates: Channel<Event>,
) -> Result<()> {
    let started = state.transfers.start().await;
    state
        .transfers
        .watch(|snapshot| background::attach(&app, updates, snapshot));
    state.transfers.refresh_files().await;
    started
}

/// Queues captures for download. Progress and results arrive through `watch_downloads`.
#[tauri::command]
pub async fn save_captures(state: State<'_, AppState>, captures: Vec<Capture>) -> Result<()> {
    state.transfers.save(captures).await
}

/// Queues every capture that matches a selection, including pages the UI hasn't loaded.
#[tauri::command]
pub async fn save_matching(state: State<'_, AppState>, selection: Selection) -> Result<usize> {
    state.transfers.save_matching(selection).await
}

#[tauri::command]
pub async fn retry_download(state: State<'_, AppState>, id: String) -> Result<()> {
    state.transfers.retry(&id).await;
    Ok(())
}

/// Cancels one download, or all of them without an id.
#[tauri::command]
pub async fn cancel_downloads(state: State<'_, AppState>, id: Option<String>) -> Result<()> {
    state.transfers.cancel(id).await;
    Ok(())
}

/// Clears finished downloads from the list. Files stay.
#[tauri::command]
pub async fn clear_downloads(state: State<'_, AppState>) -> Result<()> {
    state.transfers.clear().await;
    Ok(())
}

#[tauri::command]
pub async fn configure_backup(state: State<'_, AppState>, preferences: Preferences) -> Result<()> {
    state.transfers.configure(preferences).await
}

#[tauri::command]
pub async fn back_up_now(state: State<'_, AppState>) -> Result<()> {
    state.transfers.back_up_now().await;
    Ok(())
}

#[tauri::command]
pub async fn copy_screenshot(app: AppHandle, state: State<'_, AppState>, capture: Capture) -> Result<()> {
    if capture.kind != CaptureKind::Screenshot {
        return Err(Error::msg("Select a screenshot to copy."));
    }
    let session = state.service.capture_session().await?;
    let fresh = state.service.fresh_capture(&capture).await?;
    let image = downloads::screenshot(state.service.http().client(), &fresh).await?;
    state
        .service
        .in_capture_session(session, || {
            app.clipboard().write_image(&image).map_err(|_| {
                log::write("capture: clipboard write failed");
                Error::msg("Couldn't copy the screenshot.")
            })
        })
        .await
}

/// Shows a downloaded file in Finder or the Linux file manager.
#[tauri::command]
pub async fn reveal_path(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<()> {
    if !Path::new(&path).exists() {
        state.transfers.refresh_files().await;
        return Err(Error::msg(
            "The file isn't there any more. It may have been moved or deleted.",
        ));
    }
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|_| Error::msg("Could not open the folder."))
}

/// Opens the backup or download folder. Without a choice, the one that fills up by itself.
#[tauri::command]
pub async fn open_captures_folder(app: AppHandle, backup: Option<bool>) -> Result<()> {
    open_folder(&app, backup)
}

pub fn open_folder(app: &AppHandle, backup: Option<bool>) -> Result<()> {
    let state = app.state::<AppState>();
    let backup = backup.unwrap_or_else(|| state.transfers.overview().backing_up);
    let folder = state.config().capture_dir(backup, app.path().download_dir().ok());
    // Nothing may have been saved yet.
    if !downloads::folder_available(&folder) || std::fs::create_dir_all(&folder).is_err() {
        return Err(Error::msg(
            "The folder isn't available. Reconnect its drive or choose another folder in Settings.",
        ));
    }
    app.opener()
        .open_path(folder.to_string_lossy(), None::<&str>)
        .map_err(|_| Error::msg("Could not open the folder."))
}

#[tauri::command]
pub async fn list_games(state: State<'_, AppState>) -> Result<Vec<Game>> {
    state.service.games().await
}

fn parse_game_pass_tier(tier: &str) -> Result<crate::xbox::gamepass::GamePassTier> {
    crate::xbox::gamepass::GamePassTier::parse(tier)
        .ok_or_else(|| Error::msg("Unknown Game Pass tier. Use essential, premium, or ultimate."))
}

/// Product ids for one Game Pass tier (fast SIGLS count; no product art yet).
#[tauri::command]
pub async fn game_pass_ids(state: State<'_, AppState>, tier: String) -> Result<Vec<String>> {
    let market = state.config().store_market();
    state
        .service
        .game_pass_ids(parse_game_pass_tier(&tier)?, market)
        .await
}

#[tauri::command]
pub async fn game_pass_dates(
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<crate::xbox::gamepass::GamePassIndex> {
    let market = state.config().store_market();
    state.service.game_pass_dates(&ids, market).await
}

/// Hydrate a page of Game Pass product ids into library rows.
#[tauri::command]
pub async fn game_pass_products(state: State<'_, AppState>, ids: Vec<String>) -> Result<Vec<Game>> {
    let market = state.config().store_market();
    state.service.game_pass_products(&ids, market).await
}

/// Microsoft Store search: returns installable games (product id) for any title name.
#[tauri::command]
pub async fn search_store(state: State<'_, AppState>, query: String) -> Result<Vec<Game>> {
    let market = state.config().store_market();
    state.service.search_store(&query, market).await
}

/// Opens a product's Microsoft / Xbox Store page in the default browser for the configured market.
#[tauri::command]
pub fn open_store_page(app: AppHandle, state: State<'_, AppState>, product_id: String) -> Result<()> {
    let market = state.config().store_market();
    let url = crate::xbox::gamepass::store_page_url(&product_id, market)
        .ok_or_else(|| Error::msg("This game has no Microsoft Store page."))?;
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|_| Error::msg("Could not open the Microsoft Store page."))
}

/// Minutes played per title id; titles without stats are missing from the map.
#[tauri::command]
pub async fn playtime(
    state: State<'_, AppState>,
    title_ids: Vec<String>,
) -> Result<std::collections::HashMap<String, i64>> {
    state.service.minutes_played(&title_ids).await
}

#[tauri::command]
pub async fn title_detail(state: State<'_, AppState>, title_id: String) -> Result<Option<TitleDetail>> {
    state.service.title_detail(&title_id).await
}

#[tauri::command]
pub async fn achievements(state: State<'_, AppState>, title_id: String) -> Result<Vec<Achievement>> {
    state.service.achievements(&title_id).await
}

#[tauri::command]
pub async fn list_consoles(state: State<'_, AppState>) -> Result<Vec<Console>> {
    state.service.consoles().await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub version: String,
    pub download_directory: String,
    pub custom_download_directory: bool,
    pub backup_directory: Option<String>,
    pub data_directory: String,
    pub store_market: String,
    pub background: bool,
    pub autostart: bool,
}

fn settings_of(app: &AppHandle, state: &AppState) -> Settings {
    let config = state.config();
    Settings {
        version: app.package_info().version.to_string(),
        download_directory: config
            .download_dir(app.path().download_dir().ok())
            .to_string_lossy()
            .into_owned(),
        custom_download_directory: config.download_directory.is_some(),
        backup_directory: config.backup_directory.clone(),
        data_directory: state.service.store().dir().to_string_lossy().into_owned(),
        store_market: config.store_market().to_string(),
        background: config.background,
        autostart: app.autolaunch().is_enabled().unwrap_or_default(),
    }
}

#[tauri::command]
pub fn settings(app: AppHandle, state: State<'_, AppState>) -> Settings {
    settings_of(&app, &state)
}

/// Opens a folder picker; returns the new settings, or None when canceled.
#[tauri::command]
pub async fn choose_download_directory(
    backup: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<Settings>> {
    let backup = backup.unwrap_or_default();
    let (tx, rx) = oneshot::channel();
    let mut dialog = app.dialog().file().set_title(if backup {
        "Capture backup folder"
    } else {
        "Download folder"
    });
    if let Ok(current) = app.path().download_dir() {
        dialog = dialog.set_directory(state.config().capture_dir(backup, Some(current)));
    }
    dialog.pick_folder(move |folder| {
        let _ = tx.send(folder);
    });
    let Some(folder) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let path = folder
        .into_path()
        .map_err(|_| Error::msg("That folder can't be used."))?;
    let selected = Some(path.to_string_lossy().into_owned());
    if backup {
        state.save_backup_folder(selected)?;
    } else {
        state.update_config(|config| config.download_directory = selected)?;
    }
    state.transfers.folder_changed();
    log::write("settings: download folder changed");
    Ok(Some(settings_of(&app, &state)))
}

#[tauri::command]
pub async fn reset_download_directory(
    backup: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Settings> {
    if backup.unwrap_or_default() {
        state.save_backup_folder(None)?;
    } else {
        state.update_config(|config| config.download_directory = None)?;
    }
    state.transfers.folder_changed();
    log::write("settings: download folder reset");
    Ok(settings_of(&app, &state))
}

#[tauri::command]
pub fn set_store_market(app: AppHandle, state: State<'_, AppState>, market: String) -> Result<Settings> {
    let valid = crate::xbox::gamepass::valid_market(&market)
        .ok_or_else(|| Error::msg("Unsupported Store region."))?;
    state.update_config(|config| config.store_market = Some(valid.to_string()))?;
    log::write(format!("settings: store market set to {valid}"));
    Ok(settings_of(&app, &state))
}

fn change_login_item(app: &AppHandle, enabled: bool) -> Result<()> {
    let login_item = app.autolaunch();
    let changed = if enabled {
        login_item.enable()
    } else {
        login_item.disable()
    };
    changed.map_err(|error| {
        log::write(format!("settings: login item failed ({error})"));
        Error::msg("Couldn't change whether Greenroom starts at login.")
    })
}

/// Points an existing login item at the running file, which has a new name after an AppImage update.
pub fn renew_login_item(app: &AppHandle) {
    let login_item = app.autolaunch();
    if login_item.is_enabled().unwrap_or_default() {
        if let Err(error) = login_item.enable() {
            log::write(format!("login item: could not renew ({error})"));
        }
    }
}

/// Keeps Greenroom running with a tray icon when its window is closed.
#[tauri::command]
pub async fn set_background(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> Result<Settings> {
    // Starting at login only makes sense together with this.
    if !enabled && app.autolaunch().is_enabled().unwrap_or_default() {
        change_login_item(&app, false)?;
    }
    state.update_config(|config| config.background = enabled)?;
    background::update_tray(&app);
    log::write(format!("settings: background {enabled}"));
    Ok(settings_of(&app, &state))
}

#[tauri::command]
pub async fn set_autostart(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> Result<Settings> {
    change_login_item(&app, enabled)?;
    log::write(format!("settings: start at login {enabled}"));
    Ok(settings_of(&app, &state))
}

/// Quits even when Greenroom would keep running without its window.
#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub fn reveal_log(app: AppHandle) -> Result<()> {
    let file = log::file().ok_or_else(|| Error::msg("No log yet."))?;
    let target = if file.exists() {
        file
    } else {
        log::dir()
            .map(PathBuf::from)
            .ok_or_else(|| Error::msg("No log yet."))?
    };
    app.opener()
        .reveal_item_in_dir(&target)
        .map_err(|_| Error::msg("Could not open the folder."))
}

/// Copies the redacted log so it can be pasted into a bug report.
#[tauri::command]
pub fn copy_redacted_log(app: AppHandle) -> Result<usize> {
    let text = log::redacted_contents();
    if text.is_empty() {
        return Err(Error::msg("The log is empty."));
    }
    app.clipboard()
        .write_text(text.clone())
        .map_err(|_| Error::msg("Could not copy the log."))?;
    Ok(text.lines().count())
}

#[tauri::command]
pub async fn remote_command(
    state: State<'_, AppState>,
    device_id: String,
    action: String,
) -> Result<CommandSent> {
    state.service.remote_command(&device_id, &action).await
}

#[tauri::command]
pub async fn remote_status(
    state: State<'_, AppState>,
    device_id: String,
    op_id: String,
) -> Result<OperationStatus> {
    state.service.op_status(&device_id, &op_id).await
}

#[tauri::command]
pub async fn installed_apps(state: State<'_, AppState>, device_id: String) -> Result<Vec<InstalledApp>> {
    state.service.installed_apps(&device_id).await
}

#[tauri::command]
pub async fn install_events(state: State<'_, AppState>, device_id: String) -> Result<Vec<InstallEvent>> {
    state.service.install_events(&device_id).await
}

#[tauri::command]
pub async fn launch_app(
    state: State<'_, AppState>,
    device_id: String,
    product_id: String,
) -> Result<CommandSent> {
    state.service.launch_app(&device_id, &product_id).await
}

#[tauri::command]
pub async fn uninstall_app(
    state: State<'_, AppState>,
    device_id: String,
    instance_id: String,
) -> Result<CommandSent> {
    state.service.uninstall_app(&device_id, &instance_id).await
}

#[tauri::command]
pub async fn install_app(
    state: State<'_, AppState>,
    device_id: String,
    product_id: String,
) -> Result<CommandSent> {
    state.service.install_app(&device_id, &product_id).await
}

#[tauri::command]
pub fn get_keymap(state: State<'_, AppState>) -> KeymapData {
    state.keymap()
}

#[tauri::command]
pub fn save_keymap(app: AppHandle, state: State<'_, AppState>, keymap: KeymapData) -> Result<KeymapData> {
    let saved = state.save_keymap(keymap)?;
    stream::update_open_windows_keymap(&app, &saved.bindings);
    Ok(saved)
}

#[tauri::command]
pub fn open_stream_window(
    app: AppHandle,
    state: State<'_, AppState>,
    console_id: String,
    name: String,
) -> Result<()> {
    stream::open_or_focus(&app, &state, &console_id, &name)
}
