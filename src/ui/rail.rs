//! The navigation rail, as WhatsApp's desktop clients have it, standing
//! beside the conversation while the chat list is hidden (or folded away
//! for a split): Chats and Calls at the top, the button that
//! brings the list back, the chats' avatars, so every chat is still one
//! click away, then Starred, Archived and Locked (while there are such
//! chats), Settings and our own avatar (the account switcher) at the
//! bottom, a hairline between each group. While the list is shown it
//! carries its own way around instead: the tab bar at its foot
//! (`super::tabbar`) and its title's menu of folders.

use egui::{Frame, Margin, Rect, Sense, Vec2, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, Page};
use crate::theme::{self, Icon, Palette};

use super::focus::{Stop, TabStop};
use super::widgets;

/// Width of the rail, on every platform.
pub const WIDTH: f32 = 52.0;
/// Total panel width including the rail's outer gutters.
pub const PANE_WIDTH: f32 = WIDTH + 12.0;
/// Height of one destination at the top, and of the button that shows the
/// list under them.
const CELL: f32 = 48.0;
/// What a destination takes clicks on: nearly the rail's whole width, so a
/// press a little off the icon still lands.
const HIT_AREA: f32 = 44.0;
/// The lit or hovered plate behind a destination's icon, a little inside
/// its hit area.
const PLATE: f32 = 40.0;
/// A destination's icon.
const ICON: f32 = 22.0;
/// Our avatar at the foot of the rail.
const AVATAR: f32 = 36.0;
/// Space above the first destination, as the list header's own margin, and
/// between the bottom group's plates, the avatar and the window's edge.
const GAP: f32 = 8.0;
/// The least height the chats' avatars take. If the rail cannot fit this
/// and both groups, the whole rail scrolls below the window buttons.
const MIN_AVATARS: f32 = 64.0;
/// Width of the hairlines between the rail's groups.
const DIVIDER: f32 = 32.0;
/// Height a hairline takes with the space either side of it.
const DIVIDER_SPACE: f32 = GAP;
/// How far below the window's top the macOS traffic lights end, centred as
/// they are in the 60-point title bar. The rail's outer top gutter supplies
/// the extra clearance below them.
const LIGHTS_CLEARANCE: f32 = theme::TOP_BAR_HEIGHT / 2.0;

/// Where the rail was laid out, for layout tests.
pub(crate) fn rect_id() -> egui::Id {
    egui::Id::new("nav-rail")
}

/// Stable id of a destination's button, for tests and the demo.
pub fn destination_id(destination: Destination) -> egui::Id {
    egui::Id::new(("nav-rail-destination", destination as u8))
}

/// Stable id of the update ellipse, for tests.
pub fn update_id() -> egui::Id {
    egui::Id::new("nav-rail-update")
}

/// How far the macOS traffic lights reach past the rail: what a header
/// beside the rail leaves free at its left. Zero elsewhere and in full
/// screen.
pub fn lights_overhang(ctx: &egui::Context) -> f32 {
    if !theme::buttons_in_headers(ctx) {
        return 0.0;
    }
    (theme::traffic_light_inset(ctx) - PANE_WIDTH).max(0.0)
}

/// A place the rail leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Chats,
    Calls,
    Starred,
    Archived,
    Locked,
    Settings,
}

impl Destination {
    /// Whether the window shows this destination now: its icon is lit.
    pub fn lit(self, app: &App) -> bool {
        let chats = app.page == Page::Chats && !app.show_starred;
        match self {
            Self::Chats => chats && !app.show_archived && !app.locked_folder_open(),
            Self::Calls => app.page == Page::Calls,
            Self::Starred => app.page == Page::Chats && app.show_starred,
            Self::Archived => chats && app.show_archived,
            Self::Locked => chats && app.locked_folder_open(),
            Self::Settings => matches!(app.page, Page::Settings | Page::Wallpaper),
        }
    }

    /// Whether the rail offers this destination: Archived while chats are
    /// archived and Locked while chats are locked, as their chips used to.
    pub fn offered(self, app: &App) -> bool {
        match self {
            Self::Archived => app.archived_count() > 0 || app.show_archived,
            Self::Locked => app.locked_count() > 0 || app.locked_folder_open(),
            _ => true,
        }
    }

    /// The actions that bring the window here. None of the destinations is
    /// a toggle but Settings, whose button closes it again as Escape does.
    pub fn actions(self, app: &App) -> Vec<Action> {
        let mut actions = Vec::new();
        let to_chats = |actions: &mut Vec<Action>| {
            if app.page != Page::Chats {
                actions.push(Action::Open(Page::Chats));
            }
            if app.show_starred {
                actions.push(Action::ToggleStarred);
            }
        };
        match self {
            Self::Chats => {
                to_chats(&mut actions);
                if app.show_archived {
                    actions.push(Action::ShowArchived(false));
                }
                if app.locked_folder {
                    actions.push(Action::CloseLockedFolder);
                }
            }
            Self::Calls => {
                if app.page != Page::Calls {
                    actions.push(Action::Open(Page::Calls));
                }
            }
            Self::Starred => {
                if app.page != Page::Chats {
                    actions.push(Action::Open(Page::Chats));
                }
                if !app.show_starred {
                    actions.push(Action::ToggleStarred);
                }
            }
            Self::Archived => {
                if !self.lit(app) {
                    to_chats(&mut actions);
                    // The archive opens in the list column, as it did.
                    if !app.sidebar_visible {
                        actions.push(Action::ToggleSidebar);
                    }
                    actions.push(Action::ShowArchived(true));
                }
            }
            Self::Locked => {
                if !self.lit(app) {
                    to_chats(&mut actions);
                    actions.push(Action::OpenLockedFolder);
                }
            }
            Self::Settings => actions.push(Action::ToggleSettings),
        }
        actions
    }
}

/// The rail as a fixed panel on the left, with the chats' avatars between
/// its two groups. `hidden` says the chat list is hidden, as it is whenever
/// the window draws the rail: the rail then offers to show it again and
/// stands beside the conversation, ending at a hairline as the list does.
pub fn show(app: &mut App, ui: &mut egui::Ui, hidden: bool) {
    let palette = app.palette;
    // Its own panel id: sharing the list's would hand that resizable panel
    // this narrow width, and it would save it as the list's width.
    let panel = egui::Panel::left("chat-rail")
        .resizable(false)
        .exact_size(PANE_WIDTH)
        .show_separator_line(false)
        .frame(Frame::new().fill(palette.rail()).inner_margin(Margin {
            left: 8,
            right: 4,
            top: super::chats::BASE_DROP as i8 - 4,
            bottom: 4,
        }));
    let response = panel.show(ui, |ui| {
        // Flat on the gutter's colour, one column beside the chat's card.
        Frame::new().show(ui, |ui| {
            // The avatars keep the spacing they always had; the rest is tight.
            let row_gap = ui.spacing().item_spacing.y;
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            // The traffic lights, or the round buttons Zeus draws on GNOME's
            // title line (`ui::frame`), take the rail's top; it starts under
            // them.
            let clearance = if theme::macos_chrome(ui.ctx()) {
                LIGHTS_CLEARANCE
            } else {
                super::frame::left_clearance(ui.ctx())
            };
            if theme::traffic_light_inset(ui.ctx()) > 0.0 && clearance > 0.0 {
                let (strip, _) =
                    ui.allocate_exact_size(vec2(width, clearance.max(GAP)), Sense::hover());
                super::titlebar_drag(ui, strip);
            } else {
                ui.add_space(GAP);
            }
            // Starred sits with the bottom group, above Archived.
            let bottom: Vec<Destination> = [
                Destination::Starred,
                Destination::Archived,
                Destination::Locked,
                Destination::Settings,
            ]
            .into_iter()
            .filter(|destination| destination.offered(app))
            .collect();
            let update = if app.update.is_some() { 1.0 } else { 0.0 };
            // The bottom group, from the hairline over it (with the avatars
            // above) to the margin under our avatar.
            let rule = if hidden { DIVIDER_SPACE } else { 0.0 };
            let buttons = (bottom.len() as f32 + update) * (HIT_AREA + GAP);
            let foot = rule + buttons + GAP + AVATAR + GAP;
            let minimum = 2.0 * CELL
                + foot
                + if hidden {
                    CELL + DIVIDER_SPACE + MIN_AVATARS
                } else {
                    0.0
                };
            let height = ui.available_height().max(minimum);
            egui::ScrollArea::vertical()
                .id_salt("navigation-rail")
                .auto_shrink([false, false])
                .min_scrolled_height(0.0)
                .show(ui, |ui| {
                    // Keep the usual spacing in a tall window. In a short one
                    // the content keeps its minimum height and scrolls instead
                    // of leaving the bottom buttons beyond the window.
                    ui.set_height(height);
                    for destination in [Destination::Chats, Destination::Calls] {
                        destination_button(app, ui, &palette, destination, CELL);
                    }
                    if hidden {
                        // A cell of its own under Calls: nothing above it moves
                        // when the list comes and goes.
                        show_list_button(app, ui, &palette);
                        divider(ui, &palette);
                        let middle = (ui.available_height() - foot).max(MIN_AVATARS);
                        ui.allocate_ui_with_layout(
                            vec2(width, middle),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.y = row_gap;
                                super::chats::compact_list(app, ui);
                            },
                        );
                    }
                    let rest = (ui.available_height() - foot).max(0.0);
                    ui.add_space(rest);
                    if hidden {
                        divider(ui, &palette);
                    }
                    let archive_shown = bottom.contains(&Destination::Archived);
                    let mut update_drawn = false;
                    for destination in bottom {
                        // Above Archived, or in Archived's place when that
                        // icon is hidden.
                        let update_here = app.update.is_some()
                            && !update_drawn
                            && if archive_shown {
                                destination == Destination::Archived
                            } else {
                                matches!(destination, Destination::Locked | Destination::Settings)
                            };
                        if update_here {
                            update_button(app, ui, &palette);
                            update_drawn = true;
                        }
                        ui.add_space(GAP);
                        destination_button(app, ui, &palette, destination, HIT_AREA);
                    }
                    ui.add_space(GAP);
                    ui.vertical_centered(|ui| {
                        super::accounts::avatar_button(app, ui, AVATAR).tab_stop(Stop::Profile);
                    });
                });
        });
    });
    let rect = response.response.rect;
    ui.ctx().data_mut(|data| data.insert_temp(rect_id(), rect));
    // Beside the conversation the rail ends as the list does.
    if hidden {
        widgets::paint_edge_beside(ui, &palette, rect);
    }
}

/// A hairline across the middle of the rail between two of its groups, in
/// `DIVIDER_SPACE` of height.
fn divider(ui: &mut egui::Ui, palette: &Palette) {
    let (space, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), DIVIDER_SPACE), Sense::hover());
    let line = Rect::from_center_size(space.center(), vec2(DIVIDER, 1.0));
    ui.painter().rect_filled(line, 0.0, palette.outline);
}

/// Filled ellipse above Archived while a release is waiting. Opens that
/// release's page, where the update is downloaded.
fn update_button(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let Some(release) = app.update.clone() else {
        return;
    };
    ui.add_space(GAP);
    let (cell, _) = ui.allocate_exact_size(vec2(ui.available_width(), HIT_AREA), Sense::hover());
    let hit = Rect::from_center_size(cell.center(), Vec2::splat(HIT_AREA));
    let response = ui
        .interact(hit, update_id(), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    theme::reveal_focus(&response);
    let label = gettext(app.locale, "Update available, version {current} to {next}")
        .replace("{current}", env!("CARGO_PKG_VERSION"))
        .replace("{next}", &release.version);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &label)
    });
    if ui.is_rect_visible(hit) {
        let hovered = response.hovered() || response.has_focus();
        let fill = if hovered {
            palette.accent_hover
        } else {
            palette.accent_fill
        };
        let scale = if response.is_pointer_button_down_on() {
            0.92
        } else {
            1.0
        };
        let ellipse = Rect::from_center_size(cell.center(), vec2(32.0, 24.0) * scale);
        ui.painter().add(egui::Shape::ellipse_filled(
            ellipse.center(),
            ellipse.size() * 0.5,
            fill,
        ));
        theme::paint_icon(ui, Icon::ArrowUp, ellipse, 14.0 * scale, palette.on_accent);
    }
    if response.on_hover_text(label).clicked() {
        app.actions.push(Action::OpenUrl(release.url));
    }
}

/// The button that brings the hidden chat list back, on a plate as the
/// destinations are.
fn show_list_button(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let label = super::keys::label("Show the chat list (Ctrl+B)");
    let (response, _) = plate_button(ui, palette, show_list_id(), Icon::PanelLeft, false, CELL);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &label)
    });
    let response = response.on_hover_text(label).tab_stop(Stop::Sidebar);
    if response.clicked() {
        app.actions.push(Action::ToggleSidebar);
    }
}

/// Stable id of the button that shows the chat list again.
fn show_list_id() -> egui::Id {
    egui::Id::new("nav-rail-show-list")
}

/// One destination: its icon on a rounded plate, lit as the selected chat
/// row is while the window shows it, with its name and shortcut in the
/// tooltip, in a cell `height` points tall.
fn destination_button(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &Palette,
    destination: Destination,
    height: f32,
) {
    let lit = destination.lit(app);
    let mut badge = 0;
    let (icon, stop, label) = match destination {
        Destination::Chats => (
            Icon::MessageCircle,
            Stop::Chats,
            format!(
                "{} ({})",
                gettext(app.locale, "Chats"),
                super::keys::label("Ctrl+Shift+1")
            ),
        ),
        Destination::Calls => (
            Icon::Phone,
            Stop::Calls,
            format!(
                "{} ({})",
                gettext(app.locale, "Calls"),
                super::keys::label("Ctrl+Shift+2")
            ),
        ),
        Destination::Starred => (
            Icon::Star,
            Stop::Starred,
            gettext(app.locale, "Starred messages").into_owned(),
        ),
        Destination::Archived => {
            // The count the Archived chip carried: archived chats unread.
            badge = app.archived_unread() as u32;
            (
                Icon::Archive,
                Stop::Archived,
                gettext(app.locale, "Archived").into_owned(),
            )
        }
        Destination::Locked => (
            Icon::Lock,
            Stop::Locked,
            gettext(app.locale, "Locked").into_owned(),
        ),
        // Same as before the rail: the label says what the click does now.
        Destination::Settings => (
            Icon::Settings,
            Stop::Settings,
            super::keys::label(if lit {
                "Close settings (Ctrl+,)"
            } else {
                "Settings (Ctrl+,)"
            }),
        ),
    };
    let (response, plate) =
        plate_button(ui, palette, destination_id(destination), icon, lit, height);
    let spoken = if badge > 0 {
        format!("{label}, {badge}")
    } else {
        label.clone()
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            lit,
            spoken.as_str(),
        )
    });
    if badge > 0 && ui.is_rect_visible(plate) {
        widgets::unread_indicator(
            ui,
            palette,
            plate.right_top() + vec2(-3.0, 5.0),
            badge,
            false,
            false,
        );
    }
    let response = response.on_hover_text(label).tab_stop(stop);
    if response.clicked() {
        let actions = destination.actions(app);
        app.actions.extend(actions);
    }
}

/// An icon on a rounded plate in a cell `height` points tall across the
/// rail, taking clicks on `HIT_AREA` around its centre: lit with the accent
/// while `lit`, else a plate easing in under the pointer or the keyboard's
/// focus. Returns the response and where the plate is.
fn plate_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    id: egui::Id,
    icon: Icon,
    lit: bool,
    height: f32,
) -> (egui::Response, Rect) {
    let (cell, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let plate = Rect::from_center_size(cell.center(), Vec2::splat(PLATE));
    let hit_area = Rect::from_center_size(cell.center(), Vec2::splat(HIT_AREA));
    let response = ui
        .interact(hit_area, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    theme::reveal_focus(&response);
    if ui.is_rect_visible(plate) {
        let ctx = ui.ctx().clone();
        let hover = theme::animate(
            &ctx,
            response.id.with("rail-hover"),
            (response.hovered() || response.has_focus()) && !lit,
            theme::MOTION_QUICK,
        );
        let press = theme::animate(
            &ctx,
            response.id.with("rail-press"),
            response.is_pointer_button_down_on(),
            theme::MOTION_QUICK,
        );
        if lit {
            // The selected destination is tinted with the accent.
            widgets::highlight_card(ui, palette, plate, palette.surface_active);
            ui.painter().rect_filled(
                plate,
                egui::CornerRadius::same(theme::RADIUS),
                palette.accent.gamma_multiply(0.18),
            );
        } else if hover > 0.0 {
            // Not a scope: an empty child ui would still advance the rail's
            // cursor by an item spacing.
            let opacity = ui.opacity();
            ui.multiply_opacity(hover);
            widgets::highlight_card(ui, palette, plate, palette.surface_hover);
            ui.set_opacity(opacity);
        }
        let tint = if lit {
            palette.accent
        } else {
            palette.secondary.lerp_to_gamma(palette.text, hover)
        };
        let scale = 1.0 - 0.08 * press;
        theme::paint_icon(ui, icon, plate, ICON * scale, tint);
    }
    (response, plate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (tempfile::TempDir, App) {
        let root = tempfile::tempdir().unwrap();
        let app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        (root, app)
    }

    #[test]
    fn one_destination_is_lit_at_a_time() {
        let (_root, mut app) = app();
        let lit = |app: &App| {
            [
                Destination::Chats,
                Destination::Calls,
                Destination::Starred,
                Destination::Archived,
                Destination::Locked,
                Destination::Settings,
            ]
            .into_iter()
            .filter(|destination| destination.lit(app))
            .collect::<Vec<_>>()
        };
        assert_eq!(lit(&app), [Destination::Chats]);
        app.show_archived = true;
        assert_eq!(lit(&app), [Destination::Archived]);
        app.show_archived = false;
        app.show_starred = true;
        assert_eq!(lit(&app), [Destination::Starred]);
        app.page = Page::Calls;
        assert_eq!(lit(&app), [Destination::Calls]);
        app.page = Page::Wallpaper;
        assert_eq!(lit(&app), [Destination::Settings]);
    }

    #[test]
    fn calls_and_starred_are_left_through_chats_not_toggled() {
        let (_root, mut app) = app();
        app.page = Page::Calls;
        assert!(
            Destination::Calls.actions(&app).is_empty(),
            "Calls is not a toggle"
        );
        assert!(matches!(
            Destination::Chats.actions(&app).as_slice(),
            [Action::Open(Page::Chats)]
        ));
        assert!(matches!(
            Destination::Starred.actions(&app).as_slice(),
            [Action::Open(Page::Chats), Action::ToggleStarred]
        ));
        app.page = Page::Chats;
        app.show_starred = true;
        assert!(Destination::Starred.actions(&app).is_empty());
        assert!(matches!(
            Destination::Chats.actions(&app).as_slice(),
            [Action::ToggleStarred]
        ));
    }

    /// Archived opens the archive in the list column, bringing a hidden
    /// list back, and Chats leaves it; it is offered only while chats are
    /// archived.
    #[test]
    fn archived_opens_in_the_list_and_chats_leaves_it() {
        let (_root, mut app) = app();
        assert!(!Destination::Archived.offered(&app));
        assert!(!Destination::Locked.offered(&app));
        let mut chat = crate::model::Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        chat.archived = true;
        chat.last_activity = 1;
        app.chats.push(chat);
        assert!(Destination::Archived.offered(&app));
        app.sidebar_visible = false;
        assert!(matches!(
            Destination::Archived.actions(&app).as_slice(),
            [Action::ToggleSidebar, Action::ShowArchived(true)]
        ));
        app.sidebar_visible = true;
        app.show_archived = true;
        assert!(Destination::Archived.actions(&app).is_empty());
        assert!(matches!(
            Destination::Chats.actions(&app).as_slice(),
            [Action::ShowArchived(false)]
        ));
    }

    /// Beside the conversation every button takes a roomy press, inside
    /// the rail and in order: Chats, Calls and Show the chat list at the
    /// top, the chats' avatars' room, then Starred and Settings at the foot.
    #[test]
    fn every_rail_button_takes_a_roomy_press() {
        let (_root, mut app) = app();
        let ctx = egui::Context::default();
        app.attach(&ctx);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 700.0))),
                ..Default::default()
            },
            |ui| show(&mut app, ui, true),
        );
        output.textures_delta.clear();
        let rail = ctx
            .data(|data| data.get_temp::<Rect>(rect_id()))
            .expect("the rail is drawn");
        let target = |id| ctx.read_response(id).expect("the button is drawn").rect;
        let chats = target(destination_id(Destination::Chats));
        let calls = target(destination_id(Destination::Calls));
        let show_list = target(show_list_id());
        let starred = target(destination_id(Destination::Starred));
        let settings = target(destination_id(Destination::Settings));
        for rect in [chats, calls, show_list, starred, settings] {
            assert!(
                rect.width() >= HIT_AREA - 0.5 && rect.height() >= HIT_AREA - 0.5,
                "a roomy target: {rect:?}"
            );
            assert!(rail.contains_rect(rect), "{rect:?} in {rail:?}");
        }
        assert!(chats.bottom() <= calls.top() && calls.bottom() <= show_list.top());
        assert!(
            starred.top() > show_list.bottom() + MIN_AVATARS,
            "the avatars' room between the groups: {show_list:?} {starred:?}"
        );
        assert!(starred.bottom() <= settings.top() && settings.bottom() <= rail.bottom());
    }
}
