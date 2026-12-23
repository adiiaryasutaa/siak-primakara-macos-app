use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tauri::webview::{DownloadEvent, NewWindowResponse};
use tauri::{
    AppHandle, Manager, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_opener::OpenerExt;

pub const MAIN: &str = "main";
pub const SITE: &str = "https://siak.primakara.ac.id";
const HOME: &str = "https://siak.primakara.ac.id/mahasiswa/dashboard";

/// Remembers a manual logout so auto-login does not immediately sign the user back in.
const LOGOUT_MARKER: &str = r#"
if (location.hostname === 'siak.primakara.ac.id') {
  document.addEventListener('click', (e) => {
    const a = e.target.closest && e.target.closest('a[href]');
    if (a && new URL(a.href, location.href).pathname === '/logout') {
      sessionStorage.setItem('siskaLoggedOut', '1');
    }
  }, true);
}
"#;

#[derive(Debug, PartialEq)]
pub enum Route {
    /// Load inside the app.
    Inside,
    /// Hand to macOS (default browser, mail, WhatsApp).
    Outside,
    Block,
}

pub fn route(url: &Url) -> Route {
    match url.scheme() {
        "about" | "blob" | "data" => Route::Inside,
        "https" => match url.host_str() {
            Some(h)
                if h == "primakara.ac.id"
                    || h.ends_with(".primakara.ac.id")
                    // Google sign-in from the SSO page must stay in the app, or the
                    // session ends up in the default browser.
                    || h == "accounts.google.com"
                    || h == "accounts.google.co.id"
                    || h == "accounts.youtube.com"
                    || h == "challenges.cloudflare.com" =>
            {
                Route::Inside
            }
            Some(_) => Route::Outside,
            None => Route::Block,
        },
        "http" | "mailto" | "tel" | "whatsapp" => Route::Outside,
        _ => Route::Block,
    }
}

/// A full page load of the logout route, from any window.
fn is_logout(url: &Url) -> bool {
    route(url) == Route::Inside
        && matches!(
            url.host_str(),
            Some("siak.primakara.ac.id" | "siska.primakara.ac.id")
        )
        && url.path().trim_end_matches('/') == "/logout"
}

fn open_outside<R: Runtime>(app: &AppHandle<R>, url: &Url) {
    if let Err(e) = app.opener().open_url(url.as_str(), None::<&str>) {
        eprintln!("could not open link: {e}");
    }
}

/// Navigation, popup and download rules shared by the main window and popups.
fn configure<'a, R: Runtime>(
    app: &AppHandle<R>,
    builder: WebviewWindowBuilder<'a, R, AppHandle<R>>,
) -> WebviewWindowBuilder<'a, R, AppHandle<R>> {
    let nav_app = app.clone();
    let popup_app = app.clone();
    let download_app = app.clone();
    let downloads: Arc<Mutex<HashMap<String, PathBuf>>> = Arc::default();

    builder
        .initialization_script(LOGOUT_MARKER)
        .on_navigation(move |url| {
            if is_logout(url) {
                crate::schedule::clear(&nav_app);
            }
            match route(url) {
                Route::Inside => true,
                Route::Outside => {
                    open_outside(&nav_app, url);
                    false
                }
                Route::Block => false,
            }
        })
        .on_new_window(move |url, features| match route(&url) {
            // Reusing the opener's configuration keeps the session and the POST body
            // that the LMS buttons send.
            Route::Inside => {
                static NEXT: AtomicUsize = AtomicUsize::new(1);
                let label = format!("popup-{}", NEXT.fetch_add(1, Ordering::Relaxed));
                let blank = WebviewUrl::External("about:blank".parse().expect("valid url"));
                let popup = configure(
                    &popup_app,
                    WebviewWindowBuilder::new(&popup_app, label, blank),
                )
                .window_features(features)
                .title("SISKA")
                .on_document_title_changed(|w, title| {
                    let _ = w.set_title(&title);
                })
                .build();
                match popup {
                    Ok(window) => NewWindowResponse::Create { window },
                    Err(e) => {
                        eprintln!("could not open window: {e}");
                        NewWindowResponse::Deny
                    }
                }
            }
            Route::Outside => {
                open_outside(&popup_app, &url);
                NewWindowResponse::Deny
            }
            Route::Block => NewWindowResponse::Deny,
        })
        // The webview already saves to ~/Downloads without overwriting; we only
        // reveal the file when it is done.
        .on_download(move |_, event| {
            match event {
                DownloadEvent::Requested { url, destination } => {
                    if let Ok(mut map) = downloads.lock() {
                        map.insert(url.to_string(), destination.clone());
                    }
                }
                DownloadEvent::Finished { url, success, .. } => {
                    let path = downloads.lock().ok().and_then(|mut m| m.remove(url.as_str()));
                    if let (true, Some(path)) = (success, path) {
                        let _ = download_app.opener().reveal_item_in_dir(path);
                    }
                }
                _ => {}
            }
            true
        })
}

pub fn open_main<R: Runtime>(app: &AppHandle<R>, visible: bool) -> tauri::Result<()> {
    let url = WebviewUrl::External(HOME.parse().expect("valid url"));
    let window = configure(app, WebviewWindowBuilder::new(app, MAIN, url))
        .title("SISKA")
        .inner_size(1280.0, 820.0)
        .min_inner_size(420.0, 500.0)
        .visible(visible)
        .build()?;

    // Closing hides the window so class reminders keep running.
    let hidden = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = hidden.hide();
        }
    });
    Ok(())
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[derive(Default)]
pub struct Zoom(Mutex<HashMap<String, f64>>);

fn next_zoom(current: f64, action: &str) -> f64 {
    let next = match action {
        "zoom-in" => current + 0.1,
        "zoom-out" => current - 0.1,
        _ => 1.0,
    };
    next.clamp(0.5, 3.0)
}

fn focused<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.webview_windows()
        .into_values()
        .find(|w| w.is_focused().unwrap_or(false))
        .or_else(|| app.get_webview_window(MAIN))
}

pub fn menu_action<R: Runtime>(app: &AppHandle<R>, id: &str) {
    if id == "dashboard" {
        show_main(app);
        if let Some(w) = app.get_webview_window(MAIN) {
            let _ = w.navigate(HOME.parse().expect("valid url"));
        }
        return;
    }
    let Some(w) = focused(app) else { return };
    let result = match id {
        "reload" => w.eval("location.reload()"),
        "back" => w.eval("history.back()"),
        "forward" => w.eval("history.forward()"),
        "print" => w.print(),
        "zoom-in" | "zoom-out" | "zoom-reset" => {
            let zoom = app.state::<Zoom>();
            let Ok(mut map) = zoom.0.lock() else { return };
            let level = map.entry(w.label().to_string()).or_insert(1.0);
            *level = next_zoom(*level, id);
            w.set_zoom(*level)
        }
        _ => Ok(()),
    };
    if let Err(e) = result {
        eprintln!("menu action {id} failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(u: &str) -> Route {
        route(&u.parse().unwrap())
    }

    #[test]
    fn university_hosts_stay_inside() {
        for u in [
            "https://siak.primakara.ac.id/login",
            "https://siska.primakara.ac.id/auth/callback",
            "https://sso.primakara.ac.id/sso/oauth/authorize",
            "https://lms.primakara.ac.id/",
            "https://challenges.cloudflare.com/x",
            "https://accounts.google.com/o/oauth2/auth",
            "about:blank",
        ] {
            assert_eq!(r(u), Route::Inside, "{u}");
        }
    }

    #[test]
    fn other_links_leave_the_app() {
        for u in [
            "https://chat.whatsapp.com/abc",
            "https://docs.google.com/document/d/x",
            "https://evilprimakara.ac.id/",
            "https://primakara.ac.id.evil.com/",
            "http://siak.primakara.ac.id/",
            "mailto:a@b.c",
        ] {
            assert_eq!(r(u), Route::Outside, "{u}");
        }
    }

    #[test]
    fn unknown_schemes_are_blocked() {
        assert_eq!(r("file:///etc/passwd"), Route::Block);
        assert_eq!(r("javascript:alert(1)"), Route::Block);
    }

    #[test]
    fn logout_is_recognised_only_on_the_portal() {
        let logout = |u: &str| is_logout(&u.parse().unwrap());
        assert!(logout("https://siak.primakara.ac.id/logout"));
        assert!(logout("https://siska.primakara.ac.id/logout/"));
        assert!(!logout("https://evil.com/logout"));
        assert!(!logout("https://siak.primakara.ac.id/mahasiswa/dashboard"));
    }

    #[test]
    fn zoom_is_clamped_and_resettable() {
        assert_eq!(next_zoom(3.0, "zoom-in"), 3.0);
        assert_eq!(next_zoom(0.5, "zoom-out"), 0.5);
        assert_eq!(next_zoom(1.7, "zoom-reset"), 1.0);
    }
}
