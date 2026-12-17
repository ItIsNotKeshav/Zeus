# egui: selection, layout and input

Read before touching message selection, copy, bubbles, keys or menus.

- Message bodies paint through `markup::paint_selectable` and single lines
  through `widgets::selectable_rich_text`: both hand the galley to
  `egui::text_selection::LabelSelectionState` (which paints it) and only
  overlay the colour emoji, so text can be swept and copied while
  `style.interaction.selectable_labels` stays false for every other label.
  The response must sense clicks and drags. `SelectionLeash` (an egui
  `input_hook` plugin) clamps a drag that started in the message view to
  just inside its edge once the pointer strays out (the platform keeps
  reporting a grabbed pointer beyond the window), and drops mid-drag
  `PointerGone`, so the selection keeps a row under it while the edge
  scroll brings more past. A copy that sweeps across
  messages is rebuilt by `src/transcript.rs` with `[time, date] Name:`
  per message (the phone's sharing format): every drawn body lands in
  `App::copy_rows` each frame, and the `CopyAnnotator` egui plugin
  rewrites the queued `CopyText` in `output_hook`, the only hook that
  runs after the selection plugin's own end-of-pass flush (plugins run
  in registration order and the built-ins come first, so end-pass
  callbacks fire too early).
  Selection galleys share the message viewport's horizontal bounds while
  retaining their glyph positions: otherwise egui considers short incoming
  and outgoing messages separate columns and will not sweep across them.
  Messages themselves are swept by a drag that starts on the strip beside
  the bubbles (which senses drags beneath the text), or anywhere on a row
  while selecting (the row's pick target sits above the text). `App::sweep`
  keeps the anchor and the selection it started from; the view maps the
  pointer's y to the last laid-out row above it each frame and the app
  selects by message order, so rows the list skipped during edge scroll
  count. Releasing the button ends the sweep, whichever widget held it.

egui pitfalls this code has already hit:

- `consume_key(Modifiers::NONE, key)` also matches the key with Shift held
  (egui only insists on the modifiers you ask for), so the composer
  inspects the events itself to tell Enter from Shift+Enter.
- `consume_key` matches the logical key, and with Shift held US-style
  layouts report `[` and `]` as `{` and `}` (and `=` as `+`), so a Shift
  shortcut binds both spellings: see the bracket and `Plus`/`Equals` rows in
  `ui/keys.rs`. Layouts that put another character on the shifted key never
  produce either spelling; `Alt+↑/↓` is the layout-independent way to switch
  chats. A long label in `SHORTCUTS` widens the dialog's key column and
  leaves its descriptions less room to wrap in; the dialog takes two columns
  in a wide window and scrolls in a short one.
- `with_layout(..., Align::Center)` directly inside a vertical container
  claims the whole available height; wrap it in `ui.horizontal`.
- `ui.horizontal` inside a right-aligned bubble lays out right to left;
  see `mirrored_row`. A bubble's own click target is registered before its
  contents (from last frame's rect) so links and quotes inside win clicks.
  The empty strip beside it is registered earlier still, before the row. A
  double-click on either replies; the body keeps it for selecting the word.
- `Popup::context_menu` opens on the *response's* right-click, which those
  inner widgets take for themselves; the bubble reads the right-click from
  the input over its row (the bubble and the strip beside it) inside the
  transcript viewport (the chat header shares its layer) and opens
  `Popup::menu` itself, so the menu comes up anywhere on the message.
