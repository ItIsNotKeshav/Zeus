//! The scheduled messages dialogs (beta): picking a reminder's text and
//! time, and the list of a chat's reminders to change or cancel.
//!
//! Both only push actions; `app/scheduled.rs` applies them. The dialog says
//! plainly what happens at the time: the message comes back to the
//! composer and Zeus reminds you, and you press Send; or, with automatic
//! sending on (Settings > Experimental), Zeus sends it itself (see
//! `crate::scheduled`).

use egui::{Align, Layout};

use super::controls;
use crate::app::App;
use crate::model::{Action, Dialog};
use crate::scheduled::{self, Draft};
use crate::theme::{self, Icon};

/// A dialog's title row: an icon, the title, and a close button.
fn title_row(app: &mut App, ui: &mut egui::Ui, title: &str) {
    let palette = app.palette;
    let locale = app.locale;
    ui.horizontal(|ui| {
        theme::icon(ui, Icon::Clock, 20.0, palette.accent);
        theme::text(ui, title, theme::bold(theme::TEXT_TITLE), palette.text);
        theme::text(
            ui,
            crate::i18n::gettext(locale, "Beta"),
            theme::medium(theme::TEXT_CAPTION),
            palette.accent,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(
                ui,
                Icon::X,
                16.0,
                palette.secondary,
                palette.text,
                &crate::i18n::gettext(locale, "Close"),
            )
            .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
}

/// The schedule dialog: the text, the day and the time, with a line under
/// them saying when it comes due or what is wrong.
pub fn compose(app: &mut App, ui: &mut egui::Ui, chat: &str) {
    let palette = app.palette;
    let locale = app.locale;
    let title = if app.schedule_draft.editing.is_some() {
        crate::i18n::gettext(locale, "Edit scheduled message")
    } else {
        crate::i18n::gettext(locale, "Schedule message")
    };
    title_row(app, ui, &title);
    ui.add_space(theme::SPACE_S);

    let hint = crate::i18n::gettext(locale, "Message");
    let field = egui::Frame::new()
        // The tint of the date and time fields below, so the three read as
        // one form in both themes (the surface colour vanishes in light).
        .fill(palette.tint(theme::TINT_FIELD))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut app.schedule_draft.text)
                    .id(ui.make_persistent_id("scheduled-text"))
                    .hint_text(
                        egui::RichText::new(hint.as_ref())
                            .color(palette.dim)
                            .font(theme::regular(theme::TEXT_BODY)),
                    )
                    .font(theme::regular(theme::TEXT_BODY))
                    .text_color(palette.text)
                    .frame(egui::Frame::NONE)
                    .char_limit(scheduled::MAX_TEXT)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            )
        });
    theme::focus_outline(
        ui,
        field.inner.id,
        field.response.rect,
        f32::from(theme::RADIUS),
    );

    ui.add_space(theme::SPACE_S);
    ui.horizontal(|ui| {
        let half = ((ui.available_width() - ui.spacing().item_spacing.x) / 2.0).max(80.0);
        let date_hint = crate::i18n::gettext(locale, "YYYY-MM-DD");
        controls::Field::new(&mut app.schedule_draft.date)
            .id(ui.make_persistent_id("scheduled-date"))
            .hint(date_hint.as_ref())
            .char_limit(10)
            .width(half)
            .show(ui, &palette);
        let time_hint = crate::i18n::gettext(locale, "HH:MM");
        controls::Field::new(&mut app.schedule_draft.time)
            .id(ui.make_persistent_id("scheduled-time"))
            .hint(time_hint.as_ref())
            .char_limit(8)
            .width(half)
            .show(ui, &palette);
    });

    // Quick picks: an hour from now, and tomorrow morning.
    let now = crate::util::now();
    let zone = crate::util::zone();
    ui.horizontal(|ui| {
        let in_an_hour = crate::i18n::gettext(locale, "In 1 hour");
        if theme::soft_button(ui, &palette, None, &in_an_hour, false).clicked() {
            let fresh = Draft::new(String::new(), now, &zone);
            app.schedule_draft.date = fresh.date;
            app.schedule_draft.time = fresh.time;
        }
        let tomorrow = crate::i18n::gettext(locale, "Tomorrow 9:00");
        if theme::soft_button(ui, &palette, None, &tomorrow, false).clicked() {
            let day = jiff::Timestamp::from_second(now)
                .ok()
                .and_then(|at| at.to_zoned(zone.clone()).date().tomorrow().ok());
            if let Some(day) = day {
                app.schedule_draft.date = day.to_string();
                app.schedule_draft.time = "09:00".into();
            }
        }
    });

    ui.add_space(theme::SPACE_XS);
    let valid = app.schedule_draft.validated(now, &zone);
    match valid {
        Ok(due) => {
            let when = crate::util::due_stamp(locale, due);
            let line = if app.settings.scheduled_auto_send {
                crate::i18n::gettext(locale, "Sends {time}, local time.")
            } else {
                crate::i18n::gettext(locale, "Comes back {time}, local time.")
            }
            .replace("{time}", &when);
            theme::text(ui, line, theme::medium(theme::TEXT_CAPTION), palette.text);
        }
        Err(invalid) => {
            theme::text(
                ui,
                crate::i18n::gettext(locale, invalid.message()),
                theme::regular(theme::TEXT_CAPTION),
                palette.dim,
            );
        }
    }
    ui.add(
        egui::Label::new(
            egui::RichText::new(if app.settings.scheduled_auto_send {
                crate::i18n::gettext(
                    locale,
                    "Zeus sends the message itself at that time. If Zeus is closed or offline then, it sends it as soon as it is next open and online, and tells you it went out late.",
                )
            } else {
                crate::i18n::gettext(
                    locale,
                    "Zeus puts the message back in the chat's text box at that time and reminds you. You press Send. If Zeus is closed then, it reminds you when it next opens.",
                )
            })
            .font(theme::regular(theme::TEXT_CAPTION))
            .color(palette.secondary),
        )
        .wrap(),
    );

    ui.add_space(theme::SPACE_S);
    ui.horizontal(|ui| {
        if theme::soft_button(
            ui,
            &palette,
            None,
            &crate::i18n::gettext(locale, "Cancel"),
            false,
        )
        .clicked()
        {
            app.actions.push(Action::CloseDialog);
        }
        ui.add_enabled_ui(valid.is_ok(), |ui| {
            let label = if app.schedule_draft.editing.is_some() {
                crate::i18n::gettext(locale, "Save")
            } else {
                crate::i18n::gettext(locale, "Schedule")
            };
            if theme::pill_button(ui, &palette, &label, true).clicked() {
                app.actions.push(Action::SaveScheduled {
                    chat: chat.into(),
                    draft: app.schedule_draft.clone(),
                });
            }
        });
    });
}

/// The chat's reminders, soonest first, each with its time, the start of
/// its text, and buttons to change or cancel it.
pub fn list(app: &mut App, ui: &mut egui::Ui, chat: &str) {
    let palette = app.palette;
    let locale = app.locale;
    title_row(app, ui, &crate::i18n::gettext(locale, "Scheduled messages"));
    ui.add_space(theme::SPACE_S);
    let rows: Vec<scheduled::Scheduled> =
        scheduled::of_chat(&app.scheduled, chat).cloned().collect();
    if rows.is_empty() {
        theme::text(
            ui,
            crate::i18n::gettext(locale, "Nothing scheduled in this chat."),
            theme::regular(theme::TEXT_BODY),
            palette.secondary,
        );
    }
    let height = (ui.ctx().content_rect().height() - 260.0).clamp(90.0, 360.0);
    egui::ScrollArea::vertical()
        .id_salt("scheduled-list")
        .max_height(height)
        .show(ui, |ui| {
            for row in &rows {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 72.0).max(120.0));
                        theme::text(
                            ui,
                            crate::util::due_stamp(locale, row.due_at),
                            theme::medium(theme::TEXT_CAPTION),
                            palette.accent,
                        );
                        // One line of the text: the dialog is a list, and
                        // Edit shows the rest.
                        let first = row
                            .text
                            .lines()
                            .find(|line| !line.trim().is_empty())
                            .unwrap_or_default();
                        theme::text(ui, first, theme::regular(theme::TEXT_BODY), palette.text);
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_button(
                            ui,
                            Icon::Trash,
                            16.0,
                            palette.secondary,
                            palette.danger,
                            &crate::i18n::gettext(locale, "Cancel scheduled message"),
                        )
                        .clicked()
                        {
                            app.actions.push(Action::CancelScheduled(row.id));
                        }
                        if theme::icon_button(
                            ui,
                            Icon::Pencil,
                            16.0,
                            palette.secondary,
                            palette.text,
                            &crate::i18n::gettext(locale, "Edit scheduled message"),
                        )
                        .clicked()
                        {
                            app.actions.push(Action::EditScheduled(row.id));
                        }
                    });
                });
                ui.add_space(theme::SPACE_XS);
            }
        });
    ui.add_space(theme::SPACE_S);
    ui.horizontal(|ui| {
        if theme::soft_button(
            ui,
            &palette,
            Some(Icon::Plus),
            &crate::i18n::gettext(locale, "Schedule message"),
            false,
        )
        .clicked()
        {
            app.actions.push(Action::ComposeScheduled(chat.into()));
        }
    });
}

/// The composer menu's entries: schedule what is typed, and the chat's
/// list when it has any. Nothing while the beta is off.
pub fn menu_items(app: &mut App, ui: &mut egui::Ui, chat: &str) {
    if !app.settings.scheduled_messages {
        return;
    }
    let palette = app.palette;
    let label = crate::i18n::gettext(app.locale, "Schedule message");
    if super::widgets::menu_item(ui, &palette, Some(Icon::Clock), &label) {
        app.actions.push(Action::ComposeScheduled(chat.into()));
    }
    let count = scheduled::of_chat(&app.scheduled, chat).count();
    if count > 0 {
        let label = crate::i18n::gettext(app.locale, "Scheduled ({count})")
            .replace("{count}", &count.to_string());
        if super::widgets::menu_item(ui, &palette, Some(Icon::Calendar), &label) {
            app.actions
                .push(Action::ShowDialog(Dialog::ScheduledMessages(chat.into())));
        }
    }
}
