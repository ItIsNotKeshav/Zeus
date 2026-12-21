# Archive and WhatsApp sync

Read before touching `src/archive*`, the worker's sync paths, history,
groups, polls, receipts, deletes, favorites, mentions or downloads.

- `src/archive.rs` is the SQLite store of chats, messages, contacts, and
  privacy-id mappings. The phone sends recent history at link time and can
  supply older history on request, but recovery is not guaranteed. Preserve
  the local archive. It keeps each message's raw protobuf because
  the keys to fetch an attachment live in it. `src/archive/encryption.rs` opens
  the archive with SQLCipher and a random key stored in the OS keyring. Plaintext
  migration checkpoints the old WAL and verifies an encrypted staging file before
  atomic replacement. A locked or missing key stops linking; never fall back to
  a disposable archive. Tests use fixtures and mock credentials only.
- A motion photo is a photo plus a short clip sent as a second message in an
  `associatedChildMessage` wrapper. The clip is never a message: its bare
  video message goes to the archive's `motion_clips`, keyed by chat, photo id,
  and sender, and only the photo's own sender gives it a clip. `Content::Image`
  carries `motion`; the badge downloads the clip on a click
  (`Command::DownloadMotion`, cache only, same limit) and plays it muted through
  `animation::frame`; the image preview plays it through `Action::ExpandVideo`. Other wrapped children are not handled.
- Individual **Delete for me** uses `Command::DeleteLocal` to send through
  `chat_actions().delete_message_for_me`, removing the local copy only after
  WhatsApp accepts it. `DeleteMessageForMeUpdate` applies deletions from other
  devices. The encrypted archive retains pending requests and deletion barriers
  so reconnects retry uncertain requests and history cannot restore deleted
  messages. Confirmed deletions with failed local cleanup are repaired without
  another send. Recovery and callbacks remain bound to the originating account.
  This sync landed after 0.19.0; that release's local-only behavior was a missing
  integration, not a product exclusion. Whole-chat deletion and clearing sync too.
- Favorite chats sync with the phone through the `favorites` app-state action
  (RegularHigh), which carries the whole ordered list: `Event::FavoritesUpdate`
  replaces ours and `send_app_state_action(&schemas::FAVORITES, ..)` writes it.
  `archive/favorites.rs` keeps the list in order with each entry's JID as the
  phone named it, plus a queue of changes made here; a phone list applies
  (unless older than the newest applied) and the queue replays on top.
  `backend/worker/favorite_chats.rs` sends one list at a time with backoff and
  never before the phone's list is known: the first connection reads
  RegularHigh once as a snapshot, and its completion on the same queue as the
  replayed mutations means a phone without favorites. A blind write would
  replace the phone's list. Channels are never favorites. The Favorites chip
  follows the list order; pins stay global and first in every chip.
- Interactive messages are parsed in `backend/worker/interactive.rs`. Views receive
  labels and local capabilities, never protocol option ids. `ReplyInteractive`
  carries only the archived message id and visible button/choice indices;
  `interactive/replies.rs` re-resolves them from raw protobuf and uses the library's
  quote context and normal send path. Only known quick replies and single-select
  lists may send responses. Copy-code actions stay local. Do not turn arbitrary
  flow JSON into replies or fall back to sending its visible label as plain text.
  The versioned archive backfill must preserve downloaded image paths and edits.
  Carousel cards retain independent images and local actions. Download commands
  carry an optional card index, and the archive stores each image path separately.
  The version-4 backfill preserves those paths when rebuilding derived content.
  See [compatibility notes](../docs/interactive-message-actions.md) for response
  families, source references, and live-test limits.
- Poll creation, voting, and decryption use whatsapp-rust's `Client::polls()`.
  `backend/worker/polls.rs` retains the original creator identity and key in the
  encrypted archive; `archive/polls.rs` keeps each voter's latest timestamp and
  message id, including encrypted updates whose parent has not arrived yet.
  History replay must not undo a newer vote or withdrawal. Decryption runs in
  batches of eight, with failures retried after reconnecting. The interface receives
  option counts, its own selection, and the latest decrypted voter names/times
  for the results dialog, never keys or protobufs. New, non-offline poll creations
  received through normal delivery start with a complete zero-vote baseline,
  persisted in `poll_history`. PDO recovery and
  duplicate deliveries do not establish that baseline. Visible polls without a
  complete baseline request phone history automatically, anchored after the
  creation message so the response includes its vote snapshot. `poll_history.rs` serializes these
  requests and retries from 30 seconds to 15 minutes without an interface timer.
  History request timestamps are Unix seconds: the library argument and wire
  field misleadingly end in `Ms`. Do not multiply archive timestamps by 1,000.
  A repeated poll question with no usable vote snapshot cannot finish recovery.
- Chat ids are canonical strings: a chat behind a privacy id (`@lid`) is
  filed under its phone number once the mapping is known. Use
  `Worker::canonical` for anything that arrives as a `Jid`.
- Group names and members come from `groups().get_metadata`, asked one
  turn at a time (two per 5 s tick, `pump_group_info`): dozens of unnamed
  groups arrive with history sync and a burst of queries hits the
  server's rate limit, which once left groups called "Group" forever.
  Failures back off (30 s doubling, seven tries); item-not-found,
  forbidden and not-authorized are final and stop the asking.
  The same metadata stores `is_locked` and our admin role
  (`chats.info_locked`, NULL until known, and `chats.group_admin`);
  `Chat::can_edit_info` gates renaming and the group photo in the group
  dialog. A rename lands only after WhatsApp accepts it, and bumps
  `subject_generation` so a metadata answer asked for earlier cannot restore
  the old subject. A refusal re-asks the metadata to relearn the rights.
- New chat's **New group** turns the same dialog into steps
  (`new_group::Draft` on the `Account`: choosing with check boxes and chips,
  then naming with an optional photo picked and cropped as the group dialog's
  is). `Command::CreateGroup` calls `groups().create_group` with us as the
  creator; the library reads a refused `<participant error="403">` in its
  answer as a member, so the task fetches the metadata once more and the
  people picked but missing are reported by name. `group_created` files the
  chat named, with its members and our admin rights, before
  `Event::GroupCreated` opens it.
- Group management lives in the info panel (`src/group_admin.rs`, the worker's
  `backend/worker/group_admin.rs`). The metadata's permissions and admins are
  filed as `chats.group_settings` (JSON, NULL until known; `Chat::group_settings`),
  read by `settings_of`: only an explicit `all_member_add`/`all_member_link`
  lets members add people or see the link, WhatsApp's default being admins
  only. `Chat::can_add_members`, `can_share_invite_link` and `can_manage_group`
  gate the panel's Add members, Invite via link, Group permissions (an
  `InfoView::Permissions` page: `set_locked`, `set_announce`,
  `set_member_add_mode`, `set_membership_approval`) and each member's menu
  (`promote_participants`, `demote_participants`, `remove_participants`);
  the worker checks the same rights again. Add members is New group's
  `Draft` made with `Draft::adding` (the choosing step alone, without the
  group's members), sent with `add_participants`, whose per-person error
  codes name who was refused and why (403 privacy, 408 recently left; 409,
  already in, counts as added). Each answer returns as
  `Command::GroupManaged`; `group_managed` files only what WhatsApp accepted
  and bumps `settings_generation`, so metadata asked for earlier (the library
  joins a query in flight) cannot undo it, and a refusal re-asks the
  metadata. The invite link (`groups().get_invite_link`, `reset` revokes it)
  is a secret: `group_admin::InviteLink` hides it from `Debug`, it is never
  logged or stored, and the window keeps it only while the panel shows its
  group (`App::info_invite`). The library has no simple way to send an
  invite message, so people WhatsApp refuses are named and pointed to the link.
- A group's recent messages go along with an add only where WhatsApp has the
  group's own history switch on, which a group that never shared any lacks.
  When the library answers `SharingDisabled`, the worker shares once more with
  `share_group_history_with_members` now that people are in. The member menu
  offers the same for `GroupSettings::newcomers`: who joined within 30 days
  (`NEWCOMER_SECS`, WhatsApp's default) and was not sent any. WhatsApp checks
  both again. Groups with a disappearing timer never share.
- `Content::GroupNotice` rows (`worker/group_notices.rs`) say who was added,
  joined, left, was removed or was shown the recent messages. Our own accepted
  change, WhatsApp's group notification and the phone's history stubs can all
  tell the same one, so `Archive::has_group_notice` matches content, actor and
  time (30 seconds) rather than ids. They never count as unread, notify, move
  the chat or become its preview line.
- A message scheduled on a phone arrives early, sealed
  (`conditional_reveal_message`), and its key comes at its time as
  `ScheduledMessageRevealed`; either can come first. `worker/sealed.rs` keeps
  the envelope in `sealed_messages` and the key in `reveal_keys`, and files the
  opened message through `ingest`. Nothing about a received one shows before
  then. Ours carries its key from the start, so it shows as
  `Content::Scheduled` until it goes out. This only displays what the phone
  scheduled: Zeus never schedules a send.
- Mentioning everyone uses the visible body token `@all` and bit 1 of
  `ContextInfo.non_jid_mentions` (`src/mentions.rs`). Localized words
  (`@todos` in Portuguese, and the one-word alias of each other language)
  are composer triggers only; `encode_composer_mentions` rewrites them to
  `@all` when `Chat::can_mention_everyone` allows it: the sender can post,
  the member list is known, and the group has at most 32 people or the
  sender is an admin. The stored mention id is `mention-all`, not a JID.
  Forwards and quoted copies clear that bit so the destination is not
  notified again. A plain `@all` without the bit stays ordinary text.
  Live edit events replace content and mentions together; caption edits keep
  downloaded media paths. Derived archive backfills skip edited rows because
  their retained raw protobuf still contains the original body and mentions.
- A download that answers 403/404/410, or that the reader asked for and no
  media host served (the library keeps only the last host's error), goes
  through `client.media_reupload().request(..)` (a server-error receipt;
  WhatsApp has the phone re-upload and answers with a fresh `direct_path`)
  and is fetched once more before the bubble reports "No longer on
  WhatsApp's servers". In a group the request names the sender by privacy id
  first, as the phone's message key does, then by phone number. A chat
  sticker only the picker asked for skips the re-upload (#405): the picker
  fetches through `sticker_pace`, two at a time, and a failed one is not
  asked again that session. Download failures never toast; they live in the
  bubble as "... · click to retry". Copied text is refined by
  `transcript::refine`: emoji placeholders map back through each row's
  `placements`.
- History sync can bring a chat with a name and no messages at all; a
  history request for such a chat is anchored at the present with an
  empty message id (`worker::fetch_older`), and the app asks the phone
  as soon as such a chat loads or opens, instead of never.
- Scheduled messages (beta, `Settings::scheduled_messages`) are reminders,
  never sends: the product boundary rules out scheduled sending. `scheduled.rs`
  is the pure timing logic (fake-clock tests), `archive/scheduled.rs` the
  encrypted table, whose `take_due_scheduled` moves due text into the chat's
  draft and deletes the row in one savepoint, so each fires once. The worker
  sleeps to the next due second, a minute at most (the monotonic clock stops
  in system sleep), and fires nothing while off or while private content is
  withheld; missed ones fire late on the next start. `app/scheduled.rs` puts
  the text in the composer or parked draft and notifies; a click opens the chat.
- Group delivery uses `archive::receipts`: save the recipients when filing an
  outgoing message, record each person's receipt, then take the least advanced
  recipient. Never promote a group from one reader, apply a receipt to earlier
  messages, or infer a historical audience from current membership. History
  trusts the phone's aggregate status, not a partial `user_receipt` list.
  An edit goes out under a stanza id of its own, and receipts may name only
  that id: `edit_ids` maps it to the edited message, for edits made here or
  on another of our devices (live or from history), and moves any receipts
  that arrived first. Learning an edit's id never gives a message an audience.
- Private read-state writes all use the `regular_low` app-state collection.
  `backend::read_sync` permits one at a time and backs off the whole queue after
  failure; per-chat retry queues would repeatedly rebuild the same failed
  collection. Pending positions stay in the archive until acknowledged. Snapshot
  recovery and no-progress conflict detection belong to whatsapp-rust.
- Older history comes from the phone on demand (`Command::FetchOlder` →
  `Client::fetch_message_history` → a `HistorySync` chunk with
  `sync_type == ON_DEMAND`); the archive is paged first, the phone only
  when it is exhausted. Short and empty chats ask on their own, and a phone
  with nothing to add often leaves that unanswered, so only an `explicit`
  request (the reader scrolled to the top) reports a silent phone, once per
  chat until it answers or the link reconnects. A chunk saying nothing more
  remains on the phone sets `chats.history_start`, and that chat is not
  asked again.
  `ReloadHistory` requests before a selected archived message to repair gaps
  inside existing history, even after reaching the chat's start. History keeps
  edited snapshots under the protocol target id, even when the outer envelope
  names a different edit id. It uses `HistorySyncMsg.msg_order_id` to break
  timestamp ties in the archive, paging, and interface. A replay without order
  metadata must not erase it, and an unedited replay must not undo an edit.
  History `MESSAGE_EDIT` entries carry full snapshots, unlike live edit events:
  keep their envelope timestamp/order and normalize the body and target id.
  Do not require a separate original or create a bubble under the edit id.
  Count-only diagnostics can distinguish malformed snapshots from storage failures.
