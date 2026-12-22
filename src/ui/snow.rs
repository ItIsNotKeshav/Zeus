//! The Christmas and New Year look in the open chat (`crate::festive`): a
//! little snow that falls just above the composer, behind the bubbles, and
//! settles on it, where it rolls
//! into snowballs and three of them make a snowman, and the new year's
//! fireworks.
//! With `Settings::festive_direct` in a direct chat, and
//! `Settings::festive_people` in a group, each person has a snowman of their
//! own on it as well (`people`).
//!
//! egui lays the whole window out again for every frame, so what costs here
//! is the frames asked for, not the snow. Hence:
//!
//! - Falling snow asks for a [`LOOP_FRAME`](crate::motion::LOOP_FRAME) like
//!   the typing dots, and only what is thrown or held for every frame.
//! - [`REST`] seconds after the last input no more flakes come in, and once
//!   those in the air are down nothing is asked for: an idle window is as
//!   idle as without snow. The next input brings the snow back.
//! - A window in the background asks for nothing, and with motion reduced
//!   the snow only lies there.
//! - The flakes are one mesh over one small texture, and all of it goes when
//!   the look does.

pub(crate) mod people;
mod scene;

use std::time::{Duration, Instant};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2};

use crate::app::{App, Conversation};
use crate::festive::Season;
use crate::model::{Chat, ChatKind, Content, Message};
use crate::theme;
use scene::{Bit, Body, COLUMN, Kind, Place, Scene};

/// How long after the last input snow keeps falling, in seconds.
const REST: f64 = 20.0;
/// How long someone who wrote counts as about, in seconds, when WhatsApp does
/// not say whether they are online: in a group, or when they hide it.
const ABOUT: i64 = 5 * 60;
/// How long they do when it says they are not: they wrote from a notification
/// or left at once, and what they threw has yet to land.
const LINGER: i64 = 5;
/// Within this a message is news rather than history catching up.
const FRESH: i64 = 60;
/// How often who is about is looked up while frames are drawn, in seconds.
const LOOK: f64 = 1.0;
/// How long a throw waits to be seen.
const STALE: Duration = Duration::from_secs(2);

/// Someone in the open chat wrote: who, and who they replied to. Our own id
/// is `None`.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrote {
    from: Option<String>,
    to: Option<Option<String>>,
}

/// What of `messages`, about to join `conversation`, someone just wrote. Not
/// history: a chat read for the first time and old messages throw nothing.
pub(crate) fn news(conversation: &Conversation, messages: &[Message]) -> Vec<Wrote> {
    if conversation.messages.is_empty() {
        return Vec::new();
    }
    let since = crate::util::now() - FRESH;
    let mine = messages.iter().filter(|message| {
        message.timestamp >= since
            && is_written(&message.content)
            && conversation.message(&message.id).is_none()
    });
    mine.map(|message| Wrote {
        from: (!message.from_me).then(|| message.sender.clone()),
        to: message
            .quoted
            .as_ref()
            .filter(|quoted| quoted.chat.is_none())
            .map(|quoted| Some(quoted.sender.clone())),
    })
    .collect()
}

/// Whether someone wrote this, rather than it being a notice.
fn is_written(content: &Content) -> bool {
    !matches!(
        content,
        Content::Revoked | Content::DisappearingTimer { .. } | Content::Call { .. }
    )
}

/// The snow of the open chat, kept while the look is on.
pub struct Snow {
    scene: Scene,
    /// When it last moved on, and when the window last had input.
    stepped: Option<f64>,
    stirred: f64,
    /// The new year has been greeted in this run.
    greeted: bool,
    /// The account and chat its people are of.
    chat: Option<(String, String)>,
    /// When they were last looked up, and when the next of them is no longer
    /// about.
    looked: f64,
    until: Option<f64>,
    /// What was written since the last frame.
    wrote: Vec<(Instant, Wrote)>,
    /// Demos keep them throwing.
    #[cfg(any(test, feature = "demo"))]
    fight: Option<(f64, usize)>,
    /// Demos have everyone else go offline after this many seconds.
    #[cfg(any(test, feature = "demo"))]
    leave: Option<f64>,
}

impl Snow {
    /// Has whoever wrote in the open chat throw a snowball in the next frame.
    pub(crate) fn wrote(&mut self, news: Vec<Wrote>) {
        let now = Instant::now();
        self.wrote
            .extend(news.into_iter().map(|wrote| (now, wrote)));
    }
}

impl Default for Snow {
    fn default() -> Self {
        Self {
            scene: Scene::new(),
            stepped: None,
            stirred: 0.0,
            greeted: false,
            chat: None,
            looked: f64::NEG_INFINITY,
            until: None,
            wrote: Vec::new(),
            #[cfg(any(test, feature = "demo"))]
            fight: None,
            #[cfg(any(test, feature = "demo"))]
            leave: None,
        }
    }
}

/// The frames a scene asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    /// Nothing moves.
    Still,
    /// Snow falls: the slow frames of looping decoration.
    Loop,
    /// Something is held, thrown or bursting.
    Every,
}

impl Pace {
    fn of(scene: &Scene, falling: bool) -> Self {
        if scene.lively() {
            Self::Every
        } else if falling || scene.moving() {
            Self::Loop
        } else {
            Self::Still
        }
    }
}

/// The snow's own colours: white on a dark chat, and on a light one a cool
/// grey that still reads as snow.
#[derive(Clone, Copy)]
struct Tints {
    flake: Color32,
    top: Color32,
    foot: Color32,
    rim: Color32,
}

impl Tints {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                flake: Color32::from_white_alpha(205),
                top: Color32::from_rgb(0xf6, 0xfa, 0xff),
                foot: Color32::from_rgb(0xc4, 0xd3, 0xe8),
                rim: Color32::from_rgba_unmultiplied(0xc4, 0xd3, 0xe8, 90),
            }
        } else {
            Self {
                flake: Color32::from_rgba_unmultiplied(0x86, 0xa3, 0xc6, 190),
                top: Color32::WHITE,
                foot: Color32::from_rgb(0xbd, 0xd2, 0xea),
                rim: Color32::from_rgba_unmultiplied(0x7a, 0x99, 0xc0, 215),
            }
        }
    }
}

/// The fireworks' colours; the last is the glitter among the others.
const HUES: [Color32; 6] = [
    Color32::from_rgb(0xff, 0x5d, 0x5d),
    Color32::from_rgb(0xff, 0xc2, 0x3d),
    Color32::from_rgb(0x4c, 0xd9, 0x8a),
    Color32::from_rgb(0x4d, 0xa8, 0xff),
    Color32::from_rgb(0xd0, 0x7b, 0xff),
    Color32::from_rgb(0xff, 0xf4, 0xd6),
];

/// The falling snow, drawn over the wallpaper and beneath the messages, and
/// the scene's step for this frame.
pub(super) fn fall(app: &mut App, ui: &egui::Ui, chat: &Chat) {
    let on = app.festive().is_some();
    let ctx = ui.ctx().clone();
    let shown = theme::animate(&ctx, shown_id(), on, theme::MOTION_SCREEN);
    if !on && shown <= 0.0 {
        if app.snow.take().is_some() {
            ctx.data_mut(|data| data.remove::<egui::TextureHandle>(texture_id()));
        }
        return;
    }
    app.snow.get_or_insert_default();
    gather(app, &ctx, chat);
    let snow = app.snow.get_or_insert_default();
    let area = ui.max_rect();
    let (now, stirred) = ctx.input(|input| (input.time, !input.events.is_empty()));
    if stirred || snow.stepped.is_none() {
        snow.stirred = now;
    }
    let passed = (now - snow.stepped.unwrap_or(now)).max(0.0) as f32;
    snow.stepped = Some(now);
    let calm = crate::motion::reduced(&ctx);
    let awake = now - snow.stirred < REST;
    if calm {
        snow.scene.flakes.clear();
        snow.scene.regrow(passed);
        snow.scene.people.still();
    }
    snow.scene.step(passed, on && awake && !calm);
    greet(app, &ctx);
    let Some(snow) = &app.snow else {
        return;
    };
    match Pace::of(&snow.scene, on && awake && !calm) {
        Pace::Every => crate::motion::request_frame(&ctx),
        Pace::Loop => crate::motion::request_loop_frame(&ctx),
        Pace::Still => {}
    }
    if snow.scene.flakes.is_empty() {
        return;
    }
    let tint = Tints::new(app.palette.dark).flake.gamma_multiply(shown);
    let mut mesh = Mesh::with_texture(texture(&ctx));
    for flake in &snow.scene.flakes {
        let at = area.min + vec2(flake.x, flake.y);
        let (cell, size) = if flake.star {
            (Cell::Star, flake.size * 2.0)
        } else {
            (Cell::Dot, flake.size * 1.3)
        };
        let tint = tint.gamma_multiply(snow.scene.shows(flake));
        quad(&mut mesh, cell, at, size, tint);
    }
    ui.painter().add(Shape::mesh(mesh));
}

/// Brings the snowmen up to date with who is about in `chat`, and has those
/// who wrote throw.
fn gather(app: &mut App, ctx: &egui::Context, chat: &Chat) {
    let now = ctx.input(|input| input.time);
    #[cfg(any(test, feature = "demo"))]
    if let Some(snow) = &mut app.snow
        && snow.leave.is_some_and(|at| now >= at)
    {
        snow.leave = None;
        for presence in app.presence.values_mut() {
            presence.online = false;
        }
    }
    let place = (app.account().id.to_string(), chat.id.clone());
    let direct = chat.kind == ChatKind::Direct;
    let wanted = match chat.kind {
        ChatKind::Direct => app.settings.festive_direct,
        ChatKind::Group => app.settings.festive_people,
        _ => false,
    };
    let on = app.festive().is_some() && wanted;
    let Some(snow) = &mut app.snow else {
        return;
    };
    let moved = snow.chat.as_ref() != Some(&place);
    if moved {
        // Another chat's people do not walk over into this one.
        snow.scene.people = Default::default();
        snow.wrote.clear();
        snow.chat = Some(place);
    }
    if !on && snow.scene.people.all.is_empty() {
        snow.wrote.clear();
        return;
    }
    let wrote = std::mem::take(&mut snow.wrote);
    if moved || !wrote.is_empty() || !on || now - snow.looked >= LOOK {
        snow.looked = now;
        let field = snow.scene.place.field;
        let (who, until) = if on {
            about(app, chat, crate::util::now())
        } else {
            Default::default()
        };
        let most = if direct {
            people::LEAST
        } else {
            usize::from(app.settings.festive_people_most).clamp(people::LEAST, people::MOST)
        };
        let named: Vec<_> = who
            .into_iter()
            .take(most)
            .map(|id| {
                let name = app.display_name(&id);
                (id, name)
            })
            .collect();
        if let Some(snow) = &mut app.snow {
            snow.scene.people.seat(&named, most, field);
            snow.until = until.map(|left| now + left as f64 + 1.0);
        }
    } else {
        // This frame may be the last for a while.
        let left = LOOK - (now - snow.looked);
        crate::motion::request_frame_after(ctx, Duration::from_secs_f64(left.max(0.0)));
    }
    let me = app.me.clone().unwrap_or_default();
    let id = |who: Option<String>| match who {
        Some(who) if who != me => {
            if direct {
                chat.id.clone()
            } else {
                who
            }
        }
        _ => me.clone(),
    };
    let Some(snow) = &mut app.snow else {
        return;
    };
    if let Some(until) = snow.until {
        let left = Duration::from_secs_f64((until - now).max(0.0));
        crate::motion::request_frame_after(ctx, left);
    }
    // In the background, or held still, nobody sees a throw, and it is not
    // made up for later.
    let still = crate::motion::window_resting(ctx) || crate::motion::reduced(ctx);
    for (at, wrote) in wrote {
        let to = wrote.to.map(&id);
        let seen = !still && at.elapsed() < STALE;
        let people = &mut snow.scene.people;
        people.wrote(&id(wrote.from), to.as_deref(), seen);
    }
    #[cfg(any(test, feature = "demo"))]
    if let Some((next, turn)) = &mut snow.fight
        && now >= *next
        && !snow.scene.people.all.is_empty()
    {
        // Everyone writes in turn, and every fifth message is a reply.
        let people = &mut snow.scene.people;
        let ids: Vec<_> = people.all.iter().map(|one| one.id.clone()).collect();
        let to = (*turn % 5 == 4).then(|| ids[(*turn + 1) % ids.len()].as_str());
        people.wrote(&ids[*turn % ids.len()], to, true);
        (*next, *turn) = (now + 0.7, *turn + 1);
    }
}

/// Who has a snowman in `chat`: us, then the others with the latest to write
/// first, and in how many seconds the next of them is no longer about.
///
/// WhatsApp says who is online only of people asked after one by one, which
/// Zeus does as their own chat opens, and not of those who hide it. Else it
/// goes by who types and who wrote lately.
fn about(app: &App, chat: &Chat, now: i64) -> (Vec<String>, Option<i64>) {
    let me = app.me.clone().unwrap_or_default();
    if chat.id == me {
        return (vec![me], None);
    }
    let direct = chat.kind == ChatKind::Direct;
    let mut others: Vec<(String, i64)> = Vec::new();
    let mut until: Option<i64> = None;
    let mut add = |id: &str, at: i64| match others.iter_mut().find(|(other, _)| other == id) {
        Some((_, last)) => *last = at.max(*last),
        None => others.push((id.to_owned(), at)),
    };
    for (id, _) in app.typing_in(&chat.id) {
        add(if direct { &chat.id } else { &id }, now);
    }
    let presence = |id: &str| app.presence.get(id).filter(|presence| presence.known);
    let online = |id: &str| presence(id).map(|presence| presence.online);
    let messages = app.conversations.get(&chat.id).map(|open| &open.messages);
    let recent = messages
        .into_iter()
        .flat_map(|messages| messages.iter().rev())
        .take_while(|message| message.timestamp > now - ABOUT);
    for message in recent.filter(|message| !message.from_me && is_written(&message.content)) {
        // Someone known to have gone does not stay for what they wrote.
        let id = if direct { &chat.id } else { &message.sender };
        let stays = if online(id) == Some(false) {
            LINGER
        } else {
            ABOUT
        };
        let left = message.timestamp + stays - now;
        if left > 0 {
            add(id, message.timestamp);
            until = Some(until.map_or(left, |until| until.min(left)));
        }
    }
    if direct
        && online(&chat.id).is_none()
        && let Some(last) = talking(messages.map_or(&[][..], |messages| &messages[..]), now)
    {
        let left = last + ABOUT - now;
        add(&chat.id, last);
        until = Some(until.map_or(left, |until| until.max(left)));
    }
    let members = if direct {
        std::slice::from_ref(&chat.id)
    } else {
        &chat.participants[..]
    };
    for id in members.iter().filter(|id| **id != me) {
        if online(id) == Some(true) {
            add(id, 0);
        }
    }
    others.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    let others = others.into_iter().map(|(id, _)| id);
    (std::iter::once(me).chain(others).collect(), until)
}

/// When the last message was written, while two people text back and forth:
/// no pause as long as `ABOUT` since the other one last wrote.
fn talking(messages: &[Message], now: i64) -> Option<i64> {
    let mut last = None;
    let mut next = now;
    for message in messages.iter().rev() {
        if !is_written(&message.content) {
            continue;
        }
        if message.timestamp <= next - ABOUT {
            return None;
        }
        let last = *last.get_or_insert(message.timestamp);
        if !message.from_me {
            return Some(last);
        }
        next = message.timestamp;
    }
    None
}

/// Sends the fireworks up as the year turns, with a word, once.
fn greet(app: &mut App, ctx: &egui::Context) {
    if app.festive() != Some(Season::NewYear) {
        return;
    }
    if let Some(left) = crate::festive::until_new_year() {
        // One frame at midnight, however still the window is.
        ctx.request_repaint_after(left + std::time::Duration::from_secs(1));
    }
    let Some(snow) = &mut app.snow else {
        return;
    };
    if snow.greeted || !crate::festive::year_just_began() || crate::motion::window_resting(ctx) {
        return;
    }
    snow.greeted = true;
    if !crate::motion::reduced(ctx) {
        snow.scene.fireworks(12, 7.0);
    }
    app.toast(crate::i18n::gettext(app.locale, "Happy New Year!").into_owned());
}

/// What lies on the composer, drawn over it, with the pointer's hold on it.
/// `area` is the chat's, `composing` whether the field is on screen: a
/// selection's bar or a read-only note has no snow on it.
pub(super) fn settle(app: &mut App, ui: &mut egui::Ui, chat: &str, area: Rect, composing: bool) {
    let ctx = ui.ctx().clone();
    let shown = theme::animate(
        &ctx,
        shown_id().with("composer"),
        composing && app.festive().is_some(),
        theme::MOTION_PANEL,
    );
    let field = ctx.data(|data| {
        data.get_temp::<Rect>(super::conversation::composer_pill_id())
            .zip(data.get_temp::<Rect>(super::composer_rect_id()))
    });
    let Some(snow) = &mut app.snow else {
        return;
    };
    if let Some((pill, panel)) = field {
        // On whatever stands highest: the field, a strip opening over it, or
        // a list of suggestions, which has no spring of its own to follow.
        let strips = pill.top() - super::conversation::strip_room(&ctx, chat);
        let margin = f32::from(super::conversation::COMPOSER_MARGIN);
        let other = (strips - panel.top() - margin).max(0.0);
        let other = theme::animate_value(&ctx, shown_id().with("lift"), other, theme::MOTION_QUICK);
        let top = strips - other;
        snow.scene.settle_on(Place {
            width: area.width(),
            height: area.height(),
            left: pill.left() - area.left(),
            top: top - area.top(),
            field: pill.width(),
            radius: f32::from(super::conversation::COMPOSER_RADIUS).min(pill.height() / 2.0),
        });
        if shown > 0.0 {
            let origin = pos2(pill.left(), top);
            if composing {
                handle(app, ui, origin, pill.width());
            }
            paint_settled(app, ui, origin, area, shown);
        }
    } else {
        // No field yet, as in a read-only chat: the snow falls to the chat's
        // foot, and fireworks go up from there.
        snow.scene.settle_on(Place::bare(area.size()));
    }
    // Fireworks need no field to be seen over.
    let Some(snow) = app.snow.as_ref().filter(|snow| !snow.scene.bits.is_empty()) else {
        return;
    };
    let look = theme::animate(
        &ctx,
        shown_id(),
        app.festive().is_some(),
        theme::MOTION_SCREEN,
    );
    let mut painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    painter.multiply_opacity(look);
    let tints = Tints::new(app.palette.dark);
    paint_bits(&painter, texture(&ctx), area.min, &snow.scene.bits, tints);
}

/// The settled snow and what was made of it, from the field's top left at
/// `origin`.
fn paint_settled(app: &App, ui: &egui::Ui, origin: Pos2, area: Rect, shown: f32) {
    let Some(snow) = &app.snow else {
        return;
    };
    let tints = Tints::new(app.palette.dark);
    let texture = texture(ui.ctx());
    let mut painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    painter.multiply_opacity(shown);
    paint_drift(&painter, origin, &snow.scene, tints);
    for person in &snow.scene.people.all {
        if let Some((reach, shown)) = person.puddle() {
            let foot = pos2(origin.x + person.body.x, origin.y - person.body.y);
            let water = PUDDLE.gamma_multiply(shown);
            painter.add(egui::epaint::EllipseShape::filled(
                foot,
                vec2(reach * 1.5, reach * 0.28),
                water,
            ));
        }
        // Its scarf has the colour their name has in the chat.
        let wool = app.palette.sender(crate::util::hue(&person.id));
        let body = &person.body;
        paint_body(
            &painter,
            texture,
            origin,
            body,
            tints,
            app.festive(),
            Some(wool),
        );
    }
    for body in &snow.scene.bodies {
        paint_body(&painter, texture, origin, body, tints, app.festive(), None);
    }
    let mut balls = Mesh::with_texture(texture);
    for (x, y) in snow.scene.thrown() {
        let at = pos2(origin.x + x, origin.y - y);
        quad(&mut balls, Cell::Ball, at, 4.7, tints.rim);
        quad(&mut balls, Cell::Ball, at, 4.0, Color32::WHITE);
    }
    painter.add(Shape::mesh(balls));
}

/// The pointer on the snow: pressing and dragging it rolls a ball, dragging
/// a ball rolls or lifts it, letting go drops or throws it, and a click makes
/// it hop.
fn handle(app: &mut App, ui: &mut egui::Ui, origin: Pos2, width: f32) {
    let season = app.festive();
    let Some(snow) = &mut app.snow else {
        return;
    };
    let scene = &mut snow.scene;
    let on_ground = |at: Pos2| (at.x - origin.x, origin.y - at.y);
    let id = egui::Id::new("festive-snow");
    // The snow itself: only its own band over the field, so the field and
    // the messages keep every press of theirs.
    let band = Rect::from_min_max(
        pos2(origin.x + 10.0, origin.y - scene::DEPTH),
        pos2(origin.x + width - 10.0, origin.y + 1.0),
    );
    // Whose snowman it is. It takes no press, so what lies under it does.
    for person in &scene.people.all {
        let body = &person.body;
        let foot = pos2(origin.x + body.x, origin.y - body.y);
        let around = Rect::from_min_max(
            pos2(foot.x - body.reach(), foot.y - body.height()),
            pos2(foot.x + body.reach(), foot.y),
        );
        ui.interact(around, id.with(&person.id), Sense::hover())
            .on_hover_text(&person.name);
    }
    let mut touched = vec![(None, ui.interact(band, id, Sense::drag()))];
    for body in &scene.bodies {
        let foot = pos2(origin.x + body.x, origin.y - body.y);
        let around = Rect::from_min_max(
            pos2(foot.x - body.reach(), foot.y - body.height()),
            pos2(foot.x + body.reach(), foot.y),
        );
        let response = ui.interact(around, id.with(body.id), Sense::click_and_drag());
        touched.push((Some(body.id), response));
    }
    let ctx = ui.ctx();
    let (dt, pressed_at, pointer, down) = ctx.input(|input| {
        (
            input.stable_dt.min(0.1),
            input.pointer.press_origin(),
            input.pointer.latest_pos(),
            input.pointer.primary_down(),
        )
    });
    for (body, response) in &touched {
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(at) = pressed_at
        {
            let (x, y) = on_ground(at);
            // The body's box has corners its balls do not reach.
            let y = if body.is_some() && scene.body_at(x, y).is_none() {
                y.min(0.0)
            } else {
                y
            };
            scene.grab(x, y);
        }
        if let Some(body) = body
            && response.clicked()
            && scene.poke(*body)
            && !crate::motion::reduced(ctx)
        {
            match season {
                Some(Season::NewYear) => scene.fireworks(3, 0.6),
                _ => scene.gust(),
            }
        }
    }
    if scene.holding().is_some() {
        if let Some(at) = pointer.filter(|_| down) {
            let (x, y) = on_ground(at);
            scene.drag(x, y, dt);
        } else {
            scene.release();
        }
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        // The pointer may hold still while a heavy ball catches up.
        ctx.request_repaint();
    } else if touched
        .iter()
        .any(|(body, response)| response.hovered() && (body.is_some() || !scene.drift.is_empty()))
    {
        ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
    if touched.iter().any(|(_, response)| response.clicked()) || scene.lively() {
        ctx.request_repaint();
    }
}

fn shown_id() -> egui::Id {
    egui::Id::new("festive-shown")
}

fn texture_id() -> egui::Id {
    egui::Id::new("festive-snow-texture")
}

/// What the snow's texture holds, side by side.
#[derive(Clone, Copy)]
enum Cell {
    /// A soft round dot.
    Dot,
    /// A six-armed flake.
    Star,
    /// A ball of snow lit from above, in white and blue-greys.
    Ball,
}

const CELLS: usize = 3;
/// Pixels along a side of a cell.
const CELL: usize = 64;

/// The snow's texture, made once for a window and dropped with the look.
fn texture(ctx: &egui::Context) -> egui::TextureId {
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(texture_id())) {
        return texture.id();
    }
    let mut image = egui::ColorImage::filled([CELL * CELLS, CELL], Color32::TRANSPARENT);
    let half = CELL as f32 / 2.0;
    for y in 0..CELL {
        for x in 0..CELL {
            // From the middle of the cell, 1 at its edge.
            let at = vec2(
                (x as f32 + 0.5 - half) / (half - 1.0),
                (y as f32 + 0.5 - half) / (half - 1.0),
            );
            let out = at.length();
            let white = |alpha: f32| Color32::from_white_alpha((alpha * 255.0) as u8);
            let soft = 1.0 - smooth(0.35, 1.0, out);
            // An arm every 60 degrees with a pair of twigs on it.
            let sixth = std::f32::consts::TAU / 6.0;
            let turn = at.y.atan2(at.x).rem_euclid(sixth) - sixth / 2.0;
            let (along, across) = (out * turn.cos(), (out * turn.sin()).abs());
            let twig = (across - (along - 0.5)).abs();
            let line = across.min(if (0.5..0.8).contains(&along) {
                twig
            } else {
                1.0
            });
            let star = (1.0 - smooth(0.05, 0.16, line)) * (1.0 - smooth(0.86, 0.98, out));
            // Lit from the upper left.
            let light = ((at - vec2(-0.32, -0.42)).length() / 1.45).clamp(0.0, 1.0);
            let shade = light * light;
            let edge = 1.0 - smooth(0.965, 1.0, out);
            let mix = |bright: f32, dark: f32| (bright + (dark - bright) * shade) * edge;
            let ball = Color32::from_rgba_premultiplied(
                mix(255.0, 168.0) as u8,
                mix(255.0, 188.0) as u8,
                mix(255.0, 218.0) as u8,
                (255.0 * edge) as u8,
            );
            for (cell, color) in [white(soft), white(star), ball].into_iter().enumerate() {
                image.pixels[y * CELL * CELLS + cell * CELL + x] = color;
            }
        }
    }
    let texture = ctx.load_texture(
        "festive-snow",
        image,
        egui::TextureOptions {
            mipmap_mode: Some(egui::TextureFilter::Linear),
            ..egui::TextureOptions::LINEAR
        },
    );
    let id = texture.id();
    ctx.data_mut(|data| data.insert_temp(texture_id(), texture));
    id
}

fn smooth(from: f32, to: f32, value: f32) -> f32 {
    let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Adds a cell of the texture, `reach` points to each side of `at`.
fn quad(mesh: &mut Mesh, cell: Cell, at: Pos2, reach: f32, tint: Color32) {
    let left = cell as usize as f32 / CELLS as f32;
    let uv = Rect::from_min_size(pos2(left, 0.0), vec2(1.0 / CELLS as f32, 1.0));
    mesh.add_rect_with_uv(
        Rect::from_center_size(at, Vec2::splat(reach * 2.0)),
        uv,
        tint,
    );
}

/// The settled snow, from its surface down to the field's edge, with a soft
/// top so its slope has no steps.
fn paint_drift(painter: &Painter, origin: Pos2, scene: &Scene, tints: Tints) {
    let mut mesh = Mesh::default();
    let mut rows = 0;
    for (index, depth) in scene.drift.iter().enumerate() {
        let x = (index as f32 * COLUMN).min(scene.place.field);
        let foot = origin.y + scene.place.drop(x);
        let top = foot - depth;
        // Bare field shows no line of snow.
        let there = (depth / 1.2).clamp(0.0, 1.0);
        let at = |y: f32| pos2(origin.x + x, y);
        mesh.colored_vertex(at(top - 0.9), Color32::TRANSPARENT);
        mesh.colored_vertex(at(top - 0.1), tints.rim.gamma_multiply(there));
        mesh.colored_vertex(at(top + 0.5), tints.top.gamma_multiply(there));
        mesh.colored_vertex(at(foot + 0.6 * there), tints.foot.gamma_multiply(there));
        mesh.colored_vertex(at(foot + 1.4 * there), Color32::TRANSPARENT);
        rows += 1;
    }
    for row in 1..rows {
        let (last, this) = ((row - 1) * 5, row * 5);
        for step in 0..4 {
            mesh.add_triangle(last + step, this + step, last + step + 1);
            mesh.add_triangle(last + step + 1, this + step, this + step + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// A snowball, or a snowman with what it wears for the season.
fn paint_body(
    painter: &Painter,
    texture: egui::TextureId,
    origin: Pos2,
    body: &Body,
    tints: Tints,
    season: Option<Season>,
    wool: Option<Color32>,
) {
    let foot = pos2(origin.x + body.x, origin.y - body.y);
    let balls: Vec<(Pos2, f32)> = body
        .centres()
        .map(|(at, radius)| (foot - vec2(0.0, at), radius))
        .collect();
    let dressed = (body.dressed / scene::DRESSING).clamp(0.0, 1.0);
    // A wave dies away over its time.
    let waving = 1.0 - (body.waved / scene::WAVING).clamp(0.0, 1.0);
    let wave = (body.waved * 16.0).sin() * waving;
    if let [_, (middle, radius), _] = balls[..] {
        arms(painter, middle, radius, theme::ease_out(dressed), wave);
    }
    let mut mesh = Mesh::with_texture(texture);
    for &(at, radius) in &balls {
        // A cool edge sets it off from a light chat.
        quad(&mut mesh, Cell::Ball, at, radius + 0.7, tints.rim);
        quad(&mut mesh, Cell::Ball, at, radius, Color32::WHITE);
        if let [_] = balls[..] {
            // Dents that show it rolling.
            for dent in 0..5 {
                let angle = body.turn + dent as f32 * 2.4;
                let far = radius * (0.32 + 0.09 * dent as f32);
                let spot = at + vec2(angle.cos(), angle.sin()) * far;
                let tint = Color32::from_rgba_unmultiplied(0x6f, 0x8c, 0xb4, 85);
                quad(&mut mesh, Cell::Dot, spot, radius * 0.2, tint);
            }
        }
    }
    painter.add(Shape::mesh(mesh));
    if let [_, (middle, radius), (head, small)] = balls[..] {
        let shown = theme::ease_out(dressed);
        let mut painter = painter.clone();
        painter.multiply_opacity(shown);
        for button in [-0.35, 0.15] {
            painter.circle_filled(middle + vec2(0.0, radius * button), radius * 0.09, COAL);
        }
        scarf(&painter, head, small, season, wool);
        face(&painter, head, small);
        // The hat drops onto it, and is lifted as it waves.
        let lift = (1.0 - shown) * small * 1.8 + waving * small * 0.7;
        let brow = head - vec2(0.0, small * 0.62 + lift);
        match season {
            Some(Season::NewYear) => party_hat(&painter, brow, small),
            _ => santa_hat(&painter, brow, small),
        }
    }
}

/// The water of one that melts.
const PUDDLE: Color32 = Color32::from_rgb(0x74, 0xac, 0xe0);
const COAL: Color32 = Color32::from_rgb(0x2a, 0x2d, 0x36);
const CARROT: Color32 = Color32::from_rgb(0xf5, 0x82, 0x2c);
const RED: Color32 = Color32::from_rgb(0xd9, 0x2f, 0x3a);
const DEEP_RED: Color32 = Color32::from_rgb(0xb0, 0x1f, 0x2c);
const GOLD: Color32 = Color32::from_rgb(0xf4, 0xb9, 0x3c);
const NAVY: Color32 = Color32::from_rgb(0x3b, 0x4f, 0xc4);
const TWIG: Color32 = Color32::from_rgb(0x8c, 0x60, 0x40);
const FUR: Color32 = Color32::from_rgb(0xf7, 0xfa, 0xff);

/// Two twigs that grow out of the middle ball, the right one waving.
fn arms(painter: &Painter, middle: Pos2, radius: f32, grown: f32, wave: f32) {
    // As thick as the snowman is large.
    let thick = radius / (scene::BALL_MAX * 0.8);
    let stroke = Stroke::new(1.7 * thick, TWIG);
    for side in [-1.0, 1.0] {
        let up = if side > 0.0 { 0.55 + wave * 0.45 } else { 0.4 };
        let way = vec2(side, -up).normalized();
        let from = middle + vec2(side * radius * 0.8, -radius * 0.2);
        let to = from + way * radius * 1.05 * grown;
        painter.line_segment([from, to], stroke);
        let fork = from + way * radius * 0.7 * grown;
        let twig = fork + (way.rot90() * -side * 0.8 + way).normalized() * radius * 0.35 * grown;
        painter.line_segment([fork, twig], Stroke::new(1.3 * thick, TWIG));
    }
}

fn face(painter: &Painter, head: Pos2, r: f32) {
    for side in [-1.0, 1.0] {
        painter.circle_filled(head + vec2(side * r * 0.32, -r * 0.2), r * 0.12, COAL);
    }
    for dot in -2i32..=2 {
        let along = dot as f32 / 2.0;
        let at = vec2(along * r * 0.42, r * (0.56 - 0.18 * along * along));
        painter.circle_filled(head + at, r * 0.06, COAL);
    }
    painter.add(Shape::convex_polygon(
        vec![
            head + vec2(-r * 0.05, -r * 0.04),
            head + vec2(r * 0.85, r * 0.2),
            head + vec2(-r * 0.05, r * 0.24),
        ],
        CARROT,
        Stroke::NONE,
    ));
}

fn scarf(painter: &Painter, head: Pos2, r: f32, season: Option<Season>, wool: Option<Color32>) {
    let (wool, shade) = match (wool, season) {
        (Some(wool), _) => (wool, wool.lerp_to_gamma(Color32::BLACK, 0.25)),
        (None, Some(Season::NewYear)) => (NAVY, Color32::from_rgb(0x2c, 0x3b, 0x9b)),
        (None, _) => (RED, DEEP_RED),
    };
    let neck = head + vec2(0.0, r * 0.93);
    let tail = Rect::from_min_size(neck + vec2(r * 0.3, 0.0), vec2(r * 0.42, r * 0.95));
    painter.rect_filled(tail, r * 0.12, shade);
    let wrap = Rect::from_center_size(neck, vec2(r * 1.85, r * 0.46));
    painter.rect_filled(wrap, r * 0.23, wool);
}

/// `brow` is the middle of the brim.
fn santa_hat(painter: &Painter, brow: Pos2, r: f32) {
    let at = |x: f32, y: f32| brow + vec2(x * r, y * r);
    let tip = at(1.12, -0.5);
    painter.add(Shape::convex_polygon(
        vec![at(0.1, -1.12), at(0.62, -1.02), tip, at(0.35, -0.5)],
        DEEP_RED,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![
            at(-0.78, 0.0),
            at(-0.42, -0.8),
            at(0.1, -1.12),
            at(0.5, -0.9),
            at(0.8, 0.0),
        ],
        RED,
        Stroke::NONE,
    ));
    painter.circle_filled(tip, r * 0.23, FUR);
    let brim = Rect::from_center_size(brow, vec2(r * 1.9, r * 0.42));
    painter.rect_filled(brim, r * 0.21, FUR);
}

fn party_hat(painter: &Painter, brow: Pos2, r: f32) {
    let tip = brow + vec2(r * 0.12, -r * 1.75);
    let (left, right) = (brow + vec2(-r * 0.72, 0.0), brow + vec2(r * 0.72, 0.0));
    painter.add(Shape::convex_polygon(
        vec![left, tip, right],
        GOLD,
        Stroke::NONE,
    ));
    // Two bands round the cone.
    for (low, high) in [(0.18, 0.36), (0.56, 0.74)] {
        painter.add(Shape::convex_polygon(
            vec![
                left.lerp(tip, low),
                left.lerp(tip, high),
                right.lerp(tip, high),
                right.lerp(tip, low),
            ],
            NAVY,
            Stroke::NONE,
        ));
    }
    painter.circle_filled(tip, r * 0.24, RED);
}

/// Loose snow, and the fireworks with the trails their speed draws out.
fn paint_bits(
    painter: &Painter,
    texture: egui::TextureId,
    origin: Pos2,
    bits: &[Bit],
    tints: Tints,
) {
    if bits.is_empty() {
        return;
    }
    let mut mesh = Mesh::with_texture(texture);
    for bit in bits {
        let at = origin + vec2(bit.x, bit.y);
        if bit.kind == Kind::Snow {
            let tint = tints.flake.gamma_multiply(bit.left().min(0.5) * 2.0);
            quad(&mut mesh, Cell::Dot, at, bit.size * 1.4, tint);
            continue;
        }
        let hue = HUES[usize::from(bit.hue).min(HUES.len() - 1)];
        let tint = hue.gamma_multiply(bit.left().sqrt());
        let trail = vec2(bit.vx, bit.vy) * 0.045;
        for (step, share) in [(0.0, 1.0), (0.33, 0.6), (0.66, 0.35), (1.0, 0.18)] {
            let tint = tint.gamma_multiply(share);
            quad(
                &mut mesh,
                Cell::Dot,
                at - trail * step,
                bit.size * 1.6,
                tint,
            );
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// The picture on the card in Settings: a composer in the snow with a
/// snowman on it, `lit` from 0, bare, to 1 as the look is on. It stands
/// still, so it asks for no frames of its own.
pub(super) fn paint_sample(ui: &egui::Ui, field: Rect, area: Rect, dark: bool, lit: f32) {
    let season = crate::festive::season();
    let mut scene = Scene::new();
    scene.settle_on(Place {
        width: area.width(),
        height: area.height(),
        left: field.left() - area.left(),
        top: field.top() - area.top(),
        field: field.width(),
        radius: field.height() / 2.0,
    });
    let spot = field.width() * 0.74;
    scene.place_snowman(spot);
    let texture = texture(ui.ctx());
    let tints = Tints::new(dark);
    let mut painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    painter.multiply_opacity(lit);
    let mut flakes = Mesh::with_texture(texture);
    // Only the sky: none lies over the field or its words.
    let sky = field.top() - scene::DEPTH - area.top();
    for _ in 0..(area.width() / 11.0) as usize {
        let (along, down, size) = (scene.random(), scene.random(), scene.random());
        let at = area.min + vec2(along * area.width(), down * sky);
        let size = 1.1 + size * 1.5;
        if size > 2.2 {
            quad(&mut flakes, Cell::Star, at, size * 2.0, tints.flake);
        } else {
            quad(&mut flakes, Cell::Dot, at, size * 1.3, tints.flake);
        }
    }
    painter.add(Shape::mesh(flakes));
    let origin = field.left_top();
    paint_drift(&painter, origin, &scene, tints);
    for body in &scene.bodies {
        paint_body(&painter, texture, origin, body, tints, season, None);
    }
}

/// Runs the snow on for a while without a clock, for demo screenshots: with
/// `snowman`, one stands on the composer beside a ball.
#[cfg(any(test, feature = "demo"))]
pub(crate) fn sample(app: &mut App, snowman: bool, fireworks: bool) {
    let snow = app.snow.get_or_insert_default();
    let place = Place {
        width: 900.0,
        height: 760.0,
        left: 60.0,
        top: 700.0,
        field: 780.0,
        radius: 24.0,
    };
    snow.scene.settle_on(place);
    for _ in 0..900 {
        snow.scene.step(0.05, true);
    }
    if snowman {
        snow.scene.place_snowman(340.0);
    }
    if fireworks {
        snow.scene.fireworks(30, 8.0);
        for _ in 0..30 {
            snow.scene.step(0.05, true);
        }
    }
}

/// Has everyone about in the open chat throw at each other without end, for
/// demos.
#[cfg(any(test, feature = "demo"))]
pub(crate) fn fight(app: &mut App) {
    app.snow.get_or_insert_default().fight = Some((0.0, 0));
}

/// Has everyone but us go offline after `seconds`, for demos.
#[cfg(any(test, feature = "demo"))]
pub(crate) fn leave(app: &mut App, seconds: f64) {
    app.snow.get_or_insert_default().leave = Some(seconds);
}

/// Whose snowmen stand on the composer.
#[cfg(test)]
pub(crate) fn people(app: &App) -> Vec<String> {
    let snow = app.snow.iter();
    snow.flat_map(|snow| &snow.scene.people.all)
        .map(|person| person.id.clone())
        .collect()
}

/// How many snowballs people have in the air.
#[cfg(test)]
pub(crate) fn thrown(app: &App) -> usize {
    app.snow
        .as_ref()
        .map_or(0, |snow| snow.scene.thrown().len())
}

/// The balls on the composer, bottom to top for each body, and where each
/// stands along it.
#[cfg(test)]
pub(crate) fn bodies(app: &App) -> Vec<(f32, usize)> {
    let scene = app.snow.iter().flat_map(|snow| &snow.scene.bodies);
    scene.map(|body| (body.x, body.balls.len())).collect()
}

/// Sends one firework up, as midnight does.
#[cfg(test)]
pub(crate) fn launch(app: &mut App) {
    app.snow.get_or_insert_default().scene.fireworks(1, 0.0);
}

/// How many bits of snow and sparks are in the air, and the snow's texture
/// they are drawn with.
#[cfg(test)]
pub(crate) fn in_the_air(app: &App, ctx: &egui::Context) -> (usize, egui::TextureId) {
    let bits = app.snow.as_ref().map_or(0, |snow| snow.scene.bits.len());
    (bits, texture(ctx))
}

#[cfg(test)]
mod tests;
