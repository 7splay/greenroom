pub mod commands;
pub mod config;
pub mod downloads;
pub mod keymap;
pub mod stream;
pub mod webkit_cache;
pub mod xbox;

use commands::AppState;
use std::borrow::Cow;
use tauri::Manager;
use xbox::{log, service::XboxService, storage::Store, xal};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        // Fallback: if a platform loads the redirect instead of reporting the navigation,
        // answer it locally and hand the URL to the waiting sign-in.
        .register_uri_scheme_protocol(xal::REDIRECT_SCHEME, |ctx, request| {
            commands::deliver_login(ctx.app_handle(), Ok(request.uri().to_string()));
            tauri::http::Response::builder()
                .header("Content-Type", "text/html; charset=utf-8")
                .body(Cow::Borrowed(
                    &b"<p>Signed in. You can close this window.</p>"[..],
                ))
                .expect("static response")
        })
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            log::init(dir.clone());
            let version = app.package_info().version.to_string();
            log::start_run(&version);
            let store = Store::new(dir);
            let cache_dir = app.path().app_cache_dir().ok();
            let extra: Vec<&std::path::Path> = cache_dir.iter().map(std::path::PathBuf::as_path).collect();
            webkit_cache::clear_on_upgrade(&store, &version, &extra);
            app.manage(AppState::new(XboxService::new(store)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::sign_in,
            commands::restore,
            commands::account,
            commands::sign_out,
            commands::profile,
            commands::log_ui,
            commands::capture_page,
            commands::delete_captures,
            commands::fresh_capture,
            commands::download_capture,
            commands::capture_archive,
            commands::cancel_capture,
            commands::copy_screenshot,
            commands::reveal_path,
            commands::list_games,
            commands::game_pass_ids,
            commands::game_pass_products,
            commands::game_pass_dates,
            commands::search_store,
            commands::open_store_page,
            commands::playtime,
            commands::title_detail,
            commands::achievements,
            commands::list_consoles,
            commands::open_stream_window,
            commands::get_keymap,
            commands::save_keymap,
            commands::remote_command,
            commands::remote_status,
            commands::installed_apps,
            commands::install_events,
            commands::launch_app,
            commands::uninstall_app,
            commands::install_app,
            commands::settings,
            commands::choose_download_directory,
            commands::reset_download_directory,
            commands::set_store_market,
            commands::reveal_log,
            commands::copy_redacted_log,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Greenroom");
}
