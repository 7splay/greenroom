# Contributing to Greenroom

Thanks for helping! Bug reports, ideas and pull requests are all welcome. Please follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

## Set up

You need [Rust](https://rustup.rs) 1.92 or newer (via rustup) and Node.js 22 or newer.

### macOS

```sh
xcode-select --install
```

### Linux (Debian, Ubuntu, SteamOS dev containers)

```sh
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev \
  libssl-dev libayatana-appindicator3-dev librsvg2-dev \
  gstreamer1.0-plugins-good gstreamer1.0-libav
```

On Fedora: `webkit2gtk4.1-devel openssl-devel libxdo-devel librsvg2-devel gstreamer1-plugins-good gstreamer1-libav`.
On Arch: `webkit2gtk-4.1 base-devel openssl xdotool librsvg gst-plugins-good gst-libav`.
The GStreamer plugins are only needed to play clips.

### Run

```sh
npm ci
npm run tauri dev       # the app, signed in with your account
npm run dev:demo        # the UI in a browser with sample data, no sign-in
```

## Checks

CI runs all of these; run them before you push:

```sh
npm run lint && npm run check && npm run format:check && npm test
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

## Commits and pull requests

- Use [Conventional Commits](https://www.conventionalcommits.org): `feat:`, `fix:`, `docs:`,
  `refactor:`, `test:`, `chore:`, `ci:`, `build:`, with an optional scope such as
  `feat(games): …`. The PR title must follow the same format; it becomes the squashed commit
  and the changelog entry.
- Keep `main` linear. Pull requests are squash-merged; rebase instead of merging `main` into
  your branch.
- One topic per pull request. Include screenshots for UI changes, ideally at 1280×800.
- Never commit tokens, logs, `tokens.json` or `device.json`. Don't log secrets; use
  `log::write`, which redacts.

## Releases

[release-please](https://github.com/googleapis/release-please) opens a release PR from the
commit history. Merging it tags the version, and the release workflow attaches the macOS and
Linux builds to a draft release.
