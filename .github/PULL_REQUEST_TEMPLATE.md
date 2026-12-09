## What and why

<!-- What does this change, and why? Link the issue: Closes #123 -->

## How it was tested

<!-- Platforms you ran it on. For UI changes, add screenshots (1280×800 if you can). -->

## Checklist

- [ ] PR title follows [Conventional Commits](https://www.conventionalcommits.org) (`feat: …`, `fix(games): …`)
- [ ] `npm run lint && npm run check && npm run format:check && npm test` pass
- [ ] `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` pass in `src-tauri`
- [ ] No tokens, cookies or unredacted logs anywhere in the diff
