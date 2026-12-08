//! The account switcher: our own avatar opens a menu of the numbers linked
//! here and a way to add another. Beside the chat list the avatar is the tab
//! bar's Profile tab ([`tab_button`]), and the menu rises from the bar as a
//! drawer as wide as it; at the foot of the rail, with the list hidden, and
//! in the linking screen's corner it drops from the avatar ([`avatar_button`]).
//! The settings keep their own button beside it.

use egui::{Align2, CornerRadius, Rect, Sense, Vec2, pos2, vec2};

use super::widgets::FrostedPopup;
use crate::app::App;
use crate::i18n::gettext;
use crate::model::{AccountId, Action, Dialog};
use crate::theme::{self, Icon};

use super::widgets;

/// Width of the switcher menu.
const MENU_WIDTH: f32 = 280.0;
/// Height of one account row in it.
const ROW: f32 = 48.0;
/// Avatar size in an account row.
const ROW_AVATAR: f32 = 32.0;
/// Our avatar in the tab bar.
const TAB_AVATAR: f32 = 28.0;
/// The space between the tab bar and the drawer that rises from it.
const DRAWER_GAP: f32 = 8.0;

/// Stable id of the switcher button, for tests and the demo.
pub fn button_id() -> egui::Id {
    egui::Id::new("account-switcher")
}

/// Stable id of the drawer the tab bar's avatar opens, for tests and the demo.
pub fn drawer_id() -> egui::Id {
    egui::Id::new("account-drawer")
}

/// Whether the drawer over the tab bar is open: the bar lights our avatar's
/// tab while it is.
pub fn drawer_open(ctx: &egui::Context) -> bool {
    egui::Popup::is_id_open(ctx, drawer_id())
}

/// Our avatar as the tab bar's Profile tab, centred in `cell`, whose whole
/// area is its target, registered under `id`. A click opens the switcher as
/// a drawer rising above `bar`, as wide as it; so does
/// [`App::account_menu`]. A dot on the avatar says another account has
/// unread chats. The bar draws the tab's plate and focus ring itself.
pub fn tab_button(
    app: &mut App,
    ui: &mut egui::Ui,
    id: egui::Id,
    cell: Rect,
    bar: Rect,
) -> egui::Response {
    let palette = app.palette;
    let me = app.me.clone().unwrap_or_default();
    let name = app.me_name.clone().unwrap_or_else(|| "You".to_owned());
    let picture = app.avatar(&me);
    let elsewhere = app.unread_chat_count_elsewhere();
    let open = drawer_open(ui.ctx());
    let response = ui.interact(cell, id, Sense::click());
    theme::reveal_focus(&response);
    let mut label = gettext(app.locale, "Switch account").into_owned();
    if elsewhere > 0 {
        label.push_str(", ");
        label.push_str(
            &gettext(app.locale, "{count} unread chats").replace("{count}", &elsewhere.to_string()),
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            open,
            label.as_str(),
        )
    });
    if ui.is_rect_visible(cell) {
        // Always the same size: a picture that shrank as it was pressed
        // would be fetched at every size it passed through.
        let avatar = Rect::from_center_size(cell.center(), Vec2::splat(TAB_AVATAR));
        // Grown under the pointer and shrunk while pressed by scaling what is
        // painted, picture and dot together, about the cell's centre.
        let scale = super::tabbar::avatar_scale(ui.ctx(), &response);
        let layer = ui.layer_id();
        let first = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
        widgets::paint_avatar(ui, &palette, avatar, &name, &me, picture.as_deref());
        if elsewhere > 0 {
            // Ringed in the bar's colour so it reads on any picture.
            let at = avatar.right_top() + vec2(-2.0, 2.0);
            ui.painter().circle_filled(at, 6.0, palette.overlay);
            ui.painter().circle_filled(at, 4.5, palette.accent_fill);
        }
        if (scale - 1.0).abs() > 1e-4 {
            let about = cell.center().to_vec2();
            let transform = egui::emath::TSTransform::new(about * (1.0 - scale), scale);
            ui.ctx().graphics_mut(|g| {
                let list = g.entry(layer);
                let end = list.next_idx();
                list.transform_range(first, end, transform);
            });
        }
    }
    let response = response
        .on_hover_text(tooltip(app, &name))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let drawer = egui::Popup::menu(&response)
        .id(drawer_id())
        .anchor(bar)
        .align(egui::RectAlign::TOP)
        .gap(DRAWER_GAP)
        .width(bar.width());
    switcher(app, &response, drawer);
    response
}

/// Our avatar as the switcher's button. A dot on it says another account has
/// unread chats.
pub fn avatar_button(app: &mut App, ui: &mut egui::Ui, size: f32) -> egui::Response {
    let palette = app.palette;
    let me = app.me.clone().unwrap_or_default();
    let name = app.me_name.clone().unwrap_or_else(|| "You".to_owned());
    let picture = app.avatar(&me);
    let label = gettext(app.locale, "Switch account");
    let response = ui
        .push_id(button_id(), |ui| {
            widgets::clickable_avatar(ui, &palette, &name, &me, size, picture.as_deref(), &label)
        })
        .inner;
    let elsewhere = app.unread_chat_count_elsewhere();
    if elsewhere > 0 {
        // Ringed in the panel colour so it reads on any picture.
        let at = response.rect.right_top() + vec2(-3.0, 3.0);
        ui.painter().circle_filled(at, 6.0, palette.panel);
        ui.painter().circle_filled(at, 4.5, palette.accent_fill);
    }
    let response = response
        .on_hover_text(tooltip(app, &name))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let menu = egui::Popup::menu(&response)
        .id(response.id.with("popup"))
        .width(MENU_WIDTH);
    switcher(app, &response, menu);
    response
}

/// What hovering our avatar says: the account on screen when there are
/// several, else our name and about.
fn tooltip(app: &App, name: &str) -> String {
    match (&app.me_about, app.has_several_accounts()) {
        (_, true) => app.account().display_label(app.locale),
        (Some(about), false) => format!("{name}\n{about}"),
        (None, false) => name.to_owned(),
    }
}

/// What the switcher lists for one account.
struct Entry {
    id: AccountId,
    name: String,
    detail: String,
    me: String,
    picture: Option<std::path::PathBuf>,
    unread: u32,
    current: bool,
}

fn entries(app: &mut App) -> Vec<Entry> {
    let locale = app.locale;
    let active = app.active;
    (0..app.accounts.len())
        .map(|index| {
            let account = &mut app.accounts[index];
            let me = account.me.clone().unwrap_or_default();
            let picture = (!me.is_empty()).then(|| account.avatar(&me)).flatten();
            let name = account.display_label(locale);
            let detail = if account.is_linked() {
                account
                    .phone()
                    .filter(|phone| *phone != name)
                    .unwrap_or_default()
            } else {
                gettext(locale, "Not linked").into_owned()
            };
            Entry {
                id: account.id.clone(),
                name,
                detail,
                me,
                picture,
                unread: account.unread_chat_count(),
                current: index == active,
            }
        })
        .collect()
}

/// The switcher in `popup`, which `button` opens: its click, a right-click,
/// or [`App::account_menu`] from the keyboard or the linking screen.
fn switcher(app: &mut App, button: &egui::Response, popup: egui::Popup<'_>) {
    let palette = app.palette;
    if app.account_menu || button.secondary_clicked() {
        app.account_menu = false;
        egui::Popup::open_id(&button.ctx, popup.get_id());
    }
    let entries = entries(app);
    popup
        .frame(widgets::menu_frame(&palette))
        .show_frosted(&button.ctx, |ui| {
            for entry in &entries {
                if account_row(app, ui, entry) && !entry.current {
                    app.actions.push(Action::SwitchAccount(entry.id.clone()));
                    ui.close();
                }
            }
            widgets::menu_separator(ui, &palette);
            if widgets::menu_item(
                ui,
                &palette,
                Some(Icon::Plus),
                &gettext(app.locale, "Add account"),
            ) {
                app.actions.push(Action::AddAccount);
            }
            widgets::menu_separator(ui, &palette);
            // Logging out asks once more in a dialog before anything goes:
            // with several numbers it removes this one, otherwise it unlinks
            // the only one, as Settings does.
            if widgets::menu_item(
                ui,
                &palette,
                Some(Icon::LogOut),
                &gettext(app.locale, "Log out"),
            ) {
                let dialog = if app.has_several_accounts() {
                    Dialog::ConfirmRemoveAccount(app.account().id.clone())
                } else {
                    Dialog::ConfirmUnlink
                };
                app.actions.push(Action::ShowDialog(dialog));
                ui.close();
            }
        });
}

/// One account in the switcher: its picture, name and number, its unread
/// chats, and a check on the one on screen. Returns whether it was clicked.
fn account_row(app: &App, ui: &mut egui::Ui, entry: &Entry) -> bool {
    let palette = app.palette;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    theme::reveal_focus(&response);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::RadioButton,
            ui.is_enabled(),
            entry.current,
            row_label(app, entry),
        )
    });
    if ui.is_rect_visible(rect) {
        if response.hovered() || entry.current {
            let fill = if entry.current && !response.hovered() {
                palette.surface
            } else {
                palette.surface_hover
            };
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme::RADIUS), fill);
        }
        let avatar = Rect::from_center_size(
            pos2(rect.left() + 8.0 + ROW_AVATAR / 2.0, rect.center().y),
            Vec2::splat(ROW_AVATAR),
        );
        widgets::paint_avatar(
            ui,
            &palette,
            avatar,
            &entry.name,
            if entry.me.is_empty() {
                entry.id.as_str()
            } else {
                &entry.me
            },
            entry.picture.as_deref(),
        );
        // Room on the right for the check, or the unread count.
        let right = rect.right() - 10.0;
        let mut text_right = right;
        if entry.current {
            let check =
                Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(16.0));
            Icon::Check.image(palette.accent, 16.0).paint_at(ui, check);
            text_right -= 24.0;
        } else if entry.unread > 0 {
            let width = widgets::badge(
                ui,
                &palette,
                pos2(right - 12.0, rect.center().y),
                entry.unread,
                false,
            );
            text_right -= width.max(24.0) + 4.0;
        }
        let x = avatar.right() + 10.0;
        let max_width = (text_right - x).max(0.0);
        let name = single_line(
            ui,
            &entry.name,
            theme::semibold(theme::TEXT_BODY),
            palette.text,
            max_width,
        );
        let detail = (!entry.detail.is_empty()).then(|| {
            single_line(
                ui,
                &entry.detail,
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
                max_width,
            )
        });
        let height = name.size().y + detail.as_ref().map_or(0.0, |detail| detail.size().y + 1.0);
        let mut y = rect.center().y - height / 2.0;
        let name_height = name.size().y;
        ui.painter().galley(pos2(x, y), name, palette.text);
        y += name_height + 1.0;
        if let Some(detail) = detail {
            ui.painter().galley(pos2(x, y), detail, palette.secondary);
        }
    }
    let clicked = response.clicked();
    if !entry.current {
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    clicked
}

/// What a screen reader says for an account row.
fn row_label(app: &App, entry: &Entry) -> String {
    let mut label = entry.name.clone();
    if !entry.detail.is_empty() {
        label.push_str(", ");
        label.push_str(&entry.detail);
    }
    if entry.unread > 0 {
        label.push_str(", ");
        label.push_str(
            &gettext(app.locale, "{count} unread chats")
                .replace("{count}", &entry.unread.to_string()),
        );
    }
    label
}

fn single_line(
    ui: &egui::Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    crate::bidi::layout_job(ui, job)
}

/// The account being linked, when others are already here: a way back, and
/// for a number the phone unlinked, a way to remove it.
pub fn login_choices(app: &mut App, ui: &mut egui::Ui) {
    if !app.has_several_accounts() {
        return;
    }
    let palette = app.palette;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let back = if app.adding_account {
            gettext(app.locale, "Cancel").into_owned()
        } else {
            gettext(app.locale, "Use another account").into_owned()
        };
        let remove = (!app.adding_account).then(|| gettext(app.locale, "Remove this account"));
        let width = ui
            .painter()
            .layout_no_wrap(
                back.clone(),
                theme::medium(theme::TEXT_CONTROL),
                palette.link,
            )
            .size()
            .x
            + remove.as_ref().map_or(0.0, |remove| {
                24.0 + ui
                    .painter()
                    .layout_no_wrap(
                        remove.to_string(),
                        theme::medium(theme::TEXT_CONTROL),
                        palette.link,
                    )
                    .size()
                    .x
            });
        ui.add_space((ui.available_width() - width).max(0.0) / 2.0);
        if theme::link(ui, &back, theme::medium(theme::TEXT_CONTROL), palette.link).clicked() {
            if app.adding_account {
                app.actions.push(Action::CancelAddAccount);
            } else {
                app.account_menu = true;
            }
        }
        if let Some(remove) = remove {
            ui.add_space(24.0);
            if theme::link(
                ui,
                remove.as_ref(),
                theme::medium(theme::TEXT_CONTROL),
                palette.danger,
            )
            .clicked()
            {
                let id = app.account().id.clone();
                app.actions.push(Action::ShowDialog(
                    crate::model::Dialog::ConfirmRemoveAccount(id),
                ));
            }
        }
    });
}

/// The switcher in the top-left corner of the linking screen, where there is
/// no chat list, once more than one account is here.
pub fn corner(app: &mut App, ctx: &egui::Context) {
    if !app.has_several_accounts() {
        return;
    }
    let inset = theme::traffic_light_inset(ctx);
    egui::Area::new(egui::Id::new("account-switcher-corner"))
        .anchor(Align2::LEFT_TOP, vec2(14.0 + inset, 12.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            avatar_button(app, ui, 34.0);
        });
}
