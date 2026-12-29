//! What only the Messages style draws around its balloons, placed as Messages
//! on the Mac places it: the line that says when messages began, the message
//! a reply answers in an outlined balloon of its own, the sender's name over
//! their balloon, reactions as discs over its top corner, and the typing
//! balloon.
//!
//! Lengths are Messages' points at its 13 pt text, measured on Apple's macOS
//! 27 screenshots, times [`widgets::MESSAGES_SCALE`] for the text size here.

use super::*;

/// `points` of Messages at its own text size, at ours.
const fn mac(points: f32) -> f32 {
    points * widgets::MESSAGES_SCALE
}

/// The diameter of a reaction's disc.
const TAPBACK: f32 = mac(28.0);
/// How far a disc's top stands above its balloon.
const TAPBACK_ABOVE: f32 = mac(22.05);
/// How far a disc reaches past its balloon's side.
const TAPBACK_BESIDE: f32 = mac(11.8);
/// The room a balloon with reactions leaves above it for their discs.
const TAPBACK_ROOM: f32 = mac(27.4);
/// The ring of the chat's colour around a disc and its two dots, which cuts
/// them out of the balloon beneath.
const TAPBACK_RIM: f32 = mac(0.5);
/// The two dots trailing from a disc, away from the balloon: each one's
/// centre from the disc's, across and down, then its diameter.
const TAPBACK_DOTS: [(f32, f32, f32); 2] = [
    (mac(9.04), mac(12.42), mac(8.04)),
    (mac(14.22), mac(19.05), mac(4.0)),
];
/// How far each further reaction's disc shows from behind the one before it,
/// and how many show at most.
const TAPBACK_STACK: (f32, usize) = (mac(2.8), 2);
/// How large a reaction's emoji is on its disc.
const TAPBACK_EMOJI: f32 = mac(15.0);

/// Room around the words of a quoted message, beside and above them.
const QUOTE_PAD: Vec2 = vec2(mac(8.0), mac(7.0));
/// Rows of text a quoted message shows.
const QUOTE_ROWS: usize = 2;
/// A quoted photo beside its caption: its side, its corner radius and the
/// room between it and the words.
const QUOTE_THUMB: (f32, f32, f32) = (mac(28.0), mac(5.0), mac(6.0));
/// The most room a quoted photo without a caption takes, and the least of
/// its shorter side.
const QUOTE_PHOTO: Vec2 = vec2(mac(100.0), mac(76.0));
const QUOTE_PHOTO_MIN: f32 = mac(32.0);
/// Between a quoted message's tail and what stands under it.
const QUOTE_GAP: f32 = mac(1.5);
/// The line that ties a reply to the message it answers: its width, how far
/// beside the balloons it runs, and how round it turns.
const THREAD_WIDTH: f32 = mac(2.0);
const THREAD_BESIDE: f32 = mac(8.0);
const THREAD_TURN: f32 = mac(11.0);
/// The picture of a quoted person, beside their words in a group.
const QUOTE_AVATAR: f32 = mac(16.0);

/// How far a sender's name starts in from their balloon's side.
const NAME_INSET: f32 = mac(12.0);
/// How far the words under a balloon stand in from its side, past its tail,
/// and how far below it.
pub(super) const STATUS_INSET: f32 = mac(15.9);
pub(super) const STATUS_DROP: f32 = mac(4.0);

/// A typing balloon's width for its height, and its dots: how many, their
/// diameter and the distance between two centres.
const TYPING_ASPECT: f32 = 44.0 / 27.0;
const TYPING_DOT: f32 = mac(8.0);
const TYPING_PITCH: f32 = mac(12.0);
/// How long a typing dot's brightening takes to come round, and how much
/// later each dot's is than the one before it.
const TYPING_LOOP: f64 = 1.2;
const TYPING_STAGGER: f64 = 0.2;

/// How large a message of one emoji is drawn, and one of two or three: 72
/// and 48 points on the Mac.
pub(super) const MESSAGES_EMOJI: [f32; 2] = [mac(72.0), mac(48.0)];

/// Whether the message `message` answers stands over its balloon, in a
/// balloon of its own, rather than inside it.
pub(super) fn quote_above(palette: &Palette, message: &Message) -> bool {
    palette.bubbles == theme::BubbleStyle::Messages && message.quoted.is_some()
}

/// Whether `message` draws the message it answers inside its bubble.
pub(super) fn quote_inside(palette: &Palette, message: &Message) -> bool {
    message.quoted.is_some() && !quote_above(palette, message)
}

/// The line that says when the messages under it began: plain centred text,
/// the day in semibold and the time after it in regular. With every bubble
/// saying its own time the day stands alone.
pub(super) fn separator(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    timestamp: i64,
    with_time: bool,
) {
    ui.add_space(theme::SPACE_M);
    ui.vertical_centered(|ui| {
        let day = if with_time {
            crate::util::separator_day(locale, timestamp)
        } else {
            crate::util::day_label(locale, timestamp)
        };
        let time = with_time.then(|| crate::util::clock(timestamp));
        let bold = theme::semibold(theme::TEXT_CAPTION);
        // Right-to-left script is put in order a line at a time, so a day
        // written in it keeps one weight.
        let rtl = crate::bidi::message_rtl(&day);
        if rtl || time.is_none() {
            let stamp = match time {
                Some(time) => format!("{day} {time}"),
                None => day,
            };
            widgets::rich_text(ui, &stamp, bold, palette.secondary);
            return;
        }
        let mut job = egui::text::LayoutJob::default();
        job.append(&day, 0.0, egui::TextFormat::simple(bold, palette.secondary));
        job.append(
            &format!(" {}", time.unwrap_or_default()),
            0.0,
            egui::TextFormat::simple(theme::regular(theme::TEXT_CAPTION), palette.secondary),
        );
        ui.add(egui::Label::new(job).selectable(false));
    });
    ui.add_space(theme::SPACE_XS);
}

/// Where the message a reply answers was drawn, for the line between them.
#[derive(Clone, Copy, Debug)]
pub(super) struct QuotedBalloon {
    rect: Rect,
    /// Whether it stands on the right, as our own do.
    right: bool,
    /// Whether its sender's picture stands beside it.
    pictured: bool,
    /// The top of the sender's name when it stands between this and the
    /// reply, so the line stops at it rather than running through it.
    name: Option<f32>,
}

/// Draws what stands above a balloon: the message it answers, who wrote it,
/// and the room its reactions' discs rise into. `members` are the row's
/// messages, more than one in an album.
pub(super) fn above_balloon(
    ui: &mut egui::Ui,
    view: &View<'_>,
    members: &[Message],
    show_sender: bool,
    actions: &mut Vec<Action>,
) -> Option<QuotedBalloon> {
    let message = members.first()?;
    let mut last: Option<(&str, QuotedBalloon)> = None;
    for member in members {
        // An album's items answer the same message as a rule: it shows once.
        if let Some(quoted) = &member.quoted
            && last.is_none_or(|(id, _)| id != quoted.id)
        {
            let balloon = quoted_balloon(ui, view, member, quoted, actions);
            last = Some((quoted.id.as_str(), balloon));
        }
    }
    if show_sender && view.chat.is_group() {
        if let Some((_, balloon)) = &mut last {
            balloon.name = Some(ui.cursor().top());
        }
        let name = (view.names_or)(&message.sender, message.sender_name.as_deref());
        let tag = view
            .chat
            .member_tag(&message.sender)
            .map(crate::group_admin::sanitize_member_tag_display)
            .filter(|tag| !tag.is_empty());
        let response = ui
            .horizontal(|ui| {
                ui.add_space(NAME_INSET);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    widgets::rich_text(
                        ui,
                        &name,
                        theme::regular(theme::TEXT_MICRO),
                        view.chat_palette.secondary,
                    );
                    if let Some(tag) = &tag {
                        widgets::rich_text(
                            ui,
                            tag,
                            theme::regular(theme::TEXT_MICRO),
                            view.chat_palette.dim,
                        );
                    }
                })
                .response
            })
            .inner;
        let response = ui
            .interact(
                // Past the small text, so it is as easy to hit as a larger one.
                response.rect.expand2(vec2(theme::SPACE_XS, 2.0)),
                ui.id().with(("sender", &message.id)),
                Sense::CLICK,
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            actions.push(Action::OpenInfo(message.sender.clone()));
        }
    }
    let room = reaction_room(
        ui.ctx(),
        &view.chat.id,
        &message.id,
        members.iter().any(|member| !member.reactions.is_empty()),
        crate::motion::reduced(ui.ctx()),
    );
    if room > 0.0 {
        ui.add_space(TAPBACK_ROOM * room);
    }
    last.map(|(_, balloon)| balloon)
}

/// The message a reply answers, in a small outlined balloon on its sender's
/// side of the chat: its words, a photo beside its caption, or the photo
/// alone. A click goes to it.
fn quoted_balloon(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    quoted: &crate::model::Quoted,
    actions: &mut Vec<Action>,
) -> QuotedBalloon {
    let palette = view.chat_palette;
    let mine = view.me == Some(quoted.sender.as_str());
    let right = mine && !view.own_left;
    let who = quoted_name(view, quoted);
    let original = quoted_original(view, quoted);
    let picture = quoted_picture(view, quoted);
    let summary = markup::plain(
        &quoted.summary_in(view.locale),
        &quote_mentions(view, quoted),
    );
    // Beside its photo the label ("Photo") says nothing the photo does not.
    let words = match picture {
        Some(_) => quoted.caption().unwrap_or_default().to_owned(),
        None => summary.clone(),
    };
    let available = ui.available_width();
    // In a group our own row has no pictures beside it, so someone else's
    // words start where their balloons do.
    let pictures = shows_sender_pictures(view.chat);
    let lead = if !right && pictures && view.on_right(message) {
        SENDER_AVATAR + theme::SPACE_S
    } else {
        0.0
    };
    let widest = own_bubble_width(&palette, available - lead).max(0.0);
    let (ink, edge) = if mine {
        let blue = theme::readable_on(palette.chat, palette.accent, palette.text, 4.5);
        (blue, palette.accent)
    } else {
        (palette.secondary, thread_colour(&palette))
    };
    let alone = picture.is_some() && words.is_empty();
    let (thumb, _, thumb_gap) = QUOTE_THUMB;
    let beside = if picture.is_some() && !alone {
        thumb + thumb_gap
    } else {
        0.0
    };
    let line = widgets::line(
        ui,
        &words,
        theme::regular(theme::TEXT_MICRO),
        ink,
        (widest - 2.0 * QUOTE_PAD.x - beside).max(1.0),
        QUOTE_ROWS,
    );
    let size = if alone {
        quoted_photo_size(original)
    } else {
        let height = if beside > 0.0 {
            line.size().y.max(thumb)
        } else {
            line.size().y
        } + 2.0 * QUOTE_PAD.y;
        // Never narrower than it is tall, so its ends stay round.
        vec2(
            (line.size().x + beside + 2.0 * QUOTE_PAD.x).max(height * 1.25),
            height,
        )
    };
    let (strip, _) = ui.allocate_exact_size(vec2(available, size.y), Sense::hover());
    let left = if right {
        strip.right() - size.x
    } else {
        strip.left() + lead
    };
    let rect = Rect::from_min_size(pos2(left, strip.top()), size);
    ui.add_space(widgets::MESSAGES_TAIL_DROP + QUOTE_GAP);
    let pictured = pictures && !mine && !right;
    if ui.is_rect_visible(rect.expand(widgets::MESSAGES_TAIL_DROP)) {
        if let Some(bytes) = picture {
            let slot = if alone {
                rect
            } else {
                Rect::from_center_size(
                    pos2(rect.left() + QUOTE_PAD.x + thumb / 2.0, rect.center().y),
                    Vec2::splat(thumb),
                )
            };
            let radius = if alone {
                f32::from(theme::RADIUS_CONTROL)
            } else {
                QUOTE_THUMB.1
            };
            paint_quoted_picture(ui, view, quoted, bytes, slot, CornerRadius::from(radius));
        }
        if !alone {
            let side = if right {
                widgets::Side::Right
            } else {
                widgets::Side::Left
            };
            let outline = widgets::messages_balloon(rect, Some(side), widgets::MESSAGES_SCALE);
            ui.painter()
                .add(egui::Shape::closed_line(outline, Stroke::new(1.0, edge)));
            let at = pos2(
                rect.left() + QUOTE_PAD.x + beside,
                rect.center().y - line.size().y / 2.0,
            );
            line.paint(ui, at, ink);
        }
        if pictured {
            let avatar = Rect::from_center_size(
                pos2(
                    rect.left() - theme::SPACE_S - SENDER_AVATAR / 2.0,
                    rect.bottom() - QUOTE_AVATAR / 2.0,
                ),
                Vec2::splat(QUOTE_AVATAR),
            );
            widgets::paint_avatar(
                ui,
                &palette,
                avatar,
                who.trim_start_matches('~'),
                &quoted.sender,
                view.avatars
                    .get(&quoted.sender)
                    .and_then(|picture| picture.as_deref()),
            );
        }
    }
    ui.ctx().data_mut(|data| {
        data.insert_temp(bubble_id(&view.chat.id, &message.id).with("quote"), rect);
    });
    let response = ui
        .interact(
            rect,
            ui.id().with(("quote", &message.id, &quoted.id)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        // The side says whose it is in a chat of two; its name is here for
        // a group and for a screen reader.
        .on_hover_text(&who);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("{who}: {summary}"),
        )
    });
    if response.clicked() {
        follow_quote(quoted, actions);
    }
    QuotedBalloon {
        rect,
        right,
        pictured,
        name: None,
    }
}

/// How large a quoted photo without a caption is drawn: whole, in the shape
/// it has, within [`QUOTE_PHOTO`].
fn quoted_photo_size(original: Option<&Message>) -> Vec2 {
    let native = original
        .and_then(|original| match &original.content {
            Content::Image { media, .. } | Content::Video { media, .. } => {
                Some(vec2(media.width? as f32, media.height? as f32))
            }
            _ => None,
        })
        .filter(|size| size.x > 0.0 && size.y > 0.0)
        .unwrap_or(QUOTE_PHOTO);
    let scale = (QUOTE_PHOTO.x / native.x).min(QUOTE_PHOTO.y / native.y);
    // A panorama keeps enough height to be told, cropped at its ends.
    (native * scale).max(Vec2::splat(QUOTE_PHOTO_MIN))
}

/// The grey of a quoted balloon's edge and of the line from it.
fn thread_colour(palette: &Palette) -> Color32 {
    // Solid, so the line's round end does not show through the line.
    theme::blend(
        palette.chat,
        palette.text,
        if palette.dark { 0.28 } else { 0.2 },
    )
}

/// Draws the line from a quoted message to the reply under it, whose tail
/// hangs `drop` below it.
pub(super) fn thread_line(
    ui: &egui::Ui,
    palette: &Palette,
    quoted: QuotedBalloon,
    reply: Rect,
    drop: f32,
    right: bool,
) {
    let points = thread_points(quoted, reply, drop, right);
    if points.is_empty() || !ui.is_rect_visible(Rect::from_points(&points).expand(THREAD_WIDTH)) {
        return;
    }
    let colour = thread_colour(palette);
    let painter = ui.painter();
    for end in [points.first(), points.last()].into_iter().flatten() {
        painter.circle_filled(*end, THREAD_WIDTH / 2.0, colour);
    }
    painter.add(egui::Shape::line(points, Stroke::new(THREAD_WIDTH, colour)));
}

/// Where the line from a quoted message to the reply under it runs: beside
/// the balloons when both stand on one side, else across from the quoted one
/// and down to the reply's end of the chat. Empty when there is no room.
fn thread_points(quoted: QuotedBalloon, reply: Rect, drop: f32, right: bool) -> Vec<egui::Pos2> {
    let from = quoted.rect;
    if quoted.right == right {
        let (x, top, bottom) = if quoted.pictured {
            // Between the two pictures, small and full size.
            (
                from.left() - theme::SPACE_S - SENDER_AVATAR / 2.0,
                from.bottom() + theme::SPACE_XS,
                reply.bottom() + drop - SENDER_AVATAR - theme::SPACE_XS,
            )
        } else if right {
            (
                from.right() + THREAD_BESIDE,
                from.center().y,
                reply.center().y,
            )
        } else {
            (
                from.left() - THREAD_BESIDE,
                from.center().y,
                reply.center().y,
            )
        };
        if bottom - top < THREAD_WIDTH {
            return Vec::new();
        }
        vec![pos2(x, top), pos2(x, bottom)]
    } else {
        // Into the reply a tail's length in from its outer side.
        let inset = (reply.width() / 2.0).min(mac(24.0));
        let (start, end) = if right {
            (from.right() + THREAD_BESIDE, reply.right() - inset)
        } else {
            (from.left() - THREAD_BESIDE, reply.left() + inset)
        };
        let way = if right { 1.0 } else { -1.0 };
        let (top, bottom) = (from.center().y, quoted.name.unwrap_or(reply.top()) - 1.0);
        let turn = THREAD_TURN.min(bottom - top).min((end - start) * way);
        if turn <= THREAD_WIDTH {
            return Vec::new();
        }
        let mut points = vec![pos2(start, top)];
        let centre = pos2(end - way * turn, top + turn);
        points.extend((0..=8).map(|step| {
            let angle = std::f32::consts::FRAC_PI_2 * step as f32 / 8.0;
            centre + vec2(way * angle.sin(), -angle.cos()) * turn
        }));
        points.push(pos2(end, bottom));
        points
    }
}

/// Where the disc of a row's reactions hangs: over the top corner of the
/// balloon's far side, the left of one of ours and the right of another's.
/// An album's items have a disc each, from that corner inwards; `bounds` is
/// the width a wide balloon's disc keeps within.
pub(super) fn tapback_rect(balloon: Rect, right: bool, index: usize, bounds: egui::Rangef) -> Rect {
    let out = TAPBACK_BESIDE - index as f32 * (TAPBACK + theme::SPACE_XS);
    let x = if right {
        (balloon.left() - out).max(bounds.min)
    } else {
        (balloon.right() + out).min(bounds.max) - TAPBACK
    };
    Rect::from_min_size(pos2(x, balloon.top() - TAPBACK_ABOVE), Vec2::splat(TAPBACK))
}

/// Paints a message's reactions on `disc`: the first of `emoji` on a disc
/// with two dots trailing from it, in the accent when one is our own, and
/// the edges of the others' discs behind it.
pub(super) fn paint_tapback(
    ui: &egui::Ui,
    palette: &Palette,
    disc: Rect,
    right: bool,
    emoji: &[&str],
    mine: bool,
) {
    let Some(front) = emoji.first() else {
        return;
    };
    let fill = if mine {
        palette.accent_fill
    } else {
        palette.bubble_in
    };
    let centre = disc.center();
    let radius = disc.width() / 2.0;
    // Away from the balloon, which lies under the disc's other side.
    let away = if right { -1.0 } else { 1.0 };
    let painter = ui.painter();
    let cut_out = |centre: egui::Pos2, radius: f32, fill: Color32| {
        painter.circle_filled(centre, radius + TAPBACK_RIM, palette.chat);
        painter.circle_filled(centre, radius, fill);
    };
    let (step, most) = TAPBACK_STACK;
    for behind in (1..=most.min(emoji.len() - 1)).rev() {
        cut_out(
            centre - vec2(away * step * behind as f32, 0.0),
            radius,
            palette.bubble_in,
        );
    }
    for (across, down, diameter) in TAPBACK_DOTS {
        cut_out(centre + vec2(away * across, down), diameter / 2.0, fill);
    }
    cut_out(centre, radius, fill);
    let line = widgets::line(
        ui,
        front,
        theme::regular(TAPBACK_EMOJI),
        palette.text,
        disc.width(),
        1,
    );
    line.paint(ui, centre - line.size() / 2.0, palette.text);
}

/// How large the typing balloon is, as tall as the one-line balloon it turns
/// into.
pub(super) fn typing_balloon_size(height: f32) -> Vec2 {
    vec2(height * TYPING_ASPECT, height)
}

/// The typing balloon's shape: a capsule, with two dots trailing from its
/// bottom corner in place of a tail.
pub(super) fn typing_balloon(balloon: Rect, fill: Color32) -> egui::Shape {
    let corner = balloon.left_bottom();
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(balloon, balloon.height() / 2.0, fill),
        egui::Shape::circle_filled(corner + vec2(mac(4.6), -mac(3.2)), mac(4.0), fill),
        egui::Shape::circle_filled(corner + vec2(-mac(1.8), mac(1.8)), mac(2.0), fill),
    ])
}

/// The room the typing dots take.
pub(super) const TYPING_BALLOON_DOTS: Vec2 = vec2(2.0 * TYPING_PITCH + TYPING_DOT, TYPING_DOT);

/// The typing dots at `time`, each brightening in turn where it stands.
pub(super) fn typing_balloon_dots(ui: &egui::Ui, palette: &Palette, rect: Rect, time: f64) {
    for index in 0..3 {
        let turn = (time - f64::from(index) * TYPING_STAGGER) / TYPING_LOOP;
        let bright = 0.5 - 0.5 * (turn * std::f64::consts::TAU).cos() as f32;
        ui.painter().circle_filled(
            pos2(
                rect.left() + TYPING_DOT / 2.0 + TYPING_PITCH * index as f32,
                rect.center().y,
            ),
            TYPING_DOT / 2.0,
            palette.secondary.gamma_multiply(0.35 + 0.5 * bright),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::media;
    use super::*;

    const BALLOON: Rect = Rect {
        min: pos2(300.0, 200.0),
        max: pos2(500.0, 233.0),
    };
    const BOUNDS: egui::Rangef = egui::Rangef {
        min: 0.0,
        max: 800.0,
    };

    /// A disc sits over the top corner of the side away from its sender's
    /// edge of the chat, higher than the balloon and past its side.
    #[test]
    fn a_reaction_sits_over_the_balloons_far_top_corner() {
        for right in [false, true] {
            let disc = tapback_rect(BALLOON, right, 0, BOUNDS);
            let corner = if right {
                BALLOON.left_top()
            } else {
                BALLOON.right_top()
            };
            assert!(disc.contains(corner), "{right}: {disc:?}");
            assert!(BALLOON.top() - disc.top() > TAPBACK / 2.0);
            // The balloon makes room for all of it, dots included.
            assert!(BALLOON.top() - disc.top() < TAPBACK_ROOM);
        }
    }

    /// An album's discs stand side by side from that corner inwards, and a
    /// balloon across the whole chat keeps its disc in view.
    #[test]
    fn reactions_stay_apart_and_in_view() {
        for right in [false, true] {
            let first = tapback_rect(BALLOON, right, 0, BOUNDS);
            let second = tapback_rect(BALLOON, right, 1, BOUNDS);
            assert!(!first.intersects(second));
            assert!((second.center().x - BALLOON.center().x).abs() < BALLOON.width() / 2.0);
            let wide = Rect::from_x_y_ranges(BOUNDS, BALLOON.y_range());
            let disc = tapback_rect(wide, right, 0, BOUNDS);
            assert!(BOUNDS.contains(disc.left()) && BOUNDS.contains(disc.right()));
        }
    }

    /// Only the Messages style takes a quote out of the bubble.
    #[test]
    fn only_messages_stands_the_quote_over_the_balloon() {
        let mut reply = crate::archive::tests::message("1@s.whatsapp.net", "m", 0, true);
        for palette in [Palette::messages(), Palette::dark()] {
            assert!(!quote_above(&palette, &reply) && !quote_inside(&palette, &reply));
        }
        reply.quoted = Some(crate::model::Quoted {
            chat: None,
            id: "q".into(),
            sender: "1@s.whatsapp.net".into(),
            sender_name: None,
            summary: "hi".into(),
            labelled: Some(false),
            mentions: Vec::new(),
        });
        assert!(quote_above(&Palette::messages(), &reply));
        assert!(!quote_inside(&Palette::messages(), &reply));
        for palette in [Palette::dark(), Palette::nothing_dark(), Palette::light()] {
            assert!(quote_inside(&palette, &reply) && !quote_above(&palette, &reply));
        }
    }

    /// The line to a reply across the chat reaches the reply however far
    /// down its reactions push it, and stops at a name in between.
    #[test]
    fn the_thread_line_reaches_the_reply() {
        let quote = Rect::from_min_size(pos2(40.0, 100.0), vec2(120.0, 30.0));
        for right in [false, true] {
            let mirror = |rect: Rect| {
                if right {
                    rect
                } else {
                    Rect::from_x_y_ranges(
                        800.0 - rect.right()..=800.0 - rect.left(),
                        rect.y_range(),
                    )
                }
            };
            let reply = mirror(BALLOON.translate(vec2(250.0, TAPBACK_ROOM)));
            let quoted = QuotedBalloon {
                rect: mirror(quote),
                right: !right,
                pictured: false,
                name: None,
            };
            let end = *thread_points(quoted, reply, 0.0, right).last().unwrap();
            assert!((end.y - reply.top()).abs() < 2.0, "{end:?} {reply:?}");
            assert!(reply.x_range().contains(end.x));
            let named = QuotedBalloon {
                name: Some(reply.top() - 20.0),
                ..quoted
            };
            let end = *thread_points(named, reply, 0.0, right).last().unwrap();
            assert!((end.y - (reply.top() - 20.0)).abs() < 2.0);
        }
    }

    /// A quoted photo keeps its shape within its room, and a very wide or
    /// tall one is still large enough to tell.
    #[test]
    fn a_quoted_photo_keeps_its_shape() {
        let photo = |width, height| {
            let mut message = crate::archive::tests::message("1@s.whatsapp.net", "p", 0, false);
            message.content = Content::Image {
                caption: None,
                media: media(Some(width), Some(height)),
                motion: None,
            };
            quoted_photo_size(Some(&message))
        };
        for (width, height) in [(1600, 900), (900, 1600), (40, 30)] {
            let size = photo(width, height);
            assert!(size.x <= QUOTE_PHOTO.x + 0.01 && size.y <= QUOTE_PHOTO.y + 0.01);
            let shape = width as f32 / height as f32;
            assert!((size.x / size.y - shape).abs() < 0.01, "{size:?}");
        }
        assert_eq!(photo(8000, 400).y, QUOTE_PHOTO_MIN);
        assert_eq!(quoted_photo_size(None), QUOTE_PHOTO);
    }
}
