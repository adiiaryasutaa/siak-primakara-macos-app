# SISKA for macOS

An **unofficial** desktop app for the Universitas Primakara student portal
([siak.primakara.ac.id](https://siak.primakara.ac.id)), made for personal use.
It is not made, endorsed or supported by Universitas Primakara. The name and
logo belong to the university.

The app shows the real website in its own window, so every page and action works
as it does in a browser. Around it, it adds a few things a browser tab cannot.

## Contents

- [Features](#features)
- [Requirements](#requirements)
- [Install](#install)
- [Using the app](#using-the-app)
- [Privacy and security](#privacy-and-security)
- [Known limits](#known-limits)
- [Troubleshooting](#troubleshooting)
- [Development](#development)

## Features

| Feature | What it does |
|---|---|
| Own window and Dock icon | Remembers its size and position |
| Sign-in | Email and password, Primakara SSO, or Google through SSO |
| Auto-login | Signs in again with a saved password when the session expires |
| Menu bar schedule | Lists today's classes with time and room |
| Class reminders | Sends a notification 15 minutes before a class starts |
| Discord Rich Presence | Optional status showing your class or activity |
| Launch at login | Optional; starts in the menu bar without opening a window |
| Downloads | Saves to `~/Downloads` and shows the file in Finder |
| Camera | Used for scanning attendance QR codes |

## Requirements

- A Mac with Apple Silicon. The released builds do not run on Intel Macs.
- A student account on the portal.
- The Discord desktop app, only if you want Rich Presence.

## Install

1. Download the `.dmg` from [Releases](../../releases).
2. Open it and drag **SISKA** into **Applications**.
3. Open SISKA. The app is not notarized, so macOS blocks a downloaded copy the
   first time. Allow it in **System Settings → Privacy & Security**.

To update, quit SISKA with `⌘Q`, then repeat the steps and replace the old copy.

## Using the app

### Signing in

Use any method on the login page. Google sign-in is reached through
**Sign In with Primakara SSO**, then **Google**.

### Auto-login

1. Press `⌘,` to open Settings.
2. Enter your portal email and password, then **Save**.

The portal session lasts about two hours. When the app lands on the login page
again, it fills in the form and submits it once. If that fails, it stops and
waits for you, so a wrong password is not retried in a loop.

It does not work with SSO or Google sign-in, and it stays out of the way after
you log out yourself.

### Menu bar and reminders

The menu bar icon lists today's classes. The list refreshes every 30 minutes,
after you sign in, and when you choose **Refresh Schedule**.

| Menu text | Meaning |
|---|---|
| `Loading schedule…` | The first request has not finished |
| `No classes today` | The portal returned an empty day |
| `Open SISKA to refresh` | No schedule is available, usually because you are signed out |
| `Not up to date · open SISKA to refresh` | The list is from earlier today and the last refresh failed |

Reminders are sent only while the app is running. Closing the window hides it
and keeps the app running; `⌘Q` quits. Class times are read as WITA (UTC+8),
whatever time zone the Mac is set to.

### Launch at login

Copy the app to `/Applications` first and open it from there, then tick
**SISKA → Launch at Login**.

### Discord Rich Presence

It is off until you give it an Application ID.

1. Create an application at the
   [Discord Developer Portal](https://discord.com/developers/applications) and
   name it `SISKA`.
2. Copy its **Application ID**.
3. Press `⌘,`, paste it into **Discord Application ID**, then **Save**.
4. Keep Discord running with activity sharing turned on.

Clear the field and save to turn it off. The status is written in Indonesian:

| Situation | Status |
|---|---|
| A class is in progress | `Sedang kuliah`, the course name and time left |
| Dashboard | `Melihat dasbor` |
| KRS | `Menyusun KRS` |
| Attendance | `Mengecek kehadiran` |
| Schedule | `Melihat jadwal` |
| Thesis or final project | `Mengerjakan tugas akhir` |
| Curriculum | `Melihat kurikulum` |
| Announcements | `Membaca pengumuman` |
| Academic calendar | `Melihat kalender akademik` |
| Any other page | `Membuka SISKA` |
| Window closed and no class | Nothing |

### Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `⌘,` | Settings |
| `⌘⇧H` | Go to the dashboard |
| `⌘R` | Reload |
| `⌘[` / `⌘]` | Back / forward |
| `⌘=` / `⌘-` / `⌘0` | Zoom in / out / actual size |
| `⌘P` | Print, or save the page as PDF |
| `⌘Q` | Quit |

## Privacy and security

**What is stored on your Mac**

| Data | Where |
|---|---|
| Email and password, if you save them | macOS Keychain, service `local.siska.desktop` |
| Discord Application ID | `~/Library/Application Support/local.siska.desktop/` |
| Portal cookies and window size | The app's own data folders |

The schedule is held in memory only.

**Where data goes**

- The portal and university sign-in pages, plus Google sign-in if you use it.
- Your local Discord app, only if Rich Presence is on. Discord then shows the
  status to other people. It never includes your name, room, grades or bills.

There is no analytics and no server of its own.

**Safeguards**

- The website has no access to the app's native functions. Only the bundled
  Settings window does.
- Saved credentials are filled in only on `https://siak.primakara.ac.id/login`.
- University and Google sign-in pages open inside the app. Other links open in
  your default browser.

## Known limits

- The app depends on the website. A change to the portal can break auto-login,
  the schedule or the reminders.
- Embedded content from other sites may open in your browser instead.
- The app is not signed with a developer certificate, so macOS may ask for
  Keychain access again after an update.
- Downloads, the LMS button, the QR camera, notifications and Discord status
  have not all been checked against a real account.

## Troubleshooting

**No reminders.** Check that SISKA is running, that notifications are allowed in
**System Settings → Notifications**, and that the menu bar lists your classes.

**The menu says `Open SISKA to refresh`.** Open the window and sign in, then
choose **Refresh Schedule**.

**No Discord status.** Check the Application ID, that the Discord desktop app is
running, and that activity sharing is on. It can take 15 seconds to appear.

**A PDF opens instead of downloading.** Press `⌘P` and save it as PDF.

## Development

Built with [Tauri 2](https://v2.tauri.app) and Rust. There is no JavaScript
framework; the only bundled page is Settings.

You need Rust, Xcode Command Line Tools and the Tauri CLI:

```sh
cargo install tauri-cli --version '^2' --locked
```

| Command | Use |
|---|---|
| `cargo tauri dev` | Run while editing |
| `cargo tauri build --bundles app,dmg` | Build the app and disk image |
| `cargo test --manifest-path src-tauri/Cargo.toml` | Run the tests |

Builds are written to `src-tauri/target/release/bundle/`.

### Layout

| Path | Contents |
|---|---|
| `src-tauri/src/main.rs` | Setup, menus, launch at login |
| `src-tauri/src/window.rs` | Webview, link rules, popups, downloads, zoom |
| `src-tauri/src/login.rs` | Keychain, auto-login, Settings commands |
| `src-tauri/src/schedule.rs` | Schedule requests, menu bar, reminders |
| `src-tauri/src/presence.rs` | Discord Rich Presence |
| `ui/` | The Settings page |

### How the schedule is read

The app takes the session cookie from the webview and requests
`/mahasiswa/dashboard/jadwal?date=YYYY-MM-DD`, the same JSON the dashboard uses.
This is not a published API, so it may change without notice.
