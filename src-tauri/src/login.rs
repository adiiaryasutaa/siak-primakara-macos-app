use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::window::MAIN;

const SERVICE: &str = "local.siska.desktop";
const ACCOUNT: &str = "siska-login";
const SETTINGS: &str = "settings";

#[derive(Serialize, Deserialize)]
struct Credentials {
    email: String,
    password: String,
}

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| e.to_string())
}

fn load() -> Result<Option<Credentials>, String> {
    match entry()?.get_password() {
        Ok(json) => serde_json::from_str(&json)
            .map(Some)
            .map_err(|_| "saved login is unreadable".to_string()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) fn only_settings<R: Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
    if window.label() == SETTINGS {
        Ok(())
    } else {
        Err("not allowed".into())
    }
}

#[tauri::command]
pub async fn saved_email<R: Runtime>(window: WebviewWindow<R>) -> Result<Option<String>, String> {
    only_settings(&window)?;
    Ok(load()?.map(|c| c.email))
}

#[tauri::command]
pub async fn save_credentials<R: Runtime>(
    window: WebviewWindow<R>,
    email: String,
    password: String,
) -> Result<(), String> {
    only_settings(&window)?;
    if email.trim().is_empty() || password.is_empty() {
        return Err("Email and password are required.".into());
    }
    let creds = Credentials {
        email: email.trim().to_string(),
        password,
    };
    let json = serde_json::to_string(&creds).map_err(|e| e.to_string())?;
    entry()?.set_password(&json).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_credentials<R: Runtime>(window: WebviewWindow<R>) -> Result<(), String> {
    only_settings(&window)?;
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn open_settings<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(SETTINGS) {
        let _ = w.set_focus();
        return;
    }
    let url = WebviewUrl::App("settings.html".into());
    if let Err(e) = WebviewWindowBuilder::new(app, SETTINGS, url)
        .title("Settings")
        .inner_size(420.0, 500.0)
        .resizable(false)
        .build()
    {
        eprintln!("could not open settings: {e}");
    }
}

fn is_login_page(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("siak.primakara.ac.id")
        && url.path().trim_end_matches('/') == "/login"
}

fn is_signed_in(url: &Url) -> bool {
    url.host_str() == Some("siak.primakara.ac.id") && url.path().starts_with("/mahasiswa")
}

/// Allows one auto-login attempt per expired session.
#[derive(Default)]
struct Attempts {
    polls_on_login: u8,
    used: bool,
}

impl Attempts {
    /// Returns true when the login form should be submitted now.
    fn observe(&mut self, url: &Url) -> bool {
        if is_signed_in(url) {
            *self = Self::default();
        }
        if !is_login_page(url) {
            self.polls_on_login = 0;
            return false;
        }
        // Two polls in a row, so the page has had time to replace the previous one.
        self.polls_on_login = self.polls_on_login.saturating_add(1);
        if self.used || self.polls_on_login < 2 {
            return false;
        }
        self.used = true;
        true
    }
}

fn fill_script(creds: &Credentials) -> String {
    // A JSON string literal is also a valid JavaScript string literal.
    let email = serde_json::Value::from(creds.email.as_str()).to_string();
    let password = serde_json::Value::from(creds.password.as_str()).to_string();
    format!(
        r#"(() => {{
  if (location.origin !== 'https://siak.primakara.ac.id') return;
  if (sessionStorage.getItem('siskaLoggedOut')) return;
  let tries = 0;
  const run = () => {{
    if (location.pathname !== '/login') return;
    const email = document.getElementById('email');
    const password = document.getElementById('signin-password');
    const button = document.querySelector('form button[type=submit]');
    if (!email || !password || !button) {{ if (++tries < 40) setTimeout(run, 250); return; }}
    if (email.value || password.value) return;
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    for (const [el, value] of [[email, {email}], [password, {password}]]) {{
      set.call(el, value);
      el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    }}
    setTimeout(() => button.click(), 100);
  }};
  run();
}})();"#
    )
}

/// Inertia changes pages without a page load, so the URL is polled.
pub fn watch<R: Runtime>(app: AppHandle<R>) {
    thread::spawn(move || {
        let mut attempts = Attempts::default();
        let mut was_signed_in = false;
        let mut login_polls: u8 = 0;
        let mut saw_login = false;
        loop {
            thread::sleep(Duration::from_secs(1));
            let Some(window) = app.get_webview_window(MAIN) else {
                continue;
            };
            let Ok(url) = window.url() else { continue };

            let signed_in = is_signed_in(&url);
            if signed_in && !was_signed_in {
                // A manual login ends the "logged out on purpose" state.
                let _ = window.eval("sessionStorage.removeItem('siskaLoggedOut')");
                // Whoever just signed in may be a different account, so the old
                // schedule must not survive a failed refresh.
                if saw_login {
                    crate::schedule::clear(&app);
                    saw_login = false;
                }
                crate::schedule::request_refresh(&app);
            }
            was_signed_in = signed_in;

            // Session expiry and logout both end on /login; only a logout the
            // user clicked should forget today's schedule.
            login_polls = if is_login_page(&url) {
                login_polls.saturating_add(1)
            } else {
                0
            };
            saw_login |= login_polls > 0;
            if login_polls == 2 {
                let handle = app.clone();
                let _ = window.eval_with_callback(
                    "sessionStorage.getItem('siskaLoggedOut')",
                    move |value| {
                        if value == "\"1\"" {
                            crate::schedule::clear(&handle);
                        }
                    },
                );
            }

            if attempts.observe(&url) {
                match load() {
                    Ok(Some(creds)) => {
                        if window.eval(fill_script(&creds)).is_err() {
                            eprintln!("auto-login could not run");
                        }
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("could not read Keychain: {e}"),
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        s.parse().unwrap()
    }

    #[test]
    fn submits_once_after_two_polls() {
        let login = u("https://siak.primakara.ac.id/login");
        let mut a = Attempts::default();
        assert!(!a.observe(&login));
        assert!(a.observe(&login));
        assert!(!a.observe(&login), "wrong password must not loop");
    }

    #[test]
    fn signing_in_allows_a_new_attempt() {
        let login = u("https://siak.primakara.ac.id/login");
        let mut a = Attempts::default();
        a.observe(&login);
        a.observe(&login);
        a.observe(&u("https://siak.primakara.ac.id/mahasiswa/dashboard"));
        a.observe(&login);
        assert!(a.observe(&login));
    }

    #[test]
    fn never_fills_other_hosts() {
        let mut a = Attempts::default();
        for url in ["https://sso.primakara.ac.id/login", "https://evil.com/login"] {
            assert!(!a.observe(&u(url)));
            assert!(!a.observe(&u(url)));
        }
    }

    #[test]
    fn credentials_cannot_break_out_of_the_script() {
        let script = fill_script(&Credentials {
            email: "a@b.c".into(),
            password: "\"]];alert(1)//\n".into(),
        });
        assert!(script.contains(r#"[password, "\"]];alert(1)//\n"]"#));
    }
}
