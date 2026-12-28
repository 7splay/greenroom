# Security policy

## Supported versions

Only the latest release gets security fixes.

## Reporting a vulnerability

Please don't open a public issue. Report it privately through [GitHub private vulnerability reporting](https://github.com/7splay/greenroom/security/advisories/new).

Include what you found, how to reproduce it and the version you tested. You'll get a reply within a week. Once a fix is out, the advisory is published with credit, unless you'd rather stay anonymous.

**Never include tokens, cookies or an unredacted log in a report.** Settings › Diagnostics › Copy Redacted Log gives you a log that's safe to share.

## What Greenroom stores

- Your Microsoft and Xbox Live tokens, a per-device signing key, settings, keyboard bindings and a list of the captures you saved, as JSON files readable only by your user (mode 0600) in the app-data directory:
  - macOS: `~/Library/Application Support/io.github.7splay.Greenroom/`
  - Linux: `~/.local/share/io.github.7splay.Greenroom/`
  - Windows: `%APPDATA%\io.github.7splay.Greenroom\`
- A rotating debug log (`debug.log`, at most two files of 256 KB) in the same directory, with tokens, codes, signatures, cookies and refresh tokens redacted.
- In capture folders on another drive, a hidden file (`.greenroom`) with a random ID. It shows Greenroom whether the right drive is connected.
- Only while **Start at login** is on, a login item: `~/Library/LaunchAgents/Greenroom.plist` on macOS, `~/.config/autostart/Greenroom.desktop` on Linux, or a `Run` registry entry on Windows.

Greenroom doesn't use the system keychain, grants no Tauri IPC capabilities to the login or Remote Play windows, clears webview browsing data on sign-out, and only connects to Microsoft and Xbox Live services.
