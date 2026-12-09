<p align="center">
  <img src="assets/logo.png" width="96" height="96" alt="Greenroom logo">
</p>

<h1 align="center">Greenroom</h1>

<p align="center">The unofficial Xbox app for Mac, Linux and Steam Deck.</p>

Greenroom brings the parts of the Xbox app you use between sessions to the desktops Microsoft
doesn't ship it for: your captures, your game history with playtime and achievements, and a remote
for your consoles. It's a small native app built with [Tauri](https://tauri.app) (Rust) and Svelte.

## Features

- **Sign in with your Xbox account** in a private login window. Greenroom stays signed in and
  renews your session silently.
- **Captures**: browse your uploaded clips and screenshots page by page, play them, download
  them, copy a temporary share link, show the file in its folder, or delete them from Xbox (one
  or many at once, always after a confirmation).
- **Games**: your full title history with cover art, time played, gamerscore and completion.
  Sort, filter, search, and switch between grid and list.
- **Game pages**: Overview, Achievements and Captures tabs. Achievements show rarity, unlock dates
  and progress, with filters, sorting and search (secrets stay hidden until you ask). "Install on
  <console>" queues a download on your Xbox, for games you own or have through Game Pass.
- **Consoles**: the consoles on your account with power state and storage.
- **Remote**: turn a console on, off or restart it, press D-pad, A/B/X/Y, View, Menu and the Xbox
  button, control media and volume, and launch or uninstall installed games (uninstall always asks
  first). Use your keyboard or controller as the remote. Needs "Remote features" turned on on the
  console; installing and uninstalling also work while it's in Sleep mode.
- **Made for the couch and the desk**: works at 1280×800 (Steam Deck) with full controller and
  keyboard navigation.
- **Private by default**: your sign-in lives in files only your user can read. The local debug log
  redacts tokens, codes, signatures and cookies.

## Screenshots

_Coming soon._

## Install

Download the latest build from [Releases](https://github.com/7splay/greenroom/releases):

| Platform              | File                                 |
| --------------------- | ------------------------------------ |
| macOS (Apple + Intel) | `Greenroom_<version>_universal.dmg`  |
| Linux, Steam Deck     | `Greenroom_<version>_amd64.AppImage` |
| Debian, Ubuntu        | `Greenroom_<version>_amd64.deb`      |

Builds aren't signed yet. On macOS, right-click the app and choose **Open** the first time.
On Steam Deck, switch to Desktop Mode, make the AppImage executable and add it to Steam as a
non-Steam game. A Flatpak is planned.

Clip playback on Linux needs the GStreamer H.264 plugins (`gst-libav` / `gstreamer1.0-libav`,
`gst-plugins-good`). Downloads work without them.

## Build from source

You need [Rust](https://rustup.rs) 1.92 or newer, Node.js 22 or newer, and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system.

```sh
npm ci
npm run tauri dev      # run in development
npm run tauri build    # build an installer into src-tauri/target/release/bundle
```

`npm run dev:demo` starts the UI with sample data, so you can work on it without signing in.
See [CONTRIBUTING.md](CONTRIBUTING.md) for checks and per-OS setup.

## Remote Play

Greenroom's remote sends button presses; it doesn't stream games. If you want Remote Play or cloud gaming on your Mac or Linux
machine, try [Greenlight](https://github.com/unknownskl/greenlight). It's great and pairs well
with Greenroom.

## Disclaimer

Greenroom is an independent, community project. Not affiliated with or endorsed by Microsoft,
Xbox, or Greenlight. Xbox is a trademark of the Microsoft group of companies. Greenroom talks to
the same Xbox Live services the official apps use; they can change at any time.

## License

[MIT](LICENSE)
