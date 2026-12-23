# SISKA for macOS

An **unofficial** desktop wrapper for the Universitas Primakara student portal,
made for personal use. It is not made, endorsed or supported by Universitas
Primakara. The name and logo belong to the university.

It shows the real website in a Tauri webview and adds:

- auto-login for email and password accounts, stored in macOS Keychain
- today's classes in the menu bar, with reminders 15 minutes before each one
- optional Discord Rich Presence
- launch at login

## Install

Download the `.dmg` from [Releases](../../releases) and drag SISKA into
Applications. Apple Silicon only.

The app is not notarized, so macOS blocks a downloaded copy the first time. Open
it once, then allow it in System Settings → Privacy & Security.

## Build

```sh
cargo install tauri-cli --version '^2' --locked
cargo tauri build --bundles app,dmg
cargo test --manifest-path src-tauri/Cargo.toml
```
