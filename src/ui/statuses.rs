//! WhatsApp Status (24-hour stories): the list column, the story viewer with
//! segmented progress bars and auto-advance, and the text/image composer.

use std::f32::consts::{FRAC_PI_2, TAU};

use egui::{
    Align, Color32, CornerRadius, Frame, Key, Layout, Margin, Rect, Sense, Stroke, Vec2, pos2, vec2,
};

use crate::app::App;
use crate::model::{Action, Contacts};
use crate::status::{
    IMAGE_STATUS_SECS, StatusComposeMode, StatusGroup, StatusKind, StatusPost, TEXT_BACKGROUNDS,
    color_from_argb, group_statuses,
};
use crate::theme::{self, Icon, Palette};
use crate::ui::widgets;

const AVATAR_SIZE: f32 = 44.0;
const RING_STROKE: f32 = 2.4;
const RING_PAD: f32 = 3.0;
const ROW_HEIGHT: f32 = 64.0;
const DARK_STAGE: Color32 = Color32::from_rgb(16, 18, 22);

fn display_name(
    contacts: &Contacts,
    author: &str,
    push_name: Option<&str>,
    from_me: bool,
) -> String {
    if from_me {
        return "My status".to_owned();
    }
    if let Some(contact) = contacts.get(author) {
        if let Some(name) = contact
            .full_name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
        {
            return name.to_owned();
        }
        if let Some(name) = contact
            .push_name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
        {
            return name.to_owned();
        }
    }
    if let Some(name) = push_name.filter(|n| !n.trim().is_empty()) {
        return name.to_owned();
    }
    crate::model::phone_of(author)
        .map(crate::util::phone)
        .unwrap_or_else(|| author.to_owned())
}

/// Picks crisp dark or white text against an arbitrary status background color.
fn contrast_fg(bg: Color32) -> Color32 {
    let [r, g, b, _] = bg.to_srgba_unmultiplied();
    let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    if luma > 165.0 {
        Color32::from_rgb(20, 22, 26)
    } else {
        Color32::WHITE
    }
}

/// Paints an avatar surrounded by a segmented status ring where each segment
/// matches its post's actual unseen state (accent = unseen, muted = viewed).
fn paint_status_ring(
    ui: &egui::Ui,
    palette: &Palette,
    center: egui::Pos2,
    radius: f32,
    unseen_flags: &[bool],
) {
    let painter = ui.painter();
    let count = unseen_flags.len().max(1);
    let gap = if count > 1 { 0.16_f32 } else { 0.0 };
    let span = TAU / count as f32;
    for i in 0..count {
        let start = -FRAC_PI_2 + i as f32 * span + gap * 0.5;
        let end = -FRAC_PI_2 + (i + 1) as f32 * span - gap * 0.5;
        let unseen = unseen_flags.get(i).copied().unwrap_or(false);
        let color = if unseen {
            palette.accent
        } else {
            palette.dim.gamma_multiply(0.65)
        };
        let steps = ((end - start).abs() * 14.0).ceil().max(6.0) as usize;
        let pts: Vec<egui::Pos2> = (0..=steps)
            .map(|step| {
                let t = step as f32 / steps as f32;
                let a = start + (end - start) * t;
                pos2(center.x + a.cos() * radius, center.y + a.sin() * radius)
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new(RING_STROKE, color)));
    }
}

/// Search field for filtering status contacts by name or number.
pub fn search_field(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let width = ui.available_width();
    let hint = crate::i18n::gettext(app.locale, "Search status updates");
    widgets::search_field(
        ui,
        &palette,
        egui::Id::new("status-search"),
        &mut app.status_search,
        hint.as_ref(),
        width,
    );
}

/// Status list inside the left sidebar column: "My status" at the top with a
/// quick Add button, followed by Recent updates (unseen) and Viewed updates.
pub fn list(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let now = crate::util::now();
    let groups = group_statuses(&app.statuses, now);
    let own = groups.iter().find(|g| g.from_me).cloned();
    let query = app.status_search.trim().to_lowercase();

    let matches_query = |name: &str, author: &str| {
        query.is_empty()
            || name.to_lowercase().contains(&query)
            || author.to_lowercase().contains(&query)
    };

    let mut recent: Vec<(StatusGroup, String)> = Vec::new();
    let mut viewed: Vec<(StatusGroup, String)> = Vec::new();
    for group in groups {
        if group.from_me {
            continue;
        }
        let name = display_name(
            &app.contacts,
            &group.author,
            group.author_name.as_deref(),
            false,
        );
        if !matches_query(&name, &group.author) {
            continue;
        }
        if group.has_unseen() {
            recent.push((group, name));
        } else {
            viewed.push((group, name));
        }
    }

    egui::ScrollArea::vertical()
        .id_salt("status-list-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(4.0);
            my_status_row(app, ui, &palette, own.as_ref());

            if !app.status_privacy.can_post() {
                ui.add_space(6.0);
                Frame::new()
                    .fill(palette.surface)
                    .corner_radius(CornerRadius::same(theme::RADIUS))
                    .inner_margin(Margin::symmetric(12, 8))
                    .outer_margin(Margin::symmetric(widgets::ROW_CARD_X as i8, 0))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(app.status_privacy.label())
                                    .size(theme::TEXT_CAPTION)
                                    .color(palette.secondary),
                            )
                            .wrap(),
                        );
                    });
            }

            if !recent.is_empty() {
                section_label(ui, &palette, "Recent updates");
                for (group, name) in &recent {
                    status_row(app, ui, &palette, group, name);
                }
            }

            if !viewed.is_empty() {
                section_label(ui, &palette, "Viewed updates");
                for (group, name) in &viewed {
                    status_row(app, ui, &palette, group, name);
                }
            }

            if recent.is_empty() && viewed.is_empty() {
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    theme::icon(ui, Icon::Status, 28.0, palette.dim);
                    ui.add_space(8.0);
                    let empty = if query.is_empty() {
                        "No status updates in the last 24 hours"
                    } else {
                        "No matching status updates"
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(empty)
                                .size(theme::TEXT_BODY)
                                .color(palette.secondary),
                        )
                        .wrap(),
                    );
                });
            }

            ui.add_space(super::tabbar::RESERVE);
        });
}

fn section_label(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    ui.add_space(10.0);
    let pad = widgets::ROW_CARD_X + 10.0;
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.label(
            egui::RichText::new(text)
                .size(theme::TEXT_CAPTION)
                .strong()
                .color(palette.secondary),
        );
    });
    ui.add_space(4.0);
}

fn my_status_row(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &Palette,
    own: Option<&StatusGroup>,
) {
    let margin = widgets::ROW_CARD_X;
    let width = (ui.available_width() - 2.0 * margin).max(0.0);
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let rect = Rect::from_min_size(pos2(outer.left() + margin, outer.top()), vec2(width, ROW_HEIGHT));
    let selected = own
        .map(|g| &g.author)
        .is_some_and(|author| app.status_viewer.as_ref().is_some_and(|v| &v.author == author));

    let add_rect = Rect::from_center_size(
        pos2((rect.right() - 22.0).max(rect.left() + 18.0), rect.center().y),
        Vec2::splat(30.0),
    );
    let main_rect = rect.with_max_x((add_rect.left() - 4.0).max(rect.left()));

    let response = ui
        .interact(main_rect, egui::Id::new("my-status-row"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let add_resp = ui
        .interact(add_rect, egui::Id::new("my-status-add-btn"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Add status");

    if response.hovered() || add_resp.hovered() || selected {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme::RADIUS),
            if selected {
                palette.surface_active
            } else {
                palette.surface_hover
            },
        );
    }

    let avatar_center = pos2(rect.left() + 10.0 + AVATAR_SIZE * 0.5, rect.center().y);
    let avatar_rect = Rect::from_center_size(avatar_center, Vec2::splat(AVATAR_SIZE));
    let me_id = app.me.clone().unwrap_or_default();
    let me_name = app.me_name.clone().unwrap_or_else(|| "Me".to_owned());
    let picture = if me_id.is_empty() {
        None
    } else {
        app.avatar(&me_id)
    };
    if let Some(group) = own {
        let flags: Vec<bool> = group.posts.iter().map(|_| false).collect();
        paint_status_ring(
            ui,
            palette,
            avatar_center,
            AVATAR_SIZE * 0.5 + RING_PAD,
            &flags,
        );
    }
    widgets::paint_avatar(
        ui,
        palette,
        avatar_rect,
        &me_name,
        &me_id,
        picture.as_deref(),
    );
    if own.is_none() {
        let badge_center = pos2(avatar_rect.right() - 4.0, avatar_rect.bottom() - 4.0);
        ui.painter()
            .circle_filled(badge_center, 9.0, palette.accent_fill);
        ui.painter()
            .circle_stroke(badge_center, 9.0, Stroke::new(1.5, palette.column()));
        Icon::Plus
            .image(palette.on_accent, 11.0)
            .paint_at(ui, Rect::from_center_size(badge_center, Vec2::splat(11.0)));
    }

    let text_left = avatar_rect.right() + 12.0;
    let subtitle = match own {
        Some(group) => {
            let count = group.posts.len();
            let time = crate::util::chat_stamp(app.locale, group.newest);
            if count == 1 {
                format!("1 update · {time}")
            } else {
                format!("{count} updates · {time}")
            }
        }
        None => "Click to add status update".to_owned(),
    };
    let text_max = (add_rect.left() - text_left - 8.0).max(0.0);
    let title_line = widgets::line(
        ui,
        "My status",
        theme::semibold(theme::TEXT_BODY),
        palette.text,
        text_max,
        1,
    );
    let sub_line = widgets::line(
        ui,
        &subtitle,
        theme::regular(theme::TEXT_CAPTION),
        palette.secondary,
        text_max,
        1,
    );
    let stack = title_line.size().y + 2.0 + sub_line.size().y;
    let top_y = rect.center().y - stack * 0.5;
    title_line.paint(ui, pos2(text_left, top_y), palette.text);
    sub_line.paint(
        ui,
        pos2(text_left, top_y + title_line.size().y + 2.0),
        palette.secondary,
    );

    if add_resp.hovered() {
        ui.painter()
            .circle_filled(add_rect.center(), 14.0, palette.tint(theme::TINT_HOVER));
    }
    Icon::Plus
        .image(
            if add_resp.hovered() {
                palette.accent
            } else {
                palette.secondary
            },
            18.0,
        )
        .paint_at(ui, Rect::from_center_size(add_rect.center(), Vec2::splat(18.0)));

    if add_resp.clicked() {
        app.actions.push(Action::OpenTextStatusComposer);
    } else if response.clicked() {
        if let Some(group) = own {
            app.actions.push(Action::OpenStatus(group.author.clone()));
        } else {
            app.actions.push(Action::OpenTextStatusComposer);
        }
    }
}

fn status_row(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &Palette,
    group: &StatusGroup,
    name: &str,
) {
    let margin = widgets::ROW_CARD_X;
    let width = (ui.available_width() - 2.0 * margin).max(0.0);
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let rect = Rect::from_min_size(pos2(outer.left() + margin, outer.top()), vec2(width, ROW_HEIGHT));
    let selected = app
        .status_viewer
        .as_ref()
        .is_some_and(|v| v.author == group.author);
    let response = ui
        .interact(
            rect,
            egui::Id::new(("status-row", &group.author)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() || selected {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme::RADIUS),
            if selected {
                palette.surface_active
            } else {
                palette.surface_hover
            },
        );
    }

    let avatar_center = pos2(rect.left() + 10.0 + AVATAR_SIZE * 0.5, rect.center().y);
    let avatar_rect = Rect::from_center_size(avatar_center, Vec2::splat(AVATAR_SIZE));
    let flags: Vec<bool> = group.posts.iter().map(StatusPost::is_unseen).collect();
    paint_status_ring(
        ui,
        palette,
        avatar_center,
        AVATAR_SIZE * 0.5 + RING_PAD,
        &flags,
    );
    let picture = app.avatar(&group.author);
    widgets::paint_avatar(
        ui,
        palette,
        avatar_rect,
        name,
        &group.author,
        picture.as_deref(),
    );

    let text_left = avatar_rect.right() + 12.0;
    let text_max = (rect.right() - text_left - 10.0).max(0.0);
    let title_line = widgets::line(
        ui,
        name,
        if group.has_unseen() {
            theme::semibold(theme::TEXT_BODY)
        } else {
            theme::regular(theme::TEXT_BODY)
        },
        palette.text,
        text_max,
        1,
    );
    let preview = group
        .posts
        .last()
        .map(|p| p.kind.preview())
        .unwrap_or_default();
    let time = crate::util::chat_stamp(app.locale, group.newest);
    let subtitle = if preview.is_empty() {
        time
    } else {
        format!("{time} · {preview}")
    };
    let sub_line = widgets::line(
        ui,
        &subtitle,
        theme::regular(theme::TEXT_CAPTION),
        palette.secondary,
        text_max,
        1,
    );
    let stack = title_line.size().y + 2.0 + sub_line.size().y;
    let top_y = rect.center().y - stack * 0.5;
    title_line.paint(ui, pos2(text_left, top_y), palette.text);
    sub_line.paint(
        ui,
        pos2(text_left, top_y + title_line.size().y + 2.0),
        palette.secondary,
    );

    if response.clicked() {
        app.actions.push(Action::OpenStatus(group.author.clone()));
    }
}

/// Central pane when Status is open: composer, active story viewer, or empty state.
pub fn viewer(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    if app.status_compose.is_some() {
        composer(app, ui, &palette);
        return;
    }
    let Some(active) = app.status_viewer.clone() else {
        empty_pane(app, ui, &palette);
        return;
    };
    let now = crate::util::now();
    let groups = group_statuses(&app.statuses, now);
    let Some(group_pos) = groups.iter().position(|g| g.author == active.author) else {
        app.status_viewer = None;
        empty_pane(app, ui, &palette);
        return;
    };
    let group = &groups[group_pos];
    if group.posts.is_empty() {
        app.status_viewer = None;
        empty_pane(app, ui, &palette);
        return;
    }
    let index = active.index.min(group.posts.len() - 1);
    let post = group.posts[index].clone();

    // Mark unseen status viewed when shown.
    if post.is_unseen() {
        app.actions.push(Action::MarkStatusViewed(post.id.clone()));
    }
    // Lazily fetch video once when the viewer reaches it.
    if post.kind.is_video()
        && post.media_path.is_none()
        && !app.status_videos_asked.contains(&post.id)
    {
        app.actions.push(Action::FetchStatusVideo(post.id.clone()));
    }

    // Keyboard controls only when no text input holds focus, matching exact
    // unmodified keys so Shift+Space or typing in search never steals input.
    let (mut prev_key, mut next_key, mut pause_key) = (false, false, false);
    if !ui.ctx().egui_wants_keyboard_input() {
        ui.input_mut(|input| {
            input.events.retain(|event| match event {
                egui::Event::Key {
                    key: Key::ArrowLeft,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.is_none() => {
                    prev_key = true;
                    false
                }
                egui::Event::Key {
                    key: Key::ArrowRight,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.is_none() => {
                    next_key = true;
                    false
                }
                egui::Event::Key {
                    key: Key::Space,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.is_none() => {
                    pause_key = true;
                    false
                }
                _ => true,
            });
        });
    }

    let mut elapsed = active.elapsed;
    let mut paused = active.paused;
    if pause_key {
        paused = !paused;
    }

    let image_loading = matches!(&post.kind, StatusKind::Image { .. })
        && !post.media_path.as_ref().is_some_and(|p| p.exists());
    let focused = ui.ctx().input(|i| i.focused);
    // Auto-advance text/loaded image stories only while the window is focused.
    let auto_advance = !paused && !post.kind.is_video() && !image_loading && focused;
    let mut advance_next = next_key;
    if auto_advance {
        let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.1);
        elapsed += dt;
        if elapsed >= IMAGE_STATUS_SECS {
            advance_next = true;
            ui.ctx().request_repaint();
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
    }

    let step_prev = || {
        if index > 0 {
            Some((groups[group_pos].author.clone(), index - 1))
        } else if group_pos > 0 {
            let prev_group = &groups[group_pos - 1];
            Some((
                prev_group.author.clone(),
                prev_group.posts.len().saturating_sub(1),
            ))
        } else {
            None
        }
    };
    let step_next = || {
        if index + 1 < group.posts.len() {
            Some((groups[group_pos].author.clone(), index + 1))
        } else if group_pos + 1 < groups.len() {
            Some((groups[group_pos + 1].author.clone(), 0))
        } else {
            None
        }
    };

    let stage_bg = match &post.kind {
        StatusKind::Text {
            background_argb, ..
        } => color_from_argb(*background_argb),
        _ => DARK_STAGE,
    };
    let fg = contrast_fg(stage_bg);
    let fg_soft = fg.gamma_multiply(0.78);
    let bar_track = fg.gamma_multiply(0.32);

    let rect = ui.available_rect_before_wrap();
    ui.painter().rect_filled(rect, 0.0, stage_bg);

    // Subtle scrim at the top for header legibility on media stories.
    if !matches!(post.kind, StatusKind::Text { .. }) {
        let scrim = rect.with_max_y((rect.top() + 96.0).min(rect.bottom()));
        ui.painter()
            .rect_filled(scrim, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 105));
    }

    // Segmented progress bars along the top edge.
    let bar_pad = 24.0;
    let bar_top = rect.top() + 18.0;
    let bar_gap = 4.0;
    let total_bar_w = (rect.width() - 2.0 * bar_pad).max(40.0);
    let seg_w = ((total_bar_w - bar_gap * (group.posts.len().saturating_sub(1) as f32))
        / group.posts.len() as f32)
        .max(4.0);
    let frac = if post.kind.is_video() {
        1.0
    } else {
        (elapsed / IMAGE_STATUS_SECS).clamp(0.0, 1.0)
    };
    for i in 0..group.posts.len() {
        let x0 = rect.left() + bar_pad + i as f32 * (seg_w + bar_gap);
        let seg_rect = Rect::from_min_size(pos2(x0, bar_top), vec2(seg_w, 3.0));
        ui.painter()
            .rect_filled(seg_rect, CornerRadius::same(2), bar_track);
        let fill = if i < index {
            1.0
        } else if i == index {
            frac
        } else {
            0.0
        };
        if fill > 0.0 {
            let filled = seg_rect.with_max_x(seg_rect.left() + seg_rect.width() * fill);
            ui.painter().rect_filled(filled, CornerRadius::same(2), fg);
        }
    }

    // Header row: avatar, truncated author name + timestamp, right-side icons.
    let header_rect = Rect::from_min_size(
        pos2(rect.left() + 20.0, bar_top + 12.0),
        vec2((rect.width() - 40.0).max(0.0), 44.0),
    );
    let name = display_name(
        &app.contacts,
        &group.author,
        group.author_name.as_deref(),
        group.from_me,
    );
    let avatar_path = app.avatar(&group.author);
    let right_buttons = 1 + usize::from(post.from_me) + usize::from(!post.kind.is_video());
    let right_reserve = right_buttons as f32 * 34.0 + 8.0;
    ui.scope_builder(egui::UiBuilder::new().max_rect(header_rect), |ui| {
        ui.horizontal_centered(|ui| {
            let name_max = (header_rect.width() - 44.0 - right_reserve).max(40.0);
            widgets::avatar(
                ui,
                &palette,
                &name,
                &group.author,
                34.0,
                avatar_path.as_deref(),
            );
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(
                vec2(name_max, 40.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let title =
                        widgets::line(ui, &name, theme::semibold(theme::TEXT_BODY), fg, name_max, 1);
                    let stamp = crate::util::chat_stamp(app.locale, post.timestamp);
                    let sub = widgets::line(
                        ui,
                        &stamp,
                        theme::regular(theme::TEXT_CAPTION),
                        fg_soft,
                        name_max,
                        1,
                    );
                    let (title_pos, _) =
                        ui.allocate_exact_size(vec2(name_max, title.size().y), Sense::hover());
                    title.paint(ui, title_pos.min, fg);
                    let (sub_pos, _) =
                        ui.allocate_exact_size(vec2(name_max, sub.size().y), Sense::hover());
                    sub.paint(ui, sub_pos.min, fg_soft);
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, Icon::X, 18.0, fg_soft, fg, "Close").clicked() {
                    app.actions.push(Action::CloseStatusViewer);
                }
                if post.from_me
                    && theme::icon_button(ui, Icon::Trash, 17.0, fg_soft, fg, "Delete status")
                        .clicked()
                {
                    app.actions.push(Action::RevokeStatus(post.id.clone()));
                }
                if !post.kind.is_video()
                    && theme::icon_button(
                        ui,
                        if paused { Icon::Play } else { Icon::Pause },
                        17.0,
                        fg_soft,
                        fg,
                        if paused { "Resume" } else { "Pause" },
                    )
                    .clicked()
                {
                    paused = !paused;
                }
            });
        });
    });

    // Story content area.
    let side_pad = (rect.width() * 0.08).clamp(28.0, 64.0);
    let content_rect = Rect::from_min_max(
        pos2(rect.left() + side_pad, header_rect.bottom() + 16.0),
        pos2(rect.right() - side_pad, rect.bottom() - 32.0),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        render_post_content(app, ui, &post, content_rect, fg);
    });

    // Left / right navigation buttons.
    let can_prev = step_prev().is_some();
    let can_next = step_next().is_some();
    let mut clicked_prev = false;
    let mut clicked_next = false;
    if can_prev {
        let prev_rect = Rect::from_center_size(
            pos2(rect.left() + 26.0, rect.center().y),
            Vec2::splat(36.0),
        );
        let resp = ui
            .interact(prev_rect, egui::Id::new("status-prev-btn"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.painter().circle_filled(
            prev_rect.center(),
            17.0,
            Color32::from_rgba_unmultiplied(0, 0, 0, if resp.hovered() { 150 } else { 95 }),
        );
        Icon::ChevronLeft
            .image(Color32::WHITE, 20.0)
            .paint_at(ui, Rect::from_center_size(prev_rect.center(), Vec2::splat(20.0)));
        clicked_prev = resp.clicked();
    }
    if can_next {
        let next_rect = Rect::from_center_size(
            pos2(rect.right() - 26.0, rect.center().y),
            Vec2::splat(36.0),
        );
        let resp = ui
            .interact(next_rect, egui::Id::new("status-next-btn"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.painter().circle_filled(
            next_rect.center(),
            17.0,
            Color32::from_rgba_unmultiplied(0, 0, 0, if resp.hovered() { 150 } else { 95 }),
        );
        Icon::ChevronRight
            .image(Color32::WHITE, 20.0)
            .paint_at(ui, Rect::from_center_size(next_rect.center(), Vec2::splat(20.0)));
        clicked_next = resp.clicked();
    }

    if prev_key || clicked_prev {
        if let Some((author, idx)) = step_prev() {
            app.status_viewer = Some(crate::status::StatusViewerState::open(author, idx));
        }
    } else if advance_next || clicked_next {
        if let Some((author, idx)) = step_next() {
            app.status_viewer = Some(crate::status::StatusViewerState::open(author, idx));
        } else {
            app.status_viewer = None;
        }
    } else {
        let next_state = crate::status::StatusViewerState {
            author: group.author.clone(),
            index,
            paused,
            elapsed,
        };
        if app.status_viewer.as_ref() != Some(&next_state) {
            app.status_viewer = Some(next_state);
        }
    }
}

fn render_post_content(
    app: &mut App,
    ui: &mut egui::Ui,
    post: &StatusPost,
    content_rect: Rect,
    fg: Color32,
) {
    match &post.kind {
        StatusKind::Text { text, font, .. } => {
            egui::ScrollArea::vertical()
                .id_salt(("status-text-scroll", &post.id))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let room = content_rect.height().max(40.0);
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), room),
                        Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(text)
                                        .font(font.font_id(28.0))
                                        .color(fg),
                                )
                                .wrap(),
                            );
                        },
                    );
                });
        }
        StatusKind::Image { caption, .. } => {
            let caption_reserve = if caption.is_some() { 76.0 } else { 12.0 };
            let max_img = vec2(
                content_rect.width().max(100.0),
                (content_rect.height() - caption_reserve).max(100.0),
            );
            egui::ScrollArea::vertical()
                .id_salt(("status-image-scroll", &post.id))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        if let Some(path) = post.media_path.as_ref().filter(|p| p.exists()) {
                            let uri = crate::util::image_uri(path);
                            ui.add(
                                egui::Image::from_uri(uri)
                                    .max_size(max_img)
                                    .maintain_aspect_ratio(true)
                                    .corner_radius(CornerRadius::same(12)),
                            );
                        } else {
                            ui.add_space(40.0);
                            ui.add(egui::Spinner::new().color(Color32::WHITE));
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new("Loading photo…")
                                    .color(Color32::from_rgba_unmultiplied(255, 255, 255, 205)),
                            );
                        }
                        if let Some(caption) = caption {
                            ui.add_space(12.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(caption)
                                        .size(theme::TEXT_BODY + 1.0)
                                        .color(Color32::WHITE),
                                )
                                .wrap(),
                            );
                        }
                    });
                });
        }
        StatusKind::Video { caption, .. } => {
            ui.vertical_centered(|ui| {
                ui.add_space((content_rect.height() * 0.25).max(16.0));
                if let Some(path) = post.media_path.as_ref().filter(|p| p.exists()) {
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                    Icon::Video.image(Color32::WHITE, 40.0).paint_at(ui, icon_rect);
                    ui.add_space(12.0);
                    let open_btn = egui::Button::new(
                        egui::RichText::new("Open video").color(Color32::BLACK),
                    )
                    .fill(Color32::WHITE)
                    .corner_radius(CornerRadius::same(theme::RADIUS));
                    if ui.add(open_btn).clicked() {
                        let _ = open::that_detached(path);
                    }
                } else if let Some(error) = app.status_video_errors.get(&post.id) {
                    theme::icon(ui, Icon::CircleAlert, 32.0, app.palette.warning);
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(egui::RichText::new(error).color(Color32::WHITE)).wrap());
                } else {
                    ui.add(egui::Spinner::new().color(Color32::WHITE));
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new("Loading video…")
                            .color(Color32::from_rgba_unmultiplied(255, 255, 255, 210)),
                    );
                }
                if let Some(caption) = caption {
                    ui.add_space(14.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(caption)
                                .size(theme::TEXT_BODY + 1.0)
                                .color(Color32::WHITE),
                        )
                        .wrap(),
                    );
                }
            });
        }
        StatusKind::Unsupported => {
            ui.centered_and_justified(|ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("This status update isn't supported here yet.")
                            .color(fg.gamma_multiply(0.85)),
                    )
                    .wrap(),
                );
            });
        }
    }
}

fn empty_pane(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let rect = ui.available_rect_before_wrap();
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.vertical_centered(|ui| {
            let pad_top = ((rect.height() - 180.0) * 0.5).max(24.0);
            ui.add_space(pad_top);
            theme::icon(ui, Icon::Status, 44.0, palette.dim);
            ui.add_space(12.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new("Share and view status updates")
                        .font(theme::semibold(theme::TEXT_SECTION))
                        .color(palette.text),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Select a contact on the left to view their stories, or add your own.",
                    )
                    .size(theme::TEXT_BODY)
                    .color(palette.secondary),
                )
                .wrap(),
            );
            ui.add_space(18.0);
            let btn_w = 124.0;
            let gap = 10.0;
            let pair_w: f32 = btn_w * 2.0 + gap;
            let row_w = pair_w.min(ui.available_width());
            ui.allocate_ui_with_layout(
                vec2(row_w, 36.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let text_btn = egui::Button::new(
                        egui::RichText::new("Text status")
                            .color(palette.on_accent)
                            .strong(),
                    )
                    .fill(palette.accent_fill)
                    .corner_radius(CornerRadius::same(theme::RADIUS))
                    .min_size(vec2(btn_w, 34.0));
                    if ui.add(text_btn).clicked() {
                        app.actions.push(Action::OpenTextStatusComposer);
                    }
                    ui.add_space(gap);
                    let photo_btn = egui::Button::new(
                        egui::RichText::new("Photo status").color(palette.text),
                    )
                    .fill(palette.surface)
                    .stroke(Stroke::new(1.0, palette.outline))
                    .corner_radius(CornerRadius::same(theme::RADIUS))
                    .min_size(vec2(btn_w, 34.0));
                    if ui.add(photo_btn).clicked() {
                        app.actions.push(Action::PickStatusImage);
                    }
                },
            );
        });
    });
}

/// High-contrast mode switch pill used in the status composer top bar.
fn mode_pill(ui: &mut egui::Ui, label: &str, active: bool, fg: Color32) -> bool {
    let is_light_fg = fg == Color32::WHITE;
    let (fill, text_color) = if active {
        if is_light_fg {
            (Color32::from_rgba_unmultiplied(255, 255, 255, 235), Color32::from_rgb(20, 22, 26))
        } else {
            (Color32::from_rgba_unmultiplied(20, 22, 26, 220), Color32::WHITE)
        }
    } else {
        (Color32::from_rgba_unmultiplied(0, 0, 0, 60), fg.gamma_multiply(0.9))
    };
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(theme::TEXT_CONTROL)
            .color(text_color)
            .strong(),
    )
    .fill(fill)
    .corner_radius(CornerRadius::same(theme::RADIUS))
    .min_size(vec2(58.0, 28.0));
    ui.add(btn).clicked()
}

/// Central composer card for posting a new Text or Photo status update.
fn composer(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    let Some(mut draft) = app.status_compose.clone() else {
        return;
    };
    let privacy = app.status_privacy.clone();
    let can_post_privacy = privacy.can_post();
    let editable = !draft.sending;

    let rect = ui.available_rect_before_wrap();
    let preview_bg = match draft.mode {
        StatusComposeMode::Text => color_from_argb(draft.background_argb()),
        StatusComposeMode::Image => DARK_STAGE,
    };
    let fg = contrast_fg(preview_bg);
    let fg_soft = fg.gamma_multiply(0.8);
    ui.painter().rect_filled(rect, 0.0, preview_bg);

    // Top bar: close, mode switch, and color/font controls (wraps cleanly when narrow).
    let top_bar = Rect::from_min_size(
        pos2(rect.left() + 20.0, rect.top() + 18.0),
        vec2((rect.width() - 40.0).max(0.0), 64.0),
    );
    let mut close = false;
    let mut pick_photo = false;
    let mut top_bottom = top_bar.top() + 40.0;
    ui.scope_builder(egui::UiBuilder::new().max_rect(top_bar), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(editable, |ui| {
                if theme::icon_button(ui, Icon::X, 18.0, fg_soft, fg, "Cancel").clicked() {
                    close = true;
                }
                ui.add_space(6.0);
                if mode_pill(ui, "Text", draft.mode == StatusComposeMode::Text, fg) {
                    draft.mode = StatusComposeMode::Text;
                    draft.error = None;
                }
                ui.add_space(4.0);
                if mode_pill(ui, "Photo", draft.mode == StatusComposeMode::Image, fg) {
                    draft.mode = StatusComposeMode::Image;
                    draft.error = None;
                    if draft.image_path.is_none() {
                        pick_photo = true;
                    }
                }
                ui.add_space(12.0);
                if draft.mode == StatusComposeMode::Text {
                    for (idx, &argb) in TEXT_BACKGROUNDS.iter().enumerate() {
                        let (swatch, resp) =
                            ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        let active = idx == draft.background_index % TEXT_BACKGROUNDS.len();
                        ui.painter()
                            .circle_filled(swatch.center(), 8.5, color_from_argb(argb));
                        ui.painter().circle_stroke(
                            swatch.center(),
                            if active { 10.0 } else { 8.5 },
                            Stroke::new(
                                if active { 2.2 } else { 1.4 },
                                if active { fg } else { fg.gamma_multiply(0.68) },
                            ),
                        );
                        if resp.clicked() {
                            draft.background_index = idx;
                        }
                    }
                    ui.add_space(6.0);
                    let font_btn =
                        egui::Button::new(egui::RichText::new(draft.font.label()).color(Color32::WHITE))
                            .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 95))
                            .corner_radius(CornerRadius::same(theme::RADIUS));
                    if ui.add(font_btn).clicked() {
                        draft.cycle_font();
                    }
                } else {
                    let change_btn =
                        egui::Button::new(egui::RichText::new("Choose photo…").color(Color32::WHITE))
                            .fill(Color32::from_rgba_unmultiplied(0, 0, 0, 115))
                            .stroke(Stroke::new(
                                1.0,
                                Color32::from_rgba_unmultiplied(255, 255, 255, 70),
                            ))
                            .corner_radius(CornerRadius::same(theme::RADIUS));
                    if ui.add(change_btn).clicked() {
                        pick_photo = true;
                    }
                }
            });
        });
        top_bottom = ui.min_rect().bottom().max(top_bar.top() + 40.0);
    });

    // Reserve footer space dynamically based on whether an error is displayed.
    let foot_h = if draft.error.is_some() { 90.0 } else { 66.0 };
    let foot_rect = Rect::from_min_max(
        pos2(rect.left() + 20.0, rect.bottom() - foot_h + 8.0),
        pos2(rect.right() - 20.0, rect.bottom() - 14.0),
    );

    // Main canvas with scrolling so long text never clips over top/bottom bars.
    let body_rect = Rect::from_min_max(
        pos2(rect.left() + 36.0, top_bottom + 14.0),
        pos2(rect.right() - 36.0, foot_rect.top() - 16.0),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(body_rect), |ui| {
        ui.add_enabled_ui(editable, |ui| match draft.mode {
            StatusComposeMode::Text => {
                egui::ScrollArea::vertical()
                    .id_salt("status-compose-text-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let width = body_rect.width().min(620.0);
                        let lines = draft.text.lines().count().max(1) as f32;
                        let est_h = (lines * 36.0 + 16.0).min(body_rect.height());
                        let top_pad = ((body_rect.height() - est_h) * 0.5).max(0.0);
                        ui.add_space(top_pad);
                        ui.vertical_centered(|ui| {
                            let edit = egui::TextEdit::multiline(&mut draft.text)
                                .hint_text(
                                    egui::RichText::new("Type a status")
                                        .font(draft.font.font_id(28.0))
                                        .color(fg.gamma_multiply(0.55)),
                                )
                                .font(draft.font.font_id(28.0))
                                .text_color(fg)
                                .frame(Frame::NONE)
                                .horizontal_align(Align::Center)
                                .desired_width(width);
                            ui.add(edit);
                        });
                    });
            }
            StatusComposeMode::Image => {
                egui::ScrollArea::vertical()
                    .id_salt("status-compose-image-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let max_img = vec2(
                                body_rect.width().max(120.0),
                                (body_rect.height() - 56.0).max(120.0),
                            );
                            if let Some(path) = draft.image_path.as_ref().filter(|p| p.exists()) {
                                ui.add(
                                    egui::Image::from_uri(crate::util::image_uri(path))
                                        .max_size(max_img)
                                        .maintain_aspect_ratio(true)
                                        .corner_radius(CornerRadius::same(12)),
                                );
                            } else {
                                ui.add_space(40.0);
                                let choose = egui::Button::new(
                                    egui::RichText::new("Choose a photo…").color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 36))
                                .stroke(Stroke::new(
                                    1.0,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 90),
                                ))
                                .min_size(vec2(160.0, 38.0))
                                .corner_radius(CornerRadius::same(theme::RADIUS));
                                if ui.add(choose).clicked() {
                                    pick_photo = true;
                                }
                            }
                            ui.add_space(12.0);
                            Frame::new()
                                .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 24))
                                .stroke(Stroke::new(
                                    1.0,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 65),
                                ))
                                .corner_radius(CornerRadius::same(theme::RADIUS))
                                .inner_margin(Margin::symmetric(12, 6))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut draft.caption)
                                            .hint_text(
                                                egui::RichText::new("Add a caption…").color(
                                                    Color32::from_rgba_unmultiplied(
                                                        255, 255, 255, 160,
                                                    ),
                                                ),
                                            )
                                            .text_color(Color32::WHITE)
                                            .frame(Frame::NONE)
                                            .desired_width(body_rect.width().min(460.0)),
                                    );
                                });
                        });
                    });
            }
        });
    });

    // Bottom bar: constrained privacy/error text + Post button.
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(rect.left(), foot_rect.top() - 8.0), rect.max),
        0.0,
        Color32::from_rgba_unmultiplied(0, 0, 0, 120),
    );
    let mut submit = false;
    let text_w = (foot_rect.width() - 116.0).max(80.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(foot_rect), |ui| {
        ui.horizontal_centered(|ui| {
            ui.allocate_ui_with_layout(
                vec2(text_w, foot_rect.height()),
                Layout::left_to_right(Align::Center),
                |ui| {
                    if let Some(err) = &draft.error {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(privacy.label())
                                        .size(theme::TEXT_CAPTION)
                                        .color(Color32::from_rgba_unmultiplied(255, 255, 255, 225)),
                                )
                                .wrap(),
                            );
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(err)
                                        .size(theme::TEXT_CAPTION)
                                        .color(palette.warning),
                                )
                                .wrap(),
                            );
                        });
                    } else {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(privacy.label())
                                    .size(theme::TEXT_CAPTION)
                                    .color(Color32::from_rgba_unmultiplied(255, 255, 255, 225)),
                            )
                            .wrap(),
                        );
                    }
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let enabled = draft.can_submit() && can_post_privacy;
                let label = if draft.sending { "Posting…" } else { "Post" };
                let btn = egui::Button::new(
                    egui::RichText::new(label)
                        .color(if enabled {
                            palette.on_accent
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 130)
                        })
                        .strong(),
                )
                .fill(if enabled {
                    palette.accent_fill
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 45)
                })
                .corner_radius(CornerRadius::same(theme::RADIUS))
                .min_size(vec2(96.0, 34.0));
                if ui.add_enabled(enabled, btn).clicked() {
                    submit = true;
                }
            });
        });
    });

    app.status_compose = Some(draft);
    if close {
        app.actions.push(Action::CloseStatusComposer);
    } else if pick_photo {
        app.actions.push(Action::PickStatusImage);
    } else if submit {
        app.actions.push(Action::SubmitStatus);
    }
}
