TwitchAdSolutions' `vaft` for uBlock Origin, unmodified, for blocking Twitch's stream ads in the browser (`src/ad_block.rs`; native/README.md, Ad blocking). From ryanbr's fork, the maintained continuation of pixeltris/TwitchAdSolutions (archived): https://github.com/ryanbr/TwitchAdSolutions. Copyright (c) 2020-present TwitchAdSolutions Contributors. Distributed under the MIT License in `LICENSE`.

- `vaft-ublock-origin.js`: `vaft/vaft-ublock-origin.js` at commit `e4dfb26755cb440f9ec6a2430a9b131fa1de062a` (2026-08-27, vaft v68.5.7), a uBlock Origin resource: a `twitch-videoad.js text/javascript` line, then the script. The app registers it as that scriptlet with the rule `twitch.tv##+js(twitch-videoad)`, as the fork's README tells uBlock Origin users to.

Pinned on purpose: it runs on twitch.tv with the user signed in, so a new version is read before it is taken. Reviewed October 22, 2026 before vendoring: it contacts only Twitch (`gql.twitch.tv`, `usher.ttvnw.net`, Twitch's video edges), sends the Twitch authorization header it captures only to `gql.twitch.tv`, has one `eval` (of Twitch's own player worker code, as the original), and its ad-completion spoofing is off unless `localStorage.twitchAdSolutions_disableAdSpoofing` is set to false.

SHA-256 of the files as vendored:

```
6a5bedb9b4d403bd64e3cd8705a2a79957013162900d82c272fd13bb2e07affa  vaft-ublock-origin.js
62c5fa75815deec0e43c22a4aec455195d7e6eedf8b0265ce4d2bcdb3161316d  LICENSE
```

To update: read the fork's CHANGELOG and diff the new `vaft/vaft-ublock-origin.js` against this one (network endpoints, `eval`, what is sent where), replace the file, update the commit, version and hashes here, and check a live channel (native/README.md, Ad blocking).
