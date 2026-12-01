TwitchAdSolutions' `vaft` for uBlock Origin, unmodified, for blocking Twitch's stream ads in the browser (`src/ad_block.rs`; native/README.md, Ad blocking). From Helli24's active fork of ryanbr/TwitchAdSolutions (itself the continuation of archived pixeltris/TwitchAdSolutions): https://github.com/Helli24/TwitchAdSolutions. Copyright (c) 2020-present TwitchAdSolutions Contributors. Distributed under the MIT License in `LICENSE`.

- `vaft-ublock-origin.js`: `vaft/vaft-ublock-origin.js` at commit `b803a94d682526604555830e23740b6b1de62780` (2026-11-13, vaft v68.12.1 / script v110), a uBlock Origin resource: a `twitch-videoad.js text/javascript` line, then the script. The app registers it as that scriptlet with the rule `twitch.tv##+js(twitch-videoad)`, as the fork's README tells uBlock Origin users to.

Pinned on purpose: it runs on twitch.tv with the user signed in, so a new version is read before it is taken. Reviewed November 22, 2026 before updating from ryanbr v68.5.7: it still contacts only Twitch (`gql.twitch.tv`, `usher.ttvnw.net`, Twitch's video edges), sends the Twitch authorization header it captures only to `gql.twitch.tv`, has one `eval` (of Twitch's own player worker code, as the original), keeps ad-completion spoofing off unless `localStorage.twitchAdSolutions_disableAdSpoofing` is set to false, and adds one rate-limited `location.reload()` (at most once per 10 minutes per tab via `sessionStorage`) if Twitch's video worker started before `vaft` hooked `window.Worker`. Fixes over v68.5.7: single-timer `visibilitychange` buffer monitor (prevents multiplying polling chains on tab returns, ryanbr/TwitchAdSolutions#267), backup media-sequence alignment (`AlignBackupSequence`, avoids 10–30 s freezes at ad start), preserving paused streams past 30 min in `pruneStreamInfos`, error `#1000`–`#4000` recovery on paused players after a reload, 360p-first backup selection (`LowQualityFirst`), and ad-watchdog diagnostics.

SHA-256 of the files as vendored:

```
879a43f5f58e1a59d2de315a85ccbf73e2ffab4e24f3e411cdf7b83b93895709  vaft-ublock-origin.js
62c5fa75815deec0e43c22a4aec455195d7e6eedf8b0265ce4d2bcdb3161316d  LICENSE
```

To update: read the fork's CHANGELOG and diff the new `vaft/vaft-ublock-origin.js` against this one (network endpoints, `eval`, what is sent where), replace the file, update the commit, version and hashes here, and check a live channel (native/README.md, Ad blocking).
