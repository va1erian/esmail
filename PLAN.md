# Plan

Current design and roadmap for esmail, an IMAP/SMTP mail client with a native
Windows frontend (the egui frontend moved to
[va1erian/esmail-egui](https://github.com/va1erian/esmail-egui)).
[HANDOFF.md](HANDOFF.md) is the how-to-work guide; this file is what exists,
why, and what is left. Open work is tracked as GitHub issues
(`va1erian/esmail`).

## Architecture

The crates in the workspace:

- **`crates/esmail`** — the egui-free core: `imap.rs` (IMAP actor plus a
  second body-worker connection), `idle_watch.rs` (IMAP IDLE push), `smtp.rs`,
  `compose.rs`, `db.rs` (SQLite cache + FTS5), `search_query.rs`, `render.rs`
  (parse -> sanitize with `ammonia` -> resolve `cid:`), `config.rs`/`secrets.rs`
  (TOML config, passwords in the OS keyring), `app/` (the frontend-agnostic
  `AppCore` model), `notify.rs` + `platform/` (Windows toasts + tray),
  `uninstall.rs` (the installer's `--purge-data`), and `emoji.rs` (Twemoji
  segmentation; the artwork is decoded in the frontend).
- **`crates/esmail-win32`** — the native Windows frontend on
  [win32ui](https://github.com/va1erian/win32ui): a 3-pane window, compose,
  Drafts/Outbox, accounts/settings, tray + notifications, in `src/app/` over
  the reusable widgets and `core_glue/` adapters. The reading pane's engine is
  a build-time feature behind `src/app/body_view/`: `view-lazywebview` (the
  default) or `view-blitz`, exactly one.
- **lazywebview** — the default message-body engine:
  [`win32ui-webview`](https://github.com/va1erian/lazywebview), a git
  dependency pinned to a commit. Its `lazywebview` crate lays HTML out into a
  display list on a worker thread; the win32ui control replays it with
  Direct2D/DirectWrite, scrolls, selects and copies. It only reports clicks
  on web, mail and `tel:` links, so `body_view` carries esMail's own
  `esmail-attachment:`/`esmail-reconnect:` links (only those in the header
  block or notice it wrote) through it behind a random per-page `tel:` prefix
  until the host can vet schemes itself; a click on any other scheme is
  dropped without the "Blocked a link" status Blitz gave.
- **`crates/blitz-view-d2d`** — the previous message-body webview, built with
  `--no-default-features --features view-blitz` for A/B comparison:
  [Blitz](https://github.com/DioxusLabs/blitz) lays the page out and
  rasterises it on an engine thread in 512-device-pixel tiles, which the
  win32ui widget scrolls as Direct2D bitmaps. JS-less by design: no legitimate
  mail client executes JS in email. Its `compare` example hosts it or
  litehtml in one harness (`--bench` times scrolling).
- **`crates/litehtml-view-d2d`** — the previous webview,
  [litehtml](https://github.com/va1erian/litehtml-rs) layout painted with
  Direct2D/DirectWrite through win32ui. Same API; kept for comparison.
- **`vendor/blitz-dom`** — blitz-dom 0.3.0-beta.2 with esMail's layout fixes
  for mail tables, applied through `[patch.crates-io]`; see its
  `ESMAIL-PATCHES.md`. Drop it once upstream carries them.
- **`crates/esmail-xui`** — an early port of the frontend to
  [xui](https://github.com/va1erian/xui) on its Direct2D backend, started from
  the LazyOS Mail window, with message bodies drawn by Blitz (`xui-blitz`)
  instead of litehtml. Read path, compose and account setup only; the
  `blitz_view` example is its counterpart of `litehtml-view-d2d`'s `view`.
- **`crates/mail-mock-server`** — an in-process IMAP + SMTP server with a
  throwaway TLS CA, used by `crates/esmail/tests/imap_smtp_integration.rs`.

### Webview rendering

`BlitzHtmlView` owns an engine thread holding the (`!Send`) Blitz document.
The UI thread sends commands (load, viewport, tiles wanted, selection) and
paints the tiles it gets back.

- Output is stamped with the page it is for; `load()` drops everything older.
  A tile also carries the layout it was drawn for: a new layout (or selection)
  leaves the old tiles on screen until their replacements arrive.
- Tiles are requested nearest the viewport first, below before above, up to a
  48 MB budget; the visible ones upload at once, the rest one per frame.
- The document is built at the view's real width, and built again when the
  width changes: Blitz does not rebuild table boxes a `@media` rule restyles.
- Remote images go through the host's `ImageFetcher` on four fetch threads,
  cached per page; with no fetcher nothing remote is requested. `data:` URLs
  (esMail's inlined `cid:` parts) are decoded in place. The sanitiser has
  already removed style sheet links and `@import`, so nothing remote blocks
  the first paint.
- Links: a `LinkTable` (`href` + client rectangles of every anchor) answers
  clicks and the hand cursor on the UI thread. Selection runs on the engine
  through Blitz's selection API, which paints the highlight; the selected text
  comes back with each layout for Ctrl+C.
- Fonts: the system's, with Segoe UI Symbol added to the Latin and
  script-neutral fallbacks (fontique's per-script fallback misses arrows and
  dingbats).
- litehtml-view-d2d: a litehtml `Document` borrows the container and cannot be
  stored, so it is built, used and dropped inside one worker call; selection
  and links are geometry tables recorded during the render pass.
- Layout speed depends on litehtml-rs `master` (table-cell measurement
  memoization; without it layout is exponential in table nesting depth). Do
  not pin `Cargo.toml` to an older commit.
- Measuring: [docs/PERFORMANCE.md](docs/PERFORMANCE.md). Real-world test mail lives in
  `crates/esmail/tests/fixtures/` (redact first; see the README there).

### Mail client

- **Sessions:** `ImapActor` owns the primary session (headers, mailboxes); a
  second worker connection serves `FetchBody`/`BulkDownload`; a third does
  IDLE. Requests carry a `req_id` and stale replies are dropped. Errors clear
  the session and reconnect with backoff.
- **Cache:** `mailboxes`/`messages`/`bodies` tables, LRU-capped bodies, FTS5
  search behind a small query DSL. `sync_decision` (UIDVALIDITY/UIDNEXT)
  drives incremental header fetch.
- **Reading:** sanitized HTML, remote content blocked until "Load remote
  images" (or "Always load from <sender>", kept in `config.toml`), attachment
  chips (save/open), inline `style=` via a property allowlist, Export... to
  `.eml`, flags, delete/archive, collapsible mailbox tree with special-use
  folders (fold state kept in `esmail-win32`'s `win32-settings.toml`),
  multi-select, keyboard shortcuts. The message list draws each row by hand
  (`message_list/` in `esmail-win32`): unread rows get an accent bar and a
  strong sender, read rows are dimmed.
- **Composing:** plain-text compose with Reply/Reply All/Forward, attachments,
  SMTP via `lettre`, `APPEND` to the server's Sent folder.
- **Polish:** error banners, dark/light/system theme, window geometry
  persistence, provider-table first-run autofill.
- **Notifications (Windows only):** tray icon, new-mail toasts, polled every
  60 s and woken immediately by IDLE pushes.
- **Auth:** password / app-password, plus "Sign in with Google" for Gmail:
  OAuth2 (PKCE, loopback redirect) and SASL `XOAUTH2` over IMAP, IDLE and
  SMTP, with the refresh token in the OS keyring (`oauth.rs`, `auth.rs`).
  It needs an OAuth client id the user registers themselves and enters under
  Settings (or env vars / `config.toml`, see README). Outlook
  still needs an app password; Google refresh tokens are not revoked on
  "forget account".

## Open work

| # | What |
|---|---|
| #32 | Umbrella: render-time breakdown and the path to sub-second |
| #50 | Google sign-in follow-ups: client secret storage, revoke on forget, other providers (7-day expiry warning landed as #71) |
| #54 | Sign the Windows executable and installer to avoid the SmartScreen warning |
| #60 | Sync/search: offline mode, UID paging, indexing, server-side `UID SEARCH` (unapplied filters landed as #69) |
| #61 | Reading: partial (`BODYSTRUCTURE`) fetch, batched flag/move; IDLE staying INBOX-only is a deliberate choice for now (search-cache attachments landed as #68) |
| #63 | Notifications: real AUMID, settings, verification on a real machine (click-to-open landed) |
| #83-#89 | Rich-text compose series — deferred, not required for basic use |

Landed since the table was last trimmed: the native Windows frontend reached
parity with the egui one across iterations 1-7 (toolbar, login/accounts,
compose, system theme, attachments, links, multi-account, tray/notifications,
trusted senders, Drafts/Outbox, auth banners, Settings, Download All, folder
folds), and the egui frontend moved to its own repository.

## Risks

- `panic = "abort"` in release: an `expect` anywhere kills the app.
- Windows long paths break `link.exe`/`cl.exe` in deep worktree `target/`
  directories; use a short `CARGO_TARGET_DIR` (see docs/PERFORMANCE.md).
