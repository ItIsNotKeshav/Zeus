//! Shortcuts, account, linking, contact, and chat dialogs.

use egui::{Align, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, pos2, vec2};

use super::{controls, widgets};
use crate::app::App;
use crate::model::{Action, Dialog};
use crate::theme::{self, Icon};

pub fn show(app: &mut App, ctx: &egui::Context) {
    let id = egui::Id::new("dialog");
    if app.dialog != Some(Dialog::StickerMaker) {
        release_sticker_maker(ctx);
    }
    if !matches!(app.dialog, Some(Dialog::MemberTag(_))) {
        ctx.data_mut(|data| {
            data.remove::<(String, String)>(egui::Id::new("member-tag-primed"));
        });
    }
    let Some(dialog) = app.dialog.clone() else {
        return;
    };
    // The reaction list is a small popup at the pill, not a modal.
    if let Dialog::Reactions { chat, message } = &dialog {
        super::reaction_list::popup(app, ctx, chat, message);
        return;
    }
    let palette = app.palette;
    let frame = Frame::new()
        .fill(palette.menu_glass())
        .stroke(Stroke::new(1.0, palette.outline))
        .corner_radius(CornerRadius::same(theme::RADIUS_DIALOG))
        .inner_margin(Margin::same(22))
        .shadow(palette.modal_shadow());
    // Under the backdrop and the dialog, the window behind it frosted.
    let frost = super::widgets::Frost::reserve(
        ctx,
        egui::LayerId::new(egui::Order::Foreground, id),
        theme::RADIUS_DIALOG,
    );
    let mut content = None;
    let response = egui::Modal::new(id)
        .frame(frame)
        .backdrop_color(palette.shadow)
        .show(ctx, |ui| {
            ui.set_width(match dialog {
                Dialog::Shortcuts => shortcuts_width(ui.ctx().content_rect().width()),
                Dialog::About => 380.0,
                Dialog::ConfirmUnlink => 380.0,
                Dialog::ConfirmRemoveAccount(_) => 380.0,
                Dialog::ConfirmClearMediaCache(_) => 380.0,
                Dialog::ConfirmLeaveGroup(_) => 380.0,
                Dialog::PairWithPhone => 380.0,
                Dialog::NewContact => 380.0,
                Dialog::NewChat => 420.0,
                Dialog::UnlockLockedChats | Dialog::ConfirmLockChat(_) => 380.0,
                Dialog::ConfirmBlock { .. } => 380.0,
                Dialog::BlockedContacts => 420.0,
                Dialog::ConfirmDeleteChat(_) | Dialog::JoinGroup | Dialog::ConfirmStartOver => {
                    380.0
                }
                Dialog::ConfirmClearChat(_) => 380.0,
                Dialog::ExportChat { .. } => {
                    380.0_f32.min((ui.ctx().content_rect().width() - 48.0).max(180.0))
                }
                Dialog::ConfirmDeleteMessage { .. } | Dialog::ConfirmDeleteSelection { .. } => {
                    380.0
                }
                Dialog::ConfirmRemoveStickerPack { .. } => 380.0,
                Dialog::StickerPack => 420.0,
                Dialog::StickerMaker => 440.0,
                Dialog::Forward { .. } => {
                    let width = ui.ctx().content_rect().width();
                    (width * 0.6)
                        .clamp(420.0, 760.0)
                        .min((width - 48.0).max(1.0))
                }
                Dialog::CreatePoll(_) => 420.0,
                Dialog::ScheduleMessage(_) | Dialog::ScheduledMessages(_) => 420.0,
                Dialog::SendLocation(_) => 420.0,
                Dialog::PollResults { .. }
                | Dialog::InteractiveList { .. }
                | Dialog::MessageInfo { .. } => {
                    420.0_f32.min((ui.ctx().content_rect().width() - 64.0).max(180.0))
                }
                Dialog::Labels => 460.0,
                Dialog::Reactions { .. } => 290.0,
                Dialog::AddGroupMembers(_) => 420.0,
                Dialog::ConfirmResetInviteLink(_)
                | Dialog::ConfirmRemoveMember { .. }
                | Dialog::MemberTag(_)
                | Dialog::ConfirmJoinCallLink { .. } => 380.0,
            });
            ui.spacing_mut().item_spacing.y = 8.0;
            match dialog {
                Dialog::CreatePoll(chat) => super::polls::create(app, ui, &chat),
                Dialog::ScheduleMessage(chat) => super::scheduled::compose(app, ui, &chat),
                Dialog::ScheduledMessages(chat) => super::scheduled::list(app, ui, &chat),
                Dialog::SendLocation(chat) => super::locations::send(app, ui, &chat),
                Dialog::PollResults { chat, message } => {
                    super::polls::results(app, ui, &chat, &message)
                }
                Dialog::InteractiveList {
                    chat,
                    message,
                    button,
                } => interactive_list(app, ui, &chat, &message, button),
                Dialog::Labels => super::labels::manager(app, ui, &palette),
                Dialog::Shortcuts => shortcuts(app, ui),
                Dialog::About => about(app, ui),
                Dialog::ConfirmUnlink => confirm_unlink(app, ui),
                Dialog::ConfirmRemoveAccount(id) => confirm_remove(app, ui, id),
                Dialog::ConfirmClearMediaCache(id) => confirm_clear_media(app, ui, id),
                Dialog::ConfirmLeaveGroup(id) => confirm_leave_group(app, ui, &id),
                Dialog::PairWithPhone => pair_with_phone(app, ui),
                Dialog::NewContact => new_contact(app, ui),
                Dialog::NewChat => new_chat(app, ui),
                Dialog::UnlockLockedChats => unlock_locked_chats(app, ui),
                Dialog::ConfirmLockChat(id) => confirm_lock_chat(app, ui, &id),
                Dialog::BlockedContacts => super::blocking::list(app, ui),
                Dialog::ConfirmBlock { chat, blocked, .. } => {
                    super::blocking::confirmation(app, ui, &chat, blocked)
                }
                Dialog::ConfirmDeleteChat(id) => confirm_delete_chat(app, ui, &id),
                Dialog::ConfirmClearChat(id) => confirm_clear_chat(app, ui, &id),
                Dialog::ExportChat {
                    chat,
                    include_media,
                } => super::chat_export::show(app, ui, &chat, include_media),
                Dialog::ConfirmDeleteMessage {
                    chat,
                    message,
                    for_everyone,
                } => confirm_delete_message(app, ui, &chat, &message, for_everyone),
                Dialog::ConfirmRemoveStickerPack { name, dir } => {
                    confirm_remove_sticker_pack(app, ui, &name, dir)
                }
                Dialog::ConfirmDeleteSelection {
                    chat,
                    messages,
                    for_everyone,
                } => {
                    confirm_delete_messages(app, ui, &chat, &messages, for_everyone, true);
                }
                Dialog::Forward { messages, .. } => forward(app, ui, &messages),
                Dialog::JoinGroup => join_group(app, ui),
                Dialog::ConfirmStartOver => confirm_start_over(app, ui),
                Dialog::StickerPack => sticker_pack(app, ui),
                Dialog::StickerMaker => sticker_maker(app, ui),
                Dialog::Reactions { chat, message } => {
                    super::reaction_list::show(app, ui, &chat, &message)
                }
                Dialog::MessageInfo { chat, message } => {
                    super::message_info::show(app, ui, &chat, &message)
                }
                Dialog::AddGroupMembers(_) => {
                    if app.new_group.is_some() {
                        super::new_group::show(app, ui);
                    } else {
                        app.actions.push(Action::CloseDialog);
                    }
                }
                Dialog::ConfirmResetInviteLink(chat) => confirm_reset_invite_link(app, ui, &chat),
                Dialog::ConfirmRemoveMember { chat, member } => {
                    confirm_remove_member(app, ui, &chat, &member)
                }
                Dialog::MemberTag(chat) => member_tag(app, ui, &chat),
                Dialog::ConfirmJoinCallLink { token, video } => {
                    confirm_join_call_link(app, ui, token, video)
                }
            }
            content = Some(ui.min_rect());
        });
    if let Some(content) = content {
        let outline = frame.widget_rect(content);
        frost.place(outline);
        // Eases in about its middle as a panel, and leaves the same way.
        super::closing::surface(
            ctx,
            egui::LayerId::new(egui::Order::Foreground, id),
            outline.center(),
            theme::MOTION_PANEL,
        );
    }
    #[cfg(any(test, feature = "demo"))]
    if matches!(app.dialog, Some(Dialog::Forward { .. })) {
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new(("forward-layout", "modal")),
                response.response.rect,
            )
        });
    }
    if response.should_close() {
        app.actions.push(Action::CloseDialog);
    }
}

fn interactive_list(app: &mut App, ui: &mut egui::Ui, chat: &str, message: &str, button: usize) {
    use super::widgets;
    use crate::model::{Content, InteractiveAction};

    let palette = app.palette;
    let row = app
        .conversations
        .get(chat)
        .and_then(|c| c.message(message))
        .cloned();
    let selected = row.as_ref().and_then(|row| match &row.content {
        Content::Interactive {
            card: Some(card), ..
        } => card.buttons.get(button),
        _ => None,
    });
    ui.horizontal(|ui| {
        let default_label = crate::i18n::gettext(app.locale, "Choose an option");
        let label = selected.map_or(default_label.as_ref(), |button| button.label.as_str());
        let heading = widgets::line(
            ui,
            label,
            theme::semibold(theme::TEXT_TITLE),
            palette.text,
            (ui.available_width() - 36.0).max(1.0),
            2,
        );
        let (rect, _) = ui.allocate_exact_size(heading.size(), Sense::hover());
        heading.paint(ui, rect.min, palette.text);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(
                ui,
                Icon::X,
                16.0,
                palette.secondary,
                palette.text,
                &crate::i18n::gettext(app.locale, "Close"),
            )
            .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
    let Some(InteractiveAction::Select(options)) = selected.map(|button| &button.action) else {
        widgets::rich_text(
            ui,
            &crate::i18n::gettext(app.locale, "This list is no longer available."),
            theme::regular(theme::TEXT_BODY),
            palette.secondary,
        );
        return;
    };
    let available = row.as_ref().is_some_and(|row| !row.from_me && !row.edited)
        && app.chat(chat).is_some_and(|chat| chat.can_send());
    let pending = app
        .interactive_sending
        .contains(&(chat.to_owned(), message.to_owned()));
    let enabled = available && app.link.is_connected() && !pending;
    if !enabled {
        let reason = if !available {
            crate::i18n::gettext(app.locale, "This list can no longer receive replies.")
        } else if pending {
            crate::i18n::gettext(app.locale, "Sending reply…")
        } else {
            crate::i18n::gettext(app.locale, "Connect to WhatsApp to reply")
        };
        widgets::rich_text(
            ui,
            &reason,
            theme::regular(theme::TEXT_CONTROL),
            palette.secondary,
        );
    }
    ui.add_space(crate::theme::SPACE_S);
    let height = (ui.ctx().content_rect().height() - 200.0).clamp(100.0, 420.0);
    egui::ScrollArea::vertical()
        .id_salt(("interactive-list", chat, message, button))
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let mut section = "";
                for (choice, option) in options.iter().enumerate() {
                    if section != option.section {
                        section = &option.section;
                        if !section.is_empty() {
                            ui.add_space(crate::theme::SPACE_S);
                            widgets::rich_text(
                                ui,
                                section,
                                theme::semibold(theme::TEXT_CAPTION),
                                palette.secondary,
                            );
                            ui.add_space(crate::theme::SPACE_XS);
                        }
                    }
                    let id = super::conversation::bubble_id(chat, message).with((
                        "interactive-option",
                        button,
                        choice,
                    ));
                    if interactive_option(ui, &palette, option, id).clicked() {
                        app.actions.push(Action::ReplyInteractive {
                            chat: chat.to_owned(),
                            message: message.to_owned(),
                            button,
                            choice: Some(choice),
                        });
                        app.actions.push(Action::CloseDialog);
                    }
                }
            });
        });
}

/// List choices preserve emoji and wrap their descriptions without clipping.
fn interactive_option(
    ui: &mut egui::Ui,
    palette: &crate::theme::Palette,
    option: &crate::model::InteractiveOption,
    id: egui::Id,
) -> egui::Response {
    let width = ui.available_width().max(1.0);
    let title = super::widgets::line(
        ui,
        &option.title,
        theme::medium(theme::TEXT_BODY),
        palette.text,
        (width - 52.0).max(1.0),
        2,
    );
    let description = (!option.description.is_empty()).then(|| {
        super::widgets::line(
            ui,
            &option.description,
            theme::regular(theme::TEXT_CAPTION),
            palette.secondary,
            (width - 52.0).max(1.0),
            3,
        )
    });
    let height =
        (title.size().y + description.as_ref().map_or(0.0, |line| line.size().y + 4.0) + 20.0)
            .max(60.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let sense = if ui.is_enabled() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &option.title)
    });
    ui.ctx().data_mut(|data| data.insert_temp(id, rect));
    if ui.is_enabled() && (response.hovered() || response.has_focus()) {
        ui.painter().rect_filled(
            rect,
            8.0,
            palette
                .text
                .gamma_multiply(if response.is_pointer_button_down_on() {
                    0.10
                } else {
                    0.06
                }),
        );
    }
    ui.painter().circle_stroke(
        egui::pos2(rect.right() - 18.0, rect.center().y),
        7.0,
        Stroke::new(1.5, palette.secondary),
    );
    theme::reveal_focus(&response);
    let pos = rect.min + vec2(10.0, 10.0);
    title.paint(ui, pos, palette.text);
    if let Some(description) = description {
        description.paint(ui, pos + vec2(0.0, title.size().y + 4.0), palette.secondary);
    }
    if ui.is_enabled() {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn unlock_locked_chats(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let setup = app.settings.chat_lock_code_hash.is_none();
    let title_text = if setup {
        crate::i18n::gettext(app.locale, "Set up locked chats")
    } else {
        crate::i18n::gettext(app.locale, "Locked chats")
    };
    title(ui, app, &title_text);
    let desc_text = if setup {
        crate::i18n::gettext(
            app.locale,
            "Choose a local code to open the Locked tab. It is separate from your phone's code. This hides chats in Zeus, it does not add another encryption layer.",
        )
    } else {
        crate::i18n::gettext(
            app.locale,
            "Enter your local Zeus code. Leaving the Locked tab or closing the window locks it again.",
        )
    };
    theme::paragraph(
        ui,
        desc_text.as_ref(),
        theme::regular(theme::TEXT_CONTROL),
        palette.secondary,
    );
    let entry_id = ui.make_persistent_id("locked-code");
    let confirm_id = ui.make_persistent_id("locked-code-confirm");
    // TextEdit consumes Enter while surrendering focus. Capture and consume
    // it before drawing either editor instead of looking for it afterwards.
    let mut submit = ui
        .memory(|memory| memory.has_focus(entry_id) || (setup && memory.has_focus(confirm_id)))
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let local_code_hint = crate::i18n::gettext(app.locale, "Local code");
    let entry = controls::Field::new(&mut app.chat_lock_entry)
        .id(entry_id)
        .password()
        .hint(local_code_hint.as_ref())
        .width(f32::INFINITY)
        .show(ui, &app.palette);
    // Once, when the dialog opens. Doing it whenever nothing is focused
    // takes Tab back from Confirm in the same frame it was handed over.
    let primed = ui.id().with("locked-code-primed");
    if !ui.data(|data| data.get_temp::<bool>(primed).unwrap_or(false)) {
        ui.data_mut(|data| data.insert_temp(primed, true));
        entry.request_focus();
    }
    if setup {
        let confirm_code_hint = crate::i18n::gettext(app.locale, "Confirm code");
        controls::Field::new(&mut app.chat_lock_confirm)
            .id(confirm_id)
            .password()
            .hint(confirm_code_hint.as_ref())
            .width(f32::INFINITY)
            .show(ui, &app.palette);
    }
    if app.chat_lock_error {
        theme::paragraph(
            ui,
            crate::i18n::gettext(app.locale, "That code did not match. Try again."),
            theme::regular(theme::TEXT_CONTROL),
            palette.danger,
        );
    }
    let ready = !app.chat_lock_entry.trim().is_empty()
        && (!setup || app.chat_lock_entry.trim() == app.chat_lock_confirm.trim());
    ui.horizontal(|ui| {
        let button_label = if setup {
            crate::i18n::gettext(app.locale, "Set code and open")
        } else {
            crate::i18n::gettext(app.locale, "Open locked chats")
        };
        submit |= ui
            .add_enabled_ui(ready, |ui| {
                theme::pill_button(ui, &palette, &button_label, true)
            })
            .inner
            .clicked();
        if theme::pill_button(
            ui,
            &palette,
            &crate::i18n::gettext(app.locale, "Cancel"),
            false,
        )
        .clicked()
        {
            app.actions.push(Action::CloseDialog);
        }
    });
    if submit && ready {
        let code = std::mem::take(&mut app.chat_lock_entry);
        app.actions.push(if setup {
            Action::CreateChatLockCode(code)
        } else {
            Action::UnlockLockedFolder(code)
        });
    }
}

fn confirm_lock_chat(app: &mut App, ui: &mut egui::Ui, id: &str) {
    let palette = app.palette;
    title(
        ui,
        app,
        &crate::i18n::gettext(app.locale, "Lock this chat?"),
    );
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            app.locale,
            "This moves the chat to the Locked tab, hiding it from the normal chat list, search, unread badges, and notifications. The lock status also syncs to your phone. Open Locked with a separate local Zeus code to read it. Sending from locked chats is not supported yet.",
        ),
        theme::regular(theme::TEXT_CONTROL),
        palette.secondary,
    );
    ui.horizontal(|ui| {
        if theme::pill_button(
            ui,
            &palette,
            &crate::i18n::gettext(app.locale, "Lock chat"),
            true,
        )
        .clicked()
        {
            app.actions.push(Action::SetLocked(id.to_owned(), true));
            app.actions.push(Action::CloseDialog);
            if app.settings.chat_lock_code_hash.is_none() {
                app.actions.push(Action::OpenLockedFolder);
            }
        }
        if theme::pill_button(
            ui,
            &palette,
            &crate::i18n::gettext(app.locale, "Cancel"),
            false,
        )
        .clicked()
        {
            app.actions.push(Action::CloseDialog);
        }
    });
}

fn new_chat(app: &mut App, ui: &mut egui::Ui) {
    // Making a group turns the same dialog into its steps.
    if app.new_group.is_some() {
        super::new_group::show(app, ui);
        return;
    }
    let palette = app.palette;
    title(ui, app, &crate::i18n::gettext(app.locale, "New chat"));
    let width = ui.available_width();
    let search_hint = crate::i18n::gettext(app.locale, "Search contacts");
    let field = egui::Id::new("new-chat-search");
    // Enter opens the first match the list highlights. It is taken before
    // the field reads the key, so the field does not lose focus first. The
    // matches are worked out after the field, so they include this frame's
    // typing.
    let open_first = !app.new_chat_search.trim().is_empty()
        && ui.memory(|memory| memory.has_focus(field))
        && ui.input_mut(|input| super::keys::take_plain(input, egui::Key::Enter));
    let search = super::widgets::search_field(
        ui,
        &palette,
        field,
        &mut app.new_chat_search,
        &search_hint,
        width,
    );
    if ui.memory(|memory| memory.focused().is_none()) {
        search.request_focus();
    }
    let needle = crate::util::search_key(app.new_chat_search.trim());
    let contacts = contact_choices(app, &needle);
    let offer_self = app.offers_self(&needle);
    if let Some(contact) = contacts
        .first()
        .filter(|_| open_first && !needle.is_empty())
    {
        let name = app.display_name(&contact.id);
        app.actions.push(Action::StartChat {
            id: contact.id.clone(),
            name,
            dismiss_dialog: true,
        });
    }
    // The list is as tall as its rows, up to the space the dialog has, so a
    // search with few matches gives a short list and many give a full one.
    // Its height comes from this frame's rows, not last frame's size.
    let listed = if contacts.is_empty() && !offer_self {
        1
    } else {
        contacts.len() + usize::from(offer_self)
    };
    // New group, Add contact and ourselves come before the contacts.
    let head = 2 + usize::from(offer_self);
    let rows = 2 + listed;
    let spacing = ui.spacing().item_spacing.y;
    let content_height = rows as f32 * theme::ROW_HEIGHT + (rows - 1) as f32 * spacing;
    let room = (ui.ctx().content_rect().height() - 280.0).clamp(100.0, 420.0);
    let list_height = content_height.min(room);
    let mut area = egui::ScrollArea::vertical()
        .id_salt("new-chat-contacts")
        .max_height(list_height)
        .auto_shrink([false, true]);
    // The first match is scrolled into view once each time it changes, so
    // Enter never opens a chat the list has scrolled past. Scrolling again
    // every frame would fight the reader. It is done here rather than by the
    // row, which is not drawn while it is out of view.
    let revealed = egui::Id::new("new-chat-revealed");
    let first = contacts
        .first()
        .filter(|_| !needle.is_empty())
        .map(|contact| contact.id.clone());
    if ui.ctx().data(|data| data.get_temp::<String>(revealed)) != first {
        if first.is_some() {
            let middle = head as f32 * (theme::ROW_HEIGHT + spacing) + theme::ROW_HEIGHT / 2.0;
            area = area.vertical_scroll_offset(
                (middle - list_height / 2.0).clamp(0.0, (content_height - list_height).max(0.0)),
            );
        }
        ui.ctx().data_mut(|data| match first {
            Some(first) => {
                data.insert_temp(revealed, first);
            }
            None => data.remove::<String>(revealed),
        });
    }
    // Only the rows in view are laid out: a contact book holds thousands.
    area.show_rows(ui, theme::ROW_HEIGHT, rows, |ui, range| {
        for row in range {
            match row {
                // New group and Add contact head the list, then "Message
                // yourself", as on the phone.
                0 => {
                    let label = crate::i18n::gettext(app.locale, "New group");
                    if super::chats::action_row(app, ui, Icon::Users, &label).clicked() {
                        app.actions.push(Action::StartNewGroup);
                    }
                }
                1 => {
                    let label = crate::i18n::gettext(app.locale, "Add contact");
                    if super::chats::action_row(app, ui, Icon::Plus, &label).clicked() {
                        app.actions.push(Action::ShowDialog(Dialog::NewContact));
                    }
                }
                2 if offer_self => super::chats::self_row(app, ui),
                _ => {
                    let Some(contact) = contacts.get(row - head) else {
                        theme::text(
                            ui,
                            crate::i18n::gettext(app.locale, "No matching contacts"),
                            theme::regular(theme::TEXT_CONTROL),
                            palette.secondary,
                        );
                        continue;
                    };
                    let selected = row == head && !needle.is_empty();
                    ui.push_id(&contact.id, |ui| {
                        super::chats::contact_row(app, ui, contact, selected)
                    });
                }
            }
        }
    });
}

/// The people New chat and New call offer, by name: the contacts and the
/// one-to-one chats, without ourselves or a locked chat, matching `needle`
/// (a `search_key`) by name or number.
pub(super) fn contact_choices(app: &App, needle: &str) -> Vec<crate::model::Contact> {
    // Gathered once: looking each contact up among the chats took contacts
    // times chats steps, every frame.
    let locked: std::collections::HashSet<&str> = app
        .chats
        .iter()
        .filter(|chat| chat.locked)
        .map(|chat| chat.id.as_str())
        .collect();
    // The name a person is found and sorted by, for those kept.
    let wanted = |contact: &crate::model::Contact| {
        let phone = crate::model::phone_of(&contact.id)?;
        if app.me.as_deref() == Some(contact.id.as_str()) || locked.contains(contact.id.as_str()) {
            return None;
        }
        let key = crate::util::search_key(&app.display_name(&contact.id));
        (key.contains(needle) || phone.contains(needle)).then_some(key)
    };
    // Only the people kept are copied, not the whole contact book.
    let mut contacts: Vec<_> = app
        .contacts
        .values()
        .filter_map(|contact| Some((wanted(contact)?, contact.clone())))
        .collect();
    for chat in &app.chats {
        if chat.kind == crate::model::ChatKind::Direct && !app.contacts.contains_key(&chat.id) {
            let contact = crate::model::Contact {
                id: chat.id.clone(),
                full_name: Some(app.chat_title(chat)),
                ..Default::default()
            };
            if let Some(key) = wanted(&contact) {
                contacts.push((key, contact));
            }
        }
    }
    // People of one name keep one order: the contacts come from a hash set.
    contacts.sort_unstable_by(|(a, one), (b, other)| (a, &one.id).cmp(&(b, &other.id)));
    contacts.into_iter().map(|(_, contact)| contact).collect()
}

/// Draws recipient selection or, for two or more recipients, their
/// confirmation. A single recipient is forwarded to without one.
fn forward(app: &mut App, ui: &mut egui::Ui, messages: &[String]) {
    let palette = app.palette;
    ui.spacing_mut().item_spacing.y = 4.0;
    let height = ui.ctx().content_rect().height();
    ui.set_height(
        (height * 0.8)
            .clamp(300.0, 800.0)
            .min((height - 48.0).max(1.0)),
    );
    let heading = if messages.len() == 1 {
        crate::i18n::gettext(app.locale, "Forward message").into_owned()
    } else {
        crate::i18n::ngettext(
            app.locale,
            "Forward {count} message",
            "Forward {count} messages",
            messages.len() as u32,
        )
        .replace("{count}", &messages.len().to_string())
    };
    title(ui, app, &heading);
    // Lay out the real footer first, upwards from the bottom. Wrapped notes
    // and translated buttons then leave exactly their measured room for the
    // list, rather than relying on a guessed header/footer height.
    // The search, its heading and a sliver of the recipient list stay above
    // that note: a long translation in a short window used to eat the list.
    let available = ui.available_rect_before_wrap();
    let keep_above = 34.0 + 8.0 + 20.0 + 6.0 + 8.0 + 16.0 + 12.0;
    let footer_top = (available.top() + keep_above).min(available.bottom());
    let mut footer = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("forward-footer")
            .max_rect(Rect::from_min_max(
                pos2(available.left(), footer_top),
                available.max,
            ))
            .layout(Layout::bottom_up(Align::Min)),
    );
    forward_footer(app, &mut footer);
    let mut footer_rect = footer.min_rect();
    // The note can lay out taller than the footer area. Keep the list's
    // reserved band; the stored footer starts where that band ends.
    footer_rect.set_top(footer_rect.top().max(footer_top));
    #[cfg(any(test, feature = "demo"))]
    ui.ctx().data_mut(|data| {
        data.insert_temp(egui::Id::new(("forward-layout", "footer")), footer_rect)
    });
    if app.forward_reviewing {
        theme::text(
            ui,
            crate::i18n::gettext(app.locale, "Forward to these chats?"),
            theme::regular(theme::TEXT_BODY),
            palette.secondary,
        );
        ui.add_space(crate::theme::SPACE_S);
        let list = egui::ScrollArea::vertical()
            .id_salt("forward-review")
            .max_height((footer_rect.top() - ui.cursor().top() - 8.0).max(1.0))
            .min_scrolled_height(0.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = FORWARD_ROW_GAP;
                for id in app.forward_recipients.clone() {
                    if let Some(chat) = app.chat(&id).cloned() {
                        let title = app.chat_title(&chat);
                        let (rect, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), FORWARD_REVIEW_ROW),
                            Sense::hover(),
                        );
                        forward_row_contents(app, ui, rect, &chat, &title, palette.text, 36.0);
                    }
                }
            });
        #[cfg(any(test, feature = "demo"))]
        ui.ctx().data_mut(|data| {
            data.insert_temp(egui::Id::new(("forward-layout", "list")), list.inner_rect)
        });
        #[cfg(not(any(test, feature = "demo")))]
        let _ = list;
        return;
    }
    let search_hint = crate::i18n::gettext(app.locale, "Search chats");
    let width = ui.available_width();
    let search = super::widgets::search_field(
        ui,
        &palette,
        egui::Id::new("forward-search"),
        &mut app.forward_search,
        search_hint.as_ref(),
        width,
    );
    if ui.memory(|memory| memory.focused().is_none()) {
        search.request_focus();
    }
    ui.add_space(crate::theme::SPACE_S);

    let needle = app.forward_search.trim().to_lowercase();
    let mut chats: Vec<_> = app
        .chats
        .iter()
        .filter(|chat| forwardable(chat))
        .filter(|chat| {
            needle.is_empty()
                || app.chat_title(chat).to_lowercase().contains(&needle)
                || chat.phone().is_some_and(|phone| phone.contains(&needle))
        })
        .cloned()
        .collect();
    chats.sort_by_key(|chat| std::cmp::Reverse(chat.last_activity));
    if !chats.is_empty() {
        let heading = if needle.is_empty() {
            crate::i18n::gettext(app.locale, "Recent chats")
        } else {
            crate::i18n::gettext(app.locale, "Chats")
        };
        theme::text(
            ui,
            heading.as_ref(),
            theme::semibold(theme::TEXT_CAPTION),
            palette.dim,
        );
        ui.add_space(8.0);
    }

    let row_height = FORWARD_ROW + FORWARD_ROW_GAP;
    let max_height = (footer_rect.top() - ui.cursor().top() - 8.0).max(1.0);
    // With room for one recipient a click swaps it; otherwise a full list
    // takes no more.
    let full = app.forward_limit > 1 && app.forward_recipients.len() >= app.forward_limit;

    let list = egui::ScrollArea::vertical()
        .id_salt("forward-chats")
        .max_height(max_height)
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show_rows(ui, row_height, chats.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for chat in &chats[range] {
                let title = app.chat_title(chat);
                let (slot, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::hover());
                let rect = egui::Rect::from_min_size(slot.min, vec2(slot.width(), FORWARD_ROW));
                let response = ui.interact(
                    rect,
                    ui.id().with(("forward-row", &chat.id)),
                    Sense::click(),
                );
                theme::reveal_focus(&response);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        app.forward_recipients.contains(&chat.id),
                        &title,
                    )
                });
                #[cfg(any(test, feature = "demo"))]
                ui.ctx().data_mut(|data| {
                    data.insert_temp(egui::Id::new(("forward-recipient", &chat.id)), rect)
                });
                let selected = app.forward_recipients.contains(&chat.id);
                let blocked = full && !selected;
                let check = egui::Rect::from_center_size(
                    pos2(rect.right() - 18.0, rect.center().y),
                    egui::Vec2::splat(28.0),
                );
                let checkbox = ui.interact(
                    check,
                    ui.id().with(("forward-check", &chat.id)),
                    Sense::click(),
                );
                checkbox.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::Checkbox,
                        ui.is_enabled(),
                        selected,
                        &title,
                    )
                });
                if ui.is_rect_visible(rect) {
                    if selected {
                        ui.painter().rect_filled(
                            rect,
                            egui::CornerRadius::same(theme::RADIUS),
                            palette.accent.gamma_multiply(0.14),
                        );
                    } else if (response.hovered() || checkbox.hovered()) && !blocked {
                        ui.painter().rect_filled(
                            rect,
                            egui::CornerRadius::same(theme::RADIUS),
                            palette.surface_hover,
                        );
                    }
                    let colour = if blocked {
                        palette.secondary
                    } else {
                        palette.text
                    };
                    forward_row_contents(app, ui, rect, chat, &title, colour, 42.0);
                    check_circle(ui, &palette, check.center(), selected, blocked);
                }
                let response = if blocked {
                    response
                } else {
                    response.on_hover_cursor(egui::CursorIcon::PointingHand)
                };
                if (response.clicked() || checkbox.clicked()) && !blocked {
                    app.actions
                        .push(Action::ToggleForwardRecipient(chat.id.clone()));
                }
            }
        });
    #[cfg(any(test, feature = "demo"))]
    ui.ctx().data_mut(|data| {
        data.insert_temp(egui::Id::new(("forward-layout", "list")), list.inner_rect)
    });
    #[cfg(not(any(test, feature = "demo")))]
    let _ = list;
    if chats.is_empty() {
        ui.add_space(crate::theme::SPACE_XL);
        ui.vertical_centered(|ui| {
            theme::text(
                ui,
                crate::i18n::gettext(app.locale, "No writable chats found"),
                theme::regular(theme::TEXT_BODY),
                palette.secondary,
            );
        });
    }
}

fn forward_footer(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    if app.forward_reviewing {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::pill_button(
                    ui,
                    &palette,
                    &crate::i18n::gettext(app.locale, "Forward"),
                    true,
                )
                .clicked()
                {
                    app.actions.push(Action::ConfirmForward);
                }
                if theme::pill_button(
                    ui,
                    &palette,
                    &crate::i18n::gettext(app.locale, "Back"),
                    false,
                )
                .clicked()
                {
                    app.actions.push(Action::BackToForwardSelection);
                }
            });
        });
        return;
    }
    let count = app.forward_recipients.len();
    // Keep the action visible even when the translated count needs truncation.
    let (label, action) = if count > 1 {
        (
            crate::i18n::gettext(app.locale, "Review recipients"),
            Action::ReviewForward,
        )
    } else {
        (
            crate::i18n::gettext(app.locale, "Forward"),
            Action::ConfirmForward,
        )
    };
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button = ui
                .add_enabled_ui(count > 0, |ui| {
                    theme::pill_button(ui, &palette, &label, true)
                })
                .inner;
            if button.clicked() {
                app.actions.push(action);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                theme::text(
                    ui,
                    crate::i18n::ngettext(
                        app.locale,
                        "{count} recipient selected",
                        "{count} recipients selected",
                        count as u32,
                    )
                    .replace("{count}", &count.to_string()),
                    theme::regular(theme::TEXT_BODY),
                    palette.secondary,
                );
            });
        });
    });
    // This UI lays out bottom-up: the note sits above the action row.
    let full = app.forward_limit > 1 && app.forward_recipients.len() >= app.forward_limit;
    let limit = if app.forward_limit == 1 {
        Some(
            crate::i18n::gettext(
                app.locale,
                "Messages forwarded many times can be sent to one chat at a time",
            )
            .into_owned(),
        )
    } else if full {
        Some(
            crate::i18n::ngettext(
                app.locale,
                "You can forward to up to {count} chat",
                "You can forward to up to {count} chats",
                app.forward_limit as u32,
            )
            .replace("{count}", &app.forward_limit.to_string()),
        )
    } else {
        None
    };
    if let Some(limit) = limit {
        ui.add(
            egui::Label::new(
                egui::RichText::new(limit)
                    .font(theme::regular(theme::TEXT_CONTROL))
                    .color(palette.secondary),
            )
            .wrap(),
        );
    }
}

/// A chat row in the Forward dialog, without its check.
const FORWARD_ROW: f32 = 56.0;
/// A recipient's row in the review step.
const FORWARD_REVIEW_ROW: f32 = 48.0;
/// The space between the dialog's rows.
const FORWARD_ROW_GAP: f32 = 4.0;

/// The avatar and the name of a chat in a Forward dialog row.
fn forward_row_contents(
    app: &mut App,
    ui: &egui::Ui,
    rect: egui::Rect,
    chat: &crate::model::Chat,
    title: &str,
    colour: egui::Color32,
    side: f32,
) {
    let palette = app.palette;
    let avatar = egui::Rect::from_center_size(
        pos2(rect.left() + 10.0 + side / 2.0, rect.center().y),
        egui::Vec2::splat(side),
    );
    let picture = app.avatar(&chat.id);
    super::widgets::paint_avatar(ui, &palette, avatar, title, &chat.id, picture.as_deref());
    let left = avatar.right() + 12.0;
    let kind = if chat.is_channel() {
        Some("Channel")
    } else if chat.is_group() {
        Some("Group")
    } else {
        None
    };
    let line = super::widgets::line(
        ui,
        title,
        theme::medium(theme::TEXT_BODY),
        colour,
        (rect.right() - 44.0 - left).max(0.0),
        1,
    );
    let height = line.size().y + kind.map_or(0.0, |_| 17.0);
    let top = rect.center().y - height / 2.0;
    line.paint(ui, pos2(left, top), colour);
    if let Some(kind) = kind {
        ui.painter().text(
            pos2(left, top + line.size().y + 1.0),
            egui::Align2::LEFT_TOP,
            kind,
            theme::regular(theme::TEXT_CAPTION),
            palette.secondary,
        );
    }
}

/// A round check: an outline to tick, filled with a check once ticked.
fn check_circle(
    ui: &egui::Ui,
    palette: &crate::theme::Palette,
    center: egui::Pos2,
    checked: bool,
    blocked: bool,
) {
    let radius = 11.0;
    if checked {
        ui.painter()
            .circle_filled(center, radius, palette.accent_fill);
        let icon = egui::Rect::from_center_size(center, egui::Vec2::splat(14.0));
        Icon::Check
            .image(palette.on_accent, 14.0)
            .paint_at(ui, icon);
    } else {
        let colour = if blocked {
            palette.outline
        } else {
            palette.dim
        };
        ui.painter()
            .circle_stroke(center, radius - 0.75, Stroke::new(1.5, colour));
    }
}

/// Uses the model's send permissions to reject unavailable forwarding
/// destinations. Locked chats stay out: the list shows every chat, and naming
/// one would give the locked folder away.
fn forwardable(chat: &crate::model::Chat) -> bool {
    chat.can_send() && !chat.locked
}

fn title(ui: &mut egui::Ui, app: &mut App, label: &str) {
    let palette = app.palette;
    ui.horizontal(|ui| {
        theme::text(ui, label, theme::bold(theme::TEXT_TITLE), palette.text);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let close = theme::icon_button(
                ui,
                Icon::X,
                16.0,
                palette.secondary,
                palette.text,
                &crate::i18n::gettext(app.locale, "Close"),
            );
            #[cfg(any(test, feature = "demo"))]
            if matches!(app.dialog, Some(Dialog::Forward { .. })) {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(egui::Id::new(("forward-layout", "close")), close.rect)
                });
            }
            if close.clicked() {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
    ui.add_space(crate::theme::SPACE_XS);
}

/// The shortcuts dialog's width with its two columns, and with one.
const SHORTCUTS_WIDE: f32 = 920.0;
const SHORTCUTS_NARROW: f32 = 540.0;
/// The space between the two columns.
const SHORTCUTS_GUTTER: f32 = 32.0;

/// How wide the shortcuts dialog is in a window `window` wide: two columns
/// where they fit, one otherwise, and never wider than the window.
fn shortcuts_width(window: f32) -> f32 {
    let room = window - 64.0;
    if room >= SHORTCUTS_WIDE {
        SHORTCUTS_WIDE
    } else {
        SHORTCUTS_NARROW.min(room).max(180.0)
    }
}

/// One shortcut: its keys in a column `keys_width` wide, then what it does,
/// wrapped in the room that is left.
fn shortcut_row(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    keys_width: f32,
    keys: &str,
    what: &str,
) {
    ui.horizontal_top(|ui| {
        let rest = (ui.available_width() - keys_width - ui.spacing().item_spacing.x).max(60.0);
        ui.allocate_ui_with_layout(vec2(keys_width, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(keys_width);
            theme::text(
                ui,
                super::keys::label(keys),
                theme::semibold(theme::TEXT_CONTROL),
                palette.text,
            );
        });
        ui.allocate_ui_with_layout(vec2(rest, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(rest);
            theme::paragraph(
                ui,
                what,
                theme::regular(theme::TEXT_CONTROL),
                palette.secondary,
            );
        });
    });
}

fn shortcuts(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    title(
        ui,
        app,
        &crate::i18n::gettext(app.locale, "Keyboard shortcuts"),
    );
    // Reserve enough width for the longest shortcut before laying out the rows.
    let keys_width = super::keys::SHORTCUTS
        .iter()
        .map(|(keys, _)| {
            ui.painter()
                .layout_no_wrap(
                    super::keys::label(keys),
                    theme::semibold(theme::TEXT_CONTROL),
                    egui::Color32::WHITE,
                )
                .size()
                .x
        })
        .fold(0.0, f32::max)
        .ceil();
    // Two columns in a window wide enough for them; whatever the window
    // still cannot show scrolls, so the title and the close button stay.
    let width = ui.available_width();
    let columns = if width >= SHORTCUTS_WIDE { 2 } else { 1 };
    let column = (width - SHORTCUTS_GUTTER * (columns - 1) as f32) / columns as f32;
    let per_column = super::keys::SHORTCUTS.len().div_ceil(columns);
    let height = (ui.ctx().content_rect().height() - 190.0).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt("shortcuts")
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = SHORTCUTS_GUTTER;
                for rows in super::keys::SHORTCUTS.chunks(per_column) {
                    ui.allocate_ui_with_layout(
                        vec2(column, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(column);
                            ui.spacing_mut().item_spacing = vec2(18.0, 8.0);
                            for (keys, what) in rows {
                                shortcut_row(ui, &palette, keys_width, keys, what);
                            }
                        },
                    );
                }
            });
        });
}

fn about(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    title(ui, app, &crate::i18n::gettext(app.locale, "About"));
    ui.horizontal(|ui| {
        let (logo, _) = ui.allocate_exact_size(egui::Vec2::splat(44.0), egui::Sense::hover());
        theme::mark(ui, logo.center(), 44.0);
        ui.vertical(|ui| {
            theme::text(ui, "Zeus", theme::bold(theme::TEXT_SECTION), palette.text);
            let version_label = crate::i18n::gettext(app.locale, "Version {version}")
                .replace("{version}", env!("CARGO_PKG_VERSION"));
            theme::text(
                ui,
                version_label,
                theme::regular(theme::TEXT_CONTROL),
                palette.secondary,
            );
        });
    });
    ui.add_space(8.0);
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            app.locale,
            "A native WhatsApp client written in Rust with egui. It connects through whatsapp-rust. Messages are end-to-end encrypted on this device.",
        ),
        theme::regular(theme::TEXT_CONTROL),
        palette.text,
    );
    ui.add_space(theme::SPACE_S);
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            app.locale,
            "This is an unofficial client. Using it may be against WhatsApp's terms of service and could get an account suspended.",
        ),
        theme::regular(theme::TEXT_CAPTION),
        palette.secondary,
    );
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if theme::link(
            ui,
            crate::i18n::gettext(app.locale, "Source code"),
            theme::medium(theme::TEXT_CONTROL),
            palette.link,
        )
        .clicked()
        {
            app.actions
                .push(Action::OpenUrl(env!("CARGO_PKG_REPOSITORY").to_owned()));
        }
        theme::text(ui, "·", theme::regular(theme::TEXT_CONTROL), palette.dim);
        if theme::link(
            ui,
            "whatsapp-rust",
            theme::medium(theme::TEXT_CONTROL),
            palette.link,
        )
        .clicked()
        {
            app.actions.push(Action::OpenUrl(
                "https://github.com/oxidezap/whatsapp-rust".to_owned(),
            ));
        }
    });
    ui.add_space(crate::theme::SPACE_XS);
    if let Some(url) = super::widgets::credit(ui, &palette, app.locale) {
        app.actions.push(Action::OpenUrl(url.to_owned()));
    }
}

/// Formats the localized singular or plural selected-message count.
fn selected_message_count(locale: crate::i18n::Locale, count: usize) -> String {
    crate::i18n::ngettext(
        locale,
        "{count} selected message",
        "{count} selected messages",
        count as u32,
    )
    .replace("{count}", &count.to_string())
}

fn confirm_delete_chat(app: &mut App, ui: &mut egui::Ui, id: &str) {
    let locale = app.locale;
    let name = app.chat(id).map_or_else(
        || crate::i18n::gettext(locale, "this chat").into_owned(),
        |chat| chat.name.clone(),
    );
    let body = crate::i18n::gettext(
        locale,
        "This deletes your chat with {name}, including all messages, on this computer and on your phone. It cannot be undone.",
    )
    .replace("{name}", &name);
    confirm_destructive(
        app,
        ui,
        &crate::i18n::gettext(locale, "Delete chat?"),
        &[&body],
        &crate::i18n::gettext(locale, "Delete"),
        [Action::DeleteChat(id.to_owned())],
    );
}

fn confirm_clear_chat(app: &mut App, ui: &mut egui::Ui, id: &str) {
    let locale = app.locale;
    let name = app.chat(id).map_or_else(
        || crate::i18n::gettext(locale, "this chat").into_owned(),
        |chat| chat.name.clone(),
    );
    let body = crate::i18n::gettext(
        locale,
        "This clears every message in your chat with {name}, including downloaded media, on this computer and on your phone. The chat itself stays. It cannot be undone.",
    )
    .replace("{name}", &name);
    confirm_destructive(
        app,
        ui,
        &crate::i18n::gettext(locale, "Clear chat?"),
        &[&body],
        &crate::i18n::gettext(locale, "Clear chat"),
        [Action::ClearChat(id.to_owned())],
    );
}

fn join_group(app: &mut App, ui: &mut egui::Ui) {
    use crate::model::InviteState;
    let palette = app.palette;
    let Some(invite) = app.invite.clone() else {
        app.actions.push(Action::CloseDialog);
        return;
    };
    let (info, joining) = match &invite.state {
        InviteState::Loading => {
            title(ui, app, &crate::i18n::gettext(app.locale, "Group invite"));
            ui.horizontal(|ui| {
                crate::motion::egui_spinner(ui);
                ui.label(
                    egui::RichText::new(crate::i18n::gettext(app.locale, "Looking up the group…"))
                        .color(palette.secondary),
                );
            });
            cancel_row(app, ui);
            return;
        }
        InviteState::Failed(error) => {
            title(ui, app, &crate::i18n::gettext(app.locale, "Group invite"));
            theme::paragraph(ui, error, theme::regular(theme::TEXT_BODY), palette.text);
            cancel_row(app, ui);
            return;
        }
        InviteState::Ready(info) => (info, false),
        InviteState::Joining(info) => (info, true),
    };
    super::widgets::rich_text(
        ui,
        &info.subject,
        theme::semibold(theme::TEXT_SECTION),
        palette.text,
    );
    let members = crate::i18n::ngettext(app.locale, "{} member", "{} members", info.members as u32)
        .replace("{}", &info.members.to_string());
    ui.label(egui::RichText::new(members).color(palette.secondary));
    if let Some(description) = &info.description {
        ui.add_space(crate::theme::SPACE_XS);
        egui::ScrollArea::vertical()
            .max_height(140.0)
            .show(ui, |ui| {
                super::widgets::rich_text(
                    ui,
                    description,
                    theme::regular(theme::TEXT_BODY),
                    palette.text,
                );
            });
    }
    let member = app.chats.iter().any(|chat| chat.id == info.id);
    if info.approval && !member {
        ui.add_space(crate::theme::SPACE_XS);
        theme::paragraph(
            ui,
            crate::i18n::gettext(
                app.locale,
                "An admin must approve your request before you join.",
            ),
            theme::regular(theme::TEXT_CONTROL),
            palette.secondary,
        );
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = match (member, info.approval) {
                (true, _) => crate::i18n::gettext(app.locale, "Open chat"),
                (false, true) => crate::i18n::gettext(app.locale, "Request to join"),
                (false, false) => crate::i18n::gettext(app.locale, "Join group"),
            };
            let button_text = if joining {
                crate::i18n::gettext(app.locale, "Joining…")
            } else {
                label
            };
            let join = ui.add_enabled_ui(!joining, |ui| {
                theme::pill_button(ui, &palette, &button_text, true)
            });
            if join.inner.clicked() {
                app.actions.push(Action::JoinGroup);
            }
            if theme::pill_button(
                ui,
                &palette,
                &crate::i18n::gettext(app.locale, "Cancel"),
                false,
            )
            .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

fn cancel_row(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::pill_button(
                ui,
                &palette,
                &crate::i18n::gettext(app.locale, "Close"),
                false,
            )
            .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

/// A sticker pack shared in a chat: its stickers, and a button to add it.
fn sticker_pack(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let Some((pack, publisher)) = app.sticker_preview.clone() else {
        title(ui, app, &crate::i18n::gettext(locale, "Sticker pack"));
        ui.horizontal(|ui| {
            theme::spinner(ui, 16.0, palette.accent);
            theme::text(
                ui,
                crate::i18n::gettext(locale, "Downloading the pack…"),
                theme::regular(theme::TEXT_CONTROL),
                palette.secondary,
            );
        });
        cancel_row(app, ui);
        return;
    };
    title(ui, app, &pack.name);
    if !publisher.trim().is_empty() {
        theme::text(
            ui,
            &publisher,
            theme::regular(theme::TEXT_CONTROL),
            palette.secondary,
        );
    }
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            super::picker::sticker_preview_grid(ui, &palette, &pack.stickers, app.window_focused);
        });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::pill_button(
                ui,
                &palette,
                &crate::i18n::gettext(locale, "Add to my stickers"),
                true,
            )
            .clicked()
            {
                app.actions.push(Action::AddStickerPack);
            }
            if theme::pill_button(ui, &palette, &crate::i18n::gettext(locale, "Close"), false)
                .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

/// Height of the sticker creator's picture area: a little lower for a
/// source that moves, which has a trim bar under it.
const MAKER_VIEW: f32 = 300.0;
const MAKER_VIEW_MOVING: f32 = 252.0;
/// The shortest stretch a trim keeps, in milliseconds.
const TRIM_SHORTEST: u32 = 300;

/// Where the creator keeps its preview frames' textures, with the frames
/// they came from.
fn maker_frames_id() -> egui::Id {
    egui::Id::new("sticker-maker-frames")
}

/// When the creator's preview started playing, in the context's seconds.
fn maker_clock_id() -> egui::Id {
    egui::Id::new("sticker-maker-clock")
}

/// Lets the creator's preview textures go once it has closed.
pub fn release_sticker_maker(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove::<(usize, std::sync::Arc<Vec<egui::TextureHandle>>)>(maker_frames_id())
    });
}

/// The textures of the creator's preview frames, uploaded once per source.
fn maker_textures(
    ctx: &egui::Context,
    frames: &crate::model::StickerFrames,
) -> std::sync::Arc<Vec<egui::TextureHandle>> {
    let id = maker_frames_id();
    if let Some((key, textures)) =
        ctx.data(|data| data.get_temp::<(usize, std::sync::Arc<Vec<egui::TextureHandle>>)>(id))
        && key == frames.key()
    {
        return textures;
    }
    let (width, height) = frames.size();
    let textures: Vec<egui::TextureHandle> = frames
        .take_pixels()
        .into_iter()
        .enumerate()
        .map(|(index, rgba)| {
            ctx.load_texture(
                format!("sticker-maker-frame-{index}"),
                egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba),
                egui::TextureOptions::LINEAR,
            )
        })
        .collect();
    let textures = std::sync::Arc::new(textures);
    ctx.data_mut(|data| data.insert_temp(id, (frames.key(), textures.clone())));
    textures
}

/// A time as minutes, seconds and tenths, such as 0:03.2.
fn clock_label(ms: u32) -> String {
    let tenths = ms / 100;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

/// A length in seconds with one decimal, such as 6.2 s.
fn seconds_label(ms: u32) -> String {
    format!("{}.{} s", ms / 1000, ms / 100 % 10)
}

/// What a trim bar is doing this frame.
#[derive(Default)]
struct Trimmed {
    changed: bool,
    /// Where a dragged handle is, to scrub the preview to it.
    scrub: Option<u32>,
}

/// A trim bar: the source's length as a track, the kept stretch between two
/// handles, dimmed outside it, and a playhead. Drag a handle to move one end,
/// or the stretch to move both. It never keeps more than ten seconds, nor
/// less than [`TRIM_SHORTEST`]. The handles swell on hover and the bar
/// grows into place the first time it shows, at the theme's pace.
fn trim_bar(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    id: egui::Id,
    length_ms: u32,
    range: &mut (u32, u32),
    playhead: Option<u32>,
    strip: Option<(&[egui::TextureHandle], &crate::model::StickerFrames)>,
) -> Trimmed {
    let mut out = Trimmed::default();
    let length = length_ms.max(1);
    let longest = crate::model::STICKER_CLIP_MS.min(length);
    let shortest = TRIM_SHORTEST.min(length);
    let height = if strip.is_some() { 40.0 } else { 26.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let ctx = ui.ctx().clone();
    let shown = theme::appear(&ctx, id.with("shown"), theme::MOTION_PANEL);
    let pad = widgets::SLIDER_THUMB.y / 2.0;
    let track = Rect::from_min_max(
        pos2(rect.left() + pad, rect.top()),
        pos2(rect.right() - pad, rect.bottom()),
    );
    let x_of = |ms: u32| track.left() + track.width() * ms as f32 / length as f32;
    let ms_of = |x: f32| {
        (((x - track.left()) / track.width()).clamp(0.0, 1.0) * length as f32).round() as u32
    };
    let mut start = range.0.min(length);
    let mut end = range.1.clamp(start, length);
    // The kept stretch moves whole; each handle moves its end.
    let body_rect = Rect::from_min_max(
        pos2(x_of(start), track.top()),
        pos2(x_of(end), track.bottom()),
    );
    let body = ui
        .interact(body_rect, id.with("body"), Sense::drag())
        .on_hover_cursor(egui::CursorIcon::Grab);
    if body.dragged() {
        let span = end - start;
        let shift = body.drag_delta().x / track.width() * length as f32;
        let moved = (start as f32 + shift)
            .round()
            .clamp(0.0, (length - span) as f32) as u32;
        if moved != start {
            start = moved;
            end = moved + span;
            out.changed = true;
        }
        out.scrub = Some(start);
    }
    let handle_size = vec2(14.0, height + 6.0);
    let handle = |which: &str, at: u32| {
        let rect = Rect::from_center_size(pos2(x_of(at), track.center().y), handle_size);
        let response = ui
            .interact(rect, id.with(which), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let hot = theme::animate(
            &ctx,
            id.with(which).with("hot"),
            response.hovered() || response.dragged(),
            theme::MOTION_QUICK,
        );
        let pointer = response
            .dragged()
            .then(|| response.interact_pointer_pos())
            .flatten();
        (pointer.map(|pos| ms_of(pos.x)), hot)
    };
    let (start_to, start_hot) = handle("start", start);
    let (end_to, end_hot) = handle("end", end);
    if let Some(to) = start_to {
        // Pulling the start too far drags the end along, keeping ten seconds.
        let to = to.min(length.saturating_sub(shortest));
        start = to;
        end = end.clamp(start + shortest, (start + longest).min(length));
        out.changed = true;
        out.scrub = Some(start);
    }
    if let Some(to) = end_to {
        let to = to.max(shortest);
        end = to;
        start = start.clamp(end.saturating_sub(longest), end - shortest);
        out.changed = true;
        out.scrub = Some(end.saturating_sub(1));
    }
    *range = (start, end);
    if !ui.is_rect_visible(rect) {
        return out;
    }
    let painter = ui.painter();
    let radius = theme::RADIUS_SMALL as f32;
    // The track, as a filmstrip of the source when it has frames.
    let track_rect = Rect::from_min_max(
        pos2(track.left(), track.top() + (1.0 - shown) * 6.0),
        pos2(track.right(), track.bottom()),
    );
    painter.rect_filled(
        track_rect,
        radius,
        palette.surface_active.gamma_multiply(shown),
    );
    if let Some((textures, frames)) = strip
        && !textures.is_empty()
    {
        let (width, height) = frames.size();
        let tile = track_rect.height() * width as f32 / height.max(1) as f32;
        let count = (track_rect.width() / tile).ceil().max(1.0) as usize;
        let clip = painter.with_clip_rect(track_rect);
        for index in 0..count {
            let x = track_rect.left() + index as f32 * tile;
            let at = ms_of(x + tile / 2.0);
            let texture = &textures[frames.frame_at(at).min(textures.len() - 1)];
            clip.image(
                texture.id(),
                Rect::from_min_size(pos2(x, track_rect.top()), vec2(tile, track_rect.height())),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                egui::Color32::WHITE.gamma_multiply(shown),
            );
        }
    }
    // Dim what the trim leaves out.
    let left = Rect::from_min_max(track_rect.min, pos2(x_of(start), track_rect.max.y));
    let right = Rect::from_min_max(pos2(x_of(end), track_rect.min.y), track_rect.max);
    let shade = palette.shadow.gamma_multiply(1.4 * shown);
    for outside in [left, right] {
        if outside.width() > 0.5 {
            painter.rect_filled(outside, radius, shade);
        }
    }
    let kept = Rect::from_min_max(
        pos2(x_of(start), track_rect.top()),
        pos2(x_of(end), track_rect.bottom()),
    );
    painter.rect_stroke(
        kept,
        radius,
        Stroke::new(2.0, palette.accent.gamma_multiply(shown)),
        egui::StrokeKind::Outside,
    );
    if let Some(at) = playhead.filter(|at| (start..end).contains(at)) {
        let x = x_of(at);
        painter.line_segment(
            [
                pos2(x, track_rect.top() + 3.0),
                pos2(x, track_rect.bottom() - 3.0),
            ],
            Stroke::new(2.0, egui::Color32::WHITE.gamma_multiply(0.9 * shown)),
        );
    }
    for (at, hot) in [(start, start_hot), (end, end_hot)] {
        let grip = Rect::from_center_size(
            pos2(x_of(at), track_rect.center().y),
            vec2(8.0 + 2.0 * hot, track_rect.height() + 4.0 + 2.0 * hot),
        );
        painter.rect_filled(grip, 4.0, palette.accent.gamma_multiply(shown));
        painter.line_segment(
            [
                pos2(grip.center().x, grip.center().y - 5.0),
                pos2(grip.center().x, grip.center().y + 5.0),
            ],
            Stroke::new(1.5, palette.on_accent.gamma_multiply(shown)),
        );
    }
    out
}

/// The readout under a trim bar: where the stretch starts and ends, and how
/// long it is, out of the ten seconds a sticker may last.
fn trim_readout(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    locale: crate::i18n::Locale,
    range: (u32, u32),
) {
    ui.horizontal(|ui| {
        theme::text(
            ui,
            format!("{} – {}", clock_label(range.0), clock_label(range.1)),
            theme::regular(theme::TEXT_CAPTION),
            palette.secondary,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            theme::text(
                ui,
                crate::i18n::gettext(locale, "{length} of 10 s")
                    .replace("{length}", &seconds_label(range.1.saturating_sub(range.0))),
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
        });
    });
}

/// Creates a sticker from a picture, an animation or a video: drag the
/// square to move it and use the slider to size it, trim what moves to ten
/// seconds, add a sound from the video or a file, and tag it with emojis
/// before adding or sending it. A file dropped on it replaces the picture,
/// or the sound.
fn sticker_maker(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    title(ui, app, &crate::i18n::gettext(locale, "Create a sticker"));
    let Some(mut draft) = app.sticker_draft.clone() else {
        cancel_row(app, ui);
        return;
    };
    let ctx = ui.ctx().clone();
    let making = draft.making;
    let moving = draft.kind.moves();
    let textures = draft
        .frames
        .as_ref()
        .map(|frames| maker_textures(&ctx, frames));
    // The preview loops the trimmed stretch, starting over with a new
    // source or when its sound starts.
    let now = ctx.input(|input| input.time);
    if std::mem::take(&mut app.sticker_clock_reset) {
        ctx.data_mut(|data| data.insert_temp(maker_clock_id(), now));
    }
    let epoch = ctx.data_mut(|data| *data.get_temp_mut_or_insert_with(maker_clock_id(), || now));
    let span = draft.trim.1.saturating_sub(draft.trim.0).max(1);
    let looping =
        draft.trim.0 + (((now - epoch).max(0.0) * 1000.0) as u64 % u64::from(span)) as u32;
    let mut playhead = moving.then_some(looping);
    let view = if moving {
        MAKER_VIEW_MOVING
    } else {
        MAKER_VIEW
    };
    let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), view), Sense::drag());
    let scale =
        (area.width() / draft.width.max(1) as f32).min(area.height() / draft.height.max(1) as f32);
    let picture = egui::Rect::from_center_size(
        area.center(),
        vec2(draft.width as f32 * scale, draft.height as f32 * scale),
    );
    if response.dragged() && scale > 0.0 && !making {
        let delta = response.drag_delta() / scale;
        draft.crop = draft.crop.moved(
            delta.x.round() as i64,
            delta.y.round() as i64,
            draft.width,
            draft.height,
        );
    }
    // The picture is painted after the controls under it, so a trim handle
    // being dragged shows its frame there this same frame.
    let mut scrub = None;
    let largest = draft.width.min(draft.height).max(1);
    let smallest = (largest / 8).max(1);
    let mut side = draft.crop.side;
    ui.add_enabled_ui(!making, |ui| {
        ui.horizontal(|ui| {
            theme::text(
                ui,
                crate::i18n::gettext(locale, "Size"),
                theme::regular(theme::TEXT_CONTROL),
                palette.secondary,
            );
            let width = ui.available_width() - 8.0;
            let mut size = side as f32;
            if widgets::glass_slider(
                ui,
                &palette,
                &mut size,
                smallest as f32..=largest as f32,
                width,
            )
            .changed()
            {
                side = size.round() as u32;
            }
        });
        if side != draft.crop.side {
            draft.crop = draft.crop.resized(side, draft.width, draft.height);
        }
        if moving {
            let trimmed = trim_bar(
                ui,
                &palette,
                egui::Id::new("sticker-maker-trim"),
                draft.length_ms,
                &mut draft.trim,
                playhead,
                textures
                    .as_deref()
                    .zip(draft.frames.as_ref())
                    .map(|(textures, frames)| (textures.as_slice(), frames)),
            );
            if trimmed.changed {
                // A video's own sound follows its picture until moved alone.
                if let Some(sound) = draft.sound.as_mut().filter(|sound| sound.follows_trim) {
                    sound.start_ms = draft.trim.0.min(sound.length_ms.saturating_sub(1));
                    sound.end_ms = draft
                        .trim
                        .1
                        .clamp(sound.start_ms + 1, sound.length_ms.max(sound.start_ms + 1));
                }
            }
            scrub = trimmed.scrub;
            trim_readout(ui, &palette, locale, draft.trim);
        }
        if draft.transparent {
            ui.horizontal(|ui| {
                widgets::switch(ui, &palette, &mut draft.keep_transparent);
                theme::text(
                    ui,
                    crate::i18n::gettext(locale, "Keep the transparent background"),
                    theme::regular(theme::TEXT_CONTROL),
                    palette.text,
                );
            });
        }
        sound_section(app, ui, &palette, &mut draft);
    });
    if scrub.is_some() {
        playhead = scrub;
    }
    // The picture: a still one as it is, one that moves at the frame due.
    if ui.is_rect_visible(area) {
        ui.painter()
            .rect_filled(area, CornerRadius::same(theme::RADIUS), palette.surface);
        match (textures.as_deref(), draft.frames.as_ref()) {
            (Some(textures), Some(frames)) if !textures.is_empty() => {
                let at = playhead.unwrap_or(draft.trim.0);
                let index = frames.frame_at(at).min(textures.len() - 1);
                ui.painter().image(
                    textures[index].id(),
                    picture,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                // Repaint when the next frame is due.
                if scrub.is_none() && !making {
                    let next = frames
                        .times()
                        .get(index + 1)
                        .copied()
                        .filter(|next| *next < draft.trim.1)
                        .unwrap_or(draft.trim.1);
                    let wait = next.saturating_sub(at).max(16);
                    ctx.request_repaint_after(std::time::Duration::from_millis(u64::from(wait)));
                }
            }
            _ => {
                super::widgets::file_image(ui, &draft.source)
                    .fit_to_exact_size(picture.size())
                    .paint_at(ui, picture);
            }
        }
        let crop = egui::Rect::from_min_size(
            picture.min + vec2(draft.crop.x as f32, draft.crop.y as f32) * scale,
            egui::Vec2::splat(draft.crop.side as f32 * scale),
        );
        // Dim what the sticker leaves out.
        let shade = palette.shadow.gamma_multiply(1.6);
        for outside in [
            egui::Rect::from_min_max(picture.min, pos2(picture.max.x, crop.min.y)),
            egui::Rect::from_min_max(pos2(picture.min.x, crop.max.y), picture.max),
            egui::Rect::from_min_max(
                pos2(picture.min.x, crop.min.y),
                pos2(crop.min.x, crop.max.y),
            ),
            egui::Rect::from_min_max(
                pos2(crop.max.x, crop.min.y),
                pos2(picture.max.x, crop.max.y),
            ),
        ] {
            if outside.is_positive() {
                ui.painter().rect_filled(outside, 0.0, shade);
            }
        }
        ui.painter().rect_stroke(
            crop,
            0.0,
            Stroke::new(2.0, egui::Color32::WHITE),
            egui::StrokeKind::Inside,
        );
        // While it encodes, the picture dims under a spinner, easing in.
        let busy = theme::animate(
            &ctx,
            egui::Id::new("sticker-maker-busy"),
            making,
            theme::MOTION_PANEL,
        );
        if busy > 0.0 {
            ui.painter().rect_filled(
                area,
                CornerRadius::same(theme::RADIUS),
                palette.overlay.gamma_multiply(busy),
            );
            theme::paint_spinner(
                ui,
                Rect::from_center_size(area.center(), egui::Vec2::splat(28.0)),
                24.0,
                palette.accent.gamma_multiply(busy),
            );
        }
    }
    speaker_button(app, ui, &palette, &draft, area);
    if !making {
        let _ = response.on_hover_cursor(egui::CursorIcon::Grab);
    }
    let describe = crate::i18n::gettext(locale, "Emojis that describe it, like 😂 or ❤️");
    ui.add_enabled_ui(!making, |ui| {
        controls::Field::new(&mut draft.emojis)
            .id(egui::Id::new("sticker-maker-emojis"))
            .hint(&describe)
            .width(f32::INFINITY)
            .show(ui, &palette);
    });
    app.sticker_draft = Some(draft);
    ui.add_space(8.0);
    let can_send = app.open_chat.is_some();
    ui.horizontal(|ui| {
        if !making
            && theme::soft_button(
                ui,
                &palette,
                Some(Icon::Refresh),
                &crate::i18n::gettext(locale, "Change file…"),
                false,
            )
            .on_hover_text(crate::i18n::gettext(
                locale,
                "Or drop a picture, GIF, video or sound here",
            ))
            .clicked()
        {
            app.actions.push(Action::PickStickerPicture);
        }
        if making {
            theme::spinner(ui, 16.0, palette.accent);
            theme::text(
                ui,
                crate::i18n::gettext(locale, "Making the sticker…"),
                theme::regular(theme::TEXT_CONTROL),
                palette.secondary,
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled_ui(!making, |ui| {
                if can_send
                    && theme::pill_button(ui, &palette, &crate::i18n::gettext(locale, "Send"), true)
                        .clicked()
                {
                    app.actions.push(Action::MakeSticker { send: true });
                }
                if theme::pill_button(
                    ui,
                    &palette,
                    &crate::i18n::gettext(locale, "Add to favorites"),
                    !can_send,
                )
                .clicked()
                {
                    app.actions.push(Action::MakeSticker { send: false });
                }
            });
            if theme::pill_button(ui, &palette, &crate::i18n::gettext(locale, "Cancel"), false)
                .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

/// A speaker in the preview's corner while the sticker has a sound: it
/// plays the trimmed sound with the picture, looping, or stops it. It eases
/// in when a sound arrives and swells on hover.
fn speaker_button(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    draft: &crate::model::StickerDraft,
    area: Rect,
) {
    let ctx = ui.ctx().clone();
    let id = egui::Id::new("sticker-maker-speaker");
    if draft.sound.is_none() || draft.making {
        theme::forget_motion(&ctx, id);
        return;
    }
    let shown = theme::appear(&ctx, id, theme::MOTION_PANEL);
    let on = matches!(
        app.player.status(crate::app::STICKER_PREVIEW_KEY).state,
        crate::audio::State::Playing | crate::audio::State::Loading
    ) || draft.preview_waiting;
    let center = pos2(area.right() - 24.0, area.bottom() - 24.0);
    let label = if on {
        crate::i18n::gettext(app.locale, "Stop sound")
    } else {
        crate::i18n::gettext(app.locale, "Play sound")
    };
    let response = ui
        .interact(
            Rect::from_center_size(center, egui::Vec2::splat(36.0)),
            id.with("button"),
            Sense::click(),
        )
        .on_hover_text(label.as_ref());
    let label = label.into_owned();
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &label)
    });
    let hover = theme::animate(
        &ctx,
        id.with("hover"),
        response.hovered(),
        theme::MOTION_QUICK,
    );
    let lit = theme::animate(&ctx, id.with("on"), on, theme::MOTION_QUICK);
    let radius = 16.0 * (0.8 + 0.2 * shown) + 2.0 * hover;
    let fill = egui::Color32::from_black_alpha(140)
        .lerp_to_gamma(palette.accent, 0.85 * lit)
        .gamma_multiply(shown);
    ui.painter().circle(
        center,
        radius,
        fill,
        Stroke::new(
            1.0,
            egui::Color32::from_white_alpha(70).gamma_multiply(shown),
        ),
    );
    theme::paint_icon(
        ui,
        if on { Icon::Volume2 } else { Icon::VolumeX },
        Rect::from_center_size(center, egui::Vec2::splat(radius * 2.0)),
        16.0,
        egui::Color32::WHITE.gamma_multiply(shown),
    );
    if response.clicked() {
        app.actions.push(Action::ToggleStickerSoundPreview);
    }
}

/// The creator's sound: off, with a way to attach a file or keep a video's
/// own; or on, with a play button, its name, a remove button and its own
/// trim bar. Never a microphone. It eases into place when a sound arrives.
fn sound_section(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    draft: &mut crate::model::StickerDraft,
) {
    let locale = app.locale;
    let ctx = ui.ctx().clone();
    let row_id = egui::Id::new("sticker-maker-sound-row");
    ui.horizontal(|ui| {
        let (icon, _) = ui.allocate_exact_size(egui::Vec2::splat(18.0), Sense::hover());
        theme::paint_icon(ui, Icon::Music, icon, 15.0, palette.secondary);
        theme::text(
            ui,
            crate::i18n::gettext(locale, "Sound"),
            theme::semibold(theme::TEXT_CONTROL),
            palette.text,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if draft.sound_loading {
                theme::spinner(ui, 14.0, palette.accent);
            } else if draft.sound.is_some()
                && theme::icon_button(
                    ui,
                    Icon::Trash,
                    15.0,
                    palette.dim,
                    palette.danger,
                    &crate::i18n::gettext(locale, "Remove the sound"),
                )
                .clicked()
            {
                app.actions.push(Action::RemoveStickerSound);
            }
            if theme::soft_button(
                ui,
                palette,
                Some(Icon::Paperclip),
                &crate::i18n::gettext(locale, "Attach sound…"),
                false,
            )
            .clicked()
            {
                app.actions.push(Action::PickStickerSound);
            }
            if draft.video_sound {
                let mut keep = draft
                    .sound
                    .as_ref()
                    .is_some_and(|sound| sound.file.is_none());
                theme::text(
                    ui,
                    crate::i18n::gettext(locale, "Video sound"),
                    theme::regular(theme::TEXT_CONTROL),
                    palette.text,
                );
                if widgets::switch(ui, palette, &mut keep).changed() {
                    app.actions.push(Action::SetStickerVideoSound(keep));
                }
            }
        });
    });
    let Some(sound) = draft.sound.as_mut() else {
        theme::forget_motion(&ctx, row_id);
        theme::paragraph(
            ui,
            crate::i18n::gettext(
                locale,
                "Add a sound from a file, up to 10 seconds. It plays when someone clicks the sticker.",
            ),
            theme::regular(theme::TEXT_CAPTION),
            palette.secondary,
        );
        return;
    };
    let shown = theme::appear(&ctx, row_id, theme::MOTION_PANEL);
    let status = app.player.status(crate::app::STICKER_PREVIEW_KEY);
    let playing = matches!(
        status.state,
        crate::audio::State::Playing | crate::audio::State::Loading
    ) || draft.preview_waiting;
    ui.horizontal(|ui| {
        ui.set_opacity(shown);
        let icon = if playing { Icon::Pause } else { Icon::Play };
        let label = if playing {
            crate::i18n::gettext(locale, "Stop sound")
        } else {
            crate::i18n::gettext(locale, "Play sound")
        };
        if theme::icon_button(ui, icon, 16.0, palette.text, palette.accent, &label).clicked() {
            app.actions.push(Action::ToggleStickerSoundPreview);
        }
        let name = match &sound.file {
            Some(file) => file
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            None => crate::i18n::gettext(locale, "The video's sound").into_owned(),
        };
        theme::text(ui, name, theme::regular(theme::TEXT_CONTROL), palette.text);
    });
    let mut range = (sound.start_ms, sound.end_ms);
    let played = (status.state == crate::audio::State::Playing)
        .then(|| sound.start_ms + status.position.as_millis().min(u128::from(u32::MAX)) as u32);
    let trimmed = trim_bar(
        ui,
        palette,
        egui::Id::new("sticker-maker-sound-trim"),
        sound.length_ms,
        &mut range,
        played,
        None,
    );
    if trimmed.changed {
        sound.start_ms = range.0;
        sound.end_ms = range.1;
        // Moved on its own, the video's sound stops following the picture.
        sound.follows_trim = false;
        // A moved stretch is a new sound: the old one stops, and play makes
        // the new one. Toggling here would restart it on every drag step.
        if playing {
            app.actions.push(Action::StopStickerSoundPreview);
        }
    }
    trim_readout(ui, palette, locale, range);
}

fn confirm_start_over(app: &mut App, ui: &mut egui::Ui) {
    let locale = app.locale;
    confirm_destructive(
        app,
        ui,
        &crate::i18n::gettext(locale, "Start over?"),
        &[
            &crate::i18n::gettext(
                locale,
                "Zeus keeps your unreadable archive as a separate file, creates a new one, and asks you to link again. Linking again brings back recent history from your phone. Afterwards, remove the old Zeus entry under Linked devices on your phone.",
            ),
            &crate::i18n::gettext(
                locale,
                "If you can restore the original keyring instead, choose Cancel and Try again: nothing is lost that way.",
            ),
        ],
        &crate::i18n::gettext(locale, "Start over"),
        [Action::StartOverArchive],
    );
}

/// Formats localized deletion guidance for direct or selected messages and the chosen scope.
fn deletion_body(locale: crate::i18n::Locale, for_everyone: bool, count: Option<usize>) -> String {
    match (for_everyone, count) {
        (false, None) => crate::i18n::gettext(locale, "This removes the message from your phone and linked devices. Other people keep their copy. Connect to WhatsApp to delete it. This cannot be undone.").into_owned(),
        (true, None) => crate::i18n::gettext(locale, "Everyone in this chat will see \"This message was deleted\" instead. It cannot be undone.").into_owned(),
        (false, Some(_)) => crate::i18n::gettext(locale, "This removes these messages from your phone and linked devices. Other people keep their copy. Connect to WhatsApp to delete them. This cannot be undone.").into_owned(),
        (true, Some(count)) => crate::i18n::ngettext(locale, "Everyone in this chat will see \"This message was deleted\" in place of the selected message. This cannot be undone.", "Everyone in this chat will see \"This message was deleted\" in place of the selected messages. This cannot be undone.", count as u32).into_owned(),
    }
}

/// Confirms deleting one message. Enter is deliberately not bound here: a
/// stray keypress must not destroy a message.
fn confirm_delete_message(
    app: &mut App,
    ui: &mut egui::Ui,
    chat: &str,
    id: &str,
    for_everyone: bool,
) {
    confirm_delete_messages(app, ui, chat, &[id.to_owned()], for_everyone, false);
}

/// Confirms deleting messages, one or the whole selection, and queues one
/// deletion per message in the chosen scope. A confirmed selection ends.
fn confirm_delete_messages(
    app: &mut App,
    ui: &mut egui::Ui,
    chat: &str,
    ids: &[String],
    for_everyone: bool,
    selection: bool,
) {
    let locale = app.locale;
    let heading = if for_everyone {
        crate::i18n::gettext(locale, "Delete for everyone?")
    } else {
        crate::i18n::gettext(locale, "Delete for me?")
    };
    let body = deletion_body(locale, for_everyone, selection.then_some(ids.len()));
    let count = selected_message_count(locale, ids.len());
    let paragraphs: Vec<&str> = if selection && !ids.is_empty() {
        vec![&count, &body]
    } else {
        vec![&body]
    };
    let mut actions: Vec<Action> = ids
        .iter()
        .map(|id| {
            let (chat, id) = (chat.to_owned(), id.clone());
            if for_everyone {
                Action::DeleteForEveryone { chat, id }
            } else {
                Action::DeleteForMe { chat, id }
            }
        })
        .collect();
    if selection {
        actions.push(Action::CancelSelection);
    }
    confirm_destructive(
        app,
        ui,
        &heading,
        &paragraphs,
        &crate::i18n::gettext(locale, "Delete"),
        actions,
    );
}

fn confirm_remove_sticker_pack(
    app: &mut App,
    ui: &mut egui::Ui,
    name: &str,
    dir: std::path::PathBuf,
) {
    let locale = app.locale;
    let body = crate::i18n::gettext(
        locale,
        "This deletes \"{name}\" and its stickers from this computer. To use it again, import it again.",
    )
    .replace("{name}", name);
    confirm_destructive(
        app,
        ui,
        &crate::i18n::gettext(locale, "Remove sticker pack?"),
        &[&body],
        &crate::i18n::gettext(locale, "Remove"),
        [Action::DeleteStickerPack(dir)],
    );
}

fn confirm_unlink(app: &mut App, ui: &mut egui::Ui) {
    let locale = app.locale;
    confirm_destructive(
        app,
        ui,
        &crate::i18n::gettext(locale, "Unlink this computer?"),
        &[&crate::i18n::gettext(
            locale,
            "This removes the device from WhatsApp and deletes the chats stored here. You can link again with a new code.",
        )],
        &crate::i18n::gettext(locale, "Unlink"),
        [Action::Unlink],
    );
}

fn confirm_clear_media(app: &mut App, ui: &mut egui::Ui, id: crate::model::AccountId) {
    let locale = app.locale;
    let account = app
        .accounts
        .iter()
        .find(|account| account.id == id)
        .map(|account| account.display_label(locale))
        .unwrap_or_default();
    confirm_destructive(
        app,
        ui,
        &crate::i18n::gettext(locale, "Clear the media cache?"),
        &[
            &crate::i18n::gettext(
                locale,
                "This deletes the photos, videos, stickers and files {account} downloaded to this computer. Messages stay, and attachments download again when you open them, while WhatsApp still has them.",
            )
            .replace("{account}", &account),
            &crate::i18n::gettext(
                locale,
                "Files in a download folder you chose are kept.",
            ),
        ],
        &crate::i18n::gettext(locale, "Clear"),
        [Action::ClearMediaCache(id)],
    );
}

fn confirm_remove(app: &mut App, ui: &mut egui::Ui, id: crate::model::AccountId) {
    let locale = app.locale;
    confirm_destructive(
        app,
        ui,
        &crate::i18n::gettext(locale, "Remove this account?"),
        &[&crate::i18n::gettext(
            locale,
            "This unlinks the number on this computer and deletes its local chats. Other accounts stay.",
        )],
        &crate::i18n::gettext(locale, "Remove"),
        [Action::RemoveAccount(id)],
    );
}

/// A confirmation for something that cannot be undone: the question, what it
/// destroys (the first paragraph in the text colour, any after it as a smaller
/// note), then Cancel and a red button that queues `action` and closes the
/// dialog. Callers pass translated text. Enter is deliberately not bound: a
/// stray keypress must not destroy anything.
pub(super) fn confirm_destructive(
    app: &mut App,
    ui: &mut egui::Ui,
    heading: &str,
    body: &[&str],
    button: &str,
    actions: impl IntoIterator<Item = Action>,
) {
    let palette = app.palette;
    title(ui, app, heading);
    for (index, paragraph) in body.iter().enumerate() {
        let (font, colour) = if index == 0 {
            (theme::regular(theme::TEXT_BODY), palette.text)
        } else {
            (theme::regular(theme::TEXT_CONTROL), palette.secondary)
        };
        theme::paragraph(ui, *paragraph, font, colour);
    }
    ui.add_space(8.0);
    let cancel = crate::i18n::gettext(app.locale, "Cancel");
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if danger_button(ui, app, button).clicked() {
                app.actions.extend(actions);
                app.actions.push(Action::CloseDialog);
            }
            if theme::pill_button(ui, &palette, &cancel, false).clicked() {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

/// Asks before revoking a group's invite link: everyone holding the old
/// one loses the way in.
fn confirm_reset_invite_link(app: &mut App, ui: &mut egui::Ui, chat: &str) {
    let palette = app.palette;
    let locale = app.locale;
    title(
        ui,
        app,
        crate::i18n::gettext(locale, "Reset the invite link?").as_ref(),
    );
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            locale,
            "The current link will stop working, and nobody can join with it any more. A new link replaces it.",
        ),
        theme::regular(theme::TEXT_BODY),
        palette.text,
    );
    ui.add_space(8.0);
    confirm_buttons(
        app,
        ui,
        crate::i18n::gettext(locale, "Reset link").as_ref(),
        Action::ResetInviteLink(chat.to_owned()),
    );
}

/// Asks before joining a call link: the message, button or preview that
/// held it may have said anything, and joining turns on the microphone.
fn confirm_join_call_link(app: &mut App, ui: &mut egui::Ui, token: String, video: bool) {
    let palette = app.palette;
    let locale = app.locale;
    title(
        ui,
        app,
        crate::i18n::gettext(locale, "Join the call?").as_ref(),
    );
    let said = if video {
        crate::i18n::gettext(
            locale,
            "This link joins a video call. Your microphone and camera turn on as you join.",
        )
    } else {
        crate::i18n::gettext(
            locale,
            "This link joins a voice call. Your microphone turns on as you join.",
        )
    };
    theme::paragraph(ui, said, theme::regular(13.5), palette.text);
    ui.add_space(10.0);
    confirm_buttons(
        app,
        ui,
        crate::i18n::gettext(locale, "Join").as_ref(),
        Action::JoinCallLink { token, video },
    );
}

/// Asks before removing someone from a group.
fn confirm_remove_member(app: &mut App, ui: &mut egui::Ui, chat: &str, member: &str) {
    let palette = app.palette;
    let locale = app.locale;
    let name = app.display_name(member);
    let group = app
        .chat(chat)
        .map(|chat| app.chat_title(chat))
        .unwrap_or_default();
    title(
        ui,
        app,
        crate::i18n::gettext(locale, "Remove from the group?").as_ref(),
    );
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            locale,
            "{name} will no longer receive messages from {group}. You can add them again later.",
        )
        .replace("{name}", &name)
        .replace("{group}", &group),
        theme::regular(theme::TEXT_BODY),
        palette.text,
    );
    ui.add_space(8.0);
    confirm_buttons(
        app,
        ui,
        crate::i18n::gettext(locale, "Remove").as_ref(),
        Action::ChangeGroupMember {
            chat: chat.to_owned(),
            member: member.to_owned(),
            change: crate::group_admin::MemberChange::Remove,
        },
    );
}

/// The Member Tag dialog's text field, for focus and interaction tests.
pub fn member_tag_field_id() -> egui::Id {
    egui::Id::new("member-tag-field")
}

/// The Member Tag dialog's Save button, for interaction tests.
pub fn member_tag_save_button_id() -> egui::Id {
    egui::Id::new("member-tag-save")
}

/// The Member Tag dialog's Remove button, for interaction tests.
pub fn member_tag_remove_button_id() -> egui::Id {
    egui::Id::new("member-tag-remove")
}

/// Adds, edits or removes our own per-group member tag, scoped to one account
/// and group.
fn member_tag(app: &mut App, ui: &mut egui::Ui, chat: &str) {
    let (eligible, existing, group_name) = {
        let ours = app.our_ids();
        match app.chat(chat) {
            Some(row) if row.can_edit_member_tag(&ours) => (
                true,
                row.own_member_tag(&ours).map(str::to_owned),
                app.chat_title(row),
            ),
            _ => (false, None, String::new()),
        }
    };
    if !eligible {
        app.actions.push(Action::CloseDialog);
        return;
    }
    let palette = app.palette;
    let locale = app.locale;
    let saving = app.member_tag_saving.contains(chat);
    let mut draft = match app.member_tag_draft.take() {
        Some(draft) if draft.chat == chat => draft,
        _ => crate::app::MemberTagDraft {
            chat: chat.to_owned(),
            text: existing.clone().unwrap_or_default(),
            error: None,
        },
    };
    let heading = if existing.is_some() {
        crate::i18n::gettext(locale, "Edit member tag")
    } else {
        crate::i18n::gettext(locale, "Add member tag")
    };
    title(ui, app, heading.as_ref());
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            locale,
            "Your tag shows your role in {group}. Current and future members of this group can see it.",
        )
        .replace("{group}", &group_name),
        theme::regular(theme::TEXT_CONTROL),
        palette.secondary,
    );
    ui.add_space(crate::theme::SPACE_XS);

    let field_id = member_tag_field_id();
    // Capture Enter before TextEdit consumes it while surrendering focus.
    let mut submit = !saving
        && ui.memory(|memory| memory.has_focus(field_id))
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));

    let before = draft.text.clone();
    let format = egui::TextFormat::simple(theme::regular(theme::TEXT_BODY), palette.text);
    let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
        crate::bidi::layout_field(ui, text.as_str(), &format, wrap)
    };
    let align = if crate::bidi::base_rtl(&draft.text) {
        Align::RIGHT
    } else {
        Align::LEFT
    };
    let typed = draft.text.chars().count();
    let counter_color = if typed > crate::model::MEMBER_TAG_LIMIT {
        palette.danger
    } else {
        palette.dim
    };
    let hint = crate::i18n::gettext(locale, "Member tag");
    let field = Frame::new()
        .fill(palette.surface)
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let counter = widgets::line(
                    ui,
                    &format!("{typed}/{}", crate::model::MEMBER_TAG_LIMIT),
                    theme::regular(theme::TEXT_CAPTION),
                    counter_color,
                    60.0,
                    1,
                );
                let width = (ui.available_width() - counter.size().x - 8.0).max(40.0);
                let response = ui.add_enabled(
                    !saving,
                    egui::TextEdit::singleline(&mut draft.text)
                        .id(field_id)
                        .hint_text(
                            egui::RichText::new(hint.as_ref())
                                .color(palette.dim)
                                .font(theme::regular(theme::TEXT_BODY)),
                        )
                        .font(theme::regular(theme::TEXT_BODY))
                        .text_color(palette.text)
                        .frame(Frame::NONE)
                        .char_limit(crate::model::MEMBER_TAG_LIMIT)
                        .desired_width(width)
                        .horizontal_align(align)
                        .layouter(&mut layouter),
                );
                let (spot, _) = ui.allocate_exact_size(counter.size(), Sense::hover());
                counter.paint(ui, spot.min, counter_color);
                response
            })
            .inner
        });
    theme::focus_outline(
        ui,
        field.inner.id,
        field.response.rect,
        f32::from(theme::RADIUS),
    );
    let scope = (app.account().id.as_str().to_owned(), chat.to_owned());
    let primed = egui::Id::new("member-tag-primed");
    if !saving && ui.data(|data| data.get_temp::<(String, String)>(primed).as_ref() != Some(&scope))
    {
        ui.data_mut(|data| data.insert_temp(primed, scope));
        field.inner.request_focus();
    }
    if draft.text != before {
        draft.error = None;
    }

    let validation = crate::group_admin::validate_member_tag(&draft.text);
    let valid_tag = match &validation {
        Ok(Some(tag)) => Some(tag.as_str()),
        _ => None,
    };
    let can_save = !saving && valid_tag.is_some_and(|tag| existing.as_deref() != Some(tag));

    if let Err(error) = validation {
        theme::paragraph(
            ui,
            error.message(locale),
            theme::regular(theme::TEXT_CAPTION),
            palette.danger,
        );
    } else if let Some(error) = &draft.error {
        theme::paragraph(
            ui,
            error.as_str(),
            theme::regular(theme::TEXT_CAPTION),
            palette.danger,
        );
    } else {
        theme::paragraph(
            ui,
            crate::i18n::gettext(
                locale,
                "Up to {count} characters. Special characters, checkmarks, and links cannot be used.",
            )
            .replace("{count}", &crate::model::MEMBER_TAG_LIMIT.to_string()),
            theme::regular(theme::TEXT_CAPTION),
            palette.dim,
        );
    }
    ui.add_space(crate::theme::SPACE_S);

    let mut remove = false;
    let save_label = if saving {
        crate::i18n::gettext(locale, "Saving…")
    } else {
        crate::i18n::gettext(locale, "Save")
    };
    let cancel_label = crate::i18n::gettext(locale, "Cancel");
    ui.horizontal(|ui| {
        if existing.is_some() {
            let remove_label = crate::i18n::gettext(locale, "Remove");
            let button = ui
                .add_enabled_ui(!saving, |ui| {
                    theme::soft_button(ui, &palette, None, remove_label.as_ref(), false)
                })
                .inner;
            ui.ctx()
                .data_mut(|data| data.insert_temp(member_tag_remove_button_id(), button.rect));
            if button.clicked() {
                remove = true;
            }
        } else {
            ui.ctx()
                .data_mut(|data| data.remove::<Rect>(member_tag_remove_button_id()));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let save_button = ui
                .add_enabled_ui(can_save, |ui| {
                    theme::pill_button(ui, &palette, save_label.as_ref(), true)
                })
                .inner;
            ui.ctx()
                .data_mut(|data| data.insert_temp(member_tag_save_button_id(), save_button.rect));
            submit |= save_button.clicked();
            if theme::pill_button(ui, &palette, cancel_label.as_ref(), false).clicked() {
                app.actions.push(Action::CloseDialog);
            }
        });
    });

    let tag_to_save = if submit && can_save {
        valid_tag.map(str::to_owned)
    } else {
        None
    };
    app.member_tag_draft = Some(draft);
    if remove {
        app.actions.push(Action::SetMemberTag {
            chat: chat.to_owned(),
            tag: None,
        });
    } else if let Some(tag) = tag_to_save {
        app.actions.push(Action::SetMemberTag {
            chat: chat.to_owned(),
            tag: Some(tag),
        });
    }
}

/// A destructive button and Cancel, at the right.
fn confirm_buttons(app: &mut App, ui: &mut egui::Ui, label: &str, action: Action) {
    let palette = app.palette;
    let cancel = crate::i18n::gettext(app.locale, "Cancel");
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if danger_button(ui, app, label).clicked() {
                app.actions.push(action);
            }
            if theme::pill_button(ui, &palette, cancel.as_ref(), false).clicked() {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

fn confirm_leave_group(app: &mut App, ui: &mut egui::Ui, id: &str) {
    let palette = app.palette;
    let chat = app.chat(id);
    let archived = chat.is_some_and(|chat| chat.archived);
    let channel = chat.is_some_and(crate::model::Chat::is_channel);
    let locale = app.locale;
    let question = if channel {
        crate::i18n::gettext(locale, "Leave this channel?")
    } else {
        crate::i18n::gettext(locale, "Leave this group?")
    };
    title(ui, app, question.as_ref());
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            locale,
            "You will not receive new messages. The local history stays on this computer.",
        ),
        theme::regular(theme::TEXT_BODY),
        palette.text,
    );
    ui.add_space(8.0);
    let leave_label = if channel {
        crate::i18n::gettext(locale, "Leave channel")
    } else {
        crate::i18n::gettext(locale, "Leave group")
    };
    if danger_button(ui, app, leave_label.as_ref()).clicked() {
        app.actions.push(Action::LeaveGroup {
            chat: id.to_owned(),
            archive: false,
        });
    }
    if !archived {
        ui.add_space(crate::theme::SPACE_XS);
        let archive_label = if channel {
            crate::i18n::gettext(locale, "Leave channel and archive")
        } else {
            crate::i18n::gettext(locale, "Leave group and archive")
        };
        if theme::pill_button(ui, &palette, archive_label.as_ref(), false).clicked() {
            app.actions.push(Action::LeaveGroup {
                chat: id.to_owned(),
                archive: true,
            });
        }
    }
    ui.add_space(crate::theme::SPACE_S);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::pill_button(
                ui,
                &palette,
                crate::i18n::gettext(locale, "Cancel").as_ref(),
                false,
            )
            .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

fn pair_with_phone(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    title(
        ui,
        app,
        &crate::i18n::gettext(app.locale, "Link with a phone number"),
    );
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            app.locale,
            "Enter the WhatsApp phone number with its country code. Do not include a plus sign or leading zero. You will get a code to enter on the phone.",
        ),
        theme::regular(theme::TEXT_CONTROL),
        palette.secondary,
    );
    ui.add_space(crate::theme::SPACE_XS);
    let id = egui::Id::new("pair-phone");
    let submit = ui.memory(|memory| memory.has_focus(id))
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let field = Frame::new()
        .fill(palette.surface)
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // Set the row height from the field instead of the shorter label.
                ui.set_min_height(
                    ui.ctx()
                        .fonts_mut(|fonts| fonts.row_height(&theme::regular(theme::TEXT_SECTION)))
                        + 4.0,
                );
                theme::text(
                    ui,
                    "+",
                    theme::semibold(theme::TEXT_SECTION),
                    palette.secondary,
                );
                let response = ui.add(
                    egui::TextEdit::singleline(&mut app.pair_phone)
                        .id(id)
                        .hint_text(
                            egui::RichText::new("15551234567")
                                .color(palette.dim)
                                .font(theme::regular(theme::TEXT_SECTION)),
                        )
                        .font(theme::regular(theme::TEXT_SECTION))
                        .text_color(palette.text)
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY),
                );
                if !response.has_focus() && app.pair_phone.is_empty() {
                    response.request_focus();
                }
            });
        });
    theme::focus_outline(ui, id, field.response.rect, f32::from(theme::RADIUS));
    ui.add_space(crate::theme::SPACE_S);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let ready = app.pair_phone.chars().filter(char::is_ascii_digit).count() >= 7;
            // Stay the main action, but look and read as unavailable until
            // the number is long enough.
            let hint = crate::i18n::gettext(
                app.locale,
                "Enter the whole number, starting with the country code",
            );
            let get_code = ui
                .add_enabled_ui(ready, |ui| {
                    theme::pill_button(
                        ui,
                        &palette,
                        &crate::i18n::gettext(app.locale, "Get a code"),
                        true,
                    )
                    .on_disabled_hover_text(hint)
                })
                .inner;
            if (get_code.clicked() || submit) && ready {
                app.actions
                    .push(Action::PairWithPhone(app.pair_phone.clone()));
            }
            if theme::pill_button(
                ui,
                &palette,
                &crate::i18n::gettext(app.locale, "Cancel"),
                false,
            )
            .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

fn new_contact(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    title(ui, app, &crate::i18n::gettext(app.locale, "New contact"));
    theme::paragraph(
        ui,
        crate::i18n::gettext(
            app.locale,
            "Enter a phone number with its country code. Add a name to save the contact, or leave it blank to message the number without saving it. WhatsApp uses the first name as the display name.",
        ),
        theme::regular(theme::TEXT_CONTROL),
        palette.secondary,
    );
    ui.add_space(crate::theme::SPACE_XS);
    let boxed = |ui: &mut egui::Ui, inner: &mut dyn FnMut(&mut egui::Ui) -> egui::Response| {
        let field = Frame::new()
            .fill(palette.surface)
            .corner_radius(CornerRadius::same(theme::RADIUS))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(
                        ui.ctx().fonts_mut(|fonts| {
                            fonts.row_height(&theme::regular(theme::TEXT_SECTION))
                        }) + 4.0,
                    );
                    inner(ui)
                })
                .inner
            });
        theme::focus_outline(
            ui,
            field.inner.id,
            field.response.rect,
            f32::from(theme::RADIUS),
        );
        field.inner
    };
    macro_rules! edit {
        ($buffer:expr, $salt:literal, $hint:expr, $width:expr) => {
            egui::TextEdit::singleline($buffer)
                .id(egui::Id::new($salt))
                .hint_text(
                    egui::RichText::new($hint)
                        .color(palette.dim)
                        .font(theme::regular(theme::TEXT_SECTION)),
                )
                .font(theme::regular(theme::TEXT_SECTION))
                .text_color(palette.text)
                .frame(egui::Frame::NONE)
                .desired_width($width)
        };
    }
    let phone_empty = app.new_contact_phone.is_empty();
    let phone_field = boxed(ui, &mut |ui| {
        let response = ui.add(edit!(
            &mut app.new_contact_phone,
            "new-contact-phone",
            "+1 555 123 4567",
            f32::INFINITY
        ));
        if !response.has_focus() && phone_empty {
            response.request_focus();
        }
        response
    });
    ui.add_space(crate::theme::SPACE_XS);
    let first_name_hint = crate::i18n::gettext(app.locale, "First name");
    let surname_hint = crate::i18n::gettext(app.locale, "Surname");
    let (first_field, last_field) = ui
        .horizontal(|ui| {
            let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0 - 24.0;
            let format =
                egui::TextFormat::simple(theme::regular(theme::TEXT_SECTION), palette.text);
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
                crate::bidi::layout_field(ui, text.as_str(), &format, wrap)
            };
            let first_align = if crate::bidi::base_rtl(&app.new_contact_name) {
                Align::RIGHT
            } else {
                Align::LEFT
            };
            let last_align = if crate::bidi::base_rtl(&app.new_contact_last) {
                Align::RIGHT
            } else {
                Align::LEFT
            };
            let first = boxed(ui, &mut |ui| {
                ui.add(
                    edit!(
                        &mut app.new_contact_name,
                        "new-contact-first",
                        first_name_hint.as_ref(),
                        half
                    )
                    .horizontal_align(first_align)
                    .layouter(&mut layouter),
                )
            });
            let last = boxed(ui, &mut |ui| {
                ui.add(
                    edit!(
                        &mut app.new_contact_last,
                        "new-contact-last",
                        surname_hint.as_ref(),
                        half
                    )
                    .horizontal_align(last_align)
                    .layouter(&mut layouter),
                )
            });
            (first, last)
        })
        .inner;
    // A leading plus, spaces, hyphens and brackets are formatting; anything
    // else (an extension, a letter) would change the number, so it is refused.
    let digits = crate::util::international_phone(&app.new_contact_phone).unwrap_or_default();
    let ready = !digits.is_empty() && !app.new_contact_pending;
    let named = !app.new_contact_name.trim().is_empty() || !app.new_contact_last.trim().is_empty();
    let submitted =
        (phone_field.lost_focus() || first_field.lost_focus() || last_field.lost_focus())
            && ui.input(|input| input.key_pressed(egui::Key::Enter));
    ui.add_space(crate::theme::SPACE_XS);
    // As on the phone, each contact chooses; the choice starts the next one.
    ui.add_enabled(
        named,
        egui::Checkbox::new(
            &mut app.new_contact_to_phone,
            crate::i18n::gettext(app.locale, "Also save to your phone's contacts"),
        ),
    );
    let to_phone = Some(app.new_contact_to_phone);
    ui.add_space(crate::theme::SPACE_S);
    ui.horizontal(|ui| {
        if app.new_contact_pending {
            theme::spinner(ui, 16.0, palette.accent);
            theme::text(
                ui,
                crate::i18n::gettext(app.locale, "Checking the number…"),
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (save, message) = ui
                .add_enabled_ui(ready, |ui| {
                    let hint = if app.new_contact_pending {
                        crate::i18n::gettext(app.locale, "Checking the number…")
                    } else {
                        crate::i18n::gettext(
                            app.locale,
                            "Enter a phone number with its country code, using only digits, spaces, hyphens and brackets",
                        )
                    };
                    let save = theme::pill_button(
                        ui,
                        &palette,
                        &crate::i18n::gettext(app.locale, "Save contact"),
                        named,
                    )
                    .on_disabled_hover_text(hint.as_ref())
                    .clicked();
                    let message = theme::pill_button(
                        ui,
                        &palette,
                        &crate::i18n::gettext(app.locale, "Message"),
                        !named,
                    )
                    .on_disabled_hover_text(hint.as_ref())
                    .clicked();
                    (save, message)
                })
                .inner;
            if theme::pill_button(
                ui,
                &palette,
                &crate::i18n::gettext(app.locale, "Cancel"),
                false,
            )
            .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
            // Enter saves a named contact or opens an unnamed chat.
            if ready && (save || (submitted && named)) {
                app.actions.push(Action::NewContact {
                    phone: digits.clone(),
                    first: app.new_contact_name.trim().to_owned(),
                    last: app.new_contact_last.trim().to_owned(),
                    to_phone,
                });
            } else if ready && (message || submitted) {
                app.actions.push(Action::NewContact {
                    phone: digits.clone(),
                    first: String::new(),
                    last: String::new(),
                    to_phone: None,
                });
            }
        });
    });
}

/// The disappearing-message timer line, centred under a chat's photo with the
/// same timer icon as the chat list badge, and what it drew.
///
/// The row is measured and centred by hand: a nested centred container claims
/// the column's whole height in egui. The text is cut to what is left beside
/// the icon, so a long translation cannot widen the dialog, and the horizontal
/// item spacing is cleared because egui adds it on top of `gap`, which would
/// otherwise make the row wider than the budget it was measured against.
pub(super) fn disappearing_timer_row(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    text: &str,
) -> TimerRow {
    const ICON: f32 = 12.0;
    const GAP: f32 = 5.0;
    let font = theme::regular(theme::TEXT_CAPTION);
    let line = super::widgets::line(
        ui,
        text,
        font,
        palette.secondary,
        (ui.available_width() - ICON - GAP).max(0.0),
        1,
    );
    let height = line.size().y;
    let mut drawn = TimerRow {
        text: text.to_owned(),
        rect: Rect::NOTHING,
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(((ui.available_width() - ICON - GAP - line.size().x) / 2.0).max(0.0));
        let (slot, _) = ui.allocate_exact_size(vec2(ICON, height), Sense::hover());
        let icon = Rect::from_center_size(slot.center(), vec2(ICON, ICON));
        theme::paint_icon(ui, Icon::Timer, icon, ICON, palette.secondary);
        ui.add_space(GAP);
        let (slot, _) = ui.allocate_exact_size(line.size(), Sense::hover());
        line.paint(ui, slot.min, palette.secondary);
        drawn.rect = icon.union(slot);
    });
    drawn
}

/// Where the disappearing-message timer row was drawn, for tests: what it
/// said and where it landed, and nothing at all when no row was drawn.
pub fn disappearing_timer_id() -> egui::Id {
    egui::Id::new("disappearing-timer")
}

/// The timer row as drawn, for tests.
#[derive(Clone, Debug)]
pub struct TimerRow {
    pub text: String,
    pub rect: egui::Rect,
}

/// A filled button for a destructive action.
pub(super) fn danger_button(ui: &mut egui::Ui, app: &mut App, label: &str) -> egui::Response {
    let palette = app.palette;
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::semibold(theme::TEXT_CONTROL),
        egui::Color32::WHITE,
    );
    let size = galley.size() + egui::vec2(36.0, 16.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    // Announced like every other button: AccessKit reads its label. In a
    // dialog egui's own Tab order reaches it; in the info panel the caller
    // puts it in the main cycle.
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, rect.height() / 2.0);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let hover = super::chats::row_hover_amount(ui, response.id, response.hovered());
        let fill = palette.danger.gamma_multiply(1.0 - 0.15 * hover);
        ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
        ui.painter().galley(
            rect.center() - galley.size() / 2.0,
            galley,
            egui::Color32::WHITE,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    #[test]
    fn chinese_delete_body_is_neutral_for_one_or_multiple_selected_messages() {
        for count in [1, 2] {
            let body =
                super::deletion_body(crate::i18n::Locale::ChineseSimplified, false, Some(count));
            assert!(body.contains("手机和关联设备"), "{body}");
            assert!(body.contains("所选消息"), "{body}");
            assert!(!body.contains("这些消息"), "{body}");
        }
    }
    use crate::model::{Chat, ChatKind};
    use crate::theme;

    /// The timer line stays inside the chat info dialog's own width whatever it
    /// has to say: a label longer than the dialog is cut, not laid out wider,
    /// and a short one is centred on it.
    #[test]
    fn the_timer_row_fits_the_dialog_however_long_its_label() {
        let width = 360.0_f32;
        for label in [
            "Disappearing messages: 24 hours",
            "Disappearing messages: 90 days",
            &"Disappearing messages: a translation far longer than any chat info dialog can be "
                .repeat(4),
        ] {
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 400.0));
            let ctx = egui::Context::default();
            let slot = std::cell::RefCell::new(None);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    let mut row_ui = egui::Ui::new(
                        ui.ctx().clone(),
                        egui::Id::new("timer-row-test"),
                        egui::UiBuilder::new().max_rect(bounds),
                    );
                    *slot.borrow_mut() = Some(super::disappearing_timer_row(
                        &mut row_ui,
                        &theme::Palette::dark(),
                        label,
                    ));
                },
            );
            // Headless tests must apply font-atlas updates themselves.
            output.textures_delta.clear();
            let drawn = slot.into_inner().expect("a drawn row");
            assert!(
                drawn.rect.left() >= bounds.left() - 0.5,
                "{label:?}: {} starts left of the dialog",
                drawn.rect.left()
            );
            assert!(
                drawn.rect.right() <= bounds.right() + 0.5,
                "{label:?}: {} runs past the dialog",
                drawn.rect.right()
            );
            assert!(
                (drawn.rect.center().x - bounds.center().x).abs() < 1.0,
                "{label:?}: off centre by {}",
                drawn.rect.center().x - bounds.center().x
            );
        }
    }

    #[test]
    fn locked_chats_are_not_forward_destinations() {
        let mut chat = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        chat.locked = true;

        assert!(!super::forwardable(&chat));

        chat.locked = false;
        assert!(super::forwardable(&chat));

        chat.kind = ChatKind::Broadcast;
        assert!(!super::forwardable(&chat));
    }
}

#[cfg(test)]
mod deletion_count_tests {
    #[test]
    fn confirmation_counts_include_a_single_selected_message() {
        assert_eq!(
            super::selected_message_count(crate::i18n::Locale::English, 1),
            "1 selected message"
        );
        assert_eq!(
            super::selected_message_count(crate::i18n::Locale::English, 2),
            "2 selected messages"
        );
        for (count, expected) in [
            (1, "1 сообщение выбрано"),
            (2, "2 сообщения выбрано"),
            (5, "5 сообщений выбрано"),
        ] {
            assert_eq!(
                super::selected_message_count(crate::i18n::Locale::Russian, count),
                expected
            );
        }
    }
}
