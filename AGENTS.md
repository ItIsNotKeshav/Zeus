# Zeus agent guide

Zeus is a fork of ZapFast, a small native WhatsApp client: Rust, egui, and
[whatsapp-rust](https://github.com/oxidezap/whatsapp-rust) for the protocol.
It ships as Zeus (`src/brand.rs`), installed beside ZapFast, and updates from
`ItIsNotKeshav/Zeus` releases. This file holds what applies to every task;
the area guides below hold the rest.

## Product boundaries

- Keep it a small native client. No browser engine, no telemetry, no
  hosted backend, no ZapFast-operated account system. Features never send
  message content to a third party.
- No automation, ever. ZapFast is for a person reading and writing their
  own chats by hand. It will not have bots, an MCP server, or any API,
  command-line, plugin or scripting interface that reads, exports or sends
  messages for another program, nor scheduled, bulk or automatic replies.
  WhatsApp's terms forbid automated use, and it bans accounts for it, so such
  a feature would put every user's account at risk. Opening a chat from a
  link or `zapfast <number>`, which only shows the chat to the person, is
  not automation.
- Do not copy dependency source into this repository. For a dependency fix,
  use a fork under `github.com/crmne/` pinned to a commit and contribute the
  fix upstream; egui, winit and rodio already come from such
  forks. Only the maintainer creates those forks; in a contributor's pull
  request, send the fix upstream and ask for it to be carried. Use the fork
  until a release includes the fix. The maintainer has explicitly approved
  pinned commits from `github.com/oxidezap/whatsapp-rust` once our carried
  fixes have merged upstream. This fork (Zeus) carries its own egui fork,
  `github.com/pratyakshm/egui` (branch `zeus-idle-gpu`, cut from crmne/egui
  apps-0.36.2), for the macOS idle GPU release; every egui crate pins the
  same commit of it. It also carries `github.com/pratyakshm/openh264-rs`
  (branch `ltr-reorder-fix`, cut from `ralfbiedert/openh264-rs` `v0.9.9`
  with `cisco/openh264#3954` for iPhone/iPad CABAC long-term reference
  decoding). Never point a dependency at any other fork
  or source: `.github/scripts/check-dependency-sources.py` fails CI on one.
- Screenshots, captures, comparison pages and recordings made for a review
  go in the pull request, never the repository:
  `.github/scripts/check-review-evidence.py` fails CI on any file under
  `docs/assets/`, or image or video elsewhere under `docs/`, that no page,
  top-level file or packaging metadata uses.
- The protocol comes from whatsapp-rust. Do not reimplement pieces of it
  here, and do not advertise a capability merely because a protobuf field
  for it exists.
- Do not broaden a task into adjacent features or a general refactor.
  Preserve existing user behaviour unless the task changes it.
- Current limitations are not product exclusions. Before marking a report
  out of scope, identify the explicit boundary it conflicts with and check
  the relevant implementation and reported version. A missing feature,
  download limit, or stale guide does not establish a permanent boundary.

## Privacy

- The user's archive is personal data. Do not read chat rows, message
  bodies, contacts, or other user content out of `archive.db` or any
  exported log, not even read-only. Schema, column existence, and row
  counts are fine. When a task needs the user's data, hand them the query
  and let them report back.
- Never log message contents, phone numbers, keys, or QR payloads at a
  level that ships: the log file is attached to bug reports. Treat existing
  captures of them the same way.

## Architecture gotchas

- `src/ui/` draws and pushes `model::Action`s; `src/app.rs` applies them
  after the frame. A view changes nothing beyond its own fields.
- `src/backend.rs` is the window's handle to a per-account tokio runtime
  (`src/backend/worker.rs`), which owns the whatsapp-rust `Bot`, the archive,
  downloads and profile pictures. They talk only through `Command` and `Event`;
  every event wakes the window through `Waker`.
- Accounts are isolated: own folders under `state/accounts/<id>/` and
  `cache/accounts/<id>/`, own SQLCipher key. Never mix them. `ChatId` is
  unique only inside one account, so notifications, tray clicks and search
  hits carry an `AccountId`.
- Views never touch a protobuf: the worker translates into `src/model.rs`
  types in `classify()` and `parse_conversation()`.
- Chat ids are canonical strings (a `@lid` chat is filed under its phone
  number once known). Pass anything arriving as a `Jid` through
  `Worker::canonical`.
- mimalloc is the global allocator because the system allocator keeps the
  high-water mark of transient peaks (history sync, image decode).
- Platform code goes behind `cfg`; a change for one platform must keep the
  other two compiling.

## Area guides

Read the guide for the area before changing it:

| Guide | Covers |
| --- | --- |
| [agents/app-shell.md](agents/app-shell.md) | accounts and navigation, experimental features, window, tray, frame, Wayland, macOS Metal and GPU idle, themes, icons, updates, app lock, scrolling |
| [agents/sync.md](agents/sync.md) | archive, history, deletes, favorites, interactive messages, polls, groups, mentions, downloads, receipts, read state, scheduled reminders |
| [agents/calls.md](agents/calls.md) | 1:1 and group calls, call audio and echo cancelling, camera and video rate, picture in picture |
| [agents/media.md](agents/media.md) | markup and emoji, stickers and GIFs, MP4 and video playback, voice messages, audio output |
| [agents/egui.md](agents/egui.md) | text selection and copy, egui pitfalls already hit (keys, layouts, bubbles, menus) |
| [agents/windows.md](agents/windows.md) | building, previewing and trying Zeus on the maintainer's Windows PC |
| [agents/releasing.md](agents/releasing.md) | releasing Zeus, full checks, upstream ZapFast's release process |
| [agents/disk-use.md](agents/disk-use.md) | mbx, target directories, cache cleanup |

Graphify (workspace `keshav-s-workspace`, repository `ItIsNotKeshav/Zeus`)
indexes this repository as a code graph. When connected (`set_workspace`
if needed), use it before editing: `query_graph`, `graphify_find`,
`graphify_callers`/`callees`, `graphify_impact` or `impact_and_risk`, and
`graphify_tests_for`. It is a snapshot of one commit; fall
back to grep when it looks stale or for literal strings.

## Definition of done

- No tests or checks on the maintainer's machine (`cargo test`, `clippy`,
  `doc`, `fmt --check`): they take 15 to 20 minutes and can run out of
  memory. Push and let GitHub CI (`ci.yml`) run them; fix failures forward.
  Compile only to try a change. The full suite runs locally only before a
  release (agents/releasing.md).
- Add focused tests for changed behaviour. Extend the `demo` sample
  (`src/demo.rs`) when adding a new kind of content or state, and look at
  the result with `--demo-shot` (the `verify` skill does this).
- Update the docs site (`docs/`) when user-visible behaviour, settings,
  files, or network access changes. The README stays a short pointer.
- Do not weaken a lint, delete a test, or add an `allow` to pass checks
  without saying why the rule does not apply.
- Report platform coverage honestly: what ran, and what was only compiled.
- No em dashes in user-facing writing (release notes, UI text, agent
  replies).

## Branches

- Trunk-based: commit straight to `main`, one topic per commit, each one
  compiling. No branches unless the maintainer asks. Pull requests are for
  outside contributors, squashed into one commit with credit kept.
- Keep `main` linear: no merge commits, fast-forward-only pulls, rebase
  unpublished commits, and check no merge commit is in a push. Rewriting published history needs the maintainer's
  approval, an exact force-with-lease guard and a recovery ref.
- Every release tags a commit already on `origin/main`. Release branches
  only for an explicitly requested backport; otherwise fix forward on `main`.

## Releasing Zeus

Only when the maintainer asks ("release it", "ship an update"). Steps,
signing and checks are in [agents/releasing.md](agents/releasing.md).

<!-- github-automation: pull-requests -->
## Pull requests

This section is maintained account-wide by
[crmne/github-automation](https://github.com/crmne/github-automation) and is
replaced when that policy changes. Do not edit it here. If it does not fit this
repository, say so in a review or issue, and put repository-specific rules in a
separate section, which takes precedence.

Review evidence stays out of the repository. Before-and-after screenshots,
captures, comparison pages, recordings, and anything else made to show
reviewers a change go in the pull request description or its comments: attach
the files there, or link a page published elsewhere. Only media the project
itself uses, such as documentation figures, release-note images, and app
assets, belongs in the repository.

Dependencies come from their package registry, such as crates.io, RubyGems, or
npm, or from repositories the maintainer controls, under `github.com/crmne/`
or this repository's own organization. A git dependency, or a patch, override,
or replace entry, may point only at such a repository, and adding or changing
one needs the maintainer's explicit approval. Never point a dependency at a
contributor's fork or any other source the maintainer does not control. When a
dependency needs a fix, send it upstream and ask the maintainer to carry it in
a fork they control until a release includes it.

Reviewers treat either problem in a pull request as a blocker.
<!-- /github-automation: pull-requests -->
