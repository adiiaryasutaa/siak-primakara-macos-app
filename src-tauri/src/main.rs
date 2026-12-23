#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod login;
mod presence;
mod schedule;
mod window;

use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, RunEvent, Runtime};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_window_state::StateFlags;

/// Passed by the login item, so starting with macOS does not open a window.
const HIDDEN_ARG: &str = "--hidden";

struct LaunchAtLogin<R: Runtime>(CheckMenuItem<R>);

fn toggle_launch_at_login<R: Runtime>(app: &AppHandle<R>) {
    let autostart = app.autolaunch();
    let result = match autostart.is_enabled() {
        Ok(true) => autostart.disable(),
        Ok(false) => autostart.enable(),
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        eprintln!("launch at login: {e}");
    }
    sync_launch_at_login(app);
}

/// Shows what macOS actually has, not what was clicked.
fn sync_launch_at_login<R: Runtime>(app: &AppHandle<R>) {
    let enabled = app.autolaunch().is_enabled().unwrap_or(false);
    let _ = app.state::<LaunchAtLogin<R>>().0.set_checked(enabled);
}

fn build_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let item = |id: &str, label: &str, key: &str| {
        MenuItem::with_id(app, id, label, true, Some(key))
    };
    let launch = CheckMenuItem::with_id(
        app,
        "launch-at-login",
        "Launch at Login",
        true,
        false,
        None::<&str>,
    )?;
    app.manage(LaunchAtLogin(launch.clone()));
    let app_menu = Submenu::with_items(
        app,
        "SISKA",
        true,
        &[
            &PredefinedMenuItem::about(app, None, None)?,
            &item("settings", "Settings…", "CmdOrCtrl+,")?,
            &launch,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let view = Submenu::with_items(
        app,
        "View",
        true,
        &[
            &item("dashboard", "Dashboard", "CmdOrCtrl+Shift+H")?,
            &item("reload", "Reload", "CmdOrCtrl+R")?,
            &item("back", "Back", "CmdOrCtrl+[")?,
            &item("forward", "Forward", "CmdOrCtrl+]")?,
            &PredefinedMenuItem::separator(app)?,
            &item("zoom-in", "Zoom In", "CmdOrCtrl+=")?,
            &item("zoom-out", "Zoom Out", "CmdOrCtrl+-")?,
            &item("zoom-reset", "Actual Size", "CmdOrCtrl+0")?,
            &PredefinedMenuItem::separator(app)?,
            &item("print", "Print…", "CmdOrCtrl+P")?,
        ],
    )?;
    let windows = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    Menu::with_items(app, &[&app_menu, &edit, &view, &windows])
}

fn on_menu<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    match event.id().as_ref() {
        "settings" => login::open_settings(app),
        "launch-at-login" => toggle_launch_at_login(app),
        "open" => window::show_main(app),
        "refresh" => schedule::request_refresh(app),
        "quit" => app.exit(0),
        id => window::menu_action(app, id),
    }
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_window_state::Builder::new()
                // Visibility is excluded so a window hidden on close reappears on next launch.
                .with_state_flags(StateFlags::all() & !StateFlags::VISIBLE)
                .with_denylist(&["settings"])
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![HIDDEN_ARG]),
        ))
        .plugin(tauri_plugin_notification::init())
        .manage(window::Zoom::default())
        .manage(schedule::Refresh::default())
        .manage(schedule::Today::default())
        .invoke_handler(tauri::generate_handler![
            login::saved_email,
            login::save_credentials,
            login::delete_credentials,
            presence::discord_app_id,
            presence::save_discord_app_id
        ])
        .menu(build_menu)
        .on_menu_event(on_menu)
        .setup(|app| {
            let handle = app.handle();
            let hidden = std::env::args().any(|a| a == HIDDEN_ARG);
            window::open_main(handle, !hidden)?;
            sync_launch_at_login(handle);
            login::watch(handle.clone());
            schedule::start(handle)?;
            presence::start(handle.clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to start SISKA");

    app.run(|app, event| {
        if let RunEvent::Reopen { .. } = event {
            if app.get_webview_window(window::MAIN).is_some() {
                window::show_main(app);
            }
        }
    });
}
