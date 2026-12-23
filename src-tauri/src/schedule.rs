use std::collections::HashSet;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime, TimeZone, Utc};
use serde::Deserialize;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Runtime, Url};
use tauri_plugin_notification::NotificationExt;

use crate::window::{MAIN, SITE};

const TRAY: &str = "today";
const FETCH_EVERY: Duration = Duration::from_secs(30 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(60);
const REMIND_BEFORE_MINUTES: i64 = 15;

// Response shape of GET /mahasiswa/dashboard/jadwal, as read by the site's own
// dashboard code.
#[derive(Deserialize)]
struct Meeting {
    id_kelas_kuliah_pertemuan: serde_json::Value,
    slot_waktu_mulai: Option<Slot>,
    slot_waktu_selesai: Option<Slot>,
    status: Option<String>,
    kelas_kuliah: Option<ClassInfo>,
    ruang_kuliah: Option<Room>,
}

#[derive(Deserialize)]
struct Slot {
    waktu: Option<String>,
}

#[derive(Deserialize)]
struct ClassInfo {
    mata_kuliah: Option<Course>,
    ref_kelas_kelompok: Option<Group>,
}

#[derive(Deserialize)]
struct Course {
    nama_mata_kuliah_ind: Option<String>,
}

#[derive(Deserialize)]
struct Group {
    nama_kelas_kelompok: Option<String>,
}

#[derive(Deserialize)]
struct Room {
    nama_ruang: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    id: String,
    name: String,
    room: Option<String>,
    start: Option<NaiveTime>,
    end: Option<NaiveTime>,
    /// False for meetings that are finished or were moved.
    upcoming: bool,
}

fn time(slot: Option<Slot>) -> Option<NaiveTime> {
    let text = slot?.waktu?;
    NaiveTime::parse_from_str(text.get(..5)?, "%H:%M").ok()
}

fn parse(body: &str) -> Result<Vec<Class>, serde_json::Error> {
    let meetings: Vec<Meeting> = serde_json::from_str(body)?;
    let mut classes: Vec<Class> = meetings
        .into_iter()
        .map(|m| {
            let (course, group) = m
                .kelas_kuliah
                .map(|k| (k.mata_kuliah, k.ref_kelas_kelompok))
                .unwrap_or_default();
            let mut name = course
                .and_then(|c| c.nama_mata_kuliah_ind)
                .unwrap_or_else(|| "Kelas".into());
            if let Some(g) = group.and_then(|g| g.nama_kelas_kelompok) {
                name = format!("{name} ({g})");
            }
            Class {
                id: m.id_kelas_kuliah_pertemuan.to_string(),
                name,
                room: m.ruang_kuliah.and_then(|r| r.nama_ruang),
                start: time(m.slot_waktu_mulai),
                end: time(m.slot_waktu_selesai),
                upcoming: !matches!(m.status.as_deref(), Some("SELESAI" | "DIGANTI")),
            }
        })
        .collect();
    classes.sort_by_key(|c| c.start);
    Ok(classes)
}

fn label(c: &Class) -> String {
    let t = |t: Option<NaiveTime>| t.map_or("--:--".into(), |t| t.format("%H:%M").to_string());
    let room = c.room.as_deref().map_or(String::new(), |r| format!(" · {r}"));
    format!("{}–{}  {}{room}", t(c.start), t(c.end), c.name)
}

/// The campus runs on WITA (UTC+8), whatever the Mac's time zone is.
fn wita() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("valid offset")
}

fn due(c: &Class, date: NaiveDate, now: DateTime<FixedOffset>) -> bool {
    let Some(start) = c.start else { return false };
    let Some(start) = wita().from_local_datetime(&date.and_time(start)).single() else {
        return false;
    };
    let left = start.signed_duration_since(now);
    c.upcoming
        && left > chrono::Duration::zero()
        && left <= chrono::Duration::minutes(REMIND_BEFORE_MINUTES)
}

/// Today's classes, shared with Discord presence.
#[derive(Default)]
pub struct Today(Mutex<Option<(NaiveDate, Vec<Class>)>>);

#[derive(Debug)]
pub struct Ongoing {
    pub name: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

fn in_progress(c: &Class, date: NaiveDate, now: DateTime<FixedOffset>) -> Option<Ongoing> {
    let at = |t: NaiveTime| wita().from_local_datetime(&date.and_time(t)).single();
    let (start, end) = (at(c.start?)?, at(c.end?)?);
    (c.upcoming && start <= now && now < end).then(|| Ongoing {
        name: c.name.clone(),
        start_ms: start.timestamp_millis(),
        end_ms: end.timestamp_millis(),
    })
}

pub fn ongoing<R: Runtime>(app: &AppHandle<R>) -> Option<Ongoing> {
    let state = app.state::<Today>();
    let guard = state.0.lock().ok()?;
    let (date, classes) = guard.as_ref()?;
    let now = Utc::now().with_timezone(&wita());
    classes.iter().find_map(|c| in_progress(c, *date, now))
}

#[derive(Debug, PartialEq)]
enum FetchError {
    /// Waiting for the user to sign in; retrying soon would not help.
    SignedOut,
    Other(String),
}

/// The last successful schedule, kept while later fetches fail.
#[derive(Debug, Clone, PartialEq)]
struct Day {
    date: NaiveDate,
    classes: Vec<Class>,
    stale: bool,
}

/// A failed fetch must not throw away what is already known about today: the
/// session expires long before the last class. Yesterday's list is dropped.
fn merge(
    previous: Option<Day>,
    today: NaiveDate,
    result: Result<Vec<Class>, FetchError>,
) -> Option<Day> {
    match result {
        Ok(classes) => Some(Day {
            date: today,
            classes,
            stale: false,
        }),
        Err(_) => previous
            .filter(|d| d.date == today)
            .map(|d| Day { stale: true, ..d }),
    }
}

fn next_fetch_after(result: &Result<Vec<Class>, FetchError>) -> Duration {
    match result {
        Err(FetchError::Other(_)) => RETRY_AFTER,
        _ => FETCH_EVERY,
    }
}

fn fetch<R: Runtime>(app: &AppHandle<R>, date: NaiveDate) -> Result<Vec<Class>, FetchError> {
    let other = |e: String| FetchError::Other(e);
    let window = app.get_webview_window(MAIN).ok_or_else(|| other("no window".into()))?;
    let site: Url = SITE.parse().expect("valid url");
    let cookies = window
        .cookies_for_url(site)
        .map_err(|e| other(e.to_string()))?
        .iter()
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect::<Vec<_>>()
        .join("; ");

    let response = reqwest::blocking::Client::builder()
        // An expired session redirects to the login page; do not follow it.
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| other(e.to_string()))?
        .get(format!("{SITE}/mahasiswa/dashboard/jadwal?date={date}"))
        .header("Cookie", cookies)
        .header("Accept", "application/json")
        .header("X-Requested-With", "XMLHttpRequest")
        .header("User-Agent", "Mozilla/5.0 (Macintosh) SISKA-Desktop")
        .send()
        .map_err(|e| other(e.to_string()))?;

    let status = response.status();
    // Redirect to login, unauthorized, or expired CSRF session.
    if status.is_redirection() || matches!(status.as_u16(), 401 | 403 | 419) {
        return Err(FetchError::SignedOut);
    }
    if !status.is_success() {
        return Err(other(format!("status {status}")));
    }
    let body = response.text().map_err(|e| other(e.to_string()))?;
    // Do not include the body in the error: it holds personal data.
    parse(&body).map_err(|_| other("unexpected response".into()))
}

fn menu_lines(day: Option<&Day>, fetched: bool) -> Vec<String> {
    let Some(day) = day else {
        return vec![if fetched {
            "Open SISKA to refresh".into()
        } else {
            "Loading schedule…".into()
        }];
    };
    let mut lines: Vec<String> = if day.classes.is_empty() {
        vec!["No classes today".into()]
    } else {
        day.classes.iter().map(label).collect()
    };
    if day.stale {
        lines.push("Not up to date · open SISKA to refresh".into());
    }
    lines
}

fn tray_menu<R: Runtime>(
    app: &AppHandle<R>,
    day: Option<&Day>,
    fetched: bool,
) -> tauri::Result<Menu<R>> {
    let lines = menu_lines(day, fetched);
    let menu = Menu::new(app)?;
    for (i, line) in lines.iter().enumerate() {
        menu.append(&MenuItem::with_id(app, format!("class-{i}"), line, false, None::<&str>)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "open", "Open SISKA", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "refresh", "Refresh Schedule", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

#[derive(Default)]
pub struct Refresh(Mutex<Option<Sender<Request>>>);

enum Request {
    Fetch,
    /// Forget the schedule after a manual logout.
    Clear,
}

fn request<R: Runtime>(app: &AppHandle<R>, request: Request) {
    if let Ok(sender) = app.state::<Refresh>().0.lock() {
        if let Some(sender) = sender.as_ref() {
            let _ = sender.send(request);
        }
    }
}

pub fn request_refresh<R: Runtime>(app: &AppHandle<R>) {
    request(app, Request::Fetch);
}

pub fn clear<R: Runtime>(app: &AppHandle<R>) {
    request(app, Request::Clear);
}

fn publish<R: Runtime>(app: &AppHandle<R>, day: Option<&Day>) {
    if let Ok(mut shared) = app.state::<Today>().0.lock() {
        *shared = day.map(|d| (d.date, d.classes.clone()));
    }
    if let (Some(tray), Ok(menu)) = (app.tray_by_id(TRAY), tray_menu(app, day, true)) {
        let _ = tray.set_menu(Some(menu));
    }
}

pub fn start<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    TrayIconBuilder::with_id(TRAY)
        .icon_templated(tauri::include_image!("icons/tray.png"))
        .menu(&tray_menu(app, None, false)?)
        .build(app)?;

    let (sender, requests) = mpsc::channel();
    if let Ok(mut slot) = app.state::<Refresh>().0.lock() {
        *slot = Some(sender);
    }

    let app = app.clone();
    thread::spawn(move || {
        let mut day: Option<Day> = None;
        let mut next: Option<(Instant, NaiveDate)> = None;
        let mut reminded: HashSet<(NaiveDate, String)> = HashSet::new();
        // Give the first page load time to set up the session.
        let mut wait = Duration::from_secs(10);
        loop {
            let asked = match requests.recv_timeout(wait) {
                Ok(Request::Fetch) => true,
                Ok(Request::Clear) => {
                    day = None;
                    publish(&app, None);
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            wait = Duration::from_secs(30);

            let now = Utc::now().with_timezone(&wita());
            let today = now.date_naive();
            let due_for_fetch =
                next.is_none_or(|(at, date)| date != today || Instant::now() >= at);
            if asked || due_for_fetch {
                let result = fetch(&app, today);
                if let Err(e) = &result {
                    eprintln!("schedule: {e:?}");
                }
                next = Some((Instant::now() + next_fetch_after(&result), today));
                day = merge(day.take(), today, result);
                publish(&app, day.as_ref());
            }

            let Some(current) = day.as_ref().filter(|d| d.date == today) else {
                continue;
            };
            let classes = &current.classes;
            for class in classes.iter().filter(|c| due(c, today, now)) {
                if reminded.insert((today, class.id.clone())) {
                    if let Err(e) = app
                        .notification()
                        .builder()
                        .title("Class starting soon")
                        .body(label(class))
                        .show()
                    {
                        eprintln!("notification failed: {e}");
                    }
                }
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
      {"id_kelas_kuliah_pertemuan": 2, "status": "SELESAI",
       "slot_waktu_mulai": {"waktu": "13:00:00"}, "slot_waktu_selesai": {"waktu": "14:40:00"}},
      {"id_kelas_kuliah_pertemuan": 1, "status": null,
       "slot_waktu_mulai": {"waktu": "08:00:00"}, "slot_waktu_selesai": {"waktu": "09:40:00"},
       "kelas_kuliah": {"mata_kuliah": {"nama_mata_kuliah_ind": "Basis Data"},
                        "ref_kelas_kelompok": {"nama_kelas_kelompok": "A"}},
       "ruang_kuliah": {"nama_ruang": "R.201"}, "extra": true}
    ]"#;

    #[test]
    fn parses_and_sorts() {
        let classes = parse(SAMPLE).unwrap();
        assert_eq!(label(&classes[0]), "08:00–09:40  Basis Data (A) · R.201");
        assert_eq!(label(&classes[1]), "13:00–14:40  Kelas");
    }

    #[test]
    fn a_failed_fetch_keeps_todays_classes_only() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let fresh = merge(None, day, Ok(parse(SAMPLE).unwrap()));
        let stale = merge(fresh.clone(), day, Err(FetchError::SignedOut)).unwrap();
        assert!(stale.stale);
        assert_eq!(stale.classes.len(), 2);
        assert_eq!(menu_lines(Some(&stale), true).len(), 3);
        let tomorrow = day.succ_opt().unwrap();
        assert_eq!(merge(fresh, tomorrow, Err(FetchError::SignedOut)), None);
    }

    #[test]
    fn only_temporary_failures_retry_soon() {
        assert_eq!(next_fetch_after(&Err(FetchError::Other("x".into()))), RETRY_AFTER);
        assert_eq!(next_fetch_after(&Err(FetchError::SignedOut)), FETCH_EVERY);
        assert_eq!(next_fetch_after(&Ok(vec![])), FETCH_EVERY);
    }

    #[test]
    fn a_login_page_is_not_an_empty_schedule() {
        assert!(parse("<!DOCTYPE html>").is_err());
        assert!(parse(r#"{"message":"Unauthenticated."}"#).is_err());
    }

    #[test]
    fn reminds_only_shortly_before_an_upcoming_class() {
        let classes = parse(SAMPLE).unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let at = |h, m| wita().with_ymd_and_hms(2026, 12, 23, h, m, 0).unwrap();
        assert!(!due(&classes[0], day, at(7, 44)));
        assert!(due(&classes[0], day, at(7, 45)));
        assert!(!due(&classes[0], day, at(8, 0)));
        assert!(!due(&classes[1], day, at(12, 50)), "finished meeting");
        assert!(in_progress(&classes[0], day, at(8, 0)).is_some());
        assert!(in_progress(&classes[0], day, at(9, 40)).is_none());
        assert!(in_progress(&classes[1], day, at(13, 30)).is_none(), "finished meeting");
    }
}
