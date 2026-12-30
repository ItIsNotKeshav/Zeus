---
title: Settings & Files
description: Settings and paths for the archive, configuration, caches, and logs.
nav_order: 0
---

## File locations

Zeus follows each platform's conventions. Each linked number has its own
folder, `<id>` below, so files, caches, and keys never mix between numbers.
On Linux:

| What | Where | Notes |
| --- | --- | --- |
| Settings | `~/.config/zapfast/settings.json` | JSON, safe to edit; the app lock password and the locked-chats code are kept only as salted verifiers |
| Account list | `~/.config/zapfast/accounts.json` | Which numbers are linked here and which one is showing |
| Session keys | `~/.local/state/zapfast/accounts/<id>/session.db` | Deleting it unlinks that number |
| Message archive | `~/.local/state/zapfast/accounts/<id>/archive.db` | Encrypted; the only copy of history WhatsApp will not send again |
| Per-number settings | `~/.local/state/zapfast/accounts/<id>/settings.json` | Notifications, typing, automatic downloads, background history, the last open chat, the chat-list chip or label, and the wallpapers |
| Stickers and packs | `~/.local/state/zapfast/accounts/<id>/stickers/` | Plain WebP files; each pack is a folder |
| Wallpaper image | `~/.local/state/zapfast/accounts/<id>/wallpaper.jpg` | Copy of the chosen picture (or `.png`, `.webp`, `.gif`) |
| Chat wallpapers | `~/.local/state/zapfast/accounts/<id>/chat-wallpapers/` | Copies of pictures chosen for single chats, named by a hash of the chat |
| Attachments, avatars | `~/.cache/zapfast/accounts/<id>/` | Safe to delete; available files download again when viewed |
| Last run's log | `~/.local/state/zapfast/zapfast.log` | `--verbose` for more |
| The run before's log | `~/.local/state/zapfast/zapfast.previous.log` | Kept for one more start |
| Crash log | `~/.local/state/zapfast/panic.log` | Safe to delete |

Back up the archive if you need its history. WhatsApp sends only recent
history to a new device, although Zeus can request some older messages from
the phone. Clearing the media cache makes Zeus download attachments again.
A sticker sent or received many times takes its space in the cache only once,
and stays until the last message that uses it is deleted.
A message deleted for everyone, or deleted for you, takes its downloaded file
out of the media cache, unless another message uses the same file; a deleted
for everyone message also keeps no copy of its original in the archive. Files
in a download folder you chose stay.
Expired attachments may still be available through the phone.
**Settings > Storage > Storage used** shows how much space the account on
screen has in its media cache, split into images, videos and GIFs, stickers, and other
files. **Clear…** there deletes that account's cached attachments after asking:
its messages, its other caches, and the other accounts' files stay, and so do
files in a download folder you chose.
**Settings > Storage > Change…** sends new downloads to another folder, leaving
earlier ones in place. There, documents keep the name they were sent with; a
file already in the folder is never replaced, and the download becomes
`name (1).pdf`, `name (2).pdf`, and so on. Characters a file system refuses
become `_`.

On macOS, settings, state, and the logs are in
`~/Library/Application Support/me.paolino.zapfast` and the caches in
`~/Library/Caches/me.paolino.zapfast`. On Windows, settings are in
`%APPDATA%\paolino\zapfast\config`, state and the logs in
`%LOCALAPPDATA%\paolino\zapfast\data`, and the caches in
`%LOCALAPPDATA%\paolino\zapfast\cache`.

`--profile <folder>` keeps everything in that folder instead (`config`,
`state`, `cache` and `run` under it), with its own keyring key and its own
running copy, so a second build can run beside the installed one. It links as
a separate device: scan its code from the phone as for a new computer.

On first start, Zeus moves the corresponding `fastsapp` directories (or
`fastwhatsapp` from earlier versions), including the session, archive, saved
stickers, and window state. Existing Zeus directories are never overwritten.
Quit FastsApp first; launching Zeus while it is running brings the existing
window forward. A single-number setup from before 0.19 moves into
`accounts/1/` on first start, keyring key included; if that cannot finish (a
locked keyring, or a folder already in the way), Zeus stops without moving
anything and says why in its log.

On Linux and macOS, Zeus restricts its configuration, state, and cache
directories to your user (`0700`) and stops at startup if it cannot. Windows
uses the permissions inherited from your user profile.

## Archive encryption

The message archive is a SQLCipher database. Its key is a random 256-bit
secret in the OS credential store: Secret Service on Linux (GNOME Keyring, or
KeePassXC with Secret Service enabled), Keychain on macOS, or Windows
Credential Manager. Back up both the archive and its keyring entry: copying
only `archive.db` to another computer is not enough.

If the keyring is locked or unavailable, unlock it and click **Retry**;
Zeus keeps the archive intact and waits before connecting. It never saves
a replacement plaintext archive.

A missing key is different from a locked keyring. Restore the original
credential store or profile location if you can. Deleting the archive or
creating new credentials will not help: neither can decrypt the existing
archive. If the key cannot come back, **Start over…** renames the unreadable
archive to `archive-unreadable-<date>.db`, forgets the linked session, and
shows the linking screen; linking again brings recent history back from your
phone. Remove the old Zeus entry under **Linked devices** on the phone
afterwards.

Only the archive and its SQLite journal are encrypted. Session keys,
downloaded media, profile pictures, stickers, and settings are ordinary files;
use full-disk encryption for those, and for swap and backups. Keyring
unlocking does not protect against software running as you while you are
logged in.

When asking for help, report the OS, the app version, whether the profile was
moved or restored, and the error text with personal paths removed. Never
attach the archive, keys, or full logs from older releases.

## Settings

Changes on the Settings page are saved to `settings.json` immediately.

The column on the left lists the categories. At the top is a search field
(`Ctrl+F`, Command+F on macOS). Under it is a card for the account on screen:
your picture, your name, your phone number, and a chevron. Click the card to
open the Account page; Account has no row of its own in the list. The
categories are listed under the card. Search
finds a setting by its name or description, in the interface language or in
English.

The page beside that column has a slightly greyer background. Each group of
rows sits in its own white rounded card.

**Appearance**

- The first card is the theme. At the top is a small conversation, drawn in
  the colours chosen in the card, so every change shows before you leave
  Settings. Under it the themes are tiles that scroll sideways: **Zeus**
  (monochrome glass), **WhatsApp**, and **Messages**, which draws bubbles
  shaped, spaced and coloured as Messages on the Mac draws them (yours in
  iMessage blue, shading deeper down the window) and the Mac's system blue
  for buttons and the selected chat. It also follows the Mac in what stands
  without a bubble (photos, and up to three emoji sent alone), in where a
  reply's quote goes (above the bubble, joined to it by a line), in
  reactions, which sit on the bubble's top corner, and in the chat's picture
  and name, centred in the header. The other themes are **Vercel**,
  **Catppuccin**, **Dracula**, **Nord**, **Gruvbox** and **Solarized**,
  palettes from
  [Agent Orchestrator](https://github.com/OrchestratorInc/agent-orchestrator).
  Each theme has a light and a dark version. Under the tiles is a row of
  accent colours, and a multicolour button that opens the colour wheel. The
  accent applies on top of any theme, so a theme and an accent are used
  together. **Accent** is the theme's own, or red, orange, yellow, green,
  teal, blue, purple or pink, for buttons, switches, links, ticks and your
  own bubbles. In a light mode a bright accent is darkened until it reads on
  white. The colour wheel picks an accent of your own: its centre is the
  theme's own accent, the angle is the hue and the distance from the centre
  is the strength.
- The card below holds the iMessage style, the mode, Glass and the wallpaper
  tint. **iMessage style** lays chats out as the Messages theme does, with
  tailed bubbles, the picture and name centred in the header, replies joined
  to what they answer by a line, and reactions on the bubble's corner, while
  the colours, the chat list and the wallpaper stay the theme's own. It is
  off by default, works with every theme and accent, and is always on in the
  Messages theme. **Mode** is
  **Auto**, **Light** or **Dark**; Auto follows the operating system's
  appearance (on Linux, the desktop portal's, and Omarchy's colours with the
  Zeus look). **Glass**: every theme but WhatsApp draws glass: a frosted
  header that messages scroll under, a frosted message field, and the
  desktop through the sidebar and conversation where the platform offers a
  material: AppKit's on macOS, Mica on Windows 11 22H2 and later, and
  Hyprland's blur on Linux. Elsewhere, including other Linux desktops, the
  window is opaque in the theme's colours. Turning Glass off makes every one
  of those surfaces solid at once; turning it on again shows the desktop
  through a window opened after the change. On macOS, which Zeus draws with
  Metal to hold less memory, the header and message field are always solid,
  and Glass decides only whether the desktop shows through the Messages
  theme's window. **Tint the wallpaper** washes the chat wallpaper with the
  accent.
- **Always show time**: the time and ticks inside every message, as
  WhatsApp shows them. Off (the default), messages carry no time of their
  own: hovering a message shows when it was sent, and **Message info** has
  it too. The newest message says its time under it, unless it came within
  two minutes of the one before. After a pause of 15 minutes or more, a
  line in the middle of the chat says when the messages under it began.
  **Delivered** and **Read** sit under your message, not in it; click one
  for **Message info**.
- **Christmas and New Year**: at the top of Settings from 1 December to 7
  January, and on unless you turn it off. A little snow falls just above
  the message field and settles on it, and the Classic doodles turn festive. Drag the snow to roll a snowball; lift one onto another, and three
  make a snowman. Throw one and it bursts, click a snowman and it waves. From
  27 December it wears a party hat, a click sends up fireworks, and midnight
  on New Year's Eve has its own. The snow stops 20 seconds after you last
  touched the window, and in the background, so it uses nothing while Zeus is
  idle. With **Motion** reduced it lies still.
- **Snowmen in direct chats** and **Snowmen in groups**: under the switch above,
  each off unless you turn it on. People in the open chat get a small snowman on
  the message field, with a scarf in the colour of their name; point at one to
  see whose it is. When someone writes, theirs throws a snowball. A reply throws it
  at the snowman of the person it answers and knocks it down; each message that
  person writes next puts one of its three balls back, and until it is whole it
  breaks nobody else's. Another chat or a restart starts whole. In a direct chat you stand on the
  left, and the other person on the right while they are online; theirs melts
  once they are not. WhatsApp does not say who is online in a group, nor of
  people who hide it, so there it goes by who is typing or wrote in the last 5
  minutes, and Zeus does not ask WhatsApp about anyone. In a direct chat what you
  write counts too, so both stand while you text back and forth. **Most snowmen at once**
  is 2 to 5 in a group, yours included; the latest to write come first. In the
  background, and with **Motion** reduced, no snowballs are thrown.
- **Wallpaper**: WhatsApp's light and dark chat wallpaper colours, with or
  without doodles. **Doodle colour** is **Gray**, **Accent** (the app accent),
  or **Custom** (a colour from its own colour map, which does not change the
  app accent; the colour wheel above still sets the app accent). A chat can
  have a picture of its own instead: **Set chat wallpaper…** in the chat's
  **⋯** menu picks it, and **Remove chat wallpaper** goes back to this one.
- **App icon**: pick one of 14 tiles (all free). It changes the icon of the
  running app (the Dock tile, window, tray and taskbar), not the installed
  file Finder or your launcher shows, so a Dock or taskbar pin shows the
  installed icon again while Zeus is not running. The macOS menu-bar item
  keeps its monochrome shape.
- **Motion**: how much the interface moves. **Auto** (the default) follows
  the system's reduce-motion setting (Reduce motion on macOS, Animation
  effects on Windows, Animations on GNOME or the desktop portal's reduced
  motion on Linux) and holds still while a screen reader is attached.
  **Full** plays every animation whatever the system asks. **Reduced** lands
  every change at once: panels, bubbles and lists appear in place without
  sliding, growing or fading. Spinners and typing dots still move, since
  they show that something is happening.
- **Zoom**: interface scale, also `Ctrl+Plus`, `Ctrl+Minus` and `Ctrl+0`.
- **Language**: the interface language, or **Auto** to follow the system.
  Brazilian Portuguese, German, Spanish, Italian, French, Russian, Simplified
  Chinese, Traditional Chinese, Turkish, and Indonesian are available; otherwise English.
  Message contents, names, and logs are never translated.

**Chats**

- **Open the last chat**: off by default. When on, quitting completely and
  opening Zeus again reopens the chat that was open, for each number on its own. When off,
  Zeus starts on the chat list with no chat open. Hiding the window still
  shows the chat that was already open.
- **Shortcut to send message**: **Enter to send**, or **Ctrl+Enter to send**
  (Command+Enter on macOS), where Enter adds a line.
- **Spell check**: **English (US)**, **English (UK)**, or **Off**. Until you
  pick one it follows your system: English (US) for the United States or no
  region, English (UK) for other English regions such as India or Australia.
  When enabled, suggestions appear after you pause at the end of a
  misspelled word in the main composer. Words added with **Add to
  dictionary** are saved in the settings file as
  `spelling_words`.
- **Mention people with**: **@ only**, or `@` plus `/`, `+`, `#` or `&` to
  open a group's member list. The extra key counts at the start of the
  message or after a space; the message goes out with a normal mention.
- **Download files automatically**: attachments up to 64 MiB download as they
  come into view. When off, click one to download it. Visible stickers still
  download automatically. Larger attachments download only when clicked.
- **Fetch older history**: off by default, and set for
  each number. When on, Zeus asks the phone for older messages without you
  scrolling: the open chat first, then pinned chats and the ten most recently
  active ones (never channels). It sends at most one request every twenty
  seconds, and only while no other history request is waiting. Each chat is
  asked for at most five pages each time Zeus runs, and a chat the phone
  does not answer goes to the back of the queue. Pages fetched this way go into
  the archive without moving the view. A chat the phone says has nothing older
  is not asked again.
- **Keep chats archived**: on by default. When off, a new message, received or
  sent, brings an archived chat back to the list. Applies to all accounts here
  whose phone has not sent its own **Keep chats archived**; once a phone has,
  Zeus follows the phone for that account. It does not change the phone's
  setting.
- **Pause other media while recording or playing**: pause music and videos in
  other apps while you record, or while a voice message, audio, or video plays
  with sound, and resume them afterwards. Linux and Windows only.
- **Locked chats code**: the local code that opens the **Locked** tab. It hides
  chats and adds no encryption beyond the encrypted message archive.

*Touchpad swipes*, a fold at the end of Chats, chooses what each of the four
swipes does.

**Notifications**

- **Desktop notifications**: for chats you are not looking at. Muted chats stay
  quiet.
- **Show message content in notifications**: on by default. When off, every
  notification says only "New message" from Zeus, without the chat, the
  sender, the text, or a picture, as behind the app lock, and plays only the
  message sound. Clicking one still opens the message. Applies to every
  account.
- **Message sound** and **Mention sound**: Pidgin's sounds, the system sound,
  none, or an audio file. On macOS, Pidgin's sounds and the system sound play
  with the notification, so Do Not Disturb, Focus, and the notification
  settings for Zeus silence them; an audio file of your own plays
  regardless.
- **Play sounds for group messages**: when off, only mentions and replies to
  you make a sound in groups.
- **Fewer notifications** holds **Notification cooldown** (one sound when many
  messages arrive at once) and **Limit repeat notifications**. **Limit repeat
  notifications** is off by default. Choose **Direct messages**, **Groups**,
  or **Direct messages and groups**. A limited chat sends one notification
  (and its sound), then stays quiet for 10 minutes. Reading the chat, here or
  on another device, starts over. In groups, a mention of you or a reply to
  you always notifies. Settings for this account.

**Calls and voice**

- **Microphone**: the input device calls and voice messages use. **System
  default** follows your system's choice. A picked microphone that is not
  connected is named here, and calls and recordings use the system default
  until it is back. The refresh button looks for devices again. Applies to
  every account.
- **Check your microphone**: listens to the picked microphone for up to 30
  seconds and shows how loud it hears you. Nothing is recorded or sent, and
  the check is not available during a call.
- **Camera**: the camera video calls open. **First camera** opens the first
  one your system lists. A picked camera is found again by its name, so it
  stays picked when other cameras are plugged in or out; while it is not
  connected it is named here and calls use the first camera. The refresh
  button looks for cameras again. Applies to every account.
- **Check your camera**: **Preview** opens a live, mirrored picture from the
  picked camera. Only you see it, and nothing is recorded or sent. It stops
  when you press **Stop**, leave Settings, hide or minimize the window, lock
  Zeus, or a call starts, and by itself after two minutes. It is not
  available during a call. If the camera cannot be opened, the preview says
  why: no camera found, the system's privacy settings, or another app using
  it.
- **Push to talk**: off by default. During calls the microphone stays silent
  until you hold the push to talk key, or the talk button above the call
  controls. The other side is not told, as it is with mute, and mute still
  wins over a held key.
- **Push to talk key**: Space by default. Click the button and press the key
  to use; Escape cancels. The key works while Zeus is the window in
  front. On the call screen any key works; with the call screen put aside and
  a message being typed, only the F keys and Insert do, so other keys still
  type.

**Account**

The account block edits your WhatsApp name, About, and picture, and
unlinks this computer. Below it, **Privacy**:

- **Show when you are typing**: send typing and recording state.
- **App lock**: hide Zeus behind a password. See [App lock](#app-lock).
- **Who can see my info** holds **Last seen**, **Online**, **Profile photo**,
  **About**, **Groups**, **Read receipts**, and **Calls**: your WhatsApp
  account privacy, stored on WhatsApp's servers and shared with your phone.
  They can be changed while connected. With **Read receipts** off, read
  ticks are also hidden on outgoing direct messages in the conversation,
  chat list, and Message info, as on the phone. Group receipts and
  voice-message played receipts are unaffected.

**Storage** (called Files before) shows the archive, the downloads folder
(which you can change; earlier downloads stay where they are), the storage
used, and the cache size limit.

**General**

- **Keep running when the window closes** (on by default): keep Zeus linked in
  the tray when you close the window or choose **Quit**. Messages keep arriving.
  Choose **Quit completely** in the tray menu or the macOS app menu to end the
  process.
- **Start at login**: on by default in the first-run setup. Start in the tray
  without a window, where the platform supports it. If the desktop's tray is
  not up yet, Zeus waits up to 30
  seconds for it, then opens the window, since a desktop without a tray could
  not bring it back. On macOS this is a login item under System Settings >
  General > Login Items, which macOS may ask you to allow there; inside a
  Flatpak the desktop's background portal asks first.
- **Download updates automatically** (on by default): download and verify a
  new release in the background; restarting stays your choice. Package
  managers and Flatpak update Zeus themselves.
- **Proxy**: for the WhatsApp connection, media, profile pictures, GIF search,
  Signal sticker imports, and update checks. It accepts `socks5h://host:port`
  (the proxy resolves names, as Tor expects), `socks5://host:port`, and
  `http://host:port`, each with an optional `user:password@`; a bare
  `host:port` is an HTTP proxy. Changing it reconnects at once. Empty uses
  `ALL_PROXY` or `HTTPS_PROXY` from the environment and honors `NO_PROXY`.
  A call's signaling goes through the proxy, but its audio and video do not:
  they travel over UDP straight to WhatsApp's call relays, which see this
  computer's address.
- **GIPHY API key**: for GIF search, unless the build includes one. Set
  `ZAPFAST_GIPHY_KEY` at compile time to include a default key. The earlier
  `FASTSAPP_GIPHY_KEY` remains a fallback for existing builds.
- **Log**: **Open** shows this run's log. See [The log](#the-log).

*Experimental*: **Split view**, **Chat bubbles** and **Scheduled messages
(beta)**, all off until turned on, and **Frameless window**.

**Frameless window** hides the window's minimize, maximize and close buttons
until the pointer reaches the window's top edge, or the corner where they sit.
It works the same on Linux (GNOME under Wayland), Windows and macOS. **Slide down** brings them in a strip that slides
down over the top of the window, and back up once the pointer leaves it; hold
the strip to drag the window. **Overlay** brings the buttons down alone. Either
way they float over the window, and nothing in it moves. **Off** keeps them in view. With
the buttons hidden, the headers' tops still drag the window.

On Windows the title bar is part of Zeus's window: the buttons sit at the top
right in the theme's own colour, and the chat list runs to the window's top.
Drag the strip beside them, or the headers' tops, to move the window, and
double-click to maximize. Frameless window hides those buttons too. On macOS
the traffic lights are hidden instead, and come back where they always sit (**Overlay**) or inside
the strip (**Slide down**).

On GNOME under Wayland, which gives windows no frame of their own, Zeus draws
its window frame itself: rounded corners with a thin border, and GNOME's round
buttons in the order and on the side the desktop's button layout sets. With
every button on the left they sit on the chat list's title line; with any on
the right they sit in a slim strip across the top. Drag the window by the
headers' tops (or the strip), double-click there to maximize, and drag the
window's edges to resize it. GNOME draws no shadow round such a window. Start
Zeus with `ZEUS_SYSTEM_FRAME=1` to keep the plain frame instead (on Windows
it brings the system's title bar back, and on Windows and macOS it also takes
Frameless window away). Other desktops
and X11 sessions keep the desktop's own frame.

**Scheduled messages (beta)** adds **Schedule message** to the composer's **+**
menu, and to the Send button when you right-click it or press and hold it. Pick a day and a time (local time) and the text waits in the encrypted
archive. At that time Zeus puts it back in the chat's text box (after anything
already typed there) and shows a notification; clicking it opens the chat.
**Zeus never sends it for you**: you read it and press Send, because WhatsApp
bans accounts for automated sending. If Zeus is closed, or the account is still
loading, at that time, the reminder comes as soon as it is open again and says
when it was due. A reminder is fixed to its moment, so changing time zone moves
the time it shows, not when it comes. **Scheduled (N)** in the same menu lists a
chat's reminders, to edit or cancel. With the setting off, nothing comes due and
the reminders stay stored until it is on again. Deleting or clearing a chat, or
unlinking, deletes its reminders.

*About*: the version, **Keyboard shortcuts**, the source code, and the
[performance benchmark](#performance-benchmark).

Some choices are made where they are used and remembered in `settings.json`:
the shortcut hints bar under the composer (its × hides it, and **Show shortcut
hints under the message box** in the Keyboard shortcuts dialog brings it back),
**Also save to your phone's contacts** in the new-contact dialog, voice
playback speed, and the chat list and search pane widths.

Development builds also remember the window's size, position, and maximized
state in `settings.json`, including when reopening from the tray or a
notification. The window opens at the same size whatever the interface's
zoom. On Wayland the compositor controls placement, so Zeus keeps the size
without choosing the position. These window changes and **Keep chats
archived** are not yet included in 0.19.0.

Labels always get a chip each, in a row under the filter chips, once a label
exists. They are kept in the message archive, next to your chats, and never
leave this computer. Sender pictures appear in groups only, and names from your
address book come before public profile names. Hiding the chat list (`Ctrl+B`)
collapses it to a column of avatars with unread badges.

Settings from earlier versions that no longer exist are ignored and dropped
the next time settings are saved. The two earlier media pause switches become
the one above: it stays on only if both were on.

## App lock

Like WhatsApp Web's screen lock, **Settings > Account > Privacy > App
lock** hides Zeus behind a password of at least six characters. Zeus then starts
locked and locks again after 1, 5, 10, 15 (the default) or 30 minutes, or
1 hour without input, a choice under **Lock after**; time hidden in the tray
counts. The padlock left of New chat in the chat list's header, **Lock Zeus**
in the tray menu and `Ctrl+Shift+L` lock it at once.

While locked, the window shows only the lock screen. Messages keep arriving
but stay unread, and notifications say only "New message", without the chat,
sender, text, or picture. Clicking one opens the message after you unlock.
Voice messages and videos stop, and a recording in progress is discarded.

Wrong passwords make the next try wait, up to half a minute. **Forgot
password? Unlink this computer** is the only way back in without it: it
unlinks this computer and deletes the chats stored here. Any unlink, including
one from your phone, turns the app lock off.

The app lock keeps people using this computer out of your chats; it encrypts
nothing beyond the archive, and someone who can edit your files can remove it
from `settings.json`, which keeps only a salted PBKDF2 verifier of the
password. It is independent of the locked-chats code: unlocking one never
opens the other.

## Updates

Zeus asks GitHub once a day for a newer release, sending only its
version; there is no switch for it. **Update** in the status message at the
bottom left downloads and verifies it, and **Restart to update** installs it when convenient. Downloads are checked against the
release's SHA-256 checksums, whose manifest must carry a valid Ed25519
publisher signature; a missing or invalid signature stops the update. The
updater keeps a backup and restores it if the new version cannot start.
Release builds also carry GitHub provenance attestations
(`gh attestation verify FILE -R crmne/zapfast`).

The in-app updater handles Zeus tarballs and installs made with
`packaging/install-user.sh` (keep `zeus-portable.txt` beside the executable),
AppImages in writable folders you own, the Windows installer, and the macOS
app in Applications. If your current AppImage offers a download link, install
the latest AppImage once to get in-app updates for future releases. AUR, DEB,
RPM, Flatpak, Nix, Cargo, and Homebrew installations update through their
package manager.

## Performance benchmark

**Settings > General > About > Run benchmark** opens a second Zeus window
with the built-in sample chats, in a temporary folder, and plays a test of about three minutes in
it: it settles, scrolls a chat full of photos, switches through chats, opens
the sticker picker, minimizes and idles, then closes itself. Your archive,
keys and WhatsApp connection are never opened, and nothing goes over the
network. Leave the computer alone while it runs.

Zeus measures that window from outside every 2 seconds: memory (PSS on Linux,
the physical footprint on macOS, private bytes on Windows), CPU time, and GPU
use where the system reports it (the window's 3D engine on Linux and Windows,
the whole GPU on macOS). The window records its own frame times. The results
show frames a second, median and 99th-percentile frame time, jitter, missed
frames and the slowest frame for scrolling, switching chats and the sticker
picker, and memory, CPU and GPU for every phase.

**Save results…** writes them as JSON that `scripts/bench/compare.py` reads.
**Share on GitHub…** first shows the exact text it would share: the app
version, system, processor, core count, memory, graphics chip and the
numbers, never chats, names or account details. **Open GitHub issue** opens a
new issue with that text in your browser; nothing is sent unless you submit
it there, and the issue is public under your GitHub account.

## The log

Each run starts `zapfast.log` afresh and records warnings and errors, never
message contents, phone numbers, or keys. Include the end of this file when
reporting an issue. **Settings > General > Log > Open** shows it. The run before
is kept beside it as `zapfast.previous.log`: if Zeus froze and you had to
restart it, that file holds what happened.

During a call the log also records the call's numbers every few seconds: the
video rate, loss and keyframes in each direction, and the audio devices'
health. They are counts and sizes only.

### Saving a call's video for diagnosis

To work on a video call's picture quality, start Zeus with
`ZAPFAST_CALL_VIDEO_DUMP` set to a folder. Each video call then writes the
video it sends and the video it receives there, as raw H.264
(`<time>-<call>-sent.h264` and `-received.h264`), which `ffmpeg` and media
players read. Nothing is written without the variable. The files are the
picture of both people on the call, so only set it for a call whose other side
agreed, and delete the files when you are done.

### Saving a call's audio for diagnosis

To work on echo cancellation, start Zeus with `ZAPFAST_CALL_AUDIO_DUMP` set
to a folder. Each call's microphone stream then writes four files there,
`<time>-<stream>-reference.wav` (the other side's voice as your speaker played
it), `-microphone.wav` (your microphone before any processing), `-output.wav`
(what was sent after echo cancellation, noise suppression and level control),
all mono 16 kHz, and `-order.csv`, which lets a developer replay the recording
through the echo canceller exactly as the call ran it
(`cargo run --release --example aec_replay -- <folder>/<time>-<stream>-reference.wav`,
with the options listed at the top of `examples/aec_replay.rs`).
Nothing is written without the variable. The files are both people's voices,
so only set it for a call whose other side agreed, and delete the files when
you are done.
