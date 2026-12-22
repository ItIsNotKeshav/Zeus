# Accounts, window and platform

Read before touching accounts, navigation, the window, tray, frame, GPU,
themes, updates, scrolling or the app lock.

- Several WhatsApp accounts may be linked in one process. Each account has
  its own folder under `state/accounts/<id>/` (`session.db`, `archive.db`,
  stickers) and `cache/accounts/<id>/` (media, avatars). Never mix files,
  caches, or SQLCipher keys across accounts. `ChatId` is unique only inside
  one account. Notifications, tray clicks, and search hits always carry an
  `AccountId`. `src/app.rs` is the process shell (theme, window, tray,
  updates). Each `Account` in `src/account.rs` owns a `Backend`/`Worker`.
  Views draw the active account through `App`'s `Deref` to `Account`.
  Only the open chat keeps its whole conversation in memory: the two chats
  left most recently are trimmed to their newest page and the rest dropped
  (`app/conversations.rs`, settled when a chat is left, never on a timer).
  Events for a chat not in memory create no conversation; reopening one
  loads a page through `ensure_loaded` like a first open.
  Navigation beside the full chat list is a floating tab bar
  (`src/ui/tabbar.rs`) at the foot of the list column, `tabbar::HEIGHT` tall
  with a `tabbar::MARGIN` around it: Chats, Calls, Profile (our avatar) and
  Settings, the one on screen lit (Calls and Starred are left through Chats or
  Escape, never toggled). The same bar closes the Settings category sidebar
  and the Calls list column, and a narrow window shows the list alone at full
  width with the bar at its foot. There is no rail beside the full list. The
  list header's title is a menu (`chats::title_menu_id`): Chats, Starred,
  Archived (with its unread count) and Locked chats (only while there are
  such chats; they open in the list column). It names the view on screen, so
  starred, archived and locked have no Back arrow. An available update is an
  accent icon in the list header while the rail is hidden. Header search,
  chips and buttons span the row highlight card's edges (`ROW_CARD_X`). The
  navigation rail (`src/ui/rail.rs`, 52 points wide and a shade darker than
  the list) stands only while the list is hidden, collapsed or crowded out:
  Chats and Calls at the top, the chats' avatars between (`chats::compact_list`),
  Starred, Archived and Locked, Settings and our avatar at the bottom, each
  button at least 40 points with hairlines between the groups. On macOS the
  traffic lights sit over the list header, whose title starts right of them
  (`rail::lights_overhang` stays free beside a rail). Our avatar (the tab bar's
  Profile, or the rail's) opens the account switcher
  (`src/ui/accounts.rs`), a drawer that opens upward from the bar: only the
  accounts (picture, name or number, unread chats, a check on the one on
  screen) and Add account. A dot on the avatar means another account has
  unread chats. The Calls tab keeps the open chat beside its history
  (`App::chat_view`), and a picked call row opens its chat there. Events from an account that is not on screen are
  applied with `App::events_hidden` set: they update that account only, never
  the window's composer, dialogs, playback, or read state (a hidden account's
  remembered chat is not being read, so it sends no receipts). Process-wide
  settings (download folder, proxy) go to every backend. `paths.rs` moves a
  single-account layout into `accounts/1/` at startup, after logging starts:
  it refuses when anything is in the way, copies and reads back the archive's
  keyring key before moving it, and moves SQLite side files before their
  database. Removing an account deletes its folders after its backend has
  stopped, then its keyring entry.
- Settings > General > Experimental holds features that are off until turned on:
  Split view and Chat bubbles (`Settings::split_view`, `chat_bubbles`).
  Split view (`app/split.rs`, `ui/split.rs`) puts a second chat beside the
  open one and pops a chat out into an always-on-top window. The window grows
  for the second pane (`ui/room.rs`: each claim gives back only what it
  gained), and when it cannot (maximized, tiled, the screen's edge) the list
  folds into the rail before the split gives way. The info card does not
  claim that room: it lies over the conversation. Chat bubbles (`app/bubbles.rs`, `ui/bubbles.rs`) keep up to
  `MAX_BUBBLES` chats of the account on screen in a borderless, see-through,
  always-on-top window; one opens into a card with its own transcript place,
  text and attachments (picked, dropped or pasted), sent through
  `App::send_staged` like the composer's. Neither touches the open chat's
  composer. There is no update channel choice any more: every copy follows
  stable releases, and settings version 5 moves an old Beta choice to Stable.
- Updates come from fastframe-update: `src/updates.rs` holds ZapFast's
  `UpdateConfig` (legacy `fastsapp` names, the publisher key) and the
  proxy-aware client. It downloads verified GitHub releases and hands
  installation to a helper after an explicit restart action. `main` calls
  `fastframe_update::intercept` before anything else, so `--apply-update`,
  `--update-receipt` and `--update-error` keep working with older releases'
  helpers (`tests/update_flags.rs`). Portable releases carry
  `packaging/zapfast-portable.txt`; the Windows installer has its own marker.
- Custom themes come from fastframe-theme (`theme::Catalog`, ZapFast's
  `fastframe_theme::Palette` impl in `src/theme.rs`): it scans local JSON
  palettes off the UI thread, and the app caches the last usable choice in
  settings, with the palettes shared with Spotifast embedded as defaults. On Linux filesystem notifications reload the catalog and the active
  Omarchy palette without a repaint timer; following Omarchy does not require
  packaged assets. Changing `contrib/omarchy/zapfast.json.tpl` means saving the
  old text in `contrib/omarchy/previous/` and listing it in
  `omarchy_previous_templates`, so untouched installed copies are upgraded. Native packages ship optional hooks and templates, preserving
  existing per-user files. `reload-themes` uses the single-instance channel
  without opening a window.
- The Christmas and New Year look (`Settings::festive`) follows the calendar in
  `src/festive.rs` (1 December to 7 January, local time); demos and tests have
  no season unless they `festive::pin` one. `ui/snow/scene.rs` is the physics,
  `ui/snow.rs` the drawing and pointer. The cost is the frames, not the snow:
  it falls at `LOOP_FRAME`, stops 20 s after the last input, and asks for
  nothing in the background or at rest. Keep it so
  (`festive_tests::snow_asks_for_few_frames_and_for_none_once_left_alone`).
  `ui/snow/people.rs` is the snowmen of who is about (`Settings::festive_direct`,
  `Settings::festive_people`).
  `snow::about` finds them in what is already in memory: never subscribe to a
  group's members for it. `snow::news` reads throws from `Event::Messages`.
- `src/theme.rs` owns colours, fonts, and icons; `src/ui/widgets.rs` the
  shared controls. New icons go in `assets/icons/` as 24px Lucide-style SVGs
  and in the `fastframe_icons::icons!` table; an icon fastframe-icons already
  ships is named there as `lucide "name"` instead of copied.
- A Wayland compositor may stop sending frame callbacks to a window it isn't
  showing without saying so (Hyprland does for a window covered by a
  fullscreen or maximized one, #190), and a vsync swap there blocks the event
  loop and its ping replies, so the compositor calls the app unresponsive.
  The shared egui fork (crmne/egui apps-0.36.2, emilk/egui#8631) presents
  without a blocking swap on Wayland, paces frames by frame callbacks, and
  runs only `App::logic` when a redraw is 250 ms overdue; the winit fork
  (apps-0.30, rust-windowing/winit#4709) reports `suspended` as `Occluded`.
  Vsync stays on elsewhere. Spotifast, RekordFlash and TonePush pin the same
  two revisions; move them together. Repaints are event-driven, so nothing
  spins.
- macOS draws with Metal through egui-wgpu (`metal_options` in `src/main.rs`:
  Metal only, the low-power GPU, one frame in flight); Linux and Windows keep
  glow. AppKit keeps two fewer full-window buffers for a Metal layer than for
  OpenGL, measured at 93 MB less for a 1800x1130 window on a 2x display.
  egui-wgpu paints a frame in one render pass that a paint callback cannot
  read back, so the frosted glass (`ui/glass.rs`, OpenGL only) cannot run
  there: `backdrop::blur` is false on macOS and its header, composer and
  glass are solid, while Settings' Blur still decides the window's material.
  Frost on macOS needs egui-wgpu to split the pass at a callback that reads
  the backdrop, a change for the crmne/egui fork.
  A window that is minimized or covered, and unfocused for `ATLAS_IDLE` with
  nothing playing, recording, calling, previewing or sending, lets its wgpu
  device go (`src/gpu_idle.rs`, eframe's `Frame::release_gpu`), leaving its
  last frame at half resolution; a visible window keeps its device even while
  unfocused, so one left open on a second display stays sharp. Visible events
  of the account on screen ask for the device back at most once per 2 s (a
  ringing call or the app lock at once), and the font atlas is not rebuilt
  while it is away.
- `src/paths.rs` moves a setup left by the app's earlier name
  (`fastsapp`, then `fastwhatsapp`) over once, so the linked device survives
  the rename. Migration runs after the single-instance guard and outside demos;
  keep the guard's `fastsapp:` wire identity compatible with running old copies.
- The app outlives the window, as in Spotifast: `main` hands the app to
  `fastframe_shell::Shell`, which runs `eframe::run_native` in a loop through
  App's `Resident` impl; closing the window with "keep running"
  on sets `hide_intent`, the window is destroyed, and a headless loop keeps
  calling `App::background_frame` (the link, the archive, the tray) until
  the tray, a clicked notification, or another launch sets `wants_show`,
  when a new window is made. `Shell::run` marks its thread as the UI thread,
  where `fastframe_file::write` panics in debug: settings and the roster go
  through `App::files` (a `fastframe_file::Writer`) with `save_to`, flushed
  in `App::shutdown` and before a suspend is acknowledged, and `StallWatch`
  in `main` logs any update of 250 ms or more. The tray item is
  fastframe-tray (ksni on Linux, tray-icon on Windows and macOS; on macOS
  made with the first window and pumped by `fastframe_tray::idle` while none
  exists), and `src/macos.rs` hands its menu events to `fastframe_tray::claim_menu_event` first.
  The process Dock icon and unread badge use fastframe-dock; a Cargo run
  gets the embedded icon, while a packaged app keeps its bundle icon. The
  unread-chat count stays in ZapFast and survives window replacement.
  Clicking the macOS menu-bar icon opens its menu; **Show or hide ZapFast**
  toggles the window, and clicking the Dock icon shows it.
  Closing keeps ZapFast running only while `Tray::is_shown`: on Linux the
  item exists before a panel shows it (a start at login beats the panel, and
  GNOME's tray watcher) and registers once one appears. A hidden start with
  an item no panel shows yet waits `TRAY_WAIT` (30 s) for one in
  `App::check_tray_wait`, then shows the window (#429). A
  hidden start makes the macOS item with `Tray::create_item`, which does not
  bring ZapFast forward; a window's `attach` makes it otherwise.
  `src/single_instance.rs` claims fastframe-instance's slot in the runtime
  directory (`Slot::at(runtime, "fastsapp")`, so requests and replies stay
  `fastsapp:show` and `fastsapp:ok` for older copies), and a second launch
  asks the first to surface over a private socket (a token-checked loopback
  port on Windows); the handler queues `ControlCommand`s and declines unknown
  verbs. The fixed port 47119 that 0.15-era copies look for stays in ZapFast,
  answered once the slot is claimed. `src/notify.rs` sends desktop notifications
  for `Event::Incoming` (live messages from others, not history) when the
  reader is away from that chat; a click carries the chat and the message
  id, so the reader lands on the announced message. macOS has no title bar:
  the content runs to the top. `src/macos.rs` keeps native application menus alive across window
  recreation; `fastframe_titlebar::align_traffic_lights` centres the traffic
  lights on the chat header. Linking retains
  `ui::titlebar_strip`. Windows and other Linux desktops use the desktop's
  own frame. GNOME under Wayland gives a window none (winit's stand-in is a
  grey bar with square corners), so there Zeus draws its own (`ui/frame.rs`,
  decided once by `frame::wanted`, `ZEUS_SYSTEM_FRAME=1` opts out): an
  undecorated, transparent window whose corners a last GL pass clears outside
  an arc as round as the chat card's (`chats::CARD_RADIUS`), a hairline, edge resizing, and GNOME's round buttons in the
  desktop's layout. All on the left, they share the headers' title line like
  the traffic lights (`theme::buttons_in_headers`, `traffic_light_inset`,
  `frame::clear_buttons`); any on the right go in a strip across the top
  (`frame::strip_height`). Settings > General > Experimental > Frameless
  window (`Settings::frameless_window`) hides them until the pointer reaches
  the top edge; they come down from above over the content, which never moves,
  in a draggable strip (`Slide`) or alone (`Overlay`), and the headers' tops
  drag the window
  (`frame::drags_headers`). Windows and macOS work the same way. On Windows
  the window is always made undecorated (`frame::wanted`), opaque, with DWM
  rounding it and drawing its shadow (`frame::round_corners`). Square caption
  buttons sit in a strip above the chat card (`frame::strip_beside_list`),
  the list running to the window's top, and across a window without the list.
  `frame::caption` draws them over every modal, so a screen that fills the
  window lays itself out in `frame::under_caption`. On macOS
  `macos::traffic_lights` hides AppKit's traffic lights
  (`frame::traffic_lights_hidden`) and Slide down's strip centres them
  (`frame::traffic_lights_bar`). `theme::chrome_in_headers` is
  true on macOS and with GNOME's buttons on the title line. The connection, sync and
  update status (`ui::banner`) is a one-row toast at the bottom left, lifted
  above the composer when it would cover it. Beside the floating chat list, the chat header and the right-hand
  panes' headers sit `chats::HEADER_DROP` lower, so their rows share the
  list title's line.
- The app lock (`src/app_lock.rs`, `ui/lock.rs`) is a local screen lock, not
  encryption, and independent of the locked-chats code. Settings keep only a
  salted PBKDF2 verifier, checked and made on a thread. While locked,
  `ui::show` draws only the lock screen, `App::apply` drops every action
  outside `allowed_while_locked` (a clicked notification's message waits for
  the unlock), `window_focused` stays false so nothing is marked read, and
  notifications say only "New message". Unlinking (`LoggedOut`) forgets the
  password, which is how a forgotten one is recovered.
- The name and icon under the phone's Linked devices come from
  `DevicePropsOverride` in `start_bot` (`os` is the name shown, the
  platform type picks the icon); WhatsApp reads them at pairing only, so a
  change shows after unlinking and linking again.
- Scrolling comes from fastframe-scroll: `App::scrolling.apply` runs first
  in each unlocked frame and sets the wheel step (120 points a notch), and on
  Linux scales touchpad gestures, glides after the lift, and holds a gesture
  to its axis (Shift turns it sideways). `App::route_scroll` then keeps a
  gesture, glide included, with the pane it began over (`ScrollRoute`, #274),
  asking `Scrolling::gliding`; the image preview pans with a touchpad and
  zooms with a wheel by `Scrolling::from_trackpad`.
