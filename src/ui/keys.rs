//! Keyboard shortcuts.

use egui::{Key, Modifiers};

use crate::app::App;
use crate::model::{Action, Chat, Dialog, InfoView, Page, Scroll};

/// Takes the quit shortcut, Ctrl+Q (Command+Q on macOS), and reports whether
/// it was pressed. `consume_key` ignores extra Alt, but Ctrl+Alt+Q / AltGr+Q
/// types `@`, so Alt-modified presses stay for text input.
pub(super) fn take_quit(input: &mut egui::InputState) -> bool {
    let mut quit = false;
    input.events.retain(|event| {
        let matched = matches!(
            event,
            egui::Event::Key {
                key: Key::Q,
                pressed: true,
                modifiers,
                ..
            } if !modifiers.alt && modifiers.matches_logically(Modifiers::COMMAND)
        );
        quit |= matched;
        !matched
    });
    quit
}

/// Routes keyboard commands to actions, respecting overlays and text focus.
pub fn handle(app: &mut App, ctx: &egui::Context) {
    // The link reader keeps the keys: its sheet takes Escape and Back, and
    // nothing reaches the chat it covers.
    if app.reader.is_some() {
        return;
    }
    if app.push_to_talk.capturing {
        capture_push_to_talk_key(app, ctx);
        return;
    }
    push_to_talk(app, ctx);
    if app.picture_edit.is_some() {
        editor_keys(app, ctx);
        return;
    }
    // The photo cropper keeps the keys: Escape closes it, Enter keeps it.
    if app.photo_crop.is_some() {
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            app.actions.push(Action::CancelPhotoCrop);
        }
        return;
    }
    if app.image_preview.is_some() {
        video_keys(app, ctx);
        preview_keys(app, ctx);
        return;
    }
    if app.pdf_viewer.is_some() {
        pdf_keys(app, ctx);
        return;
    }
    if app.markdown_viewer.is_some() {
        markdown_keys(app, ctx);
        return;
    }
    if app.sticker_view.is_some() {
        sticker_view_keys(app, ctx);
        return;
    }
    let editing_text = ctx.text_edit_focused();
    let find = find_action(app);
    let archive = archive_action(app);
    let next_account = next_account_action(app);
    let mut actions = Vec::new();
    let menu_open = egui::Popup::is_any_open(ctx);
    let recent_chat = (app.page == Page::Chats
        && app.open_chat.is_some()
        && app.dialog.is_none()
        && !app.show_update
        && app.picker.is_none()
        && app.reaction_target.is_none()
        && app.recording.is_none()
        && app.selection.is_none()
        && !menu_open)
        .then(|| app.other_recent_chat())
        .flatten();
    ctx.input_mut(|input| {
        if take_quit(input) {
            actions.push(Action::Quit);
        }
        let mut key = |modifiers: Modifiers, key: Key, action: Action| {
            if input.consume_key(modifiers, key) {
                actions.push(action);
            }
        };
        // Checked first: a plain Ctrl+F binding also matches Ctrl+Shift+F.
        key(
            Modifiers::COMMAND | Modifiers::SHIFT,
            Key::F,
            Action::FocusSearch,
        );
        key(Modifiers::COMMAND, Key::F, find);
        if let Some(chat) = recent_chat.clone() {
            key(Modifiers::COMMAND, Key::Tab, Action::OpenChat(chat));
        }
        // Before Ctrl+L, which would also match it with Shift held.
        if app.settings.app_lock_hash.is_some() {
            key(
                Modifiers::COMMAND | Modifiers::SHIFT,
                Key::L,
                Action::LockApp,
            );
        }
        key(Modifiers::COMMAND, Key::K, Action::FocusSearch);
        if let Some(next_account) = next_account {
            key(Modifiers::COMMAND | Modifiers::SHIFT, Key::A, next_account);
        }
        if app.is_linked() {
            key(
                Modifiers::COMMAND,
                Key::N,
                Action::ShowDialog(Dialog::NewChat),
            );
        }
        if !editing_text {
            key(
                Modifiers::NONE,
                Key::Questionmark,
                Action::ShowDialog(Dialog::Shortcuts),
            );
        }
        if app.chat_view()
            && app.open_chat.is_some()
            && app.dialog.is_none()
            && !app.show_update
            && app.picker.is_none()
            && app.reaction_target.is_none()
            && app.recording.is_none()
        {
            key(Modifiers::COMMAND, Key::L, Action::FocusComposer);
        }
        if let Some(archive) = archive {
            key(Modifiers::COMMAND, Key::E, archive);
        }
        key(Modifiers::COMMAND, Key::B, Action::ToggleSidebar);
        key(Modifiers::COMMAND, Key::Comma, Action::ToggleSettings);
        key(Modifiers::COMMAND, Key::W, Action::CloseWindow);
        key(
            Modifiers::COMMAND,
            Key::Slash,
            Action::ShowDialog(Dialog::Shortcuts),
        );
        key(Modifiers::COMMAND, Key::Plus, Action::ZoomBy(0.1));
        key(Modifiers::COMMAND, Key::Equals, Action::ZoomBy(0.1));
        key(Modifiers::COMMAND, Key::Minus, Action::ZoomBy(-0.1));
        key(Modifiers::COMMAND, Key::Num0, Action::ResetZoom);
        key(Modifiers::COMMAND, Key::End, Action::ScrollToBottom);
        // The rail's Chats and Calls, by the digit's place on the keyboard:
        // with Shift held, layouts report the digits as their symbols.
        // Ctrl+1..9 without Shift open chats by their place in the list.
        if app.is_linked() {
            match take_destination(input) {
                Some(1) => actions.extend(super::rail::Destination::Chats.actions(app)),
                Some(2) => actions.extend(super::rail::Destination::Calls.actions(app)),
                _ => {}
            }
        }
    });
    // Escape cancels the topmost state. Menus handle Escape themselves.
    let search_focused = ctx.memory(|memory| memory.has_focus(egui::Id::new("chat-search")));
    let composer_focused = ctx.memory(|memory| memory.has_focus(egui::Id::new("composer-text")));
    if app.chat_view()
        && app.selection.as_ref().is_some_and(|(chat, selected)| {
            app.open_chat.as_ref() == Some(chat) && !selected.is_empty()
        })
        && app.dialog.is_none()
        && !app.show_update
        && app.picker.is_none()
        && app.reaction_target.is_none()
        && app.recording.is_none()
        && !app.chat_search_calendar
        && !menu_open
        // The selection bar replaces the composer. Its previous frame's
        // focus must not swallow Copy before egui drops that hidden field.
        && (!editing_text || composer_focused)
        && ctx.input(|input| input.events.iter().any(is_copy_event))
        && let Some(text) = super::conversation::selected_text(app)
    {
        // Native clipboard commands arrive as Event::Copy, including Copy
        // from the macOS menu. Consume only when we have text to export;
        // otherwise leave Copy available to egui's text-selection hook.
        ctx.input_mut(|input| {
            input.events.retain(|event| !is_copy_event(event));
        });
        actions.push(Action::CopyText(text));
    }
    // PgUp/PgDn/Home/End scroll the open chat. PgUp/PgDn also work while the
    // composer has focus, since egui's TextEdit does not handle them itself;
    // Home/End keep moving the text cursor in a non-empty field, as ↑ keeps
    // its normal meaning outside an empty composer.
    if app.chat_view()
        && app.open_chat.is_some()
        && app.dialog.is_none()
        && !app.show_update
        && app.picker.is_none()
        && app.reaction_target.is_none()
        && !menu_open
    {
        let home_end_allowed = !editing_text || (composer_focused && app.composer.is_empty());
        ctx.input_mut(|input| {
            if take_plain(input, Key::PageUp) {
                actions.push(Action::ScrollPage(Scroll::PageUp));
            }
            if take_plain(input, Key::PageDown) {
                actions.push(Action::ScrollPage(Scroll::PageDown));
            }
            if home_end_allowed {
                if take_plain(input, Key::Home) {
                    actions.push(Action::ScrollPage(Scroll::Top));
                }
                if take_plain(input, Key::End) {
                    actions.push(Action::ScrollPage(Scroll::Bottom));
                }
            }
        });
    }
    let escape = (!menu_open || app.reaction_target.is_some())
        && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    if escape {
        if app.page == Page::Settings && super::settings::close_accent_picker(ctx) {
            // The accent picker closes first, leaving Settings behind it.
        } else if app.show_update {
            actions.push(Action::CloseUpdate);
        } else if app.dialog.is_some() {
            actions.push(Action::CloseDialog);
        } else if app.recording.is_some() {
            actions.push(Action::CancelRecording);
        } else if app.picker.is_some() || app.reaction_target.is_some() {
            actions.push(Action::ClosePicker);
        } else if app.selection.is_some() {
            // Taken here, the key never reaches the selection bar, and
            // would otherwise fall through to closing the chat.
            actions.push(Action::CancelSelection);
        } else if app.show_starred {
            actions.push(Action::ToggleStarred);
        } else if app.chat_search_visible() && app.chat_search_calendar {
            // The day filter first, then the pane it hangs from.
            app.chat_search_calendar = false;
        } else if app.chat_search_visible() && !composer_focused {
            actions.push(Action::CloseChatSearch);
        } else if app.emoji_start.is_some() {
            actions.push(Action::CloseEmojiSuggestions);
        } else if app.mention_start.is_some() {
            actions.push(Action::CloseMentions);
        } else if !app.pending.is_empty() {
            actions.push(Action::ClearPending);
        } else if app.editing.is_some() {
            actions.push(Action::CancelEdit);
        } else if app.reply_to.is_some() {
            actions.push(Action::CancelReply);
        } else if app.call_fullscreen {
            // The window shrinks back first, and only then does the next Escape put the surface
            // aside. Neither one ends the call; only the hang-up button does that.
            actions.push(Action::ToggleCallFullscreen);
        } else if app.call_surface_open() {
            // The same move the surface's own button makes: the call keeps running, and the bar at
            // the bottom of the chat offers the way back.
            actions.push(Action::LeaveCallSurface);
        } else if app.info_visible() && app.group_description_edit.is_some() {
            actions.push(Action::CloseGroupDescription);
        } else if app.info_visible() && app.group_name_edit.is_some() {
            // Cancels the group rename and keeps the panel open.
            actions.push(Action::CloseGroupName);
        } else if app.info_visible() && app.contact_edit.is_some() {
            actions.push(Action::CloseContactEdit);
        } else if app.info_visible() {
            // After what the composer was in the middle of: the media view
            // goes back to the overview, and the overview closes the panel.
            let media = matches!(
                app.info.as_ref().map(|info| info.view),
                Some(InfoView::Media(_))
            );
            actions.push(if media {
                Action::ShowInfo(InfoView::Overview)
            } else {
                Action::CloseInfo
            });
        } else if app.page == Page::Wallpaper {
            actions.push(Action::Open(Page::Settings));
        } else if app.page == Page::Settings && !app.settings_search.is_empty() {
            actions.push(Action::SearchSettings(String::new()));
        } else if app.page == Page::Calls && app.new_call {
            actions.push(Action::ShowNewCall(false));
        } else if app.page == Page::Calls && super::narrow(ctx) && app.call_picked() {
            // A narrow window shows the picked call's chat over the history:
            // Escape goes back to it, as the chat's Back does.
            actions.push(Action::CloseChat);
        } else if app.page == Page::Settings || app.page == Page::Calls {
            actions.push(Action::Open(Page::Chats));
        } else if app.show_statuses && app.status_compose.is_some() {
            actions.push(Action::CloseStatusComposer);
        } else if app.show_statuses && app.status_viewer.is_some() {
            actions.push(Action::CloseStatusViewer);
        } else if app.show_statuses {
            actions.push(Action::ShowStatuses(false));
        } else if search_focused || !app.search.is_empty() {
            if !app.search.is_empty() {
                actions.push(Action::Search(String::new()));
            }
            if app.open_chat.is_some() {
                actions.push(Action::FocusComposer);
            }
        } else if app.chat_search_visible() {
            actions.push(Action::CloseChatSearch);
        } else if app.open_chat.is_some() {
            actions.push(Action::CloseChat);
        } else if app.locked_folder {
            actions.push(Action::CloseLockedFolder);
        }
    }
    // Enter sends a recording because the text field is hidden.
    if app.recording.is_some()
        && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
    {
        actions.push(Action::SendRecording);
    }
    // Alt+Up/Down switches chats without leaving the composer, and so do
    // Ctrl+Shift+[ and Ctrl+Shift+], WhatsApp's own keys. With Shift held,
    // US-style layouts report the brackets as braces, so both spellings
    // count; a layout with another character on the shifted key has Alt.
    let step = ctx.input_mut(|input| {
        let brackets = Modifiers::COMMAND | Modifiers::SHIFT;
        let mut pressed = |modifiers: Modifiers, keys: &[Key]| {
            keys.iter().any(|key| input.consume_key(modifiers, *key))
        };
        if pressed(Modifiers::ALT, &[Key::ArrowDown])
            || pressed(brackets, &[Key::CloseBracket, Key::CloseCurlyBracket])
        {
            1
        } else if pressed(Modifiers::ALT, &[Key::ArrowUp])
            || pressed(brackets, &[Key::OpenBracket, Key::OpenCurlyBracket])
        {
            -1
        } else {
            0
        }
    });
    // Numbered shortcuts use the same ordering and filters as the sidebar.
    let number = if app.page == Page::Chats
        && app.dialog.is_none()
        && !app.show_update
        && app.picker.is_none()
        && app.reaction_target.is_none()
        && app.recording.is_none()
        && !menu_open
    {
        ctx.input_mut(take_chat_number)
    } else {
        None
    };
    if step != 0 || number.is_some() {
        step_chat(app, step, number, &mut actions);
    }
    // Arrow Up in an empty composer edits the user's most recent message, as
    // WhatsApp does: when the composer is focused, or nothing is, as after a
    // click on the chat's background. The key keeps its normal meaning
    // everywhere else: it navigates open overlays, focused messages and
    // lists, and moves the cursor in a non-empty field.
    let nothing_focused = ctx.memory(|memory| memory.focused().is_none());
    let edit_previous = (composer_focused || nothing_focused)
        && app.chat_view()
        && app.open_chat.is_some()
        && app
            .open_chat
            .as_deref()
            .and_then(|id| app.chat(id))
            .is_some_and(Chat::can_send)
        && app.composer.is_empty()
        && app.pending.is_empty()
        && app.editing.is_none()
        && app.picker.is_none()
        && app.reaction_target.is_none()
        && app.dialog.is_none()
        && !app.show_update
        && app.recording.is_none()
        && !menu_open
        && ctx.input_mut(|input| take_plain(input, Key::ArrowUp));
    if let Some(id) = edit_previous.then(|| app.previous_own_editable()).flatten() {
        actions.push(Action::Edit(id));
    }
    app.actions.extend(actions);
}

/// Recognizes native Copy and plain Command/Ctrl+C presses.
fn is_copy_event(event: &egui::Event) -> bool {
    matches!(event, egui::Event::Copy)
        || matches!(event, egui::Event::Key {
            key: Key::C, pressed: true, modifiers, ..
        } if (modifiers.command || modifiers.ctrl)
            && !modifiers.alt && !modifiers.shift)
}

/// Takes an exact Command/Ctrl+1..9 press, leaving modified number keys alone.
/// Opens the chat `step` places below the open one in the list (above it
/// when negative, wrapping around), or the list's `number`th chat.
pub(crate) fn step_chat(
    app: &mut App,
    step: i64,
    number: Option<usize>,
    actions: &mut Vec<Action>,
) {
    let visible = app.visible_chats();
    if visible.is_empty() {
        return;
    }
    let current = app
        .open_chat
        .as_ref()
        .and_then(|open| visible.iter().position(|chat| chat.id == *open));
    let next = number.unwrap_or_else(|| match current {
        Some(index) => (index as i64 + step).rem_euclid(visible.len() as i64) as usize,
        None => 0,
    });
    if let Some(next) = visible.get(next).map(|chat| chat.id.clone()) {
        if number.is_some() {
            app.search_selected = None;
        }
        // Stepping through the Unread list must not shift it underfoot.
        if app.search.trim().is_empty() && !app.show_archived {
            actions.push(Action::KeepUnread(next.clone()));
        }
        app.scroll_chat_into_view = Some(next.clone());
        actions.push(Action::OpenChat(next));
    }
}

fn take_chat_number(input: &mut egui::InputState) -> Option<usize> {
    let keys = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    let mut number = None;
    input.events.retain(|event| {
        if number.is_none()
            && let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            && modifiers.matches_exact(Modifiers::COMMAND)
            && let Some(index) = keys.iter().position(|candidate| candidate == key)
        {
            number = Some(index);
            return false;
        }
        true
    });
    number
}

/// Takes Ctrl+Shift+1 or Ctrl+Shift+2 (Cmd on macOS), the rail's Chats and
/// Calls, and says which. It goes by the key's place on the keyboard: with
/// Shift held, each layout reports the digit as a symbol of its own.
fn take_destination(input: &mut egui::InputState) -> Option<u8> {
    let mut destination = None;
    input.events.retain(|event| {
        if destination.is_none()
            && let egui::Event::Key {
                key,
                physical_key,
                pressed: true,
                modifiers,
                ..
            } = event
            && modifiers.matches_exact(Modifiers::COMMAND | Modifiers::SHIFT)
        {
            destination = match physical_key.unwrap_or(*key) {
                Key::Num1 => Some(1),
                Key::Num2 => Some(2),
                _ => None,
            };
            return destination.is_none();
        }
        true
    });
    destination
}

/// Removes this frame's first plain (unmodified) press of `key`, if any, and
/// reports whether one was found. `consume_key` is unsuitable here: it also
/// matches the key with Shift or Alt held, and a plain binding must leave
/// those combinations, such as Shift+Home for text selection, alone.
pub(super) fn take_plain(input: &mut egui::InputState, key: Key) -> bool {
    let mut taken = false;
    input.events.retain(|event| {
        if taken {
            return true;
        }
        let matches = matches!(
            event,
            egui::Event::Key {
                key: found,
                pressed: true,
                modifiers,
                ..
            } if *found == key && *modifiers == Modifiers::NONE
        );
        taken |= matches;
        !matches
    });
    taken
}

/// Handles keys while the image preview is open. No chat shortcut runs, and
/// typing and clipboard input are swallowed; Left/Right browse photos, while
/// Tab, Enter, Space and Up/Down stay for the preview's own controls.
fn preview_keys(app: &mut App, ctx: &egui::Context) {
    let mut actions = Vec::new();
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Escape) {
            actions.push(Action::CloseImagePreview);
        }
        let copy_shortcut = input.consume_key(Modifiers::COMMAND, Key::C)
            || input.consume_key(Modifiers::CTRL, Key::C);
        // The header leaves the copy action out while a clip is on screen, so
        // the shortcut does the same: copying a clip would decode a video as an
        // image and fail.
        if copy_shortcut
            && let Some(preview) = &app.image_preview
            && let Some(path) = preview.path()
            && !preview.shows_video(&app.viewer_media)
        {
            actions.push(Action::CopyImage(path.to_owned()));
        }
        let mut event_actions = Vec::new();
        for event in &input.events {
            if let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } = event
            {
                event_actions.extend(crate::image_preview::preview_action(*key, *modifiers));
            }
        }
        // A clip has no zoom, as its header has no zoom controls.
        let clip = app
            .image_preview
            .as_ref()
            .is_some_and(|preview| preview.shows_video(&app.viewer_media));
        if clip {
            event_actions.retain(|action| {
                !matches!(
                    action,
                    Action::ZoomImageIn
                        | Action::ZoomImageOut
                        | Action::FitImage
                        | Action::ImageActualSize
                )
            });
        }
        actions.extend(event_actions);
        input
            .events
            .retain(|event| !crate::image_preview::consumes_key(event));
    });
    app.actions.extend(actions);
}

/// Handles keys while a PDF is open. No chat shortcut runs. Escape closes
/// the search, then the viewer; Ctrl+F searches; +, - and 0 zoom, with Ctrl
/// or alone while the search field does not have the keyboard, as in the
/// media viewer; Ctrl+A selects the pages' text and
/// Ctrl+C copies what is selected. Typing reaches the search field when it
/// has the keyboard and nothing else; the arrows, Page Up and Down, Space,
/// Home and End are left for the pages to scroll by.
fn pdf_keys(app: &mut App, ctx: &egui::Context) {
    let searching = app
        .pdf_viewer
        .as_ref()
        .is_some_and(|viewer| viewer.search.open);
    let selecting = app
        .pdf_viewer
        .as_ref()
        .is_some_and(|viewer| viewer.selection().is_some());
    let typing = ctx.text_edit_focused();
    let mut actions = Vec::new();
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Escape) {
            actions.push(if searching {
                Action::ClosePdfSearch
            } else {
                Action::ClosePdf
            });
        }
        if input.consume_key(Modifiers::COMMAND, Key::F) {
            actions.push(Action::FindInPdf);
        }
        // Copy and Select all reach the pages' text while the search field
        // does not have the keyboard.
        if !typing {
            if selecting && input.events.iter().any(is_copy_event) {
                actions.push(Action::CopyPdfText);
            }
            if input.consume_key(Modifiers::COMMAND, Key::A) {
                actions.push(Action::SelectAllPdfText);
            }
        }
        actions.extend(
            super::viewer_bar::zoom_keys(input, typing)
                .into_iter()
                .map(super::viewer_bar::pdf_zoom),
        );
        if !typing {
            input
                .events
                .retain(|event| !crate::image_preview::consumes_key(event));
        }
    });
    app.actions.extend(actions);
}

/// Handles keys while a Markdown document (or a Word, Excel or PowerPoint
/// file) is open: no chat shortcut runs. Escape closes the search, then the
/// document; Ctrl+F searches, Ctrl+U switches to its source and back, and
/// +, - and 0
/// zoom its text as the media viewer zooms a picture; the arrows,
/// Page Up and Down, Space, Home and End are left for it to scroll by, and
/// Ctrl+C for the text swept in it.
fn markdown_keys(app: &mut App, ctx: &egui::Context) {
    let typing = ctx.text_edit_focused();
    let searching = app
        .markdown_viewer
        .as_ref()
        .is_some_and(|reader| reader.search.open);
    let mut actions = Vec::new();
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Escape) {
            actions.push(if searching {
                Action::CloseMarkdownSearch
            } else {
                Action::CloseMarkdown
            });
        }
        if input.consume_key(Modifiers::COMMAND, Key::F) {
            actions.push(Action::FindInMarkdown);
        }
        if input.consume_key(Modifiers::COMMAND, Key::U) {
            actions.push(Action::ToggleMarkdownSource);
        }
        actions.extend(
            super::viewer_bar::zoom_keys(input, typing)
                .into_iter()
                .map(super::viewer_bar::markdown_zoom),
        );
        if !typing {
            // Copy stays, for the text swept in the document, and so does
            // what is typed while the search opens: its field takes it once
            // drawn, so letters typed straight after Ctrl+F are kept.
            input.events.retain(|event| {
                matches!(event, egui::Event::Copy)
                    || (searching && matches!(event, egui::Event::Text(_) | egui::Event::Paste(_)))
                    || !crate::image_preview::consumes_key(event)
            });
        }
    });
    app.actions.extend(actions);
}

/// Binds the next key pressed to push to talk, for Settings. Nothing else
/// sees the press; Escape cancels without binding.
fn capture_push_to_talk_key(app: &mut App, ctx: &egui::Context) {
    let Some(key) = ctx.input(|input| crate::voice_input::pressed_key(&input.events)) else {
        return;
    };
    ctx.input_mut(|input| {
        input
            .events
            .retain(|event| !matches!(event, egui::Event::Key { .. } | egui::Event::Text(_)));
    });
    app.push_to_talk.capturing = false;
    if key != Key::Escape {
        app.actions
            .push(Action::SetPushToTalkKey(key.name().to_owned()));
    }
}

/// Reads whether the push to talk key is held during a connected call.
///
/// While it applies the key is push to talk's alone: a focused button does
/// not click, and on the call screen the composer under it types nothing.
/// With the call screen put aside, a key that types gives way to a focused
/// text field, so a message can still be written.
fn push_to_talk(app: &mut App, ctx: &egui::Context) {
    let connected = app
        .call
        .as_ref()
        .is_some_and(|call| call.phase.is_connected());
    let key = app.settings.push_to_talk_key();
    let surface = app.call_surface_open();
    let applies = app.settings.push_to_talk
        && connected
        && app.window_focused
        && (surface || !ctx.text_edit_focused() || crate::voice_input::free_while_typing(key));
    if !applies {
        app.push_to_talk.key_held = false;
        return;
    }
    app.push_to_talk.key_held = ctx.input(|input| input.key_down(key));
    let typing = surface && !crate::voice_input::free_while_typing(key);
    ctx.input_mut(|input| {
        input.events.retain(|event| match event {
            egui::Event::Key { key: pressed, .. } => *pressed != key,
            egui::Event::Text(_) => !typing,
            _ => true,
        });
    });
}

/// Handles keys while the cropper covers the window: Escape leaves the
/// staged picture alone, Enter keeps the crop.
fn editor_keys(app: &mut App, ctx: &egui::Context) {
    let mut actions = Vec::new();
    if app.picker.is_some() {
        // The picker opened over it keeps its own keys; Escape closes it.
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            app.actions.push(Action::ClosePicker);
        }
        return;
    }
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Escape) {
            actions.push(Action::CancelPictureEdit);
        }
        if input.consume_key(Modifiers::NONE, Key::Enter) {
            actions.push(Action::ApplyPictureEdit);
        }
    });
    app.actions.extend(actions);
}

/// Handles a playing clip's keys while the viewer shows it: Space plays or
/// pauses, M mutes, S changes the speed, and the arrows jump five seconds, as
/// they step through the album only while a picture is on the stage. Escape
/// closes the viewer, which puts a video back in its message.
fn video_keys(app: &mut App, ctx: &egui::Context) {
    let Some((message, path)) = app
        .video
        .message()
        .map(str::to_owned)
        .zip(app.video.path().map(std::path::Path::to_owned))
    else {
        return;
    };
    // Only the clip on the viewer: anything else was stopped as it opened.
    let on_screen = app.image_preview.as_ref().is_some_and(|preview| {
        preview.message() == message
            && preview.shows_video(&app.viewer_media)
            && preview.clip_path() == Some(path.as_path())
    });
    if !on_screen {
        return;
    }
    let status = app.video.status(&message);
    let jump = |seconds: f32| {
        let status = status.as_ref()?;
        let total = status.total.as_secs_f32();
        (total > 0.0).then(|| Action::SeekVideo {
            message: message.clone(),
            fraction: ((status.position.as_secs_f32() + seconds) / total).clamp(0.0, 1.0),
        })
    };
    let mut actions = Vec::new();
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Space) {
            actions.push(Action::PlayVideo {
                message: message.clone(),
                path: path.clone(),
            });
        }
        if input.consume_key(Modifiers::NONE, Key::M) {
            actions.push(Action::ToggleVideoSound);
        }
        if input.consume_key(Modifiers::NONE, Key::S) {
            actions.push(Action::CycleVideoSpeed);
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
            actions.extend(jump(-5.0));
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
            actions.extend(jump(5.0));
        }
    });
    app.actions.extend(actions);
}

/// Handles keys while a sticker is shown large: Escape closes it, and no
/// chat shortcut or typing reaches the chat behind it.
fn sticker_view_keys(app: &mut App, ctx: &egui::Context) {
    let close = ctx.input_mut(|input| {
        let close = input.consume_key(Modifiers::NONE, Key::Escape);
        input
            .events
            .retain(|event| !crate::image_preview::consumes_key(event));
        close
    });
    if close {
        app.actions.push(Action::CloseStickerPreview);
    }
}

/// Ctrl+F searches the open chat, as in WhatsApp, the chat list when no
/// chat is open, and the settings on the Settings page.
fn find_action(app: &App) -> Action {
    match app.page {
        Page::Settings => Action::FocusSettingsSearch,
        Page::Chats | Page::Calls if app.open_chat.is_some() => Action::OpenChatSearch,
        _ => Action::FocusSearch,
    }
}

/// Ctrl+E archives the open chat, or unarchives an archived one, as in
/// WhatsApp. Archiving closes the chat, as the chat menus do.
fn archive_action(app: &App) -> Option<Action> {
    if !app.chat_view()
        || app.dialog.is_some()
        || app.show_update
        || app.picker.is_some()
        || app.reaction_target.is_some()
        || app.recording.is_some()
    {
        return None;
    }
    let chat = app.chat(app.open_chat.as_deref()?)?;
    Some(Action::SetArchived(chat.id.clone(), !chat.archived))
}

/// Ctrl+Shift+A shows the next linked number, in the switcher's order and
/// wrapping after the last. An account still being added is left through
/// its own Cancel, not by this shortcut.
fn next_account_action(app: &App) -> Option<Action> {
    if !app.has_several_accounts()
        || app.adding_account
        || app.dialog.is_some()
        || app.show_update
        || app.picker.is_some()
        || app.reaction_target.is_some()
        || app.recording.is_some()
    {
        return None;
    }
    let next = (app.active + 1) % app.accounts.len();
    Some(Action::SwitchAccount(app.accounts[next].id.clone()))
}

/// Shortcuts shown in the help dialog.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+K / Ctrl+Shift+F", "Search chats"),
    ("Ctrl+F", "Search the open chat or the settings"),
    (
        "↑ / ↓, Enter",
        "Walk the open chat's search results and jump to one",
    ),
    ("Ctrl+L", "Focus the message input"),
    ("Ctrl+Tab", "Switch between the last two chats"),
    ("Alt+↑ / Alt+↓", "Previous / next chat"),
    ("Ctrl+Shift+[ / ]", "Previous / next chat, as in WhatsApp"),
    ("Ctrl+1..9", "Open a chat by its position in the chat list"),
    ("Ctrl+Shift+1", "Chats"),
    ("Ctrl+Shift+2", "Calls"),
    ("↑", "Edit the previous message (when the input is empty)"),
    ("Enter", "Send (Shift+Enter for a new line)"),
    (
        "Escape",
        "Dismiss the current action, return from search, Calls or Starred, or close the chat",
    ),
    ("Ctrl+N", "New chat or message yourself"),
    ("Ctrl+E", "Archive or unarchive the open chat"),
    ("Ctrl+Shift+A", "Switch to the next linked number"),
    (
        "Ctrl+V",
        "Paste text, or stage a picture from the clipboard",
    ),
    ("Ctrl+C", "Copy the selected messages"),
    ("Ctrl+B", "Collapse or expand the chat list"),
    ("Ctrl+End", "Jump to the newest message"),
    ("PgUp / PgDn", "Scroll the open chat by a page"),
    (
        "Home / End",
        "Top / bottom of the open chat (when the input is empty)",
    ),
    ("Ctrl+,", "Settings"),
    ("Ctrl++ / Ctrl+-", "Zoom in / out"),
    ("Ctrl+0", "Reset zoom"),
    ("← / →", "Previous / next item in the media viewer"),
    ("? / Ctrl+/", "Keyboard shortcuts (? when not typing)"),
    ("Ctrl+Shift+L", "Lock Zeus (with an app lock password)"),
    ("Ctrl+W", "Close the window (Zeus remains in the tray)"),
    ("Ctrl+Q", "Quit"),
];

/// Uses Command and Option labels on macOS.
pub fn label(keys: &str) -> String {
    if cfg!(target_os = "macos") {
        keys.replace("Ctrl", "⌘")
            .replace("Strg", "⌘")
            .replace("Alt", "⌥")
    } else {
        keys.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_f_searches_the_open_chat_the_list_or_the_settings() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        assert!(matches!(find_action(&app), Action::FocusSearch));
        app.open_chat = Some("1@s.whatsapp.net".into());
        app.page = Page::Chats;
        assert!(matches!(find_action(&app), Action::OpenChatSearch));
        app.page = Page::Settings;
        assert!(matches!(find_action(&app), Action::FocusSettingsSearch));
        app.page = Page::Wallpaper;
        assert!(matches!(find_action(&app), Action::FocusSearch));
    }

    #[test]
    fn escape_clears_the_settings_search_before_leaving_settings() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.page = Page::Settings;
        app.settings_search = "sound".into();
        let ctx = egui::Context::default();
        escape(&mut app, &ctx);
        assert!(
            matches!(app.actions.as_slice(), [Action::SearchSettings(text)] if text.is_empty())
        );
        app.actions.clear();
        app.settings_search.clear();
        escape(&mut app, &ctx);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::Open(Page::Chats)]
        ));
    }

    #[test]
    fn escape_leaves_the_calls_page() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.page = Page::Calls;
        escape(&mut app, &egui::Context::default());
        assert!(matches!(
            app.actions.as_slice(),
            [Action::Open(Page::Chats)]
        ));
    }

    #[test]
    fn escape_closes_the_new_call_list_then_returns_to_the_chats() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.page = Page::Calls;
        app.new_call = true;
        app.open_chat = Some("ada@s.whatsapp.net".into());
        app.picked_call = Some(("ada@s.whatsapp.net".into(), "call-1".into()));
        let ctx = egui::Context::default();
        escape(&mut app, &ctx);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::ShowNewCall(false)]
        ));
        app.actions.clear();
        app.new_call = false;
        // Beside the history, the picked chat stays open on the way out.
        escape(&mut app, &ctx);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::Open(Page::Chats)]
        ));
    }

    /// Escape leaves the call screen rather than the call.
    ///
    /// The window shrinks back first and only the next Escape puts the surface aside, and neither
    /// one hangs up: a call the reader stepped away from is still running behind the bar. This is
    /// the rule the whole call surface turns on, so it is checked through the real key handler
    /// rather than only through the actions it pushes.
    #[test]
    fn escape_leaves_the_call_screen_without_ending_the_call() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.call = Some(crate::calls::CallUpdate {
            generation: 1,
            chat: "1@s.whatsapp.net".to_owned(),
            direction: crate::model::CallDirection::Outgoing,
            video: false,
            phase: crate::calls::CallPhase::Active,
            started: Some(std::time::Instant::now()),
            muted: false,
            peer_muted: false,
            camera_on: false,
            remote_video: false,
            video_requested: false,
            outcome: None,
            peer_audio: None,
            lost_devices: Vec::new(),
            microphone: None,
            speaker: None,
            camera: None,
            group: None,
        });
        app.call_fullscreen = true;
        let ctx = egui::Context::default();
        escape(&mut app, &ctx);
        assert!(
            matches!(app.actions.as_slice(), [Action::ToggleCallFullscreen]),
            "the window shrinks back first: {:?}",
            app.actions
        );
        app.actions.clear();
        // The window is back at its normal size, which is what that action does, so the next
        // Escape reaches the surface rather than the full-screen state.
        app.call_fullscreen = false;
        escape(&mut app, &ctx);
        assert!(
            matches!(app.actions.as_slice(), [Action::LeaveCallSurface]),
            "and only then does the surface step aside: {:?}",
            app.actions
        );
        assert!(
            !app.actions
                .iter()
                .any(|action| matches!(action, Action::HangupCall)),
            "neither Escape hangs up"
        );
        assert_eq!(
            app.call.as_ref().map(|call| call.phase),
            Some(crate::calls::CallPhase::Active),
            "Escape never ends the call"
        );
    }

    /// Copy is for a picture. The header leaves the action out while a clip is
    /// on screen, and the shortcut follows the same rule rather than decoding a
    /// video as an image and failing.
    #[test]
    fn ctrl_c_does_not_copy_a_clip_from_the_viewer() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let ctx = egui::Context::default();
        let copy = |app: &mut App, ctx: &egui::Context| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: Key::C,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::CTRL,
                    }],
                    ..Default::default()
                },
                |ui| handle(app, ui.ctx()),
            );
            output.textures_delta.clear();
        };
        let showing = |path: &str, message: &str| {
            Some(crate::image_preview::PreviewState::new(
                Some(std::path::PathBuf::from(path)),
                "fixture".into(),
                message.into(),
            ))
        };
        app.image_preview = showing("/cache/photo.png", "m1");
        copy(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::CopyImage(_)]));
        app.actions.clear();
        app.image_preview = showing("/cache/clip.mp4", "m2");
        copy(&mut app, &ctx);
        assert!(app.actions.is_empty(), "a clip is played, not copied");
    }

    fn escape(app: &mut App, ctx: &egui::Context) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| handle(app, ui.ctx()),
        );
        output.textures_delta.clear();
    }

    #[test]
    fn escape_folds_the_day_filter_then_the_search_pane_then_the_chat() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.page = Page::Chats;
        app.open_chat = Some("fixture".into());
        app.chat_search_open = true;
        app.chat_search_calendar = true;
        let ctx = egui::Context::default();
        escape(&mut app, &ctx);
        assert!(!app.chat_search_calendar);
        assert!(app.actions.is_empty(), "the pane stays for now");
        escape(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::CloseChatSearch]));
        app.actions.clear();
        // Settings hide the pane, so Escape leaves them instead.
        app.page = Page::Settings;
        escape(&mut app, &ctx);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::Open(Page::Chats)]
        ));
    }

    #[test]
    fn escape_returns_from_the_media_view_then_closes_the_info_panel() {
        use crate::model::{InfoPanel, InfoView, MediaTab};
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.page = Page::Chats;
        app.open_chat = Some("fixture".into());
        app.info = Some(InfoPanel {
            chat: "fixture".into(),
            view: InfoView::Media(MediaTab::Links),
        });
        let ctx = egui::Context::default();
        escape(&mut app, &ctx);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::ShowInfo(InfoView::Overview)]
        ));
        app.actions.clear();
        app.info.as_mut().unwrap().view = InfoView::Overview;
        // A group rename in the panel is cancelled before the panel closes.
        app.group_name_edit = Some("Rust".into());
        escape(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::CloseGroupName]));
        app.actions.clear();
        app.group_name_edit = None;
        escape(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::CloseInfo]));
    }

    /// What the composer is in the middle of goes first: a reply, an edit,
    /// staged files and suggestions are cancelled before the panel closes,
    /// and a focused composer with nothing to cancel still closes the panel
    /// rather than the chat.
    #[test]
    fn escape_cancels_composer_state_before_closing_the_info_panel() {
        use crate::model::{InfoPanel, InfoView};
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.page = Page::Chats;
        app.open_chat = Some("fixture".into());
        app.info = Some(InfoPanel {
            chat: "fixture".into(),
            view: InfoView::Overview,
        });
        let ctx = egui::Context::default();
        app.reply_to = Some("reply".into());
        escape(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::CancelReply]));
        assert!(app.info.is_some(), "the panel stays");
        app.actions.clear();
        app.reply_to = None;
        app.emoji_start = Some(0);
        escape(&mut app, &ctx);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::CloseEmojiSuggestions]
        ));
        app.actions.clear();
        app.emoji_start = None;
        app.stage(crate::app::Pending::File("unsent.png".into()));
        escape(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::ClearPending]));
        app.actions.clear();
        app.pending.clear();
        ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("composer-text")));
        escape(&mut app, &ctx);
        assert!(
            matches!(app.actions.as_slice(), [Action::CloseInfo]),
            "the panel, not the chat: {:?}",
            app.actions
        );
    }

    #[test]
    fn escape_cancels_a_contact_rename_and_keeps_the_info_panel() {
        use crate::model::{InfoPanel, InfoView};
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.page = Page::Chats;
        app.open_chat = Some("fixture".into());
        app.info = Some(InfoPanel {
            chat: "fixture".into(),
            view: InfoView::Overview,
        });
        app.contact_edit = Some(("Ada".into(), String::new()));
        let ctx = egui::Context::default();
        escape(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::CloseContactEdit]));
    }

    #[test]
    fn focus_input_shortcut_only_targets_an_available_composer() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let ctx = egui::Context::default();
        for (page, chat, dialog, expected) in [
            (Page::Chats, Some("fixture"), None, true),
            (Page::Chats, None, None, false),
            (Page::Settings, Some("fixture"), None, false),
            (Page::Chats, Some("fixture"), Some(Dialog::Shortcuts), false),
        ] {
            app.page = page;
            app.open_chat = chat.map(str::to_owned);
            app.dialog = dialog;
            app.actions.clear();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: Key::L,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    }],
                    ..Default::default()
                },
                |ui| handle(&mut app, ui.ctx()),
            );
            output.textures_delta.clear();
            assert_eq!(
                matches!(app.actions.as_slice(), [Action::FocusComposer]),
                expected
            );
        }
    }

    #[test]
    fn escape_returns_from_search_and_reply_before_closing_the_chat() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.page = Page::Chats;
        app.open_chat = Some("fixture".into());
        let ctx = egui::Context::default();
        app.reply_to = Some("reply".into());
        escape(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::CancelReply]));
        app.actions.clear();
        app.reply_to = None;
        app.search = "Ada".into();
        escape(&mut app, &ctx);
        assert!(
            matches!(app.actions.as_slice(), [Action::Search(text), Action::FocusComposer] if text.is_empty())
        );
        app.actions.clear();
        app.search.clear();
        escape(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::CloseChat]));
    }

    #[test]
    fn escape_closes_a_readers_search_before_the_reader() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let path = root.path().join("notes.md");
        std::fs::write(&path, "# Notes\n\nSome text.\n").unwrap();
        let mut reader =
            crate::markdown::Reader::open(path, "notes.md".into(), "chat".into(), String::new())
                .unwrap();
        let ctx = egui::Context::default();
        reader.find(&ctx);
        app.markdown_viewer = Some(reader);
        escape(&mut app, &ctx);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::CloseMarkdownSearch]
        ));
        app.actions.clear();
        app.markdown_viewer.as_mut().unwrap().close_search();
        escape(&mut app, &ctx);
        assert!(matches!(app.actions.as_slice(), [Action::CloseMarkdown]));
    }

    #[test]
    fn letters_typed_as_a_readers_search_opens_reach_its_field() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let path = root.path().join("notes.md");
        std::fs::write(&path, "Some text.\n").unwrap();
        let mut reader =
            crate::markdown::Reader::open(path, "notes.md".into(), "chat".into(), String::new())
                .unwrap();
        let ctx = egui::Context::default();
        reader.find(&ctx);
        app.markdown_viewer = Some(reader);
        let mut kept = Vec::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Text("d".into())],
                ..Default::default()
            },
            |ui| {
                handle(&mut app, ui.ctx());
                kept = ui.ctx().input(|input| input.events.clone());
            },
        );
        output.textures_delta.clear();
        assert_eq!(kept, [egui::Event::Text("d".into())]);
    }

    #[test]
    fn escape_closes_the_update_before_touching_an_unfinished_message() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.show_update = true;
        app.page = Page::Settings;
        app.reply_to = Some("reply-fixture".into());
        app.stage(crate::app::Pending::File("unsent.png".into()));
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| handle(&mut app, ui.ctx()),
        );
        output.textures_delta.clear();
        assert!(matches!(app.actions.as_slice(), [Action::CloseUpdate]));
    }

    fn app_with_chats(count: usize) -> (tempfile::TempDir, App, Vec<String>) {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let ids: Vec<String> = (0..count)
            .map(|index| format!("49170000{index:04}@s.whatsapp.net"))
            .collect();
        for (index, id) in ids.iter().enumerate() {
            let mut chat = Chat::new(id.clone(), format!("Chat {index:02}"));
            chat.last_activity = 100 - index as i64;
            app.chats.push(chat);
        }
        app.page = Page::Chats;
        (root, app, ids)
    }

    /// Runs `handle` on one key press and reports whether the press was left
    /// for the views, as every press that is not a shortcut must be.
    fn press(app: &mut App, ctx: &egui::Context, key: Key, modifiers: Modifiers) -> bool {
        let mut survived = false;
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            },
            |ui| {
                handle(app, ui.ctx());
                survived = ui.ctx().input(|input| {
                    input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Key {
                                key: found,
                                pressed: true,
                                ..
                            } if *found == key
                        )
                    })
                });
            },
        );
        output.textures_delta.clear();
        survived
    }

    /// Ctrl+Q (Command+Q on macOS) quits, with or without Shift, while Alt
    /// (Ctrl+Alt+Q, AltGr+Q) leaves the press for the focused text field.
    #[test]
    fn alt_q_never_quits_but_the_quit_shortcut_still_does() {
        let (_root, mut app, _) = app_with_chats(1);
        let ctx = egui::Context::default();
        for command in [
            Modifiers::COMMAND,
            Modifiers::CTRL | Modifiers::COMMAND,
            Modifiers::MAC_CMD | Modifiers::COMMAND,
        ] {
            for shift in [Modifiers::NONE, Modifiers::SHIFT] {
                app.actions.clear();
                assert!(press(
                    &mut app,
                    &ctx,
                    Key::Q,
                    command | shift | Modifiers::ALT
                ));
                assert!(
                    !app.actions
                        .iter()
                        .any(|action| matches!(action, Action::Quit))
                );
                app.actions.clear();
                assert!(!press(&mut app, &ctx, Key::Q, command | shift));
                assert!(
                    app.actions
                        .iter()
                        .any(|action| matches!(action, Action::Quit))
                );
            }
        }
    }

    /// Q without the command key, with or without Shift or Alt (Option+Q on
    /// macOS), is typing and neither quits nor is taken.
    #[test]
    fn q_without_the_command_key_is_left_for_typing() {
        let (_root, mut app, _) = app_with_chats(1);
        let ctx = egui::Context::default();
        for modifiers in [
            Modifiers::NONE,
            Modifiers::SHIFT,
            Modifiers::ALT,
            Modifiers::ALT | Modifiers::SHIFT,
        ] {
            app.actions.clear();
            assert!(press(&mut app, &ctx, Key::Q, modifiers));
            assert!(
                !app.actions
                    .iter()
                    .any(|action| matches!(action, Action::Quit))
            );
        }
    }

    /// The modifiers a real Ctrl+Shift press carries on Linux and Windows,
    /// and a real Cmd+Shift press on macOS.
    fn ctrl_shift() -> [Modifiers; 3] {
        [
            Modifiers::COMMAND | Modifiers::SHIFT,
            Modifiers {
                ctrl: true,
                command: true,
                shift: true,
                ..Modifiers::NONE
            },
            Modifiers {
                mac_cmd: true,
                command: true,
                shift: true,
                ..Modifiers::NONE
            },
        ]
    }

    #[test]
    fn bracket_shortcuts_step_to_the_previous_and_next_chat() {
        let (_root, mut app, ids) = app_with_chats(3);
        app.open_chat = Some(ids[1].clone());
        let ctx = egui::Context::default();
        // With Shift held, US-style layouts report the brackets as braces.
        for modifiers in ctrl_shift() {
            for (key, expected) in [
                (Key::CloseBracket, &ids[2]),
                (Key::CloseCurlyBracket, &ids[2]),
                (Key::OpenBracket, &ids[0]),
                (Key::OpenCurlyBracket, &ids[0]),
            ] {
                app.actions.clear();
                app.scroll_chat_into_view = None;
                let survived = press(&mut app, &ctx, key, modifiers);
                assert!(!survived, "{key:?} with {modifiers:?} reached the views");
                assert!(
                    app.actions.contains(&Action::OpenChat(expected.clone())),
                    "{key:?} with {modifiers:?} opens {expected}: {:?}",
                    app.actions
                );
                assert_eq!(app.scroll_chat_into_view.as_ref(), Some(expected));
            }
        }
    }

    #[test]
    fn numbered_shortcuts_open_each_position_with_platform_command_modifiers() {
        let (_root, mut app, ids) = app_with_chats(9);
        let ctx = egui::Context::default();
        for modifiers in ctrl_shift().map(|modifiers| Modifiers {
            shift: false,
            ..modifiers
        }) {
            for (key, expected) in [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
            ]
            .into_iter()
            .zip(&ids)
            {
                app.actions.clear();
                app.scroll_chat_into_view = None;
                assert!(!press(&mut app, &ctx, key, modifiers));
                assert!(app.actions.contains(&Action::OpenChat(expected.clone())));
                assert_eq!(app.scroll_chat_into_view.as_ref(), Some(expected));
            }
        }
    }

    #[test]
    fn numbered_shortcuts_follow_pins_filters_search_and_archived_order() {
        let (_root, mut app, ids) = app_with_chats(4);
        let ctx = egui::Context::default();
        app.chats[3].pinned = true;
        app.chats[2].archived = true;
        app.chats[1].locked = true;
        assert!(!press(&mut app, &ctx, Key::Num1, Modifiers::COMMAND));
        assert!(app.actions.contains(&Action::OpenChat(ids[3].clone())));
        app.actions.clear();
        assert!(!press(&mut app, &ctx, Key::Num2, Modifiers::COMMAND));
        assert!(app.actions.contains(&Action::OpenChat(ids[0].clone())));

        app.chat_filter = crate::model::ChatFilter::Unread;
        app.chats[0].unread = 1;
        app.actions.clear();
        press(&mut app, &ctx, Key::Num1, Modifiers::COMMAND);
        assert!(app.actions.contains(&Action::OpenChat(ids[0].clone())));
        assert!(app.actions.contains(&Action::KeepUnread(ids[0].clone())));

        app.search = "Chat 02".into();
        app.search_selected = Some(ids[0].clone());
        app.actions.clear();
        press(&mut app, &ctx, Key::Num9, Modifiers::COMMAND);
        assert!(app.actions.is_empty());
        assert_eq!(app.search_selected.as_ref(), Some(&ids[0]));
        press(&mut app, &ctx, Key::Num1, Modifiers::COMMAND);
        assert_eq!(app.actions, [Action::OpenChat(ids[2].clone())]);
        assert!(app.search_selected.is_none());

        app.search.clear();
        app.show_archived = true;
        app.actions.clear();
        press(&mut app, &ctx, Key::Num1, Modifiers::COMMAND);
        assert_eq!(app.actions, [Action::OpenChat(ids[2].clone())]);
    }

    #[test]
    fn numbered_shortcuts_do_not_wrap_missing_positions_or_change_zero_zoom() {
        let (_root, mut app, ids) = app_with_chats(2);
        let ctx = egui::Context::default();
        app.open_chat = Some(ids[0].clone());
        for key in [Key::Num3, Key::Num9] {
            assert!(!press(&mut app, &ctx, key, Modifiers::COMMAND));
            assert!(app.actions.is_empty());
            assert!(app.scroll_chat_into_view.is_none());
        }
        app.chats.clear();
        press(&mut app, &ctx, Key::Num1, Modifiers::COMMAND);
        assert!(app.actions.is_empty());
        press(&mut app, &ctx, Key::Num0, Modifiers::COMMAND);
        assert_eq!(app.actions, [Action::ResetZoom]);
    }

    #[test]
    fn numbered_shortcuts_leave_plain_and_modified_numbers_alone() {
        let (_root, mut app, _ids) = app_with_chats(2);
        let ctx = egui::Context::default();
        for modifiers in [
            Modifiers::NONE,
            Modifiers::SHIFT,
            Modifiers::ALT,
            Modifiers::COMMAND | Modifiers::ALT,
        ] {
            assert!(press(&mut app, &ctx, Key::Num1, modifiers));
            assert!(app.actions.is_empty());
        }
    }

    /// Ctrl+Shift+1 and Ctrl+Shift+2 (Cmd on macOS) lead to the rail's
    /// Chats and Calls by where the digit sits, whatever symbol the layout
    /// puts on it with Shift held; Ctrl+1 and Ctrl+2 still open chats.
    #[test]
    fn shifted_digits_lead_to_the_chats_and_the_calls() {
        let (_root, mut app, ids) = app_with_chats(2);
        app.link = crate::backend::LinkStatus::Connected;
        let ctx = egui::Context::default();
        let shifted = |app: &mut App, key: Key, physical: Key| {
            app.actions.clear();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: Some(physical),
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
                    }],
                    ..Default::default()
                },
                |ui| handle(app, ui.ctx()),
            );
            output.textures_delta.clear();
            std::mem::take(&mut app.actions)
        };
        // US layouts report Shift+2 as "@", which egui has no key for, and
        // Shift+1 as "!".
        assert_eq!(
            shifted(&mut app, Key::Num2, Key::Num2),
            [Action::Open(Page::Calls)]
        );
        app.page = Page::Calls;
        assert!(
            shifted(&mut app, Key::Num2, Key::Num2).is_empty(),
            "Calls is not a toggle"
        );
        assert_eq!(
            shifted(&mut app, Key::Exclamationmark, Key::Num1),
            [Action::Open(Page::Chats)]
        );
        app.page = Page::Chats;
        app.show_starred = true;
        assert_eq!(
            shifted(&mut app, Key::Exclamationmark, Key::Num1),
            [Action::ToggleStarred]
        );
        app.show_starred = false;
        assert!(!press(&mut app, &ctx, Key::Num2, Modifiers::COMMAND));
        assert!(app.actions.contains(&Action::OpenChat(ids[1].clone())));
    }

    #[test]
    fn numbered_shortcuts_leave_settings_and_overlays_alone() {
        let (_root, mut app, _ids) = app_with_chats(2);
        let ctx = egui::Context::default();
        app.page = Page::Settings;
        assert!(press(&mut app, &ctx, Key::Num1, Modifiers::COMMAND));
        app.page = Page::Chats;
        app.dialog = Some(Dialog::Shortcuts);
        assert!(press(&mut app, &ctx, Key::Num1, Modifiers::COMMAND));
        app.dialog = None;
        app.show_update = true;
        assert!(press(&mut app, &ctx, Key::Num1, Modifiers::COMMAND));
        app.show_update = false;
        app.reaction_target = Some(("chat-fixture".into(), "message-fixture".into()));
        assert!(press(&mut app, &ctx, Key::Num1, Modifiers::COMMAND));
        assert!(app.actions.is_empty());
    }

    /// One number on screen and a second linked beside it.
    fn app_with_two_numbers() -> (tempfile::TempDir, App) {
        let root = tempfile::tempdir().unwrap();
        let dirs = crate::paths::AppDirs::under(root.path());
        let mut app = App::headless(dirs.clone(), crate::settings::Settings::default()).0;
        let second = crate::account::Account::detached(
            &dirs,
            crate::model::AccountId::parse("2").unwrap(),
            crate::settings::AccountSettings::default(),
        )
        .unwrap()
        .0;
        app.accounts.push(second);
        app.active = 0;
        app.page = Page::Chats;
        (root, app)
    }

    #[test]
    fn ctrl_shift_a_steps_through_linked_numbers_and_wraps() {
        let (_root, mut app) = app_with_two_numbers();
        let ids: Vec<_> = app
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect();
        let ctx = egui::Context::default();
        for modifiers in ctrl_shift() {
            for (active, expected) in [(0, &ids[1]), (1, &ids[0])] {
                app.active = active;
                app.actions.clear();
                assert!(!press(&mut app, &ctx, Key::A, modifiers));
                assert_eq!(app.actions, [Action::SwitchAccount(expected.clone())]);
            }
        }
    }

    #[test]
    fn ctrl_shift_a_needs_a_second_number_that_is_not_being_added() {
        let (_root, mut single, _ids) = app_with_chats(1);
        let ctx = egui::Context::default();
        let ctrl_shift_a = Modifiers::COMMAND | Modifiers::SHIFT;
        assert!(press(&mut single, &ctx, Key::A, ctrl_shift_a));
        assert!(
            single.actions.is_empty(),
            "one number has nothing to switch to"
        );
        let (_root, mut app) = app_with_two_numbers();
        app.adding_account = true;
        assert!(press(&mut app, &ctx, Key::A, ctrl_shift_a));
        assert!(
            app.actions.is_empty(),
            "a number being added keeps its Cancel"
        );
    }

    #[test]
    fn ctrl_shift_a_leaves_dialogs_and_other_combinations_alone() {
        let (_root, mut app) = app_with_two_numbers();
        let ctx = egui::Context::default();
        app.dialog = Some(Dialog::Shortcuts);
        assert!(press(
            &mut app,
            &ctx,
            Key::A,
            Modifiers::COMMAND | Modifiers::SHIFT
        ));
        app.dialog = None;
        for modifiers in [Modifiers::NONE, Modifiers::SHIFT, Modifiers::COMMAND] {
            assert!(press(&mut app, &ctx, Key::A, modifiers));
        }
        assert!(
            !app.actions
                .iter()
                .any(|action| matches!(action, Action::SwitchAccount(_))),
            "{:?}",
            app.actions
        );
    }

    #[test]
    fn ctrl_e_archives_and_unarchives_the_open_chat() {
        let (_root, mut app, ids) = app_with_chats(2);
        app.open_chat = Some(ids[1].clone());
        let ctx = egui::Context::default();
        for modifiers in ctrl_shift().map(|modifiers| Modifiers {
            shift: false,
            ..modifiers
        }) {
            app.chats[1].archived = false;
            app.actions.clear();
            assert!(!press(&mut app, &ctx, Key::E, modifiers));
            assert_eq!(app.actions, [Action::SetArchived(ids[1].clone(), true)]);
            app.chats[1].archived = true;
            app.actions.clear();
            assert!(!press(&mut app, &ctx, Key::E, modifiers));
            assert_eq!(app.actions, [Action::SetArchived(ids[1].clone(), false)]);
        }
    }

    #[test]
    fn ctrl_e_needs_an_open_chat_and_no_overlay() {
        let (_root, mut app, ids) = app_with_chats(1);
        let ctx = egui::Context::default();
        assert!(press(&mut app, &ctx, Key::E, Modifiers::COMMAND));
        assert!(app.actions.is_empty(), "no chat is open");
        app.open_chat = Some(ids[0].clone());
        app.dialog = Some(Dialog::Shortcuts);
        assert!(press(&mut app, &ctx, Key::E, Modifiers::COMMAND));
        app.dialog = None;
        app.page = Page::Settings;
        assert!(press(&mut app, &ctx, Key::E, Modifiers::COMMAND));
        app.page = Page::Chats;
        assert!(press(&mut app, &ctx, Key::E, Modifiers::NONE));
        assert!(app.actions.is_empty());
    }

    #[test]
    fn a_bracket_without_ctrl_and_shift_together_stays_typed() {
        let (_root, mut app, ids) = app_with_chats(3);
        app.open_chat = Some(ids[1].clone());
        let ctx = egui::Context::default();
        let typed = [
            Modifiers::NONE,
            Modifiers::SHIFT,
            Modifiers::COMMAND,
            Modifiers {
                ctrl: true,
                command: true,
                ..Modifiers::NONE
            },
            Modifiers {
                mac_cmd: true,
                command: true,
                ..Modifiers::NONE
            },
            Modifiers::ALT,
            Modifiers::ALT | Modifiers::SHIFT,
        ];
        for modifiers in typed {
            for key in [
                Key::OpenBracket,
                Key::OpenCurlyBracket,
                Key::CloseBracket,
                Key::CloseCurlyBracket,
            ] {
                app.actions.clear();
                let survived = press(&mut app, &ctx, key, modifiers);
                assert!(survived, "{key:?} with {modifiers:?} was consumed");
                assert!(
                    !app.actions
                        .iter()
                        .any(|action| matches!(action, Action::OpenChat(_))),
                    "{key:?} with {modifiers:?} switched chats"
                );
            }
        }
    }

    #[test]
    fn page_keys_scroll_the_open_chat_and_are_consumed() {
        let (_root, mut app, ids) = app_with_chats(1);
        app.open_chat = Some(ids[0].clone());
        let ctx = egui::Context::default();
        for (key, expected) in [
            (Key::PageUp, Action::ScrollPage(Scroll::PageUp)),
            (Key::PageDown, Action::ScrollPage(Scroll::PageDown)),
            (Key::Home, Action::ScrollPage(Scroll::Top)),
            (Key::End, Action::ScrollPage(Scroll::Bottom)),
        ] {
            app.actions.clear();
            let survived = press(&mut app, &ctx, key, Modifiers::NONE);
            assert!(!survived, "{key:?} reached the views");
            assert_eq!(
                app.actions,
                [expected],
                "{key:?} did not push the expected action"
            );
        }
    }

    #[test]
    fn page_keys_leave_shift_and_ctrl_combinations_alone() {
        let (_root, mut app, ids) = app_with_chats(1);
        app.open_chat = Some(ids[0].clone());
        let ctx = egui::Context::default();
        for (key, modifiers) in [
            (Key::Home, Modifiers::SHIFT),
            (Key::PageUp, Modifiers::SHIFT),
            (Key::Home, Modifiers::COMMAND),
        ] {
            app.actions.clear();
            let survived = press(&mut app, &ctx, key, modifiers);
            assert!(survived, "{key:?} with {modifiers:?} was consumed");
            assert!(app.actions.is_empty(), "{key:?} with {modifiers:?} acted");
        }
        // Ctrl+End (Cmd+End on macOS) still jumps to the newest message.
        app.actions.clear();
        let survived = press(&mut app, &ctx, Key::End, Modifiers::COMMAND);
        assert!(!survived);
        assert_eq!(app.actions, [Action::ScrollToBottom]);
    }

    #[test]
    fn page_keys_do_nothing_without_an_open_chat_a_dialog_or_off_the_chats_page() {
        let (_root, mut app, ids) = app_with_chats(1);
        let ctx = egui::Context::default();
        let keys = [Key::PageUp, Key::PageDown, Key::Home, Key::End];
        // No chat open.
        for key in keys {
            app.actions.clear();
            assert!(
                press(&mut app, &ctx, key, Modifiers::NONE),
                "{key:?} survived with no chat open"
            );
            assert!(app.actions.is_empty());
        }
        app.open_chat = Some(ids[0].clone());
        // A dialog is open.
        app.dialog = Some(Dialog::Shortcuts);
        for key in keys {
            app.actions.clear();
            assert!(press(&mut app, &ctx, key, Modifiers::NONE));
            assert!(app.actions.is_empty());
        }
        app.dialog = None;
        // Off the Chats page.
        app.page = Page::Settings;
        for key in keys {
            app.actions.clear();
            assert!(press(&mut app, &ctx, key, Modifiers::NONE));
            assert!(app.actions.is_empty());
        }
    }
}
