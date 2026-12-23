use super::*;
use crate::model::{ChatKind, Content, Dialog, Media, MediaState, ReplyTarget, ToastKind};
use crate::settings::ThemeChoice;

fn composer_undo_boundary_frame(
    app: &mut App,
    ctx: &egui::Context,
    time: f64,
    events: Vec<egui::Event>,
) {
    let id = egui::Id::new("composer-text");
    ctx.memory_mut(|memory| memory.request_focus(id));
    if time == 0.0 {
        app.attach(ctx);
    }
    app.link = crate::backend::LinkStatus::Connected;
    let mut output = ctx.run_ui(
        egui::RawInput {
            time: Some(time),
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1180.0, 780.0),
            )),
            ..Default::default()
        },
        |ui| app.frame_ui(ui),
    );
    output.textures_delta.clear();
}

fn composer_undo_key() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Z,
        physical_key: Some(egui::Key::Z),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }
}

/// Real keyboard undo cannot restore a previous chat/account's text
/// through the production composer, even with a stored checkpoint.
#[test]
fn editor_undo_cannot_restore_text_from_another_chat_or_account() {
    for switch_account in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _) = two_accounts(directory.path());
        for account in &mut app.accounts {
            account
                .chats
                .push(Chat::new("source@s.whatsapp.net".into(), "Source".into()));
            account
                .chats
                .push(Chat::new("target@s.whatsapp.net".into(), "Target".into()));
        }
        let ctx = egui::Context::default();
        let marker = "Synthetic source account draft";
        app.open_chat("source@s.whatsapp.net".into());
        composer_undo_boundary_frame(&mut app, &ctx, 0.0, vec![]);
        composer_undo_boundary_frame(&mut app, &ctx, 0.1, vec![egui::Event::Text(marker.into())]);
        // egui's default stable_time is 1 second. No sleeping is needed.
        composer_undo_boundary_frame(&mut app, &ctx, 1.2, vec![]);
        assert_eq!(app.composer, marker);
        if switch_account {
            let second = app.accounts[1].id.clone();
            app.switch_account(&second);
            app.open_chat("source@s.whatsapp.net".into());
        } else {
            app.open_chat("target@s.whatsapp.net".into());
        }
        assert!(app.composer.is_empty());
        composer_undo_boundary_frame(&mut app, &ctx, 1.3, vec![composer_undo_key()]);
        assert!(
            !app.composer.contains(marker),
            "Ctrl/Cmd+Z crossed the composer ownership boundary"
        );
    }
}

/// Normal edits within one ownership lifetime keep ordinary undo/redo.
#[test]
fn composer_owner_isolation_preserves_same_chat_undo_and_redo() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.chats
        .push(Chat::new("source@s.whatsapp.net".into(), "Source".into()));
    app.open_chat("source@s.whatsapp.net".into());
    composer_undo_boundary_frame(&mut app, &ctx, 0.0, vec![]);
    composer_undo_boundary_frame(&mut app, &ctx, 0.1, vec![egui::Event::Text("alpha".into())]);
    composer_undo_boundary_frame(&mut app, &ctx, 1.2, vec![]);
    composer_undo_boundary_frame(&mut app, &ctx, 1.3, vec![egui::Event::Text(" beta".into())]);
    composer_undo_boundary_frame(&mut app, &ctx, 1.4, vec![composer_undo_key()]);
    assert_eq!(app.composer, "alpha");
    let mut redo = composer_undo_key();
    if let egui::Event::Key { modifiers, .. } = &mut redo {
        modifiers.shift = true;
    }
    composer_undo_boundary_frame(&mut app, &ctx, 1.5, vec![redo]);
    assert_eq!(app.composer, "alpha beta");
}

/// Reusing exactly the same ids cannot revive history from a composer
/// closed or unlinked between frames.
#[test]
fn composer_undo_resets_on_close_reopen_and_logout_with_reused_ids() {
    for logout in [false, true] {
        let mut app = app();
        let ctx = egui::Context::default();
        let chat = "source@s.whatsapp.net";
        let marker = "Synthetic previous lifetime";
        app.chats.push(Chat::new(chat.into(), "Source".into()));
        app.open_chat(chat.into());
        composer_undo_boundary_frame(&mut app, &ctx, 0.0, vec![]);
        composer_undo_boundary_frame(&mut app, &ctx, 0.1, vec![egui::Event::Text(marker.into())]);
        composer_undo_boundary_frame(&mut app, &ctx, 1.2, vec![]);
        if logout {
            app.handle_link(LinkStatus::LoggedOut, true);
            app.handle_link(LinkStatus::Connected, true);
            app.chats.push(Chat::new(chat.into(), "New session".into()));
            app.open_chat(chat.into());
            composer_undo_boundary_frame(
                &mut app,
                &ctx,
                1.3,
                vec![egui::Event::Text("Fresh draft".into())],
            );
            composer_undo_boundary_frame(&mut app, &ctx, 1.4, vec![composer_undo_key()]);
            assert!(
                !app.composer.contains(marker),
                "a new session restored old editor history"
            );
        } else {
            app.apply(Action::CloseChat, &ctx);
            app.open_chat(chat.into());
            assert_eq!(app.composer, marker);
            composer_undo_boundary_frame(&mut app, &ctx, 1.3, vec![composer_undo_key()]);
            assert_eq!(
                app.composer, marker,
                "closing/reopening starts fresh editor history"
            );
        }
    }
}

/// Editing owns a distinct history from another message and the draft.
#[test]
fn composer_undo_cannot_cross_edit_targets_or_return_to_draft() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "source@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Source".into()));
    let mut first = message(chat, "first", crate::util::now());
    first.from_me = true;
    first.content = Content::text("First edit target");
    let mut second = message(chat, "second", crate::util::now());
    second.from_me = true;
    second.content = Content::text("Second edit target");
    app.conversations.insert(
        chat.into(),
        Conversation {
            messages: vec![first, second],
            requested: true,
            ..Default::default()
        },
    );
    app.open_chat(chat.into());
    composer_undo_boundary_frame(&mut app, &ctx, 0.0, vec![]);
    app.apply(Action::Edit("first".into()), &ctx);
    composer_undo_boundary_frame(&mut app, &ctx, 0.1, vec![]);
    composer_undo_boundary_frame(&mut app, &ctx, 1.2, vec![]);
    assert_eq!(app.composer, "First edit target");
    app.apply(Action::Edit("second".into()), &ctx);
    composer_undo_boundary_frame(&mut app, &ctx, 1.3, vec![composer_undo_key()]);
    assert_eq!(app.composer, "Second edit target");
    app.apply(Action::CancelEdit, &ctx);
    composer_undo_boundary_frame(&mut app, &ctx, 1.4, vec![composer_undo_key()]);
    assert!(
        app.composer.is_empty(),
        "draft undo cannot restore either edited message"
    );
}

/// Events for an account off screen cannot discard the active editor's
/// normal undo checkpoints, including removal that changes the roster.
#[test]
fn hidden_account_logout_and_removal_preserve_active_composer_undo() {
    for remove in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _) = two_accounts(directory.path());
        let ctx = egui::Context::default();
        let chat = "source@s.whatsapp.net";
        app.chats.push(Chat::new(chat.into(), "Source".into()));
        app.open_chat(chat.into());
        let (backend, events) = Backend::detached();
        app.accounts[1].backend = backend;
        composer_undo_boundary_frame(&mut app, &ctx, 0.0, vec![]);
        composer_undo_boundary_frame(&mut app, &ctx, 0.1, vec![egui::Event::Text("alpha".into())]);
        composer_undo_boundary_frame(&mut app, &ctx, 1.2, vec![]);
        composer_undo_boundary_frame(&mut app, &ctx, 1.3, vec![egui::Event::Text(" beta".into())]);
        events
            .send(if remove {
                Event::AccountRemoved
            } else {
                Event::Link(LinkStatus::LoggedOut)
            })
            .unwrap();
        app.handle_events();
        composer_undo_boundary_frame(&mut app, &ctx, 1.4, vec![composer_undo_key()]);
        assert_eq!(
            app.composer, "alpha",
            "hidden account event erased active undo"
        );
    }
}

#[test]
fn toasts_errors_and_connection_changes_are_announced() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _events) = App::headless(AppDirs::under(root.path()), Settings::default());
    app.toast("Copied");
    app.toast_error("Could not send");
    let ctx = egui::Context::default();
    app.announcer.show(&ctx, true);
    // Errors are read first.
    assert_eq!(app.announcer.spoken()[0], "Could not send. Copied");

    app.link = LinkStatus::Connected;
    app.handle_link(
        LinkStatus::Disconnected {
            reason: "fixture".into(),
        },
        true,
    );
    app.announcer.show(&ctx, true);
    assert!(app.announcer.spoken().contains(&"Connection lost"));
    app.handle_link(LinkStatus::Connected, true);
    app.announcer.show(&ctx, true);
    assert!(
        app.announcer
            .spoken()
            .iter()
            .any(|text| text.starts_with("Back online"))
    );
}

#[test]
fn connecting_is_announced_once_per_offline_episode() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _events) = App::headless(AppDirs::under(root.path()), Settings::default());
    let ctx = egui::Context::default();
    let mut spoken = Vec::new();
    app.link = LinkStatus::Connected;
    for status in [
        LinkStatus::Disconnected {
            reason: "fixture".into(),
        },
        LinkStatus::Connecting,
        LinkStatus::Disconnected {
            reason: "fixture".into(),
        },
        LinkStatus::Connecting,
        LinkStatus::Connected,
    ] {
        let before: Vec<String> = app.announcer.spoken().map(String::from).into();
        app.handle_link(status, true);
        app.announcer.show(&ctx, true);
        // A slot that changed this frame holds what was just spoken.
        for (old, new) in before.iter().zip(app.announcer.spoken()) {
            if old != new {
                spoken.push(new.trim_end_matches('\u{200B}').to_string());
            }
        }
    }
    assert_eq!(spoken.iter().filter(|t| *t == "Connection lost").count(), 1);
    assert_eq!(spoken.iter().filter(|t| *t == "Connecting").count(), 1);
    assert!(spoken.last().unwrap().starts_with("Back online"));
}

#[test]
fn startup_connection_is_not_announced() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _events) = App::headless(AppDirs::under(root.path()), Settings::default());
    app.handle_link(LinkStatus::Connecting, true);
    app.handle_link(LinkStatus::Connected, true);
    app.announcer.show(&egui::Context::default(), true);
    assert_eq!(app.announcer.spoken(), ["", ""]);
}

pub(super) fn app() -> App {
    let root = std::env::temp_dir().join(format!("zapfast-app-{}", std::process::id()));
    App::headless(AppDirs::under(&root), Settings::default()).0
}

/// A contact who types a letter, stops, and types again pauses between
/// each: the dots hold through the pauses instead of flickering, and go
/// at once when the message arrives.
#[test]
fn typing_dots_hold_through_short_pauses() {
    let mut app = app();
    let chat = "15550001111@s.whatsapp.net";
    let typing = |app: &mut App, composing: bool| {
        app.apply_backend_event(
            Event::Typing {
                chat: chat.into(),
                sender: chat.into(),
                composing,
            },
            true,
        );
    };
    typing(&mut app, true);
    typing(&mut app, false);
    assert_eq!(app.typing_in(chat).len(), 1, "a pause keeps the dots");
    let since = app.typing[chat][0].1;
    let left = TYPING_TIMEOUT.saturating_sub(since.elapsed());
    assert!(left <= TYPING_HOLD, "for a moment only: {left:?}");
    typing(&mut app, true);
    assert!(app.typing[chat][0].1.elapsed() < Duration::from_secs(1));
    typing(&mut app, false);
    app.apply_backend_event(
        Event::Incoming {
            chat: chat.into(),
            message: Box::new(message(chat, "hello", 1)),
        },
        true,
    );
    assert!(
        app.typing_in(chat).is_empty(),
        "the message ends the typing"
    );
    // A pause from someone not shown typing shows nothing.
    typing(&mut app, false);
    assert!(app.typing_in(chat).is_empty());
}

/// Markup never closes after a space and is read line by line, so a
/// marker beside a selected space or across a line stays literal.
#[test]
fn composer_formatting_stops_at_edge_spaces_and_wraps_each_line() {
    use crate::model::ComposerFormat::{self, Bold, Italic, Monospace, Strikethrough};
    let format = |text: &str, start, end, format: ComposerFormat| {
        let mut app = app();
        app.open_chat("first".into());
        app.composer = text.into();
        let ctx = egui::Context::default();
        app.format_composer(&ctx, format, start, end);
        let range = egui::TextEdit::load_state(&ctx, egui::Id::new("composer-text"))
            .and_then(|state| state.cursor.char_range())
            .map(|range| {
                let sorted = range.as_sorted_char_range();
                sorted.start.0..sorted.end.0
            });
        (app.composer, range)
    };
    assert_eq!(
        format("say hello there", 3, 10, Bold),
        ("say *hello* there".into(), Some(5..10))
    );
    assert_eq!(
        format("one \n\n  two é\n", 0, 14, Italic),
        ("_one_ \n\n  _two é_\n".into(), Some(1..16))
    );
    assert_eq!(
        format("👋 a\nb 👋", 2, 5, Strikethrough),
        ("👋 ~a~\n~b~ 👋".into(), Some(3..8))
    );
    // A selected run of spaces has nothing to format.
    assert_eq!(format("a  \n b", 1, 5, Bold).0, "a  \n b");
    // Monospace spans lines, as one ``` pair.
    assert_eq!(
        format(" a\nb ", 0, 5, Monospace),
        (" ```a\nb``` ".into(), Some(4..7))
    );
    // The same selections read back with no marker left literal.
    for (text, start, end) in [("say hello there", 3, 10), ("one \n\n  two é", 0, 13)] {
        let (formatted, _) = format(text, start, end, Bold);
        assert_eq!(crate::markup::plain(&formatted, &[]), text);
    }
}

#[test]
fn composer_formatting_wraps_unicode_selection_and_can_be_undone() {
    use crate::model::ComposerFormat;
    for format in [
        ComposerFormat::Bold,
        ComposerFormat::Italic,
        ComposerFormat::Strikethrough,
        ComposerFormat::Monospace,
    ] {
        let mut app = app();
        app.open_chat("first".into());
        app.composer = "Hi 👋 café!".into();
        let ctx = egui::Context::default();
        app.format_composer(&ctx, format, 3, 9);
        let marker = format.marker();
        assert_eq!(app.composer, format!("Hi {marker}👋 café{marker}!"));
        let state = egui::TextEdit::load_state(&ctx, egui::Id::new("composer-text")).unwrap();
        let range = state.cursor.char_range().unwrap();
        assert_eq!(
            range.as_sorted_char_range().start.0..range.as_sorted_char_range().end.0,
            3 + marker.len()..9 + marker.len()
        );
        let mut undo = state.undoer();
        let before = undo.undo(&(range, app.composer.clone())).unwrap().clone();
        assert_eq!(before.1, "Hi 👋 café!");
        assert_eq!(undo.redo(&before).unwrap().1, app.composer);
        let unchanged = app.composer.clone();
        app.format_composer(&ctx, format, 4, 4);
        app.format_composer(&ctx, format, 0, 1000);
        assert_eq!(app.composer, unchanged);
        // A different format after Undo starts a new edit, not a redo branch.
        let mut state = egui::TextEdit::load_state(&ctx, egui::Id::new("composer-text")).unwrap();
        let range = state.cursor.char_range().unwrap();
        let mut undo = state.undoer();
        let before = undo.undo(&(range, app.composer.clone())).unwrap().clone();
        app.composer = before.1;
        state.cursor.set_char_range(Some(before.0));
        state.set_undoer(undo);
        egui::TextEdit::store_state(&ctx, egui::Id::new("composer-text"), state);
        app.format_composer(&ctx, ComposerFormat::Italic, 3, 9);
        let state = egui::TextEdit::load_state(&ctx, egui::Id::new("composer-text")).unwrap();
        assert!(
            !state
                .undoer()
                .has_redo(&(state.cursor.char_range().unwrap(), app.composer.clone()))
        );
    }
}

/// A spelling suggestion replaces the word it was offered for, leaves the
/// caret after it, and Undo takes it back; a draft changed since does
/// not get it.
#[test]
fn spelling_suggestion_replaces_its_word_and_can_be_undone() {
    let mut app = app();
    app.open_chat("first".into());
    app.composer = "👋 see you tomorow!".into();
    let ctx = egui::Context::default();
    app.replace_composer_word(&ctx, 10..17, "tomorow", "tomorrow");
    assert_eq!(app.composer, "👋 see you tomorrow!");
    let state = egui::TextEdit::load_state(&ctx, egui::Id::new("composer-text")).unwrap();
    let range = state.cursor.char_range().unwrap();
    assert_eq!(range.primary.index.0, 18);
    let mut undo = state.undoer();
    let before = undo.undo(&(range, app.composer.clone())).unwrap().clone();
    assert_eq!(before.1, "👋 see you tomorow!");
    app.replace_composer_word(&ctx, 0..3, "see", "sea");
    assert_eq!(app.composer, "👋 see you tomorrow!");
}

/// While recording, the light, the timer and the waveform ask for a
/// frame every 40 ms, or every step while a screen reader is attached,
/// and the recorder then stops asking for frames of its own.
#[test]
fn recording_progress_steps_while_a_screen_reader_is_attached() {
    let run = |reader: bool| {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::headless(AppDirs::under(directory.path()), Settings::default()).0;
        let ctx = crate::motion::tests::reading(reader);
        app.waker.attach(&ctx);
        app.recording = Some(Recorder::rehearsal());
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.tick_audio(ui.ctx()));
        output.textures_delta.clear();
        let stepped = app.recording.as_ref().is_some_and(Recorder::is_stepped);
        (
            output.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            stepped,
        )
    };
    let predicted = Duration::from_secs_f32(1.0 / 60.0);
    assert_eq!(run(false), (Duration::from_millis(40) - predicted, false));
    assert_eq!(run(true), (crate::motion::STEP - predicted, true));
}

#[test]
fn a_split_follows_the_chat_that_is_open() {
    let ctx = egui::Context::default();
    let mut app = app();
    app.settings.split_view = true;
    let (a, b, c) = ("1@s.whatsapp.net", "2@s.whatsapp.net", "3@s.whatsapp.net");
    for (id, name) in [(a, "Ada"), (b, "Bo"), (c, "Cy")] {
        app.chats.push(Chat::new(id.into(), name.into()));
    }
    app.apply_actions(&ctx);
    app.apply(Action::OpenChat(a.into()), &ctx);
    app.apply(
        Action::OpenSplit {
            chat: b.into(),
            side: Side::Right,
        },
        &ctx,
    );
    assert_eq!(app.open_chat.as_deref(), Some(b), "the dropped chat opens");
    assert_eq!(app.split_other().map(|chat| chat.id.as_str()), Some(a));

    // A press in the other pane makes it the open chat and swaps them.
    app.apply(Action::FocusSplit(a.into()), &ctx);
    assert_eq!(app.open_chat.as_deref(), Some(a));
    assert_eq!(app.split_other().map(|chat| chat.id.as_str()), Some(b));

    // Opening a third chat replaces the open pane, not the other one.
    app.apply(Action::OpenChat(c.into()), &ctx);
    assert_eq!(app.open_chat.as_deref(), Some(c));
    assert_eq!(app.split_other().map(|chat| chat.id.as_str()), Some(b));

    // Closing a pane leaves the other alone in the panel.
    app.apply(Action::CloseSplit(c.into()), &ctx);
    assert!(app.split.is_none());
    assert_eq!(app.open_chat.as_deref(), Some(b));
}

#[test]
fn a_popped_out_chat_leaves_the_window() {
    let ctx = egui::Context::default();
    let mut app = app();
    app.settings.split_view = true;
    let (a, b) = ("1@s.whatsapp.net", "2@s.whatsapp.net");
    for (id, name) in [(a, "Ada"), (b, "Bo")] {
        app.chats.push(Chat::new(id.into(), name.into()));
    }
    app.apply_actions(&ctx);
    app.apply(Action::OpenChat(a.into()), &ctx);
    app.apply(Action::PopOut(a.into()), &ctx);
    assert_eq!(app.open_chat, None, "the chat moved out of the window");
    assert_eq!(app.pop_out.as_ref().map(|pop| pop.chat.as_str()), Some(a));

    app.apply(Action::OpenChat(a.into()), &ctx);
    assert!(app.pop_out.is_none(), "opening it again brings it back");
    app.apply(Action::PopOut(a.into()), &ctx);
    app.apply(Action::DockPopOut, &ctx);
    assert_eq!(app.open_chat.as_deref(), Some(a));
    assert!(app.pop_out.is_none());
}

/// A sound sticker clicked in the split's other pane plays once its
/// sound arrives, as it would in the open chat.
#[test]
fn a_sound_sticker_in_the_other_split_pane_plays_on_arrival() {
    let ctx = egui::Context::default();
    let mut app = app();
    let (backend, mut commands, _events) = Backend::recording_with_events();
    app.backend = backend;
    app.settings.split_view = true;
    let (a, b) = ("1@s.whatsapp.net", "2@s.whatsapp.net");
    for (id, name) in [(a, "Ada"), (b, "Bo")] {
        app.chats.push(Chat::new(id.into(), name.into()));
    }
    app.apply_actions(&ctx);
    app.apply(Action::OpenChat(a.into()), &ctx);
    app.apply(
        Action::OpenSplit {
            chat: b.into(),
            side: Side::Right,
        },
        &ctx,
    );
    assert_eq!(app.split_other().map(|chat| chat.id.as_str()), Some(a));
    let media = |mime: &str| crate::model::Media {
        mime: mime.into(),
        size: 1,
        width: None,
        height: None,
        album: None,
        path: None,
        state: MediaState::Idle,
    };
    let mut sticker = message(a, "sound", 100);
    sticker.content = Content::Sticker {
        media: media("image/webp"),
        animated: false,
        audio: Some(media("audio/ogg")),
    };
    app.conversations
        .entry(a.into())
        .or_default()
        .merge(vec![sticker], false);

    app.apply(
        Action::ToggleStickerSound {
            chat: a.into(),
            message: "sound".into(),
        },
        &ctx,
    );
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, Command::DownloadStickerSound { .. }))
    );
    app.sticker_sound_arrived(a.into(), "sound".into(), Ok(PathBuf::from("sound.ogg")));
    assert_eq!(
        app.player
            .status(&crate::model::sticker_sound_key("sound"))
            .state,
        crate::audio::State::Loading,
        "it plays in the pane it was clicked in"
    );
}

#[test]
fn back_and_forward_walk_between_chats_and_settings() {
    let ctx = egui::Context::default();
    let mut app = app();
    let chat = "15550008888@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    // The first frame fixes the place the window opened on.
    app.apply_actions(&ctx);

    let open = |app: &mut App, action: Action| {
        app.actions.push(action);
        app.apply_actions(&ctx);
    };
    open(&mut app, Action::OpenChat(chat.into()));
    assert_eq!(app.open_chat.as_deref(), Some(chat));
    open(&mut app, Action::Open(Page::Settings));
    assert_eq!(app.page, Page::Settings);
    assert_eq!(app.open_chat.as_deref(), Some(chat));

    app.apply(Action::NavigateBack, &ctx);
    assert_eq!(app.page, Page::Chats, "back leaves Settings");
    assert_eq!(app.open_chat.as_deref(), Some(chat));
    app.apply(Action::NavigateBack, &ctx);
    assert_eq!(app.open_chat, None, "back leaves the chat");

    app.apply(Action::NavigateForward, &ctx);
    assert_eq!(app.open_chat.as_deref(), Some(chat), "forward reopens it");
    app.apply(Action::NavigateForward, &ctx);
    assert_eq!(app.page, Page::Settings);
    assert_eq!(app.open_chat.as_deref(), Some(chat));
}

#[test]
fn a_dialog_is_not_a_place_in_the_history() {
    let ctx = egui::Context::default();
    let mut app = app();
    let chat = "15550007777@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.apply_actions(&ctx);

    app.actions.push(Action::OpenChat(chat.into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::ShowDialog(Dialog::NewChat));
    app.apply_actions(&ctx);
    app.actions.push(Action::CloseDialog);
    app.apply_actions(&ctx);

    // The dialog never became a place, so one back step reaches the list.
    app.apply(Action::NavigateBack, &ctx);
    assert_eq!(app.open_chat, None);
    assert_eq!(app.page, Page::Chats);
    assert_eq!(app.dialog, None, "the dialog is not restored");
}

#[test]
fn a_deleted_chat_is_not_reopened_from_the_history() {
    let ctx = egui::Context::default();
    let mut app = app();
    let chat = "15550007777@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.apply_actions(&ctx);

    app.actions.push(Action::OpenChat(chat.into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::Open(Page::Settings));
    app.apply_actions(&ctx);

    // The phone deletes the chat while the window is elsewhere.
    app.forget_chat(chat);
    app.apply_actions(&ctx);
    assert_eq!(app.open_chat, None);

    // The step skips the removed chat instead of reopening it.
    app.apply(Action::NavigateBack, &ctx);
    assert_eq!(app.page, Page::Chats);
    assert_eq!(app.open_chat, None);
}

#[test]
fn a_gone_chat_is_never_reopened_from_a_stale_place() {
    let ctx = egui::Context::default();
    let mut app = app();
    let chat = "15550007777@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::OpenChat(chat.into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::Open(Page::Settings));
    app.apply_actions(&ctx);

    // Defence in depth: even when a path clears chats without pruning the
    // history, a place naming a gone chat is not opened.
    app.chats.clear();
    app.open_chat = None;
    app.apply(Action::NavigateBack, &ctx);
    app.apply(Action::NavigateBack, &ctx);
    assert_eq!(app.open_chat, None);
    assert_eq!(app.page, Page::Chats);
}

/// Two accounts sharing `chat`: the first on screen, with `chat` opened
/// and Settings over it, and the second's event channel.
fn two_accounts_on_settings(
    directory: &std::path::Path,
    chat: &str,
) -> (App, std::sync::mpsc::Sender<crate::backend::Event>) {
    let ctx = egui::Context::default();
    let dirs = AppDirs::under(directory);
    let mut app = App::headless(dirs.clone(), Settings::default()).0;
    let (second, events) = Account::detached(
        &dirs,
        AccountId::parse("2").unwrap(),
        crate::settings::AccountSettings::default(),
    )
    .unwrap();
    app.accounts.push(second);
    app.active = 0;
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.accounts[1]
        .chats
        .push(Chat::new(chat.into(), "Ada".into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::OpenChat(chat.into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::Open(Page::Settings));
    app.apply_actions(&ctx);
    (app, events)
}

#[test]
fn a_hidden_accounts_chat_removal_leaves_the_history_alone() {
    let directory = tempfile::tempdir().unwrap();
    let chat = "15550007777@s.whatsapp.net";
    let (mut app, events) = two_accounts_on_settings(directory.path(), chat);
    let ctx = egui::Context::default();

    events
        .send(crate::backend::Event::ChatRemoved { chat: chat.into() })
        .unwrap();
    app.handle_events();

    // The chat is gone from the hidden account only, and chat ids repeat
    // across accounts, so the window's own place still names it.
    app.apply(Action::NavigateBack, &ctx);
    assert_eq!(app.page, Page::Chats);
    assert_eq!(app.open_chat.as_deref(), Some(chat));
}

#[test]
fn a_hidden_accounts_logout_leaves_the_history_alone() {
    let directory = tempfile::tempdir().unwrap();
    let chat = "15550007777@s.whatsapp.net";
    let (mut app, events) = two_accounts_on_settings(directory.path(), chat);
    let ctx = egui::Context::default();

    events
        .send(crate::backend::Event::Link(LinkStatus::LoggedOut))
        .unwrap();
    app.handle_events();

    app.apply(Action::NavigateBack, &ctx);
    assert_eq!(
        app.page,
        Page::Chats,
        "back still leaves the window's own Settings"
    );
    assert_eq!(app.open_chat.as_deref(), Some(chat));
}

#[test]
fn a_gone_chat_keeps_the_forward_history() {
    let ctx = egui::Context::default();
    let mut app = app();
    let gone = "15550007771@s.whatsapp.net";
    let kept = "15550007772@s.whatsapp.net";
    app.chats.push(Chat::new(gone.into(), "Ada".into()));
    app.chats.push(Chat::new(kept.into(), "Grace".into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::OpenChat(gone.into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::OpenChat(kept.into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::Open(Page::Settings));
    app.apply_actions(&ctx);

    // A path that drops a chat without pruning the history, which the
    // guard in `show_location` exists for.
    app.chats.retain(|chat| chat.id != gone);

    app.actions.push(Action::NavigateBack);
    app.apply_actions(&ctx);
    assert_eq!(app.open_chat.as_deref(), Some(kept));
    app.actions.push(Action::NavigateBack);
    app.apply_actions(&ctx);
    assert_eq!(app.open_chat, None, "the gone chat is not reopened");

    // The step that skipped the gone chat must not drop where a forward
    // step would go.
    app.actions.push(Action::NavigateForward);
    app.apply_actions(&ctx);
    assert_eq!(app.open_chat.as_deref(), Some(kept));
}

#[test]
fn a_locked_chat_outside_its_folder_does_not_strand_the_history() {
    let ctx = egui::Context::default();
    let mut app = app();
    app.settings.set_chat_lock_code(Some("123456"));
    let locked = "15550007774@s.whatsapp.net";
    let mut chat = Chat::new(locked.into(), "Ada".into());
    chat.locked = true;
    app.chats.push(chat);
    app.apply_actions(&ctx);

    // The reader opens the locked chat from the locked folder, then opens
    // Settings over it.
    app.apply(Action::UnlockLockedFolder("123456".into()), &ctx);
    assert!(app.locked_folder_open());
    app.actions.push(Action::OpenChat(locked.into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::Open(Page::Settings));
    app.apply_actions(&ctx);
    assert_eq!(app.open_chat.as_deref(), Some(locked));

    // Hiding the window closes the folder and drops the code, so the chat
    // can no longer be opened from the history.
    app.window_gone();
    app.apply_actions(&ctx);
    assert_eq!(app.open_chat, None, "the locked chat is hidden again");

    // Back must step past the place it cannot show in one press, and the
    // way forward must survive the step.
    app.actions.push(Action::NavigateBack);
    app.apply_actions(&ctx);
    assert_eq!(app.page, Page::Chats, "one press past the locked place");
    assert_eq!(app.open_chat, None);

    app.actions.push(Action::NavigateForward);
    app.apply_actions(&ctx);
    assert_eq!(app.page, Page::Settings, "forward still reaches Settings");
}

#[test]
fn a_new_place_drops_the_forward_history() {
    let ctx = egui::Context::default();
    let mut app = app();
    let first = "15550009991@s.whatsapp.net";
    let second = "15550009992@s.whatsapp.net";
    app.chats.push(Chat::new(first.into(), "Ada".into()));
    app.chats.push(Chat::new(second.into(), "Grace".into()));
    app.apply_actions(&ctx);

    app.actions.push(Action::OpenChat(first.into()));
    app.apply_actions(&ctx);
    app.apply(Action::NavigateBack, &ctx);
    assert_eq!(app.open_chat, None);

    app.actions.push(Action::OpenChat(second.into()));
    app.apply_actions(&ctx);
    app.apply(Action::NavigateForward, &ctx);
    assert_eq!(
        app.open_chat.as_deref(),
        Some(second),
        "forward no longer reaches the chat the back step left"
    );
}

#[test]
fn switching_accounts_forgets_the_history() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _commands) = two_accounts(directory.path());
    let ctx = egui::Context::default();
    let chat = "15550003333@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::OpenChat(chat.into()));
    app.apply_actions(&ctx);
    app.apply(Action::SwitchAccount(AccountId::parse("2").unwrap()), &ctx);
    assert_eq!(app.open_chat, None, "the other account has no chat open");
    app.apply(Action::NavigateBack, &ctx);
    assert_eq!(
        app.open_chat, None,
        "the first account's chat is not restored"
    );
}

/// The Calls tab stays open across a switch of account and shows that
/// account's calls; what each account had chosen there stays its own.
#[test]
fn the_calls_tab_follows_a_switch_of_account() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, mut commands) = two_accounts(directory.path());
    let ctx = egui::Context::default();
    app.apply(Action::Open(Page::Calls), &ctx);
    app.apply(
        Action::PickCall {
            chat: "15550003333@s.whatsapp.net".into(),
            message: "call-1".into(),
        },
        &ctx,
    );
    app.apply(Action::ShowNewCall(true), &ctx);
    assert!(app.new_call);
    app.apply(Action::SwitchAccount(AccountId::parse("2").unwrap()), &ctx);
    assert_eq!(app.page, Page::Calls);
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, Command::LoadCallLog)),
        "the second account reads its own calls"
    );
    assert!(!app.new_call && app.picked_call.is_none());
    assert!(app.accounts[0].new_call && app.accounts[0].picked_call.is_some());
    // Coming back to the tab from elsewhere starts at the history.
    app.apply(Action::SwitchAccount(AccountId::parse("1").unwrap()), &ctx);
    app.apply(Action::Open(Page::Chats), &ctx);
    app.apply(Action::Open(Page::Calls), &ctx);
    assert!(!app.new_call);
    assert!(
        app.picked_call.is_none(),
        "a narrow window opens the tab on its history, not the last picked chat"
    );
    assert_eq!(app.page, Page::Calls);
}

#[test]
fn a_back_side_button_press_steps_back_through_a_frame() {
    let ctx = egui::Context::default();
    let mut app = app();
    app.attach(&ctx);
    let chat = "15550007777@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.apply_actions(&ctx);
    app.actions.push(Action::OpenChat(chat.into()));
    app.apply_actions(&ctx);
    assert_eq!(app.open_chat.as_deref(), Some(chat));

    let press = |app: &mut App, button: egui::PointerButton| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::PointerButton {
                    pos: egui::pos2(20.0, 20.0),
                    button,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| app.frame_ui(ui),
        );
        output.textures_delta.clear();
    };
    press(&mut app, egui::PointerButton::Extra1);
    assert_eq!(app.open_chat, None, "the back button closed the chat");
    press(&mut app, egui::PointerButton::Extra2);
    assert_eq!(
        app.open_chat.as_deref(),
        Some(chat),
        "the forward button reopened it"
    );
}

/// A cropped picture keeps its original while it waits in another account's draft.
#[test]
fn an_original_survives_a_picture_waiting_in_another_account() {
    let directory = tempfile::tempdir().unwrap();
    let dirs = AppDirs::under(directory.path());
    let mut app = App::headless(dirs.clone(), Settings::default()).0;
    let second_id = AccountId::parse("2").unwrap();
    let (second, _) = Account::detached(
        &dirs,
        second_id.clone(),
        crate::settings::AccountSettings::default(),
    )
    .unwrap();
    app.accounts.push(second);
    let chat = "fixture@g.us";
    for account in &mut app.accounts {
        account
            .chats
            .push(Chat::new(chat.into(), "Synthetic group".into()));
    }
    app.open_chat(chat.into());
    let source = std::path::PathBuf::from("/fixture/photo.png");
    let target = app.stage(Pending::File(source.clone()));
    app.picture_origins.insert(
        target,
        crate::model::PictureOrigin {
            source: crate::model::PictureSource::File(source),
            width: 8,
            height: 6,
            crop: crate::model::PictureCrop::full(8, 6),
            turns: 0,
            marks: Vec::new(),
        },
    );
    let first_id = app.account().id.clone();
    // Away to the other account, where this picture waits in a draft.
    app.switch_account(&second_id);
    assert!(
        app.picture_origins.contains_key(&target),
        "parked in a draft, so not forgotten yet"
    );
    // And back, where it must still know the original it was cropped from.
    app.switch_account(&first_id);
    assert!(
        app.picture_origins.contains_key(&target),
        "coming back kept the original its picture was cropped from"
    );
    assert!(
        app.pending.iter().any(|staged| staged.id == target),
        "and the picture itself came back with it"
    );
}

/// Identical chat IDs across accounts retain separate files, captions, mentions and reply quotes.
#[test]
fn attachment_drafts_keep_their_account_caption_mentions_and_quote() {
    let directory = tempfile::tempdir().unwrap();
    let dirs = AppDirs::under(directory.path());
    let mut app = App::headless(dirs.clone(), Settings::default()).0;
    let second_id = AccountId::parse("2").unwrap();
    let (second, _) = Account::detached(
        &dirs,
        second_id.clone(),
        crate::settings::AccountSettings::default(),
    )
    .unwrap();
    app.accounts.push(second);
    let chat = "fixture@g.us";
    let member = "fixture-member@s.whatsapp.net";
    for account in &mut app.accounts {
        let mut group = Chat::new(chat.into(), "Synthetic group".into());
        group.participants.push(member.into());
        account.chats.push(group);
    }
    app.open_chat(chat.into());
    app.composer = "Hello @Mira Example".into();
    app.composer_mentions.push(ComposerMention {
        id: member.into(),
        name: "Mira Example".into(),
    });
    app.reply_to = Some("synthetic-quote".into());
    app.stage_files(vec!["First account.pdf".into()]);
    let first_id = app.account().id.clone();
    let queued_caption = std::mem::take(&mut app.composer);
    let queued_mentions = app.composer_mentions.clone();
    app.switch_account(&second_id);
    app.open_chat(chat.into());
    assert!(
        !app.has_draft(chat),
        "identical chat IDs in another account must not expose a draft"
    );
    assert!(app.pending.is_empty());
    app.stage_files(vec!["Second account.pdf".into()]);
    app.send_pending(
        first_id.clone(),
        chat.into(),
        queued_caption,
        queued_mentions,
    );
    assert_eq!(
        app.pending.len(),
        1,
        "a queued send from another account cannot consume these files"
    );
    app.switch_account(&first_id);
    assert_eq!(app.composer, "Hello @Mira Example");
    assert_eq!(app.composer_mentions.len(), 1);
    assert_eq!(app.reply_to.as_deref(), Some("synthetic-quote"));
    assert!(
        matches!(app.pending.as_slice(), [Staged { item: Pending::File(path), .. }] if path == std::path::Path::new("First account.pdf"))
    );
    app.apply(Action::CloseChat, &egui::Context::default());
    assert!(app.pending.is_empty());
    assert!(app.has_draft(chat));
    app.open_chat(chat.into());
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let caption = std::mem::take(&mut app.composer);
    app.send_pending(
        first_id.clone(),
        chat.into(),
        caption,
        app.composer_mentions.clone(),
    );
    assert!(!app.has_draft(chat));
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert!(sent.iter().any(|command| matches!(command, Command::SaveDraft { chat: id, text } if id == chat && text.is_empty())));
    assert!(sent.iter().any(|command| matches!(command,
        Command::SendFiles { chat: id, caption: Some(caption), mentions, quoting: Some(quote), .. }
        if id == chat && caption == "Hello @fixture-member" && mentions == &[member] && quote.id == "synthetic-quote")));
    app.switch_account(&second_id);
    assert!(
        matches!(app.pending.as_slice(), [Staged { item: Pending::File(path), .. }] if path == std::path::Path::new("Second account.pdf"))
    );
}

/// Attachment-only drafts remain recognizable after leaving their conversation.
#[test]
fn attachment_only_drafts_have_list_previews() {
    let mut app = app();
    let chat = "preview-fixture@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Fixture".into()));
    app.open_chat(chat.into());
    app.stage_files(vec!["Synthetic document.pdf".into()]);
    app.apply(Action::CloseChat, &egui::Context::default());
    assert_eq!(
        app.draft_preview(chat).as_deref(),
        Some("Synthetic document.pdf")
    );
    app.attachment_drafts.get_mut(chat).unwrap().pending = vec![Staged {
        id: 1,
        item: Pending::Picture {
            width: 1,
            height: 1,
            rgba: std::sync::Arc::new(vec![0; 4]),
            texture: None,
        },
    }];
    assert_eq!(app.draft_preview(chat).as_deref(), Some("Image"));
    app.open_chat(chat.into());
    app.pending.clear();
    app.composer = "Active text stays in the composer".into();
    assert!(app.draft_preview(chat).is_none());
}

/// A reply without attachments is not parked, as before attachment
/// drafts: only staged files carry their reply with them.
#[test]
fn a_reply_without_attachments_is_not_kept_when_switching_chats() {
    let mut app = app();
    app.open_chat("synthetic-chat".into());
    app.reply_to = Some("first-quote".into());
    app.open_chat("other-chat".into());
    assert!(app.reply_to.is_none());
    app.open_chat("synthetic-chat".into());
    assert!(app.reply_to.is_none());
    assert!(app.attachment_drafts.is_empty());
}

/// Late file and image refusals recover only into their originating account's draft.
#[test]
fn hidden_account_attachment_refusals_cannot_enter_the_visible_draft() {
    for image in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _) = two_accounts(directory.path());
        let chat = "fixture@s.whatsapp.net";
        for account in &mut app.accounts {
            account
                .chats
                .push(Chat::new(chat.into(), "Synthetic chat".into()));
            account.open_chat = Some(chat.into());
        }
        let (backend, events) = Backend::detached();
        app.accounts[1].backend = backend;
        let caption = "Recovered hidden caption";
        let unsent = if image {
            Unsent::Image {
                width: 1,
                height: 1,
                rgba: vec![1, 2, 3, 4],
                view_once: true,
                caption: Some(caption.into()),
            }
        } else {
            Unsent::Files {
                paths: vec!["Hidden account.pdf".into()],
                documents: false,
                view_once: false,
                caption: Some(caption.into()),
            }
        };
        events
            .send(refused(
                chat,
                Some("hidden-quote"),
                unsent,
                Refusal::Offline,
            ))
            .unwrap();
        app.handle_events();
        assert!(
            app.pending.is_empty(),
            "inactive account files cannot enter the visible composer"
        );
        assert!(app.composer.is_empty());
        assert!(app.reply_to.is_none());
        assert!(
            !app.pending_view_once,
            "the hidden privacy choice stays in its account"
        );
        app.open_chat("other@s.whatsapp.net".into());
        assert!(!app.accounts[0].attachment_drafts.contains_key(chat));
        let second = app.accounts[1].id.clone();
        app.switch_account(&second);
        assert_eq!(app.composer, caption);
        assert_eq!(app.pending_view_once, image);
        assert_eq!(app.reply_to.as_deref(), Some("hidden-quote"));
        assert_eq!(app.pending.len(), 1);
        if image {
            assert!(
                matches!(&app.pending[0].item, Pending::Picture { rgba, .. } if rgba.as_slice() == [1, 2, 3, 4])
            );
        } else {
            assert!(
                matches!(&app.pending[0].item, Pending::File(path) if path == std::path::Path::new("Hidden account.pdf"))
            );
        }
    }
}

/// A send queued before switching chats preserves both drafts instead of sending the next chat's files.
#[test]
fn stale_attachment_sends_preserve_both_chats_and_the_original_caption() {
    let mut app = app();
    app.open_chat("first".into());
    app.stage_files(vec!["First.pdf".into()]);
    app.reply_to = Some("first-quote".into());
    app.composer = "First caption".into();
    let caption = std::mem::take(&mut app.composer);
    app.open_chat("second".into());
    app.stage_files(vec!["Second.pdf".into()]);
    app.reply_to = Some("second-quote".into());
    app.send_pending(
        app.account().id.clone(),
        "first".into(),
        caption,
        Vec::new(),
    );
    assert!(
        matches!(app.pending.as_slice(), [Staged { item: Pending::File(path), .. }] if path == std::path::Path::new("Second.pdf"))
    );
    assert_eq!(app.reply_to.as_deref(), Some("second-quote"));
    app.open_chat("first".into());
    assert_eq!(app.composer, "First caption");
    assert_eq!(app.reply_to.as_deref(), Some("first-quote"));
    assert!(
        matches!(app.pending.as_slice(), [Staged { item: Pending::File(path), .. }] if path == std::path::Path::new("First.pdf"))
    );
}

/// Clearing, deleting or unlinking removes the affected stored and active attachment drafts.
#[test]
fn clearing_deleting_and_unlinking_discard_attachment_drafts() {
    let mut app = app();
    app.open_chat("cleared".into());
    app.composer = "Caption".into();
    app.stage_files(vec!["Cleared.pdf".into()]);
    app.open_chat("other".into());
    assert!(app.has_draft("cleared"));
    app.handle_chat_cleared("cleared", 1, true);
    assert!(!app.has_draft("cleared"));
    app.open_chat("deleted".into());
    app.stage_files(vec!["Deleted.pdf".into()]);
    app.open_chat("other".into());
    assert!(app.has_draft("deleted"));
    app.forget_chat("deleted");
    assert!(!app.has_draft("deleted"));
    app.stage_files(vec!["Unlinked.pdf".into()]);
    app.open_chat("last".into());
    app.stage_files(vec!["Active.pdf".into()]);
    app.handle_link(LinkStatus::LoggedOut, true);
    assert!(app.attachment_drafts.is_empty());
    assert!(app.pending.is_empty());
}

/// Hiding a locked conversation retains its attachment draft without exposing it in the regular list.
#[test]
fn hiding_a_locked_chat_keeps_its_attachments_out_of_the_regular_list() {
    let mut app = app();
    let mut chat = Chat::new("locked".into(), "Synthetic locked chat".into());
    chat.locked = true;
    app.chats.push(chat);
    app.open_chat = Some("locked".into());
    app.stage_files(vec!["Private synthetic document.pdf".into()]);
    app.reply_to = Some("private-quote".into());
    app.hide_locked_chat("locked");
    assert!(app.open_chat.is_none());
    assert!(app.pending.is_empty());
    assert!(app.has_draft("locked"));
    assert!(app.visible_chats().iter().all(|chat| chat.id != "locked"));
    assert_eq!(
        app.attachment_drafts["locked"].quoting.as_deref(),
        Some("private-quote")
    );
}

/// The recipients of each forward the app asked for, skipping the
/// forwarding-limit questions that opening the dialog sends.
fn sent_forwards(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<Command>,
) -> Vec<(String, Vec<String>, Vec<String>)> {
    std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            Command::Forward {
                from_chat,
                messages,
                to_chats,
            } => Some((from_chat, messages, to_chats)),
            _ => None,
        })
        .collect()
}

fn forward_dialog(messages: &[&str]) -> Dialog {
    Dialog::Forward {
        chat: "source".into(),
        messages: messages.iter().map(|id| (*id).to_owned()).collect(),
    }
}

#[test]
/// Several recipients are confirmed first, and going back keeps them.
fn forwarding_to_several_chats_asks_for_confirmation() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    for id in ["first", "second"] {
        app.chats.push(Chat::new(id.into(), id.into()));
    }
    let dialog = forward_dialog(&["m1", "m2"]);
    app.apply(Action::ShowDialog(dialog.clone()), &ctx);
    assert!(
        matches!(commands.try_recv(), Ok(Command::ForwardLimit { from_chat, messages })
            if from_chat == "source" && messages == ["m1", "m2"]),
        "opening the dialog asks for the limit"
    );
    app.apply(Action::ConfirmForward, &ctx);
    app.apply(Action::ToggleForwardRecipient("first".into()), &ctx);
    app.forward_search = "second".into();
    app.apply(Action::ToggleForwardRecipient("second".into()), &ctx);
    app.apply(Action::ConfirmForward, &ctx);
    assert!(
        sent_forwards(&mut commands).is_empty(),
        "two recipients are not sent without their confirmation"
    );
    app.apply(Action::ReviewForward, &ctx);
    app.apply(Action::BackToForwardSelection, &ctx);
    assert_eq!(app.forward_recipients, ["first", "second"]);
    assert!(
        sent_forwards(&mut commands).is_empty(),
        "review never sends"
    );
    app.apply(Action::ReviewForward, &ctx);
    app.apply(Action::ConfirmForward, &ctx);
    assert_eq!(
        sent_forwards(&mut commands),
        [(
            "source".to_owned(),
            vec!["m1".to_owned(), "m2".to_owned()],
            vec!["first".to_owned(), "second".to_owned()]
        )],
        "one batch for every recipient, in the order they were picked"
    );
    app.apply(Action::ConfirmForward, &ctx);
    assert!(
        sent_forwards(&mut commands).is_empty(),
        "double confirmation never duplicates"
    );
    assert!(app.dialog.is_none());
    app.apply(Action::ShowDialog(dialog), &ctx);
    app.apply(Action::ToggleForwardRecipient("first".into()), &ctx);
    app.apply(Action::CloseDialog, &ctx);
    assert!(app.forward_recipients.is_empty());
    assert!(!app.forward_reviewing);
    assert!(
        sent_forwards(&mut commands).is_empty(),
        "cancel never sends"
    );
}

#[test]
fn forwarding_to_one_chat_needs_no_confirmation() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.chats.push(Chat::new("first".into(), "First".into()));
    app.apply(Action::ShowDialog(forward_dialog(&["m"])), &ctx);
    app.apply(Action::ToggleForwardRecipient("first".into()), &ctx);
    app.apply(Action::ReviewForward, &ctx);
    assert!(
        !app.forward_reviewing,
        "one recipient has nothing to review"
    );
    app.apply(Action::ConfirmForward, &ctx);
    assert_eq!(
        sent_forwards(&mut commands),
        [(
            "source".to_owned(),
            vec!["m".to_owned()],
            vec!["first".to_owned()]
        )]
    );
    assert!(app.dialog.is_none());
}

#[test]
/// A message dropped on a chat in the list goes there at once; one
/// dropped on a chat that cannot take it, or back on its own, does not.
fn dropping_carried_messages_on_a_chat_forwards_them_there() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.chats.push(Chat::new("target".into(), "Target".into()));
    let mut locked = Chat::new("locked".into(), "Locked".into());
    locked.left = true;
    app.chats.push(locked);
    app.selection = Some(("source".into(), vec!["a".into(), "b".into()]));
    let drop = |to: &str| Action::ForwardDropped {
        from_chat: "source".into(),
        messages: vec!["a".into(), "b".into()],
        to_chat: to.into(),
    };
    app.apply(drop("locked"), &ctx);
    app.apply(drop("source"), &ctx);
    assert!(sent_forwards(&mut commands).is_empty());
    assert!(app.selection.is_some());
    app.apply(drop("target"), &ctx);
    assert_eq!(
        sent_forwards(&mut commands),
        [(
            "source".to_owned(),
            vec!["a".to_owned(), "b".to_owned()],
            vec!["target".to_owned()]
        )]
    );
    assert!(app.selection.is_none(), "the carried selection is done");
    assert!(
        app.toasts
            .iter()
            .any(|toast| toast.message == "Forwarded to Target")
    );
}

#[test]
fn forwarding_takes_at_most_five_chats() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let ids: Vec<String> = (0..7).map(|index| format!("chat-{index}")).collect();
    for id in &ids {
        app.chats.push(Chat::new(id.clone(), id.clone()));
    }
    app.apply(Action::ShowDialog(forward_dialog(&["m"])), &ctx);
    for id in &ids {
        app.apply(Action::ToggleForwardRecipient(id.clone()), &ctx);
    }
    assert_eq!(app.forward_recipients, ids[..crate::model::FORWARD_LIMIT]);
    // Dropping one makes room for another.
    app.apply(Action::ToggleForwardRecipient(ids[0].clone()), &ctx);
    app.apply(Action::ToggleForwardRecipient(ids[6].clone()), &ctx);
    assert_eq!(app.forward_recipients.len(), crate::model::FORWARD_LIMIT);
    assert!(app.forward_recipients.contains(&ids[6]));
    app.apply(Action::ReviewForward, &ctx);
    app.apply(Action::ConfirmForward, &ctx);
    let sent = sent_forwards(&mut commands);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].2.len(), crate::model::FORWARD_LIMIT);
}

#[test]
fn a_message_forwarded_many_times_goes_to_one_chat() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    for id in ["first", "second", "third"] {
        app.chats.push(Chat::new(id.into(), id.into()));
    }
    app.apply(Action::ShowDialog(forward_dialog(&["m"])), &ctx);
    // Picked before the worker answered.
    app.apply(Action::ToggleForwardRecipient("first".into()), &ctx);
    app.apply(Action::ToggleForwardRecipient("second".into()), &ctx);
    app.apply(Action::ReviewForward, &ctx);
    assert!(app.forward_reviewing);
    // An answer for other messages changes nothing.
    app.apply_backend_event(
        Event::ForwardLimit {
            from_chat: "source".into(),
            messages: vec!["other".into()],
            limit: 1,
        },
        true,
    );
    assert_eq!(app.forward_limit, crate::model::FORWARD_LIMIT);
    app.apply_backend_event(
        Event::ForwardLimit {
            from_chat: "source".into(),
            messages: vec!["m".into()],
            limit: 1,
        },
        true,
    );
    assert_eq!(app.forward_limit, 1);
    assert_eq!(app.forward_recipients, ["first"], "the first pick stays");
    assert!(!app.forward_reviewing);
    // Another pick replaces it.
    app.apply(Action::ToggleForwardRecipient("third".into()), &ctx);
    assert_eq!(app.forward_recipients, ["third"]);
    app.apply(Action::ConfirmForward, &ctx);
    let sent = sent_forwards(&mut commands);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].2, ["third"]);
}

#[test]
/// Checks confirmation rejects destinations that became locked or left after selection.
fn forwarding_rechecks_destinations_before_sending() {
    for left in [false, true] {
        let mut app = app();
        app.locale = crate::i18n::Locale::PortugueseBrazil;
        let (backend, mut commands) = Backend::recording();
        app.backend = backend;
        let ctx = egui::Context::default();
        app.chats.push(Chat::new("target".into(), "Target".into()));
        app.chats.push(Chat::new("valid".into(), "Valid".into()));
        app.apply(Action::ShowDialog(forward_dialog(&["m"])), &ctx);
        app.apply(Action::ToggleForwardRecipient("target".into()), &ctx);
        app.apply(Action::ToggleForwardRecipient("valid".into()), &ctx);
        app.apply(Action::ReviewForward, &ctx);
        let target = app
            .chats
            .iter_mut()
            .find(|chat| chat.id == "target")
            .unwrap();
        target.left = left;
        target.locked = !left;
        app.apply(Action::ConfirmForward, &ctx);
        assert!(sent_forwards(&mut commands).is_empty());
        assert!(app.dialog.is_some());
        assert!(!app.forward_reviewing);
        assert_eq!(app.forward_recipients, ["valid"]);
        // The one recipient left goes without another confirmation.
        app.apply(Action::ConfirmForward, &ctx);
        let sent = sent_forwards(&mut commands);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].2, ["valid"]);
        assert!(app.toasts.iter().any(|toast| toast.message
            == "Não é mais possível enviar mensagens para uma das conversas selecionadas"));
    }
}

#[test]
/// Checks a chat the user has left cannot be selected as a forwarding destination.
fn forwarding_cannot_select_a_left_chat() {
    let mut app = app();
    let ctx = egui::Context::default();
    let mut target = Chat::new("left".into(), "Left".into());
    target.left = true;
    app.chats.push(target);
    app.apply(
        Action::ShowDialog(Dialog::Forward {
            chat: "source".into(),
            messages: vec!["m".into()],
        }),
        &ctx,
    );
    app.apply(Action::ToggleForwardRecipient("left".into()), &ctx);
    assert!(app.forward_recipients.is_empty());
}

/// Unrelated dialogs do not cancel a shared-contact lookup.
#[test]
fn shared_contact_lookup_survives_opening_and_closing_unrelated_dialogs() {
    for success in [false, true] {
        let mut app = app();
        app.locale = crate::i18n::Locale::PortugueseBrazil;
        let (backend, _commands, events) = Backend::recording_with_events();
        app.backend = backend;
        let ctx = egui::Context::default();
        app.apply(
            Action::NewContact {
                phone: "15550000001".into(),
                first: String::new(),
                last: String::new(),
                to_phone: None,
            },
            &ctx,
        );
        let request = app.new_contact_request.unwrap();
        app.apply(Action::ShowDialog(Dialog::Shortcuts), &ctx);
        app.apply(Action::CloseDialog, &ctx);
        app.apply(Action::ShowDialog(Dialog::NewContact), &ctx);
        assert_eq!(app.new_contact_request, Some(request));
        events
            .send(if success {
                Event::ContactReady {
                    request,
                    id: "15550000001@s.whatsapp.net".into(),
                    name: None,
                }
            } else {
                Event::ContactFailed {
                    request,
                    error: "Could not check the number. Please try again.".into(),
                }
            })
            .unwrap();
        app.handle_events();
        app.apply_actions(&ctx);
        assert_eq!(
            app.dialog,
            Some(Dialog::NewContact),
            "independent completion does not dismiss the new dialog"
        );
        assert!(app.new_contact_request.is_none());
        if success {
            assert_eq!(app.open_chat.as_deref(), Some("15550000001@s.whatsapp.net"));
        } else {
            assert!(
                app.toasts.iter().any(|toast| toast.message
                    == "Não foi possível verificar o número. Tente novamente.")
            );
        }
    }
}

/// Verifies that a later sticker dialog survives dispatching a completed number lookup.
#[test]
fn completed_number_lookup_preserves_a_later_sticker_dialog() {
    let mut app = app();
    let (backend, _commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.apply(Action::ShowDialog(Dialog::NewContact), &ctx);
    app.apply(
        Action::NewContact {
            phone: "15550000001".into(),
            first: String::new(),
            last: String::new(),
            to_phone: None,
        },
        &ctx,
    );
    let request = app.new_contact_request.unwrap();
    events
        .send(Event::ContactReady {
            request,
            id: "15550000001@s.whatsapp.net".into(),
            name: None,
        })
        .unwrap();
    events
        .send(Event::StickerPicture {
            path: PathBuf::from("synthetic-sticker.png"),
            source: crate::model::StickerSource {
                kind: crate::model::StickerSourceKind::Still,
                width: 32,
                height: 32,
                transparent: false,
                duration_ms: 0,
                sound: false,
                preview: None,
            },
        })
        .unwrap();
    app.handle_events();
    assert_eq!(app.dialog, Some(Dialog::StickerMaker));
    app.apply_actions(&ctx);
    assert_eq!(app.dialog, Some(Dialog::StickerMaker));
    assert_eq!(app.open_chat.as_deref(), Some("15550000001@s.whatsapp.net"));
}

/// The creator's sound preview asks the backend for the trimmed sound,
/// plays what comes back with the picture starting over, keeps it to
/// loop, and a moved trim or a stop lets it go.
#[test]
fn the_sticker_sound_preview_plays_loops_and_stops() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    events
        .send(Event::StickerPicture {
            path: PathBuf::from("synthetic-clip.mp4"),
            source: crate::model::StickerSource {
                kind: crate::model::StickerSourceKind::Video,
                width: 32,
                height: 32,
                transparent: false,
                duration_ms: 4_000,
                sound: true,
                preview: None,
            },
        })
        .unwrap();
    app.handle_events();
    assert_eq!(app.dialog, Some(Dialog::StickerMaker));
    app.apply(Action::ToggleStickerSoundPreview, &ctx);
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert!(
        sent.iter().any(|command| matches!(
            command,
            Command::PreviewStickerSound {
                file: None,
                start_ms: 0,
                end_ms: 4_000,
                ..
            }
        )),
        "{sent:?}"
    );
    assert!(app.sticker_draft.as_ref().unwrap().preview_waiting);
    let dir = std::env::temp_dir().join(format!("zeus-sticker-preview-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("preview.ogg");
    std::fs::write(&path, crate::voice::encode(&[0.1; 4_800]).unwrap()).unwrap();
    app.sticker_clock_reset = false;
    events
        .send(Event::StickerSoundPreview(Ok(path.clone())))
        .unwrap();
    app.handle_events();
    assert!(!app.sticker_draft.as_ref().unwrap().preview_waiting);
    assert_eq!(app.sticker_preview_sound.as_deref(), Some(path.as_path()));
    assert!(app.sticker_clock_reset);
    assert_eq!(
        app.player.status(STICKER_PREVIEW_KEY).state,
        crate::audio::State::Loading
    );
    app.apply(Action::StopStickerSoundPreview, &ctx);
    assert!(app.sticker_preview_sound.is_none());
    assert_eq!(
        app.player.status(STICKER_PREVIEW_KEY).state,
        crate::audio::State::Idle
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Settings cancel number-entry lookups while shared-contact requests remain active.
#[test]
fn opening_settings_invalidates_dialog_lookups_but_keeps_shared_contacts() {
    for dialog in [Some(Dialog::NewContact), Some(Dialog::NewContact), None] {
        let mut app = app();
        let (backend, _commands, events) = Backend::recording_with_events();
        app.backend = backend;
        let ctx = egui::Context::default();
        app.dialog = dialog.clone();
        app.apply(
            Action::NewContact {
                phone: "15550000001".into(),
                first: String::new(),
                last: String::new(),
                to_phone: None,
            },
            &ctx,
        );
        let request = app.new_contact_request.unwrap();
        app.apply(Action::ToggleSettings, &ctx);
        events
            .send(Event::ContactReady {
                request,
                id: "15550000001@s.whatsapp.net".into(),
                name: None,
            })
            .unwrap();
        app.handle_events();
        assert_eq!(app.page, Page::Settings);
        let opened = app
            .deferred_account_actions
            .iter()
            .any(|(account, action)| {
                account == &app.account().id && matches!(action, Action::StartChat { .. })
            });
        assert_eq!(
            opened,
            dialog.is_none(),
            "shared-contact requests are independent of dialogs"
        );
    }
}

/// Invalid international numbers cannot reach the backend lookup.
#[test]
fn invalid_number_actions_never_start_a_lookup() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    app.apply(
        Action::NewContact {
            phone: "+1 555 1234567 ext. 89".into(),
            first: String::new(),
            last: String::new(),
            to_phone: None,
        },
        &egui::Context::default(),
    );
    assert!(commands.try_recv().is_err());
    assert!(!app.new_contact_pending);
}

/// Cancelled lookup completions cannot disturb a newer dialog.
#[test]
fn cancelled_number_lookups_cannot_open_or_close_a_new_dialog() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let lookup = |phone: &str| Action::NewContact {
        phone: phone.into(),
        first: String::new(),
        last: String::new(),
        to_phone: None,
    };
    app.apply(Action::ShowDialog(Dialog::NewContact), &ctx);
    app.apply(lookup("15550000001"), &ctx);
    let first = app.new_contact_request.unwrap();
    app.apply(Action::CloseDialog, &ctx);
    app.apply(Action::ShowDialog(Dialog::NewContact), &ctx);
    app.apply(lookup("15550000002"), &ctx);
    let second = app.new_contact_request.unwrap();
    events
        .send(Event::ContactReady {
            request: first,
            id: "15550000001@s.whatsapp.net".into(),
            name: None,
        })
        .unwrap();
    events
        .send(Event::ContactFailed {
            request: first,
            error: "Stale failure".into(),
        })
        .unwrap();
    app.handle_events();
    assert_eq!(app.dialog, Some(Dialog::NewContact));
    assert_eq!(app.new_contact_request, Some(second));
    assert!(app.new_contact_pending);
    assert!(
        !app.actions
            .iter()
            .any(|action| matches!(action, Action::StartChat { .. }))
    );
    assert!(app.toasts.is_empty());
    events
        .send(Event::ContactFailed {
            request: second,
            error: "Try again".into(),
        })
        .unwrap();
    app.handle_events();
    assert_eq!(app.dialog, Some(Dialog::NewContact));
    assert!(!app.new_contact_pending);
    assert!(app.new_contact_request.is_none());
    app.apply(lookup("15550000002"), &ctx);
    let retry = app.new_contact_request.unwrap();
    assert_ne!(retry, second);
    events
        .send(Event::ContactReady {
            request: retry,
            id: "15550000002@s.whatsapp.net".into(),
            name: None,
        })
        .unwrap();
    app.handle_events();
    assert!(app.dialog.is_none());
    assert!(app.deferred_account_actions.iter().any(|(account, action)| account == &app.account().id && matches!(action, Action::StartChat { id, .. } if id == "15550000002@s.whatsapp.net")));
    assert!(commands.try_recv().is_ok());
}

/// A hidden account's late lookup result cannot alter the visible account's dialog.
#[test]
fn hidden_account_number_lookups_leave_the_visible_request_alone() {
    for failed in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let dirs = AppDirs::under(directory.path());
        let mut app = App::headless(dirs.clone(), Settings::default()).0;
        let (backend, _commands, events) = Backend::recording_with_events();
        app.backend = backend;
        let second_id = AccountId::parse("2").unwrap();
        let (second, _) = Account::detached(
            &dirs,
            second_id.clone(),
            crate::settings::AccountSettings::default(),
        )
        .unwrap();
        app.accounts.push(second);
        let ctx = egui::Context::default();
        let lookup = || Action::NewContact {
            phone: "15550000001".into(),
            first: String::new(),
            last: String::new(),
            to_phone: None,
        };
        app.apply(Action::ShowDialog(Dialog::NewContact), &ctx);
        app.apply(lookup(), &ctx);
        let first_request = app.new_contact_request.unwrap();
        app.switch_account(&second_id);
        app.apply(Action::ShowDialog(Dialog::NewContact), &ctx);
        app.apply(lookup(), &ctx);
        let visible_request = app.new_contact_request.unwrap();
        events
            .send(if failed {
                Event::ContactFailed {
                    request: first_request,
                    error: "Synthetic lookup failure".into(),
                }
            } else {
                Event::ContactReady {
                    request: first_request,
                    id: "15550000001@s.whatsapp.net".into(),
                    name: None,
                }
            })
            .unwrap();
        app.handle_events();
        assert_eq!(app.account().id, second_id);
        assert_eq!(app.dialog, Some(Dialog::NewContact));
        assert_eq!(app.new_contact_request, Some(visible_request));
        assert!(app.new_contact_pending);
        assert!(app.toasts.is_empty());
        assert!(
            !app.actions
                .iter()
                .any(|action| matches!(action, Action::StartChat { .. }))
        );
        assert!(!app.accounts[0].new_contact_pending);
        assert!(
            !app.deferred_account_actions
                .iter()
                .any(|(_, action)| matches!(action, Action::StartChat { .. }))
        );
        assert!(app.accounts[0].new_contact_request.is_none());
    }
}

/// Logout invalidates pending lookups and reconnect permits a fresh request.
#[test]
fn logout_ends_number_lookups_and_allows_retry_after_reconnect() {
    let mut app = app();
    let (backend, _commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let lookup = || Action::NewContact {
        phone: "15550000001".into(),
        first: String::new(),
        last: String::new(),
        to_phone: None,
    };
    app.apply(Action::ShowDialog(Dialog::NewContact), &ctx);
    app.apply(lookup(), &ctx);
    let old_request = app.new_contact_request.unwrap();
    app.handle_link(LinkStatus::LoggedOut, true);
    assert!(!app.new_contact_pending);
    assert!(app.new_contact_request.is_none());
    assert!(app.new_contact_dialog_request.is_none());
    app.handle_link(LinkStatus::Connected, true);
    app.apply(lookup(), &ctx);
    let retry = app.new_contact_request.unwrap();
    assert_ne!(retry, old_request);
    events
        .send(Event::ContactReady {
            request: old_request,
            id: "15550000001@s.whatsapp.net".into(),
            name: None,
        })
        .unwrap();
    app.handle_events();
    assert_eq!(app.new_contact_request, Some(retry));
    assert!(app.new_contact_pending);
    assert_eq!(app.dialog, Some(Dialog::NewContact));
    assert!(
        !app.actions
            .iter()
            .any(|action| matches!(action, Action::StartChat { .. }))
    );
    events
        .send(Event::ContactFailed {
            request: retry,
            error: "Fixture retry failure".into(),
        })
        .unwrap();
    app.handle_events();
    assert!(!app.new_contact_pending);
}

/// Private-reply refusals preserve the owning account's quote and text.
#[test]
fn hidden_account_private_reply_recovery_keeps_the_visible_composer_unchanged() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _) = two_accounts(directory.path());
    let chat = "recipient@s.whatsapp.net";
    for account in &mut app.accounts {
        account
            .chats
            .push(Chat::new(chat.into(), "Synthetic recipient".into()));
        account.open_chat = Some(chat.into());
    }
    let (backend, events) = Backend::detached();
    app.accounts[1].backend = backend;
    let quote = crate::model::ReplyTarget {
        id: "source-message".into(),
        chat: Some("source@g.us".into()),
    };
    events
        .send(Event::SendRefused {
            chat: chat.into(),
            quoting: Some(quote.clone()),
            unsent: Unsent::Text("Hidden correction".into()),
            reason: Refusal::QuoteUnavailable,
        })
        .unwrap();
    app.handle_events();
    assert!(app.composer.is_empty());
    assert!(app.reply_to.is_none());
    let second = app.accounts[1].id.clone();
    app.switch_account(&second);
    assert_eq!(app.composer, "Hidden correction");
    assert_eq!(app.reply_to, Some(quote));
}

#[test]
fn a_second_account_is_remembered_with_the_one_on_screen() {
    let directory = tempfile::tempdir().unwrap();
    let mut app = App::headless(AppDirs::under(directory.path()), Settings::default()).0;
    assert!(!app.has_several_accounts());
    let ctx = egui::Context::default();
    app.apply(Action::AddAccount, &ctx);
    assert!(app.has_several_accounts());
    assert_eq!(app.account().id.as_str(), "2");
    assert!(app.adding_account);
    app.link = LinkStatus::Connected;
    let first = AccountId::first();
    app.apply(Action::SwitchAccount(first.clone()), &ctx);
    assert_eq!(app.account().id, first);
    assert!(app.files.flush(Duration::from_secs(10)));
    let roster = AccountRoster::load(&app.dirs.accounts_file()).unwrap();
    assert_eq!(roster.order, ["1".to_string(), "2".to_string()]);
    assert_eq!(roster.active, "1");
}

/// Two accounts, the second with a recording backend; the first on screen.
fn two_accounts(
    directory: &std::path::Path,
) -> (App, tokio::sync::mpsc::UnboundedReceiver<Command>) {
    let dirs = AppDirs::under(directory);
    let mut app = App::headless(dirs.clone(), Settings::default()).0;
    let mut second = Account::detached(
        &dirs,
        AccountId::parse("2").unwrap(),
        crate::settings::AccountSettings::default(),
    )
    .unwrap()
    .0;
    let (backend, commands) = Backend::recording();
    second.backend = backend;
    second.link = LinkStatus::Connected;
    app.accounts.push(second);
    app.active = 0;
    (app, commands)
}

/// Background history is each account's own switch. Only the account on
/// screen names a chat to ask first, and the worker hears only changes.
#[test]
fn background_history_follows_each_accounts_switch_and_the_screen() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, mut commands) = two_accounts(directory.path());
    let mut sent = || -> Vec<(bool, Option<ChatId>)> {
        std::iter::from_fn(|| commands.try_recv().ok())
            .filter_map(|command| match command {
                Command::SetHistoryPrefetch { on, focused } => Some((on, focused)),
                _ => None,
            })
            .collect()
    };
    app.accounts[1].open_chat = Some("hidden@s.whatsapp.net".into());
    app.sync_prefetch();
    assert_eq!(sent(), [(false, None)], "off by default, and hidden");
    app.sync_prefetch();
    assert!(sent().is_empty(), "nothing changed, nothing sent");

    app.accounts[1].settings.history_prefetch = true;
    app.sync_prefetch();
    assert_eq!(sent(), [(true, None)]);

    app.active = 1;
    app.sync_prefetch();
    assert_eq!(
        sent(),
        [(true, Some("hidden@s.whatsapp.net".into()))],
        "on screen, its open chat goes first"
    );
    assert!(
        !app.accounts[0].settings.history_prefetch,
        "the other account keeps its own switch"
    );
}

#[test]
fn leaving_an_account_before_it_is_linked_removes_it() {
    let directory = tempfile::tempdir().unwrap();
    let mut app = App::headless(AppDirs::under(directory.path()), Settings::default()).0;
    let ctx = egui::Context::default();
    app.apply(Action::AddAccount, &ctx);
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    app.link = LinkStatus::Unlinked {
        qr: None,
        pair_code: None,
        pairing_phone: None,
        expired: false,
    };
    app.apply(Action::CancelAddAccount, &ctx);
    assert_eq!(app.account().id, AccountId::first());
    assert!(!app.adding_account);
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, Command::RemoveAccount)),
        "the unlinked account is removed"
    );
}

#[test]
fn a_hidden_account_never_marks_its_remembered_chat_read() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, mut commands) = two_accounts(directory.path());
    app.window_focused = true;
    app.window_hidden = false;
    let chat = "15550003333@s.whatsapp.net";
    app.accounts[1].open_chat = Some(chat.into());
    app.accounts[1].settings.notifications = true;
    let mut update = Chat::new(chat.into(), "Grace".into());
    update.unread = 1;
    app.active = 1;
    app.events_hidden = true;
    app.handle_chat_updated(update, false);
    app.events_hidden = false;
    app.active = 0;
    let kept = app.accounts[1].chats.iter().find(|known| known.id == chat);
    assert_eq!(kept.unwrap().unread, 1);
    assert!(
        !std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, Command::MarkRead { .. })),
        "no read receipt for a chat nobody is looking at"
    );
}

/// A hidden account's toasts are spoken with its name first, since they
/// show over the chats of the account on screen: a message of its own,
/// and its way back online after a drop that was never announced.
#[test]
fn a_hidden_accounts_toasts_name_the_account() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _commands) = two_accounts(directory.path());
    app.accounts[1].me_name = Some("Studio".into());
    app.accounts[1].link = LinkStatus::Disconnected {
        reason: "fixture".into(),
    };
    app.active = 1;
    app.events_hidden = true;
    app.apply_backend_event(Event::Info("Contact saved".into()), false);
    app.apply_backend_event(Event::Link(LinkStatus::Connected), false);
    app.events_hidden = false;
    app.active = 0;
    app.announcer.show(&egui::Context::default(), true);
    let spoken = app.announcer.spoken().join(" ");
    assert!(spoken.contains("Studio: Contact saved"), "{spoken}");
    assert!(spoken.contains("Studio: Back online"), "{spoken}");
    assert!(!spoken.contains("Connection lost"), "{spoken}");
    // The toasts show as upstream shows them.
    assert!(
        app.toasts
            .iter()
            .any(|toast| toast.message == "Contact saved")
    );
}

/// eframe draws no frame for a minimized, covered or hidden window, so
/// nothing is spoken then. On return, what happened meanwhile is not read
/// out in one burst: only what is still on screen, an unclosed error.
#[test]
fn announcements_go_stale_with_their_toasts_while_nothing_is_drawn() {
    use fastframe_shell::Resident;
    let root = tempfile::tempdir().unwrap();
    let (mut app, _events) = App::headless(AppDirs::under(root.path()), Settings::default());
    let ctx = egui::Context::default();
    app.window_hidden = true;
    app.toast("Copied");
    app.toast_error("Could not send");
    app.headless_frame(&ctx);
    app.announcer.age(INFO_TOAST_LIFETIME);
    app.window_hidden = false;
    app.announcer.show(&ctx, true);
    assert_eq!(app.announcer.spoken()[0], "Could not send");
    assert!(
        app.announcer
            .spoken()
            .iter()
            .all(|text| !text.contains("Copied")),
        "{:?}",
        app.announcer.spoken()
    );
}

/// The lock screen draws no toasts, so a toast, which can name a hidden
/// account or a contact, is not spoken behind it either.
#[test]
fn a_toast_is_not_spoken_while_the_app_is_locked() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _commands) = two_accounts(directory.path());
    app.accounts[1].me_name = Some("Studio".into());
    app.active = 1;
    app.events_hidden = true;
    app.apply_backend_event(Event::Info("Contact saved".into()), false);
    app.events_hidden = false;
    app.active = 0;
    // What ui::announce passes on a locked frame.
    app.announcer.show(&egui::Context::default(), false);
    let spoken = app.announcer.spoken().join(" ");
    assert!(!spoken.contains("Studio"), "{spoken}");
    assert!(!spoken.contains("Contact saved"), "{spoken}");
}

/// Another account on screen has its own link: the previous account's
/// offline episode is over for the announcements.
#[test]
fn switching_accounts_ends_the_announced_offline_episode() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _commands) = two_accounts(directory.path());
    let ctx = egui::Context::default();
    app.announced_offline = true;
    app.announced_connecting = true;
    app.apply(Action::SwitchAccount(AccountId::parse("2").unwrap()), &ctx);
    assert_eq!(app.account().id.as_str(), "2");
    assert!(!app.announced_offline);
    assert!(!app.announced_connecting);
}

/// A message spoken for one account is not left readable in the tree
/// once another account is on screen.
#[test]
fn switching_accounts_empties_the_spoken_messages() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _commands) = two_accounts(directory.path());
    let ctx = egui::Context::default();
    app.announcer
        .say(crate::announcer::Category::Message, "Ada: Hello");
    app.announcer.show(&ctx, true);
    assert!(app.announcer.spoken().contains(&"Ada: Hello"));
    app.apply(Action::SwitchAccount(AccountId::parse("2").unwrap()), &ctx);
    app.announcer.show(&ctx, true);
    assert!(
        !app.announcer
            .spoken()
            .iter()
            .any(|slot| slot.contains("Hello"))
    );
}

#[test]
fn the_taskbar_counts_every_account_and_the_switcher_the_others() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _commands) = two_accounts(directory.path());
    let mut mine = Chat::new("15550004444@s.whatsapp.net".into(), "Ada".into());
    mine.unread = 1;
    app.accounts[0].chats.push(mine);
    for id in ["15550005555@s.whatsapp.net", "15550006666@s.whatsapp.net"] {
        let mut theirs = Chat::new(id.into(), "Grace".into());
        theirs.unread = 3;
        app.accounts[1].chats.push(theirs);
    }
    assert_eq!(app.unread_chat_count(), 1);
    assert_eq!(app.unread_chat_count_everywhere(), 3);
    assert_eq!(app.unread_chat_count_elsewhere(), 2);
    assert_eq!(app.icon_badge_count(), 3);
    // An account with desktop notifications off leaves the icon's badge.
    app.accounts[1].settings.notifications = false;
    assert_eq!(app.icon_badge_count(), 1);
    app.accounts[0].settings.notifications = false;
    assert_eq!(
        app.icon_badge_count(),
        0,
        "no badge with every account quiet"
    );
    assert_eq!(
        app.unread_chat_count_everywhere(),
        3,
        "the lists still count"
    );
}

#[test]
fn global_settings_reach_every_account() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, mut commands) = two_accounts(directory.path());
    let ctx = egui::Context::default();
    let folder = directory.path().join("Downloads");
    app.apply(Action::SetDownloadFolder(Some(folder.clone())), &ctx);
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(
            command,
            Command::SetDownloadFolder(Some(ref chosen)) if *chosen == folder
        )),
        "the hidden account downloads there too"
    );
    app.apply(Action::SetKeepChatsArchived(false), &ctx);
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, Command::SetKeepChatsArchived(false))),
        "the hidden account unarchives on new messages too"
    );
}

#[test]
fn the_microphone_and_push_to_talk_reach_every_account() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, mut commands) = two_accounts(directory.path());
    let ctx = egui::Context::default();
    let device = crate::settings::SavedDevice {
        id: "usb-mic".into(),
        name: "USB Microphone".into(),
    };
    app.apply(Action::SetMicrophone(Some(device.clone())), &ctx);
    app.apply(Action::SetPushToTalk(true), &ctx);
    assert_eq!(app.settings.microphone, Some(device.clone()));
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(
            command,
            Command::SetCallInput { microphone: Some(ref picked), push_to_talk: true, .. }
                if *picked == device
        )),
        "the hidden account's calls open the microphone and wait for the key too"
    );
}

/// The call's own account hears when the push to talk key goes down and up, once each, and
/// nothing while push to talk is off or the window is not in front.
#[test]
fn push_to_talk_tells_the_calls_account_when_the_key_is_held() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, mut commands) = two_accounts(directory.path());
    let mut call = crate::calls::CallUpdate::placing(1, "15550001111@s.whatsapp.net".into(), false);
    call.phase = crate::calls::CallPhase::Active;
    app.call = Some(call);
    app.call_account = Some(app.accounts[1].id.clone());
    app.window_focused = true;
    let mut talking = |app: &mut App| {
        app.sync_push_to_talk();
        std::iter::from_fn(|| commands.try_recv().ok())
            .filter_map(|command| match command {
                Command::SetCallTalking(held) => Some(held),
                _ => None,
            })
            .collect::<Vec<bool>>()
    };
    app.push_to_talk.key_held = true;
    assert_eq!(talking(&mut app), Vec::<bool>::new(), "push to talk is off");
    app.settings.push_to_talk = true;
    assert_eq!(talking(&mut app), vec![true]);
    assert_eq!(talking(&mut app), Vec::<bool>::new(), "said once");
    app.push_to_talk.key_held = false;
    app.push_to_talk.pointer_held = true;
    assert_eq!(
        talking(&mut app),
        Vec::<bool>::new(),
        "the button holds it too"
    );
    app.push_to_talk.pointer_held = false;
    assert_eq!(talking(&mut app), vec![false]);
    app.push_to_talk.key_held = true;
    app.window_focused = false;
    assert_eq!(
        talking(&mut app),
        Vec::<bool>::new(),
        "a key held in another window is not ours"
    );
    assert!(!app.push_to_talk.key_held);
}

/// Quit hides to the tray when the setting and tray allow it.
/// Quit completely always ends the process.
#[test]
fn quitting_can_hide_to_the_tray_or_end_the_process() {
    use fastframe_shell::{Closed, Resident};
    let ctx = egui::Context::default();

    let mut hiding = app();
    hiding.test_tray_shown = Some(true);
    hiding.apply(Action::Quit, &ctx);
    assert!(hiding.hide_intent);
    assert!(!hiding.quit_requested);
    assert_eq!(hiding.closed(), Closed::Hide);

    let mut quitting = app();
    quitting.test_tray_shown = Some(false);
    quitting.apply(Action::Quit, &ctx);
    assert!(quitting.quit_requested);
    assert_eq!(quitting.closed(), Closed::Quit);

    let mut complete = app();
    complete.test_tray_shown = Some(true);
    complete.apply(Action::QuitCompletely, &ctx);
    assert!(complete.quit_requested);
    assert!(!complete.hide_intent);
    assert_eq!(complete.closed(), Closed::Quit);
}

/// `zeus quit` always ends the process, and does even behind the
/// app lock, since quitting reveals nothing.
#[test]
fn a_quit_request_quits_even_behind_the_lock() {
    let ctx = egui::Context::default();
    let mut app = app();
    app.app_lock = crate::app_lock::AppLock::new(true);
    assert!(app.app_lock.is_locked());
    let queue = std::sync::Arc::new(std::sync::Mutex::new(vec![ControlCommand::Quit]));
    app.control_commands = Some(queue);
    app.handle_control_commands();
    app.apply_actions(&ctx);
    assert!(app.quit_requested);
    assert_eq!(
        fastframe_shell::Resident::closed(&app),
        fastframe_shell::Closed::Quit
    );
}

#[test]
fn a_notification_behind_the_lock_keeps_its_account() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _commands) = two_accounts(directory.path());
    app.app_lock = crate::app_lock::AppLock::new(true);
    app.notification_opens
        .lock()
        .unwrap()
        .push(crate::notify::NotificationTarget {
            account: AccountId::parse("2").unwrap(),
            chat: "15550003333@s.whatsapp.net".into(),
            message: Some("m1".into()),
        });
    app.handle_notification_opens();
    assert_eq!(
        app.account().id,
        AccountId::first(),
        "nothing changes while locked"
    );
    assert!(matches!(
        app.app_lock.deferred.as_slice(),
        [crate::app_lock::Deferred::Message(target)] if target.account.as_str() == "2"
    ));
}

#[test]
fn removing_an_earlier_account_keeps_the_open_one() {
    let directory = tempfile::tempdir().unwrap();
    let dirs = AppDirs::under(directory.path());
    let mut app = App::headless(dirs.clone(), Settings::default()).0;
    let second = Account::detached(
        &dirs,
        AccountId::parse("2").unwrap(),
        crate::settings::AccountSettings::default(),
    )
    .unwrap()
    .0;
    let third = Account::detached(
        &dirs,
        AccountId::parse("3").unwrap(),
        crate::settings::AccountSettings::default(),
    )
    .unwrap()
    .0;
    app.accounts.push(second);
    app.accounts.push(third);
    app.active = 1;
    app.composer = "keep typing".into();
    let kept = app.account().id.clone();
    app.finish_removed(0);
    assert_eq!(app.account().id, kept);
    assert_eq!(app.accounts.len(), 2);
    assert_eq!(app.composer, "keep typing");
}

#[test]
fn a_hidden_account_draft_does_not_fill_the_open_composer() {
    let directory = tempfile::tempdir().unwrap();
    let dirs = AppDirs::under(directory.path());
    let mut app = App::headless(dirs.clone(), Settings::default()).0;
    let (second, events) = Account::detached(
        &dirs,
        AccountId::parse("2").unwrap(),
        crate::settings::AccountSettings::default(),
    )
    .unwrap();
    app.accounts.push(second);
    app.active = 0;
    app.composer = "visible".into();
    app.accounts[1].open_chat = Some("1@s.whatsapp.net".into());
    events
        .send(crate::backend::Event::Drafts(vec![(
            "1@s.whatsapp.net".into(),
            "from work".into(),
            0,
        )]))
        .unwrap();
    app.handle_events();
    assert_eq!(app.composer, "visible");
    assert_eq!(
        app.accounts[1]
            .drafts
            .get("1@s.whatsapp.net")
            .map(String::as_str),
        Some("from work")
    );
}

#[test]
fn a_notification_action_keeps_its_account_when_another_emits() {
    let directory = tempfile::tempdir().unwrap();
    let dirs = AppDirs::under(directory.path());
    let mut app = App::headless(dirs.clone(), Settings::default()).0;
    let (second, events) = Account::detached(
        &dirs,
        AccountId::parse("2").unwrap(),
        crate::settings::AccountSettings::default(),
    )
    .unwrap();
    app.accounts.push(second);
    app.active = 0;
    app.actions.push(Action::ShowWindow);
    events
        .send(crate::backend::Event::ChatSoundPicked {
            chat: "1@s.whatsapp.net".into(),
            path: directory.path().join("ding.ogg"),
        })
        .unwrap();
    app.handle_events();
    assert!(
        app.actions
            .iter()
            .any(|action| matches!(action, Action::ShowWindow)),
        "a click waiting before the batch stays untagged"
    );
    assert_eq!(app.deferred_account_actions.len(), 1);
    assert_eq!(app.deferred_account_actions[0].0.as_str(), "2");
}

/// A trackpad gesture keeps its pane while fastframe-scroll says it goes
/// on: a frame that is slow to draw is no pause, and the gesture's glide
/// stays with the pane too. A pause in the input itself ends the gesture.
#[cfg(target_os = "linux")]
#[test]
fn a_trackpad_gesture_keeps_its_pane_through_a_slow_frame_and_its_glide() {
    let mut app = app();
    let ctx = egui::Context::default();
    let run = |app: &mut App, time: f64, delta: egui::Vec2| {
        let events = if delta == egui::Vec2::ZERO {
            Vec::new()
        } else {
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta,
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
            }]
        };
        let mut output = ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                let ctx = ui.ctx().clone();
                app.scrolling.apply(&ctx);
                app.route_scroll(&ctx);
            },
        );
        output.textures_delta.clear();
    };
    for frame in 0..6 {
        run(&mut app, f64::from(frame) / 60.0, egui::vec2(0.0, 30.0));
    }
    assert!(app.scrolling.from_trackpad());
    app.scroll_route.owner = Some(ScrollPane::Messages);
    // A frame that takes a quarter of a second to draw, 16 ms of input
    // time after the last: nothing about the gesture has changed.
    std::thread::sleep(Duration::from_millis(250));
    run(&mut app, 6.0 / 60.0, egui::Vec2::ZERO);
    assert!(
        !app.scrolling.gliding(),
        "a slow frame lets the gesture glide"
    );
    assert_eq!(
        app.scroll_route.owner,
        Some(ScrollPane::Messages),
        "a slow frame lets go of the gesture's pane"
    );
    // A pause in the input itself ends the gesture, which glides, still
    // with its pane.
    run(&mut app, 6.0 / 60.0 + 0.2, egui::Vec2::ZERO);
    assert!(app.scrolling.gliding(), "the lifted gesture glides");
    run(&mut app, 6.0 / 60.0 + 0.25, egui::Vec2::ZERO);
    assert_eq!(
        app.scroll_route.owner,
        Some(ScrollPane::Messages),
        "the glide lets go of the gesture's pane"
    );
    // Once the glide is over, the pane is free for the next gesture.
    let mut time = 6.0 / 60.0 + 0.25;
    while app.scrolling.gliding() && time < 10.0 {
        time += 1.0 / 60.0;
        run(&mut app, time, egui::Vec2::ZERO);
    }
    assert!(!app.scrolling.gliding(), "the glide stops");
    run(&mut app, time + 1.0, egui::Vec2::ZERO);
    assert_eq!(app.scroll_route.owner, None, "the next gesture picks");
}

/// The chat a link asked for can refuse to open: a locked chat outside
/// its folder stays shut, leaving the reader where they were. Its
/// template must not follow them there.
#[test]
fn a_template_does_not_land_in_another_chat() {
    let ctx = egui::Context::default();
    let mut app = app();
    let here = "here@s.whatsapp.net";
    let locked = "locked@s.whatsapp.net";
    app.chats.push(Chat::new(here.into(), "Here".into()));
    let mut shut = Chat::new(locked.into(), "Shut".into());
    shut.locked = true;
    app.chats.push(shut);
    app.open_chat = Some(here.into());

    app.apply(
        Action::PrefillComposer {
            chat: locked.into(),
            text: "This is not here".into(),
        },
        &ctx,
    );

    assert_eq!(app.open_chat.as_deref(), Some(here));
    assert!(
        app.composer.is_empty(),
        "the template stayed out of the open chat: {:?}",
        app.composer
    );
}

/// A link's template is a start, not something the reader left behind:
/// leaving the chat it filled must not store it as their draft.
#[test]
fn a_template_is_not_stored_as_a_draft() {
    let ctx = egui::Context::default();
    let mut app = app();
    let chat = "peer@s.whatsapp.net";
    let other = "other@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));
    app.chats.push(Chat::new(other.into(), "Other".into()));

    app.apply(
        Action::StartChat {
            dismiss_dialog: true,
            id: chat.into(),
            name: "Peer".into(),
        },
        &ctx,
    );
    app.apply(
        Action::PrefillComposer {
            chat: chat.into(),
            text: "Invoice 123 is attached".into(),
        },
        &ctx,
    );
    assert_eq!(app.composer, "Invoice 123 is attached");

    app.apply(Action::OpenChat(other.into()), &ctx);

    assert_eq!(
        app.drafts.get(chat),
        None,
        "the template became a draft: {:?}",
        app.drafts.get(chat)
    );
}

/// Every path that saves the composer has to know a template is not the
/// reader's text, not only the one that switches chats.
#[test]
fn a_template_is_not_saved_by_any_other_path_either() {
    for save in [
        // Closing the chat.
        "close", // Switching account parks the composer.
        "park",  // Locking or shutting down flushes it.
        "flush", // Hiding a locked chat stores it.
        "hide",
    ] {
        let ctx = egui::Context::default();
        let mut app = app();
        let chat = "peer@s.whatsapp.net";
        app.chats.push(Chat::new(chat.into(), "Peer".into()));
        app.apply(
            Action::StartChat {
                dismiss_dialog: true,
                id: chat.into(),
                name: "Peer".into(),
            },
            &ctx,
        );
        app.apply(
            Action::PrefillComposer {
                chat: chat.into(),
                text: "Invoice 123".into(),
            },
            &ctx,
        );

        match save {
            "close" => app.apply(Action::CloseChat, &ctx),
            "park" => app.park_composer(),
            "flush" => app.flush_open_draft(),
            "hide" => app.hide_locked_chat(chat),
            _ => unreachable!(),
        }

        assert_eq!(
            app.drafts.get(chat),
            None,
            "the {save} path stored the template as a draft: {:?}",
            app.drafts.get(chat)
        );
    }
}

/// The same paths must not delete a draft the reader did write, which is
/// the other half of the same rule.
#[test]
fn a_template_never_deletes_the_readers_draft() {
    let ctx = egui::Context::default();
    let mut app = app();
    let chat = "peer@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));
    app.apply(
        Action::StartChat {
            dismiss_dialog: true,
            id: chat.into(),
            name: "Peer".into(),
        },
        &ctx,
    );
    // The reader's draft arrives while the chat is open, as it does when
    // the archive answers after the window is up.
    app.drafts.insert(chat.into(), "Half written".into());
    app.composer = "Half written".into();

    app.apply(Action::CloseChat, &ctx);

    assert_eq!(
        app.drafts.get(chat).map(String::as_str),
        Some("Half written"),
        "the reader's own draft survived"
    );
}

/// A reply the reader armed is theirs to send: a template must not take
/// the composer and drop the quote with it.
#[test]
fn a_template_leaves_an_armed_reply_alone() {
    let ctx = egui::Context::default();
    let mut app = app();
    let chat = "peer@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));
    app.apply(
        Action::StartChat {
            dismiss_dialog: true,
            id: chat.into(),
            name: "Peer".into(),
        },
        &ctx,
    );
    app.reply_to = Some("m1".into());

    app.apply(
        Action::PrefillComposer {
            chat: chat.into(),
            text: "Invoice 123".into(),
        },
        &ctx,
    );

    assert_eq!(app.reply_to.as_deref(), Some("m1"), "the reply is kept");
    assert!(app.composer.is_empty(), "and the composer is untouched");
}

/// An edit of a template is the reader's own text, and is kept the way
/// any other unsent text is.
#[test]
fn an_edited_template_is_kept_as_a_draft() {
    let ctx = egui::Context::default();
    let mut app = app();
    let chat = "peer@s.whatsapp.net";
    let other = "other@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));
    app.chats.push(Chat::new(other.into(), "Other".into()));

    app.apply(
        Action::StartChat {
            dismiss_dialog: true,
            id: chat.into(),
            name: "Peer".into(),
        },
        &ctx,
    );
    app.apply(
        Action::PrefillComposer {
            chat: chat.into(),
            text: "Invoice 123".into(),
        },
        &ctx,
    );
    app.composer = "Invoice 123, paid".into();

    app.apply(Action::OpenChat(other.into()), &ctx);

    assert_eq!(
        app.drafts.get(chat).map(String::as_str),
        Some("Invoice 123, paid")
    );
}

/// Unsent text the reader wrote wins over a template: a link does not
/// replace what they were already going to send.
#[test]
fn a_template_leaves_the_readers_own_draft_alone() {
    let ctx = egui::Context::default();
    let mut app = app();
    let chat = "peer@s.whatsapp.net";
    let other = "other@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));
    app.chats.push(Chat::new(other.into(), "Other".into()));
    app.drafts.insert(chat.into(), "Half written".into());

    app.apply(
        Action::StartChat {
            dismiss_dialog: true,
            id: chat.into(),
            name: "Peer".into(),
        },
        &ctx,
    );
    app.apply(
        Action::PrefillComposer {
            chat: chat.into(),
            text: "Invoice 123".into(),
        },
        &ctx,
    );

    assert_eq!(app.composer, "Half written", "the draft is what is shown");

    // Opening the chat took the draft into the composer, as it does for
    // any chat. Leaving stores it back, and it is still the reader's.
    app.apply(Action::OpenChat(other.into()), &ctx);
    assert_eq!(
        app.drafts.get(chat).map(String::as_str),
        Some("Half written"),
        "the template did not become the stored draft"
    );
    app.apply(Action::OpenChat(chat.into()), &ctx);
    assert_eq!(app.composer, "Half written", "and it comes back");
}

/// A chat that is gone or emptied takes its confirmation with it: a modal
/// left behind for a chat that no longer exists still dispatches its
/// action, and after a remote clear that action would take what arrived
/// since.
#[test]
fn a_remote_removal_or_clear_closes_the_confirmation() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let chat = "peer@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));

    app.dialog = Some(Dialog::ConfirmClearChat(chat.into()));
    events
        .send(Event::ChatCleared {
            chat: chat.into(),
            through: 100,
        })
        .unwrap();
    app.handle_events();
    assert!(
        app.dialog.is_none(),
        "a cleared chat closes its confirmation"
    );

    app.dialog = Some(Dialog::ConfirmClearChat(chat.into()));
    events
        .send(Event::ChatRemoved { chat: chat.into() })
        .unwrap();
    app.handle_events();
    assert!(
        app.dialog.is_none(),
        "a removed chat closes its confirmation"
    );
}

/// Demo and test runs share the machine with a linked ZapFast, whose real
/// taskbar badge they must not overwrite.
/// A background page is not an answer to a request the reader made.
/// Counting it as one would look like the phone missing, and back off the
/// next scroll by the miss cooldown.
#[test]
fn a_silent_page_does_not_count_against_the_phone() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let chat = "peer@s.whatsapp.net";
    {
        let conversation = app.conversations.entry(chat.into()).or_default();
        conversation.fetching_phone = true;
        conversation.phone_misses = 2;
        conversation.complete = true;
    }

    events
        .send(Event::OlderFetched {
            chat: chat.into(),
            more: true,
            silent: true,
        })
        .unwrap();
    app.handle_events();

    let conversation = app.conversations.get(chat).expect("the chat");
    assert_eq!(
        conversation.phone_misses, 2,
        "a background page is not a miss"
    );
    assert!(
        !conversation.complete,
        "and it sends the view back to the archive, which holds the older messages the page just filed"
    );
    assert!(
        conversation.fetching_phone,
        "a background page leaves the reader's request in flight"
    );

    // A page the reader asked for still counts, and ends the wait.
    events
        .send(Event::OlderFetched {
            chat: chat.into(),
            more: false,
            silent: false,
        })
        .unwrap();
    app.handle_events();
    let conversation = app.conversations.get(chat).expect("the chat");
    assert_eq!(conversation.phone_misses, 3);
    assert!(conversation.phone_exhausted);
    assert!(!conversation.complete);
    assert!(!conversation.fetching_phone);
}

#[test]
fn demo_and_test_runs_do_not_publish_a_taskbar_badge() {
    let app = app();
    assert!(app.badge.is_none());
    #[cfg(target_os = "windows")]
    assert!(app.taskbar_badge_count().is_none());
}

/// Every account reconnects when the system reports a wake, and a sleep
/// is answered at once, with the settings saved.
#[test]
fn a_wake_reconnects_every_account_and_a_sleep_saves_first() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    app.power.send(fastframe_power::Event::Resumed);
    app.handle_power();
    assert!(matches!(commands.try_recv(), Ok(Command::Resumed)));
    assert!(commands.try_recv().is_err(), "once per wake");

    app.settings_dirty = true;
    let ack = fastframe_power::Ack::default();
    app.power.send(fastframe_power::Event::Suspending(ack));
    app.handle_power();
    assert!(!app.settings_dirty, "saved before sleeping");
    assert!(commands.try_recv().is_err());
}

/// Windows' solid Mica fallback must not show through the selected theme.
#[cfg(windows)]
#[test]
fn the_window_uses_its_own_background_when_mica_falls_back() {
    let app = app();
    let ctx = egui::Context::default();
    let available = |focused, minimized, expected| {
        let mut input = egui::RawInput::default();
        let viewport = input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
        viewport.focused = Some(focused);
        viewport.minimized = Some(minimized);
        let mut output = ctx.run_ui(input, |ui| {
            assert_eq!(app.window_backdrop_available(ui.ctx()), expected);
        });
        output.textures_delta.clear();
    };

    available(true, false, true);
    available(false, false, false);
    available(true, true, false);
    available(true, false, true);
    use fastframe_power::Conditions;
    for conditions in [
        Conditions {
            saver: true,
            ..Default::default()
        },
        Conditions {
            display_off: true,
            ..Default::default()
        },
        Conditions {
            locked: true,
            ..Default::default()
        },
    ] {
        app.power.set_conditions(conditions);
        available(true, false, false);
    }
    app.power.set_conditions(Conditions::default());
    available(true, false, true);
}

/// Windows often reports the wake before Wi-Fi is back, so the network
/// coming back reconnects every account again, once per return.
#[test]
fn the_network_coming_back_reconnects_every_account_once() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let online = |online| fastframe_power::Conditions {
        online,
        ..Default::default()
    };
    app.handle_power();
    assert!(commands.try_recv().is_err(), "online from the start");
    app.power.set_conditions(online(false));
    app.handle_power();
    assert!(commands.try_recv().is_err(), "going offline asks nothing");
    app.power.set_conditions(online(true));
    app.handle_power();
    assert!(matches!(commands.try_recv(), Ok(Command::Resumed)));
    assert!(commands.try_recv().is_err(), "once per return");
    app.handle_power();
    assert!(
        commands.try_recv().is_err(),
        "not again while it stays online"
    );
}

/// A settings save hands its bytes to the file writer and returns while
/// the disk is still busy, so the window never waits for it.
#[test]
fn a_settings_save_does_not_wait_for_the_disk() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _events) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    let (written, writes) = std::sync::mpsc::channel();
    app.files = fastframe_file::Writer::with_write(move |path, contents, access| {
        gate.lock().unwrap().recv().unwrap();
        written
            .send((path.to_owned(), contents.to_vec(), access))
            .unwrap();
        Ok(())
    });
    app.settings.check_for_updates = false;
    app.save_settings();
    assert!(writes.try_recv().is_err(), "nothing written yet");
    release.send(()).unwrap();
    assert!(app.files.flush(Duration::from_secs(10)));
    let (path, contents, access) = writes.try_recv().expect("written after the flush");
    assert_eq!(path, app.dirs.settings_file());
    assert_eq!(access, fastframe_file::Access::Default);
    let saved: serde_json::Value = serde_json::from_slice(&contents).unwrap();
    assert_eq!(saved["check_for_updates"], false);
}

/// Settings and account settings waiting for their save are on the disk
/// by the time a sleep is acknowledged, and again when the app quits.
#[test]
fn sleeping_and_quitting_wait_for_the_settings_to_reach_the_disk() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _events) = App::headless(AppDirs::under(root.path()), Settings::default());
    app.settings.check_for_updates = false;
    app.mark_settings_dirty();
    app.account_mut().settings.history_prefetch = true;
    app.account_mut().mark_settings_dirty();
    app.power.send(fastframe_power::Event::Suspending(
        fastframe_power::Ack::default(),
    ));
    app.handle_power();
    assert!(!Settings::load(&app.dirs.settings_file()).check_for_updates);
    let account_file = app.account().dirs.settings_file();
    assert!(crate::settings::AccountSettings::load(&account_file).history_prefetch);

    app.settings.check_for_updates = true;
    app.mark_settings_dirty();
    app.shutdown();
    assert!(Settings::load(&app.dirs.settings_file()).check_for_updates);
}

/// The window's geometry is remembered in the logic pass, which eframe
/// runs for a minimized window too, and only a change marks the settings
/// for saving.
#[test]
fn the_logic_pass_remembers_the_window_geometry() {
    let mut app = app();
    let ctx = egui::Context::default();
    let run = |app: &mut App, rect: egui::Rect| {
        let mut input = egui::RawInput::default();
        let info = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        info.inner_rect = Some(rect);
        info.outer_rect = Some(rect.expand(4.0));
        info.maximized = Some(false);
        let mut output = ctx.run_ui(input, |ui| app.window_logic(ui.ctx()));
        output.textures_delta.clear();
    };
    let rect = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(1280.0, 800.0));
    run(&mut app, rect);
    assert!(app.settings_dirty);
    assert_eq!(
        (app.settings.window_width, app.settings.window_height),
        (Some(1280.0), Some(800.0))
    );

    app.settings_dirty = false;
    run(&mut app, rect);
    assert!(!app.settings_dirty, "nothing changed, nothing to save");
}

/// A short chat asks the phone by itself; only the reader scrolling to
/// the top makes a request theirs, so only then may a silent phone be
/// reported (#325). Scrolling up during an automatic request claims it
/// once rather than asking twice.
#[test]
fn only_the_reader_scrolling_up_asks_the_phone_explicitly() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    app.link = LinkStatus::Connected;
    let chat = "4915700000003@s.whatsapp.net";
    let conversation = app.conversations.entry(chat.into()).or_default();
    conversation.merge(vec![message(chat, "m1", 100)], false);
    conversation.complete = true;
    let mut asked = || {
        std::iter::from_fn(|| commands.try_recv().ok())
            .filter_map(|command| match command {
                Command::FetchOlder { explicit, .. } => Some(explicit),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    app.load_older(chat, false);
    assert_eq!(asked(), [false]);
    app.load_older(chat, false);
    assert_eq!(asked(), [false; 0], "one request at a time");
    app.load_older(chat, true);
    assert_eq!(asked(), [true], "the reader claims the waiting request");
    app.load_older(chat, true);
    assert_eq!(asked(), [false; 0], "and only once");

    events
        .send(Event::OlderFetched {
            chat: chat.into(),
            more: false,
            silent: false,
        })
        .unwrap();
    app.handle_events();
    assert!(!app.conversations[chat].phone_explicit);
    app.load_older(chat, true);
    assert_eq!(
        asked(),
        [false; 0],
        "a chat at its start is not asked again"
    );
}

#[test]
fn the_new_contact_box_remembers_whether_to_save_to_the_phone() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let to_phone = |commands: &mut tokio::sync::mpsc::UnboundedReceiver<Command>| {
        std::iter::from_fn(|| commands.try_recv().ok())
            .find_map(|command| match command {
                Command::NewContact { to_phone, .. } => Some(to_phone),
                _ => None,
            })
            .expect("the number is checked")
    };
    app.apply(Action::ShowDialog(Dialog::NewContact), &ctx);
    assert!(app.new_contact_to_phone, "on until turned off");
    let add = |to_phone, first: &str| Action::NewContact {
        phone: "15550002222".into(),
        first: first.into(),
        last: String::new(),
        to_phone,
    };
    app.apply(add(Some(false), "Ada"), &ctx);
    assert!(!to_phone(&mut commands));
    assert!(!app.account().settings.save_contacts_to_phone);
    assert!(app.account().settings_dirty);
    app.apply(Action::ShowDialog(Dialog::NewContact), &ctx);
    assert!(!app.new_contact_to_phone, "the next dialog starts from it");
    // Opening a chat without a name saves nothing, so it keeps the choice.
    app.apply(add(Some(true), ""), &ctx);
    assert!(to_phone(&mut commands));
    assert!(!app.account().settings.save_contacts_to_phone);
    // A shared contact's Add follows the last choice.
    app.apply(add(None, "Bob"), &ctx);
    assert!(!to_phone(&mut commands));
}

#[test]
fn hiding_the_chat_list_always_collapses_it_to_avatars() {
    let mut app = app();
    let ctx = egui::Context::default();
    assert_eq!(app.sidebar_mode(), SidebarDisplayMode::Expanded);
    app.apply(Action::ToggleSidebar, &ctx);
    assert_eq!(
        app.sidebar_mode(),
        SidebarDisplayMode::CollapsedIconsOnly,
        "hiding the list leaves the avatar column"
    );
    app.apply(Action::ToggleSidebar, &ctx);
    assert_eq!(
        app.sidebar_mode(),
        SidebarDisplayMode::Expanded,
        "and brings the full list back"
    );
}

#[test]
fn wallpaper_colors_remain_independent_between_themes() {
    let mut app = app();
    let ctx = egui::Context::default();
    let light_color = crate::settings::WallpaperColor::Cruise;
    let dark_color = crate::settings::WallpaperColor::Nordic;
    let original_dark_color = app.settings.dark_wallpaper_color;

    app.palette.dark = false;
    app.apply(Action::SetWallpaperColor(light_color), &ctx);
    assert_eq!(app.settings.wallpaper_color, light_color);
    assert_eq!(app.settings.dark_wallpaper_color, original_dark_color);
    assert!(app.settings_dirty);

    app.settings_dirty = false;
    app.palette.dark = true;
    app.apply(Action::SetWallpaperColor(dark_color), &ctx);
    assert_eq!(app.settings.dark_wallpaper_color, dark_color);
    assert_eq!(app.settings.wallpaper_color, light_color);
    assert!(app.settings_dirty);
}

fn local_pack(name: &str, dir: &str) -> StickerPack {
    StickerPack {
        name: name.into(),
        dir: PathBuf::from(dir),
        stickers: Vec::new(),
        local: true,
    }
}

fn stickers_event(packs: Vec<StickerPack>) -> Event {
    Event::Stickers {
        favorites: Vec::new(),
        packs,
        recent: Vec::new(),
        received: Vec::new(),
        emojis: std::collections::HashMap::new(),
        sounds: std::collections::HashSet::new(),
    }
}

#[test]
fn a_new_pack_is_selected_once_the_backend_lists_it() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, events) = App::headless(AppDirs::under(root.path()), Settings::default());
    let ctx = egui::Context::default();
    app.apply(Action::CreateStickerPack("   ".into()), &ctx);
    app.apply(Action::CreateStickerPack("  Bom dia  ".into()), &ctx);
    assert_eq!(app.sticker_shelf, StickerShelf::Recent, "no folder yet");
    events.send(stickers_event(Vec::new())).unwrap();
    app.handle_events();
    assert_eq!(app.sticker_shelf, StickerShelf::Recent, "an update waits");
    events
        .send(stickers_event(vec![
            local_pack("Bom dia", "/packs/Bom dia 2"),
            local_pack("Bom dia", "/packs/Bom dia"),
        ]))
        .unwrap();
    app.handle_events();
    assert_eq!(
        app.sticker_shelf,
        StickerShelf::Pack(PathBuf::from("/packs/Bom dia 2")),
        "the trimmed name picks the newest pack of that name"
    );
    app.apply(Action::SelectStickerShelf(StickerShelf::Favorites), &ctx);
    assert_eq!(app.sticker_shelf, StickerShelf::Favorites);
}

#[test]
fn a_pack_that_vanished_cannot_stay_selected() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, events) = App::headless(AppDirs::under(root.path()), Settings::default());
    events
        .send(stickers_event(vec![local_pack(
            "Bom dia",
            "/packs/Bom dia",
        )]))
        .unwrap();
    app.handle_events();
    let ctx = egui::Context::default();
    app.apply(
        Action::SelectStickerShelf(StickerShelf::Pack(PathBuf::from("/packs/Bom dia"))),
        &ctx,
    );
    assert!(app.selected_pack().is_some());
    events.send(stickers_event(Vec::new())).unwrap();
    app.handle_events();
    assert_eq!(
        app.sticker_shelf,
        StickerShelf::Recent,
        "a pack deleted elsewhere cannot stay open"
    );
}

fn paste_release() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::V,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }
}

fn clipboard_frame(
    app: &mut App,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    image: bool,
) -> usize {
    clipboard_frame_with_files(app, ctx, events, None, image).0
}

/// Runs a frame whose clipboard holds `files` and, if `image`, a picture.
/// Returns how often the clipboard and its picture were read.
fn clipboard_frame_with_files(
    app: &mut App,
    ctx: &egui::Context,
    mut events: Vec<egui::Event>,
    files: Option<Vec<PathBuf>>,
    image: bool,
) -> (usize, usize) {
    let mut reads = 0;
    let mut image_reads = 0;
    if !events
        .iter()
        .any(|event| matches!(event, egui::Event::ModifiersChanged(_)))
    {
        events.insert(0, egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
    }
    let mut output = ctx.run_ui(
        egui::RawInput {
            events,
            ..Default::default()
        },
        |ui| {
            app.take_clipboard_paste(ui.ctx(), || {
                reads += 1;
                clipboard_contents(
                    || files.clone().ok_or_else(|| "no fixture files".to_owned()),
                    || {
                        image_reads += 1;
                        image
                            .then(|| (2, 2, vec![200; 16]))
                            .ok_or_else(|| "no fixture picture".to_owned())
                    },
                )
                .ok()
            });
            ui.add(
                egui::TextEdit::singleline(&mut app.composer).id(egui::Id::new("composer-text")),
            );
            app.apply_actions(ui.ctx());
        },
    );
    output.textures_delta.clear();
    (reads, image_reads)
}

fn clipboard_app() -> (App, egui::Context) {
    let mut app = app();
    app.open_chat = Some("fixture".into());
    app.chats
        .push(Chat::new("fixture".into(), "Fixture".into()));
    app.composer = "caption".into();
    let ctx = egui::Context::default();
    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("composer-text")));
    clipboard_frame(&mut app, &ctx, vec![], false);
    (app, ctx)
}

#[test]
fn image_paste_consumes_source_text_and_stages_once_across_frames() {
    let (mut app, ctx) = clipboard_app();
    let reads = clipboard_frame(
        &mut app,
        &ctx,
        vec![egui::Event::Paste("https://example.org/picture.png".into())],
        true,
    );
    assert_eq!(reads, 1);
    assert_eq!(app.pending.len(), 1);
    assert_eq!(app.composer, "caption");
    assert_eq!(
        clipboard_frame(&mut app, &ctx, vec![paste_release()], true),
        0
    );
    assert_eq!(
        app.pending.len(),
        1,
        "release must not duplicate the picture"
    );
    assert_eq!(
        clipboard_frame(&mut app, &ctx, vec![paste_release()], true),
        1
    );
    assert_eq!(app.pending.len(), 2, "a later image-only paste still works");
}

#[test]
fn plain_text_paste_does_not_read_attachments() {
    for modifiers in [
        egui::Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..egui::Modifiers::NONE
        },
        egui::Modifiers {
            mac_cmd: true,
            command: true,
            shift: true,
            ..egui::Modifiers::NONE
        },
        egui::Modifiers {
            mac_cmd: true,
            command: true,
            shift: true,
            alt: true,
            ..egui::Modifiers::NONE
        },
    ] {
        let (mut app, ctx) = clipboard_app();
        assert_eq!(
            clipboard_frame(
                &mut app,
                &ctx,
                vec![
                    egui::Event::ModifiersChanged(modifiers),
                    egui::Event::Paste("plain ✓".into()),
                ],
                true
            ),
            0
        );
        assert_eq!(app.composer, "captionplain ✓");
        assert!(app.pending.is_empty());
        let mut release = paste_release();
        if let egui::Event::Key { modifiers, .. } = &mut release {
            *modifiers = egui::Modifiers::NONE;
        }
        assert_eq!(
            clipboard_frame(
                &mut app,
                &ctx,
                vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                    release,
                ],
                true
            ),
            0
        );
        assert!(app.pending.is_empty());
        assert_eq!(
            clipboard_frame(
                &mut app,
                &ctx,
                vec![egui::Event::Paste("image URL".into()),],
                true
            ),
            1
        );
        assert_eq!(
            app.pending.len(),
            1,
            "a subsequent ordinary paste still stages images"
        );
    }
}

#[test]
fn plain_text_paste_without_text_does_not_attach_on_release() {
    let (mut app, ctx) = clipboard_app();
    let modifiers = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    assert_eq!(
        clipboard_frame(
            &mut app,
            &ctx,
            vec![egui::Event::ModifiersChanged(modifiers),],
            true
        ),
        0
    );
    let mut release = paste_release();
    if let egui::Event::Key { modifiers, .. } = &mut release {
        *modifiers = egui::Modifiers::NONE;
    }
    assert_eq!(
        clipboard_frame(
            &mut app,
            &ctx,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                release,
            ],
            true
        ),
        0
    );
    assert_eq!(app.composer, "caption");
    assert!(app.pending.is_empty());
}

#[test]
fn a_menu_paste_does_not_suppress_a_later_image_only_shortcut() {
    let (mut app, ctx) = clipboard_app();
    let mut output = ctx.run_ui(
        egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                egui::Event::Paste("fixture URL".into()),
            ],
            ..Default::default()
        },
        |ui| {
            app.take_clipboard_paste(ui.ctx(), || {
                Some(ClipboardPaste::Image {
                    width: 2,
                    height: 2,
                    rgba: vec![200; 16],
                })
            });
            app.apply_actions(ui.ctx());
        },
    );
    output.textures_delta.clear();
    assert_eq!(app.pending.len(), 1);
    clipboard_frame(&mut app, &ctx, vec![paste_release()], true);
    assert_eq!(app.pending.len(), 2);
}

/// Omarchy's Super+V sends Ctrl+V with Hyprland's `send_key_state`, V down
/// and V up 50 ms apart. Control goes up in between and comes back for the
/// release, which must not paste the same file again.
#[test]
fn a_synthetic_paste_that_presses_control_twice_stages_once() {
    let (mut app, ctx) = clipboard_app();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("clip.mp4");
    std::fs::write(&path, b"fixture").unwrap();
    let file = Some(vec![path]);
    let up = || egui::Event::ModifiersChanged(egui::Modifiers::NONE);
    let down = || egui::Event::ModifiersChanged(egui::Modifiers::COMMAND);
    clipboard_frame_with_files(
        &mut app,
        &ctx,
        vec![down(), egui::Event::Paste("file:///clip.mp4".into()), up()],
        file.clone(),
        false,
    );
    clipboard_frame_with_files(
        &mut app,
        &ctx,
        vec![down(), paste_release(), up()],
        file.clone(),
        false,
    );
    assert_eq!(app.pending.len(), 1);
    assert_eq!(app.composer, "caption");
}

/// A keyboard paste remains owned until V-up even if Control went up first.
#[test]
fn a_paste_after_modifier_up_is_not_repeated_on_v_up() {
    let (mut app, ctx) = clipboard_app();
    assert_eq!(clipboard_frame(&mut app, &ctx, vec![], true), 0);
    assert_eq!(
        clipboard_frame(
            &mut app,
            &ctx,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                egui::Event::Paste("fixture image URL".into()),
            ],
            true,
        ),
        1,
    );
    let mut release = paste_release();
    if let egui::Event::Key { modifiers, .. } = &mut release {
        *modifiers = egui::Modifiers::NONE;
    }
    assert_eq!(
        clipboard_frame(
            &mut app,
            &ctx,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                release
            ],
            true,
        ),
        0,
    );
    assert_eq!(app.pending.len(), 1);
}

/// Replayed drop input must stage once across discarded layout passes.
#[test]
fn a_layout_retry_does_not_stage_the_same_dropped_file_twice() {
    #[derive(Debug)]
    struct FixtureDrop(PathBuf);
    impl egui::DroppedFile for FixtureDrop {
        /// Supplies a synthetic path without consulting the user's files.
        fn path(&self) -> &std::path::Path {
            &self.0
        }
        /// Drop staging needs only the path, so fixture bytes are empty.
        fn bytes(&self) -> Result<Vec<u8>, String> {
            Ok(Vec::new())
        }
    }
    let (mut app, ctx) = clipboard_app();
    let mut passes = 0;
    let mut output = ctx.run_ui(
        egui::RawInput {
            dropped_files: vec![std::sync::Arc::new(FixtureDrop("fixture.png".into()))],
            ..Default::default()
        },
        |ui| {
            passes += 1;
            app.take_drops_and_pastes(ui.ctx());
            if passes == 1 {
                ui.ctx().request_discard("fixture drop relayout");
            }
        },
    );
    output.textures_delta.clear();
    assert_eq!(passes, 2);
    assert_eq!(app.pending.len(), 1);
}

#[test]
fn image_paste_handles_press_and_release_in_one_frame() {
    let (mut app, ctx) = clipboard_app();
    clipboard_frame(
        &mut app,
        &ctx,
        vec![
            egui::Event::Paste("<img src='fixture'>".into()),
            paste_release(),
        ],
        true,
    );
    assert_eq!(app.pending.len(), 1);
    assert_eq!(app.composer, "caption");
    clipboard_frame(&mut app, &ctx, vec![paste_release()], true);
    assert_eq!(app.pending.len(), 2);
}

#[test]
fn screenshot_paste_survives_releasing_control_before_v() {
    let (mut app, ctx) = clipboard_app();
    let mut release = paste_release();
    if let egui::Event::Key { modifiers, .. } = &mut release {
        *modifiers = egui::Modifiers::NONE;
    }
    assert_eq!(clipboard_frame(&mut app, &ctx, vec![], true), 0);
    assert_eq!(
        clipboard_frame(
            &mut app,
            &ctx,
            vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)],
            true
        ),
        0
    );
    clipboard_frame(
        &mut app,
        &ctx,
        vec![
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            release.clone(),
        ],
        true,
    );
    assert_eq!(app.pending.len(), 1);
    clipboard_frame(&mut app, &ctx, vec![release], true);
    assert_eq!(app.pending.len(), 2, "each shortcut stages one image");
}

/// Runs clipboard frames at the given input times, returning how often
/// the clipboard was read.
fn timed_clipboard_frames(
    app: &mut App,
    ctx: &egui::Context,
    frames: Vec<(f64, Vec<egui::Event>)>,
) -> usize {
    let mut reads = 0;
    for (time, events) in frames {
        let mut output = ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                app.take_clipboard_paste(ui.ctx(), || {
                    reads += 1;
                    Some(ClipboardPaste::Image {
                        width: 2,
                        height: 2,
                        rgba: vec![200; 16],
                    })
                });
            },
        );
        output.textures_delta.clear();
    }
    reads
}

fn bare_v_release() -> egui::Event {
    let mut release = paste_release();
    if let egui::Event::Key { modifiers, .. } = &mut release {
        *modifiers = egui::Modifiers::NONE;
    }
    release
}

/// A quick tap whose events land in one frame (#494): by the V release,
/// neither the event nor the frame says Ctrl any more.
#[test]
fn a_quick_tap_releasing_control_first_pastes_within_one_frame() {
    let (mut app, ctx) = clipboard_app();
    let up = egui::Event::ModifiersChanged(egui::Modifiers::NONE);
    let down = egui::Event::ModifiersChanged(egui::Modifiers::COMMAND);
    let reads = timed_clipboard_frames(
        &mut app,
        &ctx,
        vec![
            (10.0, vec![up.clone()]),
            (20.0, vec![down, up, bare_v_release()]),
        ],
    );
    assert_eq!(reads, 1);
    assert_eq!(app.pending.len(), 1);
}

/// A V release without a press of its own long after Ctrl went up (an
/// input method that kept the press, say) is not the shortcut.
#[test]
fn a_v_release_long_after_control_is_not_a_paste() {
    let (mut app, ctx) = clipboard_app();
    let reads = timed_clipboard_frames(
        &mut app,
        &ctx,
        vec![
            (
                10.0,
                vec![egui::Event::ModifiersChanged(egui::Modifiers::COMMAND)],
            ),
            (
                10.1,
                vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)],
            ),
            (10.2 + PASTE_RELEASE_GRACE, vec![bare_v_release()]),
        ],
    );
    assert_eq!(reads, 0);
    assert!(app.pending.is_empty());
}

#[test]
fn a_bare_v_release_after_refocusing_never_reads_the_clipboard() {
    let (mut app, ctx) = clipboard_app();
    let mut reads = 0;
    let mut release = paste_release();
    if let egui::Event::Key { modifiers, .. } = &mut release {
        *modifiers = egui::Modifiers::NONE;
    }
    for (focused, events) in [
        (
            true,
            vec![egui::Event::ModifiersChanged(egui::Modifiers::COMMAND)],
        ),
        (false, vec![]),
        (true, vec![release]),
    ] {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused,
                events,
                ..Default::default()
            },
            |ui| {
                app.take_clipboard_paste(ui.ctx(), || {
                    reads += 1;
                    Some(ClipboardPaste::Image {
                        width: 2,
                        height: 2,
                        rgba: vec![200; 16],
                    })
                });
            },
        );
        output.textures_delta.clear();
    }
    assert_eq!(reads, 0);
    assert!(app.pending.is_empty());
}

#[test]
fn typing_v_does_not_paste_a_screenshot_on_release() {
    let (mut app, ctx) = clipboard_app();
    let mut press = paste_release();
    if let egui::Event::Key {
        pressed, modifiers, ..
    } = &mut press
    {
        *pressed = true;
        *modifiers = egui::Modifiers::NONE;
    }
    let mut release = paste_release();
    if let egui::Event::Key { modifiers, .. } = &mut release {
        *modifiers = egui::Modifiers::NONE;
    }
    assert_eq!(clipboard_frame(&mut app, &ctx, vec![press], true), 0);
    assert_eq!(clipboard_frame(&mut app, &ctx, vec![release], true), 0);
    assert!(app.pending.is_empty());
}

/// Adding Control before an ordinary V release never reads images or copied files.
#[test]
fn typing_v_then_control_before_release_never_stages_attachments() {
    for same_frame in [true, false] {
        for files in [None, Some(vec![PathBuf::from("unrelated-fixture.png")])] {
            let (mut app, ctx) = clipboard_app();
            let mut press = paste_release();
            if let egui::Event::Key {
                pressed, modifiers, ..
            } = &mut press
            {
                *pressed = true;
                *modifiers = egui::Modifiers::NONE;
            }
            let events = if same_frame {
                vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                    press,
                    egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
                    paste_release(),
                ]
            } else {
                assert_eq!(
                    clipboard_frame_with_files(
                        &mut app,
                        &ctx,
                        vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE), press],
                        files.clone(),
                        true
                    ),
                    (0, 0)
                );
                vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
                    paste_release(),
                ]
            };
            assert_eq!(
                clipboard_frame_with_files(&mut app, &ctx, events, files, true),
                (0, 0)
            );
            assert!(app.pending.is_empty());
        }
    }
}

#[test]
fn screenshot_paste_takes_focus_back_from_a_message() {
    let (mut app, ctx) = clipboard_app();
    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("fixture-message")));
    clipboard_frame(&mut app, &ctx, vec![paste_release()], true);
    assert_eq!(app.pending.len(), 1);
    assert!(ctx.memory(|memory| memory.has_focus(egui::Id::new("composer-text"))));
}

#[test]
fn a_layout_retry_does_not_stage_the_same_screenshot_twice() {
    let (mut app, ctx) = clipboard_app();
    let mut passes = 0;
    let mut reads = 0;
    let mut output = ctx.run_ui(
        egui::RawInput {
            events: vec![paste_release()],
            ..Default::default()
        },
        |ui| {
            passes += 1;
            app.take_clipboard_paste(ui.ctx(), || {
                reads += 1;
                Some(ClipboardPaste::Image {
                    width: 2,
                    height: 2,
                    rgba: vec![200; 16],
                })
            });
            app.apply_actions(ui.ctx());
            if passes == 1 {
                ui.ctx().request_discard("fixture relayout");
            }
        },
    );
    output.textures_delta.clear();
    assert_eq!(passes, 2);
    assert_eq!(reads, 1);
    assert_eq!(app.pending.len(), 1);
}

#[test]
fn text_paste_is_preserved_when_the_clipboard_has_no_image() {
    let (mut app, ctx) = clipboard_app();
    clipboard_frame(
        &mut app,
        &ctx,
        vec![egui::Event::Paste("plain text".into())],
        false,
    );
    assert!(app.composer.contains("plain text"));
    assert!(app.pending.is_empty());
    assert_eq!(
        clipboard_frame(&mut app, &ctx, vec![paste_release()], true),
        0,
        "a clipboard change before release must not stage an unrelated image"
    );
    assert!(app.pending.is_empty());
}

#[test]
fn a_copied_file_stages_the_file_and_not_its_icon() {
    let directory = tempfile::tempdir().unwrap();
    let pdf = directory.path().join("fixture.pdf");
    let zip = directory.path().join("fixture archive.zip");
    std::fs::write(&pdf, b"%PDF-fixture").unwrap();
    std::fs::write(&zip, b"PK-fixture").unwrap();
    let (mut app, ctx) = clipboard_app();
    // Finder offers the path, the file name as text, and an icon picture.
    let (reads, image_reads) = clipboard_frame_with_files(
        &mut app,
        &ctx,
        vec![egui::Event::Paste("fixture.pdf".into()), paste_release()],
        Some(vec![pdf.clone(), zip.clone()]),
        true,
    );
    assert_eq!(reads, 1);
    assert_eq!(image_reads, 0, "the icon picture is never read");
    assert!(matches!(
        app.pending.as_slice(),
        [
            Staged { item: Pending::File(first), .. },
            Staged { item: Pending::File(second), .. }
        ] if *first == pdf && *second == zip
    ));
    assert_eq!(app.composer, "caption", "the file name is not pasted");
}

#[test]
fn a_uri_list_line_ending_does_not_hide_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("fixture.zip");
    std::fs::write(&file, b"PK-fixture").unwrap();
    let mut listed = file.clone().into_os_string();
    listed.push("\r");
    let contents = clipboard_contents(
        || Ok(vec![PathBuf::from(listed)]),
        || Err("no fixture picture".to_owned()),
    );
    assert!(matches!(contents, Ok(ClipboardPaste::Files(paths)) if paths == [file]));
}

/// A file copied in Explorer and pasted with a quick Ctrl+V right after
/// switching back (#404): egui-winit swallows the V press while it looks
/// for text that is not there, so only the V release arrives, after Ctrl
/// already went up, and a chat row clicked to get here may still hold the
/// focus. Explorer offers the file's icon too, and the file must win.
#[test]
fn a_file_copied_in_explorer_pastes_on_a_quick_tap_after_switching_back() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("fixture report.pdf");
    std::fs::write(&file, b"%PDF-fixture").unwrap();
    let (mut app, ctx) = clipboard_app();
    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("fixture-chat-row")));
    let up = egui::Event::ModifiersChanged(egui::Modifiers::NONE);
    let down = egui::Event::ModifiersChanged(egui::Modifiers::COMMAND);
    let mut reads = 0;
    for (time, events) in [
        (10.0, vec![egui::Event::WindowFocused(true), up.clone()]),
        (10.5, vec![down]),
        (10.6, vec![up, bare_v_release()]),
    ] {
        let mut output = ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                app.take_clipboard_paste(ui.ctx(), || {
                    reads += 1;
                    clipboard_contents(|| Ok(vec![file.clone()]), || Ok((2, 2, vec![200; 16]))).ok()
                });
                app.apply_actions(ui.ctx());
            },
        );
        output.textures_delta.clear();
    }
    assert_eq!(reads, 1);
    assert_eq!(app.pending.len(), 1);
    assert!(matches!(&app.pending[0].item, Pending::File(path) if *path == file));
}

/// A paste that finds nothing says why for the log, naming no file.
#[test]
fn an_empty_paste_explains_itself_without_naming_files() {
    let missing = PathBuf::from("/fixture/secret-name.pdf");
    let why = clipboard_contents(
        || Ok(vec![missing.clone()]),
        || Err("no picture here".to_owned()),
    )
    .unwrap_err();
    assert!(why.contains("1 copied files, none found on disk"), "{why}");
    assert!(why.contains("no picture here"), "{why}");
    assert!(!why.contains("secret-name"), "{why}");
    let why = clipboard_contents(
        || Err("format unavailable".to_owned()),
        || Err("empty".to_owned()),
    )
    .unwrap_err();
    assert_eq!(
        why,
        "no copied files (format unavailable), no picture (empty)"
    );
}

#[test]
fn a_missing_copied_file_falls_back_to_the_picture() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, ctx) = clipboard_app();
    let (_, image_reads) = clipboard_frame_with_files(
        &mut app,
        &ctx,
        vec![paste_release()],
        Some(vec![directory.path().join("gone.pdf")]),
        true,
    );
    assert_eq!(image_reads, 1);
    assert!(matches!(
        app.pending.as_slice(),
        [Staged {
            item: Pending::Picture { .. },
            ..
        }]
    ));
}

#[test]
fn clipboard_fallback_leaves_overlay_and_recording_focus_alone() {
    for state in ["reaction", "popup", "recording"] {
        let (mut app, ctx) = clipboard_app();
        let control = egui::Id::new("fixture-active-control");
        match state {
            "reaction" => app.reaction_target = Some(("fixture".into(), "fixture-message".into())),
            "popup" => egui::Popup::open_id(&ctx, egui::Id::new("fixture-menu")),
            "recording" => app.recording = Some(crate::audio::Recorder::rehearsal()),
            _ => unreachable!(),
        }
        let mut reads = 0;
        let _ = ctx.run_ui(
            egui::RawInput {
                events: vec![paste_release()],
                ..Default::default()
            },
            |ui| {
                let response = ui.interact(
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(50.0, 20.0)),
                    control,
                    egui::Sense::click(),
                );
                response.request_focus();
                app.take_clipboard_paste(ui.ctx(), || {
                    reads += 1;
                    Some(ClipboardPaste::Image {
                        width: 2,
                        height: 2,
                        rgba: vec![200; 16],
                    })
                });
                assert!(ui.memory(|memory| memory.has_focus(control)), "{state}");
            },
        );
        assert_eq!(reads, 0, "{state}");
        assert!(app.pending.is_empty(), "{state}");
    }
}

#[test]
fn image_paste_only_reads_the_clipboard_for_a_writable_composer() {
    for state in ["search", "dialog", "settings", "read-only", "closed"] {
        let (mut app, ctx) = clipboard_app();
        match state {
            "search" => ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("search"))),
            "dialog" => app.dialog = Some(Dialog::NewContact),
            "settings" => app.page = Page::Settings,
            "read-only" => app.chats[0].read_only = true,
            "closed" => app.open_chat = None,
            _ => unreachable!(),
        }
        let reads = clipboard_frame(
            &mut app,
            &ctx,
            vec![egui::Event::Paste("fixture".into())],
            true,
        );
        assert_eq!(reads, 0, "{state}");
        assert!(app.pending.is_empty(), "{state}");
        assert!(
            ctx.input(|input| input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Paste(_)))),
            "{state}"
        );
    }
}

#[test]
fn interactive_send_events_release_only_the_matching_message() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, events) = App::headless(AppDirs::under(directory.path()), Settings::default());
    let ctx = egui::Context::default();
    for id in ["first", "second"] {
        events
            .send(Event::InteractiveReplyState {
                chat: "chat".into(),
                message: id.into(),
                pending: true,
            })
            .unwrap();
    }
    app.background_frame(&ctx);
    assert_eq!(app.interactive_sending.len(), 2);
    events
        .send(Event::InteractiveReplyState {
            chat: "chat".into(),
            message: "first".into(),
            pending: false,
        })
        .unwrap();
    app.background_frame(&ctx);
    assert!(
        !app.interactive_sending
            .contains(&("chat".into(), "first".into()))
    );
    assert!(
        app.interactive_sending
            .contains(&("chat".into(), "second".into()))
    );
    events.send(Event::Link(LinkStatus::LoggedOut)).unwrap();
    app.background_frame(&ctx);
    assert!(app.interactive_sending.is_empty());
}

#[test]
fn archived_chats_do_not_qualify_for_notifications_until_unarchived() {
    let now = crate::util::now();
    for (id, kind) in [
        ("1@s.whatsapp.net", ChatKind::Direct),
        ("2@g.us", ChatKind::Group),
    ] {
        let mut chat = Chat::new(id.into(), "Fixture".into());
        assert_eq!(chat.kind, kind, "fixture id picks the chat kind");
        chat.unread = 1;

        chat.archived = true;
        assert!(!notification_eligible(&chat, now, now), "{id} archived");

        chat.archived = false;
        assert!(notification_eligible(&chat, now, now), "{id} unarchived");
    }
}

/// A chat whose album holds `count` pictures.
fn app_with_album(count: usize) -> App {
    let mut app = app();
    let chat = "1@s.whatsapp.net".to_owned();
    app.chats.push(Chat::new(chat.clone(), "Ada".into()));
    app.viewer_media = (0..count)
        .map(|index| crate::model::MediaItem {
            card: None,
            id: format!("m{index}"),
            timestamp: index as i64,
            video: false,
            path: Some(PathBuf::from(format!("/fixture/{index}.png"))),
            thumbnail: None,
        })
        .collect();
    app.viewer_media_chat = Some(chat);
    app
}

/// Opens the viewer on one item of that album.
fn open_viewer(app: &mut App, index: usize) {
    app.image_preview = Some(PreviewState::new(
        Some(PathBuf::from(format!("/fixture/{index}.png"))),
        "1@s.whatsapp.net".into(),
        format!("m{index}"),
    ));
}

/// The viewer lets go of each full-size picture once it moves on or
/// closes, and keeps the one on screen.
#[test]
fn the_viewer_releases_the_pictures_it_leaves() {
    let ctx = egui::Context::default();
    let mut app = app_with_album(3);
    let uri =
        |index: usize| crate::util::image_uri(&PathBuf::from(format!("/fixture/{index}.png")));
    open_viewer(&mut app, 0);
    app.release_viewer_picture();
    assert!(app.stale_images.is_empty(), "the picture on screen stays");

    app.apply(Action::ViewerStep(1), &ctx);
    app.release_viewer_picture();
    assert_eq!(
        app.stale_images,
        [uri(0)],
        "stepping on lets go of the last one"
    );
    app.stale_images.clear();

    app.apply(Action::CloseImagePreview, &ctx);
    app.release_viewer_picture();
    assert_eq!(
        app.stale_images,
        [uri(1)],
        "closing lets go of the one shown"
    );
    app.stale_images.clear();
    app.release_viewer_picture();
    assert!(app.stale_images.is_empty(), "once");
}

#[test]
fn stepping_the_viewer_walks_the_album_and_stops_at_its_ends() {
    let mut app = app_with_album(3);
    let ctx = egui::Context::default();
    open_viewer(&mut app, 0);
    app.apply(Action::ViewerStep(-1), &ctx);
    assert_eq!(
        app.image_preview.as_ref().unwrap().message(),
        "m0",
        "nothing comes before the first"
    );
    app.apply(Action::ZoomImageIn, &ctx);
    app.apply(Action::ViewerStep(1), &ctx);
    let preview = app.image_preview.as_ref().unwrap();
    assert_eq!(preview.message(), "m1");
    assert!(preview.is_fit(), "the next picture starts fitted");
    app.apply(Action::ViewerStep(1), &ctx);
    assert_eq!(app.image_preview.as_ref().unwrap().message(), "m2");
    app.apply(Action::ViewerStep(1), &ctx);
    assert_eq!(
        app.image_preview.as_ref().unwrap().message(),
        "m2",
        "nothing comes after the last"
    );
    app.apply(Action::ViewerStep(-1), &ctx);
    assert_eq!(app.image_preview.as_ref().unwrap().message(), "m1");
}

/// An album item whose attachment is not here yet keeps that state. It is
/// not shown as the picture that happens to be on screen: that would be
/// another file under this item's name.
#[test]
fn an_item_without_a_file_is_not_shown_as_another_one() {
    let mut app = app_with_album(3);
    let ctx = egui::Context::default();
    app.viewer_media[2].path = None;
    open_viewer(&mut app, 0);
    app.apply(
        Action::ViewImage {
            card: None,
            message: "m2".into(),
        },
        &ctx,
    );
    let preview = app.image_preview.as_ref().unwrap();
    assert_eq!(preview.message(), "m2", "the viewer moved to the item");
    assert_eq!(preview.path(), None, "the previous picture is not reused");
    // Stepping onto it says the same.
    app.apply(Action::ViewerStep(-1), &ctx);
    assert_eq!(app.image_preview.as_ref().unwrap().message(), "m1");
    app.apply(Action::ViewerStep(1), &ctx);
    let preview = app.image_preview.as_ref().unwrap();
    assert_eq!(preview.message(), "m2");
    assert_eq!(preview.path(), None, "and stepping does not either");
}

/// An album item with no file is shown for what it is, and the viewer is
/// waiting on the download it offered. When the file lands, the viewer has
/// to be given it too, or it keeps offering the download it just did.
#[test]
fn a_download_gives_the_viewer_the_file_it_was_waiting_for() {
    let mut app = app_with_album(3);
    let ctx = egui::Context::default();
    app.viewer_media[2].path = None;
    open_viewer(&mut app, 0);
    app.apply(
        Action::ViewImage {
            card: None,
            message: "m2".into(),
        },
        &ctx,
    );
    assert_eq!(app.image_preview.as_ref().unwrap().path(), None);

    let (backend, events) = Backend::detached();
    app.backend = backend;
    events
        .send(Event::Media {
            card: None,
            chat: "1@s.whatsapp.net".into(),
            message: "m2".into(),
            result: Ok(PathBuf::from("/fixture/2.png")),
        })
        .unwrap();
    app.handle_events();

    let preview = app.image_preview.as_ref().unwrap();
    assert_eq!(preview.message(), "m2");
    assert_eq!(
        preview.path(),
        Some(std::path::Path::new("/fixture/2.png")),
        "the viewer takes the file that just arrived"
    );
    assert_eq!(
        app.viewer_media[2].path.as_deref(),
        Some(std::path::Path::new("/fixture/2.png")),
        "and so does the album"
    );
}

/// The album is centred on the message the viewer opened on, so a photo
/// older than the newest page still has neighbours to step through.
#[test]
fn opening_a_photo_asks_for_the_album_around_it() {
    let ctx = egui::Context::default();
    let mut app = app_with_album(3);
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let file = tempfile::NamedTempFile::with_suffix(".png").unwrap();
    std::fs::write(file.path(), b"not a real image").unwrap();

    app.apply(
        Action::PreviewImage {
            card: None,
            path: file.path().to_owned(),
            chat: "1@s.whatsapp.net".into(),
            message: "m1".into(),
        },
        &ctx,
    );

    assert!(
        matches!(
            commands.try_recv(),
            Ok(Command::LoadChatMedia { ref around, .. }) if around.as_deref() == Some("m1")
        ),
        "the album is asked for around the opened message"
    );
}

/// The viewer tracks its own download: progress while it runs, and the
/// worker's own message when it fails, instead of a button that looks dead.
#[test]
fn a_download_from_the_viewer_shows_progress_and_a_failure() {
    let ctx = egui::Context::default();
    let mut app = app_with_album(3);
    app.viewer_media[2].path = None;
    open_viewer(&mut app, 0);
    let (backend, events) = Backend::detached();
    app.backend = backend;

    app.apply(
        Action::Download {
            manual: true,
            card: None,
            chat: "1@s.whatsapp.net".into(),
            message: "m2".into(),
        },
        &ctx,
    );
    assert_eq!(
        app.viewer_media_state.get("m2"),
        Some(&MediaState::Downloading),
        "the viewer shows the download it started"
    );

    events
        .send(Event::Media {
            card: None,
            chat: "1@s.whatsapp.net".into(),
            message: "m2".into(),
            result: Err("403 Forbidden".into()),
        })
        .unwrap();
    app.handle_events();
    assert_eq!(
        app.viewer_media_state.get("m2"),
        Some(&MediaState::Failed(
            "No longer available on WhatsApp's servers".into()
        )),
        "and why it failed"
    );

    events
        .send(Event::Media {
            card: None,
            chat: "1@s.whatsapp.net".into(),
            message: "m2".into(),
            result: Ok(PathBuf::from("/fixture/2.png")),
        })
        .unwrap();
    app.handle_events();
    assert_eq!(
        app.viewer_media_state.get("m2"),
        None,
        "the file landing ends the progress"
    );
}

/// The album on screen follows the chat: a message deleted while the viewer
/// is open leaves the strip, and the page is asked for again so a photo
/// that arrives does not wait for the next open.
#[test]
fn the_album_follows_a_chat_while_the_viewer_is_open() {
    let ctx = egui::Context::default();
    let mut app = app_with_album(3);
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    open_viewer(&mut app, 1);
    app.viewer_media_state
        .insert("m1".into(), MediaState::Downloading);

    events
        .send(Event::MessageDeleted {
            chat: "1@s.whatsapp.net".into(),
            id: "m1".into(),
        })
        .unwrap();
    app.handle_events();
    let ids: Vec<&str> = app
        .viewer_media
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(ids, ["m0", "m2"], "the deleted message left the album");
    assert_eq!(
        app.viewer_media_state.get("m1"),
        None,
        "and its download state"
    );
    assert!(
        matches!(
            commands.try_recv(),
            Ok(Command::LoadChatMedia { ref around, .. }) if around.as_deref() == Some("m1")
        ),
        "the page is asked for again, anchored on what is on screen"
    );

    // A message arriving in the same chat asks for it again too.
    events
        .send(Event::Messages {
            chat: "1@s.whatsapp.net".into(),
            messages: Vec::new(),
            older: false,
            complete: true,
        })
        .unwrap();
    app.handle_events();
    assert!(
        matches!(commands.try_recv(), Ok(Command::LoadChatMedia { .. })),
        "a message that arrives refreshes the album"
    );

    // And a chat the viewer is not showing is left alone.
    let ctx = ctx;
    app.apply(Action::CloseImagePreview, &ctx);
    events
        .send(Event::Messages {
            chat: "1@s.whatsapp.net".into(),
            messages: Vec::new(),
            older: false,
            complete: true,
        })
        .unwrap();
    app.handle_events();
    assert!(
        commands.try_recv().is_err(),
        "no album is asked for once the viewer is closed"
    );
}

#[test]
fn stepping_does_nothing_without_an_album() {
    let mut app = app();
    app.chats
        .push(Chat::new("1@s.whatsapp.net".into(), "Ada".into()));
    let ctx = egui::Context::default();
    open_viewer(&mut app, 0);
    app.apply(Action::ViewerStep(1), &ctx);
    assert_eq!(
        app.image_preview.as_ref().unwrap().message(),
        "m0",
        "a picture opened on its own has nowhere to step"
    );
}

#[test]
fn a_thumbnail_click_shows_that_item() {
    let mut app = app_with_album(3);
    let ctx = egui::Context::default();
    open_viewer(&mut app, 0);
    app.apply(
        Action::ViewImage {
            card: None,
            message: "m2".into(),
        },
        &ctx,
    );
    let preview = app.image_preview.as_ref().unwrap();
    assert_eq!(preview.message(), "m2");
    assert_eq!(preview.path(), Some(std::path::Path::new("/fixture/2.png")));
    assert!(preview.is_fit(), "the picture opens fitted");
    // An id the album does not hold leaves the viewer where it was.
    app.apply(
        Action::ViewImage {
            card: None,
            message: "nope".into(),
        },
        &ctx,
    );
    assert_eq!(app.image_preview.as_ref().unwrap().message(), "m2");
}

#[test]
fn closing_the_viewer_forgets_the_album() {
    let mut app = app_with_album(3);
    let ctx = egui::Context::default();
    open_viewer(&mut app, 0);
    app.apply(Action::CloseImagePreview, &ctx);
    assert!(app.image_preview.is_none());
    assert!(app.viewer_media.is_empty());
    assert!(app.viewer_media_chat.is_none());
}

#[test]
fn an_album_answer_for_another_chat_is_dropped() {
    let root = std::env::temp_dir().join(format!("zapfast-album-{}", std::process::id()));
    let (mut app, events) = App::headless(AppDirs::under(&root), Settings::default());
    app.viewer_media_chat = Some("1@s.whatsapp.net".into());
    // An album for a chat the viewer has already left arrives too late.
    events
        .send(Event::ChatMedia {
            chat: "2@s.whatsapp.net".into(),
            around: None,
            items: Vec::new(),
        })
        .unwrap();
    app.handle_events();
    assert!(app.viewer_media_chat.as_deref() == Some("1@s.whatsapp.net"));
    // Its own album lands.
    events
        .send(Event::ChatMedia {
            chat: "1@s.whatsapp.net".into(),
            around: None,
            items: Vec::new(),
        })
        .unwrap();
    app.handle_events();
    assert!(app.viewer_media.is_empty());
}

/// The viewer belongs to the window. Another linked account may use the
/// same chat and message ids, and nothing it sends while it is not on
/// screen reaches the viewer: not its album, not a download, not a
/// deletion, and it asks for no album either.
#[test]
fn a_hidden_accounts_album_never_reaches_the_viewer() {
    let directory = tempfile::tempdir().unwrap();
    let dirs = AppDirs::under(directory.path());
    let (mut app, _) = App::headless(dirs.clone(), Settings::default());
    let (visible, mut visible_commands) = Backend::recording();
    app.backend = visible;
    let mut second = Account::detached(
        &dirs,
        AccountId::parse("2").unwrap(),
        crate::settings::AccountSettings::default(),
    )
    .unwrap()
    .0;
    let (hidden, mut hidden_commands, hidden_events) = Backend::recording_with_events();
    second.backend = hidden;
    second.link = LinkStatus::Connected;
    app.accounts.push(second);
    app.active = 0;

    let chat = "1@s.whatsapp.net";
    let item = |id: &str| crate::model::MediaItem {
        card: None,
        id: id.into(),
        timestamp: 0,
        video: false,
        path: Some(PathBuf::from(format!("/fixture/{id}.png"))),
        thumbnail: None,
    };
    app.viewer_media = vec![item("m0"), item("m1")];
    app.viewer_media_chat = Some(chat.into());
    app.image_preview = Some(PreviewState::new(
        Some(PathBuf::from("/fixture/m0.png")),
        chat.into(),
        "m0".into(),
    ));
    for event in [
        Event::ChatMedia {
            chat: chat.into(),
            around: None,
            items: vec![item("other")],
        },
        Event::Media {
            card: None,
            chat: chat.into(),
            message: "m1".into(),
            result: Err("404".into()),
        },
        Event::MessageDeleted {
            chat: chat.into(),
            id: "m1".into(),
        },
    ] {
        hidden_events.send(event).unwrap();
    }
    app.handle_events();

    assert_eq!(app.active, 0, "the first account stays on screen");
    let ids: Vec<_> = app
        .viewer_media
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(ids, ["m0", "m1"], "the album on screen is untouched");
    assert!(
        app.viewer_media_state.is_empty(),
        "another account's failed download is not the viewer's"
    );
    assert_eq!(
        app.image_preview.as_ref().map(PreviewState::message),
        Some("m0")
    );
    assert!(
        visible_commands.try_recv().is_err() && hidden_commands.try_recv().is_err(),
        "no album is asked for on either account"
    );
}

#[test]
fn a_video_in_the_viewer_keeps_clipboard_and_control_focus() {
    let (mut app, ctx) = clipboard_app();
    app.image_preview = Some(PreviewState::new_clip(
        PathBuf::from("/cache/clip.mp4"),
        "fixture@s.whatsapp.net".into(),
        "m1".into(),
    ));
    let control = egui::Id::new("fixture-video-control");
    ctx.memory_mut(|memory| memory.request_focus(control));
    let mut reads = 0;
    let mut output = ctx.run_ui(
        egui::RawInput {
            events: vec![paste_release()],
            ..Default::default()
        },
        |ui| {
            ui.interact(
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(40.0, 40.0)),
                control,
                egui::Sense::click(),
            );
            app.take_clipboard_paste(ui.ctx(), || {
                reads += 1;
                Some(ClipboardPaste::Image {
                    width: 2,
                    height: 2,
                    rgba: vec![200; 16],
                })
            });
        },
    );
    output.textures_delta.clear();
    assert_eq!(reads, 0);
    assert!(app.pending.is_empty());
    assert!(ctx.memory(|memory| memory.has_focus(control)));
}

#[test]
fn image_preview_opens_zooms_fits_and_closes() {
    let ctx = egui::Context::default();
    let mut app = app();
    let file = tempfile::NamedTempFile::with_suffix(".png").unwrap();
    std::fs::write(file.path(), b"not a real image").unwrap();

    app.apply(
        Action::PreviewImage {
            card: None,
            path: file.path().to_owned(),
            chat: "1@s.whatsapp.net".into(),
            message: "m1".into(),
        },
        &ctx,
    );
    let preview = app.image_preview.as_ref().expect("preview opens");
    assert_eq!(preview.path(), Some(file.path()));
    assert!(preview.is_fit());

    app.apply(Action::ZoomImageIn, &ctx);
    assert_eq!(app.image_preview.as_ref().unwrap().zoom(), 1.25);
    app.apply(Action::FitImage, &ctx);
    assert!(app.image_preview.as_ref().unwrap().is_fit());

    app.image_preview.as_mut().unwrap().zoom_in();
    app.apply(Action::CloseImagePreview, &ctx);
    assert!(app.image_preview.is_none());
    assert!(app.dialog.is_none());
}

#[test]
fn the_album_holds_photos_clips_and_card_pictures_in_chat_order() {
    let ctx = egui::Context::default();
    let mut app = app();
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<_> = [
        "first.png",
        "middle.jpg",
        "last.webp",
        "sticker.png",
        "other.png",
    ]
    .iter()
    .map(|name| dir.path().join(name))
    .collect();
    for path in &paths {
        std::fs::write(path, b"fixture").unwrap();
    }
    let media = |path: Option<PathBuf>| Media {
        album: None,
        mime: "image/png".into(),
        size: 7,
        width: None,
        height: None,
        path,
        state: MediaState::Idle,
    };
    let mut rows = Vec::new();
    for (index, path) in paths[..3].iter().enumerate() {
        if index == 2 {
            rows.push(message("chat", "text-between-photos", 3));
        }
        let mut row = message("chat", &format!("photo-{index}"), index as i64 * 2);
        row.content = Content::Image {
            motion: None,
            caption: None,
            media: media(Some(path.clone())),
        };
        rows.push(row);
    }
    let mut sticker = message("chat", "sticker", 6);
    sticker.content = Content::Sticker {
        media: media(Some(paths[3].clone())),
        animated: false,
        audio: None,
    };
    rows.push(sticker);
    let mut pending = message("chat", "pending", 7);
    pending.content = Content::Image {
        motion: None,
        caption: None,
        media: media(None),
    };
    rows.push(pending);
    let mut video = message("chat", "video", 8);
    video.content = Content::Video {
        caption: None,
        media: media(Some(paths[3].clone())),
        seconds: Some(1),
        gif: false,
        note: false,
    };
    rows.push(video);
    let mut card = message("chat", "card", 9);
    card.content = Content::Interactive {
        text: String::new(),
        card: Some(Box::new(crate::model::InteractiveCard {
            carousel: vec![crate::model::InteractiveCard {
                image: Some(media(Some(paths[0].clone()))),
                ..Default::default()
            }],
            ..Default::default()
        })),
    };
    rows.push(card);
    app.conversations.insert(
        "chat".into(),
        Conversation {
            messages: rows,
            ..Default::default()
        },
    );
    let mut other = message("other", "photo", 0);
    other.content = Content::Image {
        motion: None,
        caption: None,
        media: media(Some(paths[4].clone())),
    };
    app.conversations.insert(
        "other".into(),
        Conversation {
            messages: vec![other],
            ..Default::default()
        },
    );
    app.open_chat = Some("chat".into());
    app.chats.push(Chat::new("chat".into(), "Fixture".into()));
    // The album the archive would list for this chat, from the same rows.
    app.viewer_media = app.conversations["chat"]
        .messages
        .iter()
        .flat_map(crate::model::MediaItem::of_message)
        .collect();
    app.viewer_media_chat = Some("chat".into());
    let items: Vec<_> = app
        .viewer_media
        .iter()
        .map(|item| (item.id.as_str(), item.card))
        .collect();
    assert_eq!(
        items,
        [
            ("photo-0", None),
            ("photo-1", None),
            ("photo-2", None),
            ("pending", None),
            ("video", None),
            ("card", Some(0)),
        ],
        "photos, a clip and a card's picture, in chat order; no sticker, no text"
    );
    let album = app.viewer_media.clone();
    app.apply(
        Action::PreviewImage {
            path: paths[1].clone(),
            chat: "chat".into(),
            message: "photo-1".into(),
            card: None,
        },
        &ctx,
    );
    // As the worker's answer would bring it.
    app.viewer_media = album;
    assert_eq!(
        app.image_preview.as_ref().unwrap().path(),
        Some(paths[1].as_path())
    );
    app.apply(Action::ZoomImageIn, &ctx);
    app.apply(Action::ViewerStep(1), &ctx);
    let preview = app.image_preview.as_ref().unwrap();
    assert_eq!(preview.path(), Some(paths[2].as_path()));
    assert!(preview.is_fit());
    assert_eq!(preview.zoom(), 1.0);
    // The photo not downloaded yet is shown for what it is.
    app.apply(Action::ViewerStep(1), &ctx);
    let preview = app.image_preview.as_ref().unwrap();
    assert_eq!(preview.message(), "pending");
    assert_eq!(preview.path(), None);
    app.apply(Action::ViewerStep(1), &ctx);
    app.apply(Action::ViewerStep(1), &ctx);
    let preview = app.image_preview.as_ref().unwrap();
    assert_eq!((preview.message(), preview.card()), ("card", Some(0)));
    assert_eq!(preview.path(), Some(paths[0].as_path()));
    app.apply(Action::ViewerStep(1), &ctx);
    assert_eq!(
        app.image_preview.as_ref().unwrap().card(),
        Some(0),
        "the album ends there"
    );
    // A photo of another chat opens over that chat's album instead.
    app.apply(
        Action::PreviewImage {
            path: paths[4].clone(),
            chat: "other".into(),
            message: "photo".into(),
            card: None,
        },
        &ctx,
    );
    assert_eq!(
        app.image_preview.as_ref().unwrap().path(),
        Some(paths[4].as_path())
    );
}

#[test]
fn image_navigation_revokes_access_when_a_conversation_is_locked() {
    let ctx = egui::Context::default();
    let dir = tempfile::tempdir().unwrap();
    let paths = [dir.path().join("first.png"), dir.path().join("second.png")];
    for path in &paths {
        std::fs::write(path, b"fixture").unwrap();
    }
    for remote_lock in [false, true] {
        let mut app = app();
        let mut chat = Chat::new("fixture".into(), "Fixture".into());
        chat.locked = !remote_lock;
        app.chats.push(chat.clone());
        if !remote_lock {
            app.settings.set_chat_lock_code(Some("fixture-code"));
            app.enter_locked_folder();
        }
        app.open_chat = Some(chat.id.clone());
        let rows = paths
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let mut row = message(&chat.id, &format!("photo-{index}"), index as i64);
                row.content = Content::Image {
                    motion: None,
                    caption: None,
                    media: Media {
                        album: None,
                        mime: "image/png".into(),
                        size: 7,
                        width: None,
                        height: None,
                        path: Some(path.clone()),
                        state: MediaState::Idle,
                    },
                };
                row
            })
            .collect();
        app.conversations.insert(
            chat.id.clone(),
            Conversation {
                messages: rows,
                ..Default::default()
            },
        );
        app.viewer_media = app.conversations[&chat.id]
            .messages
            .iter()
            .flat_map(crate::model::MediaItem::of_message)
            .collect();
        app.viewer_media_chat = Some(chat.id.clone());
        let album = app.viewer_media.clone();
        app.apply(
            Action::PreviewImage {
                path: paths[0].clone(),
                chat: chat.id.clone(),
                message: "photo-0".into(),
                card: None,
            },
            &ctx,
        );
        app.viewer_media = album;
        app.apply(Action::ViewerStep(1), &ctx);
        assert_eq!(
            app.image_preview.as_ref().unwrap().path(),
            Some(paths[1].as_path())
        );
        app.apply(Action::ViewerStep(-1), &ctx);
        assert_eq!(
            app.image_preview.as_ref().unwrap().path(),
            Some(paths[0].as_path())
        );
        let retained_preview = app.image_preview.clone();
        if remote_lock {
            chat.locked = true;
            app.apply_backend_event(Event::ChatUpdated(Box::new(chat)), true);
        } else {
            app.apply(Action::CloseLockedFolder, &ctx);
        }
        assert!(app.image_preview.is_none());
        assert!(app.open_chat.is_none());
        // Even a retained viewer cannot step through the chat's album.
        for step in [-1, 1] {
            app.image_preview = retained_preview.clone();
            app.apply(Action::ViewerStep(step), &ctx);
            assert!(app.image_preview.is_none());
        }
    }
}

#[test]
fn chat_snapshots_reconcile_image_preview_access_only_for_the_visible_account() {
    let ctx = egui::Context::default();
    for present in [false, true] {
        for locked in [false, true] {
            for authorized in [false, true] {
                for hidden in [false, true] {
                    let mut app = app();
                    if authorized {
                        app.settings.set_chat_lock_code(Some("fixture-code"));
                        app.enter_locked_folder();
                    }
                    let preview = PreviewState::new(
                        Some("fixture.png".into()),
                        "fixture".into(),
                        "photo".into(),
                    );
                    app.image_preview = Some(preview.clone());
                    // Preview access depends on its captured chat, even if no chat is open.
                    app.open_chat = None;
                    let mut chat = Chat::new("fixture".into(), "Fixture".into());
                    chat.locked = locked;
                    let chats = if present { vec![chat] } else { Vec::new() };
                    app.events_hidden = hidden;
                    app.apply_backend_event(Event::Chats(chats), true);
                    let accessible = present && (!locked || authorized);
                    assert_eq!(app.image_preview.is_some(), hidden || accessible);
                    if !hidden {
                        for step in [-1, 1] {
                            app.image_preview = Some(preview.clone());
                            app.apply(Action::ViewerStep(step), &ctx);
                            assert_eq!(app.image_preview.is_some(), accessible);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn copying_an_image_dispatches_background_decode() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let path = std::path::PathBuf::from("sample-photo.png");

    app.apply(Action::CopyImage(path.clone()), &ctx);
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::PrepareClipboardImage(p)) if p == path
    ));
}

#[test]
fn clipboard_image_event_preserves_pixels_and_toasts() {
    let mut app = app();
    let pixels = vec![
        255, 0, 0, 255, // red
        0, 255, 0, 255, // green
        0, 0, 255, 255, // blue
        255, 255, 0, 255, // yellow
    ];
    let decoded = crate::model::DecodedImage {
        width: 2,
        height: 2,
        bytes: pixels.clone(),
    };

    let mut written = None;
    app.handle_clipboard_image(Ok(decoded), |image| {
        written = Some((image.width, image.height, image.bytes.clone()));
        Ok(())
    });

    assert_eq!(written, Some((2, 2, pixels)));
    assert_eq!(app.toasts.len(), 1);
    assert_eq!(app.toasts[0].message, "Copied image");
    assert_eq!(app.toasts[0].kind, ToastKind::Info);

    // Failure during clipboard write surfaces an error toast.
    app.toasts.clear();
    let decoded_err = crate::model::DecodedImage {
        width: 1,
        height: 1,
        bytes: vec![0; 4],
    };
    app.handle_clipboard_image(Ok(decoded_err), |_| Err("OS clipboard locked".into()));
    assert_eq!(app.toasts.len(), 1);
    assert_eq!(app.toasts[0].message, "Failed to copy image");
    assert_eq!(app.toasts[0].kind, ToastKind::Error);

    // Failure during background decoding also surfaces an error toast.
    app.toasts.clear();
    app.handle_clipboard_image(Err("Corrupt image data".into()), |_| unreachable!());
    assert_eq!(app.toasts.len(), 1);
    assert_eq!(app.toasts[0].message, "Failed to copy image");
    assert_eq!(app.toasts[0].kind, ToastKind::Error);
}

#[test]
fn a_hidden_start_starts_the_backend_without_a_frame() {
    let root = tempfile::tempdir().unwrap();
    let (backend, mut started) = Backend::detached_with_startup();
    let mut app = App::with_backend(
        AppDirs::under(root.path()),
        Settings::default(),
        backend,
        Waker::default(),
    );
    assert!(started.try_recv().is_err(), "nothing starts before asked");
    app.start_hidden();
    assert!(app.hide_intent);
    assert_eq!(started.try_recv(), Ok(()));
}

/// The shell asks the app what a closed window means and what each
/// headless tick wants; without a tray a hidden start opens the window.
#[test]
fn the_shell_hides_shows_and_quits_as_the_app_asks() {
    use fastframe_shell::{Closed, Headless, Resident};
    let mut app = app();
    assert_eq!(app.closed(), Closed::Quit);
    app.hide_intent = true;
    assert_eq!(app.closed(), Closed::Hide);
    app.quit_requested = true;
    assert_eq!(app.closed(), Closed::Quit);
    app.quit_requested = false;
    Resident::window_gone(&mut app);
    assert!(!app.hide_intent && !app.wants_show);
    let ctx = egui::Context::default();
    assert_eq!(app.headless_frame(&ctx), Headless::Wait);
    app.wants_show = true;
    assert_eq!(app.headless_frame(&ctx), Headless::Show);
    app.quit_requested = true;
    assert_eq!(app.headless_frame(&ctx), Headless::Quit);

    let mut app = self::app();
    assert!(app.tray.is_none());
    assert!(!Resident::start_hidden(&mut app), "no tray, no way back");
    assert!(!app.hide_intent);
}

/// On Linux the tray item exists before a panel shows it (ZapFast started
/// at login before the panel, or a desktop without one). Until a panel
/// shows it, closing quits and the window is not hidden, since nothing
/// could bring it back. A hidden start waits for a panel instead; see
/// `a_hidden_start_waits_for_a_panel_to_show_the_tray`.
#[test]
fn a_tray_no_panel_shows_does_not_keep_the_app_running() {
    use fastframe_shell::Resident;
    let ctx = egui::Context::default();
    let mut app = app();
    assert!(app.settings.keep_running_in_background);
    app.test_tray_shown = Some(false);
    assert!(!app.hides_to_tray());
    app.apply(Action::HideWindow, &ctx);
    assert!(!app.hide_intent);

    app.test_tray_shown = Some(true);
    assert!(app.hides_to_tray());
    app.apply(Action::HideWindow, &ctx);
    assert!(app.hide_intent);
    app.hide_intent = false;
    assert!(Resident::start_hidden(&mut app));
    assert!(app.hide_intent);

    app.settings.keep_running_in_background = false;
    assert!(!app.hides_to_tray(), "the setting still decides");
    assert!(!Resident::start_hidden(&mut app));
}

/// At login on GNOME the tray watcher comes up after ZapFast (#429): a
/// hidden start keeps the window hidden while it waits for a panel, stays
/// hidden once one shows the item, and shows the window if none has
/// within `TRAY_WAIT`.
#[test]
fn a_hidden_start_waits_for_a_panel_to_show_the_tray() {
    use fastframe_shell::{Headless, Resident};
    let ctx = egui::Context::default();
    let mut app = app();
    app.test_tray_shown = Some(false);
    assert!(Resident::start_hidden(&mut app), "waits for a panel");
    assert!(app.hide_intent);
    let started = Instant::now();
    app.check_tray_wait(started + Duration::from_secs(5));
    assert!(!app.wants_show, "still waiting");
    assert_eq!(app.headless_frame(&ctx), Headless::Wait);
    app.test_tray_shown = Some(true);
    app.check_tray_wait(started + Duration::from_secs(10));
    assert!(app.tray_wait.is_none(), "a panel showed it");
    app.test_tray_shown = Some(false);
    app.check_tray_wait(started + TRAY_WAIT * 2);
    assert!(!app.wants_show, "the panel came; nothing more to wait for");

    let mut app = self::app();
    app.test_tray_shown = Some(false);
    assert!(Resident::start_hidden(&mut app));
    app.check_tray_wait(Instant::now() + TRAY_WAIT + Duration::from_secs(1));
    assert!(app.wants_show, "no panel came: the window shows");
    assert_eq!(app.headless_frame(&ctx), Headless::Show);
}

/// eframe runs only the logic pass for a minimized window, so closing one
/// (from the taskbar, say) must still hide it to the tray rather than
/// quit, and quit when nothing could bring it back.
#[test]
fn closing_a_minimized_window_hides_it_to_the_tray() {
    use fastframe_shell::{Closed, Resident};
    let ctx = egui::Context::default();
    let close_minimized = |app: &mut App| {
        let mut input = egui::RawInput::default();
        let info = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        info.minimized = Some(true);
        info.events.push(egui::ViewportEvent::Close);
        let mut output = ctx.run_ui(input, |ui| app.window_logic(ui.ctx()));
        output.textures_delta.clear();
    };

    let mut app = app();
    app.test_tray_shown = Some(true);
    close_minimized(&mut app);
    assert!(app.hide_intent);
    assert_eq!(app.closed(), Closed::Hide);

    let mut app = self::app();
    app.test_tray_shown = Some(false);
    close_minimized(&mut app);
    assert_eq!(app.closed(), Closed::Quit, "no tray, no way back");

    let mut app = self::app();
    app.test_tray_shown = Some(true);
    app.quit_requested = true;
    close_minimized(&mut app);
    assert_eq!(app.closed(), Closed::Quit);
}

/// A Wayland compositor ignores an app's focus and unminimize requests, so
/// a notification click or a second launch closes the window and asks the
/// shell for a fresh one, which the compositor raises, unless the
/// compositor (niri) can raise the existing one. Elsewhere the window is
/// only told to restore and focus.
#[test]
fn a_wayland_show_reopens_the_window_instead_of_focusing_it() {
    use fastframe_shell::{Closed, Resident};
    let ctx = egui::Context::default();

    let mut app = app();
    app.wayland = true;
    app.apply(Action::ShowWindow, &ctx);
    assert!(app.reopen, "Wayland closes the window to make a fresh one");
    assert_eq!(app.closed(), Closed::Reopen);

    // niri brings the existing window forward, on its own workspace.
    let mut app = self::app();
    app.wayland = true;
    app.test_raised = true;
    app.apply(Action::ShowWindow, &ctx);
    assert!(!app.reopen, "a raised window is not reopened");
    assert_ne!(app.closed(), Closed::Reopen);

    let mut app = self::app();
    app.wayland = false;
    app.apply(Action::ShowWindow, &ctx);
    assert!(!app.reopen, "elsewhere the window is only focused");
    assert_ne!(app.closed(), Closed::Reopen);
}

#[test]
fn unsupported_media_falls_back_to_the_external_opener() {
    let ctx = egui::Context::default();
    let mut app = app();
    let file = tempfile::NamedTempFile::with_suffix(".heic").unwrap();
    std::fs::write(file.path(), b"not a real image").unwrap();

    app.apply(
        Action::PreviewImage {
            card: None,
            path: file.path().to_owned(),
            chat: "1@s.whatsapp.net".into(),
            message: "m1".into(),
        },
        &ctx,
    );

    assert!(
        app.image_preview.is_none(),
        "no preview for unsupported media"
    );
    assert!(
        app.actions
            .iter()
            .any(|action| matches!(action, Action::OpenFile(path) if path == file.path())),
        "the external opener is queued instead"
    );
}

#[test]
fn marking_unread_uses_the_empty_dot_until_the_chat_opens() {
    let mut app = app();
    let id = "1@s.whatsapp.net".to_owned();
    app.chats.push(Chat::new(id.clone(), "Ada".to_owned()));
    app.mark_unread(&id);
    let chat = app.chat(&id).expect("chat");
    assert!(chat.marked_unread);
    assert_eq!(chat.unread, 0);
    assert!(chat.looks_unread());
    app.open_chat(id.clone());
    let chat = app.chat(&id).expect("chat");
    assert!(!chat.marked_unread);
    assert!(!chat.looks_unread());
}

#[test]
fn marking_unread_leaves_a_real_count_alone() {
    let mut app = app();
    let id = "1@s.whatsapp.net".to_owned();
    let mut chat = Chat::new(id.clone(), "Ada".to_owned());
    chat.unread = 3;
    app.chats.push(chat);
    app.mark_unread(&id);
    let chat = app.chat(&id).expect("chat");
    assert_eq!(chat.unread, 3);
    assert!(!chat.marked_unread);
}

#[test]
fn leaving_a_group_marks_it_read_only_and_can_archive() {
    let mut app = app();
    let me = "me@s.whatsapp.net";
    app.me = Some(me.into());
    let id = "1-2@g.us".to_owned();
    let mut chat = Chat::new(id.clone(), "Rust".into());
    chat.participants = vec![me.into(), "other@s.whatsapp.net".into()];
    app.chats.push(chat);
    app.open_chat = Some(id.clone());
    app.dialog = Some(Dialog::ConfirmLeaveGroup(id.clone()));
    let ctx = egui::Context::default();
    app.apply(
        Action::LeaveGroup {
            chat: id.clone(),
            archive: false,
        },
        &ctx,
    );
    let chat = app.chat(&id).expect("chat");
    assert!(chat.read_only);
    assert!(!chat.participants.iter().any(|id| id == me));
    assert!(!chat.archived);
    assert_eq!(app.open_chat.as_deref(), Some(id.as_str()));
    assert!(app.dialog.is_none());
    // The chat no longer offers leave once we are out of it.
    assert!(!chat.can_leave(&app.our_ids()));
    app.apply(
        Action::LeaveGroup {
            chat: id.clone(),
            archive: true,
        },
        &ctx,
    );
    let chat = app.chat(&id).expect("chat");
    assert!(!chat.archived, "the archive waits for the phone");
    assert_eq!(
        app.open_chat.as_deref(),
        Some(id.as_str()),
        "and the conversation stays open until then"
    );
    // The phone agreed, so the archive lands and the open chat closes.
    let mut confirmed = chat.clone();
    confirmed.archived = true;
    app.handle_chat_updated(confirmed, true);
    app.apply_actions(&ctx);
    assert!(app.chat(&id).expect("chat").archived);
    assert!(app.open_chat.is_none(), "the confirmed archive closes it");
}

#[test]
fn a_refused_leave_rolls_back_the_local_mark() {
    let mut app = app();
    let me = "me@s.whatsapp.net";
    app.me = Some(me.into());
    let id = "1-2@g.us".to_owned();
    let mut chat = Chat::new(id.clone(), "Rust".into());
    chat.participants = vec![me.into(), "other@s.whatsapp.net".into()];
    app.chats.push(chat.clone());
    let ctx = egui::Context::default();
    app.apply(
        Action::LeaveGroup {
            chat: id.clone(),
            archive: false,
        },
        &ctx,
    );
    assert!(
        app.chat(&id).expect("chat").read_only,
        "the menu marks the chat at once"
    );
    // The worker could not reach the phone, so it sends the archive row
    // back untouched. The mark has to go with it.
    app.handle_chat_updated(chat, true);
    let chat = app.chat(&id).expect("chat");
    assert!(!chat.read_only, "the refused leave is rolled back");
    assert!(!chat.left, "and so is the leave itself");
    assert!(chat.participants.iter().any(|id| id == me));
    assert!(chat.can_leave(&app.our_ids()), "and it can be tried again");
}

#[test]
fn leaving_a_channel_marks_it_read_only_and_can_archive() {
    let mut app = app();
    let id = "1@newsletter".to_owned();
    let chat = Chat::new(id.clone(), "News".into());
    app.chats.push(chat);
    app.open_chat = Some(id.clone());
    app.dialog = Some(Dialog::ConfirmLeaveGroup(id.clone()));
    let ctx = egui::Context::default();
    app.apply(
        Action::LeaveGroup {
            chat: id.clone(),
            archive: false,
        },
        &ctx,
    );
    let chat = app.chat(&id).expect("chat");
    assert!(chat.read_only);
    assert!(!chat.archived);
    assert_eq!(app.open_chat.as_deref(), Some(id.as_str()));
    assert!(app.dialog.is_none());
    assert!(!chat.can_leave(&app.our_ids()));
    app.apply(
        Action::LeaveGroup {
            chat: id.clone(),
            archive: true,
        },
        &ctx,
    );
    let chat = app.chat(&id).expect("chat");
    assert!(!chat.archived, "the archive waits for the phone");
    assert_eq!(
        app.open_chat.as_deref(),
        Some(id.as_str()),
        "and the conversation stays open until then"
    );
    // The phone agreed, so the archive lands and the open chat closes.
    let mut confirmed = chat.clone();
    confirmed.archived = true;
    app.handle_chat_updated(confirmed, true);
    app.apply_actions(&ctx);
    assert!(app.chat(&id).expect("chat").archived);
    assert!(app.open_chat.is_none(), "the confirmed archive closes it");
}

#[test]
fn failed_poll_requests_keep_the_draft_and_clear_pending_controls() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, events) = App::headless(AppDirs::under(directory.path()), Settings::default());
    let ctx = egui::Context::default();
    let draft = crate::model::PollDraft {
        question: "Lunch?".into(),
        options: vec!["Pizza".into(), "Pasta".into()],
        multiple: false,
    };
    app.dialog = Some(Dialog::CreatePoll("chat".into()));
    app.poll_draft = draft.clone();
    app.apply(
        Action::CreatePoll {
            chat: "chat".into(),
            draft: draft.clone(),
        },
        &ctx,
    );
    assert!(app.poll_creating);
    events
        .send(Event::PollCreated {
            chat: "chat".into(),
            error: Some("Could not send".into()),
        })
        .unwrap();
    app.background_frame(&ctx);
    assert!(!app.poll_creating);
    assert_eq!(app.poll_draft, draft);
    assert!(app.dialog.is_some());
    app.apply(
        Action::VotePoll {
            chat: "chat".into(),
            message: "poll".into(),
            choices: vec![0],
        },
        &ctx,
    );
    assert_eq!(app.poll_voting.len(), 1);
    events
        .send(Event::PollVoted {
            chat: "chat".into(),
            message: "poll".into(),
            error: Some("Could not vote".into()),
        })
        .unwrap();
    app.background_frame(&ctx);
    assert!(app.poll_voting.is_empty());
}

fn label(id: &str, name: &str) -> Label {
    Label {
        id: id.to_owned(),
        name: name.to_owned(),
        color_hex: "#3b82f6".to_owned(),
        created_at: 1,
        synced: false,
    }
}

fn labeled(id: &str, unread: u32, labels: &[&str]) -> Chat {
    let mut chat = Chat::new(id.to_owned(), id.to_owned());
    chat.unread = unread;
    chat.labels = labels.iter().map(|label| (*label).to_owned()).collect();
    chat.last_activity = i64::from(unread) + 1;
    chat
}

#[test]
fn picking_a_chip_lets_go_of_the_label() {
    let ctx = egui::Context::default();
    let mut app = app();
    app.labels = vec![label("label-1", "Work")];
    app.apply(Action::SelectLabel(Some("label-1".into())), &ctx);
    app.apply(Action::SetChatFilter(ChatFilter::Groups), &ctx);
    assert!(app.label_filter.is_none());
    assert_eq!(app.chat_filter, ChatFilter::Groups);
}

/// The chip or label the list showed comes back at the next start, with
/// its account (#380).
#[test]
fn the_list_filter_survives_a_restart() {
    let ctx = egui::Context::default();
    let restart = |settings: crate::settings::AccountSettings| {
        let root = tempfile::tempdir().unwrap();
        let dirs = AppDirs::under(root.path());
        let (account, _events) = Account::detached(&dirs, AccountId::first(), settings).unwrap();
        let roster = AccountRoster {
            active: account.id.0.clone(),
            ..AccountRoster::default()
        };
        let app = App::with_accounts(
            dirs,
            Settings::default(),
            roster,
            vec![account],
            0,
            Waker::default(),
        );
        (app, root)
    };
    let mut app = app();
    app.apply(Action::SetChatFilter(ChatFilter::Groups), &ctx);
    assert_eq!(
        app.account().settings.list_filter.as_deref(),
        Some("groups")
    );
    let (again, _root) = restart(app.account().settings.clone());
    assert_eq!(again.chat_filter, ChatFilter::Groups);
    assert!(again.label_filter.is_none());

    app.labels = vec![label("label-1", "Work")];
    app.apply(Action::SelectLabel(Some("label-1".into())), &ctx);
    let (mut again, _root) = restart(app.account().settings.clone());
    assert_eq!(again.chat_filter, ChatFilter::All);
    assert_eq!(again.label_filter.as_deref(), Some("label-1"));

    // The label is deleted elsewhere: the list shows every chat, now
    // and at the next start.
    again.apply_backend_event(Event::Labels(Vec::new()), true);
    assert!(again.label_filter.is_none());
    assert_eq!(again.account().settings.list_filter, None);

    app.apply(Action::SetChatFilter(ChatFilter::All), &ctx);
    assert_eq!(app.account().settings.list_filter, None);
}

#[test]
fn a_label_lists_its_channels_and_leaves_the_archive_alone() {
    let ctx = egui::Context::default();
    let mut app = app();
    app.labels = vec![label("label-1", "Work")];
    let channel = labeled("1@newsletter", 0, &["label-1"]);
    let mut archived = labeled("2@s.whatsapp.net", 0, &["label-1"]);
    archived.archived = true;
    app.chats = vec![channel, archived, labeled("3@s.whatsapp.net", 0, &[])];
    app.apply(Action::ShowArchived(true), &ctx);
    app.apply(Action::SelectLabel(Some("label-1".into())), &ctx);
    assert!(!app.show_archived, "a label chip leaves the archive");
    let listed: Vec<String> = app
        .visible_chats()
        .into_iter()
        .map(|chat| chat.id.clone())
        .collect();
    assert_eq!(listed, ["1@newsletter".to_owned()]);
    app.apply(Action::ShowArchived(true), &ctx);
    assert_eq!(
        app.visible_chats().len(),
        1,
        "the archive lists every archived chat, labelled or not"
    );
}

#[test]
fn a_taken_label_name_is_refused_in_the_app() {
    let ctx = egui::Context::default();
    let mut app = app();
    app.labels = vec![label("label-1", "Work")];
    app.label_name = "work".into();
    app.apply(
        Action::CreateLabel {
            name: " work ".into(),
            color_hex: "#3b82f6".into(),
            synced: false,
        },
        &ctx,
    );
    assert_eq!(app.label_name, "work", "the typed name stays to be fixed");
    assert!(
        app.toasts
            .iter()
            .any(|toast| toast.kind == ToastKind::Error)
    );
}

#[test]
fn each_kind_of_label_has_its_own_ceiling() {
    let mut app = app();
    app.labels = (0..crate::archive::LABEL_LIMIT)
        .map(|index| label(&format!("label-{index}"), &format!("Local {index}")))
        .collect();
    assert!(
        app.label_limit_refusal(false).is_some(),
        "local labels are full"
    );
    assert!(
        app.label_limit_refusal(true).is_none(),
        "a full set of local labels leaves room for the phone's"
    );
    app.labels
        .extend((0..crate::archive::SYNCED_LABEL_LIMIT).map(|index| Label {
            synced: true,
            ..label(&format!("wa:{index}"), &format!("Phone {index}"))
        }));
    assert!(app.label_limit_refusal(true).is_some());
    assert_eq!(app.label_count(true), crate::archive::SYNCED_LABEL_LIMIT);
}

#[test]
fn a_label_chip_replaces_the_chip_filter() {
    let ctx = egui::Context::default();
    let mut app = app();
    app.labels = vec![label("label-1", "Work")];
    app.chat_filter = ChatFilter::Unread;
    app.apply(Action::SelectLabel(Some("label-1".into())), &ctx);
    assert_eq!(app.label_filter.as_deref(), Some("label-1"));
    assert_eq!(
        app.chat_filter,
        ChatFilter::All,
        "a label replaces what the chips were filtering"
    );
}

#[test]
fn a_label_counts_its_unread_chats() {
    let mut app = app();
    app.labels = vec![label("label-1", "Work")];
    let mut archived = labeled("3@s.whatsapp.net", 5, &["label-1"]);
    archived.archived = true;
    let mut locked = labeled("5@s.whatsapp.net", 4, &["label-1"]);
    locked.locked = true;
    app.chats = vec![
        labeled("1@s.whatsapp.net", 3, &["label-1"]),
        labeled("2@s.whatsapp.net", 2, &["label-1", "label-2"]),
        labeled("4@s.whatsapp.net", 7, &[]),
        labeled("6@s.whatsapp.net", 0, &["label-1"]),
        archived,
        locked,
    ];
    assert_eq!(
        app.label_unread("label-1"),
        2,
        "unread chats, as the other chips count; archived and locked ones stay out"
    );
    assert!(app.chat_wears(&app.chats[1], "label-2"));
    assert!(!app.chat_wears(&app.chats[2], "label-1"));
}

#[test]
fn the_list_shows_only_the_chosen_label() {
    let mut app = app();
    app.labels = vec![label("label-1", "Work")];
    app.chats = vec![
        labeled("1@s.whatsapp.net", 0, &["label-1"]),
        labeled("2@s.whatsapp.net", 0, &[]),
    ];
    app.label_filter = Some("label-1".into());
    let listed: Vec<String> = app
        .visible_chats()
        .into_iter()
        .map(|chat| chat.id.clone())
        .collect();
    assert_eq!(listed, vec!["1@s.whatsapp.net".to_owned()]);
    app.label_filter = None;
    assert_eq!(
        app.visible_chats().len(),
        2,
        "without a label every chat shows"
    );
}

#[test]
fn a_gone_label_leaves_the_list_showing_all_chats() {
    let root = std::env::temp_dir().join(format!("zapfast-labels-{}", std::process::id()));
    let (mut app, events) = App::headless(AppDirs::under(&root), Settings::default());
    let ctx = egui::Context::default();
    app.labels = vec![label("label-1", "Work"), label("label-2", "Home")];
    app.label_filter = Some("label-2".into());
    app.label_editing = Some(("label-2".into(), "Hous".into()));
    events
        .send(Event::Labels(vec![label("label-1", "Work")]))
        .unwrap();
    app.background_frame(&ctx);
    assert!(
        app.label_filter.is_none(),
        "the list falls back to showing every chat"
    );
    assert!(
        app.label_editing.is_none(),
        "the editor let go of the label"
    );
}

#[test]
fn follow_system_retains_the_os_theme_between_platform_events() {
    let mut app = app();
    app.settings.set_theme(ThemeChoice::System);
    let ctx = egui::Context::default();
    let mut input = egui::RawInput::default();
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        input.system_theme = Some(theme);
        // Native input preserves the OS preference when taking each frame.
        for _ in 0..2 {
            let mut output = ctx.run_ui(input.take(), |_| app.apply_theme(&ctx));
            output.textures_delta.clear();
            assert_eq!(app.palette.dark, theme == egui::Theme::Dark);
            assert_eq!(ctx.theme(), theme);
        }
    }
}

#[test]
fn tray_clicks_show_hide_and_quit() {
    use fastframe_tray::Event;
    assert!(matches!(
        super::tray_action(Event::Show, false),
        Some(Action::ShowWindow)
    ));
    for event in [Event::Toggle, Event::Menu(super::TRAY_SHOW)] {
        assert!(matches!(
            super::tray_action(event, true),
            Some(Action::ShowWindow)
        ));
        assert!(matches!(
            super::tray_action(event, false),
            Some(Action::HideWindow)
        ));
    }
    assert!(matches!(
        super::tray_action(Event::Menu(super::TRAY_QUIT), false),
        Some(Action::Quit)
    ));
    assert!(matches!(
        super::tray_action(Event::Menu(super::TRAY_QUIT_COMPLETELY), false),
        Some(Action::QuitCompletely)
    ));
    assert!(super::tray_action(Event::Menu("other"), false).is_none());
    assert!(matches!(
        super::tray_action(Event::Menu(super::TRAY_LOCK), false),
        Some(Action::LockApp)
    ));
    for lockable in [false, true] {
        assert_eq!(
            super::tray_config(lockable).menu,
            [
                fastframe_tray::MenuItem::action(super::TRAY_SHOW, "Show or hide Zeus"),
                fastframe_tray::MenuItem::action(super::TRAY_LOCK, "Lock Zeus").visible(lockable),
                fastframe_tray::MenuItem::Separator,
                fastframe_tray::MenuItem::action(super::TRAY_QUIT, "Quit"),
                fastframe_tray::MenuItem::action(super::TRAY_QUIT_COMPLETELY, "Quit completely"),
            ]
        );
    }
}

/// The tray offers "Lock Zeus" as soon as a password is set and stops
/// as soon as it is removed, not at the next start.
#[test]
fn the_tray_offers_the_lock_while_a_password_is_set() {
    let mut app = app();
    assert!(!app.tray_lockable);
    app.settings.app_lock_hash = Some(crate::app_lock::verifier("secret"));
    app.handle_tray();
    assert!(app.tray_lockable);
    app.settings.app_lock_hash = None;
    app.handle_tray();
    assert!(!app.tray_lockable);
}

#[test]
fn custom_theme_cache_survives_a_missing_file_and_follows_system_updates() {
    use crate::theme::{Catalog, CustomTheme};
    let mut app = app();
    let ctx = egui::Context::default();
    let mut first = CustomTheme {
        filename: "mine.json".into(),
        palette: Palette::dark(),
    };
    first.palette.accent = egui::Color32::RED;
    // A theme file never carries the WhatsApp look, so neither does its
    // cached copy.
    first.palette.whatsapp = false;
    app.custom_themes = Catalog::preview(vec![first.clone()], false);
    app.apply(Action::SetCustomTheme(first.filename.clone()), &ctx);
    assert_eq!(app.palette.accent, egui::Color32::RED);
    // Cached selection remains usable while the file is temporarily missing.
    app.custom_themes = Catalog::default();
    app.settings = serde_json::from_str(&serde_json::to_string(&app.settings).unwrap()).unwrap();
    app.apply_theme(&ctx);
    assert_eq!(app.palette, first.palette);
    app.apply(Action::SetTheme(ThemeChoice::System), &ctx);
    assert!(app.settings.custom_theme.is_none());
    let mut system = first;
    system.filename = "omarchy.json".into();
    system.palette.accent = egui::Color32::GREEN;
    app.custom_themes = Catalog::preview(vec![system.clone()], true);
    app.cache_custom_themes();
    assert_eq!(app.settings.system_theme_cache.as_ref(), Some(&system));
    app.apply_theme(&ctx);
    assert_eq!(app.palette.accent, egui::Color32::GREEN);
    app.apply(Action::SetTheme(ThemeChoice::Light), &ctx);
    assert_eq!(app.palette, Palette::light());
}

/// winit reports no system theme on Linux, so "Follow system" takes the
/// desktop portal's preference, and a fixed choice ignores it.
#[cfg(target_os = "linux")]
#[test]
fn follow_system_uses_the_desktops_preference_on_linux() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.settings.set_theme(ThemeChoice::System);
    assert!(app.settings.cached_palette().is_none());
    app.system_appearance = Some(crate::appearance::SystemAppearance::fixed(false));
    app.apply_theme(&ctx);
    assert_eq!(ctx.theme(), egui::Theme::Light);
    assert_eq!(app.palette, Palette::nothing_light());

    app.system_appearance = Some(crate::appearance::SystemAppearance::fixed(true));
    app.apply_theme(&ctx);
    assert_eq!(ctx.theme(), egui::Theme::Dark);
    assert_eq!(app.palette, Palette::nothing_dark());

    app.settings.set_theme(ThemeChoice::Light);
    app.apply_theme(&ctx);
    assert_eq!(ctx.theme(), egui::Theme::Light, "a chosen theme wins");
    assert_eq!(app.palette, Palette::light());
}

/// A change of colours keeps the old palette while the window's picture
/// of it is on its way, and applies the new one once it arrives or after
/// a short wait without it. The window's first palette is not revealed.
#[test]
fn a_theme_change_holds_the_old_colours_until_its_reveal_can_start() {
    let mut app = app();
    app.reveal_theme_changes = true;
    app.settings.set_theme(ThemeChoice::Dark);
    app.settings.custom_theme = None;
    let ctx = egui::Context::default();
    let at = |app: &mut App, time: f64| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ui| app.apply_theme(ui.ctx()),
        );
        output.textures_delta.clear();
    };
    at(&mut app, 0.0);
    assert_eq!(
        app.palette,
        Palette::dark(),
        "the first palette applies at once"
    );

    app.settings.set_theme(ThemeChoice::Light);
    at(&mut app, 1.0);
    assert_eq!(
        app.palette,
        Palette::dark(),
        "held for the window's picture"
    );
    at(&mut app, 1.1);
    assert_eq!(app.palette, Palette::dark());
    at(&mut app, 1.5);
    assert_eq!(
        app.palette,
        Palette::light(),
        "no picture came: applied anyway"
    );
}

#[test]
fn a_new_release_waits_on_the_rail() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let release = crate::updates::Release {
        version: "99.0.0".into(),
        url: "https://github.com/ItIsNotKeshav/Zeus/releases/tag/v99.0.0".into(),
        published_at: None,
    };
    app.apply_backend_event(Event::UpdateChecked(Ok(Some(release.clone()))), true);
    assert!(!app.show_update, "a new release waits on the rail");
    assert!(app.update.is_some());
    assert!(
        commands.try_recv().is_err(),
        "finding a release does not open or inspect it"
    );
    app.apply_backend_event(Event::UpdateChecked(Ok(Some(release.clone()))), true);
    assert!(!app.show_update, "the same release still waits on the rail");
    app.update = None;
    app.dialog = Some(Dialog::Shortcuts);
    app.apply_backend_event(Event::UpdateChecked(Ok(Some(release))), true);
    assert!(!app.show_update, "another dialog is never covered");
    assert!(app.update.is_some());
}

#[test]
fn checking_for_updates_says_what_it_found() {
    let ctx = egui::Context::default();
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    app.settings.check_for_updates = false;
    app.apply(Action::CheckForUpdates, &ctx);
    assert_eq!(app.update_check, crate::updates::Check::Checking);
    assert!(matches!(commands.try_recv(), Ok(Command::CheckForUpdates)));
    app.apply(Action::CheckForUpdates, &ctx);
    assert!(commands.try_recv().is_err(), "one check at a time");
    app.apply_backend_event(Event::UpdateChecked(Ok(None)), true);
    assert_eq!(app.update_check, crate::updates::Check::UpToDate);
    app.apply(Action::CheckForUpdates, &ctx);
    app.apply_backend_event(Event::UpdateChecked(Err("offline".into())), true);
    assert_eq!(
        app.update_check,
        crate::updates::Check::Failed("offline".into())
    );
    app.apply(Action::CheckForUpdates, &ctx);
    let release = crate::updates::Release {
        version: "99.0.0".into(),
        url: "https://github.com/ItIsNotKeshav/Zeus/releases/tag/v99.0.0".into(),
        published_at: None,
    };
    app.update = Some(release.clone());
    app.apply_backend_event(Event::UpdateChecked(Ok(Some(release))), true);
    assert_eq!(app.update_check, crate::updates::Check::Idle);
    assert!(app.show_update, "a release asked for opens even when known");
}

#[test]
fn automatic_updates_require_opt_in_and_explicit_restart() {
    use crate::updates::{DownloadState, Installation, Kind, Prepared};
    let mut app = app();
    let ctx = egui::Context::default();
    app.update = Some(crate::updates::Release {
        version: "99.0.0".into(),
        url: "https://github.com/crmne/zapfast/releases/latest".into(),
        published_at: None,
    });
    app.update_support = Some(Err("Use your package manager".into()));
    app.settings.download_updates_automatically = true;
    app.maybe_download_update();
    assert!(matches!(app.update_download, DownloadState::Idle));
    let installation = Installation {
        executable: PathBuf::from("/fixture/zapfast"),
        kind: Kind::Portable,
    };
    app.update_support = Some(Ok(installation.clone()));
    app.settings.download_updates_automatically = false;
    app.maybe_download_update();
    assert!(matches!(app.update_download, DownloadState::Idle));
    app.settings.download_updates_automatically = true;
    app.maybe_download_update();
    assert!(matches!(
        app.update_download,
        DownloadState::Downloading { .. }
    ));
    app.update_download = DownloadState::Ready(Box::new(Prepared::sample(installation, "99.0.0")));
    app.maybe_download_update();
    assert!(matches!(app.update_download, DownloadState::Ready(_)));
    assert!(!app.quit_requested);
    app.apply(Action::InstallUpdate, &ctx);
    assert!(matches!(app.update_download, DownloadState::Installing));
    assert!(!app.quit_requested, "wait for the helper before closing");
}

#[test]
fn a_closed_window_does_not_read_new_messages_in_the_last_chat() {
    let mut app = app();
    let mut chat = Chat::new("peer@s.whatsapp.net".into(), "Peer".into());
    app.open_chat = Some(chat.id.clone());
    app.window_focused = true;
    app.window_gone();
    assert!(!app.window_focused);
    chat.unread = 2;
    app.handle_chat_updated(chat.clone(), true);
    assert_eq!(app.chat(&chat.id).unwrap().unread, 2);
    // Focus left over from a window callback is insufficient while hidden.
    app.window_focused = true;
    app.handle_chat_updated(chat.clone(), true);
    assert_eq!(app.chat(&chat.id).unwrap().unread, 2);
    app.window_hidden = false;
    app.handle_chat_updated(chat.clone(), true);
    assert_eq!(app.chat(&chat.id).unwrap().unread, 0);
}

#[test]
fn losing_focus_takes_effect_before_processing_an_incoming_chat_update() {
    let root = std::env::temp_dir().join("zapfast-focus-test");
    let (mut app, events) = App::headless(AppDirs::under(&root), Settings::default());
    let mut chat = Chat::new("peer@s.whatsapp.net".into(), "Peer".into());
    chat.unread = 1;
    app.open_chat = Some(chat.id.clone());
    app.window_focused = true;
    events
        .send(Event::ChatUpdated(Box::new(chat.clone())))
        .unwrap();
    let ctx = egui::Context::default();
    let mut input = egui::RawInput::default();
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .focused = Some(false);
    let mut output = ctx.run_ui(input, |ui| app.background_frame(ui.ctx()));
    output.textures_delta.clear();
    assert_eq!(app.chat(&chat.id).unwrap().unread, 1);
}

#[test]
fn message_info_follows_a_group_messages_receipts_only_while_open() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let group = "123-456@g.us";
    let watches = |commands: &mut tokio::sync::mpsc::UnboundedReceiver<Command>| {
        std::iter::from_fn(|| commands.try_recv().ok())
            .filter_map(|command| match command {
                Command::WatchReceipts(watch) => Some(watch),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let receipts = |message: &str| crate::model::MessageReceipts {
        chat: group.into(),
        message: message.into(),
        recipients: Vec::new(),
    };
    app.apply(
        Action::ShowDialog(Dialog::MessageInfo {
            chat: group.into(),
            message: "m".into(),
        }),
        &ctx,
    );
    app.follow_receipts();
    app.follow_receipts();
    assert_eq!(
        watches(&mut commands),
        [Some((group.to_owned(), "m".to_owned()))]
    );
    // Receipts for another message, from a dialog opened earlier, are stale.
    events.send(Event::Receipts(receipts("other"))).unwrap();
    app.handle_events();
    assert!(app.message_receipts.is_none());
    events.send(Event::Receipts(receipts("m"))).unwrap();
    app.handle_events();
    assert_eq!(app.message_receipts, Some(receipts("m")));
    app.apply(Action::CloseDialog, &ctx);
    app.follow_receipts();
    assert_eq!(watches(&mut commands), [None]);
    assert!(app.message_receipts.is_none());
    // A direct message's times are on its row: nothing to follow.
    app.apply(
        Action::ShowDialog(Dialog::MessageInfo {
            chat: "1@s.whatsapp.net".into(),
            message: "m".into(),
        }),
        &ctx,
    );
    app.follow_receipts();
    assert!(watches(&mut commands).is_empty());
}

#[test]
fn drafts_come_back_after_a_restart_and_leave_with_the_account() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let (open, other) = ("1@s.whatsapp.net", "2@s.whatsapp.net");
    app.open_chat = Some(open.into());
    events
        .send(Event::Drafts(vec![
            (open.into(), "half a reply".into(), 0),
            (other.into(), "later".into(), 0),
        ]))
        .unwrap();
    app.handle_events();
    assert_eq!(app.composer, "half a reply", "the reopened chat shows it");
    assert_eq!(app.drafts.get(other).map(String::as_str), Some("later"));
    // Quitting stores what is in the composer.
    app.composer = "half a reply, finished".into();
    app.shutdown();
    let saved: Vec<(String, String)> = std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            Command::SaveDraft { chat, text } => Some((chat, text)),
            _ => None,
        })
        .collect();
    assert_eq!(
        saved,
        [(open.to_owned(), "half a reply, finished".to_owned())]
    );
    // Unlinking forgets every draft.
    events.send(Event::Link(LinkStatus::LoggedOut)).unwrap();
    app.handle_events();
    assert!(app.drafts.is_empty());
    assert!(app.composer.is_empty());
}

#[test]
/// Checks a selected message batch is forwarded in its original conversation order.
fn selected_messages_forward_together_in_chat_order() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.chats = vec![Chat::new(chat.into(), "Ada".into())];
    app.open_chat = Some(chat.into());
    app.conversations.entry(chat.into()).or_default().merge(
        vec![
            message(chat, "first", 1),
            message(chat, "second", 2),
            message(chat, "third", 3),
        ],
        false,
    );
    app.apply(Action::SelectMessage("third".into()), &ctx);
    app.apply(Action::ToggleSelected("first".into()), &ctx);
    assert_eq!(
        app.selection,
        Some((chat.into(), vec!["first".into(), "third".into()]))
    );
    app.chats
        .push(Chat::new("2@s.whatsapp.net".into(), "Grace".into()));
    app.apply(
        Action::ShowDialog(Dialog::Forward {
            chat: chat.into(),
            messages: vec!["first".into(), "third".into()],
        }),
        &ctx,
    );
    app.apply(
        Action::ToggleForwardRecipient("2@s.whatsapp.net".into()),
        &ctx,
    );
    app.apply(Action::ReviewForward, &ctx);
    app.apply(Action::ConfirmForward, &ctx);
    let forwarded: Vec<String> = std::iter::from_fn(|| commands.try_recv().ok())
        .flat_map(|command| match command {
            Command::Forward { messages, .. } => messages,
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(forwarded, ["first", "third"]);
    assert!(app.selection.is_none());
    // Shift-click selects everything between the last click and this one,
    // skipping what cannot be forwarded.
    let mut deleted = message(chat, "gone", 4);
    deleted.content = Content::Revoked;
    app.conversations
        .get_mut(chat)
        .unwrap()
        .merge(vec![deleted, message(chat, "fifth", 5)], false);
    app.apply(Action::SelectMessage("second".into()), &ctx);
    app.apply(Action::SelectRange("fifth".into()), &ctx);
    assert_eq!(
        app.selection.as_ref().map(|(_, ids)| ids.clone()),
        Some(vec!["second".into(), "third".into(), "fifth".into()])
    );
    app.apply(Action::CancelSelection, &ctx);
    // Unselecting the last message keeps selecting, as WhatsApp Web
    // does, and the chat menu opens a selection with nothing in it.
    app.apply(Action::SelectMessage("second".into()), &ctx);
    app.apply(Action::ToggleSelected("second".into()), &ctx);
    assert_eq!(app.selection, Some((chat.into(), Vec::new())));
    app.apply(Action::CancelSelection, &ctx);
    app.apply(Action::StartSelection, &ctx);
    assert_eq!(app.selection, Some((chat.into(), Vec::new())));
    app.apply(Action::ToggleSelected("fifth".into()), &ctx);
    assert_eq!(app.selection, Some((chat.into(), vec!["fifth".into()])));
    // Choosing it again keeps what is ticked, and a deleted message
    // cannot be ticked.
    app.apply(Action::StartSelection, &ctx);
    app.apply(Action::ToggleSelected("gone".into()), &ctx);
    assert_eq!(app.selection, Some((chat.into(), vec!["fifth".into()])));
}

#[test]
fn selection_drops_messages_that_become_ineligible() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.conversations.entry(chat.into()).or_default().merge(
        vec![message(chat, "first", 1), message(chat, "second", 2)],
        false,
    );
    app.apply(Action::SelectMessage("first".into()), &ctx);
    app.apply(
        Action::SweepMessages {
            anchor: "first".into(),
            to: "second".into(),
        },
        &ctx,
    );
    let mut revoked = message(chat, "first", 1);
    revoked.content = Content::Revoked;
    events
        .send(Event::MessageUpdated(Box::new(revoked)))
        .unwrap();
    app.handle_events();
    assert_eq!(app.selection, Some((chat.into(), vec!["second".into()])));
    assert_eq!(app.selection_anchor.as_deref(), Some("second"));
    assert!(app.sweep.as_ref().unwrap().base.is_empty());
    app.apply(
        Action::SweepMessages {
            anchor: "first".into(),
            to: "second".into(),
        },
        &ctx,
    );
    assert_eq!(app.selection, Some((chat.into(), vec!["second".into()])));

    app.apply(
        Action::DeleteForEveryone {
            chat: chat.into(),
            id: "second".into(),
        },
        &ctx,
    );
    assert_eq!(app.selection, Some((chat.into(), Vec::new())));

    // Delete for me keeps the row until the deletion is accepted, then
    // drops it from the selection along with the message.
    app.conversations
        .get_mut(chat)
        .unwrap()
        .merge(vec![message(chat, "kept", 3)], false);
    app.apply(Action::SelectMessage("kept".into()), &ctx);
    events
        .send(Event::MessageDeleted {
            chat: chat.to_owned(),
            id: "kept".into(),
        })
        .unwrap();
    app.handle_events();
    assert_eq!(app.selection, Some((chat.into(), Vec::new())));
    assert!(app.conversations[chat].message("kept").is_none());
}

#[test]
fn selection_rejects_messages_that_cannot_be_forwarded() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    let blocked = [
        Content::Revoked,
        Content::PhoneOnly {
            view_once: true,
            live_location: false,
            once: None,
        },
        Content::Unsupported {
            what: "Test".into(),
        },
        Content::Poll {
            question: "Lunch?".into(),
            options: vec!["Yes".into(), "No".into()],
            state: Default::default(),
        },
        Content::Interactive {
            text: "Choose an option".into(),
            card: None,
        },
    ];
    let mut messages = vec![message(chat, "first", 1)];
    for (index, content) in blocked.into_iter().enumerate() {
        let mut row = message(chat, &format!("blocked-{index}"), index as i64 + 2);
        row.content = content;
        messages.push(row);
    }
    messages.push(message(chat, "last", 10));
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(messages, false);
    for id in (0..5)
        .map(|index| format!("blocked-{index}"))
        .chain(std::iter::once("missing".into()))
    {
        app.apply(Action::SelectMessage(id.clone()), &ctx);
        assert!(app.selection.is_none(), "{id} cannot start a selection");
        assert!(app.selection_anchor.is_none());
        app.apply(Action::SelectMessage("first".into()), &ctx);
        app.apply(Action::SelectMessage(id.clone()), &ctx);
        app.apply(Action::ToggleSelected(id.clone()), &ctx);
        assert_eq!(
            app.selection,
            Some((chat.into(), vec!["first".into()])),
            "{id} cannot replace or join a selection"
        );
        assert_eq!(app.selection_anchor.as_deref(), Some("first"));
        app.apply(Action::CancelSelection, &ctx);
        app.selection_anchor = None;
    }
    app.apply(Action::SelectMessage("first".into()), &ctx);
    app.apply(Action::SelectRange("last".into()), &ctx);
    assert_eq!(
        app.selection,
        Some((chat.into(), vec!["first".into(), "last".into()]))
    );
    app.apply(Action::CancelSelection, &ctx);
    app.apply(
        Action::SweepMessages {
            anchor: "first".into(),
            to: "last".into(),
        },
        &ctx,
    );
    assert_eq!(
        app.selection,
        Some((chat.into(), vec!["first".into(), "last".into()]))
    );
}

/// #246: a sweep adds its range to what was selected when it began, in
/// the chat's order, and shrinks again when dragged back.
#[test]
fn a_sweep_adds_its_range_to_the_selection_it_began_from() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.chats = vec![Chat::new(chat.into(), "Ada".into())];
    app.open_chat = Some(chat.into());
    let mut gone = message(chat, "gone", 3);
    gone.content = Content::Revoked;
    app.conversations.entry(chat.into()).or_default().merge(
        vec![
            message(chat, "first", 1),
            message(chat, "second", 2),
            gone,
            message(chat, "fourth", 4),
            message(chat, "fifth", 5),
        ],
        false,
    );
    let selected = |app: &App| app.selection.as_ref().map(|(_, ids)| ids.clone());
    let sweep = |app: &mut App, to: &str| {
        app.apply(
            Action::SweepMessages {
                anchor: "fifth".into(),
                to: to.into(),
            },
            &ctx,
        );
    };
    // Outside a selection, a sweep starts one.
    sweep(&mut app, "fifth");
    assert_eq!(selected(&app), Some(vec!["fifth".into()]));
    sweep(&mut app, "second");
    assert_eq!(
        selected(&app),
        Some(vec!["second".into(), "fourth".into(), "fifth".into()]),
        "what cannot be forwarded stays out"
    );
    sweep(&mut app, "fourth");
    assert_eq!(selected(&app), Some(vec!["fourth".into(), "fifth".into()]));
    app.apply(Action::EndSweep, &ctx);
    assert!(app.sweep.is_none());
    // A new sweep keeps what was selected before it.
    app.apply(Action::ToggleSelected("first".into()), &ctx);
    app.apply(
        Action::SweepMessages {
            anchor: "second".into(),
            to: "second".into(),
        },
        &ctx,
    );
    assert_eq!(
        selected(&app),
        Some(vec![
            "first".into(),
            "second".into(),
            "fourth".into(),
            "fifth".into()
        ])
    );
    // Escape ends both.
    app.apply(Action::CancelSelection, &ctx);
    assert!(app.selection.is_none() && app.sweep.is_none());
}

#[test]
fn mentions_and_other_messages_keep_their_own_notification_sound() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.apply(
        Action::SetNotificationSound {
            mention: true,
            sound: NotificationSound::None,
        },
        &ctx,
    );
    assert_eq!(app.settings.mention_sound, NotificationSound::None);
    assert_eq!(app.settings.message_sound, NotificationSound::Receive);
}

/// Checks that incoming group mentions and quotes identify us across phone and privacy ids.
#[test]
fn a_group_message_addresses_us_by_phone_number_privacy_id_or_reply() {
    let mut app = app();
    app.me = Some("15550001111@s.whatsapp.net".into());
    app.me_lid = Some("98765@lid".into());
    let group = "fixture@g.us";
    let mention = |user: &str, id: &str| crate::model::MentionRef {
        user: user.into(),
        id: id.into(),
    };
    let mut plain = message(group, "plain", 1);
    plain.sender = "15550002222@s.whatsapp.net".into();
    assert!(!app.addresses_us(&plain));

    let mut by_number = plain.clone();
    by_number.mentions = vec![mention("15550001111", "15550001111@s.whatsapp.net")];
    assert!(app.addresses_us(&by_number));

    // Once the worker knows our pair, a privacy-id mention arrives under
    // the phone number; before that, as the privacy id itself.
    let mut by_privacy_id = plain.clone();
    by_privacy_id.mentions = vec![mention("98765", "98765@lid")];
    assert!(app.addresses_us(&by_privacy_id));
    app.me_lid = None;
    assert!(
        !app.addresses_us(&by_privacy_id),
        "an unknown privacy id is someone else"
    );
    app.me_lid = Some("98765@lid".into());

    let mut someone_else = plain.clone();
    someone_else.mentions = vec![mention("15550002222", "15550002222@s.whatsapp.net")];
    assert!(!app.addresses_us(&someone_else));

    let quote = |sender: &str| crate::model::Quoted {
        labelled: None,
        chat: None,
        id: "earlier".into(),
        sender: sender.into(),
        sender_name: None,
        summary: "earlier".into(),
        mentions: Vec::new(),
    };
    let mut reply = plain.clone();
    reply.quoted = Some(quote("15550001111@s.whatsapp.net"));
    assert!(app.addresses_us(&reply));
    reply.quoted = Some(quote("98765@lid"));
    assert!(app.addresses_us(&reply));
    reply.quoted = Some(quote("15550002222@s.whatsapp.net"));
    assert!(!app.addresses_us(&reply));

    let mut everyone = plain.clone();
    everyone.mentions = vec![crate::mentions::everyone_ref()];
    assert!(
        app.addresses_us(&everyone),
        "mentioning everyone includes us"
    );
}

#[test]
fn mentions_sound_even_in_quiet_groups_and_chat_sounds_win() {
    let mut settings = Settings::default();
    let sound = |settings: &Settings, chat, group, for_us| {
        notification_sound(settings, chat, group, for_us)
    };
    // Pidgin's model: the message sound everywhere, the alert when
    // someone addresses us in a group.
    assert_eq!(
        sound(&settings, None, false, false),
        NotificationSound::Receive
    );
    assert_eq!(
        sound(&settings, None, true, false),
        NotificationSound::Receive
    );
    assert_eq!(sound(&settings, None, true, true), NotificationSound::Alert);

    settings.group_sounds = false;
    assert_eq!(sound(&settings, None, true, false), NotificationSound::None);
    assert_eq!(sound(&settings, None, true, true), NotificationSound::Alert);
    assert_eq!(
        sound(&settings, None, false, false),
        NotificationSound::Receive,
        "one-to-one chats are not groups"
    );

    // A chat's own sound covers every message in it, mentions included.
    let custom = NotificationSound::Custom("/sounds/ding.wav".into());
    assert_eq!(sound(&settings, Some(custom.clone()), true, false), custom);
    assert_eq!(sound(&settings, Some(custom.clone()), true, true), custom);
    assert_eq!(
        sound(&settings, Some(NotificationSound::None), true, true),
        NotificationSound::None
    );
}

#[test]
fn opening_an_unread_chat_remembers_where_its_unread_messages_begin() {
    let mut app = app();
    let mut busy = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    busy.unread = 4;
    let quiet = Chat::new("2@s.whatsapp.net".into(), "Bob".into());
    app.chats = vec![busy, quiet];
    app.open_chat("1@s.whatsapp.net".into());
    assert_eq!(
        app.unread_divider.as_ref().map(|divider| divider.count),
        Some(4)
    );
    assert_eq!(app.chat("1@s.whatsapp.net").unwrap().unread, 0);
    // Reopening the same chat keeps it; another chat without unread clears it.
    app.open_chat("1@s.whatsapp.net".into());
    assert!(app.unread_divider.is_some());
    app.open_chat("2@s.whatsapp.net".into());
    assert!(app.unread_divider.is_none());
}

#[test]
fn an_invite_link_is_previewed_and_joined_inside_the_app() {
    use crate::model::{InviteInfo, InviteState};
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.apply(
        Action::OpenUrl("https://chat.whatsapp.com/AbCdEf1234567890XyZ".into()),
        &ctx,
    );
    assert_eq!(app.dialog, Some(Dialog::JoinGroup));
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::PreviewInvite(code)) if code == "AbCdEf1234567890XyZ"
    ));
    let info = InviteInfo {
        id: "1@g.us".into(),
        subject: "Club".into(),
        description: None,
        members: 3,
        approval: false,
    };
    app.invite.as_mut().unwrap().state = InviteState::Ready(info);
    app.apply(Action::JoinGroup, &ctx);
    assert!(matches!(commands.try_recv(), Ok(Command::JoinInvite(_))));
    assert!(matches!(
        app.invite.as_ref().unwrap().state,
        InviteState::Joining(_)
    ));
    // A second click while joining sends nothing more.
    app.apply(Action::JoinGroup, &ctx);
    assert!(commands.try_recv().is_err());
}

/// Create sends the draft once; WhatsApp's answer opens the group and
/// names who could not be added, a failure keeps the dialog for another
/// try, and an answer nobody waits for opens nothing.
#[test]
fn a_created_group_opens_and_names_who_was_left_out() {
    use crate::new_group::{CreateFailure, Created, Draft, Stage};
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let ada = "15550000001@s.whatsapp.net";
    let grace = "15550000002@s.whatsapp.net";
    app.contacts.insert(Contact {
        id: grace.into(),
        full_name: Some("Grace Hopper".into()),
        ..Default::default()
    });
    app.apply(Action::ShowDialog(Dialog::NewChat), &ctx);
    app.apply(Action::StartNewGroup, &ctx);
    app.apply(Action::ToggleNewGroupMember(ada.into()), &ctx);
    app.apply(Action::ToggleNewGroupMember(grace.into()), &ctx);
    app.apply(Action::CreateGroup, &ctx);
    assert!(commands.try_recv().is_err(), "not before the name");
    app.apply(Action::NewGroupNext, &ctx);
    app.new_group.as_mut().unwrap().name = " Book club ".into();
    app.apply(Action::CreateGroup, &ctx);
    app.apply(Action::CreateGroup, &ctx);
    let request = match commands.try_recv() {
        Ok(Command::CreateGroup {
            request,
            subject,
            members,
            picture: None,
        }) => {
            assert_eq!(subject, "Book club");
            assert_eq!(members, [ada, grace]);
            request
        }
        other => panic!("{other:?}"),
    };
    assert!(commands.try_recv().is_err(), "sent once");

    // A failure says why in plain words and leaves the name for a retry.
    app.apply_backend_event(
        Event::GroupCreated {
            request,
            result: Err(CreateFailure::RateLimited),
        },
        true,
    );
    let draft = app.new_group.as_ref().unwrap();
    assert!(!draft.creating);
    assert_eq!(draft.stage, Stage::Naming);
    assert!(
        app.toasts
            .iter()
            .any(|toast| toast.message.contains("too many groups")),
    );

    app.apply(Action::CreateGroup, &ctx);
    let Ok(Command::CreateGroup { request, .. }) = commands.try_recv() else {
        panic!("retried");
    };
    let chat = "120363000000000001@g.us";
    app.chats.push(Chat::new(chat.into(), "Book club".into()));
    // An earlier request's answer is not the one the window waits for.
    app.apply_backend_event(
        Event::GroupCreated {
            request: request.wrapping_sub(1),
            result: Ok(Created {
                chat: chat.into(),
                unadded: Vec::new(),
            }),
        },
        true,
    );
    assert!(app.new_group.is_some());
    app.apply_backend_event(
        Event::GroupCreated {
            request,
            result: Ok(Created {
                chat: chat.into(),
                unadded: vec![grace.into()],
            }),
        },
        true,
    );
    assert_eq!(app.dialog, None);
    assert!(app.new_group.is_none());
    assert!(
        app.actions
            .iter()
            .any(|action| matches!(action, Action::OpenChat(id) if id == chat))
    );
    assert!(app.toasts.iter().any(|toast| toast.message
        == "Grace Hopper could not be added to the group. Their privacy settings may not allow it."));

    // Back out of naming and choosing; letting the last one go leaves too.
    app.apply(Action::ShowDialog(Dialog::NewChat), &ctx);
    assert!(app.new_group.is_none(), "a new dialog starts fresh");
    app.new_group = Some(Draft::default());
    app.apply(Action::ToggleNewGroupMember(ada.into()), &ctx);
    app.apply(Action::ToggleNewGroupMember(ada.into()), &ctx);
    assert!(app.new_group.is_none());
}

#[test]
fn a_swiped_archive_offers_undo_and_undo_brings_the_chat_back() {
    let mut app = app();
    let ctx = egui::Context::default();
    let (backend, _commands) = Backend::recording();
    app.backend = backend;
    let chat = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    app.chats.push(chat.clone());
    let actions = crate::ui::swipe::actions(
        &mut app,
        crate::settings::SwipeAction::ToggleArchive,
        &chat,
        None,
    );
    for action in actions {
        app.apply(action, &ctx);
    }
    assert!(app.chat("1@s.whatsapp.net").unwrap().archived);
    let toast = app.toasts.last().unwrap();
    assert_eq!(toast.message, "Ada archived");
    for action in toast.undo.clone() {
        app.apply(action, &ctx);
    }
    assert!(!app.chat("1@s.whatsapp.net").unwrap().archived);
    // Opening a chat is not a change to undo.
    let open = crate::ui::swipe::actions(
        &mut app,
        crate::settings::SwipeAction::OpenChat,
        &chat,
        None,
    );
    assert!(
        !open
            .iter()
            .any(|action| matches!(action, Action::ToastUndo { .. }))
    );
}

#[test]
fn a_fourth_pin_is_refused_like_on_the_phone() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    for index in 0..5 {
        let mut chat = Chat::new(format!("{index}@s.whatsapp.net"), format!("Chat {index}"));
        chat.pinned = index < 3;
        chat.archived = index == 4;
        app.chats.push(chat);
    }
    app.apply(
        Action::SetPinned("3@s.whatsapp.net".into(), true),
        &egui::Context::default(),
    );
    assert!(!app.chat("3@s.whatsapp.net").unwrap().pinned);
    assert!(commands.try_recv().is_err());
    app.apply(
        Action::SetPinned("0@s.whatsapp.net".into(), false),
        &egui::Context::default(),
    );
    app.apply(
        Action::SetPinned("3@s.whatsapp.net".into(), true),
        &egui::Context::default(),
    );
    assert!(app.chat("3@s.whatsapp.net").unwrap().pinned);
}

#[test]
fn a_fourth_pinned_message_is_refused_here() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net".to_owned();
    app.pins.insert(
        chat.clone(),
        ["a".to_owned(), "b".to_owned(), "c".to_owned()]
            .into_iter()
            .collect(),
    );
    app.chat_pins.insert(
        chat.clone(),
        vec![
            pinned_row(&chat, "a"),
            pinned_row(&chat, "b"),
            pinned_row(&chat, "c"),
        ],
    );
    app.apply(
        Action::SetMessagePinned {
            chat: chat.clone(),
            message: "d".into(),
            pinned: true,
            duration: crate::model::PinFor::Week,
        },
        &ctx,
    );
    assert!(
        !matches!(commands.try_recv(), Ok(Command::SetMessagePinned { .. })),
        "a fourth pin never reaches the phone"
    );
    assert!(
        app.toasts
            .iter()
            .any(|toast| toast.message.contains("three pinned messages")),
        "and the window says why"
    );
    app.apply(
        Action::SetMessagePinned {
            chat,
            message: "a".into(),
            pinned: false,
            duration: crate::model::PinFor::Week,
        },
        &ctx,
    );
    assert!(
        matches!(
            commands.try_recv(),
            Ok(Command::SetMessagePinned { pinned: false, .. })
        ),
        "unpinning always goes through"
    );
}

/// The banner reads a cache, so a delete, a clear or a lock has to take
/// the pinned words off it: the archive join would no longer return them.
#[test]
fn a_deleted_message_takes_its_pin_off_the_banner() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Fixture".into()));
    app.chat_pins
        .insert(chat.into(), vec![pinned_row(chat, "m1")]);
    app.pins
        .insert(chat.into(), ["m1".to_owned()].into_iter().collect());

    events
        .send(Event::MessageDeleted {
            chat: chat.into(),
            id: "m1".into(),
        })
        .unwrap();
    app.handle_events();

    assert!(app.chat_pins.get(chat).is_some_and(Vec::is_empty));
    assert!(app.pins.get(chat).is_some_and(HashSet::is_empty));
}

#[test]
fn clearing_a_chat_drops_its_pins() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Fixture".into()));
    app.chat_pins
        .insert(chat.into(), vec![pinned_row(chat, "m1")]);

    events
        .send(Event::ChatCleared {
            chat: chat.into(),
            through: 100,
        })
        .unwrap();
    app.handle_events();

    assert!(!app.chat_pins.contains_key(chat), "the pins went with it");
}

#[test]
fn a_locked_chat_keeps_none_of_its_pins_on_screen() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Fixture".into()));
    app.chat_pins
        .insert(chat.into(), vec![pinned_row(chat, "m1")]);
    app.pins
        .insert(chat.into(), ["m1".to_owned()].into_iter().collect());

    let mut locked = Chat::new(chat.into(), "Fixture".into());
    locked.locked = true;
    events.send(Event::ChatUpdated(Box::new(locked))).unwrap();
    app.handle_events();

    assert!(!app.chat_pins.contains_key(chat));
    assert!(!app.pins.contains_key(chat));
}

#[test]
fn an_expired_pin_does_not_count_toward_the_cap() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let chat = "1@s.whatsapp.net".to_owned();
    let mut rows = vec![
        pinned_row(&chat, "a"),
        pinned_row(&chat, "b"),
        pinned_row(&chat, "c"),
    ];
    for row in &mut rows {
        row.expires_at = 1;
    }
    app.pins.insert(
        chat.clone(),
        ["a".to_owned(), "b".to_owned(), "c".to_owned()]
            .into_iter()
            .collect(),
    );
    app.chat_pins.insert(chat.clone(), rows);
    app.apply(
        Action::SetMessagePinned {
            chat,
            message: "d".into(),
            pinned: true,
            duration: crate::model::PinFor::Week,
        },
        &egui::Context::default(),
    );
    assert!(
        matches!(
            commands.try_recv(),
            Ok(Command::SetMessagePinned { pinned: true, .. })
        ),
        "expired rows leave a free slot"
    );
}

#[test]
fn a_revoked_message_leaves_the_pin_banner() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Fixture".into()));
    app.chat_pins
        .insert(chat.into(), vec![pinned_row(chat, "m1")]);
    app.pins
        .insert(chat.into(), ["m1".to_owned()].into_iter().collect());
    let mut message = message(chat, "m1", 1);
    message.content = Content::Revoked;
    events
        .send(Event::MessageUpdated(Box::new(message)))
        .unwrap();
    app.handle_events();
    assert!(app.chat_pins.get(chat).is_some_and(Vec::is_empty));
    assert!(app.pins.get(chat).is_some_and(HashSet::is_empty));
}

#[test]
fn a_worker_pin_refusal_uses_the_reader_language() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    app.locale = crate::i18n::Locale::Spanish;
    events
        .send(Event::Error(
            "This chat already has three pinned messages".into(),
        ))
        .unwrap();
    app.handle_events();
    assert!(
        app.toasts
            .iter()
            .any(|toast| toast.message.contains("fijados")),
        "the toast is translated"
    );
}

/// A pin that expires while the chat is closed leaves the line when it is
/// opened again, so the read is asked for on every open.
#[test]
fn opening_a_chat_reads_its_pins_again() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Fixture".into()));

    app.open_chat(chat.into());

    let mut asked = false;
    while let Ok(command) = commands.try_recv() {
        if matches!(command, Command::LoadPins(id) if id == chat) {
            asked = true;
        }
    }
    assert!(asked, "the pins are read when the chat opens");
}

/// One pinned row, as the archive hands it over.
fn pinned_row(chat: &str, id: &str) -> crate::archive::Pinned {
    crate::archive::Pinned {
        chat: chat.to_owned(),
        id: id.to_owned(),
        pinned_at: 1,
        expires_at: i64::MAX,
        text: format!("message {id}"),
        from_me: false,
        sent_at: 1,
        pinner: crate::archive::Pinner {
            by_me: true,
            sender: String::new(),
        },
    }
}

#[test]
fn whatsapp_plus_raises_the_pin_limit() {
    let mut app = app();
    let (backend, _commands) = Backend::recording();
    app.backend = backend;
    for index in 0..4 {
        let mut chat = Chat::new(format!("{index}@s.whatsapp.net"), format!("Chat {index}"));
        chat.pinned = index < 3;
        app.chats.push(chat);
    }
    app.pin_limit = crate::backend::PLUS_PINNED_CHATS;
    app.apply(
        Action::SetPinned("3@s.whatsapp.net".into(), true),
        &egui::Context::default(),
    );
    assert!(app.chat("3@s.whatsapp.net").unwrap().pinned);
}

#[test]
fn presence_follows_focus_and_the_hidden_window() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let mut reported = || {
        std::iter::from_fn(|| commands.try_recv().ok())
            .filter_map(|command| match command {
                Command::SetOnline(online) => Some(online),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    app.window_focused = true;
    app.report_presence();
    app.report_presence();
    assert_eq!(reported(), [true]);
    app.window_gone();
    app.report_presence();
    assert_eq!(reported(), [false]);
    // Focus left over from a window callback does not count while hidden.
    app.window_focused = true;
    app.report_presence();
    assert!(reported().is_empty());
}

#[test]
fn presence_goes_offline_while_the_display_is_off() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    app.window_focused = true;
    app.report_presence();
    assert!(matches!(commands.try_recv(), Ok(Command::SetOnline(true))));

    app.power.set_conditions(fastframe_power::Conditions {
        display_off: true,
        ..Default::default()
    });
    app.report_presence();
    assert!(matches!(commands.try_recv(), Ok(Command::SetOnline(false))));

    app.power.set_conditions(Default::default());
    app.report_presence();
    assert!(matches!(commands.try_recv(), Ok(Command::SetOnline(true))));
    assert!(commands.try_recv().is_err());
}

#[test]
fn a_deleted_chat_leaves_only_after_the_phone_confirmed_it() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let chat = "peer@s.whatsapp.net";
    let other = "friend@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));
    app.chats.push(Chat::new(other.into(), "Friend".into()));
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![message(chat, "m1", 100)], false);
    app.drafts.insert(chat.into(), "half-written".into());
    app.open_chat = Some(chat.into());
    app.settings.last_chat = Some(chat.into());
    app.unread_kept.insert(chat.into());
    app.scroll_chat_into_view = Some(chat.into());
    app.search_hits.push(message(chat, "m1", 100));
    app.search_hits.push(message(other, "m2", 100));
    app.info = Some(InfoPanel {
        chat: chat.into(),
        view: InfoView::Overview,
    });
    app.dialog = Some(Dialog::ConfirmClearChat(chat.into()));

    let ctx = egui::Context::default();
    app.apply(Action::DeleteChat(chat.into()), &ctx);

    // Nothing changes here until the phone has deleted the chat too.
    assert!(app.chat(chat).is_some());
    assert!(app.drafts.contains_key(chat));
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, Command::DeleteChat(id) if id == chat))
    );

    let (backend, events) = Backend::detached();
    app.backend = backend;
    events
        .send(Event::ChatRemoved { chat: chat.into() })
        .unwrap();
    app.handle_events();

    assert!(app.chat(chat).is_none());
    assert!(!app.conversations.contains_key(chat));
    // The draft goes with the chat: closing would have kept it, but there
    // is nothing left to send it to.
    assert!(!app.drafts.contains_key(chat));
    assert_eq!(app.open_chat, None);
    // A restart must not try to reopen a chat that is gone.
    assert_eq!(app.settings.last_chat, None);
    // Nothing may keep pointing at a chat that is gone.
    assert!(!app.unread_kept.contains(chat));
    assert_eq!(app.scroll_chat_into_view, None);
    assert!(app.search_hits.iter().all(|hit| hit.chat != chat));
    assert!(app.dialog.is_none());
    assert!(app.info.is_none(), "the panel goes with the chat");
    // Neighbouring chats and their search hits stay.
    assert!(app.chat(other).is_some());
    assert_eq!(app.search_hits.len(), 1);
}

/// A pending delete-message question belongs to one chat. When that chat
/// goes away the message is gone with it, so the question must not stay
/// open over another chat.
#[test]
fn a_removed_chat_closes_its_pending_message_deletion() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, events) = App::headless(AppDirs::under(directory.path()), Settings::default());
    let chat = "peer@s.whatsapp.net";
    let other = "other@s.whatsapp.net";
    for id in [chat, other] {
        app.chats.push(Chat::new(id.into(), "Peer".into()));
    }
    app.dialog = Some(Dialog::ConfirmDeleteMessage {
        chat: other.into(),
        message: "m1".into(),
        for_everyone: true,
    });

    events
        .send(Event::ChatRemoved { chat: chat.into() })
        .unwrap();
    app.handle_events();
    // Another chat's question stays open.
    assert!(app.dialog.is_some());

    events
        .send(Event::ChatRemoved { chat: other.into() })
        .unwrap();
    app.handle_events();
    assert_eq!(app.dialog, None);
}

#[test]
fn a_cleared_chat_keeps_its_row_until_the_phone_confirmed_it() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let chat = "peer@s.whatsapp.net";
    let other = "friend@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![message(chat, "m1", 100)], false);
    app.drafts.insert(chat.into(), "half-written".into());
    app.open_chat = Some(chat.into());
    app.search_hits.push(message(chat, "m1", 100));
    app.search_hits.push(message(other, "m2", 100));

    let ctx = egui::Context::default();
    app.apply(Action::ClearChat(chat.into()), &ctx);

    // Nothing changes here until the phone has cleared the chat too.
    assert!(app.chat(chat).is_some());
    assert_eq!(
        app.conversations.get(chat).map(|open| open.messages.len()),
        Some(1)
    );
    assert!(app.drafts.contains_key(chat));
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| matches!(command, Command::ClearChat(id) if id == chat))
    );

    let (backend, events) = Backend::detached();
    app.backend = backend;
    events
        .send(Event::ChatCleared {
            chat: chat.into(),
            through: 100,
        })
        .unwrap();
    app.handle_events();

    // The chat stays open with nothing left in it, and its draft goes.
    assert!(app.chat(chat).is_some());
    assert_eq!(
        app.conversations.get(chat).map(|open| open.messages.len()),
        Some(0)
    );
    assert!(!app.drafts.contains_key(chat));
    assert_eq!(app.open_chat, Some(chat.into()));
    // Only the cleared chat loses its search hits.
    assert!(app.search_hits.iter().all(|hit| hit.chat != chat));
    assert_eq!(app.search_hits.len(), 1);
}

#[test]
fn clearing_a_chat_preserves_a_surviving_edit_and_other_account_composer() {
    let chat = "peer@s.whatsapp.net";
    for live in [true, false] {
        let mut app = app();
        app.open_chat = Some(chat.into());
        app.composer = "Synthetic edited text".into();
        app.editing = Some("newer".into());
        app.conversations
            .entry(chat.into())
            .or_default()
            .merge(vec![message(chat, "newer", 200)], false);
        app.handle_chat_cleared(chat, 100, live);
        assert_eq!(app.composer, "Synthetic edited text");
        assert_eq!(app.editing.as_deref(), Some("newer"));
    }
    let mut app = app();
    app.open_chat = Some(chat.into());
    app.composer = "Other account draft".into();
    app.handle_chat_cleared(chat, 100, false);
    assert_eq!(app.composer, "Other account draft");
    app.handle_chat_cleared("another@s.whatsapp.net", 100, true);
    assert_eq!(app.composer, "Other account draft");
}

#[test]
fn a_chat_deleted_on_the_phone_disappears_here_too() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, events) = App::headless(AppDirs::under(directory.path()), Settings::default());
    let chat = "peer@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));
    app.open_chat = Some(chat.into());

    events
        .send(Event::ChatRemoved { chat: chat.into() })
        .unwrap();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.background_frame(ui.ctx())
    });
    output.textures_delta.clear();

    assert!(app.chat(chat).is_none());
    assert_eq!(app.open_chat, None);
}

#[test]
fn a_chat_cleared_on_the_phone_keeps_the_chat_but_drops_its_messages() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, events) = App::headless(AppDirs::under(directory.path()), Settings::default());
    let chat = "peer@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Peer".into()));
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![message(chat, "m1", 100)], false);
    app.open_chat = Some(chat.into());
    app.editing = Some("m1".into());
    app.composer = "edited text".into();
    app.reply_to = Some("m1".into());
    app.reaction_target = Some((chat.into(), "m1".into()));
    app.search_hits.push(message(chat, "m1", 100));

    events
        .send(Event::ChatCleared {
            chat: chat.into(),
            through: 100,
        })
        .unwrap();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.background_frame(ui.ctx())
    });
    output.textures_delta.clear();

    assert!(app.chat(chat).is_some());
    let conversation = &app.conversations[chat];
    assert!(conversation.messages.is_empty());
    // Nothing older remains, locally or on the phone, so neither is asked.
    assert!(conversation.complete && conversation.phone_exhausted);
    // Nothing may point at a message that was just removed.
    assert_eq!(app.editing, None);
    assert!(app.composer.is_empty());
    assert_eq!(app.reply_to, None);
    assert_eq!(app.reaction_target, None);
    assert!(app.search_hits.is_empty());
    // The chat itself stays open.
    assert_eq!(app.open_chat.as_deref(), Some(chat));
}

#[test]
fn a_chats_own_wallpaper_overrides_the_accounts_while_it_is_open() {
    let mut app = app();
    let global = std::path::PathBuf::from("wallpaper.png");
    let own = std::path::PathBuf::from("chat-wallpapers/own.png");
    app.account_mut().settings.wallpaper_image = Some(global.clone());
    app.account_mut()
        .settings
        .chat_wallpapers
        .insert("a@s.whatsapp.net".into(), own.clone());
    app.open_chat = Some("a@s.whatsapp.net".into());
    assert_eq!(app.wallpaper_path(), Some(own.as_path()));
    app.open_chat = Some("b@s.whatsapp.net".into());
    assert_eq!(app.wallpaper_path(), Some(global.as_path()));
    app.account_mut().settings.wallpaper_image = None;
    assert_eq!(app.wallpaper_path(), None);
    app.open_chat = Some("a@s.whatsapp.net".into());
    assert_eq!(app.wallpaper_path(), Some(own.as_path()));
}

#[test]
fn a_clicked_notification_leaves_a_locked_chat_shut() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    let mut locked = Chat::new(chat.into(), "Ada".into());
    locked.locked = true;
    app.chats = vec![locked];
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![message(chat, "secret", 1)], false);
    app.notification_opens
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(crate::notify::NotificationTarget {
            account: crate::model::AccountId::first(),
            chat: chat.into(),
            message: Some("secret".into()),
        });

    app.handle_notification_opens();
    app.apply_actions(&ctx);

    assert_eq!(app.open_chat, None);
    assert_eq!(app.scroll_anchor, None);
}

#[test]
fn a_clicked_notification_opens_the_message_it_announced() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.chats = vec![Chat::new(chat.into(), "Ada".into())];
    app.conversations.entry(chat.into()).or_default().merge(
        vec![message(chat, "first", 1), message(chat, "second", 2)],
        false,
    );
    app.notification_opens
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(crate::notify::NotificationTarget {
            account: crate::model::AccountId::first(),
            chat: chat.into(),
            message: Some("second".into()),
        });

    app.handle_notification_opens();
    app.apply_actions(&ctx);

    assert_eq!(
        app.open_chat.as_deref(),
        Some(chat),
        "the click opens its chat"
    );
    assert_eq!(
        app.scroll_anchor.as_deref(),
        Some("second"),
        "and brings the announced message into view"
    );
}

/// Builds a synthetic voice message fixture without reading the user archive.
fn voice(chat: &str, id: &str, timestamp: i64, path: Option<&str>) -> Message {
    let mut row = message(chat, id, timestamp);
    row.content = Content::Audio {
        media: Media {
            mime: "audio/ogg".into(),
            size: 1,
            width: None,
            height: None,
            album: None,
            path: path.map(PathBuf::from),
            state: MediaState::Idle,
        },
        seconds: Some(3),
        voice_note: true,
        waveform: Vec::new(),
    };
    row
}

#[test]
fn a_finished_voice_message_carries_on_with_the_next_unplayed_one() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.chats = vec![Chat::new(chat.into(), "Ada".into())];
    app.open_chat = Some(chat.into());
    app.settings.pause_other_media = true;
    app.conversations.entry(chat.into()).or_default().merge(
        vec![
            voice(chat, "first", 1, Some("first.ogg")),
            voice(chat, "second", 2, None),
        ],
        false,
    );
    app.played_told.insert("first".into());
    app.voice_chat = Some(chat.into());

    app.continue_voice("first");
    assert_eq!(
        app.voice_wanted
            .as_ref()
            .map(|(chat, id, _)| (chat.as_str(), id.as_str())),
        Some((chat, "second")),
        "a clip that is not downloaded yet is fetched first"
    );
    assert!(
        app.wants_quiet(),
        "music stays paused while the next clip downloads"
    );
    app.apply_actions(&ctx);
    assert!(matches!(
        commands.try_recv().unwrap(),
        Command::Download { message, .. } if message == "second"
    ));

    app.handle_media(chat, "second", None, Ok(PathBuf::from("second.ogg")));
    assert!(
        app.actions.iter().any(|action| matches!(
            action,
            Action::PlayVoice { message, .. } if message == "second"
        )),
        "the fetched clip plays when it lands"
    );
    assert!(app.voice_wanted.is_none());
}

#[test]
fn a_voice_run_goes_through_consecutive_unheard_voice_messages() {
    let mut app = app();
    let chat = "1@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    let mut own = voice(chat, "own", 2, None);
    own.from_me = true;
    let mut song = voice(chat, "song", 6, None);
    if let Content::Audio { voice_note, .. } = &mut song.content {
        *voice_note = false;
    }
    app.conversations.entry(chat.into()).or_default().merge(
        vec![
            voice(chat, "played", 1, None),
            own,
            voice(chat, "heard", 3, None),
            voice(chat, "waiting", 4, None),
            message(chat, "text", 5),
            voice(chat, "after text", 6, None),
            song,
            voice(chat, "after song", 7, None),
        ],
        false,
    );
    app.played_told.insert("played".into());
    app.played_told.insert("heard".into());

    assert_eq!(
        app.next_voice_after(chat, "played").as_deref(),
        Some("waiting"),
        "own voice messages and those already heard are passed over"
    );
    assert_eq!(
        app.next_voice_after(chat, "waiting"),
        None,
        "a message in between ends the run"
    );
    assert_eq!(
        app.next_voice_after(chat, "after text"),
        None,
        "an audio file ends the run"
    );
    assert_eq!(
        app.next_voice_after(chat, "song"),
        None,
        "an audio file does not start one"
    );
}

#[test]
fn leaving_the_chat_or_playing_a_video_ends_a_voice_run() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    let other = "2@s.whatsapp.net";
    app.chats = vec![
        Chat::new(chat.into(), "Ada".into()),
        Chat::new(other.into(), "Bob".into()),
    ];
    app.conversations.entry(chat.into()).or_default().merge(
        vec![
            voice(chat, "first", 1, Some("first.ogg")),
            voice(chat, "second", 2, Some("second.ogg")),
            voice(chat, "third", 3, None),
        ],
        false,
    );
    app.open_chat = Some(chat.into());
    app.voice_chat = Some(chat.into());
    app.voice_wanted = Some((chat.into(), "third".into(), Instant::now()));

    app.open_chat(other.into());
    app.open_chat(chat.into());
    assert!(app.voice_wanted.is_none(), "a pending clip is dropped");
    app.continue_voice("first");
    assert!(
        app.actions.is_empty(),
        "a clip from before does not carry on"
    );
    app.handle_media(chat, "third", None, Ok(PathBuf::from("third.ogg")));
    assert!(app.actions.is_empty(), "nor does one that lands later");

    app.voice_chat = Some(chat.into());
    app.voice_wanted = Some((chat.into(), "third".into(), Instant::now()));
    app.actions
        .push(Action::PlayVideoWhenDownloaded("video".into()));
    app.apply_actions(&ctx);
    assert!(app.voice_wanted.is_none() && app.voice_chat.is_none());
}

#[test]
fn a_failed_download_ends_the_wait_for_the_next_voice_message() {
    let mut app = app();
    let chat = "1@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.settings.pause_other_media = true;
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![voice(chat, "next", 1, None)], false);
    app.voice_wanted = Some((chat.into(), "next".into(), Instant::now()));
    app.handle_media(chat, "next", None, Err("404".into()));
    assert!(app.voice_wanted.is_none());
    assert!(!app.wants_quiet(), "music resumes");

    app.voice_wanted = Some((
        chat.into(),
        "next".into(),
        Instant::now() - VOICE_FETCH_HOLD,
    ));
    assert!(
        !app.wants_quiet(),
        "a download that takes too long does not keep music paused"
    );
}

fn message(chat: &str, id: &str, timestamp: i64) -> Message {
    Message {
        id: id.into(),
        chat: chat.into(),
        sender: chat.into(),
        sender_name: None,
        from_me: false,
        timestamp,
        content: Content::text(id),
        status: Delivery::None,
        delivered_at: None,
        read_at: None,
        quoted: None,
        reactions: Vec::new(),
        history_order: None,
        edited: false,
        mentions: Vec::new(),
        forwarded: false,
        thumbnail: None,
    }
}

/// Settings measures the account's media cache as it opens; Clear empties
/// that account's cache, and the files on screen that lived there are
/// forgotten so they download again. An older measurement is dropped.
#[test]
fn the_media_cache_is_measured_in_settings_and_cleared_for_its_account() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.apply(Action::Open(Page::Settings), &ctx);
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    let Some(asked) = sent.iter().find_map(|command| match command {
        Command::LoadStorageStats { token } => Some(*token),
        _ => None,
    }) else {
        panic!("opening Settings measures the cache: {sent:?}");
    };
    let cache = app.account().dirs.media_cache_dir();
    let chat = "fixture@s.whatsapp.net";
    let mut photo = message(chat, "photo", 1);
    photo.content = Content::Image {
        caption: None,
        motion: None,
        media: Media {
            mime: "image/jpeg".into(),
            size: 1,
            width: None,
            height: None,
            album: None,
            path: Some(cache.join("photo.jpg")),
            state: MediaState::Idle,
        },
    };
    app.conversations
        .entry(chat.into())
        .or_default()
        .messages
        .push(photo);
    let id = app.account().id.clone();
    app.apply(Action::ClearMediaCache(id), &ctx);
    assert!(app.storage_clearing);
    let token = match commands.try_recv() {
        Ok(Command::ClearMediaCache { token }) => token,
        other => panic!("the account's backend empties its cache: {other:?}"),
    };
    assert!(token > asked);
    // The measurement asked for before the clear arrives late and is dropped.
    let stats = |images| crate::model::StorageStats {
        images,
        image_bytes: images,
        ..Default::default()
    };
    for (stats, token, cleared) in [(stats(5), asked, false), (stats(0), token, true)] {
        events
            .send(Event::StorageStats {
                stats: Some(stats),
                token,
                cleared,
            })
            .unwrap();
    }
    app.handle_events();
    assert_eq!(app.storage_stats, Some(stats(0)));
    assert!(!app.storage_clearing);
    let shown = &app.conversations[chat].messages[0];
    assert_eq!(shown.content.media().unwrap().path, None);
}

/// Checks that incoming replacements retain local downloaded media paths and transfer state.
#[test]
fn merge_keeps_a_downloaded_medias_path_and_state() {
    let mut conversation = Conversation::default();
    let chat = "fixture@s.whatsapp.net";
    let image = |path: Option<PathBuf>, state: MediaState| Message {
        content: Content::Image {
            motion: None,
            caption: None,
            media: Media {
                mime: "image/jpeg".into(),
                size: 100,
                width: None,
                height: None,
                album: None,
                path,
                state,
            },
        },
        ..message(chat, "picture", 1)
    };
    conversation.merge(vec![image(None, MediaState::Idle)], false);
    // A download lands, then is marked failed after the fact.
    let downloaded = PathBuf::from("/tmp/picture.jpg");
    if let Some(media) = conversation
        .message_mut("picture")
        .expect("loaded")
        .content
        .media_mut()
    {
        media.path = Some(downloaded.clone());
        media.state = MediaState::Failed("gone".into());
    }
    // A reload delivers the same message freshly classified, without the
    // local path or the runtime state.
    conversation.merge(vec![image(None, MediaState::Idle)], false);
    conversation.merge(vec![image(None, MediaState::Idle)], true);
    let media = conversation
        .message("picture")
        .and_then(|message| message.content.media().cloned())
        .expect("still present");
    assert_eq!(media.path, Some(downloaded));
    assert_eq!(media.state, MediaState::Failed("gone".into()));
    // A copy with its own path replaces the in-memory one.
    let relocated = PathBuf::from("/elsewhere/picture.jpg");
    conversation.merge(
        vec![image(Some(relocated.clone()), MediaState::Idle)],
        false,
    );
    let media = conversation
        .message("picture")
        .and_then(|message| message.content.media().cloned())
        .expect("still present");
    assert_eq!(media.path, Some(relocated));
    assert_eq!(media.state, MediaState::Idle);
}

/// Checks that clicking a pending video note resumes playback only after its download arrives.
#[test]
fn a_video_note_clicked_before_download_plays_once_it_arrives() {
    let mut app = app();
    app.video.silence();
    let chat = "fixture@s.whatsapp.net";
    let mut clip = message(chat, "clip", 1);
    clip.content = Content::Video {
        caption: None,
        media: Media {
            mime: "video/mp4".into(),
            size: 100,
            width: None,
            height: None,
            album: None,
            path: None,
            state: MediaState::Idle,
        },
        seconds: Some(3),
        gif: false,
        note: true,
    };
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![clip], false);
    app.open_chat = Some(chat.into());
    let ctx = egui::Context::default();
    app.apply(Action::PlayVideoWhenDownloaded("clip".into()), &ctx);
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let path = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/video/sample.mp4"
    ));
    events
        .send(Event::Media {
            card: None,
            chat: chat.into(),
            message: "clip".into(),
            result: Ok(path.clone()),
        })
        .unwrap();
    app.handle_events();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    app.apply_actions(&ctx);
    assert_eq!(app.video.message(), Some("clip"));
    // A round video message is played like a voice message.
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::MarkPlayed { message, .. }) if message == "clip"
    ));
    // Leaving the chat stops it.
    app.open_chat = None;
    app.tick_video(&ctx);
    assert!(app.video.message().is_none());
}

/// Choosing a font saves the choice and installs it at once.
#[test]
fn choosing_a_font_saves_and_applies_it() {
    use crate::settings::FontChoice;
    let mut app = app();
    let ctx = egui::Context::default();
    app.attach(&ctx);
    assert_eq!(app.settings.font, FontChoice::PlusJakartaSans);
    app.apply(Action::SetFont(FontChoice::Inter), &ctx);
    assert_eq!(app.settings.font, FontChoice::Inter);
    assert!(crate::theme::inter_chosen());
    app.apply(Action::SetFont(FontChoice::System), &ctx);
    assert_eq!(app.settings.font, FontChoice::System);
    assert!(!crate::theme::inter_chosen());
}

/// A video opens in the viewer at a size worth the room, goes back to
/// its message at the bubble's, and does not outlive the chat.
#[test]
fn a_video_covers_the_window_and_goes_back_to_its_message() {
    let mut app = app();
    app.video.silence();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    let ctx = egui::Context::default();
    let path = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/video/sample.mp4"
    ));
    let media = Media {
        album: None,
        mime: "video/mp4".into(),
        size: 1,
        width: None,
        height: None,
        path: Some(path.clone()),
        state: MediaState::Idle,
    };
    app.conversations.entry(chat.into()).or_default().messages = vec![Message {
        content: Content::Video {
            caption: None,
            media,
            seconds: None,
            gif: false,
            note: false,
        },
        ..message(chat, "clip", 1)
    }];
    let bubble = app.video.side();
    let expand = || Action::ExpandVideo {
        message: "clip".into(),
        path: path.clone(),
    };
    let viewing = |app: &App| {
        app.image_preview
            .as_ref()
            .is_some_and(|preview| preview.message() == "clip")
    };

    // Not loaded yet: it starts in the viewer, already at the larger size.
    app.apply(expand(), &ctx);
    assert_eq!(app.video.message(), Some("clip"));
    assert!(viewing(&app) && app.video.is_active());
    assert!(
        app.image_preview
            .as_ref()
            .unwrap()
            .shows_video(&app.viewer_media),
        "a video from its bubble is a clip, whatever the album says"
    );
    assert!(app.video.side() > bubble);

    app.apply(Action::CloseImagePreview, &ctx);
    assert!(app.image_preview.is_none());
    assert_eq!(app.video.side(), bubble);
    assert!(
        app.video.message().is_none(),
        "closing the viewer stops the clip, even one its bubble could show"
    );

    // Playing in its bubble, expanding it keeps it playing in the viewer.
    app.apply(
        Action::PlayVideo {
            message: "clip".into(),
            path: path.clone(),
        },
        &ctx,
    );
    assert!(app.video.is_active());
    app.apply(expand(), &ctx);
    assert!(viewing(&app) && app.video.is_active());

    // Leaving the chat stops the video and takes the viewer down with it.
    app.open_chat = None;
    app.tick_video(&ctx);
    assert!(app.video.message().is_none());
    assert!(app.image_preview.is_none());
    assert_eq!(app.video.side(), bubble);
}

/// A motion photo's clip plays over its photo in the viewer; going back
/// to the photo, or closing the viewer, stops it, since the photo's
/// bubble has no player to take it back.
#[test]
fn a_motion_clip_plays_over_its_photo_and_stops_with_it() {
    let mut app = app();
    app.video.silence();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    let ctx = egui::Context::default();
    let clip = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/video/sample.mp4"
    ));
    let photo = PathBuf::from("/fixture/photo.jpg");
    let media = Media {
        album: None,
        mime: "image/jpeg".into(),
        size: 1,
        width: None,
        height: None,
        path: Some(photo.clone()),
        state: MediaState::Idle,
    };
    app.conversations.entry(chat.into()).or_default().messages = vec![Message {
        content: Content::Image {
            caption: None,
            media,
            motion: Some(crate::model::Motion {
                path: Some(clip.clone()),
                ..Default::default()
            }),
        },
        ..message(chat, "photo", 1)
    }];
    let play = || Action::ExpandVideo {
        message: "photo".into(),
        path: clip.clone(),
    };

    app.apply(play(), &ctx);
    let preview = app.image_preview.as_ref().expect("the viewer opens");
    assert_eq!(preview.message(), "photo", "the photo stays the item");
    assert_eq!(preview.path(), Some(photo.as_path()));
    assert_eq!(preview.motion(), Some(clip.as_path()));
    assert_eq!(app.video.message(), Some("photo"));

    // Back to the photo, which the album does not hold yet.
    app.apply(
        Action::ViewImage {
            card: None,
            message: "photo".into(),
        },
        &ctx,
    );
    let preview = app.image_preview.as_ref().unwrap();
    assert_eq!(preview.motion(), None);
    assert_eq!(preview.path(), Some(photo.as_path()));
    assert!(app.video.message().is_none(), "the clip stops");

    app.apply(play(), &ctx);
    assert_eq!(app.video.message(), Some("photo"));
    app.apply(Action::CloseImagePreview, &ctx);
    assert!(app.video.message().is_none(), "nothing takes the clip back");
}

/// Checks that repeated media clicks do not duplicate an active download command.
#[test]
fn repeated_download_clicks_do_not_queue_more_requests() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let chat = "fixture@s.whatsapp.net";
    let mut attachment = message(chat, "picture", 1);
    attachment.content = Content::Image {
        motion: None,
        caption: None,
        media: Media {
            mime: "image/jpeg".into(),
            size: 100,
            width: None,
            height: None,
            album: None,
            path: None,
            state: MediaState::Idle,
        },
    };
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![attachment], false);
    let ctx = egui::Context::default();
    for _ in 0..2 {
        app.apply(
            Action::Download {
                manual: false,
                card: None,
                chat: chat.into(),
                message: "picture".into(),
            },
            &ctx,
        );
    }
    assert!(matches!(commands.try_recv(), Ok(Command::Download { .. })));
    assert!(commands.try_recv().is_err());
    let (backend, events) = Backend::detached();
    app.backend = backend;
    events
        .send(Event::Media {
            card: None,
            chat: chat.into(),
            message: "picture".into(),
            result: Err("Download timed out".into()),
        })
        .unwrap();
    app.handle_events();
    assert!(matches!(
        app.media_of(chat, "picture").map(|media| &media.state),
        Some(MediaState::Failed(_))
    ));
    assert!(app.toasts.is_empty());
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    app.apply(
        Action::Download {
            manual: true,
            card: None,
            chat: chat.into(),
            message: "picture".into(),
        },
        &ctx,
    );
    assert!(matches!(commands.try_recv(), Ok(Command::Download { .. })));
}

/// The viewer browses the album the archive holds, which reaches older
/// messages than the loaded transcript. Downloading one of those has to
/// reach the worker all the same: it reads the download keys from the
/// archive, so a message that is not in `conversations` is not a reason to
/// drop the request.
#[test]
fn a_download_for_a_message_outside_the_loaded_transcript_reaches_the_worker() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let chat = "fixture@s.whatsapp.net";
    let ctx = egui::Context::default();
    assert!(!app.conversations.contains_key(chat));
    app.apply(
        Action::Download {
            manual: true,
            card: None,
            chat: chat.into(),
            message: "older-picture".into(),
        },
        &ctx,
    );
    assert!(matches!(commands.try_recv(), Ok(Command::Download { .. })));
}

/// Checks that carousel download results update only the requested card.
#[test]
fn carousel_downloads_track_each_card_separately() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let chat = "fixture@s.whatsapp.net";
    let card = || crate::model::InteractiveCard {
        image: Some(Media {
            mime: "image/jpeg".into(),
            size: 100,
            width: None,
            height: None,
            album: None,
            path: None,
            state: MediaState::Idle,
        }),
        ..Default::default()
    };
    let mut carousel = message(chat, "carousel", 1);
    carousel.content = Content::Interactive {
        text: String::new(),
        card: Some(Box::new(crate::model::InteractiveCard {
            carousel: vec![card(), card()],
            ..Default::default()
        })),
    };
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![carousel.clone()], false);
    let images = |app: &App| -> Vec<Media> {
        match &app.conversations[chat].message("carousel").unwrap().content {
            Content::Interactive {
                card: Some(card), ..
            } => card
                .carousel
                .iter()
                .map(|card| card.image.clone().unwrap())
                .collect(),
            _ => Vec::new(),
        }
    };
    let ctx = egui::Context::default();
    app.apply(
        Action::Download {
            manual: true,
            card: Some(1),
            chat: chat.into(),
            message: "carousel".into(),
        },
        &ctx,
    );
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::Download { card: Some(1), .. })
    ));
    let states = |app: &App| {
        images(app)
            .into_iter()
            .map(|media| media.state)
            .collect::<Vec<_>>()
    };
    assert_eq!(states(&app), [MediaState::Idle, MediaState::Downloading]);
    // A worker update carries no download state; the card keeps its own.
    let (backend, events) = Backend::detached();
    app.backend = backend;
    events
        .send(Event::MessageUpdated(Box::new(carousel)))
        .unwrap();
    app.handle_events();
    assert_eq!(states(&app), [MediaState::Idle, MediaState::Downloading]);
    let path = PathBuf::from("/cache/zapfast/media/carousel-card-1.jpg");
    events
        .send(Event::Media {
            card: Some(1),
            chat: chat.into(),
            message: "carousel".into(),
            result: Ok(path.clone()),
        })
        .unwrap();
    app.handle_events();
    let images = images(&app);
    assert_eq!(images[0].path, None);
    assert_eq!(images[1].path, Some(path));
    assert_eq!(images[1].state, MediaState::Idle);
}

/// Builds a synthetic send refusal without accessing the user archive.
fn refused(chat: &str, quoting: Option<&str>, unsent: Unsent, reason: Refusal) -> Event {
    Event::SendRefused {
        chat: chat.into(),
        quoting: quoting.map(crate::model::ReplyTarget::from),
        unsent,
        reason,
    }
}

fn error_toasts(app: &App) -> Vec<String> {
    app.toasts
        .iter()
        .filter(|toast| toast.kind == ToastKind::Error)
        .map(|toast| toast.message.clone())
        .collect()
}

/// Checks that refusing a text send restores both draft text and the original quote target.
#[test]
fn sending_a_message_scrolls_the_chat_list_to_the_top() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, _commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.chats
        .push(Chat::new("other@s.whatsapp.net".into(), "Other".into()));
    app.dialog = Some(Dialog::Forward {
        chat: chat.into(),
        messages: vec!["fixture-message".into()],
    });
    app.forward_recipients = vec!["other@s.whatsapp.net".into()];
    let sends = [
        Action::SendText {
            chat: chat.into(),
            text: "Text fixture".into(),
            quoting: None,
        },
        Action::SendSticker(PathBuf::from("sticker.webp")),
        Action::ShareStickerPack(PathBuf::from("sticker-pack")),
        Action::ConfirmForward,
        Action::CreatePoll {
            chat: chat.into(),
            draft: crate::model::PollDraft {
                question: "Question fixture".into(),
                options: vec!["One".into(), "Two".into()],
                multiple: false,
            },
        },
    ];
    for send in sends {
        let name = format!("{send:?}");
        app.scroll_chats_to_top = false;
        app.apply(send, &ctx);
        assert!(app.scroll_chats_to_top, "{name} scrolls the list up");
    }
}

#[test]
fn sending_under_the_favorites_chip_keeps_the_list_in_place() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, _commands) = Backend::recording();
    app.backend = backend;
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    // Favorites keep the phone's order, so the chat does not move up.
    app.chat_filter = ChatFilter::Favorites;
    app.apply(
        Action::SendText {
            chat: chat.into(),
            text: "Text fixture".into(),
            quoting: None,
        },
        &egui::Context::default(),
    );
    assert!(!app.scroll_chats_to_top);
}

#[test]
fn sending_a_spot_closes_the_dialog_and_a_refusal_brings_it_back() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.dialog = Some(Dialog::SendLocation(chat.into()));
    app.location_draft = "-23.5505, -46.6333".into();
    app.apply(
        Action::SendLocation {
            chat: chat.into(),
            latitude: -23.5505,
            longitude: -46.6333,
            quoting: None,
        },
        &egui::Context::default(),
    );
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert!(sent.iter().any(|command| matches!(command,
        Command::SendLocation { latitude, longitude, .. }
            if *latitude == -23.5505 && *longitude == -46.6333)));
    assert_eq!(app.dialog, None, "the dialog closes over the spot");
    assert!(app.location_draft.is_empty(), "and forgets it");

    // A refusal sends the spot back to the dialog, which is the only place
    // it can be held: the composer takes text.
    events
        .send(refused(
            chat,
            None,
            Unsent::Location {
                latitude: -23.5505,
                longitude: -46.6333,
            },
            Refusal::Offline,
        ))
        .unwrap();
    app.handle_events();
    assert_eq!(app.dialog, Some(Dialog::SendLocation(chat.into())));
    assert_eq!(app.location_draft, "-23.55050, -46.63330");
}

/// A refusal that arrives late never replaces a dialog opened since, and
/// never drops the spot: it goes to the chat's composer or draft as text.
#[test]
fn a_late_location_refusal_keeps_newer_state_and_the_spot() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, _commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let chat = "fixture@s.whatsapp.net";
    let other = "other@s.whatsapp.net";
    let spot = Unsent::Location {
        latitude: -23.5505,
        longitude: -46.6333,
    };

    // The reader opened a second location dialog and typed another spot.
    app.open_chat = Some(chat.into());
    app.dialog = Some(Dialog::SendLocation(chat.into()));
    app.location_draft = "51.5074, -0.1278".into();
    events
        .send(refused(chat, None, spot.clone(), Refusal::Offline))
        .unwrap();
    app.handle_events();
    assert_eq!(app.dialog, Some(Dialog::SendLocation(chat.into())));
    assert_eq!(
        app.location_draft, "51.5074, -0.1278",
        "the newer spot stays"
    );
    assert_eq!(
        app.composer, "-23.55050, -46.63330",
        "the refused one waits"
    );

    // The reader moved to another chat: the spot waits in its own draft.
    app.dialog = None;
    app.composer.clear();
    app.open_chat = Some(other.into());
    events
        .send(refused(chat, None, spot, Refusal::Offline))
        .unwrap();
    app.handle_events();
    assert_eq!(app.dialog, None);
    assert_eq!(
        app.drafts.get(chat).map(String::as_str),
        Some("-23.55050, -46.63330")
    );
}

#[test]
fn a_refused_text_reply_returns_to_the_composer_with_its_reply() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.reply_to = Some("original".into());
    app.apply(
        Action::SendText {
            chat: chat.into(),
            text: "Reply fixture".into(),
            quoting: app.reply_to.clone(),
        },
        &egui::Context::default(),
    );
    assert!(app.reply_to.is_none());
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert!(sent.iter().any(|command| matches!(command,
        Command::SendText { quoting: Some(id), .. } if id.id == "original")));
    events
        .send(refused(
            chat,
            Some("original"),
            Unsent::Text("Reply fixture".into()),
            Refusal::QuoteUnavailable,
        ))
        .unwrap();
    app.handle_events();
    assert_eq!(app.composer, "Reply fixture");
    assert_eq!(
        app.reply_to.as_deref(),
        Some("original"),
        "the reply is re-armed"
    );
    assert!(app.focus_composer);
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::SaveDraft { chat: saved, text } if saved == chat && text == "Reply fixture")),
        "the returned text is a draft again"
    );
    assert!(error_toasts(&app)[0].contains("replying to"));
    // Text typed since is not overwritten by a later refusal.
    app.composer = "Newer draft".into();
    events
        .send(refused(
            chat,
            None,
            Unsent::Text("Older text".into()),
            Refusal::Offline,
        ))
        .unwrap();
    app.handle_events();
    assert_eq!(app.composer, "Newer draft");
    assert!(error_toasts(&app)[1].contains("not connected"));
}

/// Checks that sending a quoted reply preserves the loaded transcript rather than dropping older rows.
#[test]
fn sending_a_reply_keeps_older_messages_in_view() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.at_bottom = false;
    app.scroll_to_bottom = false;

    app.apply(
        Action::SendText {
            chat: chat.into(),
            text: "Reply fixture".into(),
            quoting: Some("older-message".into()),
        },
        &egui::Context::default(),
    );

    assert!(!app.scroll_to_bottom, "the older position stays selected");
    assert!(!app.at_bottom, "sending does not pretend the view moved");
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(
            command,
            Command::SendText { quoting: Some(id), .. } if id.id == "older-message"
        ))
    );

    app.at_bottom = true;
    app.scroll_to_bottom = false;
    app.apply(
        Action::SendText {
            chat: chat.into(),
            text: "Latest fixture".into(),
            quoting: None,
        },
        &egui::Context::default(),
    );

    assert!(
        app.scroll_to_bottom,
        "a reader at the newest edge keeps following outgoing messages"
    );
    assert!(app.at_bottom);
}

/// A reply to one of the 25 newest messages eases down to the end. A
/// reply to anything older, a plain send, or an arrival keeps the place
/// of a reader scrolled up even a few messages; at the end they follow.
#[test]
fn only_the_end_or_a_recent_reply_follows() {
    let mut app = app();
    let (backend, _commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.at_bottom = false;
    app.scroll_to_bottom = false;
    let mut conversation = Conversation::default();
    for index in 0..200 {
        conversation
            .messages
            .push(message(chat, &format!("m{index}"), index));
    }
    conversation.complete = true;
    app.conversations.insert(chat.into(), conversation);
    let send = |app: &mut App, quoting: Option<&str>| {
        app.scroll_page = None;
        app.apply(
            Action::SendText {
                chat: chat.into(),
                text: "Reply fixture".into(),
                quoting: quoting.map(Into::into),
            },
            &ctx,
        );
        app.scroll_page
    };

    assert_eq!(
        send(&mut app, Some("m189")),
        Some(Scroll::Bottom),
        "a reply to a recent message eases to the end"
    );
    assert_eq!(
        send(&mut app, Some("m170")),
        None,
        "a reply beyond the 25 newest keeps the reader's place"
    );
    assert_eq!(
        send(&mut app, Some("missing")),
        None,
        "a reply to a message not loaded keeps the reader's place"
    );
    assert_eq!(send(&mut app, None), None, "a send from above stays put");
    assert!(!app.scroll_to_bottom);

    let arrive = |app: &mut App, id: &str| {
        app.scroll_page = None;
        app.scroll_to_bottom = false;
        events
            .send(Event::Messages {
                chat: chat.into(),
                messages: vec![message(chat, id, 1_000)],
                older: false,
                complete: true,
            })
            .unwrap();
        app.handle_events();
        app.scroll_page.is_some() || app.scroll_to_bottom
    };
    assert!(
        !arrive(&mut app, "new-1"),
        "a reader scrolled up is not pulled away"
    );
    app.at_bottom = true;
    assert!(arrive(&mut app, "new-2"), "a reader at the end follows");
}

#[test]
fn a_refused_text_for_another_chat_becomes_its_draft() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    app.open_chat = Some("other@s.whatsapp.net".into());
    app.composer = "Other chat's text".into();
    let chat = "fixture@s.whatsapp.net";
    events
        .send(refused(
            chat,
            Some("original"),
            Unsent::Text("Reply fixture".into()),
            Refusal::QuoteUnavailable,
        ))
        .unwrap();
    app.handle_events();
    assert_eq!(app.composer, "Other chat's text");
    assert!(
        app.reply_to.is_none(),
        "no reply is armed in the wrong chat"
    );
    assert_eq!(
        app.drafts.get(chat).map(String::as_str),
        Some("Reply fixture")
    );
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::SaveDraft { chat: saved, text } if saved == chat && text == "Reply fixture"))
    );
    // A draft the chat already has is kept.
    events
        .send(refused(
            chat,
            None,
            Unsent::Text("Later text".into()),
            Refusal::Offline,
        ))
        .unwrap();
    app.handle_events();
    assert_eq!(
        app.drafts.get(chat).map(String::as_str),
        Some("Reply fixture")
    );
}

/// Checks that attachment and GIF refusals restore the same quote alongside their unsent media.
#[test]
/// Attachment and GIF sends preserve replies and restore their drafts when refused.
fn attachments_and_gifs_carry_the_reply_and_come_back_when_refused() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.reply_to = Some("original".into());
    app.stage(Pending::Picture {
        width: 1,
        height: 1,
        rgba: std::sync::Arc::new(vec![1, 2, 3, 4]),
        texture: None,
    });
    app.stage(Pending::File("/fixture/a.pdf".into()));
    app.apply(
        Action::SendPending {
            account: app.account().id.clone(),
            mentions: app.composer_mentions.clone(),
            chat: chat.into(),
            caption: "Caption fixture".into(),
        },
        &ctx,
    );
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    // Only the first attachment, which carries the caption, is the reply.
    assert!(matches!(
        sent.as_slice(),
        [
            Command::SaveDraft { text, .. },
            Command::SendImage { quoting: Some(id), caption: Some(_), .. },
            Command::SendFiles { quoting: None, caption: None, .. },
        ] if id.id == "original" && text.is_empty()
    ));
    assert!(app.reply_to.is_none());
    assert!(app.pending.is_empty());
    app.reply_to = Some("original".into());
    app.apply(
        Action::SendGif(Gif {
            id: "fixture".into(),
            still: None,
            mp4: "https://example.invalid/fixture.mp4".into(),
            width: 2,
            height: 2,
        }),
        &ctx,
    );
    assert!(app.reply_to.is_none());
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::SendGif { quoting: Some(id), .. } if id.id == "original"))
    );
    // Refused attachments return to the composer with their caption.
    for unsent in [
        Unsent::Image {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 4],
            view_once: false,
            caption: Some("Caption fixture".into()),
        },
        Unsent::Files {
            paths: vec!["/fixture/a.pdf".into()],
            documents: false,
            view_once: false,
            caption: None,
        },
        Unsent::Gif,
    ] {
        events
            .send(refused(
                chat,
                Some("original"),
                unsent,
                Refusal::QuoteUnavailable,
            ))
            .unwrap();
    }
    app.handle_events();
    assert!(matches!(
        app.pending.as_slice(),
        [
            Staged { item: Pending::Picture { width: 1, height: 1, .. }, .. },
            Staged { item: Pending::File(path), .. }
        ] if path == std::path::Path::new("/fixture/a.pdf")
    ));
    assert_eq!(app.composer, "Caption fixture");
    assert_eq!(app.reply_to.as_deref(), Some("original"));
    // Repeats of one error share a toast.
    assert_eq!(error_toasts(&app).len(), 1);
}

#[test]
fn a_pasted_photo_can_be_sent_view_once_and_keeps_the_choice_in_its_draft() {
    let directory = tempfile::tempdir().unwrap();
    let mut app = App::headless(AppDirs::under(directory.path()), Settings::default()).0;
    let chat = "fixture@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Fixture".into()));
    app.open_chat(chat.into());
    app.stage(Pending::Picture {
        width: 1,
        height: 1,
        rgba: std::sync::Arc::new(vec![1, 2, 3, 4]),
        texture: None,
    });
    assert!(app.pending_supports_view_once());
    let ctx = egui::Context::default();
    app.apply(Action::SetPendingViewOnce(true), &ctx);
    assert!(app.pending_view_once);

    app.park_composer();
    assert!(app.attachment_drafts[chat].view_once);
    app.restore_composer();
    assert!(app.pending_view_once);

    // Extra attachments cannot silently switch the photo back to normal
    // media. The choice stays until the draft is valid again or disabled.
    app.stage(Pending::File("notes.pdf".into()));
    assert!(app.pending_view_once);
    app.apply(Action::RemovePending(1), &ctx);
    assert!(app.pending_view_once);

    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let account = app.account().id.clone();
    app.send_pending(account, chat.into(), "Caption".into(), Vec::new());
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert!(sent.iter().any(|command| matches!(command,
        Command::SendImage { chat: sent_chat, view_once: true, caption: Some(caption), .. }
            if sent_chat == chat && caption == "Caption")));
    assert!(app.pending.is_empty());
    assert!(!app.pending_view_once);
}

#[test]
fn one_supported_photo_file_can_be_sent_view_once() {
    let directory = tempfile::tempdir().unwrap();
    let mut app = App::headless(AppDirs::under(directory.path()), Settings::default()).0;
    let chat = "fixture@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Fixture".into()));
    app.open_chat(chat.into());
    app.stage(Pending::File("photo.png".into()));
    assert!(app.pending_supports_view_once());
    let ctx = egui::Context::default();
    app.apply(Action::SetPendingViewOnce(true), &ctx);

    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let account = app.account().id.clone();
    app.send_pending(account, chat.into(), String::new(), Vec::new());
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
        Command::SendFiles { paths, documents: false, view_once: true, .. }
            if paths == [PathBuf::from("photo.png")]))
    );
}

#[test]
fn a_refused_view_once_photo_returns_to_its_chat_with_caption_and_quote() {
    for away in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::headless(AppDirs::under(directory.path()), Settings::default()).0;
        let chat = "fixture@s.whatsapp.net";
        let other = "other@s.whatsapp.net";
        app.chats.push(Chat::new(chat.into(), "Fixture".into()));
        app.chats.push(Chat::new(other.into(), "Other".into()));
        app.open_chat(if away { other } else { chat }.into());
        app.send_refused(
            chat.into(),
            Some("original".into()),
            Unsent::Files {
                paths: vec!["photo.png".into()],
                documents: false,
                view_once: true,
                caption: Some("Caption fixture".into()),
            },
            Refusal::Offline,
        );
        if away {
            assert!(app.pending.is_empty());
            assert!(!app.pending_view_once);
            assert!(app.attachment_drafts[chat].view_once);
            app.open_chat(chat.into());
        }
        assert!(app.pending_view_once);
        assert_eq!(app.pending.len(), 1);
        assert_eq!(app.composer, "Caption fixture");
        assert_eq!(app.reply_to.as_deref(), Some("original"));
    }
}

#[test]
fn a_refused_view_once_photo_cannot_be_downgraded_when_new_attachments_exist() {
    for away in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::headless(AppDirs::under(directory.path()), Settings::default()).0;
        let chat = "fixture@s.whatsapp.net";
        let other = "other@s.whatsapp.net";
        app.chats.push(Chat::new(chat.into(), "Fixture".into()));
        app.chats.push(Chat::new(other.into(), "Other".into()));
        app.open_chat(chat.into());
        app.stage(Pending::Document("notes.pdf".into()));
        app.stage(Pending::Document("second.pdf".into()));
        if away {
            app.open_chat(other.into());
        }
        app.send_refused(
            chat.into(),
            None,
            Unsent::Files {
                paths: vec!["photo.png".into()],
                documents: false,
                view_once: true,
                caption: Some("Caption fixture".into()),
            },
            Refusal::Offline,
        );
        if away {
            app.open_chat(chat.into());
        }
        let (backend, mut commands) = Backend::recording();
        app.backend = backend;
        // The view takes the caption before submitting SendPending.
        let caption = std::mem::take(&mut app.composer);
        app.send_pending(app.account().id.clone(), chat.into(), caption, vec![]);
        assert!(
            !std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(
                command,
                Command::SendFiles { .. } | Command::SendImage { .. }
            ))
        );
        assert_eq!(app.pending.len(), 3);
        assert!(app.pending_view_once);
        assert_eq!(app.composer, "Caption fixture");
        assert!(!error_toasts(&app).is_empty());

        // Removing only one extra does not silently clear the choice.
        app.apply(Action::RemovePending(0), &egui::Context::default());
        assert!(app.pending_view_once);
        let caption = std::mem::take(&mut app.composer);
        app.send_pending(app.account().id.clone(), chat.into(), caption, vec![]);
        assert!(
            !std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(
                command,
                Command::SendFiles { .. } | Command::SendImage { .. }
            ))
        );
        assert_eq!(app.composer, "Caption fixture");
        // Once only the original photo remains, it keeps the option.
        app.apply(Action::RemovePending(0), &egui::Context::default());
        let caption = std::mem::take(&mut app.composer);
        app.send_pending(app.account().id.clone(), chat.into(), caption, vec![]);
        assert!(
            std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(
                command,
                Command::SendFiles {
                    view_once: true,
                    ..
                }
            ))
        );
    }
}

#[test]
fn view_once_file_types_match_the_enabled_photo_decoders() {
    for extension in ["jpg", "jpeg", "png", "webp"] {
        let path = PathBuf::from(format!("photo.{extension}"));
        assert!(
            Pending::is_view_once_photo_file(&path),
            "{extension} should be eligible"
        );
    }
    for extension in ["bmp", "tif", "tiff", "gif", "avif", "pdf"] {
        let path = PathBuf::from(format!("attachment.{extension}"));
        assert!(
            !Pending::is_view_once_photo_file(&path),
            "{extension} should not be eligible"
        );
    }
}

/// Checks that an unsent recording remains scoped to its destination and retains its quote.
#[test]
fn picked_documents_are_sent_as_documents_in_the_order_they_were_staged() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.apply(Action::Attach { documents: true }, &ctx);
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::PickFiles { chat: id, documents: true }) if id == chat
    ));
    app.stage(Pending::File("/fixture/a.png".into()));
    events
        .send(Event::Picked {
            chat: chat.into(),
            paths: vec!["/fixture/b.png".into(), "/fixture/c.pdf".into()],
            documents: true,
        })
        .unwrap();
    app.handle_events();
    app.stage(Pending::File("/fixture/d.png".into()));
    let staged: Vec<_> = app.pending.iter().map(|staged| &staged.item).collect();
    assert!(matches!(
        staged.as_slice(),
        [Pending::File(_), Pending::Document(b), Pending::Document(c), Pending::File(_)]
            if b == std::path::Path::new("/fixture/b.png")
                && c == std::path::Path::new("/fixture/c.pdf")
    ));
    app.apply(
        Action::SendPending {
            account: app.account().id.clone(),
            mentions: Vec::new(),
            chat: chat.into(),
            caption: "Caption fixture".into(),
        },
        &ctx,
    );
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            Command::SendFiles {
                paths,
                documents,
                caption,
                ..
            } => Some((paths, documents, caption)),
            _ => None,
        })
        .collect();
    // The caption goes with the first file, and each run keeps its kind.
    assert_eq!(
        sent,
        vec![
            (
                vec![PathBuf::from("/fixture/a.png")],
                false,
                Some("Caption fixture".to_owned())
            ),
            (
                vec![
                    PathBuf::from("/fixture/b.png"),
                    PathBuf::from("/fixture/c.pdf")
                ],
                true,
                None
            ),
            (vec![PathBuf::from("/fixture/d.png")], false, None),
        ]
    );
    // A refused document comes back as a document.
    events
        .send(refused(
            chat,
            None,
            Unsent::Files {
                paths: vec!["/fixture/b.png".into()],
                documents: true,
                view_once: false,
                caption: None,
            },
            Refusal::Offline,
        ))
        .unwrap();
    app.handle_events();
    assert!(matches!(
        app.pending.as_slice(),
        [Staged { item: Pending::Document(path), .. }]
            if path == std::path::Path::new("/fixture/b.png")
    ));
}

/// Each upload names the attachment it was staged as, for its row to fly
/// from that tile; the first carries the caption as typed, and pictures
/// and clips sent together are drawn as one album.
#[test]
fn uploads_carry_the_caption_the_album_and_their_staged_attachment() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, _commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    let first = app.stage(Pending::File("/fixture/a.jpg".into()));
    let second = app.stage(Pending::File("/fixture/b.mp4".into()));
    app.apply(
        Action::SendPending {
            account: app.account().id.clone(),
            mentions: Vec::new(),
            chat: chat.into(),
            caption: "Caption fixture".into(),
        },
        &ctx,
    );
    let album = app.uploads.first().map(|upload| upload.id);
    assert!(album.is_some());
    let uploads: Vec<_> = app
        .uploads
        .iter()
        .map(|upload| (upload.staged, upload.caption.clone(), upload.batch))
        .collect();
    assert_eq!(
        uploads,
        vec![
            (Some(first), Some("Caption fixture".to_owned()), album),
            (Some(second), None, album),
        ]
    );
}

/// An album that arrives a member at a time stays one grid: a member in
/// the archive waits with its message until the last has arrived, and
/// then they all give way to the album's messages together.
#[test]
fn an_album_waits_for_its_last_member_before_its_messages_take_its_place() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, _commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.stage(Pending::File("/fixture/a.jpg".into()));
    app.stage(Pending::File("/fixture/b.jpg".into()));
    app.apply(
        Action::SendPending {
            account: app.account().id.clone(),
            mentions: Vec::new(),
            chat: chat.into(),
            caption: String::new(),
        },
        &ctx,
    );
    let ids: Vec<_> = app.uploads.iter().map(|upload| upload.id).collect();
    assert_eq!(ids.len(), 2);
    events
        .send(Event::UploadEnded {
            chat: chat.into(),
            upload: ids[1],
            message: Some("fixture-second".into()),
        })
        .unwrap();
    app.handle_events();
    let held: Vec<_> = app
        .uploads
        .iter()
        .map(|upload| (upload.id, upload.message.clone()))
        .collect();
    assert_eq!(
        held,
        vec![(ids[0], None), (ids[1], Some("fixture-second".to_owned()))]
    );
    events
        .send(Event::UploadEnded {
            chat: chat.into(),
            upload: ids[0],
            message: Some("fixture-first".into()),
        })
        .unwrap();
    app.handle_events();
    assert!(app.uploads.is_empty());
}

/// Stopping an attachment takes it out of the chat and gives back the
/// caption that went with it, unless something new is typed by then.
#[test]
fn a_stopped_attachment_gives_its_caption_back() {
    for typed in ["", "Something new"] {
        let root = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
        let (backend, _commands, events) = Backend::recording_with_events();
        app.backend = backend;
        let ctx = egui::Context::default();
        let chat = "fixture@s.whatsapp.net";
        app.open_chat = Some(chat.into());
        app.stage(Pending::File("/fixture/a.pdf".into()));
        app.apply(
            Action::SendPending {
                account: app.account().id.clone(),
                mentions: Vec::new(),
                chat: chat.into(),
                caption: "Caption fixture".into(),
            },
            &ctx,
        );
        let upload = app.uploads[0].id;
        app.composer = typed.to_owned();
        events
            .send(Event::UploadCancelled {
                chat: chat.into(),
                upload,
            })
            .unwrap();
        app.handle_events();
        assert!(app.uploads.is_empty());
        let expected = if typed.is_empty() {
            "Caption fixture"
        } else {
            typed
        };
        assert_eq!(app.composer, expected);
    }
}

/// A failed member of an album goes at once; the rest still wait.
#[test]
fn a_failed_album_member_leaves_the_grid_at_once() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, _commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    for name in ["a", "b", "c"] {
        app.stage(Pending::File(format!("/fixture/{name}.jpg").into()));
    }
    app.apply(
        Action::SendPending {
            account: app.account().id.clone(),
            mentions: Vec::new(),
            chat: chat.into(),
            caption: String::new(),
        },
        &ctx,
    );
    let ids: Vec<_> = app.uploads.iter().map(|upload| upload.id).collect();
    assert_eq!(ids.len(), 3);
    app.end_upload(chat, ids[0], Some("fixture-first".into()));
    app.end_upload(chat, ids[1], None);
    let left: Vec<_> = app.uploads.iter().map(|upload| upload.id).collect();
    assert_eq!(left, vec![ids[0], ids[2]]);
    app.end_upload(chat, ids[2], Some("fixture-third".into()));
    assert!(app.uploads.is_empty());
}

#[test]
fn a_crop_that_lands_after_its_attachment_was_removed_is_dropped() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let source = std::path::PathBuf::from("/fixture/photo.png");
    let target = app.stage(Pending::File(source.clone()));
    app.picture_applying.insert(
        target,
        crate::model::PictureOrigin {
            source: crate::model::PictureSource::File(source),
            width: 4,
            height: 4,
            crop: crate::model::PictureCrop::full(4, 4),
            turns: 0,
            marks: Vec::new(),
        },
    );
    // Unstaged while its crop is still being written.
    app.pending.clear();
    app.apply_backend_event(
        Event::PictureEdited {
            target,
            result: Ok(std::path::PathBuf::from("/fixture/edited.jpg")),
        },
        true,
    );
    assert!(app.pending.is_empty(), "nothing was staged back");
    assert!(
        !app.picture_origins.contains_key(&target),
        "and nothing was remembered about it"
    );
}

#[test]
fn a_crop_that_lands_closes_only_the_editor_it_opened() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let first = app.stage(Pending::File("/fixture/one.png".into()));
    let second = app.stage(Pending::File("/fixture/two.png".into()));
    // The first crop has been applied, so its editor is already gone, and
    // the second picture has been opened while its file is written.
    let open = crate::model::PictureEdit::new(
        second,
        crate::model::PictureSource::File("/fixture/two.png".into()),
        12,
        6,
    );
    app.picture_edit = Some(open.clone());
    app.apply_backend_event(
        Event::PictureEdited {
            target: first,
            result: Ok(std::path::PathBuf::from("/fixture/edited.jpg")),
        },
        true,
    );
    assert_eq!(
        app.picture_edit,
        Some(open),
        "the crop that landed threw away the editor the user was in"
    );
    let staged = app.pending.first().expect("the first is still staged");
    assert!(
        matches!(
            &staged.item,
            Pending::File(path) if path == std::path::Path::new("/fixture/edited.jpg")
        ),
        "and the first picture was still replaced by its own crop"
    );
}

#[test]
fn a_size_only_opens_the_cropper_while_it_is_still_being_waited_for() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let target = app.stage(Pending::File("/fixture/photo.png".into()));
    // Waited for, so the answer opens the cropper.
    app.picture_inspecting = Some(target);
    app.apply_backend_event(
        Event::PictureInspected {
            target,
            result: Ok((8, 6)),
        },
        true,
    );
    assert!(
        app.picture_edit.is_some(),
        "the size that was asked for opened the cropper"
    );
    // Cancelled, so a later answer for anything else opens nothing.
    app.picture_edit = None;
    app.picture_inspecting = None;
    app.apply_backend_event(
        Event::PictureInspected {
            target,
            result: Ok((8, 6)),
        },
        true,
    );
    assert!(
        app.picture_edit.is_none(),
        "a size that was no longer wanted reopened the cropper"
    );
}

#[test]
fn a_crop_cannot_land_on_the_attachment_that_took_its_place() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let going = app.stage(Pending::File("/fixture/one.png".into()));
    let staying = std::path::PathBuf::from("/fixture/two.png");
    app.stage(Pending::File(staying.clone()));
    // The first goes, so the second moves up into its place.
    app.pending.remove(0);
    app.apply_backend_event(
        Event::PictureEdited {
            target: going,
            result: Ok(std::path::PathBuf::from("/fixture/edited.jpg")),
        },
        true,
    );
    let staged = app.pending.first().expect("the other one is still staged");
    assert!(
        matches!(&staged.item, Pending::File(path) if *path == staying),
        "the late result did not replace the picture that moved into its place"
    );
}

#[test]
fn a_refused_voice_message_is_sent_again_only_from_its_chat_or_discarded() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, _) = App::headless(AppDirs::under(root.path()), Settings::default());
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "fixture@s.whatsapp.net";
    let other = "other@s.whatsapp.net";
    let clip = vec![0.25; crate::voice::RATE as usize * 2];
    app.open_chat = Some(chat.into());
    events
        .send(refused(
            chat,
            Some("original"),
            Unsent::Voice(clip.clone()),
            Refusal::QuoteUnavailable,
        ))
        .unwrap();
    app.handle_events();
    assert_eq!(app.unsent_voice, Some((chat.to_owned(), clip.clone())));
    assert_eq!(app.reply_to.as_deref(), Some("original"));
    assert!(app.composer.is_empty(), "the composer stays empty");
    // Another chat's Send neither sends nor drops the clip.
    app.open_chat = Some(other.into());
    app.reply_to = None;
    app.apply(Action::SendRecording, &ctx);
    assert!(commands.try_recv().is_err());
    assert!(app.unsent_voice.is_some());
    // Back in its chat, with the reply cancelled, it goes out unquoted
    // because the user chose so.
    app.open_chat = Some(chat.into());
    app.apply(Action::SendRecording, &ctx);
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::SendVoice { chat: sent, samples, quoting: None })
            if sent == chat && samples == clip
    ));
    assert!(app.unsent_voice.is_none());
    // Refused again: sending with the reply armed quotes it, and an active
    // recording is never preempted by the retained clip.
    events
        .send(refused(
            chat,
            Some("original"),
            Unsent::Voice(clip.clone()),
            Refusal::Offline,
        ))
        .unwrap();
    app.handle_events();
    app.recording = Some(crate::audio::Recorder::rehearsal());
    app.apply(Action::SendRecording, &ctx);
    assert!(app.recording.is_none());
    assert!(app.unsent_voice.is_some(), "the retained clip still waits");
    let _ = std::iter::from_fn(|| commands.try_recv().ok()).count();
    app.reply_to = Some("original".into());
    app.apply(Action::SendRecording, &ctx);
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::SendVoice { quoting: Some(id), .. }) if id.id == "original"
    ));
    // Discarding drops it for good.
    events
        .send(refused(chat, None, Unsent::Voice(clip), Refusal::Offline))
        .unwrap();
    app.handle_events();
    app.apply(Action::DiscardUnsentVoice, &ctx);
    assert!(app.unsent_voice.is_none());
    app.apply(Action::SendRecording, &ctx);
    assert!(commands.try_recv().is_err());
}

#[test]
fn replying_while_editing_starts_a_new_message() {
    let mut app = app();
    app.open_chat = Some("fixture@s.whatsapp.net".into());
    app.editing = Some("edited".into());
    app.composer = "Text being edited".into();
    app.apply(Action::Reply("original".into()), &egui::Context::default());
    assert!(app.editing.is_none());
    assert!(
        app.composer.is_empty(),
        "the edit's text is not sent as a reply"
    );
    assert_eq!(app.reply_to.as_deref(), Some("original"));
    assert!(app.focus_composer);
}

/// An app with one chat open, holding a sent message of ours that can
/// still be edited and an older message to reply to, and a draft in the
/// composer that quotes it.
fn app_with_a_draft_and_an_editable_message() -> (
    App,
    tokio::sync::mpsc::UnboundedReceiver<Command>,
    egui::Context,
) {
    let mut app = app();
    let (backend, commands) = Backend::recording();
    app.backend = backend;
    let chat = "draft@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Draft".into()));
    let mut sent = message(chat, "sent", crate::util::now());
    sent.from_me = true;
    sent.content = Content::text("Sent with a typo");
    let quoted = message(chat, "quoted", crate::util::now() - 60);
    app.conversations.insert(
        chat.into(),
        Conversation {
            messages: vec![quoted, sent],
            requested: true,
            ..Default::default()
        },
    );
    app.open_chat = Some(chat.into());
    app.composer = "Half-written draft".into();
    app.reply_to = Some("quoted".into());
    app.stage(Pending::File(PathBuf::from("draft-attachment.pdf")));
    (app, commands, egui::Context::default())
}

fn staged_paths(app: &App) -> Vec<PathBuf> {
    app.pending
        .iter()
        .filter_map(|staged| match &staged.item {
            Pending::File(path) => Some(path.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn sending_an_edit_brings_the_draft_back() {
    let (mut app, mut commands, ctx) = app_with_a_draft_and_an_editable_message();
    app.apply(Action::Edit("sent".into()), &ctx);
    assert_eq!(app.composer, "Sent with a typo");
    assert_eq!(app.reply_to, None, "the edit quotes nothing");
    assert!(app.pending.is_empty(), "the edit goes out as text alone");

    // Send takes the text out of the field, as the composer does.
    let text = std::mem::take(&mut app.composer).replace("typo", "fix");
    app.apply(
        Action::SendText {
            chat: "draft@s.whatsapp.net".into(),
            text,
            quoting: None,
        },
        &ctx,
    );

    assert_eq!(app.editing, None);
    assert_eq!(app.composer, "Half-written draft");
    assert_eq!(app.reply_to.as_deref(), Some("quoted"));
    assert_eq!(staged_paths(&app), [PathBuf::from("draft-attachment.pdf")]);
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert!(
        sent.iter().any(|command| matches!(
            command,
            Command::EditText { id, text, .. } if id == "sent" && text == "Sent with a fix"
        )),
        "the edit is sent: {sent:?}"
    );
    assert!(
        !sent
            .iter()
            .any(|command| matches!(command, Command::SendText { .. })),
        "the draft is not sent with it"
    );
}

#[test]
fn cancelling_an_edit_brings_the_draft_back() {
    let (mut app, _commands, ctx) = app_with_a_draft_and_an_editable_message();
    app.apply(Action::Edit("sent".into()), &ctx);
    app.apply(Action::CancelEdit, &ctx);
    assert_eq!(app.editing, None);
    assert_eq!(app.composer, "Half-written draft");
    assert_eq!(app.reply_to.as_deref(), Some("quoted"));
    assert_eq!(staged_paths(&app), [PathBuf::from("draft-attachment.pdf")]);
}

#[test]
fn editing_another_message_keeps_the_draft_set_aside_first() {
    let (mut app, _commands, ctx) = app_with_a_draft_and_an_editable_message();
    let chat = "draft@s.whatsapp.net";
    let mut second = message(chat, "second", crate::util::now());
    second.from_me = true;
    second.content = Content::text("Another sent message");
    app.conversations
        .get_mut(chat)
        .unwrap()
        .messages
        .push(second);
    app.apply(Action::Edit("sent".into()), &ctx);
    app.apply(Action::Edit("second".into()), &ctx);
    assert_eq!(app.composer, "Another sent message");
    app.apply(Action::CancelEdit, &ctx);
    assert_eq!(app.composer, "Half-written draft");
    assert_eq!(app.reply_to.as_deref(), Some("quoted"));
}

#[test]
fn replying_while_editing_brings_the_draft_back_for_the_reply() {
    let (mut app, _commands, ctx) = app_with_a_draft_and_an_editable_message();
    app.apply(Action::Edit("sent".into()), &ctx);
    app.apply(Action::Reply("sent".into()), &ctx);
    assert_eq!(app.editing, None);
    assert_eq!(app.composer, "Half-written draft");
    assert_eq!(app.reply_to.as_deref(), Some("sent"), "the new reply wins");
    assert_eq!(staged_paths(&app), [PathBuf::from("draft-attachment.pdf")]);
}

#[test]
fn leaving_a_chat_while_editing_keeps_its_draft() {
    let (mut app, _commands, ctx) = app_with_a_draft_and_an_editable_message();
    let chat = "draft@s.whatsapp.net";
    let other = "other@s.whatsapp.net";
    app.chats.push(Chat::new(other.into(), "Other".into()));
    app.apply(Action::Edit("sent".into()), &ctx);
    app.open_chat(other.into());
    assert_eq!(app.editing, None);
    assert!(app.composer.is_empty(), "the other chat has no draft");
    app.open_chat(chat.into());
    assert_eq!(app.composer, "Half-written draft");
    assert_eq!(staged_paths(&app), [PathBuf::from("draft-attachment.pdf")]);

    app.apply(Action::Edit("sent".into()), &ctx);
    app.apply(Action::CloseChat, &ctx);
    assert_eq!(app.editing, None);
    assert_eq!(
        app.drafts.get(chat).map(String::as_str),
        Some("Half-written draft")
    );
}

#[test]
fn deleting_the_message_being_edited_brings_the_draft_back() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, events) = App::headless(AppDirs::under(directory.path()), Settings::default());
    let ctx = egui::Context::default();
    let chat = "draft@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Draft".into()));
    let mut sent = message(chat, "sent", crate::util::now());
    sent.from_me = true;
    sent.content = Content::text("Sent with a typo");
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![sent], false);
    app.open_chat = Some(chat.into());
    app.composer = "Half-written draft".into();
    app.apply(Action::Edit("sent".into()), &ctx);

    events
        .send(Event::ChatCleared {
            chat: chat.into(),
            through: crate::util::now() + 1,
        })
        .unwrap();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.background_frame(ui.ctx())
    });
    output.textures_delta.clear();

    assert_eq!(app.editing, None);
    assert_eq!(app.composer, "Half-written draft");
}

/// Private quotes keep their source identity through chat switches and send refusals.
#[test]
fn private_reply_opens_the_sender_and_preserves_both_drafts() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let group = "12345@g.us";
    let sender = "15550002222@s.whatsapp.net";
    app.chats
        .push(Chat::new(group.into(), "Group fixture".into()));
    let mut original = message(group, "original", 100);
    original.sender = sender.into();
    original.sender_name = Some("Sender fixture".into());
    app.conversations.insert(
        group.into(),
        Conversation {
            messages: vec![original],
            requested: true,
            ..Default::default()
        },
    );
    app.open_chat = Some(group.into());
    app.composer = "Group draft".into();
    app.drafts.insert(sender.into(), "Private draft".into());
    app.apply(
        Action::ReplyPrivately {
            chat: group.into(),
            message: "original".into(),
        },
        &ctx,
    );
    assert_eq!(app.open_chat.as_deref(), Some(sender));
    assert_eq!(app.composer, "Private draft");
    assert_eq!(
        app.drafts.get(group).map(String::as_str),
        Some("Group draft")
    );
    let target = app.reply_to.clone().unwrap();
    assert_eq!(target.id, "original");
    assert_eq!(target.chat.as_deref(), Some(group));
    assert!(app.focus_composer);
    assert!(
        !std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(
            command,
            Command::SendText { .. } | Command::SendFiles { .. } | Command::SendVoice { .. }
        ))
    );
    app.apply(
        Action::SendText {
            chat: sender.into(),
            text: "Private reply".into(),
            quoting: Some(target.clone()),
        },
        &ctx,
    );
    assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
        Command::SendText { chat, quoting: Some(quote), .. } if chat == sender && quote == target
    )));
    app.send_refused(
        sender.into(),
        Some(target.clone()),
        Unsent::Text("Private reply".into()),
        Refusal::QuoteUnavailable,
    );
    assert_eq!(app.reply_to, Some(target.clone()));
    app.open_chat(group.into());
    app.send_refused(
        sender.into(),
        Some(target.clone()),
        Unsent::Text("Returned private reply".into()),
        Refusal::Offline,
    );
    assert!(app.reply_to.is_none());
    app.open_chat(sender.into());
    assert_eq!(app.reply_to, Some(target));
}

/// Late refusals cannot restore a deleted recipient's private quote, text or voice.
#[test]
fn private_reply_refusals_do_not_recreate_deleted_destination_drafts() {
    for voice in [false, true] {
        let mut app = app();
        let (backend, mut commands) = Backend::recording();
        app.backend = backend;
        let ctx = egui::Context::default();
        let group = "12345@g.us";
        let recipient = "15550002222@s.whatsapp.net";
        app.chats
            .push(Chat::new(group.into(), "Group fixture".into()));
        let mut original = message(group, "original", 100);
        original.sender = recipient.into();
        app.conversations
            .entry(group.into())
            .or_default()
            .merge(vec![original], false);
        app.open_chat = Some(group.into());
        app.apply(
            Action::ReplyPrivately {
                chat: group.into(),
                message: "original".into(),
            },
            &ctx,
        );
        let target = app.reply_to.clone().unwrap();
        let unsent = if voice {
            let samples = vec![0.0; 10];
            app.unsent_voice = Some((recipient.into(), samples.clone()));
            app.apply(Action::SendRecording, &ctx);
            Unsent::Voice(samples)
        } else {
            app.apply(
                Action::SendText {
                    chat: recipient.into(),
                    text: "Private draft".into(),
                    quoting: Some(target.clone()),
                },
                &ctx,
            );
            Unsent::Text("Private draft".into())
        };
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            Command::SendText { quoting: Some(quote), .. } | Command::SendVoice { quoting: Some(quote), .. } if quote == target
        )));
        app.forget_chat(recipient);
        app.send_refused(recipient.into(), Some(target), unsent, Refusal::Offline);
        assert!(!app.attachment_drafts.contains_key(recipient));
        assert!(!app.drafts.contains_key(recipient));
        assert!(app.reply_to.is_none());
        assert!(app.unsent_voice.is_none());
        app.chats.push(Chat::new(
            recipient.into(),
            "Recreated recipient fixture".into(),
        ));
        app.open_chat(recipient.into());
        assert!(app.reply_to.is_none());
        assert!(app.composer.is_empty());
        // A new private send in the replacement lifetime still recovers normally.
        app.open_chat(group.into());
        app.apply(
            Action::ReplyPrivately {
                chat: group.into(),
                message: "original".into(),
            },
            &ctx,
        );
        let replacement = app.reply_to.take().unwrap();
        app.send_refused(
            recipient.into(),
            Some(replacement.clone()),
            Unsent::Text("Replacement draft".into()),
            Refusal::Offline,
        );
        assert_eq!(app.reply_to, Some(replacement));
        assert_eq!(app.composer, "Replacement draft");
    }
}

/// A private quote with nothing typed waits in the chat's attachment
/// draft, without making the chat list show a draft.
#[test]
fn a_bare_private_quote_is_kept_without_a_list_draft() {
    let mut app = app();
    let ctx = egui::Context::default();
    let recipient = "15550003333@s.whatsapp.net";
    let other = "15550004444@s.whatsapp.net";
    app.chats
        .push(Chat::new(recipient.into(), "Recipient fixture".into()));
    app.chats
        .push(Chat::new(other.into(), "Other fixture".into()));
    app.open_chat(recipient.into());
    let target = ReplyTarget {
        id: "original".into(),
        chat: Some("12345@g.us".into()),
    };
    app.reply_to = Some(target.clone());
    app.open_chat(other.into());
    assert!(app.reply_to.is_none());
    assert!(!app.has_draft(recipient));
    assert!(app.draft_preview(recipient).is_none());
    app.apply(Action::CloseChat, &ctx);
    app.open_chat(recipient.into());
    assert_eq!(app.reply_to, Some(target));
    assert!(app.pending.is_empty());
}

/// Closing and reopening a recipient restores its private quote, while cancel removes it.
#[test]
fn closing_a_private_reply_preserves_the_quote_until_cancelled() {
    let mut app = app();
    let ctx = egui::Context::default();
    let recipient = "15550001111@s.whatsapp.net";
    app.chats
        .push(Chat::new(recipient.into(), "Recipient fixture".into()));
    app.open_chat(recipient.into());
    let target = ReplyTarget {
        id: "original".into(),
        chat: Some("12345@g.us".into()),
    };
    app.reply_to = Some(target.clone());
    app.composer = "Private draft".into();
    app.apply(Action::CloseChat, &ctx);
    assert!(app.open_chat.is_none());
    assert!(app.reply_to.is_none());
    assert_eq!(
        app.attachment_drafts
            .get(recipient)
            .and_then(|draft| draft.quoting.as_ref()),
        Some(&target)
    );
    app.open_chat(recipient.into());
    assert_eq!(app.reply_to, Some(target));
    assert_eq!(app.composer, "Private draft");
    app.reply_to = None;
    app.apply(Action::CloseChat, &ctx);
    assert!(!app.attachment_drafts.contains_key(recipient));
    app.open_chat(recipient.into());
    assert!(app.reply_to.is_none());
}

/// Leaving or deleting one recipient must not erase another recipient's quote draft.
#[test]
fn leaving_a_chat_preserves_other_private_reply_drafts() {
    for delete in [false, true] {
        let mut app = app();
        let left = "15550001111@s.whatsapp.net";
        let other = "15550002222@s.whatsapp.net";
        let quote = ReplyTarget {
            id: "original".into(),
            chat: Some("12345@g.us".into()),
        };
        app.chats
            .push(Chat::new(left.into(), "Left fixture".into()));
        app.chats
            .push(Chat::new(other.into(), "Other fixture".into()));
        app.open_chat = Some(left.into());
        app.reply_to = Some(quote.clone());
        app.attachment_drafts.insert(
            other.into(),
            AttachmentDraft {
                pending: Vec::new(),
                view_once: false,
                quoting: Some(quote.clone()),
            },
        );
        if delete {
            app.forget_chat(left);
        } else {
            app.leave_chat(left);
        }
        assert!(app.open_chat.is_none());
        assert!(app.reply_to.is_none());
        assert!(!app.attachment_drafts.contains_key(left));
        assert!(app.attachment_drafts.contains_key(other));
        app.open_chat(other.into());
        assert_eq!(app.reply_to, Some(quote));
    }
}

/// Only a visible incoming group message and an accessible sender can start a reply.
#[test]
fn private_reply_ignores_own_deleted_invalid_and_locked_targets() {
    for case in [
        "own",
        "deleted",
        "invalid",
        "locked",
        "locked-source",
        "stale",
    ] {
        let mut app = app();
        let group = "12345@g.us";
        let sender = "15550002222@s.whatsapp.net";
        let mut original = message(group, "original", 100);
        original.sender = sender.into();
        match case {
            "own" => original.from_me = true,
            "deleted" => original.content = Content::Revoked,
            "invalid" => original.sender = group.into(),
            "locked" => {
                let mut chat = Chat::new(sender.into(), "Locked fixture".into());
                chat.locked = true;
                app.chats.push(chat);
            }
            "locked-source" => {
                let mut chat = Chat::new(group.into(), "Locked group fixture".into());
                chat.locked = true;
                app.chats.push(chat);
            }
            _ => {}
        }
        app.open_chat = Some(if case == "stale" { sender } else { group }.into());
        let previous = app.open_chat.clone();
        app.conversations.insert(
            group.into(),
            Conversation {
                messages: vec![original],
                ..Default::default()
            },
        );
        app.apply(
            Action::ReplyPrivately {
                chat: group.into(),
                message: "original".into(),
            },
            &egui::Context::default(),
        );
        assert_eq!(app.open_chat, previous, "{case}");
        assert!(app.reply_to.is_none(), "{case}");
    }
}

/// Cached source content stays hidden after switching out of an authenticated folder.
#[test]
fn private_quote_previews_follow_source_lock_authorization() {
    let mut app = app();
    let group = "12345@g.us";
    let sender = "15550002222@s.whatsapp.net";
    let other = "15550003333@s.whatsapp.net";
    let mut source = Chat::new(group.into(), "Locked group fixture".into());
    source.locked = true;
    app.chats.extend([
        source,
        Chat::new(sender.into(), "Sender fixture".into()),
        Chat::new(other.into(), "Other fixture".into()),
    ]);
    let mut original = message(group, "original", 100);
    original.sender = sender.into();
    app.conversations.insert(
        group.into(),
        Conversation {
            messages: vec![original],
            requested: true,
            ..Default::default()
        },
    );
    app.settings.chat_lock_code_hash = Some("synthetic authenticated verifier".into());
    app.enter_locked_folder();
    app.open_chat = Some(group.into());
    app.apply(
        Action::ReplyPrivately {
            chat: group.into(),
            message: "original".into(),
        },
        &egui::Context::default(),
    );
    assert_eq!(app.open_chat.as_deref(), Some(sender));
    assert!(!app.locked_folder_open());
    let target = app.reply_to.clone().unwrap();
    assert!(app.conversations[group].message(&target).is_some());
    assert!(app.reply_preview(&target, sender).is_none());
    app.open_chat(other.into());
    app.open_chat(sender.into());
    assert_eq!(app.reply_to, Some(target.clone()));
    assert!(app.reply_preview(&target, sender).is_none());
    app.enter_locked_folder();
    assert!(app.reply_preview(&target, sender).is_some());
    app.close_locked_folder();
    assert!(app.reply_preview(&target, sender).is_none());
    let mut unlocked = app.chat(group).unwrap().clone();
    unlocked.locked = false;
    app.handle_chat_updated(unlocked, true);
    assert!(app.reply_preview(&target, sender).is_some());
}

/// Every send preserves hidden private quotes and drafts until their source is authorized.
#[test]
fn hidden_private_quotes_cannot_be_sent_by_any_composer_action() {
    for authorized in [false, true] {
        for kind in 0..7 {
            let mut app = app();
            let (backend, mut commands) = Backend::recording();
            app.backend = backend;
            let group = "12345@g.us";
            let recipient = "15550002222@s.whatsapp.net";
            let mut source = Chat::new(group.into(), "Locked source fixture".into());
            source.locked = true;
            app.chats.extend([
                source,
                Chat::new(recipient.into(), "Recipient fixture".into()),
            ]);
            app.open_chat = Some(recipient.into());
            let target = ReplyTarget {
                id: "original".into(),
                chat: Some(group.into()),
            };
            app.reply_to = Some(target.clone());
            app.settings.chat_lock_code_hash = Some("synthetic authenticated verifier".into());
            if authorized {
                app.enter_locked_folder();
            }
            let action = match kind {
                0 => Action::SendText {
                    chat: recipient.into(),
                    text: "Private draft".into(),
                    quoting: Some(target.clone()),
                },
                1 => {
                    app.stage(Pending::File(PathBuf::from("synthetic-attachment.png")));
                    Action::SendPending {
                        account: app.account().id.clone(),
                        chat: recipient.into(),
                        caption: "Private draft".into(),
                        mentions: Vec::new(),
                    }
                }
                2 => Action::SendSticker(PathBuf::from("synthetic-sticker.webp")),
                3 => Action::SendGif(Gif {
                    id: "fixture".into(),
                    still: None,
                    mp4: "https://example.invalid/fixture.mp4".into(),
                    width: 2,
                    height: 2,
                }),
                4 => {
                    app.unsent_voice = Some((recipient.into(), vec![0.0; 10]));
                    Action::SendRecording
                }
                5 => {
                    app.recording = Some(crate::audio::Recorder::recorded_fixture(vec![
                            0.0;
                            crate::voice::RATE
                                as usize
                        ]));
                    Action::SendRecording
                }
                _ => {
                    app.sticker_draft = Some(crate::model::StickerDraft::picture(
                        PathBuf::from("synthetic-sticker.png"),
                        1,
                        1,
                        false,
                    ));
                    Action::MakeSticker { send: true }
                }
            };
            app.apply(action, &egui::Context::default());
            let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
            if authorized {
                assert!(
                    sent.iter().any(|command| matches!(command,
                        Command::SendText { quoting: Some(quote), .. } |
                        Command::SendFiles { quoting: Some(quote), .. } |
                        Command::SendSticker { quoting: Some(quote), .. } |
                        Command::SendGif { quoting: Some(quote), .. } |
                        Command::MakeSticker { quoting: Some(quote), .. } |
                        Command::SendVoice { quoting: Some(quote), .. } if quote == &target
                    )),
                    "kind {kind}"
                );
                if kind == 6 {
                    assert_eq!(app.reply_to, Some(target));
                } else {
                    assert!(app.reply_to.is_none());
                }
            } else {
                assert!(
                    !sent.iter().any(|command| matches!(
                        command,
                        Command::SendText { .. }
                            | Command::SendFiles { .. }
                            | Command::SendImage { .. }
                            | Command::SendSticker { .. }
                            | Command::SendGif { .. }
                            | Command::SendVoice { .. }
                            | Command::MakeSticker { .. }
                    )),
                    "kind {kind}"
                );
                assert_eq!(app.reply_to, Some(target));
                if kind <= 1 {
                    assert_eq!(app.composer, "Private draft");
                }
                if kind == 1 {
                    assert_eq!(app.pending.len(), 1);
                }
                if (4..=5).contains(&kind) {
                    assert!(app.unsent_voice.is_some());
                    assert!(app.recording.is_none());
                }
            }
        }
    }
}

/// Checks that sticker dispatch consumes and forwards the pending quote exactly once.
#[test]
fn a_loaded_reply_drops_a_pending_one_and_cancel_drops_both() {
    let mut app = app();
    let chat = "fixture@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.conversations.insert(
        chat.into(),
        Conversation {
            messages: vec![message(chat, "here", 10)],
            ..Default::default()
        },
    );
    app.reply_when_loaded = Some((chat.into(), "gone".into()));
    app.apply(Action::Reply("here".into()), &egui::Context::default());
    assert_eq!(app.reply_to.as_deref(), Some("here"));
    assert!(app.reply_when_loaded.is_none());
    app.apply(Action::CancelReply, &egui::Context::default());
    assert!(app.reply_to.is_none());
    assert!(app.reply_when_loaded.is_none());
}

#[test]
fn locking_a_chat_drops_it_from_the_open_starred_list() {
    let mut app = app();
    let chat = "fixture@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.show_starred = true;
    app.starred.push(crate::archive::Starred {
        message: message(chat, "m1", 10),
        starred_at: 10,
    });
    let mut locked = Chat::new(chat.into(), "Ada".into());
    locked.locked = true;
    app.handle_chat_updated(locked, true);
    assert!(app.starred.is_empty());
}

/// Stars synced from the phone arrive in a burst at link time; only a
/// click here that WhatsApp confirmed says so with a toast.
#[test]
fn only_a_confirmed_local_star_toasts() {
    let mut app = app();
    let chat = "fixture@s.whatsapp.net";
    for id in ["m1", "m2", "m3"] {
        app.apply_backend_event(
            Event::StarChanged {
                chat: chat.into(),
                message: id.into(),
                starred: true,
                local: false,
            },
            true,
        );
    }
    assert!(app.toasts.is_empty(), "phone stars stay quiet");
    assert_eq!(app.stars[chat].len(), 3, "but still mark the messages");
    app.apply_backend_event(
        Event::StarChanged {
            chat: chat.into(),
            message: "m4".into(),
            starred: true,
            local: true,
        },
        true,
    );
    assert_eq!(app.toasts.len(), 1);
    assert_eq!(app.toasts[0].message, "Starred");
}

#[test]
fn an_edited_message_replaces_the_open_starred_row() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    app.show_starred = true;
    let chat = "fixture@s.whatsapp.net";
    app.starred.push(crate::archive::Starred {
        message: message(chat, "m1", 10),
        starred_at: 1,
    });
    let mut edited = message(chat, "m1", 11);
    edited.content = Content::text("edited");
    events
        .send(Event::MessageUpdated(Box::new(edited.clone())))
        .unwrap();
    app.handle_events();
    assert_eq!(app.starred[0].message.content, edited.content);
    assert!(
        std::iter::from_fn(|| commands.try_recv().ok())
            .any(|command| { matches!(command, Command::LoadStarred) })
    );
}

#[test]
fn toggling_starred_opens_the_sidebar() {
    let mut app = app();
    app.sidebar_visible = false;
    app.apply(Action::ToggleStarred, &egui::Context::default());
    assert!(app.show_starred);
    assert!(app.sidebar_visible);
}

#[test]
fn sending_a_sticker_consumes_the_pending_reply() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    app.open_chat = Some("fixture@s.whatsapp.net".into());
    app.reply_to = Some("quoted-message".into());

    app.apply(
        Action::SendSticker(std::path::PathBuf::from("sticker.webp")),
        &egui::Context::default(),
    );

    assert!(app.reply_to.is_none());
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::SendSticker {
            chat,
            quoting: Some(id),
            ..
        }) if chat == "fixture@s.whatsapp.net" && id.id == "quoted-message"
    ));
}

#[test]
fn a_sent_sticker_shows_at_once() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    app.open_chat = Some("fixture@s.whatsapp.net".into());
    let ctx = egui::Context::default();

    app.apply(
        Action::SendSticker(std::path::PathBuf::from("sticker.webp")),
        &ctx,
    );

    let [upload] = app.uploads.as_slice() else {
        panic!("one upload expected");
    };
    assert_eq!(upload.kind, crate::model::UploadKind::Sticker);
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::SendSticker { upload: Some(id), .. }) if id == upload.id
    ));
}

/// Checks that oversized attachment clicks are refused before a download command is queued.
#[test]
fn only_a_click_downloads_an_oversized_attachment() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let chat = "peer@s.whatsapp.net";
    let mut attachment = message(chat, "picture", 1);
    attachment.content = Content::Image {
        motion: None,
        caption: None,
        media: Media {
            mime: "image/jpeg".into(),
            size: crate::model::ATTACHMENT_DOWNLOAD_LIMIT + 1,
            width: None,
            height: None,
            album: None,
            path: None,
            state: MediaState::Idle,
        },
    };
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![attachment], false);

    app.apply(
        Action::Download {
            manual: false,
            card: None,
            chat: chat.into(),
            message: "picture".into(),
        },
        &egui::Context::default(),
    );

    assert!(commands.try_recv().is_err());
    assert!(matches!(
        app.media_of(chat, "picture").map(|media| &media.state),
        Some(MediaState::Failed(_))
    ));

    app.apply(
        Action::Download {
            manual: true,
            card: None,
            chat: chat.into(),
            message: "picture".into(),
        },
        &egui::Context::default(),
    );
    assert!(matches!(
        commands.try_recv(),
        Ok(Command::Download { manual: true, .. })
    ));
    assert!(matches!(
        app.media_of(chat, "picture").map(|media| &media.state),
        Some(MediaState::Downloading)
    ));
}

#[test]
fn history_fidelity_reload_repairs_loaded_order_and_content() {
    let mut conversation = Conversation::default();
    conversation.merge(
        vec![message("c", "third", 100), message("c", "first", 100)],
        false,
    );
    let refreshed = [("second", 2), ("first", 1), ("third", 3)]
        .into_iter()
        .map(|(id, order)| Message {
            history_order: Some(order),
            content: Content::text(format!("updated {id}")),
            edited: true,
            ..message("c", id, 100)
        })
        .collect::<Vec<_>>();
    conversation.merge(refreshed.clone(), true);
    conversation.merge(refreshed, true);
    assert_eq!(
        conversation
            .messages
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second", "third"]
    );
    assert!(conversation.messages.iter().all(|m| m.edited));
    assert_eq!(
        conversation.messages[0].content,
        Content::text("updated first")
    );
}

#[test]
fn conversations_merge_pages_without_duplicates() {
    let mut conversation = Conversation::default();
    conversation.merge(vec![message("c", "b", 2), message("c", "c", 3)], false);
    conversation.merge(vec![message("c", "a", 1), message("c", "b", 2)], true);
    let ids: Vec<&str> = conversation
        .messages
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(ids, vec!["a", "b", "c"]);
    conversation.merge(vec![message("c", "c", 3)], false);
    assert_eq!(conversation.messages.len(), 3);
}

#[test]
fn a_restamped_message_moves_to_its_new_place() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let chat = "1@s.whatsapp.net";
    let mut mine = message(chat, "mine", 200);
    mine.from_me = true;
    let restamped = Message {
        timestamp: 120,
        ..mine.clone()
    };
    app.conversations.entry(chat.into()).or_default().merge(
        vec![message(chat, "a", 100), mine, message(chat, "reply", 150)],
        false,
    );
    let ids = |app: &App| {
        app.conversations[chat]
            .messages
            .iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&app), ["a", "reply", "mine"]);
    app.selection = Some((chat.into(), vec!["reply".into(), "mine".into()]));
    // The server's time for our message arrives as an update.
    events
        .send(Event::MessageUpdated(Box::new(restamped)))
        .unwrap();
    app.handle_events();
    assert_eq!(ids(&app), ["a", "mine", "reply"]);
    assert_eq!(
        app.selection.as_ref().map(|(_, ids)| ids.as_slice()),
        Some(["mine".to_owned(), "reply".to_owned()].as_slice()),
        "the selection follows the chat's order"
    );
}

/// Events of a hidden account are checked against that account's chats,
/// so they must not prune the selection the window holds.
#[test]
fn a_hidden_accounts_event_keeps_the_window_selection() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _commands) = two_accounts(directory.path());
    let chat = "15550003333@s.whatsapp.net";
    app.conversations
        .entry(chat.into())
        .or_default()
        .merge(vec![message(chat, "reply", 150)], false);
    app.selection = Some((chat.into(), vec!["reply".into()]));
    app.active = 1;
    app.events_hidden = true;
    app.apply_backend_event(Event::Info("Contact saved".into()), false);
    app.events_hidden = false;
    app.active = 0;
    assert_eq!(
        app.selection,
        Some((chat.into(), vec!["reply".into()])),
        "the window's selection survives another account's event"
    );
}

#[test]
fn a_jump_flash_rises_holds_and_fades_out() {
    assert_eq!(JumpHighlight::strength(-1.0), 0.0);
    assert_eq!(JumpHighlight::strength(0.0), 0.0);
    assert_eq!(JumpHighlight::strength(0.5), 1.0);
    let fading = JumpHighlight::strength(1.5);
    assert!(fading > 0.0 && fading < 1.0, "{fading}");
    assert_eq!(JumpHighlight::strength(JumpHighlight::DURATION), 0.0);
    assert_eq!(JumpHighlight::strength(10.0), 0.0);
}

#[test]
fn quotes_and_search_hits_flash_their_message_until_the_chat_changes() {
    let mut app = app();
    let ctx = egui::Context::default();
    let (ada, bob) = ("1@s.whatsapp.net", "2@s.whatsapp.net");
    for chat in [ada, bob] {
        app.chats.push(Chat::new(chat.into(), "Chat".into()));
        app.conversations.insert(
            chat.into(),
            Conversation {
                requested: true,
                complete: true,
                messages: vec![message(chat, "old", 10)],
                ..Default::default()
            },
        );
    }
    app.apply(
        Action::OpenMessage {
            chat: ada.into(),
            message: "old".into(),
        },
        &ctx,
    );
    assert_eq!(
        app.jump_highlight,
        Some(JumpHighlight::new(ada.into(), "old".into()))
    );
    app.jump_highlight = None;
    app.apply(Action::ScrollTo("old".into()), &ctx);
    assert_eq!(
        app.jump_highlight,
        Some(JumpHighlight::new(ada.into(), "old".into()))
    );
    app.open_chat(bob.into());
    assert_eq!(app.jump_highlight, None);
}

#[test]
fn a_search_hit_opens_its_chat_at_the_message() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    let conversation = Conversation {
        requested: true,
        complete: true,
        messages: vec![message(chat, "old", 10)],
        ..Default::default()
    };
    app.conversations.insert(chat.into(), conversation);
    app.apply(
        Action::OpenMessage {
            chat: chat.into(),
            message: "old".into(),
        },
        &ctx,
    );
    assert_eq!(app.open_chat.as_deref(), Some(chat));
    assert_eq!(app.scroll_anchor.as_deref(), Some("old"));
    assert!(!app.scroll_to_bottom, "aims at the hit, not the end");
}

#[test]
fn ctrl_f_searches_the_open_chat_in_the_pane_and_ctrl_k_the_list() {
    let mut app = app();
    let ctx = egui::Context::default();
    // Without an open chat there is nothing to search inside.
    app.apply(Action::OpenChatSearch, &ctx);
    assert!(!app.chat_search_open);
    app.open_chat = Some("1@s.whatsapp.net".into());
    app.apply(Action::OpenChatSearch, &ctx);
    assert!(app.chat_search_visible());
    assert!(app.focus_chat_search);
    assert!(!app.focus_composer, "the pane's field takes the keyboard");
    // Ctrl+K searches the chat list, and closes the pane.
    app.apply(Action::FocusSearch, &ctx);
    app.apply_actions(&ctx);
    assert!(app.focus_search);
    assert!(!app.chat_search_open);
}

#[test]
fn the_pane_keeps_the_chat_list_search_and_gives_the_composer_back() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.open_chat = Some(chat.into());
    app.search = "list".into();
    app.apply(Action::OpenChatSearch, &ctx);
    assert!(app.chat_search_open);
    assert_eq!(app.search, "list", "the two searches are independent");
    app.search.clear();
    app.apply(Action::ChatSearch("engine".into()), &ctx);
    app.apply(Action::CloseChatSearch, &ctx);
    assert!(!app.chat_search_open);
    assert!(app.chat_search.is_empty());
    assert!(app.focus_composer, "closing hands the keyboard back");
}

#[test]
fn the_pane_lists_only_the_answer_to_the_query_and_day_in_force() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.open_chat = Some(chat.into());
    app.apply(Action::OpenChatSearch, &ctx);
    let searches = |commands: &mut tokio::sync::mpsc::UnboundedReceiver<Command>| {
        std::iter::from_fn(|| commands.try_recv().ok())
            .filter_map(|command| match command {
                Command::SearchChatMessages {
                    query, from, until, ..
                } => Some((query, from.is_some() && until.is_some())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(searches(&mut commands).is_empty(), "nothing to ask yet");
    app.apply(Action::ChatSearch("eng".into()), &ctx);
    app.apply(Action::ChatSearch(" engine ".into()), &ctx);
    assert!(
        searches(&mut commands).is_empty(),
        "the search waits for a pause in typing"
    );
    // Letters typed in quick succession are one search, for the last text.
    app.send_due_searches(&ctx, Instant::now());
    assert_eq!(searches(&mut commands), [("engine".to_owned(), false)]);
    assert!(app.chat_search_pending);
    let hits = |query: &str, from: Option<i64>, until: Option<i64>, ids: &[&str]| Event::ChatHits {
        chat: chat.into(),
        query: query.into(),
        from,
        until,
        messages: ids.iter().map(|id| message(chat, id, 1)).collect(),
        truncated: false,
    };
    // The answer to the query already replaced arrives too late.
    events.send(hits("eng", None, None, &["old"])).unwrap();
    app.handle_events();
    assert!(app.chat_search_hits.is_empty());
    assert!(app.chat_search_pending);
    events
        .send(hits("engine", None, None, &["m1", "m2"]))
        .unwrap();
    app.handle_events();
    assert_eq!(app.chat_search_hits.len(), 2);
    assert!(!app.chat_search_pending);
    // A day narrows the same query, and an answer without it is stale.
    let day = jiff::civil::Date::new(2026, 9, 23).expect("a date");
    app.apply(Action::SetChatSearchDay(Some(day)), &ctx);
    assert_eq!(searches(&mut commands), [("engine".to_owned(), true)]);
    assert_eq!(app.chat_search_day, Some(day));
    assert_eq!(app.chat_search_month, day, "the calendar follows the pick");
    assert!(!app.chat_search_calendar, "picking a day closes it");
    events.send(hits("engine", None, None, &["m3"])).unwrap();
    app.handle_events();
    assert_eq!(app.chat_search_hits.len(), 2, "still the earlier list");
    let (from, until) = app.chat_search_range();
    events.send(hits("engine", from, until, &["m1"])).unwrap();
    app.handle_events();
    assert_eq!(app.chat_search_hits.len(), 1);
    // A day on its own lists that day; with neither, nothing is asked.
    app.apply(Action::ChatSearch(String::new()), &ctx);
    assert_eq!(searches(&mut commands), [(String::new(), true)]);
    app.apply(Action::SetChatSearchDay(None), &ctx);
    assert!(searches(&mut commands).is_empty());
    assert!(app.chat_search_hits.is_empty());
    assert!(!app.chat_search_pending);
    assert_eq!(app.chat_search_range(), (None, None));
}

#[test]
fn a_result_opened_from_the_pane_keeps_the_keyboard_there() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    let conversation = Conversation {
        requested: true,
        complete: true,
        messages: vec![message(chat, "hit", 10)],
        ..Default::default()
    };
    app.conversations.insert(chat.into(), conversation);
    app.apply(Action::OpenChat(chat.into()), &ctx);
    app.apply(Action::OpenChatSearch, &ctx);
    app.apply(Action::ChatSearch("engine".into()), &ctx);
    app.apply(
        Action::OpenMessage {
            chat: chat.into(),
            message: "hit".into(),
        },
        &ctx,
    );
    assert!(app.chat_search_open, "the pane stays open");
    assert_eq!(app.chat_search, "engine", "with its query");
    assert!(!app.focus_composer);
    assert_eq!(
        app.jump_highlight
            .as_ref()
            .map(|jump| jump.message.as_str()),
        Some("hit"),
        "and the result flashes"
    );
    // Another chat's search does not follow the reader there.
    let other = "2@s.whatsapp.net";
    app.chats.push(Chat::new(other.into(), "Bo".into()));
    app.apply(Action::OpenChat(other.into()), &ctx);
    assert!(!app.chat_search_open);
    assert!(app.chat_search.is_empty());
}

#[test]
fn clearing_the_search_clears_its_hits() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.search_hits.push(message("1@s.whatsapp.net", "m", 1));
    app.apply(Action::Search(String::new()), &ctx);
    assert!(app.search_hits.is_empty());
}

/// The listings the info panel asked the worker for: each chat and the
/// request it carries.
fn media_requests(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<Command>,
) -> Vec<(String, u64)> {
    std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            Command::ListChatShared { chat, request } => Some((chat, request)),
            _ => None,
        })
        .collect()
}

/// The worker's answer to `request`, listing `ids` as the pictures of
/// `chat`.
fn media_listing(request: u64, chat: &str, ids: &[&str]) -> Event {
    Event::ChatShared {
        request,
        result: Ok(crate::model::ChatMedia {
            chat: chat.into(),
            media: ids.iter().map(|id| message(chat, id, 1)).collect(),
            ..Default::default()
        }),
    }
}

#[test]
fn the_info_panel_opens_beside_the_chat_and_asks_for_its_media_once() {
    use crate::model::{InfoPanel, InfoView, MediaTab};
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.apply(Action::OpenChat(chat.into()), &ctx);
    app.contact_edit = Some(("Ada".into(), String::new()));
    app.apply(Action::OpenInfo(chat.into()), &ctx);
    assert_eq!(
        app.info,
        Some(InfoPanel {
            chat: chat.into(),
            view: InfoView::Overview,
        })
    );
    assert!(app.info_visible());
    assert!(app.dialog.is_none(), "a panel, not a modal");
    assert!(app.contact_edit.is_none(), "opening starts without an edit");
    assert_eq!(media_requests(&mut commands).len(), 1);
    assert!(app.info_media_pending);
    // Opened again for the same chat, from the header, it asks nothing
    // more and returns to the overview.
    app.apply(Action::ShowInfo(InfoView::Media(MediaTab::Docs)), &ctx);
    assert_eq!(
        app.info.as_ref().map(|info| info.view),
        Some(InfoView::Media(MediaTab::Docs))
    );
    app.apply(Action::OpenInfo(chat.into()), &ctx);
    assert!(media_requests(&mut commands).is_empty());
    assert_eq!(
        app.info.as_ref().map(|info| info.view),
        Some(InfoView::Overview)
    );
}

#[test]
fn the_info_panel_and_the_search_pane_never_show_together() {
    let mut app = app();
    let ctx = egui::Context::default();
    let chat = "1@s.whatsapp.net";
    app.chats.push(Chat::new(chat.into(), "Ada".into()));
    app.apply(Action::OpenChat(chat.into()), &ctx);
    app.apply(Action::OpenInfo(chat.into()), &ctx);
    app.apply(Action::OpenChatSearch, &ctx);
    assert!(app.chat_search_visible());
    assert!(app.info.is_none(), "the pane takes the panel's place");
    app.apply(Action::OpenInfo(chat.into()), &ctx);
    assert!(app.info_visible());
    assert!(!app.chat_search_open, "and the panel the pane's");
}

#[test]
fn the_info_panel_closes_with_a_chat_switch_a_close_or_a_leave() {
    let mut app = app();
    let ctx = egui::Context::default();
    let (ada, bob) = ("1@s.whatsapp.net", "2@s.whatsapp.net");
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    app.chats.push(Chat::new(bob.into(), "Bob".into()));
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    app.apply(Action::OpenChat(ada.into()), &ctx);
    assert!(app.info.is_some(), "the same chat again keeps it");
    app.apply(Action::OpenChat(bob.into()), &ctx);
    assert!(app.info.is_none(), "another chat closes it");
    // A member's panel over a group goes when that member's chat is
    // deleted; every panel goes when the chat under it is closed.
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    app.leave_chat(ada);
    assert!(app.info.is_none());
    assert!(app.open_chat.is_some(), "the chat under it stays open");
    app.apply(Action::OpenInfo(bob.into()), &ctx);
    app.apply(Action::CloseChat, &ctx);
    assert!(app.info.is_none());
}

/// The chat under the panel can go without a close or a switch: the
/// account is unlinked, or the open group is left while a member's panel
/// is showing. The panel goes with it either way.
#[test]
fn the_info_panel_goes_when_the_chat_under_it_goes() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let ctx = egui::Context::default();
    let group = "1-2@g.us";
    let mira = "2@s.whatsapp.net";
    let mut chat = Chat::new(group.into(), "Rust".into());
    chat.participants = vec![mira.into()];
    app.chats.push(chat);
    app.apply(Action::OpenChat(group.into()), &ctx);
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    app.leave_chat(group);
    assert!(app.open_chat.is_none());
    assert!(
        app.info.is_none(),
        "leaving the open group closes a member's panel"
    );
    app.chats.push(Chat::new(group.into(), "Rust".into()));
    app.apply(Action::OpenChat(group.into()), &ctx);
    app.apply(Action::OpenInfo(group.into()), &ctx);
    events.send(Event::Link(LinkStatus::LoggedOut)).unwrap();
    app.handle_events();
    assert!(app.open_chat.is_none());
    assert!(app.info.is_none(), "unlinking closes the panel");
}

/// A locked chat's media stays private: a member's panel opened from an
/// unlocked group shows who they are, not what was shared with them.
#[test]
fn a_locked_members_media_stays_out_of_the_panel() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    let group = "1-2@g.us";
    let mira = "2@s.whatsapp.net";
    let mut chat = Chat::new(group.into(), "Rust".into());
    chat.participants = vec![mira.into()];
    app.chats.push(chat);
    let mut private = Chat::new(mira.into(), "Mira".into());
    private.locked = true;
    app.chats.push(private);
    app.apply(Action::OpenChat(group.into()), &ctx);
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    assert!(app.info.is_some(), "the identity still shows");
    assert!(!app.info_media_allowed(), "the media section does not");
    assert!(media_requests(&mut commands).is_empty(), "nothing is asked");
    assert!(!app.info_media_pending);
    // A change in that chat does not ask either.
    events_for(&mut app, Event::ChatSharedChanged(mira.into()));
    assert!(media_requests(&mut commands).is_empty());
}

/// Delivers one event through the app's channel.
fn events_for(app: &mut App, event: Event) {
    let (backend, events) = Backend::detached();
    let recording = std::mem::replace(&mut app.backend, backend);
    events.send(event).unwrap();
    app.handle_events();
    app.backend = recording;
}

#[test]
fn media_arrives_for_the_shown_chat_only_and_leaves_with_the_panel() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let (ada, bob) = ("1@s.whatsapp.net", "2@s.whatsapp.net");
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    let request = media_requests(&mut commands)[0].1;
    events
        .send(media_listing(request, bob, &["theirs"]))
        .unwrap();
    app.handle_events();
    assert!(
        app.info_media.is_none(),
        "another chat's listing is ignored"
    );
    assert!(app.info_media_pending);
    events
        .send(media_listing(request, ada, &["photo"]))
        .unwrap();
    app.handle_events();
    assert_eq!(
        app.info_media.as_ref().map(|media| media.media.len()),
        Some(1)
    );
    assert!(!app.info_media_pending);
    app.apply(Action::CloseInfo, &ctx);
    assert!(app.info.is_none());
    assert!(app.info_media.is_none(), "closing drops the listing");
    assert!(app.focus_composer, "and hands the keyboard back");
}

/// A refreshed listing frees the pictures it no longer lists, and
/// another chat's panel frees the rest, on the panel's next frame and
/// not only once the panel closes.
#[test]
fn pictures_a_listing_drops_are_freed_while_the_panel_stays() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.attach(&ctx);
    let (ada, bob) = ("1@s.whatsapp.net", "2@s.whatsapp.net");
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    app.chats.push(Chat::new(bob.into(), "Bob".into()));
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    let uri = |id| crate::ui::info::thumbnail_uri(ada, id);
    let registered = |uri: &str| ctx.try_load_bytes(uri).is_ok();
    let frame = |app: &mut App| {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            crate::ui::info::release_thumbnails(app, ui.ctx());
            crate::ui::info::show(app, ui);
        });
        output.textures_delta.clear();
    };
    let request = media_requests(&mut commands)[0].1;
    events
        .send(media_listing(request, ada, &["old", "kept"]))
        .unwrap();
    app.handle_events();
    for id in ["old", "kept"] {
        crate::image_cache::include(&ctx, &uri(id), b"picture");
    }
    events.send(Event::ChatSharedChanged(ada.into())).unwrap();
    app.handle_events();
    let request = media_requests(&mut commands)[0].1;
    events
        .send(media_listing(request, ada, &["kept", "new"]))
        .unwrap();
    app.handle_events();
    frame(&mut app);
    assert!(app.info_visible());
    assert!(!registered(&uri("old")), "the dropped picture is freed");
    assert!(registered(&uri("kept")), "a picture still listed stays");
    // A member's panel opened over the same chat lists another chat.
    app.apply(Action::OpenInfo(bob.into()), &ctx);
    frame(&mut app);
    assert!(app.info_visible());
    assert!(!registered(&uri("kept")), "the first chat's go too");
}

/// A chat's new picture arrives under the file name of its old one, and
/// the window reads it afresh instead of keeping the old one it loaded.
#[test]
fn a_changed_chat_picture_is_read_again() {
    let mut app = app();
    let (backend, _commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.attach(&ctx);
    let group = "fixture@g.us";
    let path = std::path::PathBuf::from("/cache/avatars/fixture.jpg");
    let uri = crate::util::image_uri(&path);
    let picture = |events: &std::sync::mpsc::Sender<Event>| {
        events
            .send(Event::Avatar {
                id: group.into(),
                full: false,
                path: Some(path.clone()),
            })
            .unwrap();
    };
    picture(&events);
    app.background_frame(&ctx);
    crate::image_cache::include(&ctx, &uri, b"old picture");
    assert!(
        ctx.try_load_bytes(&uri).is_ok(),
        "the old picture is loaded"
    );
    picture(&events);
    app.background_frame(&ctx);
    let old = matches!(
        ctx.try_load_bytes(&uri),
        Ok(egui::load::BytesPoll::Ready { bytes, .. }) if bytes.as_ref() == b"old picture"
    );
    assert!(!old, "the old picture is gone, so the new file is read");
    assert_eq!(app.avatars.get(group), Some(&Some(path)));
}

/// A removed picture leaves the window's cache, so it cannot stand in for
/// the next one its chat gets, which has the same file name.
#[test]
fn a_removed_chat_picture_is_forgotten() {
    let mut app = app();
    let (backend, _commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.attach(&ctx);
    let path = std::path::PathBuf::from("/cache/avatars/fixture.jpg");
    let picture = |path: Option<std::path::PathBuf>| {
        events
            .send(Event::Avatar {
                id: "fixture@g.us".into(),
                full: false,
                path,
            })
            .unwrap();
    };
    picture(Some(path.clone()));
    app.background_frame(&ctx);
    crate::avatars::texture(&ctx, &path, 48.0);
    assert_eq!(crate::avatars::len(&ctx), 1);
    picture(None);
    app.background_frame(&ctx);
    assert_eq!(crate::avatars::len(&ctx), 0);
}

/// A picture already on disk is the answer to the first frame that draws its
/// chat, without waiting for the backend. One older than a day shows too,
/// while the backend is asked whether it changed.
#[test]
fn a_cached_picture_shows_before_the_backend_answers() {
    let mut app = app();
    let (backend, mut commands, _events) = Backend::recording_with_events();
    app.backend = backend;
    let mut asked = || {
        std::iter::from_fn(|| commands.try_recv().ok())
            .filter(|command| matches!(command, Command::FetchAvatar { full: false, .. }))
            .count()
    };
    let write = |app: &App, id: &str| {
        let path = app.account().dirs.avatar_file(id, false);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"picture").unwrap();
        path
    };
    let fresh = write(&app, "1@s.whatsapp.net");
    assert_eq!(app.avatar("1@s.whatsapp.net"), Some(fresh));
    assert_eq!(asked(), 0);

    let old = write(&app, "2@s.whatsapp.net");
    crate::avatars::expire(&old);
    assert_eq!(app.avatar("2@s.whatsapp.net"), Some(old.clone()));
    assert_eq!(app.avatar("2@s.whatsapp.net"), Some(old));
    assert_eq!(asked(), 1, "asked for once");

    assert_eq!(app.avatar("3@s.whatsapp.net"), None);
    assert_eq!(app.avatar("3@s.whatsapp.net"), None);
    assert_eq!(asked(), 1);
}

/// A picture a listing drops and the next one lists again, before the
/// panel draws a frame, stays: it is not freed while it is shown.
#[test]
fn a_picture_listed_again_before_a_frame_is_not_freed() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.attach(&ctx);
    let ada = "1@s.whatsapp.net";
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    let uri = crate::ui::info::thumbnail_uri(ada, "photo");
    for listed in [&["photo"][..], &[], &["photo"]] {
        events.send(Event::ChatSharedChanged(ada.into())).unwrap();
        app.handle_events();
        let request = media_requests(&mut commands)
            .last()
            .map(|(_, request)| *request)
            .unwrap_or(app.info_media_request);
        events.send(media_listing(request, ada, listed)).unwrap();
        app.handle_events();
    }
    crate::image_cache::include(&ctx, &uri, b"picture");
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        crate::ui::info::release_thumbnails(&mut app, ui.ctx());
        crate::ui::info::show(&mut app, ui);
    });
    output.textures_delta.clear();
    assert!(ctx.try_load_bytes(&uri).is_ok(), "the listed picture stays");
}

/// The pictures of a panel that closed are freed on the next frame even
/// when that frame only draws the login or lock screen.
#[test]
fn a_closed_panels_pictures_are_freed_on_the_login_screen() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.attach(&ctx);
    let ada = "1@s.whatsapp.net";
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    let request = media_requests(&mut commands)[0].1;
    events
        .send(media_listing(request, ada, &["photo"]))
        .unwrap();
    app.handle_events();
    let uri = crate::ui::info::thumbnail_uri(ada, "photo");
    crate::image_cache::include(&ctx, &uri, b"picture");
    app.apply(Action::CloseInfo, &ctx);
    app.link = crate::backend::LinkStatus::LoggedOut;
    assert!(!app.is_linked(), "the frame draws the login screen");
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        crate::ui::show(&mut app, ui);
    });
    output.textures_delta.clear();
    assert!(ctx.try_load_bytes(&uri).is_err(), "the picture is freed");
}

/// Closing and reopening the panel asks again; the first request's
/// answer, arriving late, must not clear the wait for the second.
#[test]
fn only_the_newest_requests_answer_is_accepted() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let ada = "1@s.whatsapp.net";
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    app.apply(Action::CloseInfo, &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    let requests = media_requests(&mut commands);
    assert_eq!(requests.len(), 2);
    assert_ne!(requests[0].1, requests[1].1, "each request is its own");
    events
        .send(media_listing(requests[0].1, ada, &["old"]))
        .unwrap();
    app.handle_events();
    assert!(app.info_media.is_none(), "the first answer is stale");
    assert!(app.info_media_pending, "and the second is still due");
    events
        .send(media_listing(requests[1].1, ada, &["new"]))
        .unwrap();
    app.handle_events();
    assert_eq!(
        app.info_media
            .as_ref()
            .map(|media| media.media[0].id.as_str()),
        Some("new")
    );
    assert!(!app.info_media_pending);
}

/// A stale listing is one event of a batch; the ones after it in the
/// same batch still count.
#[test]
fn a_stale_listing_does_not_drop_the_rest_of_its_batch() {
    let mut app = app();
    let (backend, events) = Backend::detached();
    app.backend = backend;
    let ctx = egui::Context::default();
    let ada = "1@s.whatsapp.net";
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    events.send(media_listing(999, ada, &["stale"])).unwrap();
    events
        .send(Event::Presence {
            id: ada.into(),
            online: true,
            last_seen: None,
        })
        .unwrap();
    app.handle_events();
    assert!(app.info_media.is_none());
    assert!(
        app.presence
            .get(ada)
            .is_some_and(|presence| presence.online),
        "the event after the stale listing was applied"
    );
}

/// A listing the worker could not make is reported, not waited for, and
/// can be asked for again.
#[test]
fn a_failed_listing_is_reported_and_can_be_asked_for_again() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let ada = "1@s.whatsapp.net";
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    let first = media_requests(&mut commands)[0].1;
    events
        .send(Event::ChatShared {
            request: first,
            result: Err("disk".into()),
        })
        .unwrap();
    app.handle_events();
    assert!(!app.info_media_pending, "nothing is waited for");
    assert!(app.info_media_failed, "and the panel says so");
    app.apply(Action::RetryInfoMedia, &ctx);
    let again = media_requests(&mut commands);
    assert_eq!(again.len(), 1);
    assert_ne!(again[0].1, first);
    assert!(app.info_media_pending);
    events
        .send(media_listing(again[0].1, ada, &["photo"]))
        .unwrap();
    app.handle_events();
    assert!(!app.info_media_failed);
    assert_eq!(
        app.info_media.as_ref().map(|media| media.media.len()),
        Some(1)
    );
}

/// The worker says when what the panel lists changed in the archive;
/// the app asks again on that word alone, one request at a time.
/// Receipts, reactions, pages and even new messages in the transcript
/// are not that word.
#[test]
fn the_workers_change_signal_refreshes_the_listing_one_request_at_a_time() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let (ada, bob) = ("1@s.whatsapp.net", "2@s.whatsapp.net");
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    let picture = |id: &str, timestamp: i64| Message {
        content: Content::Image {
            motion: None,
            caption: None,
            media: Media {
                album: None,
                mime: "image/jpeg".into(),
                size: 1,
                width: None,
                height: None,
                path: None,
                state: MediaState::Idle,
            },
        },
        ..message(ada, id, timestamp)
    };
    app.conversations.insert(
        ada.into(),
        Conversation {
            requested: true,
            complete: true,
            messages: vec![picture("photo", 10)],
            ..Default::default()
        },
    );
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    let request = media_requests(&mut commands)[0].1;
    events
        .send(media_listing(request, ada, &["photo"]))
        .unwrap();
    app.handle_events();
    let mut read = picture("photo", 10);
    read.status = Delivery::Read;
    events.send(Event::MessageUpdated(Box::new(read))).unwrap();
    let mut liked = picture("photo", 10);
    liked.reactions.push(crate::model::Reaction {
        sender: ada.into(),
        from_me: false,
        emoji: "❤️".into(),
    });
    events.send(Event::MessageUpdated(Box::new(liked))).unwrap();
    events
        .send(Event::Messages {
            chat: ada.into(),
            messages: vec![picture("older", 1)],
            older: true,
            complete: true,
        })
        .unwrap();
    events
        .send(Event::Messages {
            chat: ada.into(),
            messages: vec![picture("fresh", 12)],
            older: false,
            complete: true,
        })
        .unwrap();
    events.send(Event::ChatSharedChanged(bob.into())).unwrap();
    app.handle_events();
    assert!(
        media_requests(&mut commands).is_empty(),
        "the transcript's events are not the archive's word"
    );
    events.send(Event::ChatSharedChanged(ada.into())).unwrap();
    events.send(Event::ChatSharedChanged(ada.into())).unwrap();
    app.handle_events();
    let asked = media_requests(&mut commands);
    assert_eq!(asked.len(), 1, "one request at a time");
    events
        .send(media_listing(asked[0].1, ada, &["fresh", "photo"]))
        .unwrap();
    app.handle_events();
    assert_eq!(
        media_requests(&mut commands).len(),
        1,
        "the change during the wait is asked for once it is over"
    );
}

/// A locked member's panel opened while the locked folder was open goes
/// when lock authentication ends: the folder closes, the window goes, or
/// the chat is locked under it. Its listing and the answer it was
/// waiting for go with it.
#[test]
fn the_end_of_lock_authentication_takes_a_locked_panel_with_it() {
    use crate::model::{InfoView, MediaTab};
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let group = "1-2@g.us";
    let mira = "2@s.whatsapp.net";
    let mut chat = Chat::new(group.into(), "Rust".into());
    chat.participants = vec![mira.into()];
    app.chats.push(chat);
    let mut private = Chat::new(mira.into(), "Mira".into());
    private.locked = true;
    app.chats.push(private);
    app.settings.set_chat_lock_code(Some("fixture-code"));
    app.apply(Action::OpenChat(group.into()), &ctx);
    app.enter_locked_folder();
    assert!(app.locked_folder_open());
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    let first = media_requests(&mut commands);
    assert_eq!(first.len(), 1, "listed while the folder is open");
    events
        .send(media_listing(first[0].1, mira, &["theirs"]))
        .unwrap();
    app.handle_events();
    app.apply(Action::ShowInfo(InfoView::Media(MediaTab::Media)), &ctx);
    assert!(app.info_media.is_some());
    app.close_locked_folder();
    assert!(app.info.is_none(), "the folder closing takes the panel");
    assert!(app.info_media.is_none(), "and its listing");
    assert!(!app.info_media_pending);
    assert_eq!(
        app.open_chat.as_deref(),
        Some(group),
        "the group stays open"
    );
    // A late answer to the request made while authenticated is refused.
    app.enter_locked_folder();
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    let second = media_requests(&mut commands);
    assert_eq!(second.len(), 1);
    app.close_locked_folder();
    events
        .send(media_listing(second[0].1, mira, &["theirs"]))
        .unwrap();
    app.handle_events();
    assert!(app.info.is_none() && app.info_media.is_none());
    // The window going away ends the session the same way.
    app.enter_locked_folder();
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    let third = media_requests(&mut commands);
    events
        .send(media_listing(third[0].1, mira, &["theirs"]))
        .unwrap();
    app.handle_events();
    assert!(app.info_media.is_some());
    app.window_gone();
    assert!(app.info.is_none(), "the window going takes the panel");
    assert!(app.info_media.is_none());
    // And a chat locked under its panel, with the folder closed, loses it.
    app.chat_mut(mira).expect("chat").locked = false;
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    let fourth = media_requests(&mut commands);
    events
        .send(media_listing(fourth[0].1, mira, &["theirs"]))
        .unwrap();
    app.handle_events();
    assert!(app.info_media.is_some());
    let mut locked_now = app.chats.clone();
    locked_now
        .iter_mut()
        .find(|chat| chat.id == mira)
        .expect("chat")
        .locked = true;
    events.send(Event::Chats(locked_now)).unwrap();
    app.handle_events();
    assert!(app.info.is_none(), "locking the shown chat takes the panel");
    assert!(app.info_media.is_none());
}

/// A locked member's panel opened before authentication asks for its
/// listing once the locked folder opens, or once the chat is unlocked;
/// opening the same panel again asks only while nothing is loaded.
#[test]
fn a_locked_members_listing_loads_once_the_way_is_open() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let group = "1-2@g.us";
    let mira = "2@s.whatsapp.net";
    let mut chat = Chat::new(group.into(), "Rust".into());
    chat.participants = vec![mira.into()];
    app.chats.push(chat);
    let mut private = Chat::new(mira.into(), "Mira".into());
    private.locked = true;
    app.chats.push(private);
    app.settings.set_chat_lock_code(Some("fixture-code"));
    app.apply(Action::OpenChat(group.into()), &ctx);
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    assert!(
        media_requests(&mut commands).is_empty(),
        "locked: not asked"
    );
    app.enter_locked_folder();
    let asked = media_requests(&mut commands);
    assert_eq!(asked.len(), 1, "authentication asks once");
    assert!(app.info_media_pending);
    events
        .send(media_listing(asked[0].1, mira, &["theirs"]))
        .unwrap();
    app.handle_events();
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    assert!(
        media_requests(&mut commands).is_empty(),
        "reopening with a listing loaded asks nothing"
    );
    // Opened again with nothing loaded: the chat was unlocked meanwhile.
    app.close_locked_folder();
    assert!(app.info.is_none());
    app.chat_mut(mira).expect("chat").locked = true;
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    assert!(media_requests(&mut commands).is_empty());
    app.chat_mut(mira).expect("chat").locked = false;
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    assert_eq!(
        media_requests(&mut commands).len(),
        1,
        "reopening with nothing loaded asks once"
    );
    // The phone unlocking the chat opens the way too.
    app.apply(Action::CloseInfo, &ctx);
    app.chat_mut(mira).expect("chat").locked = true;
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    media_requests(&mut commands);
    let mut unlocked = app.chats.clone();
    unlocked
        .iter_mut()
        .find(|chat| chat.id == mira)
        .expect("chat")
        .locked = false;
    events.send(Event::Chats(unlocked)).unwrap();
    app.handle_events();
    assert_eq!(
        media_requests(&mut commands).len(),
        1,
        "an unlocked chat is listed"
    );
}

/// The phone unlocking one chat arrives as that chat's update, not as
/// a new chat list; a panel waiting for it asks once and shows the answer.
#[test]
fn a_chat_the_phone_unlocks_alone_is_listed_in_its_waiting_panel() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let group = "1-2@g.us";
    let mira = "2@s.whatsapp.net";
    let mut chat = Chat::new(group.into(), "Rust".into());
    chat.participants = vec![mira.into()];
    app.chats.push(chat);
    let mut private = Chat::new(mira.into(), "Mira".into());
    private.locked = true;
    app.chats.push(private);
    app.settings.set_chat_lock_code(Some("fixture-code"));
    app.apply(Action::OpenChat(group.into()), &ctx);
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    assert!(
        media_requests(&mut commands).is_empty(),
        "locked: not asked"
    );
    let mut unlocked = app.chat(mira).expect("chat").clone();
    unlocked.locked = false;
    events.send(Event::ChatUpdated(Box::new(unlocked))).unwrap();
    app.handle_events();
    let asked = media_requests(&mut commands);
    assert_eq!(asked.len(), 1, "the unlocked chat is asked for once");
    events
        .send(media_listing(asked[0].1, mira, &["theirs"]))
        .unwrap();
    app.handle_events();
    assert_eq!(
        app.info_media.as_ref().map(|media| media.chat.as_str()),
        Some(mira),
        "and its answer is shown"
    );
}

/// Switching the panel to another chat invalidates the request still
/// out for the first one, even when the new chat cannot be asked for:
/// the old answer is refused, nothing stays pending, and once the new
/// chat may be listed it is asked for exactly once.
#[test]
fn switching_the_panel_while_a_listing_is_due_invalidates_that_request() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let group = "1-2@g.us";
    let mira = "2@s.whatsapp.net";
    let mut chat = Chat::new(group.into(), "Rust".into());
    chat.participants = vec![mira.into()];
    app.chats.push(chat);
    let mut private = Chat::new(mira.into(), "Mira".into());
    private.locked = true;
    app.chats.push(private);
    app.settings.set_chat_lock_code(Some("fixture-code"));
    app.apply(Action::OpenChat(group.into()), &ctx);
    app.apply(Action::OpenInfo(group.into()), &ctx);
    let groups = media_requests(&mut commands);
    assert_eq!(groups.len(), 1);
    app.apply(Action::OpenInfo(mira.into()), &ctx);
    assert!(!app.info_media_pending, "nothing is due for the member");
    events
        .send(media_listing(groups[0].1, group, &["group-photo"]))
        .unwrap();
    app.handle_events();
    assert!(
        app.info_media.is_none(),
        "the group's late answer is refused"
    );
    assert!(!app.info_media_pending);
    app.enter_locked_folder();
    let members = media_requests(&mut commands);
    assert_eq!(members.len(), 1, "authentication asks for the member once");
    events
        .send(media_listing(members[0].1, mira, &["theirs"]))
        .unwrap();
    app.handle_events();
    assert_eq!(
        app.info_media.as_ref().map(|media| media.chat.as_str()),
        Some(mira),
        "and that answer is accepted"
    );
    assert!(!app.info_media_pending);
}

/// A download that finishes lands in the listing too, so a picture
/// without a preview stops being blank once its file is there.
#[test]
fn a_finished_download_lands_in_the_listing() {
    let mut app = app();
    let (backend, mut commands, events) = Backend::recording_with_events();
    app.backend = backend;
    let ctx = egui::Context::default();
    let ada = "1@s.whatsapp.net";
    app.chats.push(Chat::new(ada.into(), "Ada".into()));
    let picture = Message {
        content: Content::Image {
            motion: None,
            caption: None,
            media: Media {
                album: None,
                mime: "image/jpeg".into(),
                size: 1,
                width: None,
                height: None,
                path: None,
                state: MediaState::Idle,
            },
        },
        ..message(ada, "photo", 10)
    };
    app.conversations.insert(
        ada.into(),
        Conversation {
            requested: true,
            complete: true,
            messages: vec![picture.clone()],
            ..Default::default()
        },
    );
    app.apply(Action::OpenChat(ada.into()), &ctx);
    app.apply(Action::OpenInfo(ada.into()), &ctx);
    let request = media_requests(&mut commands)[0].1;
    events
        .send(Event::ChatShared {
            request,
            result: Ok(crate::model::ChatMedia {
                chat: ada.into(),
                media: vec![picture],
                ..Default::default()
            }),
        })
        .unwrap();
    events
        .send(Event::Media {
            card: None,
            chat: ada.into(),
            message: "photo".into(),
            result: Ok(PathBuf::from("photo.jpg")),
        })
        .unwrap();
    app.handle_events();
    let listed = &app.info_media.as_ref().expect("listed").media[0];
    assert_eq!(
        listed
            .content
            .media()
            .and_then(|media| media.path.as_deref()),
        Some(std::path::Path::new("photo.jpg"))
    );
    assert!(media_requests(&mut commands).is_empty(), "no query for it");
}

#[test]
fn matching_contacts_are_people_not_yet_talked_to() {
    let mut app = app();
    app.me = Some("490000000000@s.whatsapp.net".into());
    let contact = |id: &str, name: &str| crate::model::Contact {
        id: id.into(),
        full_name: Some(name.into()),
        first_name: None,
        push_name: None,
    };
    // Exclude contacts that already have chats.
    app.contacts
        .insert(contact("491700000001@s.whatsapp.net", "Ada Lovelace"));
    app.chats.push(Chat::new(
        "491700000001@s.whatsapp.net".into(),
        "Ada Lovelace".into(),
    ));
    // Include contacts without chats.
    app.contacts
        .insert(contact("491700000002@s.whatsapp.net", "Adele Goldberg"));
    // Exclude groups and our own id.
    app.contacts.insert(contact("12345@g.us", "Adventurers"));
    app.contacts
        .insert(contact("490000000000@s.whatsapp.net", "Adah Me"));
    app.search = "ad".into();
    let names: Vec<&str> = app
        .matching_contacts()
        .iter()
        .filter_map(|contact| contact.display_name())
        .collect();
    assert_eq!(names, vec!["Adele Goldberg"]);
    // Match phone-number digits.
    app.search = "491700000002".into();
    assert_eq!(app.matching_contacts().len(), 1);
    app.search = String::new();
    assert!(app.matching_contacts().is_empty());
}

#[test]
fn muting_all_channels_leaves_other_chats_alone() {
    let mut app = app();
    let (backend, mut commands) = Backend::recording();
    app.backend = backend;
    let ctx = egui::Context::default();
    app.chats = vec![
        Chat::new("1@newsletter".into(), "News".into()),
        Chat::new("2@newsletter".into(), "More news".into()),
        Chat::new("3@s.whatsapp.net".into(), "Ada".into()),
    ];
    app.apply(Action::MuteAllChannels(true), &ctx);
    app.apply_actions(&ctx);
    let muted: Vec<String> = std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            Command::SetMuted(chat, Some(0)) => Some(chat),
            _ => None,
        })
        .collect();
    assert_eq!(muted, ["1@newsletter", "2@newsletter"]);
}

#[test]
fn the_unread_chip_finds_a_chat_marked_unread_by_hand() {
    let mut app = app();
    let ctx = egui::Context::default();
    let mut marked = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    marked.marked_unread = true;
    let read = Chat::new("2@s.whatsapp.net".into(), "Grace".into());
    app.chats = vec![marked, read];
    assert_eq!(app.unread_chats(ChatFilter::Unread), 1);
    app.apply(Action::SetChatFilter(ChatFilter::Unread), &ctx);
    let shown: Vec<&str> = app
        .visible_chats()
        .iter()
        .map(|chat| chat.name.as_str())
        .collect();
    assert_eq!(shown, ["Ada"], "the chip finds the chat marked by hand");
    // The app badge counts it too, as WhatsApp does.
    assert_eq!(app.unread_chat_count(), 1);
}

/// Opening a chat where someone mentioned us shows the mention, and
/// reading it takes the "@" away (#487).
#[test]
fn opening_a_chat_goes_to_its_unread_mention() {
    let mut app = app();
    let ctx = egui::Context::default();
    let id = "1-2@g.us";
    let mut club = Chat::new(id.into(), "Club".into());
    club.unread = 3;
    club.unread_mention = Some("m2".into());
    app.chats = vec![club, Chat::new("3@s.whatsapp.net".into(), "Ada".into())];
    app.conversations.entry(id.into()).or_default().merge(
        (1..=4).map(|n| message(id, &format!("m{n}"), n)).collect(),
        false,
    );
    app.apply(Action::OpenChat(id.into()), &ctx);
    assert_eq!(app.open_chat.as_deref(), Some(id));
    assert_eq!(app.scroll_anchor.as_deref(), Some("m2"));
    let chat = app.chat(id).unwrap();
    assert_eq!((chat.unread, chat.unread_mention.as_ref()), (0, None));

    // Without a mention, a chat opens as before.
    app.apply(Action::OpenChat("3@s.whatsapp.net".into()), &ctx);
    app.scroll_anchor = None;
    app.apply(Action::OpenChat(id.into()), &ctx);
    assert_eq!(app.scroll_anchor, None);
}

#[test]
fn the_app_badge_counts_unread_chats_not_messages() {
    let mut app = app();
    let mut busy = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    busy.unread = 7;
    let mut quiet = Chat::new("2@s.whatsapp.net".into(), "Grace".into());
    quiet.unread = 1;
    let mut archived = Chat::new("3@s.whatsapp.net".into(), "Old".into());
    archived.archived = true;
    archived.unread = 4;
    let mut muted = Chat::new("4@s.whatsapp.net".into(), "Loud".into());
    muted.muted_until = Some(i64::MAX);
    muted.unread = 9;
    let read = Chat::new("5@s.whatsapp.net".into(), "Done".into());
    app.chats = vec![busy, quiet, archived, muted, read];
    assert_eq!(app.unread_chat_count(), 2);
}

#[test]
fn channels_have_their_own_chip_and_archived_chats_theirs() {
    let mut app = app();
    let ctx = egui::Context::default();
    let mut friend = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    friend.unread = 1;
    let mut channel = Chat::new("2@newsletter".into(), "News".into());
    channel.unread = 3;
    let mut archived = Chat::new("3@s.whatsapp.net".into(), "Old".into());
    archived.archived = true;
    archived.unread = 2;
    app.chats = vec![friend, channel, archived];
    let names = |app: &App| {
        app.visible_chats()
            .iter()
            .map(|chat| chat.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&app), ["Ada"], "All leaves channels out");
    assert_eq!(app.unread_chats(ChatFilter::Unread), 1);
    assert_eq!(app.unread_chats(ChatFilter::Channels), 1);
    app.apply(Action::SetChatFilter(ChatFilter::Channels), &ctx);
    assert_eq!(names(&app), ["News"]);
    app.apply(Action::ShowArchived(true), &ctx);
    assert_eq!(names(&app), ["Old"]);
    assert_eq!(app.archived_unread(), 1);
    app.apply(Action::SetChatFilter(ChatFilter::All), &ctx);
    assert!(!app.show_archived, "choosing a filter leaves the archive");
    assert_eq!(names(&app), ["Ada"]);
}

#[test]
fn visible_chats_pin_first_and_filter() {
    let mut app = app();
    let mut a = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    a.last_activity = 10;
    let mut b = Chat::new("2@s.whatsapp.net".into(), "Bob".into());
    b.last_activity = 20;
    let mut c = Chat::new("3@s.whatsapp.net".into(), "Cy".into());
    c.last_activity = 5;
    c.pinned = true;
    let mut d = Chat::new("4@s.whatsapp.net".into(), "Dee".into());
    d.archived = true;
    app.chats = vec![b, a, c, d];
    let names: Vec<&str> = app
        .visible_chats()
        .iter()
        .map(|chat| chat.name.as_str())
        .collect();
    assert_eq!(names, vec!["Cy", "Bob", "Ada"]);
    app.search = "ad".into();
    let names: Vec<&str> = app
        .visible_chats()
        .iter()
        .map(|chat| chat.name.as_str())
        .collect();
    assert_eq!(names, vec!["Ada"]);
}

#[test]
fn a_chat_with_a_draft_sorts_as_if_a_message_was_just_sent() {
    let mut app = app();
    let mut a = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    a.last_activity = 10;
    let mut b = Chat::new("2@s.whatsapp.net".into(), "Bob".into());
    b.last_activity = 20;
    app.chats = vec![a, b];
    app.drafts.insert("1@s.whatsapp.net".into(), "hi".into());
    app.draft_times.insert("1@s.whatsapp.net".into(), 30);
    let names = |app: &App| -> Vec<String> {
        app.visible_chats()
            .iter()
            .map(|chat| chat.name.clone())
            .collect()
    };
    assert_eq!(names(&app), ["Ada", "Bob"]);
    // Parked drafts are their own group under the pins, so a newer
    // message in another chat stays below the draft.
    app.chats[1].last_activity = 40;
    assert_eq!(names(&app), ["Ada", "Bob"]);
    // Clearing the draft returns the chat to its normal place.
    app.chats[1].last_activity = 20;
    app.drafts.clear();
    assert_eq!(names(&app), ["Bob", "Ada"]);
}

#[test]
fn the_favorites_chip_keeps_the_phone_order_below_pins() {
    let mut app = app();
    let favorite = |id: &str, name: &str, position: u32, activity: i64| {
        let mut chat = Chat::new(id.into(), name.into());
        chat.favorite = true;
        chat.favorite_position = position;
        chat.last_activity = activity;
        chat
    };
    let mut pinned = favorite("3@s.whatsapp.net", "Cy", 2, 1);
    pinned.pinned = true;
    app.chats = vec![
        favorite("1@s.whatsapp.net", "Ada", 1, 30),
        favorite("2@s.whatsapp.net", "Bob", 0, 10),
        pinned,
        Chat {
            last_activity: 1,
            ..Chat::new("4@s.whatsapp.net".into(), "Dee".into())
        },
    ];
    app.chat_filter = ChatFilter::Favorites;
    app.drafts
        .insert("1@s.whatsapp.net".into(), "Unsent favorite".into());
    let names: Vec<&str> = app
        .visible_chats()
        .iter()
        .map(|chat| chat.name.as_str())
        .collect();
    assert_eq!(names, ["Cy", "Bob", "Ada"]);
    app.chat_filter = ChatFilter::All;
    let names: Vec<&str> = app
        .visible_chats()
        .iter()
        .map(|chat| chat.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["Cy", "Ada", "Bob", "Dee"],
        "other chips keep recency"
    );
}

/// Pins retain their order above text and attachment drafts; filtered
/// chats do not reappear merely because they contain a draft.
#[test]
fn pins_stay_above_eligible_text_and_attachment_drafts() {
    let mut app = app();
    let mut chat = |id: &str, activity| {
        let mut chat = Chat::new(id.into(), id.into());
        chat.last_activity = activity;
        app.chats.push(chat);
    };
    chat("pin-old", 1);
    chat("pin-new", 2);
    chat("recent", 50);
    chat("text", 20);
    chat("file", 10);
    chat("locked", 100);
    chat("archived", 100);
    app.chats[0].pinned = true;
    app.chats[0].pinned_at = 10;
    app.chats[1].pinned = true;
    app.chats[1].pinned_at = 20;
    app.chats[5].locked = true;
    app.chats[6].archived = true;
    for id in ["pin-old", "text", "locked", "archived"] {
        app.drafts.insert(id.into(), "Unsent text".into());
    }
    app.open_chat("file".into());
    app.stage_files(vec!["Synthetic document.pdf".into()]);
    app.apply(Action::CloseChat, &egui::Context::default());
    let ids: Vec<_> = app
        .visible_chats()
        .iter()
        .map(|chat| chat.id.clone())
        .collect();
    assert_eq!(ids, ["pin-new", "pin-old", "text", "file", "recent"]);
}

/// A new draft moves only on leaving; reopening and clearing a saved
/// draft cannot move its row while the reader is composing.
#[test]
fn draft_priority_changes_on_leaving_instead_of_typing_or_opening() {
    let mut app = app();
    let mut recent = Chat::new("recent".into(), "Recent".into());
    recent.last_activity = 20;
    // An older chat, not a stranger never written to: those leave the
    // list once their draft is gone.
    let mut draft = Chat::new("draft".into(), "Draft".into());
    draft.last_activity = 10;
    app.chats = vec![recent, draft];
    let ids = |app: &App| -> Vec<String> {
        app.visible_chats()
            .iter()
            .map(|chat| chat.id.clone())
            .collect()
    };
    app.open_chat("draft".into());
    app.composer = "Typing a new draft".into();
    assert_eq!(ids(&app), ["recent", "draft"]);
    app.open_chat("recent".into());
    assert_eq!(ids(&app), ["draft", "recent"]);
    app.open_chat("draft".into());
    assert_eq!(ids(&app), ["draft", "recent"]);
    app.composer.clear();
    assert_eq!(ids(&app), ["draft", "recent"]);
    app.open_chat("recent".into());
    assert_eq!(ids(&app), ["recent", "draft"]);
}

/// Archive drafts can establish the initial startup priority, but a
/// delayed answer cannot promote an active attachment composer.
#[test]
fn late_archived_draft_keeps_an_attachment_composers_priority() {
    for staged_attachment in [false, true] {
        let mut app = app();
        let mut recent = Chat::new("recent".into(), "Recent".into());
        recent.last_activity = 20;
        app.chats = vec![recent, Chat::new("draft".into(), "Draft".into())];
        app.open_chat("draft".into());
        if staged_attachment {
            app.stage_files(vec!["Synthetic document.pdf".into()]);
        }
        assert_eq!(app.visible_chats()[0].id, "recent");
        events_for(
            &mut app,
            Event::Drafts(vec![("draft".into(), "Saved archive text".into(), 0)]),
        );
        assert_eq!(app.composer, "Saved archive text");
        assert_eq!(app.pending.len(), usize::from(staged_attachment));
        assert_eq!(
            app.visible_chats()[0].id,
            if staged_attachment { "recent" } else { "draft" },
            "only the untouched startup composer gains draft priority"
        );
        app.open_chat("recent".into());
        assert_eq!(app.visible_chats()[0].id, "draft");
    }
}

/// Identical chat ids in two accounts never share draft priority, and
/// restoring an account keeps its parked draft in the same priority group.
#[test]
fn draft_priority_stays_with_its_account() {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _) = two_accounts(directory.path());
    for account in &mut app.accounts {
        let mut recent = Chat::new("recent".into(), "Recent".into());
        recent.last_activity = 20;
        account.chats = vec![recent, Chat::new("draft".into(), "Draft".into())];
    }
    let first = app.account().id.clone();
    let second = app.accounts[1].id.clone();
    app.drafts
        .insert("draft".into(), "First account only".into());
    app.open_chat("draft".into());
    assert_eq!(app.visible_chats()[0].id, "draft");
    app.switch_account(&second);
    app.open_chat("draft".into());
    assert_eq!(app.visible_chats()[0].id, "recent");
    app.switch_account(&first);
    assert_eq!(app.visible_chats()[0].id, "draft");
    assert_eq!(app.composer, "First account only");
}

#[test]
fn the_chat_filter_narrows_the_main_list_only() {
    let mut app = app();
    let mut ada = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    ada.last_activity = 40;
    ada.unread = 2;
    let mut bob = Chat::new("2@s.whatsapp.net".into(), "Bob".into());
    bob.last_activity = 30;
    let mut club = Chat::new("3@g.us".into(), "Club".into());
    club.last_activity = 20;
    club.unread = 1;
    let mut news = Chat::new("4@newsletter".into(), "News".into());
    news.last_activity = 10;
    let mut old = Chat::new("5@g.us".into(), "Old group".into());
    old.archived = true;
    old.unread = 3;
    app.chats = vec![ada, bob, club, news, old];
    let names = |app: &App| -> Vec<String> {
        app.visible_chats()
            .iter()
            .map(|chat| chat.name.clone())
            .collect()
    };
    assert_eq!(
        names(&app),
        ["Ada", "Bob", "Club"],
        "channels have their own chip"
    );
    app.chat_filter = ChatFilter::Channels;
    assert_eq!(names(&app), ["News"]);
    app.chat_filter = ChatFilter::Unread;
    assert_eq!(names(&app), ["Ada", "Club"]);
    app.chat_filter = ChatFilter::Private;
    assert_eq!(names(&app), ["Ada", "Bob"], "no groups or broadcasts");
    app.chat_filter = ChatFilter::Groups;
    assert_eq!(names(&app), ["Club"], "archived groups stay in the archive");
    // Unread chats per chip, archived ones left out.
    assert_eq!(app.unread_chats(ChatFilter::Unread), 2);
    assert_eq!(app.unread_chats(ChatFilter::Private), 1);
    assert_eq!(app.unread_chats(ChatFilter::Groups), 1);
    // Search and the archive ignore the filter.
    app.search = "bob".into();
    assert_eq!(names(&app), ["Bob"]);
    app.search = String::new();
    app.show_archived = true;
    assert_eq!(names(&app), ["Old group"]);
}

#[test]
fn the_unread_filter_keeps_the_open_chat_after_it_is_read() {
    let mut app = app();
    let mut ada = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    ada.unread = 1;
    ada.last_activity = 2;
    let bob = Chat::new("2@s.whatsapp.net".into(), "Bob".into());
    app.chats = vec![ada, bob];
    let mut cy = Chat::new("3@s.whatsapp.net".into(), "Cy".into());
    cy.unread = 1;
    cy.last_activity = 1;
    app.chats.push(cy);
    app.chat_filter = ChatFilter::Unread;
    let ctx = egui::Context::default();
    // Every chat opened from the list stays, not only the latest.
    for index in [0, 2] {
        let id = app.chats[index].id.clone();
        app.apply(Action::KeepUnread(id.clone()), &ctx);
        app.open_chat(id);
        app.chats[index].unread = 0;
    }
    assert_eq!(app.visible_chats().len(), 2, "both still listed once read");
    // Choosing a filter again forgets the kept chats.
    app.apply(Action::SetChatFilter(ChatFilter::Unread), &ctx);
    assert!(app.visible_chats().is_empty());
    // A chat opened from search or a notification is not kept.
    app.chats[0].unread = 1;
    app.open_chat("1@s.whatsapp.net".into());
    app.chats[0].unread = 0;
    assert!(app.visible_chats().is_empty());
    // Nothing is kept under another filter.
    app.apply(Action::SetChatFilter(ChatFilter::Private), &ctx);
    app.apply(Action::KeepUnread("2@s.whatsapp.net".into()), &ctx);
    app.apply(Action::SetChatFilter(ChatFilter::Unread), &ctx);
    assert!(app.visible_chats().is_empty());
}

#[test]
fn people_never_written_to_stay_out_of_the_list_until_searched() {
    let mut app = app();
    let mut ada = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    ada.last_activity = 10;
    let stranger = Chat::new("2@s.whatsapp.net".into(), "Stranger".into());
    let group = Chat::new("3@g.us".into(), "Group".into());
    app.chats = vec![ada, stranger, group];
    let names = |app: &App| {
        app.visible_chats()
            .iter()
            .map(|chat| chat.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&app), ["Ada", "Group"], "groups stay listed");
    app.search = "Stran".into();
    assert_eq!(names(&app), ["Stranger"]);
    app.search.clear();
    app.open_chat("2@s.whatsapp.net".into());
    assert_eq!(names(&app), ["Ada", "Stranger", "Group"]);
    // A draft left unsent keeps the chat listed once it is closed, and
    // parked drafts come before other chats.
    app.open_chat = None;
    app.drafts.insert("2@s.whatsapp.net".into(), "hello".into());
    assert_eq!(names(&app), ["Stranger", "Ada", "Group"]);
}

#[test]
fn strangers_the_reader_kept_stay_listed_and_counted() {
    let mut app = app();
    let stranger = |id: &str| Chat::new(id.into(), id.into());
    let mut pinned = stranger("1@s.whatsapp.net");
    pinned.pinned = true;
    let mut favorite = stranger("2@s.whatsapp.net");
    favorite.favorite = true;
    let mut unread = stranger("3@s.whatsapp.net");
    unread.unread = 1;
    let mut locked = stranger("4@s.whatsapp.net");
    locked.locked = true;
    let mut labeled = stranger("6@s.whatsapp.net");
    labeled.labels = vec!["label".into()];
    let mut archived = stranger("5@s.whatsapp.net");
    archived.archived = true;
    app.chats = vec![pinned, favorite, unread, locked, labeled, archived];
    let unlisted: Vec<bool> = app
        .chats
        .iter()
        .map(|chat| app.unlisted_stranger(chat))
        .collect();
    assert_eq!(unlisted, [false, false, false, false, false, true]);
    assert_eq!(
        app.archived_count(),
        0,
        "Archived does not count a hidden stranger"
    );
    assert_eq!(
        app.locked_count(),
        1,
        "the locked folder keeps a locked stranger"
    );
}

#[test]
fn leaving_the_locked_folder_closes_its_open_conversation() {
    let mut app = app();
    let ctx = egui::Context::default();
    let mut chat = Chat::new("fixture".into(), "Fixture".into());
    chat.locked = true;
    app.chats.push(chat);
    app.settings.set_chat_lock_code(Some("fixture-code"));
    app.search = "fixture-code".into();
    app.locked_folder = true;
    app.open_chat("fixture".into());
    assert!(app.current_chat().is_some());
    app.composer = "fixture draft".into();
    app.reply_to = Some("fixture-message".into());
    app.apply(Action::Search(String::new()), &ctx);
    assert!(app.current_chat().is_none());
    assert!(app.open_chat.is_none());
    assert!(app.composer.is_empty());
    assert!(app.reply_to.is_none());
    assert_eq!(app.drafts["fixture"], "fixture draft");
}

#[test]
fn locked_tab_authenticates_without_using_search_and_relocks_on_filter_change() {
    let mut app = app();
    let ctx = egui::Context::default();
    let mut chat = Chat::new("fixture@g.us".into(), "Secret fixture".into());
    chat.locked = true;
    chat.archived = true;
    app.chats.push(chat);
    app.settings.set_chat_lock_code(Some("test-code"));
    app.apply(Action::OpenLockedFolder, &ctx);
    assert_eq!(app.dialog, Some(Dialog::UnlockLockedChats));
    assert!(app.visible_chats().is_empty());
    app.apply(Action::UnlockLockedFolder("wrong".into()), &ctx);
    assert!(app.chat_lock_error);
    assert!(!app.locked_folder_open());
    app.apply(Action::UnlockLockedFolder("test-code".into()), &ctx);
    assert!(app.locked_folder_open());
    assert!(app.search.is_empty());
    assert_eq!(
        app.visible_chats().len(),
        1,
        "includes archived locked chats"
    );
    app.apply(Action::Search("secret".into()), &ctx);
    assert_eq!(app.visible_chats().len(), 1);
    app.apply(Action::Search("unmatched".into()), &ctx);
    assert!(app.visible_chats().is_empty());
    assert!(app.locked_folder_open());
    app.open_chat("fixture@g.us".into());
    app.apply(Action::SetChatFilter(ChatFilter::All), &ctx);
    assert!(!app.locked_folder_open());
    assert!(app.current_chat().is_none());
    assert!(app.chat_lock_session.is_none());
    app.apply(Action::OpenLockedFolder, &ctx);
    assert_eq!(app.dialog, Some(Dialog::UnlockLockedChats));
}

#[test]
fn code_setup_cannot_replace_an_existing_verifier_and_clears_prompt_state() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.apply(Action::CreateChatLockCode("fixture-code".into()), &ctx);
    assert!(app.locked_folder_open());
    app.apply(Action::CreateChatLockCode("replacement".into()), &ctx);
    assert!(app.settings.verifies_chat_lock_code("fixture-code"));
    app.apply(Action::CloseLockedFolder, &ctx);
    app.apply(Action::OpenLockedFolder, &ctx);
    app.chat_lock_entry = "partial".into();
    app.chat_lock_confirm = "partial".into();
    app.window_gone();
    assert!(app.chat_lock_entry.is_empty());
    assert!(app.chat_lock_confirm.is_empty());
    assert!(app.dialog.is_none());
}

#[test]
fn our_own_chat_is_titled_and_found_by_our_name() {
    let mut app = app();
    let me = "15550000000@s.whatsapp.net";
    app.me = Some(me.into());
    let mut own = Chat::new(me.into(), "You".into());
    own.last_activity = 10;
    let mut ada = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    ada.last_activity = 20;
    app.chats = vec![own, ada];
    assert_eq!(app.chat_title(&app.chats[0].clone()), "You");
    app.me_name = Some("Carmine Paolino".into());
    assert_eq!(
        app.chat_title(&app.chats[0].clone()),
        "Carmine Paolino (You)"
    );
    for search in ["carmine", "you", "5550000"] {
        app.search = search.into();
        let ids: Vec<&str> = app
            .visible_chats()
            .iter()
            .map(|chat| chat.id.as_str())
            .collect();
        assert_eq!(ids, vec![me], "{search}");
    }
    app.locale = crate::i18n::Locale::German;
    assert_eq!(
        app.chat_title(&app.chats[0].clone()),
        "Carmine Paolino (Du)"
    );
}

#[test]
fn contact_searches_offer_to_message_ourselves() {
    let mut app = app();
    assert!(!app.offers_self(""), "not before we know who we are");
    app.me = Some("15550000000@s.whatsapp.net".into());
    app.me_name = Some("Carmine".into());
    for needle in ["", "carm", "you", "message your", "555000"] {
        assert!(app.offers_self(needle), "{needle}");
    }
    assert!(!app.offers_self("ada"));
    app.locale = crate::i18n::Locale::Italian;
    assert!(app.offers_self("te stesso"), "the interface language");
    assert!(app.offers_self("yourself"), "English still works");
    let mut own = Chat::new(app.me.clone().unwrap(), "You".into());
    own.locked = true;
    app.chats = vec![own];
    assert!(
        !app.offers_self(""),
        "a locked chat stays in the locked list"
    );
}

#[test]
fn message_yourself_creates_one_chat_and_respects_its_lock() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.me = Some("15550000000@s.whatsapp.net".into());
    app.dialog = Some(Dialog::NewChat);
    app.apply(Action::MessageYourself, &ctx);
    assert_eq!(app.open_chat, app.me);
    assert!(app.dialog.is_none());
    app.apply(Action::MessageYourself, &ctx);
    assert_eq!(app.chats.len(), 1);
    app.apply(Action::SetLocked(app.me.clone().unwrap(), true), &ctx);
    app.apply(Action::MessageYourself, &ctx);
    assert!(app.open_chat.is_none());
    assert_eq!(app.dialog, Some(Dialog::UnlockLockedChats));
}

#[test]
fn quick_reaction_preferences_count_use_without_counting_removal_or_insertions() {
    let mut app = app();
    let ctx = egui::Context::default();
    for emoji in ["🦀", "🎉", "🦀", ""] {
        app.apply(
            Action::React {
                chat: "fixture".into(),
                message: "message".into(),
                emoji: emoji.into(),
            },
            &ctx,
        );
    }
    app.remember_emoji("🔥");
    assert_eq!(
        app.settings.reaction_emoji,
        vec![("🦀".into(), 2), ("🎉".into(), 1)]
    );
    let saved = serde_json::to_string(&app.settings).unwrap();
    let loaded: Settings = serde_json::from_str(&saved).unwrap();
    assert_eq!(loaded.reaction_emoji, app.settings.reaction_emoji);
}

#[test]
fn locked_conversations_close_on_back_code_changes_and_window_close() {
    for exit in ["back", "change-code", "clear-code", "window"] {
        let mut app = app();
        let ctx = egui::Context::default();
        let mut chat = Chat::new("fixture".into(), "Fixture".into());
        chat.locked = true;
        app.chats.push(chat);
        app.settings.set_chat_lock_code(Some("fixture-code"));
        app.search = "wrong-code".into();
        app.apply(Action::OpenLockedFolder, &ctx);
        assert!(!app.locked_folder);
        app.search = "fixture-code".into();
        app.apply(Action::OpenLockedFolder, &ctx);
        app.open_chat("fixture".into());
        assert!(app.current_chat().is_some());
        match exit {
            "back" => app.apply(Action::CloseLockedFolder, &ctx),
            "change-code" => app.apply(Action::SetChatLockCode(Some("new-code".into())), &ctx),
            "clear-code" => app.apply(Action::SetChatLockCode(None), &ctx),
            "window" => app.window_gone(),
            _ => unreachable!(),
        }
        assert!(!app.locked_folder, "{exit}");
        assert!(app.current_chat().is_none(), "{exit}");
        assert!(app.open_chat.is_none(), "{exit}");
        assert!(app.search.is_empty(), "{exit}");
    }
}

#[test]
fn locked_chats_hide_everywhere_until_the_code_opens_the_folder() {
    let mut app = app();
    let mut a = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    a.last_activity = 10;
    a.unread = 3;
    let mut b = Chat::new("2@s.whatsapp.net".into(), "Bob".into());
    b.last_activity = 20;
    b.locked = true;
    b.unread = 5;
    app.chats = vec![b, a];
    app.settings.set_chat_lock_code(Some("1234"));

    // Hidden from the list, search, and the unread badge.
    let names: Vec<&str> = app
        .visible_chats()
        .iter()
        .map(|chat| chat.name.as_str())
        .collect();
    assert_eq!(names, vec!["Ada"]);
    app.search = "bob".into();
    assert!(app.visible_chats().is_empty());
    assert_eq!(app.unread_chat_count(), 1);
    assert_eq!(app.unread_chats(ChatFilter::All), 1);

    // Typing the code reveals the entry; opening the folder shows only
    // the locked chats; editing the search away hides them again.
    assert!(!app.secret_code_matched());
    app.search = "1234".into();
    assert!(app.secret_code_matched());
    app.locked_folder = true;
    let names: Vec<&str> = app
        .visible_chats()
        .iter()
        .map(|chat| chat.name.as_str())
        .collect();
    assert_eq!(names, vec!["Bob"]);
    assert_eq!(app.locked_count(), 1);
    app.search = "123".into();
    assert_eq!(
        app.visible_chats()
            .iter()
            .map(|chat| chat.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Ada"]
    );
    app.apply(Action::Search("123".into()), &egui::Context::default());
    assert!(!app.locked_folder);
    app.apply(Action::Search(String::new()), &egui::Context::default());
    let names: Vec<&str> = app
        .visible_chats()
        .iter()
        .map(|chat| chat.name.as_str())
        .collect();
    assert_eq!(names, vec!["Ada"]);
}

#[test]
fn locked_chat_code_hint_is_shown_once() {
    let mut app = app();
    let mut chat = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    chat.locked = true;
    app.chats.push(chat);

    assert!(app.should_show_chat_lock_hint());
    app.apply(Action::DismissChatLockHint, &egui::Context::default());
    assert!(!app.should_show_chat_lock_hint());
}

#[test]
fn locking_the_open_chat_closes_it() {
    let mut app = app();
    let id: ChatId = "2@s.whatsapp.net".into();
    app.chats = vec![Chat::new(id.clone(), "Bob".into())];
    app.open_chat = Some(id.clone());
    app.locked_folder = true;
    app.apply(Action::SetLocked(id, true), &egui::Context::default());
    assert!(app.open_chat.is_none());
    assert!(app.chats[0].locked);
}

#[test]
fn a_remote_lock_closes_the_chat_and_hides_search_hits() {
    let mut app = app();
    let id: ChatId = "2@s.whatsapp.net".into();
    app.chats = vec![Chat::new(id.clone(), "Bob".into())];
    app.open_chat = Some(id.clone());
    app.search_hits.push(message(&id, "m", 1));
    app.composer = "Synthetic draft".into();
    let mut chat = app.chats[0].clone();
    chat.archived = true;
    chat.locked = true;
    app.handle_chat_updated(chat, true);
    assert!(app.open_chat.is_none());
    assert!(app.search_hits.is_empty());
    assert!(app.composer.is_empty());
    assert_eq!(
        app.drafts.get(&id).map(String::as_str),
        Some("Synthetic draft")
    );
    // A locked chat never contributes an archived row either.
    assert_eq!(app.archived_count(), 0);

    // Reopening it needs the folder open with the code typed.
    app.open_chat(id.clone());
    assert!(app.open_chat.is_none());
    app.settings.set_chat_lock_code(Some("1234"));
    app.search = "1234".into();
    app.locked_folder = true;
    app.open_chat(id.clone());
    assert_eq!(app.open_chat.as_deref(), Some(id.as_str()));
}

#[test]
fn desktop_handlers_are_validated_even_for_archived_urls() {
    let mut app = app();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |_| {
        app.apply(Action::OpenUrl("file:///fixture.exe".into()), &ctx);
        app.apply(
            Action::OpenFile(PathBuf::from("/fixture/program.exe")),
            &ctx,
        );
    });
    output.textures_delta.clear();
    assert!(
        output
            .platform_output
            .commands
            .iter()
            .all(|command| !matches!(command, egui::OutputCommand::OpenUrl(_)))
    );
    assert!(
        app.actions
            .iter()
            .any(|action| matches!(action, Action::OpenFolder(_)))
    );
}

#[test]
fn locked_last_chat_is_not_restored_from_a_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let settings = Settings {
        last_chat: Some("locked".into()),
        restore_last_chat: true,
        ..Default::default()
    };
    let (mut app, events) = App::headless(AppDirs::under(root.path()), settings);
    let mut chat = Chat::new("locked".into(), "Fixture".into());
    chat.locked = true;
    events.send(Event::Chats(vec![chat])).unwrap();
    app.handle_events();
    assert!(app.open_chat.is_none());
    assert!(app.conversations.is_empty());
}

#[test]
fn the_last_chat_stays_closed_unless_restore_is_on() {
    let closed = Settings {
        last_chat: Some("1@s.whatsapp.net".into()),
        ..Default::default()
    };
    let root = tempfile::tempdir().unwrap();
    let (app, _) = App::headless(AppDirs::under(root.path()), closed);
    assert!(app.open_chat.is_none());
    assert_eq!(app.settings.last_chat.as_deref(), Some("1@s.whatsapp.net"));

    let open = Settings {
        last_chat: Some("1@s.whatsapp.net".into()),
        restore_last_chat: true,
        ..Default::default()
    };
    let root = tempfile::tempdir().unwrap();
    let (app, _) = App::headless(AppDirs::under(root.path()), open);
    assert_eq!(app.open_chat.as_deref(), Some("1@s.whatsapp.net"));
}

#[test]
fn pinned_order_survives_new_messages_and_legacy_pin_ties() {
    let mut app = app();
    for (id, pin, activity) in [("a", 100, 999), ("b", 200, 1), ("c", 0, 0), ("d", 0, 900)] {
        let mut chat = Chat::new(id.into(), id.into());
        chat.pinned = true;
        chat.pinned_at = pin;
        chat.last_activity = activity;
        app.chats.push(chat);
    }
    let order = |app: &App| {
        app.visible_chats()
            .iter()
            .map(|chat| chat.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&app), ["b", "a", "c", "d"]);
    app.chats[0].last_activity = 10_000;
    app.chats[2].last_activity = 20_000;
    assert_eq!(order(&app), ["b", "a", "c", "d"]);
}

#[test]
fn chat_and_contact_search_ignore_composed_and_decomposed_accents() {
    let mut app = app();
    app.chats
        .push(Chat::new("1@s.whatsapp.net".into(), "Ángel".into()));
    let contact = Contact {
        id: "2@s.whatsapp.net".into(),
        full_name: Some("A\u{301}ngel".into()),
        first_name: None,
        push_name: None,
    };
    app.contacts.insert(contact);
    for query in ["angel", "ÁNGEL", "A\u{301}ngel"] {
        app.search = query.into();
        assert_eq!(app.visible_chats().len(), 1, "{query}");
        assert_eq!(app.matching_contacts().len(), 1, "{query}");
    }
    assert_eq!(app.chats[0].name, "Ángel");
    app.search = "bob".into();
    assert!(app.visible_chats().is_empty());
    assert!(app.matching_contacts().is_empty());
}

#[test]
fn closing_a_chat_preserves_its_text_draft() {
    let mut app = app();
    let id = "1@s.whatsapp.net";
    app.chats.push(Chat::new(id.into(), "Ada".into()));
    app.open_chat(id.into());
    app.composer = "unfinished message".into();
    app.actions.push(Action::CloseChat);
    app.apply_actions(&egui::Context::default());
    assert!(app.open_chat.is_none());
    app.open_chat(id.into());
    assert_eq!(app.composer, "unfinished message");
}

#[test]
fn a_chat_with_its_own_speed_keeps_it_and_leaves_settings_alone() {
    let mut app = app();
    let ctx = egui::Context::default();
    let (own, other) = ("1@s.whatsapp.net", "2@s.whatsapp.net");
    app.chats.push(Chat::new(own.into(), "Ada".into()));
    app.chats.push(Chat::new(other.into(), "Bob".into()));
    app.apply(Action::SetVoiceSpeed(2.0), &ctx);

    app.open_chat(own.into());
    app.apply(
        Action::SetChatVoiceSpeed {
            chat: own.into(),
            speed: Some(1.0),
        },
        &ctx,
    );
    assert_eq!(app.voice_speed_in(Some(own)), 1.0);
    assert_eq!(app.player.speed(), 1.0);
    assert_eq!(app.voice_speed_in(Some(other)), 2.0);

    // Settings leave a chat with its own speed alone.
    app.apply(
        Action::SetChatVoiceSpeed {
            chat: own.into(),
            speed: Some(1.5),
        },
        &ctx,
    );
    app.open_chat(other.into());
    app.apply(Action::SetVoiceSpeed(1.25), &ctx);
    assert_eq!(app.settings.voice_speed, 1.25);
    assert_eq!(app.chat(own).unwrap().voice_speed, Some(1.5));

    // A clip from that chat still playing in another chat keeps the
    // chat's speed when Settings change, and follows the chat's own.
    app.voice_clip_chat = Some(own.into());
    app.apply(Action::SetVoiceSpeed(2.0), &ctx);
    assert_eq!(app.settings.voice_speed, 2.0);
    assert_eq!(app.player.speed(), 1.5);
    app.apply(
        Action::SetChatVoiceSpeed {
            chat: own.into(),
            speed: Some(1.0),
        },
        &ctx,
    );
    assert_eq!(app.player.speed(), 1.0);
    app.voice_clip_chat = None;
    app.apply(Action::SetVoiceSpeed(1.25), &ctx);

    // Back to Default, the chat follows Settings again.
    app.apply(
        Action::SetChatVoiceSpeed {
            chat: own.into(),
            speed: None,
        },
        &ctx,
    );
    assert_eq!(app.voice_speed_in(Some(own)), 1.25);
}

#[test]
fn a_saved_speed_between_choices_snaps_to_one() {
    let root = std::env::temp_dir().join(format!("zapfast-speed-{}", std::process::id()));
    let settings = Settings {
        voice_speed: 1.3,
        ..Settings::default()
    };
    let app = App::headless(AppDirs::under(&root), settings).0;
    assert_eq!(app.player.speed(), 1.25);
    assert_eq!(app.settings.voice_speed, 1.25);
}

#[test]
fn direct_speed_selection_reaches_player_and_settings() {
    let mut app = app();
    let ctx = egui::Context::default();

    for speed in crate::audio::SPEEDS {
        app.apply(Action::SetVoiceSpeed(speed), &ctx);
        assert_eq!(app.player.speed(), speed);
        assert_eq!(app.settings.voice_speed, speed);
    }

    app.apply(Action::SetVoiceSpeed(4.0), &ctx);
    assert_eq!(
        app.settings.voice_speed,
        crate::audio::SPEEDS[crate::audio::SPEEDS.len() - 1]
    );
}

#[test]
fn opening_a_chat_keeps_drafts_apart() {
    let mut app = app();
    app.chats
        .push(Chat::new("1@s.whatsapp.net".into(), "Ada".into()));
    app.chats
        .push(Chat::new("2@s.whatsapp.net".into(), "Bob".into()));
    app.open_chat("1@s.whatsapp.net".into());
    app.composer = "hello ada".into();
    app.open_chat("2@s.whatsapp.net".into());
    assert_eq!(app.composer, "");
    app.open_chat("1@s.whatsapp.net".into());
    assert_eq!(app.composer, "hello ada");
    assert_eq!(app.settings.last_chat.as_deref(), Some("1@s.whatsapp.net"));
}

#[test]
fn selected_mentions_become_wire_tokens_and_context_jids() {
    let mut app = app();
    let chat_id = "123@g.us";
    let member = "491702222222@s.whatsapp.net";
    let mut chat = Chat::new(chat_id.into(), "Group".into());
    chat.participants.push(member.into());
    app.chats.push(chat);
    app.composer_mentions.push(ComposerMention {
        id: member.into(),
        name: "Mira Example".into(),
    });

    let (text, mentions) = app.encode_composer_mentions(chat_id, "hello @Mira Example".into());

    assert_eq!(text, "hello @491702222222");
    assert_eq!(mentions, vec![member]);
}

#[test]
fn existing_wire_mentions_survive_an_edit() {
    let mut app = app();
    let chat_id = "123@g.us";
    let member = "491702222222@s.whatsapp.net";
    let mut chat = Chat::new(chat_id.into(), "Group".into());
    chat.participants.push(member.into());
    app.chats.push(chat);

    let (text, mentions) = app.encode_composer_mentions(chat_id, "still @491702222222!".into());

    assert_eq!(text, "still @491702222222!");
    assert_eq!(mentions, vec![member]);
}

#[test]
fn editing_a_selected_name_drops_its_mention() {
    let mut app = app();
    let chat_id = "123@g.us";
    let member = "491702222222@s.whatsapp.net";
    let mut chat = Chat::new(chat_id.into(), "Group".into());
    chat.participants.push(member.into());
    app.chats.push(chat);
    app.composer_mentions.push(ComposerMention {
        id: member.into(),
        name: "Mira".into(),
    });

    let (text, mentions) = app.encode_composer_mentions(chat_id, "hello @Miranda".into());

    assert_eq!(text, "hello @Miranda");
    assert!(mentions.is_empty());
}

fn group_chat(members: usize) -> Chat {
    let mut chat = Chat::new("123@g.us".into(), "Group".into());
    chat.participants = (0..members)
        .map(|index| format!("{index}@s.whatsapp.net"))
        .collect();
    chat
}

#[test]
fn a_localized_everyone_word_becomes_the_visible_token() {
    let mut app = app();
    app.locale = Locale::PortugueseBrazil;
    app.chats.push(group_chat(3));

    let (text, mentions) =
        app.encode_composer_mentions("123@g.us", "oi @todos, mail@todos.com @todosX".into());

    assert_eq!(text, "oi @all, mail@todos.com @todosX");
    assert!(mentions.is_empty());
}

#[test]
fn english_leaves_a_portuguese_everyone_word_alone() {
    let mut app = app();
    app.chats.push(group_chat(3));

    let (text, _) = app.encode_composer_mentions("123@g.us", "hi @todos and @all".into());

    assert_eq!(text, "hi @todos and @all");
}

#[test]
fn everyone_is_not_rewritten_when_the_group_disallows_it() {
    let mut app = app();
    app.locale = Locale::PortugueseBrazil;
    let chat = group_chat(33);
    assert!(!chat.can_mention_everyone());
    app.chats.push(chat);

    let (text, _) = app.encode_composer_mentions("123@g.us", "oi @todos @all".into());

    assert_eq!(text, "oi @todos @all");
}

#[test]
fn everyone_is_offered_only_when_the_group_allows_it() {
    let mut app = app();
    app.locale = Locale::PortugueseBrazil;
    let small = group_chat(3);
    let offered = app.mention_candidates(&small, "to");
    assert_eq!(offered[0].0, crate::mentions::ALL_ID);
    assert!(
        app.mention_candidates(&small, "mira")
            .iter()
            .all(|(id, _)| id != crate::mentions::ALL_ID)
    );

    let mut large = group_chat(33);
    assert!(
        app.mention_candidates(&large, "")
            .iter()
            .all(|(id, _)| id != crate::mentions::ALL_ID)
    );
    large.admin = true;
    assert_eq!(
        app.mention_candidates(&large, "all")[0].0,
        crate::mentions::ALL_ID
    );

    let direct = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
    assert!(app.mention_candidates(&direct, "").is_empty());
}

#[test]
fn a_member_picked_after_another_trigger_goes_out_as_a_mention() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.settings.mention_trigger = crate::settings::MentionTrigger::Slash;
    app.chats.push(group_chat(3));
    app.open_chat("123@g.us".into());
    app.composer = "hi /mi".into();

    app.apply(
        Action::InsertMention {
            id: "1@s.whatsapp.net".into(),
            name: "Mira".into(),
            start: 3,
            end: app.composer.len(),
        },
        &ctx,
    );
    assert_eq!(app.composer, "hi @Mira ");
    assert_eq!(app.composer_mention_ranges(), vec![3..8]);

    let (text, mentions) = app.encode_composer_mentions("123@g.us", app.composer.clone());
    assert_eq!(text, "hi @1 ");
    assert_eq!(mentions, vec!["1@s.whatsapp.net".to_owned()]);
}

#[test]
fn repicking_an_erased_mention_uses_the_new_member_even_with_the_same_name() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.chats.push(group_chat(3));
    app.open_chat("123@g.us".into());

    for member in ["1@s.whatsapp.net", "2@s.whatsapp.net"] {
        // The second query replaces the previously selected mention after
        // its name has been deleted and typed again.
        app.composer = "@Alex".into();
        app.apply(
            Action::InsertMention {
                id: member.into(),
                name: "Alex".into(),
                start: 0,
                end: app.composer.len(),
            },
            &ctx,
        );
    }

    let (text, mentions) = app.encode_composer_mentions("123@g.us", app.composer.clone());
    assert_eq!(text, "@2 ");
    assert_eq!(mentions, vec!["2@s.whatsapp.net".to_owned()]);
}

#[test]
fn a_trigger_settings_did_not_pick_inserts_nothing() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.chats.push(group_chat(3));
    app.open_chat("123@g.us".into());
    app.composer = "hi /mi".into();
    app.apply(
        Action::InsertMention {
            id: "1@s.whatsapp.net".into(),
            name: "Mira".into(),
            start: 3,
            end: app.composer.len(),
        },
        &ctx,
    );
    assert_eq!(app.composer, "hi /mi");
    assert!(app.composer_mentions.is_empty());
}

#[test]
fn choosing_everyone_inserts_the_visible_token() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.chats.push(group_chat(3));
    app.open_chat("123@g.us".into());
    app.composer = "@tod".into();

    app.apply(
        Action::InsertMention {
            id: crate::mentions::ALL_ID.into(),
            name: "all".into(),
            start: 0,
            end: app.composer.len(),
        },
        &ctx,
    );

    assert_eq!(app.composer, "@all ");
    assert!(app.composer_mentions.is_empty());

    app.composer = "@all".into();
    app.chats[0].participants = (0..33)
        .map(|index| format!("{index}@s.whatsapp.net"))
        .collect();
    app.apply(
        Action::InsertMention {
            id: crate::mentions::ALL_ID.into(),
            name: "all".into(),
            start: 0,
            end: app.composer.len(),
        },
        &ctx,
    );
    assert_eq!(
        app.composer, "@all",
        "a large group hides it from non-admins"
    );
}

#[test]
fn dismissing_shortcut_hints_persists_and_focusing_keeps_the_draft() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.composer = "Unsent draft".into();
    app.focus_search = true;
    app.apply(Action::SetShortcutHints(false), &ctx);
    assert!(!app.settings.show_shortcut_hints);
    assert!(app.settings_dirty);
    app.apply(Action::SetShortcutHints(true), &ctx);
    assert!(
        app.settings.show_shortcut_hints,
        "the shortcuts dialog brings them back"
    );
    app.apply(Action::FocusComposer, &ctx);
    assert!(app.focus_composer);
    assert!(!app.focus_search);
    assert_eq!(app.composer, "Unsent draft");
}

#[test]
fn returning_to_a_conversation_refocuses_the_composer() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.open_chat = Some("1@s.whatsapp.net".into());
    app.page = Page::Settings;

    app.apply(Action::Open(Page::Chats), &ctx);

    assert!(app.focus_composer);
}

#[test]
fn recreating_the_window_refocuses_the_composer() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.open_chat = Some("1@s.whatsapp.net".into());

    app.attach(&ctx);

    assert!(app.focus_composer);
}

/// Plain egui text (a label, a tooltip) gets its emoji in colour from
/// the plugin, while a line laid out with placeholders gets exactly one
/// picture, its own, and no second one from the plugin.
#[test]
fn plain_text_emoji_are_coloured_without_painting_placeholders_twice() {
    use egui::epaint::{Shape, TextureId};
    fn pictures(shape: &Shape) -> usize {
        match shape {
            Shape::Vec(shapes) => shapes.iter().map(pictures).sum(),
            Shape::Mesh(mesh) if mesh.texture_id != TextureId::default() => 1,
            _ => 0,
        }
    }
    assert!(
        crate::emoji::available(),
        "the bundled font is always there"
    );
    let mut app = app();
    let ctx = egui::Context::default();
    app.attach(&ctx);
    let count = |draw: &dyn Fn(&mut egui::Ui)| {
        let mut total = 0;
        // A new area is measured in its first frame and drawn after.
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| draw(ui));
            output.textures_delta.clear();
            total = output
                .shapes
                .iter()
                .map(|clipped| pictures(&clipped.shape))
                .sum::<usize>();
        }
        total
    };
    assert_eq!(count(&|ui| drop(ui.label("plain 😀"))), 1, "a label");
    assert_eq!(
        count(&|ui| {
            egui::Area::new(egui::Id::new("tip"))
                .order(egui::Order::Tooltip)
                .show(ui.ctx(), |ui| ui.label("tip 👍🏽"));
        }),
        1,
        "a tooltip"
    );
    assert_eq!(
        count(&|ui| {
            let line = crate::ui::widgets::line(
                ui,
                "placeholder 😀",
                egui::FontId::proportional(14.0),
                egui::Color32::WHITE,
                300.0,
                1,
            );
            line.paint(ui, egui::pos2(0.0, 0.0), egui::Color32::WHITE);
        }),
        1,
        "a placeholder line"
    );
}

#[test]
fn returning_to_a_conversation_does_not_interrupt_search() {
    let mut app = app();
    let ctx = egui::Context::default();
    app.open_chat = Some("1@s.whatsapp.net".into());
    app.page = Page::Settings;
    app.search = "ada".into();

    app.apply(Action::Open(Page::Chats), &ctx);

    assert!(!app.focus_composer);

    app.search.clear();
    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("chat-search")));
    app.dialog = Some(Dialog::About);
    app.apply(Action::CloseDialog, &ctx);
    assert!(!app.focus_composer);
}

#[test]
fn names_fall_back_from_contacts_to_phones() {
    let mut app = app();
    app.contacts.insert(Contact {
        id: "1@s.whatsapp.net".into(),
        full_name: Some("Ada".into()),
        first_name: None,
        push_name: None,
    });
    assert_eq!(app.display_name("1@s.whatsapp.net"), "Ada");
    assert_eq!(
        app.display_name("393331234567@s.whatsapp.net"),
        "+39 333 123 4567"
    );
    assert_eq!(app.display_name("42@lid"), "Unknown");
    app.contacts.insert(Contact {
        id: "42@lid".into(),
        full_name: None,
        first_name: None,
        push_name: Some("Bob".into()),
    });
    assert_eq!(app.display_name("42@lid"), "~Bob");
    app.me = Some("42@lid".into());
    assert_eq!(app.display_name("42@lid"), "You");
}

/// The window keeps the contact the worker sent, not a copy of it, until
/// a newer one for the same person replaces it.
#[test]
fn the_window_keeps_the_contact_the_worker_sent() {
    let mut app = app();
    let sent = std::sync::Arc::new(Contact {
        id: "1@s.whatsapp.net".into(),
        full_name: Some("Ada".into()),
        ..Contact::default()
    });
    app.apply_backend_event(Event::Contacts(vec![std::sync::Arc::clone(&sent)]), true);
    assert!(std::ptr::eq(
        app.contacts.get("1@s.whatsapp.net").unwrap(),
        &*sent
    ));
    assert_eq!(app.display_name("1@s.whatsapp.net"), "Ada");

    let renamed = Contact {
        full_name: Some("Ada Lovelace".into()),
        ..(*sent).clone()
    };
    app.apply_backend_event(Event::Contacts(vec![renamed.into()]), true);
    assert_eq!(app.display_name("1@s.whatsapp.net"), "Ada Lovelace");
    assert_eq!(
        sent.full_name.as_deref(),
        Some("Ada"),
        "the old one is left as it was"
    );
}

#[test]
fn an_archived_phone_name_is_grouped_again() {
    // Unnamed chats keep the number as it was formatted when they were
    // filed, which used to split every country code after two digits.
    let mut app = app();
    app.chats.push(Chat::new(
        "15551234567@s.whatsapp.net".into(),
        "+15 551 234 567".into(),
    ));
    app.chats.push(Chat::new(
        "5511999999999@s.whatsapp.net".into(),
        "+55 (11) 99999-9999".into(),
    ));
    assert_eq!(
        app.display_name("15551234567@s.whatsapp.net"),
        "+1 555 123 4567"
    );
    assert_eq!(
        app.display_name("5511999999999@s.whatsapp.net"),
        "+55 (11) 99999-9999"
    );
    // Without a number in the id there is nothing to format afresh.
    app.chats
        .push(Chat::new("42@lid".into(), "+1 555 123 4567".into()));
    assert_eq!(app.display_name("42@lid"), "+1 555 123 4567");
    app.chats.push(Chat::new("43@lid".into(), "43".into()));
    assert_eq!(app.display_name("43@lid"), "Unknown");
}
