//! Tauri commands: thin wrappers around [`XboxService`].

use crate::config::{Config, BACKUP_FOLDER_FILE, CONFIG_FILE};
use crate::downloads;
use crate::keymap::{KeymapData, KEYMAP_FILE};
use crate::stream;
use crate::xbox::captures::{Capture, CaptureChunk, CaptureKind, PageCursor};
use crate::xbox::consoles::Console;
use crate::xbox::games::{Achievement, Game, TitleDetail};
use crate::xbox::profile::Profile;
use crate::xbox::remote::{CommandSent, InstallEvent, InstalledApp, OperationStatus};
use crate::xbox::service::{Account, XboxService};
use crate::xbox::{log, xal, Error, Result};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::oneshot;

const LOGIN_LABEL: &str = "login";

struct Registration {
    transfer_id: String,
    owner: Arc<()>,
    cancel: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
struct TransferState {
    active: std::collections::HashMap<String, Registration>,
}

impl TransferState {
    fn register(&mut self, id: &str, transfer_id: String) -> Result<(Arc<()>, oneshot::Receiver<()>)> {
        if self.active.contains_key(id) {
            return Err(Error::msg("Already downloading this capture."));
        }
        let owner = Arc::new(());
        let (tx, rx) = oneshot::channel();
        self.active.insert(
            id.to_owned(),
            Registration {
                transfer_id,
                owner: owner.clone(),
                cancel: Some(tx),
            },
        );
        Ok((owner, rx))
    }

    fn cancel(&mut self, id: &str, transfer_id: &str) {
        if let Some(tx) = self
            .active
            .get_mut(id)
            .filter(|entry| entry.transfer_id == transfer_id)
            .and_then(|entry| entry.cancel.take())
        {
            let _ = tx.send(());
        }
    }

    fn finish(&mut self, id: &str, owner: &Arc<()>) -> bool {
        if !self
            .active
            .get(id)
            .is_some_and(|entry| Arc::ptr_eq(&entry.owner, owner))
        {
            return false;
        }
        self.active.remove(id).is_some_and(|entry| entry.cancel.is_some())
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::*;
    #[test]
    fn old_completion_cannot_remove_replacement_or_commit_after_cancel() {
        let mut state = TransferState::default();
        let (old, mut rx) = state.register("clip", "old".into()).unwrap();
        assert!(state.register("clip", "duplicate".into()).is_err());
        state.active.clear();
        assert!(matches!(rx.try_recv(), Err(oneshot::error::TryRecvError::Closed)));
        let (new, mut rx) = state.register("clip", "new".into()).unwrap();
        assert!(!state.finish("clip", &old));
        state.cancel("clip", "old");
        assert!(matches!(rx.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
        state.cancel("clip", "new");
        assert!(rx.try_recv().is_ok());
        assert!(!state.finish("clip", &new));
        let (last, _rx) = state.register("clip", "last".into()).unwrap();
        assert!(state.finish("clip", &last));
    }
}

type Transfers = tokio::sync::Mutex<TransferState>;
pub struct AppState {
    transfers: Transfers,
    pub service: Arc<XboxService>,
    pub config: Mutex<Config>,
    pub keymap: Mutex<KeymapData>,
    login: Mutex<Option<oneshot::Sender<Result<String>>>>,
}

impl AppState {
    pub fn new(service: XboxService) -> Self {
        let config = Config::load(service.store());
        let keymap = KeymapData::load(service.store());
        Self {
            service: Arc::new(service),
            transfers: Transfers::default(),
            config: Mutex::new(config),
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

    pub fn save_config(&self, mut config: Config) -> Result<()> {
        let mut slot = self.config.lock().unwrap_or_else(|e| e.into_inner());
        config.backup_directory.clone_from(&slot.backup_directory);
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
    let signed_out = {
        let mut transfers = state.transfers.lock().await;
        transfers.active.clear();
        state.service.sign_out().await
    };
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
    state
        .service
        .capture_page(kind, &cursor.unwrap_or_default())
        .await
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

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Downloaded {
    pub path: String,
    pub capture: Capture,
}

async fn archive_name(state: &AppState) -> Result<String> {
    let account = state.service.account().await.ok_or(Error::Canceled)?;
    if account.xuid.is_empty() || !account.xuid.bytes().all(|c| c.is_ascii_digit()) {
        return Err(Error::Canceled);
    }
    Ok(format!("captures-{}.json", account.xuid))
}

#[tauri::command]
pub async fn capture_archive(
    state: State<'_, AppState>,
    preferences: Option<downloads::Preferences>,
) -> Result<downloads::Archive> {
    let name = archive_name(&state).await?;
    let _guard = state.transfers.lock().await;
    let store = state.service.store();
    let mut archive = downloads::Archive::read(store, &name)?;
    archive.retain_saved();
    if let Some(prefs) = preferences {
        archive.preferences = Some(prefs);
        store.save(&name, &archive)?;
    }
    Ok(archive)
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

#[tauri::command]
pub async fn cancel_capture(state: State<'_, AppState>, id: String, transfer_id: String) -> Result<()> {
    state.transfers.lock().await.cancel(&id, &transfer_id);
    Ok(())
}

#[tauri::command]
pub async fn download_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    capture: Capture,
    automatic: Option<bool>,
    transfer_id: String,
    progress: tauri::ipc::Channel<(u64, Option<u64>)>,
) -> Result<Downloaded> {
    let id = capture.id.clone();
    let (owner, rx) = state.transfers.lock().await.register(&id, transfer_id)?;
    let automatic = automatic.unwrap_or_default();
    let store = state.service.store();
    let fallback = app.path().download_dir().ok();
    enum Save {
        Existing(PathBuf),
        Pending(downloads::PendingFile, bool),
    }
    let transfer = async {
        let session = state.service.capture_session().await?;
        let name = archive_name(&state).await?;
        let archive = {
            let _guard = state.transfers.lock().await;
            match downloads::Archive::read(store, &name) {
                Ok(archive) => Some(archive),
                Err(error) if automatic => return Err(error),
                Err(_) => {
                    log::write("manual download: archive unavailable, preserving original file");
                    None
                }
            }
        };
        let saved = archive.as_ref().and_then(|a| a.saved(&id)).cloned();
        if !automatic {
            if let Some(path) = saved {
                return Ok((Save::Existing(path), capture, name, session));
            }
        }
        let fresh = state.service.fresh_capture(&capture).await?;
        let mut config = state.config();
        if automatic {
            archive.as_ref().ok_or(Error::Canceled)?.check_backup(&fresh)?;
            if let Some(path) = saved {
                return Ok((Save::Existing(path), fresh, name, session));
            }
            if let Some(folder) = store
                .load::<Option<String>>(BACKUP_FOLDER_FILE)
                .map_err(|_| Error::msg("Choose a backup folder again before resuming backups."))?
            {
                config.backup_directory = folder;
            }
        }
        let dir = config.capture_dir(automatic, fallback.clone());
        let pending = downloads::download(
            state.service.http().client(),
            &fresh,
            &dir,
            archive.as_ref().and_then(|a| a.preferences.as_ref()),
            &progress,
        )
        .await?;
        Ok((Save::Pending(pending, archive.is_some()), fresh, name, session))
    };
    let result = tokio::select! {biased; _=rx=>Err(Error::Canceled),result=transfer=>result};
    let mut transfers = state.transfers.lock().await;
    if !transfers.finish(&id, &owner) {
        return Err(Error::Canceled);
    }
    let (save, fresh, name, session) = result?;
    // Serialize publication with account changes, folder changes and archive updates.
    let path = state
        .service
        .in_capture_session(session, || {
            let (pending, record) = match save {
                Save::Existing(path) => return Ok(path),
                Save::Pending(pending, record) => (pending, record),
            };
            let config = state.config.lock().unwrap_or_else(|e| e.into_inner());
            if automatic && config.capture_dir(true, fallback) != pending.root {
                return Err(Error::Canceled);
            }
            let mut archive = record
                .then(|| downloads::Archive::read(store, &name))
                .transpose()?;
            if automatic {
                archive.as_ref().ok_or(Error::Canceled)?.check_backup(&fresh)?;
            }
            pending.publish(|path| {
                if let Some(archive) = archive.as_mut() {
                    archive.record(id, path.to_owned())?;
                    store.save(&name, archive)?;
                }
                Ok(())
            })
        })
        .await?;
    Ok(Downloaded {
        path: path.to_string_lossy().into_owned(),
        capture: fresh,
    })
}

/// Shows a downloaded file in Finder or the Linux file manager.
#[tauri::command]
pub fn reveal_path(app: AppHandle, path: String) -> Result<()> {
    app.opener()
        .reveal_item_in_dir(&path)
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
    let mut config = state.config();
    let selected = Some(path.to_string_lossy().into_owned());
    if backup {
        state.save_backup_folder(selected)?;
    } else {
        config.download_directory = selected;
        state.save_config(config)?;
    }
    log::write("settings: download folder changed");
    Ok(Some(settings_of(&app, &state)))
}

#[tauri::command]
pub fn reset_download_directory(
    backup: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Settings> {
    let mut config = state.config();
    if backup.unwrap_or_default() {
        state.save_backup_folder(None)?;
    } else {
        config.download_directory = None;
        state.save_config(config)?;
    }
    log::write("settings: download folder reset");
    Ok(settings_of(&app, &state))
}

#[tauri::command]
pub fn set_store_market(app: AppHandle, state: State<'_, AppState>, market: String) -> Result<Settings> {
    let valid = crate::xbox::gamepass::valid_market(&market)
        .ok_or_else(|| Error::msg("Unsupported Store region."))?;
    let mut config = state.config();
    config.store_market = Some(valid.to_string());
    state.save_config(config)?;
    log::write(format!("settings: store market set to {valid}"));
    Ok(settings_of(&app, &state))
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
