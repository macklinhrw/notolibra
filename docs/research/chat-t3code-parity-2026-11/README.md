# Chat applet parity with T3 Code, November 2026

November 4–5, 2026. Macklin asked for the Chat applet to be audited against the latest T3 Code down to the finest detail, visuals and engine edge cases included, and brought at least to parity: "our visuals at least on par, and the primary features also very similar", fitted to our own UI library.

Upstream revision used: T3 Code main at [`67eebaca2`](https://github.com/pingdotgg/t3code/tree/67eebaca23f8f7bc46e8817434087fc9c5acf8e3) (November 5, 2026), 1,307 commits after the previous audit's `125b619` ([../chat-t3code-parity-audit.md](../chat-t3code-parity-audit.md)). Behaviour was ported, not source.

## The audits

Each lists every finding with file and line on both sides and marks what was done.

- [visuals.md](visuals.md): layout, messages, work log, composer, approvals, chat list, menus and motion.
- [features.md](features.md): client features and interaction behaviour, and T3's client fixes checked against ours.
- [engine.md](engine.md): the Codex and Claude drivers, the engine and the store, T3's server fixes since October 22, and an independent review. §6 gives every finding's final status.

What was built, round by round, is in [docs/native-chat.md](../../native-chat.md) (the dated entries of November 4 and 5); decisions are in [docs/product-design.md](../../product-design.md).

## Outcome

On the merged branch (`t3/chat-applet-t3code-parity`), every hidden chat check passes:

| Mode | Passed |
|---|---|
| `=1` | 75 |
| `composer2` | 40 |
| `composer3` | 27 |
| `claude` | 37 |
| `runtime` | 17 |
| `schedules` | 16 |
| `controls` | 39 |
| `status` | 12 |
| `limits` | 11 |
| `idlecompact` | 19 |
| `delegate` | 24 |
| `blocks` | 23 |
| `find` | 27 |
| `overflow` | 10 |
| `attachments` | 20 |
| `links` | 15 |
| `keys` | 21 |
| `titles` | 20 |
| `search` | 13 |
| `restore` | 24 |
| `unload` | 12 |
| `visuals` | 14 |
| `web` | 88 |
| `files` | 18 |
| `perf` | 81 |

Also passing: `NOTOLIBRA_DESIGN_TEST` (23), and 533 unit tests across `chat_model`, `chat_store`, `chat_runtime`, `ui`, `note_model` and `note_editor`. Chat work per frame stayed within target: opening the 1,000-turn chat is 6.6 ms, scrolling p95 0.48 ms, streaming p95 0.20 ms.

## Left

- **Inline note chips restyled as T3's** (visuals P1 24): this would change notes' chips too, so it is Macklin's call.
- **Hover-revealed actions don't fade in.** They show on hover without a tween, because a fade would need a draw-time pointer read, which the hover-performance rules forbid.
- **No 288 px cap on an opened tool group.** Find scrolls to a step by its list row and can't reach inside a nested scroller.
- **No drag from the file explorer into the composer.**
- **No Force stop button.** Stop's 10 s deadline already ends a reply and its session when an agent ignores Stop.
- **Usage page:** done November 5, 2026 (T3's page from the CLIs' transcripts, prices, limits; [native-chat.md](../../native-chat.md) → The Usage page, completed). Left out because they can't apply on one Mac: environments, Cursor and other providers, ChatGPT sharing, Claude reset credits.
- **Schedules:** the agents' schedule tools can't create run-once schedules.
- **Engine:** the minor deferred items are listed in [engine.md](engine.md) §6.
