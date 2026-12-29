pub mod background;
pub mod commands;
pub mod config;
pub mod downloads;
pub mod drag_out;
pub mod drives;
pub mod keymap;
pub mod pictures;
pub mod queue;
pub mod saved;
pub mod stream;
pub mod transfers;
pub mod webkit_cache;
pub mod xbox;

use background::Background;
use commands::AppState;
use std::borrow::Cow;
use tauri::Manager;
use xbox::{log, service::XboxService, storage::Store, xal};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default().manage(Background::default());
    // Has to be the first plugin. Development builds may run next to the installed app.
    if !cfg!(debug_assertions) {
        builder = builder.plugin(
            tauri_plugin_single_instance::Builder::new()
                // A D-Bus name can't have a part that starts with a digit, like the app's identifier does.
                .dbus_id("io.github._7splay.Greenroom")
                .callback(|app, args, _| background::on_second_start(app, args))
                .build(),
        );
    }
    builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .on_menu_event(background::on_menu_event)
        .on_tray_icon_event(background::on_tray_event)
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
        .register_asynchronous_uri_scheme_protocol(saved::SCHEME, saved::answer)
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            log::init(dir.clone());
            let version = app.package_info().version.to_string();
            log::start_run(&version);
            let store = Store::new(dir);
            let cache_dir = app.path().app_cache_dir().ok();
            let extra: Vec<&std::path::Path> = cache_dir.iter().map(std::path::PathBuf::as_path).collect();
            let updated = webkit_cache::clear_on_upgrade(&store, &version, &extra);
            // Not every Linux system says where downloads go.
            let path = app.path();
            let downloads = path
                .download_dir()
                .or_else(|_| path.home_dir().map(|home| home.join("Downloads")))?;
            let handle = app.handle().clone();
            app.manage(AppState::new(XboxService::new(store), downloads, move |event| {
                background::report(&handle, event)
            }));
            background::start(app, updated)?;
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
            commands::watch_downloads,
            commands::save_captures,
            commands::save_matching,
            commands::retry_download,
            commands::cancel_downloads,
            commands::dismiss_failed,
            commands::configure_backup,
            commands::back_up_now,
            commands::copy_screenshot,
            commands::reveal_path,
            commands::open_capture,
            commands::drag_captures,
            commands::open_captures_folder,
            commands::list_games,
            commands::game_pass_ids,
            commands::game_pass_products,
            commands::game_pass_dates,
            commands::game_pass_news,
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
            commands::set_background,
            commands::set_autostart,
            commands::quit,
            commands::reveal_log,
            commands::copy_redacted_log,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting Greenroom")
        .run(background::on_event);
}
