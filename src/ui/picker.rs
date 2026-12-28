//! The picker above the composer: emoji, GIFs, and stickers.
//! Also the full emoji picker used to react to a message.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{
    Align, Align2, CornerRadius, Frame, Key, Layout, Margin, Modifiers, Rect, Sense, Stroke, Vec2,
    pos2, vec2,
};

use super::controls;
use super::widgets::FrostedPopup;
use crate::app::App;
use crate::emoji;
use crate::i18n::gettext;
use crate::model::{Action, Dialog, PickerTab, StickerPack, StickerShelf};
use crate::theme::{self, Icon, Palette};

use super::conversation;
use super::widgets;

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 400.0;
/// Frame inner margin on each side. Placement uses the outer size.
const FRAME_MARGIN: i8 = 10;
/// Minimum emoji cell width. Columns expand to fill the grid.
const CELL: f32 = 40.0;

/// An emoji-grid heading or row.
enum Row {
    Header(&'static str),
    Emoji {
        first: usize,
        values: Vec<&'static str>,
    },
}

/// Where the composer's picker may go, when not the whole window: a
/// bubble's card sets it while it hosts the picker.
pub fn bounds_id() -> egui::Id {
    egui::Id::new("picker-bounds")
}

/// The sticker tiles the picker drew, as file and drawn size, so closing it
/// can let their textures and frames go.
#[derive(Clone, Default)]
struct PickerLoaded(std::collections::HashSet<(PathBuf, [u32; 2])>);

fn loaded_id() -> egui::Id {
    egui::Id::new("picker-loaded-stickers")
}

/// Forgets every texture and animation frame the sticker tab loaded. The
/// driver keeps the high-water mark of GPU memory, so a shelf of 512 px
/// stickers must not outlive the panel.
///
/// Not on Windows: there decoding every sticker again on each opening took a
/// quarter more CPU than keeping them, and the image cache and the
/// animations let unseen ones go anyway.
fn release_stickers(ctx: &egui::Context) {
    if cfg!(target_os = "windows") {
        return;
    }
    let Some(loaded) = ctx.data_mut(|data| data.remove_temp::<PickerLoaded>(loaded_id())) else {
        return;
    };
    let mut paths = Vec::with_capacity(loaded.0.len());
    for (path, [width, height]) in loaded.0 {
        let size = vec2(width as f32, height as f32);
        let uri = crate::image_cache::fit_still_uri(ctx, &path, size);
        crate::image_cache::forget_exact(ctx, &uri);
        paths.push(path);
    }
    crate::animation::forget(ctx, &paths);
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    if app.picker != Some(PickerTab::Stickers) || app.reaction_target.is_some() {
        release_stickers(ctx);
    }
    if app.picker == Some(PickerTab::Emoji) && app.reaction_target.is_none() {
        if app.picker_recent.is_none() {
            app.picker_recent = Some(app.settings.recent_emoji.clone());
        }
    } else {
        app.picker_recent = None;
    }
    if app.reaction_target.is_some() {
        reaction_picker(app, ctx);
        return;
    }
    let Some(tab) = app.picker else {
        return;
    };
    let palette = app.palette;
    let Some(anchor) = app.picker_anchor else {
        return;
    };
    // A bubble's card hosts it in a smaller window: there it keeps to the
    // card, as narrow and short as the card needs.
    let screen = ctx
        .data(|data| data.get_temp::<Rect>(bounds_id()))
        .unwrap_or_else(|| ctx.content_rect());
    let margin = 2.0 * f32::from(FRAME_MARGIN);
    let width = WIDTH.min(screen.width() - 16.0 - margin).max(200.0);
    let height = HEIGHT
        .min(anchor.top() - screen.top() - 18.0 - margin)
        .max(220.0);
    let x = anchor.left().clamp(
        screen.left() + 8.0,
        (screen.right() - width - margin - 8.0).max(screen.left() + 8.0),
    );
    let y = (anchor.top() - height - margin - 10.0).max(screen.top() + 8.0);
    let id = egui::Id::new("picker");
    let frost = widgets::Frost::reserve(
        ctx,
        egui::LayerId::new(egui::Order::Foreground, id),
        theme::RADIUS_DIALOG,
    );
    let area = egui::Area::new(id)
        .fixed_pos(pos2(x, y))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            Frame::new()
                .fill(palette.menu_glass())
                .stroke(Stroke::new(1.0, palette.outline))
                .corner_radius(CornerRadius::same(theme::RADIUS_DIALOG))
                .inner_margin(Margin::same(10))
                .shadow(palette.float_shadow())
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.set_height(height);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let body_height = height - 44.0;
                    ui.allocate_ui_with_layout(
                        vec2(width, body_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| match tab {
                            PickerTab::Emoji => emoji_tab(app, ui, &palette),
                            PickerTab::Gifs => gif_tab(app, ui, &palette),
                            PickerTab::Stickers => sticker_tab(app, ui, &palette),
                        },
                    );
                    // Keep the tabs at the bottom when content is short.
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                        tabs(app, ui, &palette, tab);
                    });
                });
        });
    frost.place(area.response.rect);
    if app.picture_edit.is_some() {
        // Over the picture editor, which holds the pointer as a modal layer:
        // the picker takes it from there while open.
        let layer = egui::LayerId::new(egui::Order::Foreground, id);
        ctx.move_to_top(layer);
        ctx.memory_mut(|memory| memory.set_modal_layer(layer));
    }
    // Grows up from the button that opened it, and goes back the same way.
    super::closing::surface(
        ctx,
        egui::LayerId::new(egui::Order::Foreground, id),
        pos2(anchor.center().x, area.response.rect.bottom()),
        theme::MOTION_PANEL,
    );
    // Close on outside clicks, except on the toggle button, a sticker menu, or
    // a dialog the picker opened.
    let rect = area.response.rect;
    let clicked_outside = !egui::Popup::is_any_open(ctx)
        && app.dialog.is_none()
        && ctx.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !rect.contains(pos) && !anchor.contains(pos))
        });
    if clicked_outside {
        app.actions.push(Action::ClosePicker);
    }
}

fn tabs(app: &mut App, ui: &mut egui::Ui, palette: &Palette, current: PickerTab) {
    let locale = app.locale;
    let emoji = gettext(locale, "Emoji");
    let gif = gettext(locale, "GIF");
    let stickers = gettext(locale, "Stickers");
    ui.horizontal(|ui| {
        // A GIF cannot be laid on a picture, so the editor's picker leaves
        // them out.
        let over_picture = app.picture_edit.is_some();
        let entries: Vec<_> = [
            (PickerTab::Emoji, Icon::Smile, emoji.as_ref()),
            (PickerTab::Gifs, Icon::Gif, gif.as_ref()),
            (PickerTab::Stickers, Icon::Sticker, stickers.as_ref()),
        ]
        .into_iter()
        .filter(|(tab, _, _)| !(over_picture && *tab == PickerTab::Gifs))
        .collect();
        let spacing = ui.spacing().item_spacing.x;
        let total = entries
            .iter()
            .map(|(_, _, label)| theme::soft_button_width(ui, label, true))
            .sum::<f32>()
            + spacing * (entries.len() as f32 - 1.0);
        ui.add_space((ui.available_width() - total).max(0.0) / 2.0);
        for (tab, icon, label) in entries {
            if theme::soft_button(ui, palette, Some(icon), label, tab == current).clicked()
                && tab != current
            {
                app.actions.push(Action::TogglePicker(tab));
            }
        }
    });
}

fn search_box(
    ui: &mut egui::Ui,
    palette: &Palette,
    id: &str,
    text: &mut String,
    hint: &str,
) -> egui::Response {
    let width = ui.available_width();
    widgets::search_field(ui, palette, egui::Id::new(id), text, hint, width)
}

// --- emoji ---------------------------------------------------------------

fn group_name(group: emojis::Group) -> &'static str {
    match group {
        emojis::Group::SmileysAndEmotion => "Smileys & Emotion",
        emojis::Group::PeopleAndBody => "People & Body",
        emojis::Group::AnimalsAndNature => "Animals & Nature",
        emojis::Group::FoodAndDrink => "Food & Drink",
        emojis::Group::TravelAndPlaces => "Travel & Places",
        emojis::Group::Activities => "Activities",
        emojis::Group::Objects => "Objects",
        emojis::Group::Symbols => "Symbols",
        emojis::Group::Flags => "Flags",
    }
}

fn usable_recent(recent: &[String]) -> Vec<&'static str> {
    recent
        .iter()
        .filter_map(|emoji| emoji::lookup(emoji).map(|emoji| emoji.as_str()))
        .collect()
}

/// About as many emoji as an opening picker shows: ten columns of eight
/// rows, with a row to spare.
const FIRST_PAGE: usize = 90;

/// What an emoji picker shows as it opens: its category tabs, the recent
/// emoji, then the first group, up to a page. Their pictures are queued
/// before the first frame asks for them.
pub fn first_page(recent: &[String]) -> Vec<&'static str> {
    CATEGORIES
        .iter()
        .map(|(_, icon, _)| *icon)
        .chain(
            usable_recent(recent)
                .into_iter()
                .chain(emoji::catalogue().map(|emoji| emoji.as_str()))
                .take(FIRST_PAGE),
        )
        .collect()
}

fn rows_for(
    query: &str,
    recent: &[String],
    columns: usize,
    recent_label: &'static str,
) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    let mut rows = Vec::new();
    let mut next = 0;
    let mut chunk = |rows: &mut Vec<Row>, list: Vec<&'static str>| {
        for part in list.chunks(columns) {
            let first = next;
            next += part.len();
            rows.push(Row::Emoji {
                first,
                values: part.to_vec(),
            });
        }
    };
    if !query.is_empty() {
        let found: Vec<&'static str> = emoji::catalogue()
            .filter(|emoji| {
                emoji.name().to_lowercase().contains(&query)
                    || emoji
                        .shortcodes()
                        .any(|code| code.to_lowercase().contains(&query))
            })
            .map(|emoji| emoji.as_str())
            .collect();
        if found.is_empty() {
            rows.push(Row::Header("Nothing matches"));
        } else {
            chunk(&mut rows, found);
        }
        return rows;
    }
    let recent = usable_recent(recent);
    if !recent.is_empty() {
        rows.push(Row::Header(recent_label));
        chunk(&mut rows, recent);
    }
    for group in emojis::Group::iter() {
        rows.push(Row::Header(group_name(group)));
        chunk(
            &mut rows,
            group
                .emojis()
                .filter(|emoji| emoji::offered(emoji))
                .map(|emoji| emoji.as_str())
                .collect(),
        );
    }
    rows
}

pub(super) fn place_picker(
    screen: Rect,
    anchor: Option<Rect>,
    width: f32,
    height: f32,
) -> egui::Pos2 {
    let max_x = (screen.right() - width - 8.0).max(screen.left() + 8.0);
    let x = match anchor {
        Some(anchor) => anchor.left().clamp(screen.left() + 8.0, max_x),
        None => (screen.center().x - width / 2.0).clamp(screen.left() + 8.0, max_x),
    };
    let y = match anchor {
        Some(anchor) => {
            let above = anchor.top() - height - 10.0;
            if above >= screen.top() + 8.0 {
                above
            } else {
                // What it opens from may have scrolled above the window.
                (anchor.bottom() + 10.0)
                    .min(screen.bottom() - height - 8.0)
                    .max(screen.top() + 8.0)
            }
        }
        None => (screen.center().y - height / 2.0).max(screen.top() + 8.0),
    };
    pos2(x, y)
}

/// Category tabs under an emoji grid, WhatsApp-style. The first entry stands
/// for the grid's own recent section, whatever it is called there.
const CATEGORIES: &[(Option<emojis::Group>, &str, &str)] = &[
    (None, "🕒", "Frequently Used"),
    (
        Some(emojis::Group::SmileysAndEmotion),
        "😀",
        "Smileys & Emotion",
    ),
    (Some(emojis::Group::PeopleAndBody), "👋", "People & Body"),
    (
        Some(emojis::Group::AnimalsAndNature),
        "🐻",
        "Animals & Nature",
    ),
    (Some(emojis::Group::FoodAndDrink), "🍔", "Food & Drink"),
    (
        Some(emojis::Group::TravelAndPlaces),
        "🚗",
        "Travel & Places",
    ),
    (Some(emojis::Group::Activities), "⚽", "Activities"),
    (Some(emojis::Group::Objects), "💡", "Objects"),
    (Some(emojis::Group::Symbols), "🔣", "Symbols"),
    (Some(emojis::Group::Flags), "🏁", "Flags"),
];

fn category_entries(
    has_recent: bool,
    recent_label: &'static str,
) -> impl Iterator<Item = (Option<emojis::Group>, &'static str, &'static str)> {
    CATEGORIES
        .iter()
        .copied()
        .filter(move |(group, _, _)| group.is_some() || has_recent)
        .map(move |(group, glyph, label)| {
            (
                group,
                glyph,
                if group.is_none() { recent_label } else { label },
            )
        })
}

fn header_row(rows: &[Row], label: &str) -> Option<usize> {
    rows.iter().position(|row| match row {
        Row::Header(found) => *found == label,
        Row::Emoji { .. } => false,
    })
}

/// Scroll target for a category tab. A stale Recent / Frequently Used jump
/// falls back to the first Unicode group when that header is absent.
fn resolve_jump(jump: Option<&'static str>, rows: &[Row]) -> Option<&'static str> {
    let label = jump?;
    if header_row(rows, label).is_some() {
        return Some(label);
    }
    emojis::Group::iter()
        .map(group_name)
        .find(|name| header_row(rows, name).is_some())
}

fn take_plain_key(ui: &mut egui::Ui, key: Key) -> bool {
    ui.input_mut(|input| {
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
    })
}

fn move_emoji_selection(selected: usize, count: usize, columns: usize, key: Key) -> usize {
    if count == 0 {
        return 0;
    }
    let selected = selected.min(count - 1);
    match key {
        Key::ArrowLeft => selected.saturating_sub(1),
        Key::ArrowRight => (selected + 1).min(count - 1),
        Key::ArrowUp if selected >= columns => selected - columns,
        Key::ArrowDown if selected + columns < count => selected + columns,
        _ => selected,
    }
}

fn emoji_tab(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let width = ui.available_width();
    let grid_height = (ui.available_height() - 40.0).max(0.0);
    ui.allocate_ui_with_layout(
        vec2(width, grid_height),
        Layout::top_down(Align::Min),
        |ui| {
            if let Some(emoji) =
                emoji_grid(app, ui, palette, "emoji-search", "emoji-grid", "Recent")
            {
                app.actions.push(Action::InsertEmoji(emoji));
            }
        },
    );
    let has_recent = app
        .picker_recent
        .as_ref()
        .unwrap_or(&app.settings.recent_emoji)
        .iter()
        .any(|emoji| emoji::lookup(emoji).is_some());
    category_tabs(app, ui, palette, "emoji-grid", "Recent", has_recent);
}

fn reaction_picker(app: &mut App, ctx: &egui::Context) {
    let Some((chat, message)) = app.reaction_target.clone() else {
        return;
    };
    let palette = app.palette;
    let screen = ctx.content_rect();
    let menu = if app.reaction_beside_menu {
        ctx.data(|data| {
            data.get_temp::<Rect>(conversation::bubble_id(&chat, &message).with("menu-rect"))
        })
        .or(app.reaction_anchor)
    } else {
        app.reaction_anchor
    };
    let width = menu.map_or(WIDTH, |menu| {
        (screen.right() - menu.right() - 32.0).clamp(260.0, WIDTH)
    });
    let outer_width = width + f32::from(FRAME_MARGIN) * 2.0;
    let outer_height = HEIGHT + f32::from(FRAME_MARGIN) * 2.0;
    let pos = if let Some(menu) = menu
        && menu.right() + outer_width + 16.0 <= screen.right()
    {
        pos2(
            menu.right() + 8.0,
            menu.top()
                .min((screen.bottom() - outer_height - 8.0).max(screen.top() + 8.0)),
        )
    } else {
        place_picker(screen, menu, outer_width, outer_height)
    };
    let preview = app
        .conversations
        .get(&chat)
        .and_then(|conversation| conversation.message(&message))
        .map(|message| {
            (
                app.display_name(&message.sender),
                message.content.summary_in(app.locale),
            )
        });
    let id = egui::Id::new("reaction-picker");
    let frost = widgets::Frost::reserve(
        ctx,
        egui::LayerId::new(egui::Order::Foreground, id),
        theme::RADIUS_DIALOG,
    );
    let area = egui::Area::new(id)
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            // Picker chrome stays LTR even in RTL chats, matching WhatsApp.
            ui.allocate_ui_with_layout(
                vec2(outer_width, outer_height),
                Layout::top_down(Align::Min),
                |ui| {
                    Frame::new()
                        .fill(palette.menu_glass())
                        .stroke(Stroke::new(1.0, palette.outline))
                        .corner_radius(CornerRadius::same(theme::RADIUS_DIALOG))
                        .inner_margin(Margin::same(FRAME_MARGIN))
                        .shadow(palette.float_shadow())
                        .show(ui, |ui| {
                            ui.set_width(width);
                            ui.set_height(HEIGHT);
                            ui.spacing_mut().item_spacing.y = 6.0;
                            ui.horizontal(|ui| {
                                theme::text(
                                    ui,
                                    gettext(app.locale, "React to message"),
                                    theme::semibold(theme::TEXT_CONTROL),
                                    palette.text,
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if theme::icon_button(
                                        ui,
                                        Icon::X,
                                        14.0,
                                        palette.secondary,
                                        palette.text,
                                        &gettext(app.locale, "Close reactions"),
                                    )
                                    .clicked()
                                    {
                                        app.actions.push(Action::ClosePicker);
                                    }
                                });
                            });
                            if let Some((name, summary)) = &preview {
                                let line = widgets::line(
                                    ui,
                                    &format!("{name}: {summary}"),
                                    theme::regular(theme::TEXT_CAPTION),
                                    palette.secondary,
                                    width,
                                    1,
                                );
                                let (rect, _) = ui.allocate_exact_size(
                                    vec2(width, line.size().y),
                                    Sense::hover(),
                                );
                                line.paint(ui, rect.min, palette.secondary);
                            }
                            let body_height = HEIGHT - 100.0;
                            ui.allocate_ui_with_layout(
                                vec2(width, body_height),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    if let Some(emoji) = emoji_grid(
                                        app,
                                        ui,
                                        &palette,
                                        "reaction-emoji-search",
                                        "reaction-emoji-grid",
                                        "Frequently Used",
                                    ) {
                                        let current = app
                                            .conversations
                                            .get(&chat)
                                            .and_then(|conversation| conversation.message(&message))
                                            .and_then(conversation::own_reaction);
                                        app.actions.push(Action::React {
                                            chat: chat.clone(),
                                            message: message.clone(),
                                            emoji: conversation::reaction_choice(current, &emoji),
                                        });
                                    }
                                },
                            );
                            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                                let has_recent = app
                                    .settings
                                    .reaction_emoji
                                    .iter()
                                    .any(|(emoji, _)| emoji::lookup(emoji).is_some());
                                category_tabs(
                                    app,
                                    ui,
                                    &palette,
                                    "reaction-emoji-grid",
                                    "Frequently Used",
                                    has_recent,
                                );
                            });
                        });
                },
            );
        });
    frost.place(area.response.rect);
    let rect = area.response.rect;
    super::closing::surface(
        ctx,
        egui::LayerId::new(egui::Order::Foreground, id),
        rect.left_top(),
        theme::MOTION_QUICK,
    );
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("reaction-picker-rect"), rect));
    let clicked_outside = ctx.input(|input| {
        input.pointer.any_pressed()
            && input.pointer.interact_pos().is_some_and(|pos| {
                !rect.contains(pos) && !menu.is_some_and(|menu| menu.contains(pos))
            })
    });
    if clicked_outside {
        app.actions.push(Action::ClosePicker);
    }
}

fn category_tabs(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &Palette,
    grid_salt: &str,
    recent_label: &'static str,
    has_recent: bool,
) {
    let tabs: Vec<_> = category_entries(has_recent, recent_label).collect();
    let default = tabs.first().map(|(_, _, label)| *label);
    let current = visible_category(ui, grid_salt, &app.picker_search)
        .filter(|label| tabs.iter().any(|&(_, _, tab)| tab == *label));
    let cell = ((ui.available_width() - 4.0) / tabs.len() as f32).clamp(24.0, 36.0);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), cell),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let extra = (ui.available_width() - cell * tabs.len() as f32).max(0.0) / 2.0;
            ui.add_space(extra);
            for &(_, glyph, label) in &tabs {
                let selected = current == Some(label)
                    || (current.is_none()
                        && app.picker_search.is_empty()
                        && Some(label) == default);
                let (rect, response) = ui.allocate_exact_size(vec2(cell, cell), Sense::click());
                if ui.is_rect_visible(rect) {
                    if selected {
                        ui.painter().rect_filled(
                            rect.shrink(2.0),
                            6.0,
                            palette.accent.gamma_multiply(0.22),
                        );
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect.shrink(2.0),
                            theme::RADIUS_SMALL,
                            palette.surface_hover,
                        );
                    }
                    let line = widgets::line(
                        ui,
                        glyph,
                        theme::regular(theme::TEXT_SECTION),
                        palette.text,
                        cell,
                        1,
                    );
                    line.paint(ui, rect.center() - line.size() / 2.0, palette.text);
                    if selected {
                        ui.painter().hline(
                            rect.x_range().shrink(6.0),
                            rect.bottom() - 3.0,
                            Stroke::new(2.0, palette.accent),
                        );
                    }
                }
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(label)
                    .clicked()
                {
                    app.picker_search.clear();
                    app.emoji_selected = 0;
                    app.emoji_jump = Some(label);
                }
            }
        },
    );
}

fn visible_category(ui: &egui::Ui, scroll_salt: &str, query: &str) -> Option<&'static str> {
    if !query.trim().is_empty() {
        return None;
    }
    ui.ctx()
        .data(|data| {
            data.get_temp::<Option<&'static str>>(egui::Id::new(("emoji-visible", scroll_salt)))
        })
        .flatten()
}

fn emoji_grid(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &Palette,
    search_id: &'static str,
    scroll_salt: &'static str,
    recent_label: &'static str,
) -> Option<String> {
    let newly_opened = app.picker_focus;
    let search_active =
        app.picker_focus || ui.memory(|memory| memory.has_focus(egui::Id::new(search_id)));
    let movement = search_active
        .then(|| {
            [
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::ArrowUp,
                Key::ArrowDown,
            ]
            .into_iter()
            .find(|key| take_plain_key(ui, *key))
        })
        .flatten();
    let submit = search_active && take_plain_key(ui, Key::Enter);
    let mut search = app.picker_search.clone();
    let search_hint = gettext(app.locale, "Search emoji");
    let response = search_box(ui, palette, search_id, &mut search, &search_hint);
    let query_changed = search != app.picker_search;
    if query_changed {
        app.picker_search = search;
        app.emoji_selected = 0;
    }
    if app.picker_focus {
        app.picker_focus = false;
        response.request_focus();
    }
    // Reserve scrollbar space and fill the remaining width with whole columns.
    let width = ui.available_width() - 6.0;
    let columns = ((width / CELL).floor() as usize).max(1);
    let cell = width / columns as f32;
    let frequent: Vec<_> = app
        .settings
        .reaction_emoji
        .iter()
        .map(|(emoji, _)| emoji.clone())
        .collect();
    let recent = if app.reaction_target.is_some() {
        &frequent
    } else {
        app.picker_recent
            .as_ref()
            .unwrap_or(&app.settings.recent_emoji)
    };
    let rows = rows_for(&app.picker_search, recent, columns, recent_label);
    let emoji_count = rows
        .iter()
        .map(|row| match row {
            Row::Header(_) => 0,
            Row::Emoji { values, .. } => values.len(),
        })
        .sum();
    if let Some(key) = movement {
        app.emoji_selected = move_emoji_selection(app.emoji_selected, emoji_count, columns, key);
    } else if emoji_count == 0 {
        app.emoji_selected = 0;
    } else {
        app.emoji_selected = app.emoji_selected.min(emoji_count - 1);
    }
    let row_height = CELL;
    let mut picked = (submit && emoji_count > 0).then(|| {
        rows.iter()
            .filter_map(|row| match row {
                Row::Header(_) => None,
                Row::Emoji { values, .. } => Some(values.as_slice()),
            })
            .flatten()
            .nth(app.emoji_selected)
            .copied()
            .expect("emoji selection is in range")
            .to_owned()
    });
    // `show_rows` must use the same zero spacing as the grid.
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let scroll_id = ui.make_persistent_id(scroll_salt);
    let mut grid = egui::ScrollArea::vertical()
        .id_salt(scroll_salt)
        .auto_shrink([false, false]);
    let jump = resolve_jump(app.emoji_jump.take(), &rows);
    if let Some(label) = jump
        && let Some(row) = header_row(&rows, label)
    {
        grid = grid.vertical_scroll_offset(row as f32 * row_height);
    } else if newly_opened || query_changed {
        grid = grid.vertical_scroll_offset(0.0);
    } else if movement.is_some()
        && let Some(row) = rows.iter().position(|row| match row {
            Row::Header(_) => false,
            Row::Emoji { first, values } => {
                (*first..*first + values.len()).contains(&app.emoji_selected)
            }
        })
    {
        let current =
            egui::scroll_area::State::load(ui.ctx(), scroll_id).map_or(0.0, |state| state.offset.y);
        let visible = ui.available_height();
        let top = row as f32 * row_height;
        let bottom = top + row_height;
        let target = if top < current {
            top
        } else if bottom > current + visible {
            bottom - visible
        } else {
            current
        };
        grid = grid.vertical_scroll_offset(target.max(0.0));
    }
    let offset =
        egui::scroll_area::State::load(ui.ctx(), scroll_id).map_or(0.0, |state| state.offset.y);
    let visible_index = (offset / row_height).floor() as usize;
    let visible_label = rows
        .iter()
        .take(visible_index.saturating_add(1).min(rows.len()))
        .rev()
        .find_map(|row| match row {
            Row::Header(label) => Some(*label),
            Row::Emoji { .. } => None,
        });
    ui.ctx().data_mut(|data| {
        data.insert_temp(egui::Id::new(("emoji-visible", scroll_salt)), visible_label);
    });
    grid.show_rows(ui, row_height, rows.len(), |ui, range| {
        for row in &rows[range] {
            match row {
                Row::Header(label) => {
                    let (rect, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), row_height),
                        Sense::hover(),
                    );
                    ui.painter().text(
                        pos2(rect.left() + 4.0, rect.bottom() - 8.0),
                        Align2::LEFT_BOTTOM,
                        *label,
                        theme::semibold(theme::TEXT_CAPTION),
                        palette.secondary,
                    );
                }
                Row::Emoji { first, values } => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        for (offset, emoji) in values.iter().enumerate() {
                            let selected = *first + offset == app.emoji_selected;
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(cell, row_height), Sense::click());
                            if ui.is_rect_visible(rect) {
                                if selected {
                                    ui.painter().rect_filled(
                                        rect.shrink(2.0),
                                        6.0,
                                        palette.accent.gamma_multiply(0.22),
                                    );
                                    ui.painter().rect_stroke(
                                        rect.shrink(2.0),
                                        6.0,
                                        Stroke::new(1.0, palette.accent),
                                        egui::StrokeKind::Inside,
                                    );
                                } else if response.hovered() {
                                    ui.painter().rect_filled(
                                        rect.shrink(2.0),
                                        6.0,
                                        palette.surface_hover,
                                    );
                                }
                                let line = widgets::line(
                                    ui,
                                    emoji,
                                    theme::regular(theme::TEXT_DISPLAY),
                                    palette.text,
                                    cell,
                                    1,
                                );
                                line.paint(ui, rect.center() - line.size() / 2.0, palette.text);
                            }
                            if response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                app.emoji_selected = *first + offset;
                                picked = Some((*emoji).to_owned());
                            }
                        }
                    });
                }
            }
        }
    });
    picked
}

#[cfg(test)]
mod emoji_tests {
    use super::*;

    /// The pictures queued as a picker opens are what its first frame shows:
    /// the category tabs, then the recent emoji, then the first group.
    #[test]
    fn the_first_page_is_the_tabs_the_recent_emoji_then_the_first_group() {
        let recent = vec!["🎉".to_owned(), "not an emoji".to_owned()];
        let page = first_page(&recent);
        let tabs = CATEGORIES.len();
        let icons: Vec<&str> = CATEGORIES.iter().map(|(_, icon, _)| *icon).collect();
        assert_eq!(page[..tabs], icons[..]);
        assert_eq!(page[tabs], "🎉");
        assert_eq!(page[tabs + 1], "😀");
        assert_eq!(page.len(), tabs + FIRST_PAGE);
    }

    #[test]
    fn arrows_move_through_the_emoji_grid() {
        assert_eq!(move_emoji_selection(0, 25, 10, Key::ArrowRight), 1);
        assert_eq!(move_emoji_selection(1, 25, 10, Key::ArrowDown), 11);
        assert_eq!(move_emoji_selection(11, 25, 10, Key::ArrowLeft), 10);
        assert_eq!(move_emoji_selection(10, 25, 10, Key::ArrowUp), 0);
        assert_eq!(move_emoji_selection(20, 25, 10, Key::ArrowDown), 20);
        assert_eq!(move_emoji_selection(24, 25, 10, Key::ArrowRight), 24);
    }

    #[test]
    fn search_finds_emoji_by_name_and_shortcode() {
        let rows = rows_for("crab", &[], 8, "Recent");
        let found: Vec<&str> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Emoji { values, .. } => Some(values.as_slice()),
                Row::Header(_) => None,
            })
            .flatten()
            .copied()
            .collect();
        assert!(found.contains(&"🦀"), "{found:?}");
    }

    #[test]
    fn empty_query_lists_recent_then_groups() {
        let rows = rows_for("", &["👍".into()], 8, "Frequently Used");
        assert!(matches!(rows.first(), Some(Row::Header("Frequently Used"))));
        assert!(
            rows.iter()
                .any(|row| matches!(row, Row::Header("Smileys & Emotion")))
        );
        assert!(rows.iter().any(|row| matches!(row, Row::Header("Flags"))));
    }

    #[test]
    fn empty_recent_omits_the_recent_header() {
        for recent in [Vec::new(), vec!["not-an-emoji".into()]] {
            let rows = rows_for("", &recent, 8, "Frequently Used");
            assert!(
                !rows.iter().any(|row| matches!(
                    row,
                    Row::Header("Frequently Used") | Row::Header("Recent")
                )),
                "{recent:?}"
            );
            assert!(
                matches!(rows.first(), Some(Row::Header("Smileys & Emotion"))),
                "{recent:?}"
            );
        }
    }

    #[test]
    fn empty_recent_omits_the_frequently_used_tab() {
        let labels: Vec<&str> = category_entries(false, "Frequently Used")
            .map(|(_, _, label)| label)
            .collect();
        assert!(!labels.contains(&"Frequently Used"));
        assert_eq!(labels.first().copied(), Some("Smileys & Emotion"));
        let with_recent: Vec<&str> = category_entries(true, "Frequently Used")
            .map(|(_, _, label)| label)
            .collect();
        assert_eq!(with_recent.first().copied(), Some("Frequently Used"));
        assert_eq!(with_recent.len(), labels.len() + 1);
        // The composer names its recent section "Recent".
        let composer: Vec<&str> = category_entries(true, "Recent")
            .map(|(_, _, label)| label)
            .collect();
        assert_eq!(composer.first().copied(), Some("Recent"));
        assert_eq!(&composer[1..], &with_recent[1..]);
    }

    #[test]
    fn empty_recent_jump_falls_back_to_the_first_unicode_group() {
        let empty = rows_for("", &[], 8, "Frequently Used");
        assert_eq!(
            resolve_jump(Some("Frequently Used"), &empty),
            Some("Smileys & Emotion")
        );
        assert_eq!(
            resolve_jump(Some("Recent"), &rows_for("", &[], 8, "Recent")),
            Some("Smileys & Emotion")
        );
        assert_eq!(resolve_jump(Some("Flags"), &empty), Some("Flags"));
        assert_eq!(resolve_jump(None, &empty), None);
        let with_recent = rows_for("", &["👍".into()], 8, "Frequently Used");
        assert_eq!(
            resolve_jump(Some("Frequently Used"), &with_recent),
            Some("Frequently Used")
        );
    }

    /// Opened from a message scrolled above the window, it keeps its margin.
    #[test]
    fn place_picker_stays_clear_of_the_top_edge() {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0));
        let anchor = Rect::from_min_size(egui::pos2(100.0, -60.0), vec2(40.0, 24.0));
        let at = place_picker(screen, Some(anchor), 300.0, 200.0);
        assert_eq!(at.y, 8.0);
    }

    #[test]
    fn place_picker_keeps_the_framed_size_on_screen() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 450.0));
        let outer_width = WIDTH + f32::from(FRAME_MARGIN) * 2.0;
        let outer_height = HEIGHT + f32::from(FRAME_MARGIN) * 2.0;
        let anchor = Rect::from_min_size(pos2(460.0, 10.0), vec2(34.0, 34.0));
        let inner = place_picker(screen, Some(anchor), WIDTH, HEIGHT);
        let outer = place_picker(screen, Some(anchor), outer_width, outer_height);
        assert!(
            inner.x + outer_width > screen.right() - 8.0,
            "inner size would clip the framed picker on the right: {inner:?}"
        );
        assert!(
            outer.x + outer_width <= screen.right() - 8.0 + 0.01,
            "outer size stays on the right: {outer:?}"
        );
        assert!(
            outer.y + outer_height <= screen.bottom() - 8.0 + 0.01,
            "outer size stays on the bottom: {outer:?}"
        );
        assert!(outer.x >= screen.left() + 8.0 - 0.01);
        assert!(outer.y >= screen.top() + 8.0 - 0.01);
    }
}

// --- GIFs ---------------------------------------------------------------

fn gif_tab(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    // Ask for a key when none is set or GIPHY rejects it.
    let bad_key = app.gif_error.as_ref().is_some_and(|error| error.bad_key);
    if app.settings.effective_giphy_key().is_none() || bad_key {
        ui.add_space(crate::theme::SPACE_S);
        if let Some(error) = app.gif_error.as_ref().filter(|error| error.bad_key) {
            theme::paragraph(
                ui,
                &error.message,
                theme::regular(theme::TEXT_CONTROL),
                palette.danger,
            );
            ui.add_space(8.0);
        }
        theme::paragraph(
            ui,
            if bad_key {
                "This GIPHY API key was rejected. Create a free key at developers.giphy.com and paste it here. It is saved in your settings."
            } else {
                "GIF search needs a GIPHY API key. Create a free key at developers.giphy.com and paste it here. It is saved in your settings."
            },
            theme::regular(theme::TEXT_CONTROL),
            palette.text,
        );
        ui.add_space(8.0);
        if theme::link(
            ui,
            "developers.giphy.com",
            theme::medium(theme::TEXT_CONTROL),
            palette.link,
        )
        .clicked()
        {
            app.actions
                .push(Action::OpenUrl("https://developers.giphy.com/".to_owned()));
        }
        ui.add_space(8.0);
        let response = controls::Field::new(&mut app.settings.giphy_key)
            .hint("GIPHY API key")
            .width(f32::INFINITY)
            .show(ui, palette);
        if response.changed() {
            app.actions.push(Action::SettingsChanged);
        }
        if response.lost_focus() && !app.settings.giphy_key.trim().is_empty() {
            app.actions.push(Action::SearchGifs(String::new()));
        }
        return;
    }
    let mut query = app.picker_search.clone();
    let submit = ui.memory(|memory| memory.has_focus(egui::Id::new("gif-search")))
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    let search_hint = gettext(app.locale, "Search GIFs via GIPHY");
    search_box(ui, palette, "gif-search", &mut query, &search_hint);
    if query != app.picker_search {
        app.picker_search = query.clone();
    }
    if submit && query.trim() != app.gif_query.trim() {
        app.actions.push(Action::SearchGifs(query));
    }
    if app.gif_pending {
        ui.horizontal(|ui| {
            theme::spinner(ui, 16.0, palette.accent);
            theme::text(
                ui,
                gettext(app.locale, "Searching…"),
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
        });
    } else if let Some(error) = &app.gif_error {
        theme::paragraph(
            ui,
            &error.message,
            theme::regular(theme::TEXT_CONTROL),
            palette.danger,
        );
    }
    let results = app.gif_results.clone();
    let columns = 3;
    let gap = 6.0;
    let tile_width = (ui.available_width() - gap * (columns as f32 - 1.0)) / columns as f32;
    let mut picked = None;
    egui::ScrollArea::vertical()
        .id_salt("gif-grid")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for row in results.chunks(columns) {
                ui.horizontal(|ui| {
                    for gif in row {
                        let ratio =
                            (gif.height.max(1) as f32 / gif.width.max(1) as f32).clamp(0.5, 1.4);
                        let size = vec2(tile_width, (tile_width * ratio).min(150.0));
                        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                        if ui.is_rect_visible(rect) {
                            ui.painter()
                                .rect_filled(rect, theme::RADIUS_SMALL, palette.surface);
                            if let Some(still) = &gif.still {
                                widgets::fitted_image(ui, still, size)
                                    .fit_to_exact_size(size)
                                    .corner_radius(theme::RADIUS_SMALL)
                                    .paint_at(ui, rect);
                            }
                            if response.hovered() {
                                ui.painter().rect_stroke(
                                    rect,
                                    6.0,
                                    Stroke::new(2.0, palette.accent),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                        if response
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            picked = Some(gif.clone());
                        }
                    }
                });
            }
            if results.is_empty() && !app.gif_pending && app.gif_error.is_none() {
                ui.add_space(crate::theme::SPACE_XL);
                ui.vertical_centered(|ui| {
                    theme::text(
                        ui,
                        gettext(app.locale, "Search for a GIF or browse trending results."),
                        theme::regular(theme::TEXT_CONTROL),
                        palette.secondary,
                    );
                });
            }
        });
    if let Some(gif) = picked {
        app.actions.push(Action::SendGif(gif));
    }
}

// --- stickers -----------------------------------------------------------

/// Side of one tab in the sticker tab strip.
const SHELF_TAB: f32 = 34.0;

/// What a click or the right-click menu asked of a sticker tile.
#[derive(Default)]
struct StickerChoices {
    /// The "+" tile: make a sticker from a file.
    create: bool,
    send: Option<(PathBuf, Rect)>,
    save: Option<PathBuf>,
    forget: Option<PathBuf>,
    /// Taking a sticker out of Recent.
    unrecent: Option<PathBuf>,
    /// Filing a sticker into a local pack, or taking it out of one.
    pack: Option<(PathBuf, PathBuf, bool)>,
}

/// The tab strip: Recent, Favorites, and Received, then every pack and the
/// page for adding stickers.
fn shelf_entries(packs: &[StickerPack]) -> Vec<StickerShelf> {
    let mut shelves = vec![
        StickerShelf::Recent,
        StickerShelf::Favorites,
        StickerShelf::Received,
    ];
    shelves.extend(
        packs
            .iter()
            .map(|pack| StickerShelf::Pack(pack.dir.clone())),
    );
    shelves.push(StickerShelf::Add);
    shelves
}

/// Where a shelf's tab was drawn, so interaction tests and the tour can click it.
pub fn shelf_tab_id(shelf: &StickerShelf) -> egui::Id {
    egui::Id::new(("sticker-shelf-tab", shelf))
}

/// The row of tabs under the search field. Packs show their first sticker.
fn shelf_strip(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let current = app.sticker_shelf.clone();
    let locale = app.locale;
    let shelves = shelf_entries(&app.sticker_packs);
    let mut picked = None;
    egui::ScrollArea::horizontal()
        .id_salt("sticker-shelves")
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for shelf in shelves {
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(SHELF_TAB), Sense::click());
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(shelf_tab_id(&shelf), rect));
                    let pack = match &shelf {
                        StickerShelf::Pack(dir) => {
                            app.sticker_packs.iter().find(|pack| pack.dir == *dir)
                        }
                        _ => None,
                    };
                    let selected = shelf == current;
                    if ui.is_rect_visible(rect) {
                        if selected {
                            ui.painter().rect_filled(
                                rect.shrink(1.0),
                                6.0,
                                palette.accent.gamma_multiply(0.22),
                            );
                        } else if response.hovered() {
                            ui.painter().rect_filled(
                                rect.shrink(1.0),
                                theme::RADIUS_SMALL,
                                palette.surface_hover,
                            );
                        }
                        let icon = match &shelf {
                            StickerShelf::Recent => Some(Icon::Clock),
                            StickerShelf::Favorites => Some(Icon::Star),
                            StickerShelf::Received => Some(Icon::MessageCircle),
                            StickerShelf::Add => Some(Icon::Plus),
                            StickerShelf::Pack(_) => None,
                        };
                        let color = if selected {
                            palette.text
                        } else {
                            palette.secondary
                        };
                        match (icon, pack.and_then(|pack| pack.stickers.first())) {
                            (Some(icon), _) => theme::paint_icon(ui, icon, rect, 17.0, color),
                            (None, Some(cover)) => sticker_picture(ui, cover, rect.shrink(5.0)),
                            (None, None) => theme::paint_icon(ui, Icon::Sticker, rect, 17.0, color),
                        }
                        if selected {
                            ui.painter().hline(
                                rect.x_range().shrink(6.0),
                                rect.bottom() - 2.0,
                                Stroke::new(2.0, palette.accent),
                            );
                        }
                    }
                    let tip = match (&shelf, pack) {
                        (StickerShelf::Recent, _) => gettext(locale, "Recent"),
                        (StickerShelf::Favorites, _) => gettext(locale, "Favorites"),
                        (StickerShelf::Received, _) => gettext(locale, "Received"),
                        (StickerShelf::Add, _) => gettext(locale, "Add stickers"),
                        (StickerShelf::Pack(_), Some(pack)) => pack.name.clone().into(),
                        (StickerShelf::Pack(_), None) => "".into(),
                    };
                    if response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(tip.as_ref())
                        .clicked()
                    {
                        picked = Some(shelf);
                    }
                }
            });
        });
    if let Some(shelf) = picked {
        app.sticker_search.clear();
        app.actions.push(Action::SelectStickerShelf(shelf));
    }
}

/// A short centered note in place of an empty grid.
fn shelf_hint(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    ui.add_space(crate::theme::SPACE_XXL);
    ui.vertical_centered(|ui| {
        theme::paragraph(
            ui,
            text,
            theme::regular(theme::TEXT_CONTROL),
            palette.secondary,
        );
    });
}

fn sticker_tab(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let locale = app.locale;
    search_box(
        ui,
        palette,
        "sticker-search",
        &mut app.sticker_search,
        &gettext(locale, "Search by emoji, word, or pack"),
    );
    shelf_strip(app, ui, palette);
    ui.add_space(4.0);
    let query = app.sticker_search.trim().to_owned();
    let shelf = app.sticker_shelf.clone();
    if query.is_empty() && shelf == StickerShelf::Add {
        add_page(app, ui, palette);
        return;
    }
    let local: Vec<StickerPack> = app
        .sticker_packs
        .iter()
        .filter(|pack| pack.local)
        .cloned()
        .collect();
    let grid = GridContext {
        locale,
        animate: app.window_focused,
        local: &local,
        sounds: &app.sticker_sounds,
    };
    let mut choices = StickerChoices::default();
    let mut delete_pack = None;
    let mut share_pack = None;
    if !query.is_empty() {
        let found = crate::sticker_search::search(
            &crate::sticker_search::Library {
                recent: &app.stickers,
                favorites: &app.stickers_saved,
                packs: &app.sticker_packs,
                received: &app.stickers_received,
                emojis: &app.sticker_emojis,
                sounds: &app.sticker_sounds,
            },
            &query,
        );
        if found.is_empty() {
            shelf_hint(
                ui,
                palette,
                &gettext(locale, "No stickers match your search."),
            );
        } else {
            egui::ScrollArea::vertical()
                .id_salt("sticker-results")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    sticker_grid(ui, palette, &found, Shelf::Pack, &grid, &mut choices);
                });
        }
    } else {
        match &shelf {
            StickerShelf::Recent if app.stickers.is_empty() => {
                let text = if app.stickers_pending {
                    gettext(locale, "Loading your stickers…")
                } else {
                    gettext(locale, "Stickers you send appear here.")
                };
                sticker_grid(ui, palette, &[], Shelf::Recent, &grid, &mut choices);
                shelf_hint(ui, palette, &text);
            }
            StickerShelf::Favorites if app.stickers_saved.is_empty() => {
                sticker_grid(ui, palette, &[], Shelf::Favorites, &grid, &mut choices);
                shelf_hint(
                    ui,
                    palette,
                    &gettext(
                        locale,
                        "Right-click any sticker to add it to your favorites. They stay in sync with your phone.",
                    ),
                );
            }
            StickerShelf::Received if app.stickers_received.is_empty() => shelf_hint(
                ui,
                palette,
                &gettext(locale, "Stickers people send you appear here."),
            ),
            StickerShelf::Pack(_) => {
                let Some(pack) = app.selected_pack().cloned() else {
                    return;
                };
                ui.horizontal(|ui| {
                    theme::text(
                        ui,
                        &pack.name,
                        theme::semibold(theme::TEXT_CONTROL),
                        palette.text,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let remove = theme::icon_button(
                            ui,
                            Icon::Trash,
                            15.0,
                            palette.dim,
                            palette.danger,
                            &gettext(locale, "Remove this pack"),
                        );
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(remove_pack_id(), remove.rect));
                        if remove.clicked() {
                            delete_pack = Some((pack.name.clone(), pack.dir.clone()));
                        }
                        if !pack.stickers.is_empty()
                            && theme::icon_button(
                                ui,
                                Icon::Forward,
                                15.0,
                                palette.dim,
                                palette.text,
                                &gettext(locale, "Send this pack to the chat"),
                            )
                            .clicked()
                        {
                            share_pack = Some(pack.dir.clone());
                        }
                    });
                });
                if pack.stickers.is_empty() {
                    shelf_hint(
                        ui,
                        palette,
                        &gettext(
                            locale,
                            "Nothing here yet. Right-click any sticker to add it to this pack.",
                        ),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt(("sticker-pack", &pack.dir))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            sticker_grid(
                                ui,
                                palette,
                                &pack.stickers,
                                Shelf::Pack,
                                &grid,
                                &mut choices,
                            );
                        });
                }
            }
            StickerShelf::Recent | StickerShelf::Favorites | StickerShelf::Received => {
                let (stickers, kind) = match shelf {
                    StickerShelf::Recent => (&app.stickers, Shelf::Recent),
                    StickerShelf::Favorites => (&app.stickers_saved, Shelf::Favorites),
                    _ => (&app.stickers_received, Shelf::Pack),
                };
                egui::ScrollArea::vertical()
                    .id_salt(("sticker-shelf", &shelf))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        sticker_grid(ui, palette, stickers, kind, &grid, &mut choices);
                    });
            }
            StickerShelf::Add => {}
        }
    }
    if choices.create {
        app.actions.push(Action::PickStickerPicture);
    }
    if let Some((path, rect)) = choices.send {
        if app.picture_edit.is_none()
            && !crate::motion::reduced(ui.ctx())
            && let Some(chat) = app
                .bubbles
                .picker
                .as_deref()
                .or(app.open_chat.as_deref())
        {
            super::conversation::record_sticker_flight(ui.ctx(), chat, rect);
        }
        app.actions.push(Action::SendSticker(path));
    }
    if let Some(path) = choices.save {
        app.actions.push(Action::SaveSticker(path));
    }
    if let Some(path) = choices.forget {
        app.actions.push(Action::ForgetSticker(path));
    }
    if let Some(path) = choices.unrecent {
        app.actions.push(Action::RemoveRecentSticker(path));
    }
    if let Some((pack, sticker, member)) = choices.pack {
        app.actions.push(Action::SetStickerPack {
            pack,
            sticker,
            member,
        });
    }
    if let Some((name, dir)) = delete_pack {
        app.actions
            .push(Action::ShowDialog(Dialog::ConfirmRemoveStickerPack {
                name,
                dir,
            }));
    }
    if let Some(dir) = share_pack {
        app.actions.push(Action::ShareStickerPack(dir));
    }
}

/// The page behind the strip's plus: import packs, start a pack, or make a
/// sticker from a picture.
fn add_page(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let locale = app.locale;
    egui::ScrollArea::vertical()
        .id_salt("sticker-add")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(crate::theme::SPACE_XS);
            theme::text(
                ui,
                gettext(locale, "Import a pack"),
                theme::semibold(theme::TEXT_CONTROL),
                palette.text,
            );
            theme::paragraph(
                ui,
                gettext(
                    locale,
                    "Paste a signal.art link from signalstickers.org, or open a .wastickers file.",
                ),
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
            ui.add_space(crate::theme::SPACE_XS);
            import_row(app, ui, palette);
            ui.add_space(16.0);
            theme::text(
                ui,
                gettext(locale, "Make your own"),
                theme::semibold(theme::TEXT_CONTROL),
                palette.text,
            );
            theme::paragraph(
                ui,
                gettext(
                    locale,
                    "Start a pack, then right-click any sticker to add it. Or turn a picture into a sticker.",
                ),
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
            ui.add_space(crate::theme::SPACE_XS);
            new_pack_row(app, ui, palette);
            ui.add_space(8.0);
            if theme::soft_button(
                ui,
                palette,
                Some(Icon::Image),
                &gettext(locale, "Make a sticker from a picture…"),
                false,
            )
            .clicked()
            {
                app.actions.push(Action::PickStickerPicture);
            }
        });
}

/// Names and creates a local pack.
fn new_pack_row(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let locale = app.locale;
    let mut create = false;
    ui.horizontal(|ui| {
        let label = gettext(locale, "Create pack");
        let button = theme::soft_button_width(ui, &label, true);
        let new_pack = gettext(locale, "New pack…");
        let field = controls::Field::new(&mut app.sticker_pack_name)
            .id(egui::Id::new("sticker-pack-name"))
            .hint(&new_pack)
            .width(ui.available_width() - button - ui.spacing().item_spacing.x)
            .show(ui, palette);
        if field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            create = true;
        }
        if theme::soft_button(ui, palette, Some(Icon::Plus), &label, false).clicked() {
            create = true;
        }
    });
    let name = app.sticker_pack_name.trim().to_owned();
    if create && !name.is_empty() {
        app.actions.push(Action::CreateStickerPack(name));
        app.sticker_pack_name.clear();
    }
}

/// Imports packs from pasted signal.art links or .wastickers files.
fn import_row(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let locale = app.locale;
    let find = gettext(locale, "Find packs");
    let open = gettext(locale, "Open file");
    ui.horizontal(|ui| {
        let spacing = ui.spacing().item_spacing.x;
        let buttons = theme::soft_button_width(ui, &find, true)
            + theme::soft_button_width(ui, &open, true)
            + spacing * 2.0;
        let paste = gettext(locale, "Paste a signal.art link");
        let field = controls::Field::new(&mut app.sticker_link)
            .id(egui::Id::new("sticker-link"))
            .hint(&paste)
            .width(ui.available_width() - buttons - ui.spacing().item_spacing.x)
            .show(ui, palette);
        let pasted = field.changed()
            && crate::backend::sticker_import::looks_like_signal_url(app.sticker_link.trim());
        let submitted = field.lost_focus()
            && ui.input(|input| input.key_pressed(Key::Enter))
            && !app.sticker_link.trim().is_empty();
        if pasted || submitted {
            app.actions
                .push(Action::ImportStickerUrl(app.sticker_link.trim().to_owned()));
        }
        // Open the gallery where users can copy signal.art pack links.
        if theme::soft_button(ui, palette, Some(Icon::ExternalLink), &find, false)
            .on_hover_text(gettext(locale, "Browse signalstickers.org").as_ref())
            .clicked()
        {
            app.actions
                .push(Action::OpenUrl("https://signalstickers.org/".to_owned()));
        }
        if theme::soft_button(ui, palette, Some(Icon::FileText), &open, false).clicked() {
            app.actions.push(Action::PickStickerArchive);
        }
    });
    if app.sticker_import_pending {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            theme::spinner(ui, 14.0, palette.accent);
            theme::text(
                ui,
                gettext(locale, "Importing the pack…"),
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
        });
    }
}

/// Which list a sticker grid shows, which decides its right-click menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shelf {
    Recent,
    Favorites,
    Pack,
}

/// Where the pack header's remove button was drawn, for interaction tests.
fn remove_pack_id() -> egui::Id {
    egui::Id::new("remove-pack-button")
}

/// Where the first tile of the last grid was drawn, so interaction tests and
/// the demo tour can click it.
pub fn first_tile_id() -> egui::Id {
    egui::Id::new("first-sticker-tile")
}

/// Where the "+" tile that makes a sticker was drawn.
pub fn create_tile_id() -> egui::Id {
    egui::Id::new("create-sticker-tile")
}

/// What every sticker grid in the tab shares.
struct GridContext<'a> {
    locale: crate::i18n::Locale,
    /// Play animated stickers on hover.
    animate: bool,
    /// Local packs a sticker can be filed into.
    local: &'a [StickerPack],
    /// Stickers that play a sound, their track downloaded or not.
    sounds: &'a std::collections::HashSet<PathBuf>,
}

/// Sticker tiles. Click sends; right-click saves, removes, or files the tile
/// into one of the local packs.
fn sticker_grid(
    ui: &mut egui::Ui,
    palette: &Palette,
    stickers: &[PathBuf],
    shelf: Shelf,
    grid: &GridContext<'_>,
    choices: &mut StickerChoices,
) {
    let animate = grid.animate;
    let remove_label = gettext(grid.locale, "Remove from favorites");
    let save_label = gettext(grid.locale, "Add to favorites");
    let unrecent_label = gettext(grid.locale, "Remove from recents");
    let sound_label = gettext(grid.locale, "Sound sticker");
    let columns = 5;
    let gap = 6.0;
    let cell = (ui.available_width() - gap * (columns as f32 - 1.0)) / columns as f32;
    ui.spacing_mut().item_spacing = vec2(gap, gap);
    let mut labels = vec![
        remove_label.as_ref(),
        save_label.as_ref(),
        unrecent_label.as_ref(),
    ];
    labels.extend(grid.local.iter().map(|pack| pack.name.as_str()));
    let menu_width = widgets::menu_width(ui, &labels, true);
    // Recent and Favorites open on a "+" tile that makes a sticker, so it is
    // always one click away.
    let create = matches!(shelf, Shelf::Recent | Shelf::Favorites);
    let cells: Vec<Option<&PathBuf>> = create
        .then_some(None)
        .into_iter()
        .chain(stickers.iter().map(Some))
        .collect();
    for (index, row) in cells.chunks(columns).enumerate() {
        // A row more than one row away from the scroll's clip is only given
        // its space: no tile, texture or decode until it is about to show.
        let near = ui
            .clip_rect()
            .expand2(vec2(0.0, cell + gap))
            .intersects(Rect::from_min_size(ui.cursor().min, vec2(1.0, cell)));
        if !near && index > 0 {
            ui.allocate_space(vec2(ui.available_width(), cell));
            continue;
        }
        ui.horizontal(|ui| {
            for cell_path in row {
                let Some(path) = *cell_path else {
                    if create_tile(ui, palette, grid.locale, cell) {
                        choices.create = true;
                    }
                    continue;
                };
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
                if Some(path) == stickers.first() {
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(first_tile_id(), rect));
                }
                let sound = grid.sounds.contains(path);
                paint_tile(ui, palette, path, rect, response.hovered(), animate, sound);
                let response = if sound || has_sound(ui.ctx(), path) {
                    sound_badge_hint(ui, &response, rect, &sound_label)
                } else {
                    response
                };
                if ui.is_rect_visible(rect) {
                    let shown = rect.shrink(4.0).size();
                    ui.ctx().data_mut(|data| {
                        data.get_temp_mut_or_default::<PickerLoaded>(loaded_id())
                            .0
                            .insert((path.clone(), [shown.x as u32, shown.y as u32]));
                    });
                }
                egui::Popup::context_menu(&response)
                    .width(menu_width)
                    .frame(widgets::menu_frame(palette))
                    .show_frosted(ui.ctx(), |ui| {
                        // Lottie is receive-only; picker send/favorite/pack
                        // actions currently assume raw WebP bytes.
                        if path.extension().is_some_and(|extension| extension == "was") {
                            return;
                        }
                        if shelf == Shelf::Favorites {
                            if widgets::menu_item(ui, palette, Some(Icon::StarOff), &remove_label) {
                                choices.forget = Some(path.clone());
                            }
                        } else if widgets::menu_item(ui, palette, Some(Icon::Star), &save_label) {
                            choices.save = Some(path.clone());
                        }
                        if shelf == Shelf::Recent
                            && widgets::menu_item(ui, palette, Some(Icon::X), &unrecent_label)
                        {
                            choices.unrecent = Some(path.clone());
                        }
                        if !grid.local.is_empty() {
                            widgets::menu_separator(ui, palette);
                            let hash = content_hash(ui.ctx(), path);
                            for pack in grid.local {
                                // A checked entry is a member: picking it again
                                // takes the sticker back out.
                                let member =
                                    hash.as_deref().is_some_and(|hash| pack_holds(pack, hash));
                                if widgets::menu_check(ui, palette, member, &pack.name) {
                                    choices.pack = Some((pack.dir.clone(), path.clone(), !member));
                                }
                            }
                        }
                    });
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                    && path.extension().is_none_or(|extension| extension != "was")
                {
                    choices.send = Some((path.clone(), rect));
                }
            }
        });
    }
}

/// The "+" tile that makes a sticker from a picture, animation or video. It
/// grows into place, and eases its fill and icon on hover and press, at the
/// theme's quick pace. True when clicked.
fn create_tile(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    side: f32,
) -> bool {
    let label = gettext(locale, "Create sticker");
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    ui.ctx()
        .data_mut(|data| data.insert_temp(create_tile_id(), rect));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label.as_ref())
    });
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label.as_ref());
    if !ui.is_rect_visible(rect) {
        return response.clicked();
    }
    let ctx = ui.ctx().clone();
    let id = create_tile_id();
    let shown = theme::appear(&ctx, id.with("shown"), theme::MOTION_PANEL);
    let hover = theme::animate(
        &ctx,
        id.with("hover"),
        response.hovered(),
        theme::MOTION_QUICK,
    );
    let press = theme::animate(
        &ctx,
        id.with("press"),
        response.is_pointer_button_down_on(),
        theme::MOTION_QUICK,
    );
    let tile = Rect::from_center_size(
        rect.center(),
        rect.shrink(4.0).size() * (0.92 + 0.08 * shown) * (1.0 - 0.04 * press),
    );
    let fill = palette
        .surface
        .lerp_to_gamma(palette.surface_hover, hover)
        .gamma_multiply(shown);
    let painter = ui.painter();
    painter.rect_filled(tile, theme::RADIUS, fill);
    painter.rect_stroke(
        tile,
        theme::RADIUS,
        Stroke::new(1.0, palette.outline.gamma_multiply(shown)),
        egui::StrokeKind::Inside,
    );
    let ink = palette
        .secondary
        .lerp_to_gamma(palette.accent, hover)
        .gamma_multiply(shown);
    theme::paint_icon(ui, Icon::Plus, tile, 22.0 + 2.0 * hover, ink);
    response.clicked()
}

/// Whether a sticker has a sound beside it, re-checked only when the
/// sticker's file changes.
fn has_sound(ctx: &egui::Context, path: &Path) -> bool {
    let id = egui::Id::new("sticker-sounds");
    let stamp = FileStamp::of(path);
    let known = ctx.data(|data| {
        data.get_temp::<SoundMemo>(id).and_then(|memo| {
            memo.0
                .get(path)
                .filter(|(seen, _)| *seen == stamp)
                .map(|(_, sound)| *sound)
        })
    });
    if let Some(sound) = known {
        return sound;
    }
    let sound = crate::backend::sticker_store::sound_for(path).is_some();
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<SoundMemo>(id)
            .0
            .insert(path.to_path_buf(), (stamp, sound))
    });
    sound
}

/// Whether each sticker file has a sound, with the file version it was read
/// from.
#[derive(Clone, Default)]
struct SoundMemo(HashMap<PathBuf, (FileStamp, bool)>);

/// A small speaker in a sound sticker's corner, so it reads apart from a
/// silent one. It fades in with the tile.
fn paint_sound_badge(ui: &egui::Ui, path: &Path, shown: Rect) {
    let ctx = ui.ctx();
    let id = egui::Id::new(("sticker-sound-badge", path));
    let appear = theme::appear(ctx, id, theme::MOTION_PANEL);
    let radius = 9.0 * (0.8 + 0.2 * appear);
    let center = pos2(shown.right() - 8.0, shown.bottom() - 8.0);
    let painter = ui.painter();
    painter.circle(
        center,
        radius,
        egui::Color32::from_black_alpha(150).gamma_multiply(appear),
        Stroke::new(
            1.0,
            egui::Color32::from_white_alpha(60).gamma_multiply(appear),
        ),
    );
    theme::paint_icon(
        ui,
        Icon::Volume2,
        Rect::from_center_size(center, Vec2::splat(radius * 2.0)),
        11.0,
        egui::Color32::WHITE.gamma_multiply(appear),
    );
}

/// Draws one sticker tile. Only visible animated stickers decode, and they
/// keep a still first frame until the focused pointer hovers the tile.
fn paint_tile(
    ui: &mut egui::Ui,
    palette: &Palette,
    path: &Path,
    rect: Rect,
    hovered: bool,
    animate: bool,
    sound: bool,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    if hovered {
        ui.painter()
            .rect_filled(rect, theme::RADIUS, palette.surface_hover);
    }
    let shown = rect.shrink(4.0);
    let animated = moves(ui.ctx(), path);
    let played = animated
        && match crate::animation::frame(ui, path, rect, animate && hovered) {
            crate::animation::Frame::Ready(texture) => {
                let size = texture.size_vec2();
                let scale = (shown.width() / size.x).min(shown.height() / size.y);
                let fitted = Rect::from_center_size(shown.center(), size * scale);
                ui.painter().image(
                    texture.id(),
                    fitted,
                    Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                true
            }
            _ => false,
        };
    if !played {
        if animated {
            ui.painter()
                .rect_filled(shown, theme::RADIUS_SMALL, palette.surface);
            theme::paint_icon(ui, Icon::Sticker, shown, 24.0, palette.secondary);
        } else {
            sticker_picture(ui, path, shown);
        }
    }
    // A received sound sticker's track downloads only when it is used, so
    // the listing's word counts as much as a sound on disk.
    if sound || has_sound(ui.ctx(), path) {
        paint_sound_badge(ui, path, shown);
    }
}

/// Where a tile's sound badge sits, as [`paint_sound_badge`] draws it.
fn sound_badge_rect(tile: Rect) -> Rect {
    let shown = tile.shrink(4.0);
    Rect::from_center_size(
        pos2(shown.right() - 8.0, shown.bottom() - 8.0),
        Vec2::splat(18.0),
    )
}

/// Names a sound sticker for screen readers, and explains its badge when
/// the pointer rests on it.
fn sound_badge_hint(
    ui: &egui::Ui,
    response: &egui::Response,
    tile: Rect,
    label: &str,
) -> egui::Response {
    let label = label.to_owned();
    response.widget_info({
        let label = label.clone();
        move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label)
    });
    let on_badge = response
        .hover_pos()
        .is_some_and(|pointer| sound_badge_rect(tile).expand(2.0).contains(pointer));
    if on_badge && ui.is_enabled() {
        response.clone().on_hover_text(label)
    } else {
        response.clone()
    }
}

/// Sticker tiles to look at, as in a shared pack before adding it.
pub fn sticker_preview_grid(
    ui: &mut egui::Ui,
    palette: &Palette,
    stickers: &[PathBuf],
    animate: bool,
) {
    let columns = 5;
    let gap = 6.0;
    let cell = (ui.available_width() - gap * (columns as f32 - 1.0)) / columns as f32;
    ui.spacing_mut().item_spacing = vec2(gap, gap);
    for row in stickers.chunks(columns) {
        ui.horizontal(|ui| {
            for path in row {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(cell), Sense::hover());
                paint_tile(ui, palette, path, rect, response.hovered(), animate, false);
            }
        });
    }
}

/// A file's size and modification time, used to notice when a sticker changed
/// on disk so its memoized motion probe can be re-run.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FileStamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl FileStamp {
    fn of(path: &Path) -> Self {
        match std::fs::metadata(path) {
            Ok(metadata) => FileStamp {
                len: metadata.len(),
                modified: metadata.modified().ok(),
            },
            Err(_) => FileStamp {
                len: 0,
                modified: None,
            },
        }
    }
}

/// A memoized motion probe: the animated flag plus the file stamp it was read
/// from.
#[derive(Clone, Debug, PartialEq)]
struct MotionEntry {
    animated: bool,
    stamp: FileStamp,
}

/// Caches one motion probe per sticker path, re-probing only when the file
/// changes on disk. Without this the picker opened and read every visible
/// sticker every frame, which made tiles flicker between empty and decoded
/// and, when a read failed, left tiles permanently blank.
#[derive(Clone, Default)]
struct MotionMemo(HashMap<PathBuf, MotionEntry>);

impl MotionMemo {
    /// Returns whether `path` moves, calling `probe` only when the cached
    /// result is missing or the file changed since it was last probed.
    ///
    /// A failed probe is not memoized: on Windows a sharing violation or a
    /// transient read error would otherwise be remembered as "still" and an
    /// animated sticker would stay misclassified until the file next changed.
    fn moves(&mut self, path: &Path, probe: impl FnOnce(&Path) -> Option<bool>) -> bool {
        let stamp = FileStamp::of(path);
        if let Some(entry) = self.0.get(path)
            && entry.stamp == stamp
        {
            return entry.animated;
        }
        let Some(animated) = probe(path) else {
            // Report "still" for this frame without caching the failure, so the
            // next frame retries instead of trusting a transient error.
            return false;
        };
        self.0
            .insert(path.to_path_buf(), MotionEntry { animated, stamp });
        animated
    }
}

/// Content hashes of sticker files, re-read only when a file changes.
#[derive(Clone, Default)]
struct HashMemo(HashMap<PathBuf, (FileStamp, String)>);

/// A sticker's content hash, which names it inside local packs. Read once per
/// file version, and only while a sticker menu is open.
fn content_hash(ctx: &egui::Context, path: &Path) -> Option<String> {
    let id = egui::Id::new("sticker-content-hashes");
    let stamp = FileStamp::of(path);
    let known = ctx.data(|data| {
        data.get_temp::<HashMemo>(id).and_then(|memo| {
            memo.0
                .get(path)
                .filter(|(seen, _)| *seen == stamp)
                .map(|(_, hash)| hash.clone())
        })
    });
    if known.is_some() {
        return known;
    }
    let hash = crate::backend::sticker_store::content_hash(&std::fs::read(path).ok()?);
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<HashMemo>(id)
            .0
            .insert(path.to_path_buf(), (stamp, hash.clone()))
    });
    Some(hash)
}

/// Whether a local pack holds the sticker with this content hash.
fn pack_holds(pack: &StickerPack, hash: &str) -> bool {
    pack.stickers
        .iter()
        .any(|path| path.file_stem().is_some_and(|stem| stem == hash))
}

/// Returns whether a sticker moves, probing each path once and re-probing
/// only when the file changes on disk.
pub(crate) fn moves(ctx: &egui::Context, path: &Path) -> bool {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<MotionMemo>(egui::Id::new("animated-sticker-paths"))
            .moves(path, probe_motion)
    })
}

/// Checks a WebP header for animation without decoding the file.
///
/// Returns `None` when the header cannot be read, so the caller can tell a read
/// failure from a still image and retry instead of memoizing the failure.
fn probe_motion(path: &Path) -> Option<bool> {
    if path.extension().is_some_and(|extension| extension == "was") {
        return Some(true);
    }
    let mut head = [0u8; 64];
    let mut file = std::fs::File::open(path).ok()?;
    let read = std::io::Read::read(&mut file, &mut head).ok()?;
    Some(crate::animation::webp_moves(&head[..read]))
}

fn sticker_picture(ui: &egui::Ui, path: &Path, rect: Rect) {
    widgets::fitted_sticker(ui, path, rect.size())
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
}

#[cfg(test)]
mod motion_tests {
    use super::*;

    #[test]
    fn sticker_motion_is_probed_once_until_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("zapfast-motion-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("creates temporary directory");
        let path = dir.join("animated.webp");
        std::fs::write(&path, b"RIFF0000WEBPANIM").expect("writes animated header");
        let mut memo = MotionMemo::default();
        let reads = std::cell::Cell::new(0usize);
        let probe = |path: &Path| {
            reads.set(reads.get() + 1);
            probe_motion(path)
        };
        assert!(memo.moves(&path, probe), "animated header is detected");
        assert!(memo.moves(&path, probe), "the memo answers the next probe");
        assert_eq!(
            reads.get(),
            1,
            "an unchanged file must not be re-read per frame"
        );
        // A different-sized still header changes the file stamp, so the memo
        // re-probes instead of trusting a stale result.
        std::fs::write(&path, b"RIFF0000WEBPVP8X still").expect("writes a still header");
        assert!(!memo.moves(&path, probe), "a changed file is re-probed");
        assert_eq!(reads.get(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sticker_motion_is_served_from_the_picker_context() {
        let dir = std::env::temp_dir().join(format!("zapfast-motion-ctx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("creates temporary directory");
        let path = dir.join("animated.webp");
        std::fs::write(&path, b"RIFF0000WEBPANIM").expect("writes animated header");
        let ctx = egui::Context::default();
        assert!(moves(&ctx, &path));
        assert!(moves(&ctx, &path), "the picker memo survives frames");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_probe_is_retried_instead_of_memoized() {
        let dir = std::env::temp_dir().join(format!("zapfast-motion-retry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("creates temporary directory");
        let path = dir.join("animated.webp");
        std::fs::write(&path, b"RIFF0000WEBPANIM").expect("writes animated header");
        let mut memo = MotionMemo::default();
        let reads = std::cell::Cell::new(0usize);
        // The first probe fails the way a sharing violation or a transient read
        // error does; the header is readable afterwards.
        let probe = |path: &Path| {
            reads.set(reads.get() + 1);
            if reads.get() == 1 {
                None
            } else {
                probe_motion(path)
            }
        };
        assert!(
            !memo.moves(&path, probe),
            "a failed probe reports the sticker as still for this frame"
        );
        assert!(
            memo.moves(&path, probe),
            "the failure is not memoized: the next frame re-probes and sees the animation"
        );
        assert_eq!(reads.get(), 2);
        assert!(memo.moves(&path, probe), "the successful probe is memoized");
        assert_eq!(reads.get(), 2, "a memoized success is not re-read");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod pack_tests {
    use super::*;

    fn pack(name: &str, local: bool) -> StickerPack {
        StickerPack {
            name: name.into(),
            dir: PathBuf::from(format!("/packs/{name}")),
            stickers: Vec::new(),
            local,
        }
    }

    #[test]
    fn the_strip_holds_recent_favorites_received_every_pack_then_add() {
        let packs = vec![pack("Bom dia", true), pack("Frogs", false)];
        assert_eq!(
            shelf_entries(&packs),
            vec![
                StickerShelf::Recent,
                StickerShelf::Favorites,
                StickerShelf::Received,
                StickerShelf::Pack(PathBuf::from("/packs/Bom dia")),
                StickerShelf::Pack(PathBuf::from("/packs/Frogs")),
                StickerShelf::Add,
            ]
        );
    }

    #[test]
    fn a_local_pack_holds_a_sticker_by_its_content_hash() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("from-a-chat.webp");
        std::fs::write(&path, b"sun").expect("writes");
        let ctx = egui::Context::default();
        let hash = content_hash(&ctx, &path).expect("hashes");
        assert_eq!(hash, crate::backend::sticker_store::content_hash(b"sun"));
        let mut holder = pack("Bom dia", true);
        assert!(!pack_holds(&holder, &hash));
        holder
            .stickers
            .push(holder.dir.join(format!("{hash}.webp")));
        assert!(pack_holds(&holder, &hash));
        // A changed file is hashed again.
        std::fs::write(&path, b"moon!").expect("writes");
        assert_ne!(content_hash(&ctx, &path).expect("hashes"), hash);
    }

    fn click(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    /// Draws one frame of the sticker tab.
    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let palette = app.palette;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 420.0));
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| sticker_tab(app, ui, &palette),
        );
        output.textures_delta.clear();
    }

    #[test]
    fn a_tab_opens_its_pack_and_the_pack_can_be_removed() {
        let directory = tempfile::tempdir().expect("creates a temporary directory");
        let (mut app, _events) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        app.sticker_packs = vec![pack("Bom dia", true), pack("Futebol", true)];
        let ctx = egui::Context::default();
        app.attach(&ctx);
        frame(&mut app, &ctx, Vec::new());
        let futebol = StickerShelf::Pack(PathBuf::from("/packs/Futebol"));
        let tab = ctx
            .data(|data| data.get_temp::<egui::Rect>(shelf_tab_id(&futebol)))
            .expect("the strip draws a tab per pack");
        frame(&mut app, &ctx, click(tab.center()));
        assert!(
            app.actions
                .contains(&Action::SelectStickerShelf(futebol.clone())),
            "clicking the tab opens the pack"
        );
        app.actions.clear();
        app.sticker_shelf = futebol;
        frame(&mut app, &ctx, Vec::new());
        // The pack's header offers its removal.
        let trash = ctx
            .data(|data| data.get_temp::<egui::Rect>(remove_pack_id()))
            .expect("the header draws a remove button");
        frame(&mut app, &ctx, click(trash.center()));
        assert!(
            app.actions
                .contains(&Action::ShowDialog(Dialog::ConfirmRemoveStickerPack {
                    name: "Futebol".to_owned(),
                    dir: PathBuf::from("/packs/Futebol"),
                })),
            "the trash button asks before removing the pack"
        );
    }

    #[test]
    fn typing_in_search_lists_matching_stickers_instead_of_the_shelf() {
        let directory = tempfile::tempdir().expect("creates a temporary directory");
        let (mut app, _events) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let sticker = directory.path().join("duck.webp");
        std::fs::write(&sticker, b"RIFF0000WEBP").expect("writes");
        app.stickers_saved = vec![sticker.clone()];
        app.sticker_emojis = [(sticker.clone(), vec!["🦆".to_owned()])].into();
        app.sticker_search = "duck".into();
        let ctx = egui::Context::default();
        app.attach(&ctx);
        frame(&mut app, &ctx, Vec::new());
        let tile = ctx
            .data(|data| data.get_temp::<egui::Rect>(first_tile_id()))
            .expect("a result is drawn");
        frame(&mut app, &ctx, click(tile.center()));
        assert!(app.actions.contains(&Action::SendSticker(sticker)));
    }

    #[test]
    fn a_sound_sticker_not_yet_downloaded_is_found_by_sound_and_sent() {
        let directory = tempfile::tempdir().expect("creates a temporary directory");
        let (mut app, _events) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let quiet = directory.path().join("quiet.webp");
        let loud = directory.path().join("loud.webp");
        for sticker in [&quiet, &loud] {
            std::fs::write(sticker, b"RIFF0000WEBP").expect("writes");
        }
        app.stickers_received = vec![quiet, loud.clone()];
        // The listing says it has a sound, though none is on disk yet.
        app.sticker_sounds = [loud.clone()].into();
        app.sticker_search = "sound".into();
        let ctx = egui::Context::default();
        app.attach(&ctx);
        frame(&mut app, &ctx, Vec::new());
        let tile = ctx
            .data(|data| data.get_temp::<egui::Rect>(first_tile_id()))
            .expect("a result is drawn");
        frame(&mut app, &ctx, click(tile.center()));
        assert!(app.actions.contains(&Action::SendSticker(loud)));
    }
}
