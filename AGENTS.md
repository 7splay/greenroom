# AGENTS.md

Guidance for anyone (human or tool) changing this repo. Read it before you start.

## What this is

Greenroom is an unofficial Xbox companion app for macOS, Linux and Steam Deck: Tauri v2 with a Rust core and a Svelte 5 + TypeScript UI. It signs in with Xbox SISU, reads captures, game history, achievements and consoles from Xbox Live, deletes captures, and sends remote-control commands to consoles (SmartGlass cloud API, xccs.xboxlive.com), including installing and uninstalling games on them.

## Layout

```
src-tauri/src/
  lib.rs            app setup, plugins, command registration
  commands.rs       #[tauri::command] layer: thin wrappers around XboxService
  config.rs         user settings (config.json)
  background.rs     running without a window: tray icon, notifications, login item, opening the
                    window again
  transfers.rs      download worker: queue, backup schedule, retries; reports events to the UI
  queue.rs          state of the download queue (pure, tested)
  downloads.rs      streaming capture downloads and the per-account history of saved files
  pictures.rs       small pictures of saved captures, kept for when Xbox deletes the originals
  saved.rs          `saved:` addresses, through which the window shows saved captures by id
  drag_out.rs       dragging saved captures into other apps
  drives.rs         notices when a capture folder's drive is missing or another one took its place
  xbox/
    signing.rs      P-256 request signing and PKCE (golden-vector tests)
    xal.rs          SISU/MSA/XSTS endpoints, request bodies, tolerant serde helpers
    service.rs      XboxService: sign-in flow, token refresh, the generic `api` call
    http.rs         reqwest client, error mapping, logged decoding
    storage.rs      0600 files in the app-data dir: JSON and the pictures of saved captures
    log.rs          rotating, redacted debug.log
    captures.rs games.rs gamepass.rs consoles.rs profile.rs images.rs
                    one module per Xbox service (gamepass: public SIGLS + Display Catalog)
    remote.rs       xccs commands (power, buttons, media, volume, launch, install, uninstall),
                    opStatus, installed games
  webkit_cache.rs   clear WebKit disk cache folders after an app version upgrade
src/
  App.svelte        shell, routing, keyboard and gamepad handling
  lib/              api bindings, stores (*.svelte.ts), pure helpers (+ *.test.ts), demo data
  components/       reusable UI
  pages/            one component per section (+ GameDetail, Remote)
```

## Commands

```sh
npm ci
npm run tauri dev           # run the app
npm run dev:demo            # UI only, sample data, no sign-in
npm run tauri build         # installers in src-tauri/target/release/bundle

npm run lint                # ESLint
npm run check               # svelte-check (warnings fail)
npm run format:check        # Prettier (npm run format to fix)
npm test                    # Vitest

cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

All of these must pass before a commit; CI runs them on every push and pull request.

## Conventions

- Rust: no `unsafe`, no `println!`/`dbg!`; return `xbox::Result`, map failures to short user-facing messages, and log the details with `log::write`. Parse Xbox responses with the tolerant helpers in `xal.rs` (`text`, `int`, `lenient`, `many`) so one odd field never fails a whole page.
- New Xbox endpoints go through `XboxService::api` with a descriptive `step` name; add a parse test with a trimmed real-shaped response. Never invent endpoints. Console install/uninstall (`Shell` `InstallPackages` / `UninstallPackage`) come from OpenXbox xcloud-python/xcloud-rs and jetibox, not xbox-webapi-python; cite a source like that for any new command.
- Downloads and backups run in Rust (`transfers.rs`) because the window may be closed. The UI only shows what `watch_downloads` reports; don't add timers or download state to the frontend.
- Lists are games-first: title history and the remote installed list hide non-game apps (Spotify, YouTube, and similar).
- Frontend: Svelte 5 runes, TypeScript strict. Keep logic in `src/lib` as pure, tested functions; components stay presentational. Every clickable control gets `cursor: pointer` and must work with keyboard, D-pad and the A/B buttons. Check layouts at 1280×800.
- Look: flat, Xbox-like. Solid dark surfaces, Xbox green (`--green`) only for accents and focus, small radii, hierarchy from weight and spacing. No gradients, glows, blur or shadows.
- Long lists are paged or tabbed (`LoadMore`, "Show more"), never one endless scroll.
- Anything destructive (deleting captures, uninstalling games, turning a console off) asks first through `app.confirm`, with Cancel focused. Request builders for writes get unit tests; don't test them against a live account from tooling.
- UI text is concise, plain English. Error messages say what failed and what to do.
- Add new commands to `generate_handler!` in `lib.rs`, to `api.ts`, and to `demo.ts`.

## Security and privacy (non-negotiable)

- **Never log or print secrets**: tokens, authorization codes, signatures, cookies, refresh tokens, device keys. Only use `log::write` (it redacts) and log shapes, counts and status codes, never response bodies. Don't add secrets to error messages.
- Tokens, the device key and config are stored only as 0600 JSON files in the Tauri app-data directory via `storage.rs`. Don't use the system keychain or an OS keyring.
- The login and Remote Play windows get no capabilities; sign-out closes Remote Play windows and clears webview browsing data. Keep the CSP in `tauri.conf.json` tight; don't widen capabilities without a reason.
- Never commit `tokens.json`, `device.json`, logs or `.env` files.

## Commits

- [Conventional Commits](https://www.conventionalcommits.org) with optional scopes: `feat(games): …`, `fix(auth): …`, `docs: …`, `ci: …`, `chore(deps): …`.
- Linear history on `main`: rebase, no merge commits. Pull requests are squash-merged and their title becomes the commit message, so it must follow the same format.
- Small, focused commits. No attribution trailers or generated-by notes.
- Don't hand-edit `CHANGELOG.md` or version numbers; release-please owns them.
