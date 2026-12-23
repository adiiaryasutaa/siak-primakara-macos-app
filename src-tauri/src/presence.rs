//! Discord Rich Presence. Off until a Discord Application ID is saved in Settings.
//! Other people can see this text, so it never includes grades, bills, names or rooms.

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use discord_rich_presence::activity::{Activity, Timestamps};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use tauri::{AppHandle, Manager, Runtime, Url, WebviewWindow};

use crate::schedule::{self, Ongoing};
use crate::window::MAIN;

const TICK: Duration = Duration::from_secs(15);

fn id_file<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("discord-app-id"))
}

fn load_id<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    let id = std::fs::read_to_string(id_file(app).ok()?).ok()?;
    let id = id.trim();
    valid_id(id).then(|| id.to_string())
}

fn valid_id(id: &str) -> bool {
    (17..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

#[tauri::command]
pub async fn discord_app_id<R: Runtime>(window: WebviewWindow<R>) -> Result<Option<String>, String> {
    crate::login::only_settings(&window)?;
    Ok(load_id(window.app_handle()))
}

/// An empty ID turns presence off.
#[tauri::command]
pub async fn save_discord_app_id<R: Runtime>(
    window: WebviewWindow<R>,
    id: String,
) -> Result<(), String> {
    crate::login::only_settings(&window)?;
    let id = id.trim();
    if !id.is_empty() && !valid_id(id) {
        return Err("The Application ID is a number of 17 to 20 digits.".into());
    }
    let file = id_file(window.app_handle())?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, id).map_err(|e| e.to_string())
}

/// A coarse description of the page. Grades and bills are deliberately not named.
fn section(url: &Url) -> &'static str {
    let mut parts = url.path().trim_matches('/').split('/');
    if parts.next() != Some("mahasiswa") {
        return "Membuka SISKA";
    }
    match parts.next().unwrap_or_default() {
        "dashboard" => "Melihat Dashboard",
        "krs" | "semester-pendek" => "Menyusun KRS",
        "kehadiran" | "presensi-qr" => "Mengecek kehadiran",
        "jadwal-semester" | "jadwal-minggu" => "Melihat jadwal",
        "tugas-akhir" => "Mengerjakan tugas akhir",
        "skripsi" => "Mengerjakan skripsi",
        "karya-terapan" => "Mengerjakan karya terapan",
        "kurikulum-mahasiswa" => "Melihat kurikulum",
        "pengumuman" => "Membaca pengumuman",
        "kalender-akademik" => "Melihat kalender akademik",
        _ => "Membuka SISKA",
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    details: String,
    state: Option<String>,
    /// Start and end in Unix milliseconds.
    times: Option<(i64, i64)>,
}

/// A class in progress wins over the page. A hidden window shows nothing else.
fn describe(class: Option<Ongoing>, page: Option<&'static str>) -> Option<Shown> {
    match class {
        Some(c) => Some(Shown {
            details: "Sedang kuliah".into(),
            state: Some(c.name),
            times: Some((c.start_ms, c.end_ms)),
        }),
        None => page.map(|p| Shown {
            details: p.into(),
            state: None,
            times: None,
        }),
    }
}

fn send(client: &mut DiscordIpcClient, shown: Option<&Shown>) -> Result<(), String> {
    let result = match shown {
        Some(s) => {
            let mut activity = Activity::new().details(s.details.clone());
            if let Some(state) = &s.state {
                activity = activity.state(state.clone());
            }
            if let Some((start, end)) = s.times {
                activity = activity.timestamps(Timestamps::new().start(start).end(end));
            }
            client.set_activity(activity)
        }
        None => client.clear_activity(),
    };
    result.map_err(|e| e.to_string())?;
    // Read the reply so it does not pile up in the socket.
    client.recv().map(drop).map_err(|e| e.to_string())
}

pub fn start<R: Runtime>(app: AppHandle<R>) {
    thread::spawn(move || {
        let mut client: Option<DiscordIpcClient> = None;
        let mut last: Option<Option<Shown>> = None;
        let mut ticks: u32 = 0;
        loop {
            thread::sleep(TICK);

            let Some(id) = load_id(&app) else {
                // Dropping the connection removes the activity from Discord.
                if let Some(mut c) = client.take() {
                    let _ = c.close();
                }
                continue;
            };
            if client.as_ref().is_some_and(|c| c.client_id != id) {
                if let Some(mut c) = client.take() {
                    let _ = c.close();
                }
            }
            if client.is_none() {
                let mut c = DiscordIpcClient::new(&id);
                // Fails while Discord is closed; try again on the next tick.
                if c.connect().is_err() {
                    continue;
                }
                client = Some(c);
                last = None;
            }

            let page = app
                .get_webview_window(MAIN)
                .filter(|w| w.is_visible().unwrap_or(false))
                .and_then(|w| w.url().ok())
                .map(|url| section(&url));
            let shown = describe(schedule::ongoing(&app), page);

            // Also resend an unchanged activity now and then, to notice a restart of Discord.
            ticks = ticks.wrapping_add(1);
            if ticks % 20 == 0 {
                last = None;
            }
            if last.as_ref() == Some(&shown) {
                continue;
            }
            let Some(c) = client.as_mut() else { continue };
            match send(c, shown.as_ref()) {
                Ok(()) => last = Some(shown),
                Err(e) => {
                    eprintln!("discord: {e}");
                    client = None;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> &'static str {
        section(&format!("https://siak.primakara.ac.id{path}").parse().unwrap())
    }

    #[test]
    fn private_pages_are_not_named() {
        for p in ["/mahasiswa/khs", "/mahasiswa/transkrip", "/mahasiswa/nilai", "/mahasiswa/tagihan", "/mahasiswa/data-mahasiswa", "/login"] {
            assert_eq!(at(p), "Membuka SISKA", "{p}");
        }
        assert_eq!(at("/mahasiswa/krs"), "Menyusun KRS");
    }

    #[test]
    fn class_wins_over_page_and_hidden_window_shows_nothing() {
        let class = Ongoing {
            name: "Basis Data (A)".into(),
            start_ms: 1,
            end_ms: 2,
        };
        let shown = describe(Some(class), Some("Melihat dasbor")).unwrap();
        assert_eq!(shown.state.as_deref(), Some("Basis Data (A)"));
        assert_eq!(describe(None, None), None);
    }

    #[test]
    fn accepts_only_numeric_application_ids() {
        assert!(valid_id("123456789012345678"));
        assert!(!valid_id("1234"));
        assert!(!valid_id("12345678901234567a"));
    }
}
