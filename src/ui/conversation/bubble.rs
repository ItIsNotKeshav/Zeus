//! Zeus's own parts of a message's bubble: arrival, status motion and inline editing.

use super::*;

/// Two fingers swiped across a message the way Settings give a reply: the
/// row follows them with a rubber band while a reply icon grows in the space
/// it leaves, and letting go past the threshold starts the reply. Short of
/// it the row eases back.
pub(super) fn swipe_to_reply(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    start: egui::layers::ShapeIdx,
    rect: Rect,
    actions: &mut Vec<Action>,
) {
    use crate::settings::{SwipeAction, SwipeSlot};
    let ctx = ui.ctx().clone();
    let clip = ui.clip_rect();
    let area = Rect::from_x_y_ranges(clip.x_range(), rect.expand2(vec2(0.0, 4.0)).y_range());
    let pull = crate::ui::swipe::over(&ctx, area);
    let reply = |right| {
        (view.swipes.get(SwipeSlot::of(true, right)) == SwipeAction::Reply && view.chat.can_send())
            .then_some(Icon::Reply)
    };
    if let Some(pull) = pull
        && pull.fired
        && reply(pull.right).is_some()
    {
        actions.push(Action::Reply(message.id.clone()));
    }
    let lane = Rect::from_x_y_ranges(
        (rect.left() - 12.0).max(clip.left())..=(rect.right() + 12.0).min(clip.right()),
        rect.y_range(),
    );
    let id = bubble_id(&view.chat.id, &message.id);
    let pulled = crate::ui::swipe::slide_row(
        ui,
        id.with("swipe"),
        start,
        lane,
        pull,
        reply,
        &view.chat_palette,
    );
    // The hover buttons would ride along into the badge's space.
    ctx.data_mut(|data| data.insert_temp(id.with("swiping"), pulled > 0.0));
}

/// A sideways swipe across the open chat whose action is on the whole chat
/// (a reply is the message rows'): a badge slides in at the side the
/// fingers come from, and letting go past the threshold acts.
pub(super) fn swipe_chat(
    app: &mut App,
    ui: &egui::Ui,
    chat: &Chat,
    area: Rect,
    actions: &mut Vec<Action>,
) {
    use crate::settings::SwipeAction;
    let pull = crate::ui::swipe::over(ui.ctx(), area);
    if let Some(pull) = pull.filter(|pull| pull.fired) {
        let action = crate::ui::swipe::action(app, true, pull.right);
        if action != SwipeAction::Reply {
            actions.extend(crate::ui::swipe::actions(app, action, chat, None));
        }
    }
    let whole = |right| {
        let action = crate::ui::swipe::action(app, true, right);
        (action != SwipeAction::Reply && crate::ui::swipe::available(app, action, chat, false))
            .then(|| crate::ui::swipe::icon(action, chat))
    };
    let id = egui::Id::new(("swipe-open-chat", &chat.id));
    crate::ui::swipe::edge_badge(ui, id, area, pull, whole, &app.palette);
}

/// Draws a message row. A message just sent rises out of the composer into
/// its place, as iMessage's does; one just received grows out of the typing
/// bubble, or pops out of its tail corner, as does a send that left no
/// flight.
pub(super) fn bubble_arriving(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    album: Option<&[Message]>,
    place: RunPlace,
    reduce_motion: bool,
    actions: &mut Vec<Action>,
) -> Option<egui::Response> {
    // Under a second, only on a send or a receipt: unlike the looping
    // animations `motion` paces, these need no screen-reader exception (and
    // on Windows any accessibility client, not only a reader, sets it).
    let fresh = view.animate && (crate::util::now() - message.timestamp).abs() <= ARRIVAL_FRESH;
    if !fresh {
        return bubble_row(ui, view, message, album, place, reduce_motion, actions);
    }
    let now = ui.input(|input| input.time);
    let layer = ui.layer_id();
    let start = ui.ctx().graphics(|graphics| {
        graphics
            .get(layer)
            .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
    });
    if message.from_me {
        // Rows draw oldest first and flights queue oldest first, so each
        // unclaimed flight takes the next of our messages sent since it.
        let flight = ui.ctx().data_mut(|data| {
            let flights = data.get_temp_mut_or_default::<Vec<SendFlight>>(send_flight_id());
            let claimed = |flights: &[SendFlight]| {
                flights
                    .iter()
                    .position(|f| f.message.as_ref().is_some_and(|(id, _)| *id == message.id))
            };
            if claimed(flights).is_none()
                && matches!(message.content, Content::Text { .. })
                && let Some(free) = flights.iter_mut().find(|f| {
                    f.chat == view.chat.id
                        && f.message.is_none()
                        && now - f.sent < 2.0
                        && message.timestamp >= f.wall - 1
                })
            {
                free.message = Some((message.id.clone(), now));
            }
            claimed(flights).map(|index| flights[index].clone())
        });
        if let Some((flight, landed)) = flight.and_then(|flight| {
            let landed = flight.message.as_ref()?.1;
            Some((flight, landed))
        }) {
            let response = bubble_row(ui, view, message, album, place, reduce_motion, actions);
            let elapsed = now - landed;
            if send_settled(elapsed) {
                return response;
            }
            let Some(rect) = ui.ctx().data(|data| {
                data.get_temp::<Rect>(bubble_id(&view.chat.id, &message.id).with("rect"))
            }) else {
                return response;
            };
            // iMessage's send: the bubble keeps its own size and leaves with
            // its text where the composer's text sat, then rises on a spring
            // that passes its place a little while it slides across on a
            // critically damped one.
            let margin = bubble_margin(&view.palette, message, false);
            let leave = vec2(
                flight.from.left() - (rect.left() + f32::from(margin.left)),
                flight.from.bottom() - (rect.bottom() - f32::from(margin.bottom)),
            );
            let across = SEND_ACROSS.value(elapsed);
            let up = SEND_RISE.value(elapsed);
            // The list rises to meet a new last message; aim where the row is
            // drawn now, not where it ends, or the bubble passes it.
            let gliding = ui
                .ctx()
                .data(|data| data.get_temp::<Glide>(Glide::id(&view.chat.id)))
                .map_or(0.0, |glide| glide.shift(now, 0));
            let offset = vec2(
                leave.x * (1.0 - across),
                gliding + (leave.y - gliding) * (1.0 - up),
            );
            let transform = egui::emath::TSTransform::from_translation(offset);
            // It leaves in the field's colours and turns into its own over
            // the first moments: the field's version lies over it, fading.
            let veil = 1.0 - theme::ease_out((elapsed / SEND_TINT_SECONDS) as f32);
            let own_text = view.palette.on_bubble(true).text;
            // Lifted onto a layer above the chat, so it can cross the composer
            // and the list's edge on its way, and the list's own glide leaves it be.
            let flying = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("send-flight"));
            let clip = ui.ctx().content_rect();
            ui.ctx().graphics_mut(|graphics| {
                let list = graphics.entry(layer);
                let end = list.next_idx();
                let shapes: Vec<egui::Shape> = list
                    .all_entries()
                    .skip(start.0)
                    .take(end.0 - start.0)
                    .map(|clipped| clipped.shape.clone())
                    .collect();
                for index in start.0..end.0 {
                    list.reset_shape(egui::layers::ShapeIdx(index));
                }
                let veiled = if veil > 0.0 {
                    field_veil(&shapes, rect, (flight.field, flight.ink), own_text, veil)
                } else {
                    Vec::new()
                };
                let above = graphics.entry(flying);
                for mut shape in shapes.into_iter().chain(veiled) {
                    shape.transform(transform);
                    above.add(clip, shape);
                }
            });
            ui.ctx().request_repaint();
            return response;
        }
        // A picture or file whose upload flew from the composer and ended
        // mid-way: its message carries the flight on from where it got to.
        if let Some((from, started)) = carried_flight(ui.ctx(), &view.chat.id, message, now) {
            let response = bubble_row(ui, view, message, album, place, reduce_motion, actions);
            let id = bubble_id(&view.chat.id, &message.id);
            let to = ui.ctx().data(|data| {
                data.get_temp::<Rect>(id.with("picture"))
                    .or_else(|| data.get_temp::<Rect>(album_tile_id(&view.chat.id, &message.id)))
                    .or_else(|| data.get_temp::<Rect>(id.with("card")))
                    .or_else(|| data.get_temp::<Rect>(id.with("rect")))
            });
            // It has taken the upload's place, so it never pops in after.
            let landing = egui::Id::new(("landing", &view.chat.id, &message.id));
            ui.ctx().data_mut(|data| {
                data.insert_temp(landing, (f64::NEG_INFINITY, None::<Rect>));
            });
            if let Some(to) = to {
                fly_from_composer(ui, start, &view.chat.id, from, to, now - started);
            }
            return response;
        }
    }
    // Received, or a send that left no flight. The first time it is drawn
    // starts its spring, unless it was already there when the chat itself
    // first appeared.
    let shown = ui
        .ctx()
        .data_mut(|data| *data.get_temp_mut_or(chat_shown_id(&view.chat.id), now));
    let id = egui::Id::new(("landing", &view.chat.id, &message.id));
    // A received message whose typing bubble was drawn a frame ago grows out
    // of that bubble. Taken once, when it lands: the typing bubble is gone
    // after that.
    let typing = (!message.from_me)
        .then(|| {
            ui.ctx()
                .data(|data| data.get_temp::<TypingSeen>(typing_bubble_id(&view.chat.id)))
        })
        .flatten()
        .filter(|seen| now - seen.drawn <= TYPING_HANDOFF)
        .map(|seen| seen.rect);
    // A sticker we sent takes the place of the sticker shown on its way,
    // which has already popped in: it carries that pop on from where it
    // got to, rather than popping a second time. Its handoff lasts as long
    // as a send can, not just the frame a typing bubble lives for.
    let sticker = (message.from_me && matches!(message.content, Content::Sticker { .. }))
        .then(|| sticker_handoff(ui.ctx(), &view.chat.id, now))
        .flatten();
    // An attachment takes the place of its upload, drawn a moment ago, where
    // it already was: it does not pop in.
    let seen = ui
        .ctx()
        .data(|data| data.get_temp::<f64>(upload_seen_id(&view.chat.id)));
    let uploaded = message.from_me
        && sent_attachment(message)
        && seen.is_some_and(|drawn| now - drawn <= UPLOAD_HANDOFF);
    let arrived = if uploaded {
        f64::NEG_INFINITY
    } else {
        sticker.unwrap_or(now)
    };
    let (landed, typing) = ui
        .ctx()
        .data_mut(|data| *data.get_temp_mut_or_insert_with(id, || (arrived, typing)));
    let elapsed = now - landed;
    if POP.settled(elapsed) || landed <= shown {
        return bubble_row(ui, view, message, album, place, reduce_motion, actions);
    }
    let row = ui.scope(|ui| {
        if typing.is_none() {
            ui.multiply_opacity(pop_opacity(elapsed));
        }
        bubble_row(ui, view, message, album, place, reduce_motion, actions)
    });
    // From the tail's corner of the bubble itself, not of the row around it
    // with its picture and reactions.
    let bubble = ui
        .ctx()
        .data(|data| data.get_temp::<Rect>(bubble_id(&view.chat.id, &message.id).with("rect")))
        .unwrap_or(row.response.rect);
    let pivot = if view.on_right(message) {
        bubble.right_bottom()
    } else {
        bubble.left_bottom()
    };
    let transform = if let Some(typing) = typing {
        // Out of the typing bubble: from its bottom left and its height,
        // fully opaque, springing to the row's own place and size.
        let p = POP.value(elapsed);
        let from_scale = (typing.height() / row.response.rect.height().max(1.0)).clamp(0.5, 1.0);
        let scale = from_scale + (1.0 - from_scale) * p;
        let offset = (typing.left_bottom() - pivot) * (1.0 - p);
        egui::emath::TSTransform::from_translation(offset) * scale_about(pivot, scale)
    } else {
        // iMessage's receive: it pops out of its tail corner, from a little
        // over half its size to a hair past its own, and settles.
        scale_about(pivot, pop_scale(elapsed))
    };
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        let end = list.next_idx();
        for index in start.0..end.0 {
            list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                clipped.shape.transform(transform);
            });
        }
    });
    ui.ctx().request_repaint();
    row.inner
}

/// When the open chat's transcript was first drawn: messages already there
/// then appear in place.
pub(super) fn chat_shown_id(chat: &str) -> egui::Id {
    in_window(egui::Id::new(("chat-shown", chat)))
}

/// The composer field's version of a sent bubble, to lay over the bubble
/// at `opacity` as it leaves: its backdrop in the field's `fill`, and its
/// body text, in the bubble's own `text` colour, in the field's `ink`.
/// Fading it out turns the field into the bubble. The time, ticks and
/// scrim are left to the bubble beneath.
pub(super) fn field_veil(
    shapes: &[egui::Shape],
    bubble: Rect,
    (fill, ink): (Color32, Color32),
    text: Color32,
    opacity: f32,
) -> Vec<egui::Shape> {
    // The backdrop is the first shape the size of the bubble: its tail may
    // reach a few points past it, a scrim or shadow further, blurred.
    let near = bubble.expand(8.0);
    let core = bubble.shrink(1.0);
    let mut backdrop = false;
    let mut veil = Vec::new();
    for shape in shapes {
        let mut shape = shape.clone();
        match &shape {
            // The body, not the time beside it.
            egui::Shape::Text(body)
                if body.fallback_color == text
                    || body.override_text_color == Some(text)
                    || body
                        .galley
                        .job
                        .sections
                        .iter()
                        .any(|section| section.format.color == text) =>
            {
                egui::epaint::shape_transform::adjust_colors(&mut shape, move |colour| {
                    if *colour == text {
                        *colour = ink;
                    }
                });
            }
            // Emoji are pictures painted over the text, the same in both.
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {}
            _ if !backdrop && !blurred(&shape) && {
                let bounds = shape.visual_bounding_rect();
                near.contains_rect(bounds) && bounds.contains_rect(core)
            } =>
            {
                backdrop = true;
                egui::epaint::shape_transform::adjust_colors(&mut shape, move |colour| {
                    if *colour != Color32::PLACEHOLDER && colour.a() > 0 {
                        *colour = fill.gamma_multiply(f32::from(colour.a()) / 255.0);
                    }
                });
            }
            _ => continue,
        }
        egui::epaint::shape_transform::adjust_colors(&mut shape, move |colour| {
            if *colour != Color32::PLACEHOLDER {
                *colour = colour.gamma_multiply(opacity);
            }
        });
        veil.push(shape);
    }
    veil
}

/// Whether a shape is a soft one, a shadow or scrim, rather than a solid.
pub(super) fn blurred(shape: &egui::Shape) -> bool {
    match shape {
        egui::Shape::Rect(rect) => rect.blur_width > 0.0,
        egui::Shape::Vec(shapes) => shapes.iter().any(blurred),
        _ => false,
    }
}

/// Draws a message row and returns its bubble response for scrolling.
pub(super) fn bubble_row(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    album: Option<&[Message]>,
    place: RunPlace,
    reduce_motion: bool,
    actions: &mut Vec<Action>,
) -> Option<egui::Response> {
    let RunPlace {
        show_sender,
        show_avatar,
        tailed,
        first_in_run,
        last_in_run,
        last_outgoing,
        shows_time,
    } = place;
    let own = message.from_me;
    // Which side the row hugs: ours on the right, unless Settings put them on
    // the left in a group, where they keep the avatars' room clear so they
    // line up with everyone else's.
    let right = view.on_right(message);
    // The row under the bubble sits on the chat, not on the bubble: under
    // the Black accent's ink bubbles and Messages' blue ones their white
    // greys would vanish there.
    let under = View {
        palette: if own
            && (view.palette.own_bubble_inverted()
                || view.palette.bubbles == theme::BubbleStyle::Messages)
        {
            view.palette
        } else {
            view.palette.on_bubble(own)
        },
        ..*view
    };
    // Greys that read on the panel can vanish on the bubble; use its own.
    // Emoji without a balloon have whatever goes with them on the chat.
    let view = &View {
        palette: if bare_emoji(&view.palette, message) {
            view.palette
        } else {
            view.palette.on_bubble(own)
        },
        ..*view
    };
    let with_avatar = !right && shows_sender_pictures(view.chat);
    let carousel = matches!(&message.content, Content::Interactive { card: Some(card), .. } if !card.carousel.is_empty());
    let mut max_width = if carousel {
        (ui.available_width() * 0.95).min(920.0)
    } else {
        own_bubble_width(&view.palette, ui.available_width())
    };
    if with_avatar {
        max_width -= SENDER_AVATAR + 8.0;
    }
    let max_width = max_width.max(0.0);
    // Register the empty strip beside the bubble from its previous rect, before
    // the row, so the avatar, the bubble, and the reactions win clicks, and the
    // text wins drags. A drag that starts here, off the text, sweeps messages
    // into a selection (#246).
    let id = bubble_id(&view.chat.id, &message.id);
    let previous = ui.ctx().data(|data| data.get_temp::<Rect>(id.with("rect")));
    if let Some(rect) = previous {
        let strip = Rect::from_x_y_ranges(ui.max_rect().x_range(), rect.y_range());
        let strip = ui.interact(strip, id.with("row"), Sense::click_and_drag());
        if strip.clicked() {
            actions.push(Action::FocusComposer);
        }
        // A drag from the bubble's own padding or media, under which this
        // strip runs too, picks the message up instead.
        if strip.drag_started()
            && !crate::ui::carry::lift_on_drag(ui.ctx(), &view.chat.id, &message.id)
        {
            actions.push(Action::SweepMessages {
                anchor: message.id.clone(),
                to: message.id.clone(),
            });
        }
        reply_on_double_click(&strip, view, message, actions);
    }
    let mut response = None;
    ui.with_layout(
        Layout::top_down(if right { Align::Max } else { Align::Min }),
        |ui| {
            if with_avatar {
                ui.horizontal_top(|ui| {
                    let (space, _) =
                        ui.allocate_exact_size(Vec2::splat(SENDER_AVATAR), Sense::hover());
                    // Keep bubble content vertically laid out inside the row.
                    ui.vertical(|ui| {
                        response = Some(bubble_frame(
                            ui,
                            view,
                            message,
                            album,
                            show_sender,
                            tailed,
                            first_in_run,
                            last_in_run,
                            max_width,
                            actions,
                        ));
                    });
                    // Our own on the left keep the avatar's room, without one.
                    if !show_avatar || own {
                        return;
                    }
                    // Messages and Nothing put the avatar beside the run's last
                    // message, level with its bottom; WhatsApp beside the
                    // first, at its top.
                    let rect = match &response {
                        Some(bubble)
                            if matches!(
                                view.palette.bubbles,
                                theme::BubbleStyle::Messages | theme::BubbleStyle::Nothing
                            ) =>
                        {
                            Rect::from_min_size(
                                pos2(
                                    space.left(),
                                    // Level with a Messages tail's tip, or
                                    // with the message where it has none.
                                    (bubble.rect.bottom() + tail_drop(&view.palette, message)
                                        - SENDER_AVATAR)
                                        .max(space.top()),
                                ),
                                Vec2::splat(SENDER_AVATAR),
                            )
                        }
                        _ => space,
                    };
                    let avatar = ui.interact(rect, id.with("avatar"), Sense::CLICK);
                    theme::focus_outline(ui, avatar.id, rect, SENDER_AVATAR / 2.0);
                    if avatar
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        actions.push(Action::OpenInfo(message.sender.clone()));
                    }
                    if ui.is_rect_visible(rect) {
                        let name = (view.names_or)(&message.sender, message.sender_name.as_deref());
                        widgets::paint_avatar(
                            ui,
                            &view.palette,
                            rect,
                            name.trim_start_matches('~'),
                            &message.sender,
                            view.avatars
                                .get(&message.sender)
                                .and_then(|picture| picture.as_deref()),
                        );
                    }
                });
            } else {
                response = Some(bubble_frame(
                    ui,
                    view,
                    message,
                    album,
                    show_sender,
                    tailed,
                    first_in_run,
                    last_in_run,
                    max_width,
                    actions,
                ));
            }
            // An album row carries every member's reactions, each set
            // reacting to its own item.
            let members = album.unwrap_or(std::slice::from_ref(message));
            let reacted = members.iter().any(|member| !member.reactions.is_empty());
            if reacted && view.palette.bubbles == theme::BubbleStyle::Messages {
                // Discs over the balloon's top corner, in the room it left.
                let balloon = ui.ctx().data(|data| data.get_temp::<Rect>(id.with("rect")));
                if let Some(balloon) = balloon {
                    let bounds = ui.max_rect().x_range();
                    for (index, member) in members
                        .iter()
                        .filter(|member| !member.reactions.is_empty())
                        .enumerate()
                    {
                        let disc = tapback_rect(balloon, right, index, bounds);
                        reactions(ui, view, member, Some(disc), actions);
                    }
                }
            } else {
                let room = reaction_room(
                    ui.ctx(),
                    &view.chat.id,
                    &message.id,
                    reacted,
                    reduce_motion,
                );
                if reacted || room > 0.0 {
                    let bubble_bottom = ui.min_rect().bottom();
                    let pill_top = ui.cursor().top() - 5.0;
                    let height_id = id.with("reaction-row-height");
                    let full_extension = if reacted {
                        // Chips hang off the bubble's far side: the right of a
                        // received message, the left of one we sent.
                        let bubble_width = ui
                            .ctx()
                            .data(|data| data.get_temp::<Rect>(id.with("rect")))
                            .map_or(max_width, |rect| rect.width());
                        let lead = if with_avatar {
                            SENDER_AVATAR + 8.0
                        } else {
                            0.0
                        };
                        let layout = if right {
                            Layout::left_to_right(Align::Center)
                        } else {
                            Layout::right_to_left(Align::Center)
                        };
                        let mut row_height = 0.0_f32;
                        let child_rect = Rect::from_min_max(
                            pos2(ui.max_rect().left(), pill_top),
                            pos2(
                                ui.max_rect().right(),
                                ui.max_rect().bottom().max(pill_top + 100.0),
                            ),
                        );
                        let mut row_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .id_salt(id.with("reaction-row"))
                                .max_rect(child_rect)
                                .layout(*ui.layout()),
                        );
                        row_ui.allocate_ui_with_layout(
                            vec2(lead + bubble_width, 0.0),
                            layout,
                            |ui| {
                                // A right-to-left row lays its first item last.
                                let mut shown = members
                                    .iter()
                                    .filter(|member| !member.reactions.is_empty())
                                    .collect::<Vec<_>>();
                                if !right {
                                    shown.reverse();
                                }
                                for member in shown {
                                    reactions(ui, view, member, None, actions);
                                }
                                row_height = ui.min_rect().height();
                            },
                        );
                        let extension =
                            (row_height + 2.0 * ui.spacing().item_spacing.y - 1.0).max(0.0);
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(height_id, extension));
                        extension
                    } else {
                        ui.ctx()
                            .data(|data| data.get_temp::<f32>(height_id))
                            .unwrap_or(0.0)
                    };
                    if room > 0.0 && full_extension > 0.0 {
                        let target_y = bubble_bottom + full_extension * room;
                        ui.add_space(target_y - ui.cursor().top());
                    }
                }
            }
            // Members without a pill record that, so the first reaction
            // that arrives live pops like any later change.
            for member in members.iter().filter(|member| member.reactions.is_empty()) {
                note_no_reactions(ui, view, member);
            }
        },
    );
    if !view.time_inside && !view.selecting {
        let bubble_rect = ui
            .ctx()
            .data(|data| data.get_temp::<Rect>(id.with("rect")))
            .or_else(|| response.as_ref().map(|response| response.rect));
        let display_message = album.and_then(|members| members.last()).unwrap_or(message);
        // Hovering a bubble says when it was sent.
        if let Some(rect) = bubble_rect {
            time_tooltip(ui, view, display_message, rect);
        }
        // Under the bubble: the newest message's time after a pause, our
        // state where the phone would say it ("Delivered", "Read"), and a
        // message still sending or that failed. A reply clears the word and
        // the time; both shrink away.
        let says_state = own
            && view
                .status_rows
                .is_some_and(|rows| rows.contains(&display_message.id));
        // Advances the leave spring once for this frame. The paint below
        // reads the same value.
        let presence = if own {
            status_line(ui.ctx(), view, display_message)
                .map(|(_, _, presence)| presence)
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let departing = !says_state && presence > 0.0;
        // The clock under the bubble leaves on the same spring as a status
        // word. Reduced motion snaps it shut.
        let time_presence =
            sync_under_time(ui.ctx(), &view.chat.id, &display_message.id, shows_time);
        let time_departing = !shows_time && time_presence > 0.0;
        let glyph = own
            && (display_message.status == Delivery::Failed
                || (last_outgoing && keeps_glyph(display_message)));
        // A word or a clock on its own closes with the leave spring. The row
        // would otherwise fold on after it had already gone.
        let under_leave = (departing || time_departing) && !shows_time && !says_state && !glyph;
        let visible = shows_time || says_state || glyph || departing || time_departing;
        let metadata_id = id.with("metadata-visible");
        // Eased out over the time a sent bubble takes to settle, so the row
        // opens with the bubble rather than ahead of it. A leave snaps this
        // bool shut and the spring above owns the close.
        let animation_time = if reduce_motion || under_leave {
            0.0
        } else {
            SEND_RISE.settle_time() as f32
        };
        let reveal = ui.ctx().animate_bool_with_time_and_easing(
            metadata_id.with("reveal"),
            visible && !under_leave,
            animation_time,
            theme::ease_out,
        );
        let progress = if under_leave {
            let mut leave = 0.0;
            if departing {
                leave = presence;
            }
            if time_departing {
                leave = leave.max(time_presence);
            }
            leave
        } else {
            reveal
        };
        // The time stays while the row folds away, so it does not jump. A
        // clock that is shrinking stays too, until that spring ends.
        let time_id = metadata_id.with("time");
        let draw_time = shows_time || time_departing;
        let with_time = if visible {
            ui.ctx()
                .data_mut(|data| data.insert_temp(time_id, draw_time));
            draw_time
        } else {
            ui.ctx()
                .data(|data| data.get_temp::<bool>(time_id))
                .unwrap_or(false)
        };
        // A fold still paints the clock at full size. The spring's value is
        // for the shrink.
        let clock_presence = if time_departing { time_presence } else { 1.0 };
        if progress > 0.0 {
            reference_timestamp(
                ui,
                &under,
                display_message,
                id.with("metadata-row"),
                progress,
                !visible,
                with_time,
                clock_presence,
                bubble_rect,
                actions,
            );
        }
    }
    response
}

/// How long a message row takes to open room for its first reaction, and to
/// close that room once the last reaction is removed.
pub(super) const REACTION_ROOM_OPEN: f32 = theme::MOTION_PANEL;
pub(super) const REACTION_ROOM_CLOSE: f32 = theme::MOTION_PANEL * theme::CLOSE;

#[derive(Clone, Copy)]
struct ReactionRoom {
    frame: u64,
    pass: u64,
    reacted: bool,
    open: f32,
    from: f32,
    turned: f64,
}

/// Share (0..=1) of the extra vertical room a row reserves for reactions.
/// First sight of a message (or scrolling it back into view) settles at once;
/// a reaction added or removed live eases smoothly so surrounding rows glide
/// instead of snapping.
pub(super) fn reaction_room(
    ctx: &egui::Context,
    chat: &str,
    message_id: &str,
    reacted: bool,
    calm: bool,
) -> f32 {
    let id = egui::Id::new(("reaction-room", chat, message_id));
    let frame = ctx.cumulative_frame_nr();
    let pass = ctx.cumulative_pass_nr();
    let now = ctx.input(|input| input.time);
    let previous = ctx.data(|data| data.get_temp::<ReactionRoom>(id));
    if let Some(prev) = previous
        && prev.pass == pass
    {
        return prev.open;
    }
    let target = if reacted { 1.0 } else { 0.0 };
    let state = match previous {
        Some(mut prev) if !calm && prev.frame + 1 >= frame => {
            if prev.reacted != reacted {
                prev.from = prev.open;
                prev.turned = now;
                prev.reacted = reacted;
            }
            let duration = if prev.reacted {
                REACTION_ROOM_OPEN
            } else {
                REACTION_ROOM_CLOSE
            };
            let t = if duration <= 0.0 {
                1.0
            } else {
                ((now - prev.turned) as f32 / duration).clamp(0.0, 1.0)
            };
            prev.open = if t >= 1.0 {
                target
            } else {
                egui::lerp(prev.from..=target, theme::ease_out(t))
            };
            prev.frame = frame;
            prev.pass = pass;
            if (prev.open - target).abs() > 1e-4 {
                crate::motion::request_frame(ctx);
            }
            prev
        }
        _ => ReactionRoom {
            frame,
            pass,
            reacted,
            open: target,
            from: target,
            turned: f64::NEG_INFINITY,
        },
    };
    ctx.data_mut(|data| data.insert_temp(id, state));
    state.open
}

/// Height of the under-bubble timestamp/status row ([`reference_timestamp`]),
/// shared with uploads so a sending sticker or file reserves the exact room
/// its sent message will occupy and never shifts upward once sent.
pub(super) fn under_timestamp_height(ui: &egui::Ui, palette: &Palette) -> f32 {
    let time_font = theme::regular(theme::TEXT_MICRO);
    let status_font = theme::regular(10.0);
    let glyph_font = theme::semibold(theme::TEXT_CAPTION);
    let (line_height, word_height) = ui.fonts_mut(|fonts| {
        let time = fonts.row_height(&time_font);
        let word = fonts.row_height(&theme::bold(status_font.size));
        let glyph = fonts.row_height(&glyph_font);
        (time.max(word).max(glyph), word)
    });
    let spacing = if palette.bubbles == theme::BubbleStyle::Messages {
        let above = ui.spacing().item_spacing.y + (line_height - word_height) / 2.0;
        (STATUS_DROP - above).max(0.0)
    } else {
        2.0
    };
    spacing + line_height
}

/// How far the tail of `message`'s bubble hangs below it, where it has one, in
/// `palette`'s style. A photo or emoji alone has no bubble to hang one from.
pub(super) fn tail_drop(palette: &Palette, message: &Message) -> f32 {
    if palette.bubbles == theme::BubbleStyle::Messages && !bubbleless(palette, message) {
        widgets::MESSAGES_TAIL_DROP
    } else {
        0.0
    }
}

/// How long a pause (seconds) has to be for a line in the middle of the
/// transcript to say when the messages after it began.
pub(super) const TIME_LINE_GAP: i64 = 15 * 60;
/// Messages closer together than this (seconds) run on: the newest of them
/// does not say its time under it.
pub(super) const TIME_RUN_GAP: i64 = 2 * 60;
/// The room a time line takes, for rows not laid out yet.
pub(super) const TIME_LINE_HEIGHT: f32 = 36.0;

/// Whether a time line goes above a message sent at `timestamp`, after the
/// one before it at `previous` (none at the top of what is loaded).
pub(super) fn time_line_above(previous: Option<i64>, timestamp: i64) -> bool {
    previous.is_none_or(|previous| timestamp - previous >= TIME_LINE_GAP)
}

/// Whether a message says its time under its bubble: only the `newest`, and
/// only after a pause from the one before it. In a run of quick messages
/// it says nothing, and under a time line the line already says it.
pub(super) fn says_time_below(newest: bool, previous: Option<i64>, timestamp: i64) -> bool {
    newest
        && !time_line_above(previous, timestamp)
        && previous.is_some_and(|previous| timestamp - previous >= TIME_RUN_GAP)
}

/// Whether this row says its time under the bubble. The newest message does,
/// after a pause from the one before it ([`says_time_below`]). A call entry,
/// a notice and a message still scheduled, which says its own time, are not
/// that message, so the line stays on the one before them. A reply is, including one that was deleted, and
/// the line leaves the message it follows.
pub(super) fn message_says_time(
    messages: &[Message],
    index: usize,
    row_len: usize,
    previous: Option<i64>,
) -> bool {
    let end = index + row_len;
    let newest = messages
        .iter()
        .rposition(|message| {
            !message.content.is_notice()
                && !matches!(
                    message.content,
                    Content::Call { .. } | Content::Scheduled { .. }
                )
        })
        .is_some_and(|at| (index..end).contains(&at));
    // Our own newest message always says its time, text or media, even in a
    // quick run; only a time line above it already says it.
    if newest && messages[index..end].iter().any(|message| message.from_me) {
        return !time_line_above(previous, messages[index].timestamp);
    }
    says_time_below(newest, previous, messages[index].timestamp)
}

/// The line in the middle of the transcript that says when the messages
/// under it began, after a pause: the day and the time on one line, as
/// plain text in the date chip's type. A new day says it in its chip instead.
pub(super) fn time_line_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    timestamp: i64,
) {
    if palette.bubbles == theme::BubbleStyle::Messages {
        separator(ui, palette, locale, timestamp, true);
        return;
    }
    ui.add_space(theme::SPACE_M);
    ui.vertical_centered(|ui| {
        widgets::rich_text(
            ui,
            &crate::util::separator_stamp(locale, timestamp),
            theme::semibold(theme::TEXT_CAPTION),
            palette.secondary,
        );
    });
    ui.add_space(theme::SPACE_S);
}

/// The time a message was sent, in its bubble's tooltip.
pub(super) fn time_tooltip(ui: &egui::Ui, view: &View<'_>, message: &Message, bubble: Rect) {
    if egui::Popup::is_any_open(ui.ctx()) || ui.ctx().dragged_id().is_some() {
        return;
    }
    let hover = ui.interact(
        bubble,
        bubble_id(&view.chat.id, &message.id).with("time-tip"),
        Sense::hover(),
    );
    if !hover.hovered() {
        return;
    }
    // Every tooltip casts the near, faint tip shadow (`theme::apply`).
    hover.on_hover_text(crate::util::moment_stamp(view.locale, message.timestamp));
}

/// The row just below a bubble: the message's time when `with_time`, and,
/// under our own, its state ("Delivered", "Read") or the sign of one still
/// sending or that failed. Ours sits at the bubble's right edge, the time
/// on that edge and the state to its left. Either one alone keeps the edge.
/// A received one's time stays at its left edge. `progress` reveals the row
/// through a clip that grows with it, so the messages under it move in step.
/// `time_presence` under 1 shrinks the clock up and away, as a status word
/// does when it leaves. Our state opens "Message info" when clicked.
#[allow(clippy::too_many_arguments)]
pub(super) fn reference_timestamp(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    id: egui::Id,
    progress: f32,
    leaving: bool,
    with_time: bool,
    time_presence: f32,
    bubble: Option<Rect>,
    actions: &mut Vec<Action>,
) {
    let own = message.from_me;
    // Whether this row was on screen the frame before: a word that appears
    // beside it arrives, one that comes with the row does not arrive twice.
    let row_seen = {
        let frame = ui.ctx().cumulative_frame_nr();
        let row_id = id.with("row-last");
        let seen = seen_last_frame(
            ui.ctx().data(|data| data.get_temp::<(u64, ())>(row_id)),
            frame,
        )
        .is_some();
        ui.ctx()
            .data_mut(|data| data.insert_temp(row_id, (frame, ())));
        seen
    };
    // The line used to start four points under the bubble, then sit in the
    // middle of a 16 point row. Two points, on the text's own line, is about
    // half that gap and stays clear of the bubble.
    const GAP: f32 = 4.0;
    let time_font = theme::regular(theme::TEXT_MICRO);
    let status_font = theme::regular(10.0);
    let glyph_font = theme::semibold(theme::TEXT_CAPTION);
    let (line_height, word_height) = ui.fonts_mut(|fonts| {
        let time = fonts.row_height(&time_font);
        let word = fonts.row_height(&theme::bold(status_font.size));
        let glyph = fonts.row_height(&glyph_font);
        (time.max(word).max(glyph), word)
    });
    let (spacing, inset) = if view.palette.bubbles == theme::BubbleStyle::Messages {
        // In from the side past the tail, and the word itself at Messages'
        // distance from the balloon: the list's gap and the room over the
        // word in its line are part of it.
        let above = ui.spacing().item_spacing.y + (line_height - word_height) / 2.0;
        ((STATUS_DROP - above).max(0.0), STATUS_INSET)
    } else {
        (2.0, 0.0)
    };
    let full_height = spacing + line_height;
    let reveal_height = full_height * progress.clamp(0.0, 1.0);
    let available = ui.available_rect_before_wrap();
    let slot_top = ui.cursor().top();
    let slot = Rect::from_min_size(
        pos2(available.left(), slot_top),
        vec2(available.width(), reveal_height),
    );
    ui.allocate_space(vec2(available.width(), reveal_height));

    let time = with_time.then(|| crate::util::clock(message.timestamp));
    let line = status_line(ui.ctx(), view, message);
    let mut presence = line
        .as_ref()
        .map(|(_, _, presence)| *presence)
        .unwrap_or(1.0);
    let mut shown = line
        .as_ref()
        .map(|(_, delivery, _)| *delivery)
        .unwrap_or_else(|| shown_delivery(view, message));
    let mut status = line.map(|(text, _, _)| text);
    // A word kept for a row that is folding (the time under it going away)
    // stays until that fold ends. A status word leaving on its own is already
    // in `status`, and shrinks instead of using this.
    let said = id.with("said");
    if let Some(text) = &status {
        ui.ctx()
            .data_mut(|data| data.insert_temp(said, (text.clone(), shown)));
    } else if leaving {
        if let Some((text, then)) = ui
            .ctx()
            .data(|data| data.get_temp::<(String, Delivery)>(said))
        {
            status = Some(text);
            shown = then;
            presence = 1.0;
        }
    } else {
        ui.ctx()
            .data_mut(|data| data.remove::<(String, Delivery)>(said));
    }
    let glyph = match message.status {
        _ if !own || status.is_some() => None,
        Delivery::Pending => Some(("•••", view.palette.secondary)),
        Delivery::Failed => Some(("✗", view.palette.danger)),
        _ => None,
    };
    let painter = ui.painter().clone();
    let width_of = |text: &str, font: &egui::FontId| {
        painter
            .layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    let parts = [
        time.as_deref().map(|time| width_of(time, &time_font)),
        status
            .as_deref()
            .map(|text| status_span(ui, text, status_font.size)),
        glyph.map(|(glyph, _)| width_of(glyph, &glyph_font)),
    ];
    let shown_parts = parts.iter().flatten().count();
    let needed =
        parts.iter().flatten().sum::<f32>() + GAP * shown_parts.saturating_sub(1) as f32 + 2.0;
    // Under the bubble, from its outer edge. A bubble narrower than the row
    // (a two-letter reply) lets it reach past the bubble's inner edge instead
    // of cutting it short.
    let x = bubble.map_or(available.x_range(), |bubble| bubble.x_range());
    let x = if view.on_right(message) {
        let x = egui::Rangef::new(x.min, (x.max - inset).max(x.min));
        widen_to(x, needed, available.x_range())
    } else {
        let x = egui::Rangef::new((x.min + inset).min(x.max), x.max);
        let right = (x.min + needed).max(x.max).min(available.right());
        egui::Rangef::new((right - needed).min(x.min), right)
    };
    let row_rect = Rect::from_x_y_ranges(x, slot_top + spacing..=slot_top + spacing + line_height);
    // A leaving word or clock rises into the bubble, so the shrinking slot
    // must not clip it. The allocated height still closes, and the messages
    // under it follow.
    let rising = (presence > 0.0 && presence < 1.0 - 1.0e-3 && status.is_some())
        || (time_presence > 0.0 && time_presence < 1.0 - 1.0e-3 && time.is_some());
    let clip_top = if rising {
        slot_top - STATUS_LEAVE_RISE
    } else {
        slot.top()
    };
    let clip_bottom = if rising {
        slot_top + full_height
    } else {
        slot.top() + reveal_height
    };
    let clip = Rect::from_min_max(pos2(slot.left(), clip_top), pos2(slot.right(), clip_bottom))
        .intersect(ui.clip_rect());
    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(row_rect)
            .layout(if view.on_right(message) {
                Layout::right_to_left(Align::Center)
            } else {
                Layout::left_to_right(Align::Center)
            }),
    );
    row_ui.set_clip_rect(clip);
    if !rising {
        row_ui.multiply_opacity(progress);
    }
    let plain = view.palette.secondary.gamma_multiply(0.82);
    row_ui.spacing_mut().item_spacing.x = GAP;
    // A right-to-left row lays its first item on the bubble's right edge.
    // The time takes that edge. The status word sits to its left. Either
    // one alone keeps the edge. A received row is left to right, so its
    // time stays on the left.
    if let Some(time) = &time {
        if time_presence < 1.0 - 1.0e-3 {
            let width = width_of(time, &time_font);
            let (rect, _) = row_ui.allocate_exact_size(vec2(width, line_height), Sense::hover());
            paint_leaving_line(
                &row_ui,
                time,
                (rect.right(), rect.center().y),
                time_font,
                plain,
                time_presence,
            );
        } else {
            widgets::rich_text(&mut row_ui, time, time_font, plain);
        }
    }
    if let Some(text) = &status {
        // The word in bold, with the time it was reached beside it in the
        // regular weight when that came well after the message.
        // The word is never the read blue, whatever the state: only the ticks
        // and Message info carry that colour.
        let colour = plain;
        let width = status_span(&row_ui, text, status_font.size);
        let (rect, _) = row_ui.allocate_exact_size(vec2(width, line_height), Sense::hover());
        // The word arrives as the time does: its opacity and a clip that grows
        // down over it follow the same curve and time as the row's reveal. It
        // does so when it first appears beside a row already on screen, and
        // again whenever its state moves on.
        let arrive = word_arrival(&row_ui, id, shown, row_seen);
        // The word it replaces leaves outside that fade and clip, or it would
        // vanish the moment the new one starts.
        let steady = row_ui.painter().clone();
        let (was_opacity, was_clip) = (row_ui.opacity(), row_ui.clip_rect());
        if arrive < 1.0 - 1.0e-3 {
            row_ui.multiply_opacity(arrive);
            row_ui.set_clip_rect(Rect::from_min_max(
                was_clip.min,
                pos2(
                    was_clip.max.x,
                    was_clip.max.y.min(slot_top + full_height * arrive),
                ),
            ));
        }
        paint_status_label_with(
            &row_ui,
            view,
            message,
            shown,
            text,
            (rect.right(), rect.center().y),
            &status_font,
            colour,
            presence,
            Some(&steady),
        );
        row_ui.set_opacity(was_opacity);
        row_ui.set_clip_rect(was_clip);
    } else if own {
        // Noted while it is still sending, so the word that follows eases in.
        let _ = status_motion(&row_ui, view, message, shown);
        if let Some((glyph, colour)) = glyph {
            widgets::rich_text(&mut row_ui, glyph, glyph_font, colour);
        }
    }
    if own {
        status_opens_info(ui, view, message, row_rect.intersect(clip), actions);
    }
}

/// `span` grown to the left to be `needed` wide, or shifted right when that
/// would leave `bounds`. The right edge only moves for a span narrower than
/// `needed` that sits against the left edge of `bounds`.
pub(super) fn widen_to(span: egui::Rangef, needed: f32, bounds: egui::Rangef) -> egui::Rangef {
    if span.span() >= needed {
        return span;
    }
    let left = (span.max - needed).max(bounds.min);
    egui::Rangef::new(left, (left + needed).max(span.max))
}

/// How far our status word has arrived, 0 to 1, on the curve and over the
/// time the row's reveal takes ([`SEND_RISE`], eased out), so the word comes
/// in like the time beside it. It starts when the word is drawn under a row
/// that was already there without it, or when its state moves on from the one
/// drawn the frame before; a bubble scrolled into view shows it whole.
/// Reduced motion shows it at once.
fn word_arrival(ui: &egui::Ui, id: egui::Id, shown: Delivery, row_seen: bool) -> f32 {
    let ctx = ui.ctx();
    let frame = ctx.cumulative_frame_nr();
    let now = ctx.input(|input| input.time);
    let last_id = id.with("word-last");
    let start_id = id.with("word-start");
    let previous = seen_last_frame(
        ctx.data(|data| data.get_temp::<(u64, Delivery)>(last_id)),
        frame,
    );
    ctx.data_mut(|data| {
        data.insert_temp(last_id, (frame, shown));
        if row_seen && previous != Some(shown) {
            data.insert_temp(start_id, now);
        }
    });
    // As the row's reveal takes it: the spring's settle time already follows
    // Settings' Motion, so it is not scaled again.
    let seconds = if crate::motion::reduced(ctx) {
        0.0
    } else {
        SEND_RISE.settle_time()
    };
    let Some(start) = ctx.data(|data| data.get_temp::<f64>(start_id)) else {
        return 1.0;
    };
    if seconds <= 0.0 {
        return 1.0;
    }
    let linear = ((now - start) / seconds).clamp(0.0, 1.0) as f32;
    if linear < 1.0 {
        ctx.request_repaint();
    }
    theme::ease_out(linear)
}

/// How long a delivery tick's change runs.
pub(super) const TICK_SECONDS: f64 = 0.14;

/// Whether a status moved on since it was last drawn. No earlier status, or a
/// failure, is not an advance.
pub(super) fn status_advanced(previous: Option<Delivery>, now: Delivery) -> bool {
    matches!(previous, Some(before) if before != now) && now != Delivery::Failed
}

/// How far a status change has got, from 0 to 1, and the status it moved
/// on from; `None` once it has run its course, with a screen reader (which
/// sees the change at once), or when this frame is not one that follows a
/// change. Every draw of a message's status calls it, so it also keeps the
/// status the last frame saw.
pub(super) fn status_motion(
    ui: &egui::Ui,
    view: &View<'_>,
    message: &Message,
    shown: Delivery,
) -> Option<(f32, Delivery)> {
    let now = ui.input(|input| input.time);
    let status_id = egui::Id::new(("tick-status", &view.chat.id, &message.id));
    let motion_id = egui::Id::new(("tick-motion", &view.chat.id, &message.id));
    let calm = crate::motion::reduced(ui.ctx());
    // Only a status seen on the frame before counts as earlier: a bubble
    // scrolled back into view after a change shows its status as it is.
    let frame = ui.ctx().cumulative_frame_nr();
    let previous = seen_last_frame(
        ui.ctx()
            .data(|data| data.get_temp::<(u64, Delivery)>(status_id)),
        frame,
    );
    let advanced = status_advanced(previous, shown);
    ui.ctx().data_mut(|data| {
        data.insert_temp(status_id, (frame, shown));
        if advanced && !calm {
            data.insert_temp(motion_id, (now, previous.unwrap_or(shown)));
        }
    });
    let motion: Option<(f64, Delivery)> = ui.ctx().data(|data| data.get_temp(motion_id));
    motion
        .filter(|(start, _)| now - start < TICK_SECONDS && !calm)
        .map(|(start, before)| (((now - start) / TICK_SECONDS) as f32, before))
}

/// How far the old and new status word slide as one gives way to the other.
pub(super) const STATUS_SLIDE: f32 = 4.0;

/// Our message's time and delivery state show the time only for a state that
/// came this long (seconds) after the message was sent: a reply that is read
/// at once says just "Read".
pub(super) const STATUS_STAMP_AFTER: i64 = 5 * 60;

/// When a state was reached, if that was late enough to say: more than
/// [`STATUS_STAMP_AFTER`] seconds after the message was sent.
pub(super) fn status_stamp(message: &Message, shown: Delivery) -> Option<i64> {
    let sent = message.timestamp;
    let at = match shown {
        Delivery::Delivered => message.delivered_at?,
        Delivery::Read | Delivery::Played => message.read_at?,
        Delivery::None | Delivery::Sent | Delivery::Pending | Delivery::Failed => return None,
    };
    (at - sent > STATUS_STAMP_AFTER).then_some(at)
}

/// What our message's status says in place of ticks, such as "Read" or
/// "Delivered • 11:01 AM"; `None` for a message that is not ours and for the
/// states that keep their glyph (sending, failed). The word is drawn bold
/// and the time, when there is one, in the regular weight.
pub(super) fn status_text(
    locale: crate::i18n::Locale,
    message: &Message,
    shown: Delivery,
) -> Option<String> {
    if !message.from_me {
        return None;
    }
    let word = status_word(locale, shown)?;
    Some(match status_stamp(message, shown) {
        Some(at) => format!("{word} • {}", crate::util::clock(at)),
        None => word,
    })
}

/// [`status_text`] as a view draws it: only on the messages that carry
/// their state (see [`status_rows`]).
pub(super) fn message_status_text(view: &View<'_>, message: &Message) -> Option<String> {
    if view
        .status_rows
        .is_some_and(|rows| !rows.contains(&message.id))
    {
        return None;
    }
    status_text(view.locale, message, shown_delivery(view, message))
}

/// How far a state has got, for [`status_rows`]: delivered, then read (or
/// played). Sending, sent and failed carry no word.
pub(super) fn status_rank(status: Delivery) -> Option<u8> {
    match status {
        Delivery::Delivered => Some(1),
        Delivery::Read | Delivery::Played => Some(2),
        Delivery::None | Delivery::Pending | Delivery::Sent | Delivery::Failed => None,
    }
}

/// Our own message that can carry a delivery word. A deleted message, one
/// still scheduled and a notice are not those.
fn outgoing_bubble(message: &Message) -> bool {
    message.from_me
        && !message.content.is_notice()
        && !matches!(
            message.content,
            Content::Revoked | Content::Scheduled { .. }
        )
}

/// Someone else's message, other than a call entry or a notice. A message they deleted still counts: it is their reply.
fn incoming_reply(message: &Message) -> bool {
    !message.from_me
        && !message.content.is_notice()
        && !matches!(message.content, Content::Call { .. })
}

/// Which of our messages say their state: said once, under the newest
/// message that reached it, as the phone does. An older message shows its
/// word only when no newer one of ours has got as far, such as "Delivered"
/// above a newest message that is only sent.
///
/// `typing` is the chat's composing presence, the same one that draws the
/// typing bubble. While it is set, no message says its state. The word
/// already up shrinks away, and comes back with its usual appear once
/// typing stops and nothing else is holding it.
///
/// The first word waits [`STATUS_FIRST_WAIT`] seconds after the message was
/// sent, when no word was showing as that message went out (the first send,
/// or a send after a reply). A later message we send while a word is already
/// up takes the word at once.
///
/// While that later message is still only sending or sent, and it left less
/// than [`STATUS_HANDOFF`] seconds ago, no message says its state: the word
/// under the one before gives way as the new one goes out. If the new one
/// stays only sent, the older word comes back after the hand-off. Delivered
/// and read skip the hand-off.
///
/// A reply does the same as typing. An incoming message after our newest
/// outgoing one clears every word, and so does one they deleted. A call
/// entry and a disappearing-timer notice are not replies.
pub(super) fn status_rows(
    messages: &[Message],
    chat_kind: crate::model::ChatKind,
    account_receipts_off: bool,
    now: i64,
    typing: bool,
) -> HashSet<String> {
    let Some(newest_at) = messages.iter().rposition(outgoing_bubble) else {
        return HashSet::new();
    };
    if typing || messages[newest_at + 1..].iter().any(incoming_reply) {
        return HashSet::new();
    }
    let prior = word_showing_before(messages, newest_at, chat_kind, account_receipts_off);
    let newest = &messages[newest_at];
    let age = now.saturating_sub(newest.timestamp);
    if !prior && age < STATUS_FIRST_WAIT {
        return HashSet::new();
    }
    if matches!(newest.status, Delivery::Pending | Delivery::Sent) && age <= STATUS_HANDOFF {
        return HashSet::new();
    }
    let mut rows = HashSet::new();
    let mut furthest = 0;
    for message in messages
        .iter()
        .rev()
        .filter(|message| outgoing_bubble(message))
    {
        let shown = display_delivery(message.status, true, chat_kind, account_receipts_off);
        if let Some(rank) = status_rank(shown)
            && rank > furthest
        {
            furthest = rank;
            rows.insert(message.id.clone());
        }
    }
    rows
}

/// Unix second to draw the chat again so a word held by the first-send wait
/// or the just-sent hand-off can appear. `None` when a word is already due,
/// when typing is hiding it (the typing bubble repaints on its own), or when
/// nothing on the clock would reveal one. The view asks for one repaint then,
/// not a spinning timer.
pub(super) fn status_wake(
    messages: &[Message],
    chat_kind: crate::model::ChatKind,
    account_receipts_off: bool,
    now: i64,
    typing: bool,
) -> Option<i64> {
    if typing || !status_rows(messages, chat_kind, account_receipts_off, now, false).is_empty() {
        return None;
    }
    let newest_at = messages.iter().rposition(outgoing_bubble)?;
    if messages[newest_at + 1..].iter().any(incoming_reply) {
        return None;
    }
    let sent = messages[newest_at].timestamp;
    let mut wake: Option<i64> = None;
    let dues = [
        sent.saturating_add(STATUS_FIRST_WAIT),
        sent.saturating_add(STATUS_HANDOFF).saturating_add(1),
    ];
    for due in dues {
        if due <= now {
            continue;
        }
        let due_rows = status_rows(messages, chat_kind, account_receipts_off, due, false);
        if due_rows.is_empty() {
            continue;
        }
        wake = Some(match wake {
            Some(have) => have.min(due),
            None => due,
        });
    }
    wake
}

/// Whether a status word was showing at the moment `messages[newest_at]` was
/// sent. Walks our earlier messages in order, so a long chat does not recurse.
fn word_showing_before(
    messages: &[Message],
    newest_at: usize,
    chat_kind: crate::model::ChatKind,
    account_receipts_off: bool,
) -> bool {
    let time = messages[newest_at].timestamp;
    let outgoing: Vec<usize> = messages[..newest_at]
        .iter()
        .enumerate()
        .filter(|(_, message)| outgoing_bubble(message))
        .map(|(index, _)| index)
        .collect();
    if outgoing.is_empty() {
        return false;
    }
    let mut showing_before = false;
    let mut has_rank = false;
    for (n, &index) in outgoing.iter().enumerate() {
        let message = &messages[index];
        let shown = display_delivery(message.status, true, chat_kind, account_receipts_off);
        if status_rank(shown).is_some() {
            has_rank = true;
        }
        let next = outgoing.get(n + 1).copied();
        let end = next.unwrap_or(newest_at);
        if messages[index + 1..end].iter().any(incoming_reply) {
            showing_before = false;
            if next.is_none() {
                return false;
            }
            continue;
        }
        let end_time = next.map(|next| messages[next].timestamp).unwrap_or(time);
        let age = end_time.saturating_sub(message.timestamp);
        let just_sent =
            matches!(message.status, Delivery::Pending | Delivery::Sent) && age <= STATUS_HANDOFF;
        let first_wait = !showing_before && age < STATUS_FIRST_WAIT;
        let showing_after = !just_sent && !first_wait && has_rank;
        if next.is_none() {
            return showing_after;
        }
        showing_before = showing_after;
    }
    false
}

/// How long (seconds) a message we just sent keeps the older state words
/// away while it is still only sending or sent. Delivered and read show at
/// once. See [`STATUS_FIRST_WAIT`] for the separate wait when no word was up.
pub(super) const STATUS_HANDOFF: i64 = 10;

/// How long (seconds) after a send before the first status word may show,
/// when no word was showing as that message went out.
pub(super) const STATUS_FIRST_WAIT: i64 = 5;

/// Whether our message keeps a glyph beside its clock: while it is sending,
/// and when it failed. Every other state is a word, or nothing.
pub(super) fn keeps_glyph(message: &Message) -> bool {
    message.from_me && matches!(message.status, Delivery::Pending | Delivery::Failed)
}

/// The word, and the clock beside it once the state was late enough to say.
pub(super) fn split_status(text: &str) -> (&str, Option<&str>) {
    match text.split_once(" • ") {
        Some((word, time)) => (word, Some(time)),
        None => (text, None),
    }
}

/// Gap between a bold status word and the regular-weight time beside it.
pub(super) const STATUS_TIME_GAP: f32 = 4.0;

/// Width of a status line: the word in bold, the time beside it regular.
pub(super) fn status_span(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    let (word, stamp) = split_status(text);
    let word = ui
        .painter()
        .layout_no_wrap(word.to_owned(), theme::bold(size), Color32::WHITE)
        .size()
        .x;
    match stamp {
        Some(stamp) => {
            word + STATUS_TIME_GAP
                + ui.painter()
                    .layout_no_wrap(stamp.to_owned(), theme::regular(size), Color32::WHITE)
                    .size()
                    .x
        }
        None => word,
    }
}

/// How far a leaving status word rises, in points.
const STATUS_LEAVE_RISE: f32 = 8.0;
/// The size a leaving status word shrinks to.
const STATUS_LEAVE_SCALE: f32 = 0.6;

#[derive(Clone)]
struct HeldStatus {
    text: String,
    delivery: Delivery,
}

fn status_leave_id(chat: &str, message: &str) -> egui::Id {
    egui::Id::new(("status-leave", chat, message))
}

/// 1 while this message says its state, easing to 0 once it gives the word
/// up. The first frame a word is shown is already 1, so a new label appears
/// as it does today. Reduced motion snaps. One call per frame moves the
/// spring; a later call the same frame returns that value.
fn sync_status_word(
    ctx: &egui::Context,
    chat: &str,
    message: &str,
    live: Option<&str>,
    delivery: Delivery,
) -> f32 {
    let id = status_leave_id(chat, message);
    let frame = ctx.cumulative_frame_nr();
    if let Some((seen, value)) = ctx.data(|data| data.get_temp::<(u64, f32)>(id.with("frame")))
        && seen == frame
    {
        return value;
    }
    if let Some(text) = live {
        ctx.data_mut(|data| {
            data.insert_temp(
                id.with("word"),
                HeldStatus {
                    text: text.to_owned(),
                    delivery,
                },
            );
            data.insert_temp(id.with("armed"), true);
        });
    }
    let armed = ctx
        .data(|data| data.get_temp::<bool>(id.with("armed")))
        .unwrap_or(false);
    let value = if live.is_some() || armed {
        let shown = live.is_some();
        let value = theme::animate(ctx, id, shown, theme::MOTION_QUICK);
        if !shown && value <= 0.0 {
            ctx.data_mut(|data| {
                data.remove::<bool>(id.with("armed"));
                data.remove::<HeldStatus>(id.with("word"));
            });
            theme::forget_motion(ctx, id);
        }
        value
    } else {
        0.0
    };
    ctx.data_mut(|data| data.insert_temp(id.with("frame"), (frame, value)));
    value
}

fn held_status(ctx: &egui::Context, chat: &str, message: &str) -> Option<(String, Delivery)> {
    ctx.data(|data| data.get_temp::<HeldStatus>(status_leave_id(chat, message).with("word")))
        .map(|held| (held.text, held.delivery))
}

/// 1 while the clock under this bubble is shown, easing to 0 once it gives
/// way. The first frame it is shown is already 1. Reduced motion snaps. One
/// call per frame moves the spring; a later call the same frame returns that
/// value.
fn sync_under_time(ctx: &egui::Context, chat: &str, message: &str, live: bool) -> f32 {
    let id = egui::Id::new(("under-time", chat, message));
    let frame = ctx.cumulative_frame_nr();
    if let Some((seen, value)) = ctx.data(|data| data.get_temp::<(u64, f32)>(id.with("frame")))
        && seen == frame
    {
        return value;
    }
    if live {
        ctx.data_mut(|data| data.insert_temp(id.with("armed"), true));
    }
    let armed = ctx
        .data(|data| data.get_temp::<bool>(id.with("armed")))
        .unwrap_or(false);
    let value = if live || armed {
        let value = theme::animate(ctx, id, live, theme::MOTION_QUICK);
        if !live && value <= 0.0 {
            ctx.data_mut(|data| data.remove::<bool>(id.with("armed")));
            theme::forget_motion(ctx, id);
        }
        value
    } else {
        0.0
    };
    ctx.data_mut(|data| data.insert_temp(id.with("frame"), (frame, value)));
    value
}

/// The status word to draw, and how present it is. `None` once a word that
/// gave way has finished leaving. A word that is still said is fully present
/// on the frame it first appears.
pub(super) fn status_line(
    ctx: &egui::Context,
    view: &View<'_>,
    message: &Message,
) -> Option<(String, Delivery, f32)> {
    if !message.from_me {
        return None;
    }
    let shown = shown_delivery(view, message);
    let live = message_status_text(view, message);
    let presence = sync_status_word(ctx, &view.chat.id, &message.id, live.as_deref(), shown);
    if let Some(text) = live {
        return Some((text, shown, presence));
    }
    if presence <= 0.0 {
        return None;
    }
    held_status(ctx, &view.chat.id, &message.id).map(|(text, delivery)| (text, delivery, presence))
}

/// Draws our message's status `text` with its right edge at `right`, centred
/// on `y`. When the state has just moved on the new word eases in, sliding up
/// into place, as the old one eases out and away. A word that is giving way
/// (`presence` under 1) shrinks, rises, and fades instead. At 1 the draw is
/// the steady one.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_status_label(
    ui: &egui::Ui,
    view: &View<'_>,
    message: &Message,
    shown: Delivery,
    text: &str,
    anchor: (f32, f32),
    font: &egui::FontId,
    colour: Color32,
    presence: f32,
) {
    paint_status_label_with(
        ui, view, message, shown, text, anchor, font, colour, presence, None,
    );
}

/// [`paint_status_label`]. With `arrives` the caller fades and reveals the new
/// word itself (as the time under a bubble arrives), so it is drawn steady;
/// the word it replaces still slides away, painted with `arrives`, the
/// painter from before that fade.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_status_label_with(
    ui: &egui::Ui,
    view: &View<'_>,
    message: &Message,
    shown: Delivery,
    text: &str,
    anchor: (f32, f32),
    font: &egui::FontId,
    colour: Color32,
    presence: f32,
    arrives: Option<&egui::Painter>,
) {
    if presence >= 1.0 - 1.0e-3 {
        paint_status_word(
            ui, view, message, shown, text, anchor, font, colour, arrives,
        );
        return;
    }
    paint_leaving_status(ui, text, anchor, font, colour, presence);
}

/// The steady status word. A change of state slides the new word up into
/// place as the old one slides away.
#[allow(clippy::too_many_arguments)]
fn paint_status_word(
    ui: &egui::Ui,
    view: &View<'_>,
    message: &Message,
    shown: Delivery,
    text: &str,
    (right, y): (f32, f32),
    font: &egui::FontId,
    colour: Color32,
    arrives: Option<&egui::Painter>,
) {
    let paint = |painter: &egui::Painter, text: &str, colour: Color32, y: f32| {
        let (word, stamp) = split_status(text);
        let word_galley = painter.layout_no_wrap(word.to_owned(), theme::bold(font.size), colour);
        let stamp_galley = stamp.map(|stamp| {
            painter.layout_no_wrap(stamp.to_owned(), theme::regular(font.size), colour)
        });
        let word_size = word_galley.size();
        let extra = stamp_galley
            .as_ref()
            .map_or(0.0, |galley| STATUS_TIME_GAP + galley.size().x);
        let mut x = right - word_size.x - extra;
        painter.galley(pos2(x, y - word_size.y / 2.0), word_galley, colour);
        if let Some(galley) = stamp_galley {
            x += word_size.x + STATUS_TIME_GAP;
            painter.galley(pos2(x, y - galley.size().y / 2.0), galley, colour);
        }
    };
    let Some((progress, before)) = status_motion(ui, view, message, shown) else {
        paint(ui.painter(), text, colour, y);
        return;
    };
    let t = theme::ease_out(progress);
    if arrives.is_some() {
        paint(ui.painter(), text, colour, y);
    } else {
        paint(
            ui.painter(),
            text,
            colour.gamma_multiply(t),
            y + STATUS_SLIDE * (1.0 - t),
        );
    }
    if let Some(old) = status_word(view.locale, before) {
        paint(
            arrives.unwrap_or(ui.painter()),
            &old,
            colour.gamma_multiply(1.0 - t),
            y - STATUS_SLIDE * t,
        );
    }
    ui.ctx().request_repaint();
}

/// Rise, scale, and fade for a line on its way out. `presence` is 1 when it
/// is fully there and 0 when it is gone.
fn leaving_motion(presence: f32) -> (f32, f32, f32) {
    let t = presence.clamp(0.0, 1.0);
    let rise = STATUS_LEAVE_RISE * (1.0 - t);
    let scale = STATUS_LEAVE_SCALE + (1.0 - STATUS_LEAVE_SCALE) * t;
    (rise, scale, t)
}

/// Scales shapes painted since `first` about `pivot`.
fn scale_shapes(
    ui: &egui::Ui,
    layer: egui::LayerId,
    first: egui::layers::ShapeIdx,
    pivot: egui::Pos2,
    scale: f32,
) {
    let transform = egui::emath::TSTransform::from_translation(pivot.to_vec2())
        * egui::emath::TSTransform::from_scaling(scale)
        * egui::emath::TSTransform::from_translation(-pivot.to_vec2());
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        let end = list.next_idx();
        for index in first.0..end.0 {
            list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                clipped.shape.transform(transform);
            });
        }
    });
}

/// A status word on its way out: smaller, higher, and fading. `presence` is
/// 1 when it is fully there and 0 when it is gone.
fn paint_leaving_status(
    ui: &egui::Ui,
    text: &str,
    (right, y): (f32, f32),
    font: &egui::FontId,
    colour: Color32,
    presence: f32,
) {
    let (rise, scale, t) = leaving_motion(presence);
    let colour = colour.gamma_multiply(t);
    let y = y - rise;
    let width = status_span(ui, text, font.size);
    let pivot = pos2(right - width / 2.0, y);
    let layer = ui.layer_id();
    let first = ui.ctx().graphics(|graphics| {
        graphics
            .get(layer)
            .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
    });
    let (word, stamp) = split_status(text);
    let word_galley = ui
        .painter()
        .layout_no_wrap(word.to_owned(), theme::bold(font.size), colour);
    let stamp_galley = stamp.map(|stamp| {
        ui.painter()
            .layout_no_wrap(stamp.to_owned(), theme::regular(font.size), colour)
    });
    let word_size = word_galley.size();
    let extra = stamp_galley
        .as_ref()
        .map_or(0.0, |galley| STATUS_TIME_GAP + galley.size().x);
    let mut x = right - word_size.x - extra;
    ui.painter()
        .galley(pos2(x, y - word_size.y / 2.0), word_galley, colour);
    if let Some(galley) = stamp_galley {
        x += word_size.x + STATUS_TIME_GAP;
        ui.painter()
            .galley(pos2(x, y - galley.size().y / 2.0), galley, colour);
    }
    scale_shapes(ui, layer, first, pivot, scale);
    ui.ctx().request_repaint();
}

/// The clock under a bubble on its way out: the same shrink as a status word.
fn paint_leaving_line(
    ui: &egui::Ui,
    text: &str,
    (right, y): (f32, f32),
    font: egui::FontId,
    colour: Color32,
    presence: f32,
) {
    let (rise, scale, t) = leaving_motion(presence);
    let colour = colour.gamma_multiply(t);
    let y = y - rise;
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, colour);
    let size = galley.size();
    let pivot = pos2(right - size.x / 2.0, y);
    let layer = ui.layer_id();
    let first = ui.ctx().graphics(|graphics| {
        graphics
            .get(layer)
            .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
    });
    ui.painter()
        .galley(pos2(right - size.x, y - size.y / 2.0), galley, colour);
    scale_shapes(ui, layer, first, pivot, scale);
    ui.ctx().request_repaint();
}

/// Draws the delivery ticks, in `plain` for the states that are not read or
/// failed. A live advance scales the new glyph in about its centre with a
/// fade, and a change to read blends the colour.
pub(super) fn tick_motion(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    shown: Delivery,
    rect: Rect,
    plain: Color32,
) {
    let Some((progress, before)) = status_motion(ui, view, message, shown) else {
        widgets::ticks_in(ui, &view.palette, rect, shown, plain);
        return;
    };
    let t = theme::ease_out(progress);
    let layer = ui.layer_id();
    let first_shape = ui.ctx().graphics(|graphics| {
        graphics
            .get(layer)
            .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
    });
    let same_glyph = matches!(
        before,
        Delivery::Delivered | Delivery::Read | Delivery::Played
    ) && matches!(
        shown,
        Delivery::Delivered | Delivery::Read | Delivery::Played
    );
    if same_glyph {
        // Only the colour moves, from the old state's to the new one's.
        let palette = &view.palette;
        let colour = |status: Delivery| match status {
            Delivery::Read | Delivery::Played => palette.read,
            _ => plain,
        };
        let blended = colour(before).lerp_to_gamma(colour(shown), t);
        widgets::ticks_in(ui, palette, rect, Delivery::Sent, blended);
    } else {
        let old_opacity = ui.opacity();
        ui.multiply_opacity(t);
        widgets::ticks_in(ui, &view.palette, rect, shown, plain);
        ui.set_opacity(old_opacity);
        let scale = 0.7 + 0.3 * t;
        let pivot = rect.center();
        let transform = egui::emath::TSTransform::from_translation(pivot.to_vec2())
            * egui::emath::TSTransform::from_scaling(scale)
            * egui::emath::TSTransform::from_translation(-pivot.to_vec2());
        ui.ctx().graphics_mut(|graphics| {
            let list = graphics.entry(layer);
            let end = list.next_idx();
            for index in first_shape.0..end.0 {
                list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                    clipped.shape.transform(transform);
                });
            }
        });
    }
    ui.ctx().request_repaint();
}

/// Where the message being edited in its own bubble is kept: its id and the
/// text so far. The state belongs to the view, so nothing reaches the app
/// until the edit is saved.
pub(super) fn inline_edit_slot(chat: &str) -> egui::Id {
    egui::Id::new(("inline-edit", chat))
}

/// Whether a double-click edits this message in its bubble: our own text,
/// inside the edit window. A mentioning message edits through the composer,
/// which keeps its mentions.
pub(super) fn can_edit_inline(view: &View<'_>, message: &Message) -> bool {
    message.from_me
        && matches!(message.content, Content::Text { .. })
        && message.mentions.is_empty()
        && view.now - message.timestamp <= crate::app::EDIT_WINDOW.as_secs() as i64
}

/// Opens the message's text for editing in its bubble.
pub(super) fn start_inline_edit(ctx: &egui::Context, view: &View<'_>, message: &Message) {
    let Content::Text { text, .. } = &message.content else {
        return;
    };
    // The body's size as it was drawn, so the bubble keeps it until the
    // text outgrows it.
    let body =
        ctx.data(|data| data.get_temp::<Rect>(bubble_id(&view.chat.id, &message.id).with("body")));
    let slot = inline_edit_slot(&view.chat.id);
    ctx.data_mut(|data| {
        data.insert_temp(slot, (message.id.clone(), text.clone()));
        data.insert_temp(
            slot.with("size"),
            body.map_or(Vec2::ZERO, |body| body.size()),
        );
    });
    ctx.request_repaint();
}

/// How wide the editor of `text` is: as wide as the body was drawn, or the
/// text's own width once it outgrows that, with the time on its last line
/// when it fits there as it does beside the text. Never past `width`.
/// Returns the width and whether the time fits on the last line.
///
/// The rule is [`rich_body`]'s, so the first frame of an edit draws the
/// bubble at the size it had. No room is added for the caret: the field
/// paints it a point past its edge, inside the bubble's padding, and egui
/// wraps a line only once it is half a point wider than the field.
pub(super) fn inline_editor_width(
    text_width: f32,
    last_row: f32,
    drawn: f32,
    width: f32,
    reserve: Option<f32>,
) -> (f32, bool) {
    let inline = reserve.filter(|reserve| last_row + 8.0 + reserve <= width);
    let needed = match inline {
        Some(reserve) => text_width.max(last_row + 8.0 + reserve),
        None => text_width,
    };
    (needed.max(drawn).min(width), inline.is_some())
}

/// A small label over the bubble being edited, so it is clear that typing
/// goes into it and not into the composer. It floats over the transcript,
/// so the bubble keeps its place and size, on the layers of the edit: a
/// panel or a menu opened over the chat covers it.
pub(super) fn editing_label(
    ui: &egui::Ui,
    view: &View<'_>,
    message: &Message,
    editor: egui::Id,
    at: Rect,
) {
    let ctx = ui.ctx();
    let id = editor.with("label");
    let shown = theme::animate(ctx, id, true, theme::MOTION_QUICK);
    // Where the bubble was last drawn, moved with the editor in case the
    // row has moved since.
    let bubble = ctx
        .data(|data| data.get_temp::<Rect>(bubble_id(&view.chat.id, &message.id).with("rect")))
        .zip(ctx.data(|data| data.get_temp::<Rect>(editor.with("rect"))))
        .map_or(at, |(bubble, before)| bubble.translate(at.min - before.min));
    ctx.data_mut(|data| data.insert_temp(editor.with("rect"), at));
    let (anchor, pivot) = if view.on_right(message) {
        (bubble.right_top(), egui::Align2::RIGHT_BOTTOM)
    } else {
        (bubble.left_top(), egui::Align2::LEFT_BOTTOM)
    };
    let label = crate::i18n::gettext(view.locale, "Editing message");
    // It floats over the chat, above the bubble, so in the chat's colours.
    let palette = view.chat_palette;
    let (scrim, _) = edit_focus_layers(&view.chat.id);
    ctx.set_sublayer(scrim, egui::LayerId::new(scrim.order, id));
    egui::Area::new(id)
        .order(scrim.order)
        .interactable(false)
        .fixed_pos(anchor + vec2(0.0, -6.0 + 4.0 * (1.0 - shown)))
        .pivot(pivot)
        .constrain_to(ui.clip_rect())
        .show(ctx, |ui| {
            ui.multiply_opacity(shown);
            widgets::menu_frame(&palette)
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (icon, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        theme::paint_icon(ui, Icon::Pencil, icon, 12.0, palette.accent);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(label.as_ref())
                                    .font(theme::semibold(theme::TEXT_CAPTION))
                                    .color(palette.accent),
                            )
                            .selectable(false)
                            .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    });
                });
        });
}

/// How long the rest of the chat takes to recede behind a message edited in
/// its bubble, and to come back once the edit ends: a panel's time, and
/// quicker on the way back, as a surface closes.
pub(super) const EDIT_FOCUS_IN: f32 = theme::MOTION_PANEL;
pub(super) const EDIT_FOCUS_OUT: f32 = theme::MOTION_PANEL * theme::CLOSE;

/// The layers the chat recedes on while a message is edited in its bubble:
/// the scrim over the whole conversation, and the edited row, kept directly
/// above the scrim and below menus opened after it.
pub(super) fn edit_focus_layers(chat: &str) -> (egui::LayerId, egui::LayerId) {
    let id = egui::Id::new(("edit-focus", chat));
    (
        egui::LayerId::new(egui::Order::Foreground, id),
        egui::LayerId::new(egui::Order::Foreground, id.with("row")),
    )
}

/// Where the open chat's transcript was laid out this frame, top to bottom.
/// Own balloons shade down it, and a lifted one, clipped to less, still does.
pub(super) fn transcript_span_id(chat: &str) -> egui::Id {
    in_window(egui::Id::new(("transcript-span", chat)))
}

/// The message edited in its bubble, and how far the rest of the chat has
/// receded behind it, from 0 to 1. The chat recedes while the editor has
/// the keyboard, or is about to take it, and comes back once the edit ends,
/// the bubble staying lifted until it has. Asked every frame the chat
/// shows, so the first edit fades in as later ones do; at once with a
/// screen reader.
pub(super) fn edit_focus(ctx: &egui::Context, chat: &str) -> Option<(String, f32)> {
    let slot = inline_edit_slot(chat);
    let editing = ctx
        .data(|data| data.get_temp::<(String, String)>(slot))
        .map(|(id, _)| id)
        .filter(|id| {
            let editor = bubble_id(chat, id).with("inline-editor");
            ctx.memory(|memory| memory.has_focus(editor))
                || !ctx.data(|data| data.get_temp::<bool>(editor.with("seen")).unwrap_or(false))
        });
    let kept = slot.with("focus");
    let seconds = if editing.is_some() {
        EDIT_FOCUS_IN
    } else {
        EDIT_FOCUS_OUT
    };
    let shown = theme::animate(ctx, kept.with("shown"), editing.is_some(), seconds);
    match editing {
        Some(id) => {
            ctx.data_mut(|data| data.insert_temp(kept, id.clone()));
            Some((id, shown))
        }
        None if shown > 0.0 => ctx
            .data(|data| data.get_temp::<String>(kept))
            .map(|id| (id, shown)),
        None => {
            ctx.data_mut(|data| data.remove::<String>(kept));
            None
        }
    }
}

/// The scrim's colour: the palette's shadow at 22% in a light theme and 40%
/// in a dark one, where the bubble needs more to stand out.
pub(super) fn edit_focus_shade(palette: &Palette) -> Color32 {
    let [r, g, b, _] = palette.shadow.to_srgba_unmultiplied();
    let weight: f32 = if palette.dark { 0.40 } else { 0.22 };
    Color32::from_rgba_unmultiplied(r, g, b, (weight * 255.0).round() as u8)
}

/// Recedes the chat behind a message edited in its bubble: a scrim over the
/// whole conversation, header and composer included, over a frost of it
/// where the window can frost (never on macOS, whose single Metal pass
/// cannot read back what it drew). The edited row is drawn on the layer
/// just above it, and the "Editing message" label above that. The scrim
/// holds no widgets, so clicks and scrolling reach what lies under it as
/// they did.
pub(super) fn paint_edit_focus(
    ctx: &egui::Context,
    palette: &Palette,
    chat: &str,
    card: Rect,
    radius: impl Into<egui::CornerRadius>,
) {
    let radius = radius.into();
    // The veil frosted the whole chat, a full-size target held for nothing
    // once the edit ends: it goes after the first frame without it.
    let veiled = inline_edit_slot(chat).with("veiled");
    let Some((_, shown)) = edit_focus(ctx, chat) else {
        if ctx
            .data_mut(|data| data.remove_temp::<bool>(veiled))
            .is_some()
        {
            crate::ui::glass::release_after_paint(ctx);
        }
        return;
    };
    let begun = ctx.data_mut(|data| {
        let begun = data.get_temp::<bool>(veiled).is_none();
        data.insert_temp(veiled, true);
        begun
    });
    let (scrim, row) = edit_focus_layers(chat);
    ctx.set_sublayer(scrim, row);
    // A panel already open over the chat stays over it, the scrim included.
    if begun {
        super::super::pane::raise_open(ctx);
    }
    let painter = ctx.layer_painter(scrim).with_clip_rect(card);
    painter.add(crate::ui::glass::veil(
        card,
        crate::ui::corner_span(radius),
        shown,
    ));
    painter.rect_filled(
        card,
        radius,
        edit_focus_shade(palette).gamma_multiply(shown),
    );
}

/// Draws the editor in place of the message's text when it is being edited.
/// Enter saves, Shift+Enter breaks the line, Escape or a click elsewhere
/// puts the old text back. The bubble keeps the size it had and grows only
/// as the text outgrows it, with the time beside the last line where it
/// was. Returns `None` when this message is not being edited, else the
/// footer's place on the last line, as [`rich_body`] does.
pub(super) fn inline_editor(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    width: f32,
    reserve: Option<f32>,
    actions: &mut Vec<Action>,
) -> Option<Option<Rect>> {
    let slot = inline_edit_slot(&view.chat.id);
    let (id, mut text) = ui
        .ctx()
        .data(|data| data.get_temp::<(String, String)>(slot))?;
    if id != message.id {
        return None;
    }
    let drawn = ui
        .ctx()
        .data(|data| data.get_temp::<Vec2>(slot.with("size")))
        .unwrap_or(Vec2::ZERO);
    let palette = view.palette;
    let editor = bubble_id(&view.chat.id, &message.id).with("inline-editor");
    let focused = ui.memory(|memory| memory.has_focus(editor));
    let (save, cancel) = if focused {
        ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Key::Enter),
                input.consume_key(Modifiers::NONE, Key::Escape),
            )
        })
    } else {
        (false, false)
    };
    // Measured as it would wrap in the widest bubble, then drawn no wider
    // than that needs, so the bubble does not jump to its widest. The field
    // lays its text out the same way, so what was measured is what it draws.
    let font = theme::regular(BODY_SIZE);
    let lay_out = |ui: &egui::Ui, text: &str, wrap: f32| {
        ui.fonts_mut(|fonts| fonts.layout(text.to_owned(), font.clone(), palette.text, wrap))
    };
    let measured = lay_out(ui, &text, width);
    let last_row = measured.rows.last().map_or(0.0, |row| row.row.size.x);
    // The time stays beside the last line where the body put it there:
    // right-to-left text keeps it beside a single line only, and text under
    // a quote or a preview spans the card, as in `rich_body`.
    let card = quote_inside(&view.palette, message)
        || matches!(
            &message.content,
            Content::Text {
                preview: Some(_),
                ..
            }
        );
    let single = measured.rows.len() == 1 && !card;
    let reserve = reserve.filter(|_| !crate::bidi::message_rtl(&text) || single);
    let (fitted, inline) =
        inline_editor_width(measured.size().x, last_row, drawn.x, width, reserve);
    let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, wrap: f32| {
        lay_out(ui, buffer.as_str(), wrap)
    };
    let output = egui::TextEdit::multiline(&mut text)
        .id(editor)
        .frame(Frame::NONE)
        .margin(Margin::ZERO)
        .font(theme::regular(BODY_SIZE))
        .text_color(palette.text)
        .desired_rows(1)
        .desired_width(fitted)
        // No shorter than the body was either, such as a big emoji-only
        // line, until the text needs more.
        .min_size(vec2(0.0, drawn.y))
        .layouter(&mut layouter)
        .show(ui);
    editing_label(ui, view, message, editor, output.response.rect);
    let first = !ui
        .ctx()
        .data(|data| data.get_temp::<bool>(editor.with("seen")).unwrap_or(false));
    if first {
        // Start with the caret after the text, and keep the field up to date
        // with the focus from here on.
        output.response.request_focus();
        let mut state = output.state.clone();
        let end = egui::text::CCursor::new(text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ui.ctx(), editor);
        ui.ctx()
            .data_mut(|data| data.insert_temp(editor.with("seen"), true));
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(slot, (id.clone(), text.clone())));
    let finish = |ctx: &egui::Context| {
        ctx.data_mut(|data| {
            data.remove::<(String, String)>(slot);
            data.remove::<Vec2>(slot.with("size"));
            data.remove::<bool>(editor.with("seen"));
            data.remove::<Rect>(editor.with("rect"));
        });
    };
    let lost = output.response.lost_focus() && !save && !cancel;
    if save {
        let saved = text.trim().to_owned();
        let unchanged = matches!(&message.content, Content::Text { text, .. } if *text == saved);
        if !saved.is_empty() && !unchanged {
            actions.push(Action::SaveEdit {
                chat: view.chat.id.clone(),
                id: message.id.clone(),
                text: saved,
            });
        }
        finish(ui.ctx());
    } else if cancel || lost {
        finish(ui.ctx());
    }
    let rect = output.response.rect;
    Some(inline.then(|| {
        Rect::from_min_max(
            pos2(rect.right() - reserve.unwrap_or(0.0), rect.bottom() - 15.0),
            rect.right_bottom(),
        )
    }))
}

/// Where a video was drawn in its bubble, the rect the viewer flies from and
/// back to.
pub fn video_flight_id(chat: &str, message: &str) -> egui::Id {
    bubble_id(chat, message).with("video-flight")
}

/// Empties the message's picture while the viewer flies it, so it is not seen
/// twice: everything painted until [`show_source`] is drawn clear. Returns the
/// opacity to give back.
pub(super) fn hide_source(ui: &mut egui::Ui, message: &Message) -> f32 {
    let before = ui.opacity();
    if crate::ui::image_preview::source_hidden(ui.ctx(), &message.chat, &message.id) {
        ui.set_opacity(0.0);
    }
    before
}

/// Gives back what [`hide_source`] took.
pub(super) fn show_source(ui: &mut egui::Ui, opacity: f32) {
    ui.set_opacity(opacity);
}

/// Lets go of what a message's row left in `ctx.data` once the row has left the
/// layout. egui never frees temporary data, and every message that was ever on
/// screen would keep a dozen entries for the whole session. These are only
/// where the row's parts were last drawn, and the row writes them again
/// whenever it is laid out. Left alone: the arrival spring's start (without it
/// an old message would spring in again), the time toggle (the reader's own
/// choice), and the menu and reaction rects (a popup may still be anchored
/// to them).
pub(super) fn forget_bubble(ctx: &egui::Context, chat: &str, message: &str) {
    let id = bubble_id(chat, message);
    ctx.data_mut(|data| {
        for part in [
            "rect",
            "footer",
            "picture",
            "preview",
            "quote",
            "card",
            "call-box",
            "album-tile",
            "video-flight",
            "forwarded",
            "carousel-viewport",
        ] {
            data.remove::<Rect>(id.with(part));
        }
        data.remove::<bool>(id.with("swiping"));
        data.remove::<bool>(id.with("video-flight").with("note"));
    });
}

/// A Nothing bubble's room around its text.
pub(super) const NOTHING_TEXT_MARGIN: Margin = Margin::symmetric(14, 10);

/// Room between a call bubble's edge and the chip that holds its glyph
/// and words.
pub(super) const CALL_BUBBLE_PAD: i8 = 4;
