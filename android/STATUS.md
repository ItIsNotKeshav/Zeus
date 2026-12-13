# Zeus for Android: status and handoff

Where the Android app stands, what is left, and what the next person needs to
know. Update it with every batch.

Last updated: 2026-12-13, batch 1.

## Build status

| | |
|---|---|
| Branch | `claude/project-thread-x61dip` (not on `main` yet) |
| CI | `.github/workflows/zeus-android.yml`, runs on pushes that touch `android/**` |
| Output | APK in the run's `zeus-android` artifact (arm64-v8a and x86_64) |
| Signing | Debug key until `ZEUS_ANDROID_KEYSTORE_B64`, `ZEUS_ANDROID_KEYSTORE_PASSWORD`, `ZEUS_ANDROID_KEY_ALIAS` and `ZEUS_ANDROID_KEY_PASSWORD` are set as repo secrets. With the debug key every build must replace the last one. |
| Last green build | run 48739088027 (first APK, 2026-12-11). Batch 1 build: see the latest run on the branch. |
| Tried on a phone | Batch 0 by Keshav, 2026-12-13: links, syncs, chats load, send and receive work; profile pictures did not load (fixed in batch 1). |

Nothing is tested locally: the cloud container cannot reach Google's Maven or
the Android SDK, so Gradle only ever runs in CI. The Rust engine does compile
on the host (`cargo check` in `android/core`).

## How it fits together

- `android/core`: Rust crate `zeus-core`, the same whatsapp-rust commit as
  desktop Zeus, exposed to Kotlin with UniFFI (`libzeus_core.so`). It links as
  a companion device (desktop platform, named "Zeus (phone model)").
- `android/app`: Kotlin and Jetpack Compose, package `app.zeus.android`.
  `engine/Engine.kt` is the bridge: it files what the engine reports into Room
  (`data/Db.kt`) and runs what the person asks for off the main thread.
- Kotlin bindings are generated on the host and committed at
  `app/src/main/java/app/zeus/core/zeus_core.kt`. After changing the engine's
  API run, in `android/core`:
  `cargo build --lib && cargo run --features bindgen --bin uniffi-bindgen -- generate --library target/debug/libzeus_core.so --language kotlin --config uniffi.toml --out-dir /tmp/bind`
  and copy `/tmp/bind/app/zeus/core/zeus_core.kt` over the committed one.
- Logs: `files/logs/app.log` (Kotlin, `diag/Logs.kt`) and
  `files/logs/core.log` (Rust, `core/src/logging.rs`), 1 MB each plus one
  rotated file. Digit runs of 5 or more are masked and message text is never
  logged. Settings > Help > Export logs shares a zip with both and a short
  `about.txt`. Detailed logging adds debug lines.
- Profile pictures: `engine/Avatars.kt` asks the engine for a picture's URL
  when its avatar first shows (3 at a time), keeps it in `files/avatars/`,
  and checks again after a day or when WhatsApp reports a change.
- Layout: under 600 dp wide one screen at a time; from 600 dp the chat list
  sits beside the open chat (40% in portrait, 35% in landscape, 300 to
  380/440 dp). Bubbles grow to 78% of the chat pane, 260 to 520 dp.
- Motion: `ui/theme/Theme.kt` `Motion` mirrors desktop's tokens (140, 220,
  280, 350 ms; closing at 0.7x and 0.96 scale). Use only these.

## Done

Batch 0 (2026-12-11)
- [x] Link with phone number code or QR
- [x] History sync into a local database, chat list with search and All, Unread, Groups, Archived
- [x] Chat view: text, replies, reactions, photos, videos, GIFs, stickers, voice notes, documents, deleted and edited messages, receipts, typing
- [x] Send text, replies, reactions, photos, videos, documents, voice notes
- [x] Notifications per chat with Reply and Mark as read, background connection service
- [x] Dark and Light themes, liquid glass header, composer and tab bar

Batch 1 (2026-12-13)
- [x] Profile pictures for chats, group members, notifications and your own
- [x] App and engine log files, Detailed logging switch, Export logs
- [x] Tablet and foldable layout: list beside chat, portrait and landscape, eased chat switching
- [x] Wider bubbles on big screens

## Left, in planned batches

Batch 2: messages and chats
- [ ] Message menu: Edit, Delete for me / for everyone, Forward, Copy, Star, Pin, Info
- [ ] Chat actions on long press: Pin, Mute, Archive, Mark unread, Delete
- [ ] Search inside a chat
- [ ] Link previews, YouTube and Instagram pictures
- [ ] Contact and group info screen (members, media, about)
- [ ] Older history from the phone when scrolling past the start
- [ ] Mentions (`@name`, `@all`) in groups

Batch 3: looks and privacy
- [ ] The other desktop themes (nine, light and dark) and accents
- [ ] Doodle wallpapers
- [ ] App lock and locked chats
- [ ] Message layout options (times on every message, receipt label)
- [ ] App icon choice

Batch 4: media and more
- [ ] Emoji, GIF and sticker picker; sticker favourites sync
- [ ] Polls (create, vote, results)
- [ ] In-app PDF reader, video player with speed
- [ ] Camera capture in the composer
- [ ] Starred messages, Channels
- [ ] Several accounts

Later
- [ ] Calls (needs the engine's `voip` feature, audio and camera plumbing)
- [ ] Stable release signing, a release workflow and an in-app updater
- [ ] Landing page download link

## Known gaps and notes

- A release build is signed with the debug key until the keystore secrets exist.
- Group names come from history sync only; desktop's metadata queries are not ported yet.
- Read receipts go out when a chat is open and Zeus is in front, as on desktop.
- Recommend a spare number for testing: it links as a new device like WhatsApp Web.
