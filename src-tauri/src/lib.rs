#[doc(hidden)]
pub mod bridge;
mod commands;
mod db;
mod focus;
mod hooks;
mod island;
mod providers;
mod secrets;
mod shortcut;
mod state;
mod tray;
mod updater;
mod watcher;
mod window;

use std::sync::{Arc, Mutex};
use tauri::{Manager, WindowEvent};

use db::Db;
use state::AppState;

/// Handles `--hook <provider>` invocations from Claude Code or Codex. Returns
/// true when this process was such a call and should exit.
pub fn handle_hook_invocation() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|a| a == "--hook") {
        return false;
    }
    hooks::run_hook(&args);
    true
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build());

    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ));
        // The updater exists only in release builds made with an update
        // signing key (CI sets ACC_UPDATER and supplies the plugin's config).
        // Registering it without that config would fail at launch.
        if updater::ENABLED {
            builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
        }
    }

    builder
        .invoke_handler(tauri::generate_handler![
            commands::read_provider_state,
            commands::save_settings,
            commands::load_settings,
            commands::apply_window_layout,
            commands::hide_panel,
            commands::show_panel,
            commands::set_shortcut,
            commands::set_retention,
            commands::clear_local_data,
            commands::notify,
            commands::open_path,
            commands::open_terminal,
            commands::stop_local_session,
            commands::has_credential,
            commands::store_credential,
            commands::delete_credential,
            commands::set_autostart,
            focus::focus_agent,
            hooks::hook_status,
            hooks::install_hooks,
            hooks::uninstall_hooks,
            island::set_island_mode,
            island::island_pointer,
            island::close_island,
            commands::detect_sources,
            commands::set_data_folders,
            bridge::bridge_status,
            bridge::install_browser_extension,
            bridge::bridge_respond,
            bridge::bridge_forget,
            updater::check_update,
            updater::install_update,
        ])
        .setup(|app| {
            let handle = app.handle().clone();

            let data_dir = app.path().app_data_dir()?;
            let db = Db::open(&data_dir)?;
            let state = Arc::new(AppState::new(db));

            // Honor the stored retention window at boot, so a user who asked
            // for 7 days does not find 90 waiting after an upgrade.
            let _ = state.db.prune(state.retention_days(), providers::now_ms());

            app.manage(state.clone());
            app.manage(shortcut::BoundShortcut(Mutex::new(None)));

            let island_state = Arc::new(island::IslandState::new());
            app.manage(island_state.clone());

            // ChatGPT, Claude and Gemini in the browser report in through
            // the companion extension, over 127.0.0.1 only.
            let browser_bridge = Arc::new(bridge::Bridge::new());
            app.manage(browser_bridge.clone());
            bridge::start(handle.clone(), browser_bridge);

            // Agents installed inside WSL on Windows are found by themselves.
            let wsl_handle = handle.clone();
            providers::wsl::start(move || {
                let _ = tauri::Emitter::emit(&wsl_handle, "provider://changed", ());
            });
            island::start_hover_watch(handle.clone(), island_state);

            tray::build(&handle)?;
            watcher::start(handle.clone());

            // A default binding exists from first launch; the webview replaces
            // it with the user's own once preferences load.
            let _ = shortcut::rebind(&handle, "CommandOrControl+Shift+Space");

            // No dock icon on macOS: this is a menu-bar utility, and a bouncing
            // dock icon would contradict "invisible until summoned".
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            Ok(())
        })
        .on_window_event(|window, event| match event {
            // Click-away dismissal. The window is never destroyed — the app
            // keeps running in the tray, which is the whole point.
            // Only the panel dismisses itself on click-away: the island stays
            // put whatever has focus.
            WindowEvent::Focused(false) if window.label() == window::PANEL => {
                let _ = window::hide(window.app_handle());
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = window::hide(window.app_handle());
            }
            _ => {}
        })
        .run(tauri::generate_context!())
        .expect("error while running AI Control Center");
}
