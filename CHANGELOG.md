# Changelog

## [0.5.0](https://github.com/7splay/greenroom/compare/v0.4.0...v0.5.0) (2026-12-29)


### Features

* drag captures into other apps, browse saved captures and see Game Pass arrivals and departures ([#11](https://github.com/7splay/greenroom/issues/11)) ([3a57578](https://github.com/7splay/greenroom/commit/3a575788b8f4e9f8d221aa3a59ab975a07d9a498))

## [0.4.0](https://github.com/7splay/greenroom/compare/v0.3.0...v0.4.0) (2026-12-28)


### Features

* **captures:** back up in the background, even after the window is closed ([#9](https://github.com/7splay/greenroom/issues/9)) ([3a7d811](https://github.com/7splay/greenroom/commit/3a7d8116f91909c9b6faa27c07ab059b87270335))
* **captures:** leave deleted clips deleted ([#9](https://github.com/7splay/greenroom/issues/9)) ([3a7d811](https://github.com/7splay/greenroom/commit/3a7d8116f91909c9b6faa27c07ab059b87270335))
* **captures:** open the captures folder from Captures, Settings and the tray ([#9](https://github.com/7splay/greenroom/issues/9)) ([3a7d811](https://github.com/7splay/greenroom/commit/3a7d8116f91909c9b6faa27c07ab059b87270335))
* **captures:** recognize backup drives (after updating, choose a folder on another drive once more) ([#9](https://github.com/7splay/greenroom/issues/9)) ([3a7d811](https://github.com/7splay/greenroom/commit/3a7d8116f91909c9b6faa27c07ab059b87270335))


### Bug Fixes

* **auth:** don't bring back the previous account when renewing a sign-in is slow ([#9](https://github.com/7splay/greenroom/issues/9)) ([3a7d811](https://github.com/7splay/greenroom/commit/3a7d8116f91909c9b6faa27c07ab059b87270335))
* **captures:** retry after a brief timeout instead of showing an error ([#9](https://github.com/7splay/greenroom/issues/9)) ([3a7d811](https://github.com/7splay/greenroom/commit/3a7d8116f91909c9b6faa27c07ab059b87270335))
* **settings:** make Reveal Log work again ([#9](https://github.com/7splay/greenroom/issues/9)) ([3a7d811](https://github.com/7splay/greenroom/commit/3a7d8116f91909c9b6faa27c07ab059b87270335))

## [0.3.0](https://github.com/7splay/greenroom/compare/v0.2.1...v0.3.0) (2026-12-25)


### Features

* add capture backups, faster Game Pass browsing and console download tracking ([#7](https://github.com/7splay/greenroom/issues/7)) ([9660e8e](https://github.com/7splay/greenroom/commit/9660e8e81894bf1f8bee1e8849c14411b0356119))

## [0.2.1](https://github.com/7splay/greenroom/compare/v0.2.0...v0.2.1) (2026-12-23)


### Bug Fixes

* **release:** bump Cargo.lock with release-please ([#5](https://github.com/7splay/greenroom/issues/5)) ([2837866](https://github.com/7splay/greenroom/commit/2837866751eb182a9754216d3e1e540e5c486593))

## [0.2.0](https://github.com/7splay/greenroom/compare/v0.1.0...v0.2.0) (2026-12-23)


### Features

* add console download management, library improvements and signed app updates ([#2](https://github.com/7splay/greenroom/issues/2)) ([63fb633](https://github.com/7splay/greenroom/commit/63fb633262948654a5b74ed6a59c28705d35ba95))


### Bug Fixes

* **games:** keep remote installs visible while Xbox sleeps ([#1](https://github.com/7splay/greenroom/issues/1)) ([284ace1](https://github.com/7splay/greenroom/commit/284ace192807ab8aeadcc9b112d4c016679e9794))

## 0.1.0 (2026-12-13)


### ⚠ BREAKING CHANGES

* **ui:** flat Xbox-style design

### Features

* **auth:** add XAL request bodies and tolerant token parsing ([7556b40](https://github.com/7splay/greenroom/commit/7556b40d9d9f5eb7a7c9d5187fae827e4fefb8aa))
* **auth:** add Xbox request signing and PKCE ([eddcdc6](https://github.com/7splay/greenroom/commit/eddcdc69edf2c3821b3460bc7084ee652e7b6e52))
* **auth:** persist the session and refresh tokens silently ([b37bc91](https://github.com/7splay/greenroom/commit/b37bc91e2e488dc79319fa54be4d18700b2d673a))
* **auth:** sign in with SISU in a dedicated login window ([03fe236](https://github.com/7splay/greenroom/commit/03fe236e46b0a6d27011fcd52e0c88bb6494e9c3))
* **captures:** add captures grid with type and game filters ([6665722](https://github.com/7splay/greenroom/commit/66657228c26a08749685180ea61ceca885d10c33))
* **captures:** fetch clips and screenshots from mediahub ([9ff5c68](https://github.com/7splay/greenroom/commit/9ff5c68c583ce3a5488f9d98be86a6a1304a86e7))
* **captures:** paged loading and deletion with confirmation ([8921cab](https://github.com/7splay/greenroom/commit/8921cab9c5e1d4273a0e3f108b471e78b61f4ebf))
* **captures:** play, download and share captures ([15c921d](https://github.com/7splay/greenroom/commit/15c921d0d46ef205891b0e1d267ea1712ea0248c))
* **consoles:** list linked consoles with power state and storage ([f05ef3a](https://github.com/7splay/greenroom/commit/f05ef3a74c12f1674c266c1bd63534e8eafdaaf3))
* **consoles:** remote control via xccs ([888a36b](https://github.com/7splay/greenroom/commit/888a36b269c986d103fa14e1a0f475fd3faf4e62))
* **consoles:** remote install and uninstall ([3ac2130](https://github.com/7splay/greenroom/commit/3ac213088e98cca30afa9b295974c35ce71367e0))
* **core:** add private file storage and redacted debug log ([c98267e](https://github.com/7splay/greenroom/commit/c98267e950662e13f2fee367455c63b378dc3170))
* **dev:** add demo mode with sample data for UI work ([1ea58f2](https://github.com/7splay/greenroom/commit/1ea58f2b9f4841d5898c1835b613207601803f45))
* **games:** add game detail with achievements and captures ([e5cbff8](https://github.com/7splay/greenroom/commit/e5cbff865c818e94dae4bb7c1fcdf2dd86057ef0))
* **games:** add games grid and list with sort, filters and search ([5c82e98](https://github.com/7splay/greenroom/commit/5c82e986443fa8352d9e1fd0e8d40607b1bf031c))
* **games:** add helpers for tap-to-reveal secret achievements ([4e93605](https://github.com/7splay/greenroom/commit/4e93605c0efdaa031559f15b84ba71a5c49a1cd7))
* **games:** add Store prices, filters, Game Pass tiers, and live install progress ([1eb4cf9](https://github.com/7splay/greenroom/commit/1eb4cf964a80500e488066ef45f9310ac329cf1d))
* **games:** hide install for consoles that already have the game ([a923e81](https://github.com/7splay/greenroom/commit/a923e81ef8338f674f37bc0e91e1fbb5043b692e))
* **games:** library source filters, Game Pass tiers, and Store search ([999f255](https://github.com/7splay/greenroom/commit/999f255536357ecbc2ec3b74f765ebf4c85494c4))
* **games:** load title history, playtime and achievements ([24419bf](https://github.com/7splay/greenroom/commit/24419bf0d4a2254cbfc362a48ed565e7cff641c1))
* **games:** tabbed game page with paged achievements ([69a5dc5](https://github.com/7splay/greenroom/commit/69a5dc51d8ac808cd42ed7e9fea82e4d9e2233fc))
* **profile:** load gamertag, gamerscore and gamerpic ([5170079](https://github.com/7splay/greenroom/commit/5170079959c9c2352b80c84bc796c1bd5ab4b71f))
* **remote:** Remote Play window, virtual gamepad, and remappable controls ([6c726de](https://github.com/7splay/greenroom/commit/6c726de134ec17bfb5073dd55e1b710a1511b736))
* **settings:** add account, download folder and diagnostics settings ([7435501](https://github.com/7splay/greenroom/commit/7435501bfde2433dc30b14263d05b02c17090fa9))
* **ui:** add icon rail, theme, banners and controller navigation ([146a8d8](https://github.com/7splay/greenroom/commit/146a8d869251e06126e35ba645a8832a20fc5e7d))
* **ui:** flat Xbox-style design ([88cbb47](https://github.com/7splay/greenroom/commit/88cbb47663d2e60c105f0ad0f7597b464ea57f50))


### Bug Fixes

* **linux:** clear WebKit UI cache on upgrade ([a826f1a](https://github.com/7splay/greenroom/commit/a826f1a24e04ff434fd67e75c0b79c94443fce70))
* register capture, profile and games commands ([7b605ab](https://github.com/7splay/greenroom/commit/7b605ab2eeee3d07e0085a30b43f92fb56f04ca9))
* **security:** restrict the webview content security policy ([4040786](https://github.com/7splay/greenroom/commit/4040786796382378fd6b6ac79fa8c0db8a2a8333))
* **stream:** derive macOS Safari user agent from installed Safari ([0523756](https://github.com/7splay/greenroom/commit/0523756ef005baeda6f0d7a407b5aa71dfed1733))
* **ui:** center collapsed rail icons and fix settings gear symmetry ([69c9c89](https://github.com/7splay/greenroom/commit/69c9c89babaf72ce6ebe98a0977cb3de2bfb2cf7))
* **ui:** tidy console note and settings spacing ([c85c53f](https://github.com/7splay/greenroom/commit/c85c53f715671186caa5ce89126123977250a547))


### Documentation

* add per-OS build and run instructions to README ([da5337b](https://github.com/7splay/greenroom/commit/da5337bcd4d3aa6a87852a3e956dd0a51f37efc0))

## Changelog

All notable changes to this project are documented here. This file is maintained by
[release-please](https://github.com/googleapis/release-please) from
[Conventional Commits](https://www.conventionalcommits.org).
