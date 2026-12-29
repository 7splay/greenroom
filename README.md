<p align="center">
  <img src="assets/logo.png" width="96" height="96" alt="Greenroom logo">
</p>

<h1 align="center">Greenroom</h1>

<p align="center">The unofficial Xbox app for Mac, Linux and Steam Deck.</p>

Greenroom brings the Xbox companion experience to the desktops Microsoft doesn't ship it for: your captures, your game library with Game Pass and Microsoft Store search, achievements and playtime, a remote for your consoles, and Remote Play with remappable keyboard controls. It's a small native app built with [Tauri](https://tauri.app) (Rust) and Svelte.

## Features

- **Sign in with your Xbox account** in a private login window. Greenroom stays signed in and renews your session silently.
- **Captures** — Play clips, copy full-resolution screenshots directly to the clipboard, or share temporary links. Drag one or more captures from the list into Discord, a folder or another app; those not saved yet are downloaded first. Download individual captures, a selection, or your whole Xbox capture history. The **Saved** tab keeps your saved files in view, even after Xbox deletes the originals. Track progress, cancel transfers, and retry failures in Captures, and choose **Open folder** to see the saved files. Deleting from Xbox requires confirmation and leaves saved files alone.
- **Capture backup** — Turn on **Settings › Capture backup** to save new clips, screenshots, or both. Greenroom checks while running and catches up when reopened. Choose a folder layout by game or month and a filename order. Backups to another drive wait while it isn't connected. Captures you delete from the folder or move elsewhere aren't downloaded again, unless you choose that in **When I delete a saved file**. In Captures, choose **Select → Select all → Download selected** to include older pages matching your game and capture type filters.
- **Runs in the background** — Turn on **Settings › Background** to keep saving captures after you close the window. Greenroom stays in the menu bar or system tray, shows download progress there, and can notify you and start at login. Open Greenroom again to get the window back. GNOME shows tray icons only with the AppIndicator extension.
- **Games**: filter your library by Played, Installed, and Game Pass (Essential, Premium, or Ultimate), with cover art, lowest Game Pass tier badges, time played, gamerscore and completion. Each Game Pass tier also lists what was recently added and what is leaving soon. Search the Microsoft Store with item-type and platform filters, regional prices (configurable under Settings › Store), and grid/list views.
- **Game pages**: Overview, Achievements and Captures tabs. Achievements show rarity, unlock dates and progress, with filters, sorting, search and tap-to-reveal secret achievements. Open any game in the Microsoft Store, queue an install with live download progress, cancel a download, or uninstall directly from your console.
- **Consoles**: the consoles on your account with power state and storage.
- **Remote & Remote Play**: turn a console on, off or restart it, press D-pad, A/B/X/Y, View, Menu and the Xbox button, control media and volume, monitor or cancel active downloads, and launch or uninstall installed games (destructive actions always ask first). Start a Remote Play session in its own window with a remappable keyboard-as-controller layout (Settings › Controls). Needs "Remote features" turned on on the console; installing and uninstalling also work while it's in Sleep mode.
- **Made for the couch and the desk**: works at 1280×800 (Steam Deck) with full controller and keyboard navigation.
- **Private by default**: your sign-in lives in files only your user can read. The local debug log redacts tokens, codes, signatures and cookies.

## Screenshots

_Coming soon._

## Install

Download the latest build from [Releases](https://github.com/7splay/greenroom/releases):

| Platform              | File                                 |
| --------------------- | ------------------------------------ |
| macOS (Apple + Intel) | `Greenroom_<version>_universal.dmg`  |
| Linux, Steam Deck     | `Greenroom_<version>_amd64.AppImage` |
| Debian, Ubuntu        | `Greenroom_<version>_amd64.deb`      |
| Windows               | `Greenroom_<version>_x64-setup.exe`  |

Builds aren't signed yet. On macOS, right-click the app and choose **Open** the first time. On Windows, SmartScreen may warn; choose **More info** then **Run anyway**. On Steam Deck, switch to Desktop Mode, make the AppImage executable and add it to Steam as a non-Steam game. A Flatpak is planned.

Clip playback on Linux needs the GStreamer H.264 plugins (`gst-libav` / `gstreamer1.0-libav`, `gst-plugins-good`). Downloads work without them. Clips in the **Saved** tab open in your video player there.

## Build and run from source

Install [Rust](https://rustup.rs) 1.94 or newer, [Node.js](https://nodejs.org) 22 or newer, and the OS dependencies below:

### macOS

```sh
xcode-select --install
```

### Linux

**Debian, Ubuntu, SteamOS dev containers:**

```sh
sudo apt update && sudo apt install -y \
  libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev \
  libssl-dev libayatana-appindicator3-dev librsvg2-dev \
  gstreamer1.0-plugins-good gstreamer1.0-libav
```

**Fedora:**

```sh
sudo dnf install -y \
  webkit2gtk4.1-devel openssl-devel curl wget file libappindicator-gtk3-devel \
  librsvg2-devel libxdo-devel gstreamer1-plugins-good gstreamer1-libav
```

**Arch Linux / SteamOS:**

```sh
sudo pacman -S --needed \
  webkit2gtk-4.1 base-devel curl wget file openssl appmenu-gtk-module \
  libappindicator-gtk3 librsvg xdotool gst-plugins-good gst-libav
```

_(The GStreamer plugins are only needed for clip playback.)_

### Windows

Install [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (Desktop development with C++) and [WebView2](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) (preinstalled on Windows 11 and most Windows 10 systems).

### Clone, run and build

```sh
git clone https://github.com/7splay/greenroom.git
cd greenroom
npm ci
npm run tauri dev      # run the app in development
npm run tauri build    # build an installer into src-tauri/target/release/bundle
```

Open the local URL from `npm run dev` or `npm run dev:demo` to try Greenroom in a browser without signing in. The browser uses sample data, including a silent sample clip. Console actions and downloads are simulated. Choose **Export sample** to save an individual file. Reloading resets simulated transfers and console changes. See [CONTRIBUTING.md](CONTRIBUTING.md) for lint, test and PR conventions.

## Disclaimer

Greenroom is an independent, community project. Not affiliated with or endorsed by Microsoft or Xbox. Xbox is a trademark of the Microsoft group of companies. Greenroom talks to the same Xbox Live services the official apps use; they can change at any time.

## License

[MIT](LICENSE)
