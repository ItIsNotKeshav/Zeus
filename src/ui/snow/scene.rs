//! The snow's physics, with no drawing in it: what falls, what has settled on
//! the composer, the snowballs rolled out of it and the fireworks.
//!
//! Two spaces are used. Flakes and fireworks live in the chat's own, points
//! from its top left corner. Everything on the composer lives on its
//! *ground*: `x` from the field's left end, `y` the height above its top
//! edge, so it all rides along when the field grows or a strip opens.

use super::people::People;

/// Width of one column of settled snow.
pub const COLUMN: f32 = 4.0;
/// The deepest the snow settles.
pub const DEPTH: f32 = 9.0;
/// The largest a snowball rolls up to, and the smallest that lasts.
pub const BALL_MAX: f32 = 14.0;
const BALL_MIN: f32 = 4.5;
/// What a ball starts from as the snow is pinched.
const PINCH: f32 = 3.5;
/// How many snowballs and snowmen the composer holds.
const BODIES: usize = 5;
/// How much of the snow a ball rolls over it keeps.
const PACKED: f32 = 0.55;
/// How much larger a ball is than the one resting on it, at least.
pub const TAPER: f32 = 0.8;
/// How far apart two stacked balls' centres are, as a share of their radii.
const STACKED: f32 = 0.84;
/// How near a carried ball must come to another's top to be drawn onto it.
const MAGNET: f32 = 16.0;
const GRAVITY: f32 = 1500.0;
/// Faster than this into anything, a snowball bursts.
const BURST: f32 = 620.0;
/// The longest step taken at once: a window that comes back after a while
/// carries on from where it was.
const LONGEST: f32 = 0.05;
/// How far above the composer the snow comes from: it falls just there, not
/// down the whole chat.
pub const SKY: f32 = 110.0;
/// How far a flake falls as it fades in, so the strip has no edge.
const FADE: f32 = 36.0;
/// One flake for this much of the composer's width, within `FLAKES`.
const FLAKE_WIDTH: f32 = 70.0;
const FLAKES: std::ops::RangeInclusive<usize> = 4..=16;
/// The flakes a snowman's wave brings in.
const GUST: usize = 14;
/// The most bits of snow and sparks in the air at once.
const BITS: usize = 320;

/// A flake on its way down.
#[derive(Clone, Copy, Debug)]
pub struct Flake {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    speed: f32,
    phase: f32,
    /// Drawn with its six arms rather than as a dot.
    pub star: bool,
}

/// What a [`Bit`] is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Snow knocked loose.
    Snow,
    /// A firework on its way up, bursting at this height in the chat.
    Rocket { burst: f32 },
    /// One of a firework's sparks.
    Spark,
}

/// A short-lived speck, in the chat's own space.
#[derive(Clone, Copy, Debug)]
pub struct Bit {
    pub kind: Kind,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub size: f32,
    /// Which of the fireworks' colours it has.
    pub hue: u8,
    age: f32,
    life: f32,
}

impl Bit {
    /// How much of it is left, 1 to 0.
    pub fn left(&self) -> f32 {
        (1.0 - self.age / self.life).clamp(0.0, 1.0)
    }
}

/// One to three balls, one on another: three make a snowman.
#[derive(Clone, Debug)]
pub struct Body {
    pub id: u32,
    pub x: f32,
    /// How high its foot is above the field's top edge.
    pub y: f32,
    vx: f32,
    vy: f32,
    /// How far it has rolled round, in radians.
    pub turn: f32,
    /// Radii from the bottom up.
    pub balls: Vec<f32>,
    /// Seconds since the third ball went on, and since it was last poked.
    pub dressed: f32,
    pub waved: f32,
    grounded: bool,
    /// On its way back from the field's rounded end.
    sliding: bool,
}

impl Body {
    /// A finished snowman with no size or place yet.
    pub fn standing() -> Self {
        Self {
            id: 0,
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            turn: 0.0,
            balls: vec![0.0; 3],
            dressed: DRESSING,
            waved: WAVING,
            grounded: true,
            sliding: false,
        }
    }

    /// Stands it at a place, with balls of these radii from the bottom up.
    pub fn stand(&mut self, x: f32, y: f32, balls: Vec<f32>) {
        (self.x, self.y, self.balls) = (x, y, balls);
    }

    pub fn is_snowman(&self) -> bool {
        self.balls.len() == 3
    }

    /// Height of each ball's centre above the foot, with its radius.
    pub fn centres(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        let mut at = 0.0;
        let mut below = 0.0;
        self.balls.iter().map(move |&radius| {
            at += if below == 0.0 {
                radius
            } else {
                (below + radius) * STACKED
            };
            below = radius;
            (at, radius)
        })
    }

    pub fn height(&self) -> f32 {
        self.centres().last().map_or(0.0, |(at, r)| at + r)
    }

    pub fn reach(&self) -> f32 {
        self.balls.first().copied().unwrap_or(0.0)
    }

    fn volume(&self) -> f32 {
        self.balls
            .iter()
            .map(|r| std::f32::consts::PI * r * r / PACKED)
            .sum()
    }

    /// Whether anything about it still moves.
    fn moving(&self) -> bool {
        !self.grounded
            || self.sliding
            || self.vx != 0.0
            || (self.is_snowman() && self.dressed < DRESSING)
            || self.waved < WAVING
    }
}

/// How long a snowman takes to be dressed, and waves back.
pub const DRESSING: f32 = 0.7;
pub const WAVING: f32 = 1.3;

/// The body in hand: where the pointer has it, and how fast it moves.
#[derive(Clone, Copy, Debug)]
struct Held {
    id: u32,
    /// From the pointer to the foot.
    offset: (f32, f32),
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

/// Where the field lies in the chat, and how large the chat is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub width: f32,
    pub height: f32,
    /// The field's left end and top edge.
    pub left: f32,
    pub top: f32,
    /// The field's width and the radius of its ends.
    pub field: f32,
    pub radius: f32,
}

impl Place {
    /// A chat with no field in it: the snow comes down to its foot.
    pub fn bare(chat: egui::Vec2) -> Self {
        Self {
            width: chat.x,
            height: chat.y,
            left: 0.0,
            top: chat.y,
            field: chat.x.max(COLUMN * 8.0),
            radius: 0.0,
        }
    }

    /// How far below its top the field's rounded end is at `x`.
    pub fn drop(&self, x: f32) -> f32 {
        let r = self.radius;
        let into = (r - x.min(self.field - x)).clamp(0.0, r);
        r - (r * r - into * into).max(0.0).sqrt()
    }

    /// How deep the snow can lie at `x`: thinning out over the rounded ends,
    /// and a little uneven, as drifts are.
    fn holds(&self, x: f32) -> f32 {
        let end = (x.min(self.field - x) - 5.0) / (self.radius * 1.3).max(1.0);
        let t = end.clamp(0.0, 1.0);
        let ripple = 0.8 + 0.12 * (x * 0.041 + 1.0).sin() + 0.08 * (x * 0.093).sin();
        DEPTH * ripple * t * t * (3.0 - 2.0 * t)
    }
}

pub struct Scene {
    pub place: Place,
    pub flakes: Vec<Flake>,
    /// Depth of the settled snow, a [`COLUMN`] each.
    pub drift: Vec<f32>,
    pub bodies: Vec<Body>,
    pub bits: Vec<Bit>,
    pub people: People,
    held: Option<Held>,
    /// Fireworks still to go up, as the seconds until each does.
    rockets: Vec<f32>,
    /// Flakes owed, as fewer than one falls due in most frames.
    due: f32,
    next: u32,
    seed: u32,
}

impl Scene {
    pub fn new() -> Self {
        Self {
            place: Place::default(),
            flakes: Vec::new(),
            drift: Vec::new(),
            bodies: Vec::new(),
            bits: Vec::new(),
            people: People::default(),
            held: None,
            rockets: Vec::new(),
            due: 0.0,
            next: 0,
            seed: 0x2f6e_2b1d,
        }
    }

    /// A number from 0 to 1 (xorshift; the snow needs no better).
    pub fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / (1 << 24) as f32
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.random()
    }

    /// Moves the scene to where the field is now. What lies on it keeps its
    /// place along it as the window is resized; the first time, a light snow
    /// has already settled.
    pub fn settle_on(&mut self, place: Place) {
        if place == self.place || place.field < COLUMN * 8.0 {
            return;
        }
        let old = std::mem::replace(&mut self.place, place);
        let columns = (place.field / COLUMN).ceil() as usize + 1;
        if self.drift.is_empty() {
            self.drift = (0..columns)
                .map(|index| place.holds(index as f32 * COLUMN) * 0.6)
                .collect();
        } else if columns != self.drift.len() {
            let scale = (self.drift.len() - 1) as f32 / (columns - 1) as f32;
            self.drift = (0..columns)
                .map(|index| {
                    let depth = sample(&self.drift, index as f32 * scale);
                    depth.min(place.holds(index as f32 * COLUMN))
                })
                .collect();
        }
        if old.field > 0.0 && old.field != place.field {
            for body in &mut self.bodies {
                body.x *= place.field / old.field;
            }
        }
    }

    /// Height of the snow's surface at `x`, above the field's top edge:
    /// below it over the rounded ends.
    pub fn ground(&self, x: f32) -> f32 {
        sample(&self.drift, x / COLUMN) - self.place.drop(x)
    }

    /// Whether anything is still on its way somewhere, so the next frame
    /// would differ from this one.
    pub fn moving(&self) -> bool {
        !self.flakes.is_empty() || self.lively()
    }

    /// Whether something quick is under way, which wants every frame.
    pub fn lively(&self) -> bool {
        self.held.is_some()
            || !self.bits.is_empty()
            || !self.rockets.is_empty()
            || self.bodies.iter().any(Body::moving)
            || self.people.moving()
    }

    /// Carries everything on by `seconds`. While `falling`, new flakes come
    /// in at the top; else those in the air come down and no more follow.
    pub fn step(&mut self, seconds: f32, falling: bool) {
        let dt = seconds.clamp(0.0, LONGEST);
        if dt <= 0.0 || self.drift.is_empty() {
            return;
        }
        self.fall(dt, falling);
        self.move_bodies(dt);
        self.move_people(dt);
        self.move_bits(dt);
    }

    fn move_people(&mut self, dt: f32) {
        let mut people = std::mem::take(&mut self.people);
        let splashes = people.step(dt, self.place, |x| self.rest(x));
        self.people = people;
        for splash in splashes {
            // One that is hit bursts, as a ball thrown hard does.
            let (count, speed) = if splash.hit { (34, 190.0) } else { (10, 110.0) };
            self.puff(splash.x, splash.y, count, speed);
        }
    }

    /// Where the snowballs people threw are, on the ground.
    pub fn thrown(&self) -> Vec<(f32, f32)> {
        self.people.flying(self.place, |x| self.rest(x))
    }

    fn fall(&mut self, dt: f32, falling: bool) {
        let place = self.place;
        let mut flakes = std::mem::take(&mut self.flakes);
        flakes.retain_mut(|flake| {
            flake.phase += dt * (0.6 + flake.speed * 0.012);
            flake.x += flake.phase.sin() * 9.0 * dt;
            flake.y += flake.speed * dt;
            let x = flake.x - place.left;
            let landed = (0.0..=place.field).contains(&x) && flake.y >= place.top - self.ground(x);
            if landed {
                self.lay(x, 9.0);
            }
            // One blown past an end goes out beside it.
            !landed && flake.y < place.top + place.radius
        });
        self.flakes = flakes;
        if !falling {
            self.due = 0.0;
            return;
        }
        let wanted = ((place.field / FLAKE_WIDTH) as usize).clamp(*FLAKES.start(), *FLAKES.end());
        // As many a second as keep that many in the air.
        let falls_for = SKY / 50.0;
        self.due += dt * wanted as f32 / falls_for;
        while self.due >= 1.0 {
            self.due -= 1.0;
            if self.flakes.len() < wanted {
                let size = self.between(1.1, 2.7);
                let flake = Flake {
                    x: place.left + self.random() * place.field,
                    y: place.top - self.between(0.8, 1.0) * SKY,
                    size,
                    speed: 20.0 + size * 14.0 + self.random() * 8.0,
                    phase: self.random() * std::f32::consts::TAU,
                    star: size > 2.2,
                };
                self.flakes.push(flake);
            }
        }
    }

    /// How much of a flake shows: it fades in below the top of its strip, and
    /// one still above that is not to be seen.
    pub fn shows(&self, flake: &Flake) -> f32 {
        ((flake.y - (self.place.top - SKY)) / FADE).clamp(0.0, 1.0)
    }

    /// Lets `volume` of snow settle around `x`, spread as a soft heap and
    /// never deeper than the field holds there.
    fn lay(&mut self, x: f32, volume: f32) {
        const SPREAD: [f32; 5] = [0.1, 0.23, 0.34, 0.23, 0.1];
        let middle = (x / COLUMN).round() as isize;
        for (index, share) in SPREAD.iter().enumerate() {
            let column = middle + index as isize - 2;
            if let Ok(column) = usize::try_from(column)
                && let Some(depth) = self.drift.get_mut(column)
            {
                let most = self.place.holds(column as f32 * COLUMN);
                *depth = (*depth + volume * share / COLUMN).min(most.max(*depth));
            }
        }
        // Snow slumps: a spike sinks into its neighbours.
        let near = middle.max(1) as usize;
        for column in near.saturating_sub(4).max(1)..near + 5 {
            let [before, depth, after] = [column - 1, column, column + 1]
                .map(|column| self.drift.get(column).copied().unwrap_or(0.0));
            let most = self.place.holds(column as f32 * COLUMN);
            if let Some(slumped) = self.drift.get_mut(column) {
                *slumped = (depth * 0.7 + (before + after) * 0.15).min(most);
            }
        }
    }

    /// Snow that comes back without falling, for a reader who asked for less
    /// motion.
    pub fn regrow(&mut self, seconds: f32) {
        let share = (seconds / 60.0).clamp(0.0, 1.0);
        for (index, depth) in self.drift.iter_mut().enumerate() {
            let most = self.place.holds(index as f32 * COLUMN) * 0.6;
            *depth += (most - *depth).max(0.0) * share;
        }
    }

    /// The body drawn at this point of the ground, topmost first.
    pub fn body_at(&self, x: f32, y: f32) -> Option<u32> {
        self.bodies
            .iter()
            .rev()
            .find(|body| {
                body.centres().any(|(at, radius)| {
                    let (dx, dy) = (x - body.x, y - body.y - at);
                    dx * dx + dy * dy <= (radius + 3.0) * (radius + 3.0)
                })
            })
            .map(|body| body.id)
    }

    /// Takes hold at a point of the ground: of the body there, or of the snow
    /// itself, which starts a new ball. False when there is neither.
    pub fn grab(&mut self, x: f32, y: f32) -> bool {
        let id = match self.body_at(x, y) {
            Some(id) => id,
            None => match self.pinch(x) {
                Some(id) => id,
                None => return false,
            },
        };
        let Some(body) = self.bodies.iter_mut().find(|body| body.id == id) else {
            return false;
        };
        (body.vx, body.vy) = (0.0, 0.0);
        self.held = Some(Held {
            id,
            offset: (body.x - x, body.y - y),
            x,
            y,
            vx: 0.0,
            vy: 0.0,
        });
        true
    }

    /// Starts a ball from the snow at `x`, if enough lies there.
    fn pinch(&mut self, x: f32) -> Option<u32> {
        if !(0.0..=self.place.field).contains(&x) || sample(&self.drift, x / COLUMN) < 1.0 {
            return None;
        }
        if self.bodies.len() >= BODIES {
            // The smallest makes room, a snowman only when all are.
            let least = (0..self.bodies.len())
                .min_by(|&a, &b| self.bodies[a].volume().total_cmp(&self.bodies[b].volume()))?;
            let gone = self.bodies.remove(least);
            self.crumble(&gone);
        }
        let id = self.next;
        self.next += 1;
        self.bodies.push(Body {
            id,
            x,
            y: self.ground(x),
            vx: 0.0,
            vy: 0.0,
            turn: 0.0,
            balls: vec![PINCH],
            dressed: 0.0,
            waved: WAVING,
            grounded: true,
            sliding: false,
        });
        Some(id)
    }

    /// Where the pointer has what it holds, on the ground.
    pub fn drag(&mut self, x: f32, y: f32, seconds: f32) {
        let Some(held) = &mut self.held else {
            return;
        };
        if seconds > 0.0 {
            // Smoothed over a few frames, so letting go throws it as fast
            // as the hand moved rather than the last event did.
            let keep = (-seconds * 24.0).exp();
            held.vx = held.vx * keep + (x - held.x) / seconds * (1.0 - keep);
            held.vy = held.vy * keep + (y - held.y) / seconds * (1.0 - keep);
        }
        (held.x, held.y) = (x, y);
    }

    pub fn holding(&self) -> Option<u32> {
        self.held.map(|held| held.id)
    }

    /// Lets go: what is held drops, flies on, or settles on the ball under
    /// it.
    pub fn release(&mut self) {
        let Some(held) = self.held.take() else {
            return;
        };
        let Some(index) = self.bodies.iter().position(|body| body.id == held.id) else {
            return;
        };
        if let Some(base) = self.seat(index) {
            self.stack(base, index);
            return;
        }
        let body = &mut self.bodies[index];
        body.vx = held.vx.clamp(-1100.0, 1100.0);
        if !body.grounded {
            body.vy = held.vy.clamp(-1100.0, 1100.0);
        }
        if body.balls.len() == 1 && body.reach() < BALL_MIN && body.grounded {
            let gone = self.bodies.remove(index);
            self.crumble(&gone);
        }
    }

    /// The body whose top the one at `index` is over, when the two together
    /// are no taller than a snowman.
    fn seat(&self, index: usize) -> Option<usize> {
        let top = &self.bodies[index];
        if top.grounded || top.reach() < BALL_MIN {
            return None;
        }
        (0..self.bodies.len()).find(|&other| {
            let base = &self.bodies[other];
            other != index
                && base.grounded
                && base.balls.len() + top.balls.len() <= 3
                && (top.x - base.x).abs() < base.reach().max(MAGNET * 0.6)
                && (top.y - base.y - base.height()).abs() < MAGNET
        })
    }

    /// Puts one body on another. Snow is forgiving: the largest ball goes to
    /// the bottom and each above is patted down to look right on it.
    fn stack(&mut self, base: usize, top: usize) {
        let id = self.bodies[base].id;
        let added = self.bodies.remove(top);
        let Some(body) = self.bodies.iter_mut().find(|body| body.id == id) else {
            return;
        };
        body.balls.extend(added.balls);
        body.balls.sort_by(|a, b| b.total_cmp(a));
        for above in 1..body.balls.len() {
            body.balls[above] = body.balls[above].min(body.balls[above - 1] * TAPER);
        }
        (body.dressed, body.turn) = (0.0, 0.0);
        let (x, y, tall) = (body.x, body.y, body.height());
        let done = body.is_snowman();
        self.puff(x, y + tall * 0.7, if done { 26 } else { 10 }, 90.0);
    }

    /// Pokes a body: it hops, and a snowman waves.
    pub fn poke(&mut self, id: u32) -> bool {
        let Some(body) = self.bodies.iter_mut().find(|body| body.id == id) else {
            return false;
        };
        if body.grounded {
            (body.vy, body.grounded) = (170.0, false);
        }
        if body.is_snowman() {
            body.waved = 0.0;
        }
        body.is_snowman()
    }

    /// A gust that brings a flurry of flakes in at once.
    pub fn gust(&mut self) {
        for _ in 0..GUST {
            if self.flakes.len() >= FLAKES.end() + GUST {
                break;
            }
            let flake = Flake {
                x: self.place.left + self.random() * self.place.field,
                y: self.place.top - SKY - self.between(0.0, 90.0),
                size: self.between(1.4, 2.8),
                speed: self.between(90.0, 170.0),
                phase: self.random() * std::f32::consts::TAU,
                star: true,
            };
            self.flakes.push(flake);
        }
    }

    /// Sends up `count` fireworks over `seconds`.
    pub fn fireworks(&mut self, count: usize, seconds: f32) {
        if self.rockets.len() > 32 {
            return;
        }
        for index in 0..count {
            let wait = seconds * index as f32 / count.max(1) as f32;
            let wait = wait + self.random() * 0.2;
            self.rockets.push(wait);
        }
    }

    fn move_bodies(&mut self, dt: f32) {
        self.carry(dt);
        let holding = self.holding();
        let place = self.place;
        let mut index = 0;
        while index < self.bodies.len() {
            let ground = self.rest(self.bodies[index].x);
            let body = &mut self.bodies[index];
            body.dressed += dt;
            body.waved += dt;
            if holding == Some(body.id) {
                index += 1;
                continue;
            }
            if body.grounded {
                // Rolls out, slower on snow, and never off the rounded ends.
                let reach = body.reach();
                let before = body.x;
                body.x += body.vx * dt;
                let slowed = (body.vx.abs() - 420.0 * dt).max(0.0);
                body.vx = slowed.copysign(body.vx);
                let (low, high) = (reach.max(14.0), place.field - reach.max(14.0));
                body.sliding = low < high && !(low..=high).contains(&body.x);
                if body.sliding {
                    let target = body.x.clamp(low, high);
                    body.x += (target - body.x) * (dt * 14.0).min(1.0);
                    body.vx = 0.0;
                    if (target - body.x).abs() < 0.3 {
                        (body.x, body.sliding) = (target, false);
                    }
                }
                if body.balls.len() == 1 && reach > 0.0 {
                    body.turn += (body.x - before) / reach;
                }
                body.y = ground;
                index += 1;
                continue;
            }
            body.vy -= GRAVITY * dt;
            body.x += body.vx * dt;
            body.y += body.vy * dt;
            if body.balls.len() == 1 {
                body.turn += body.vx * dt / body.reach().max(1.0);
            }
            // The chat's edges.
            let speed = (body.vx * body.vx + body.vy * body.vy).sqrt();
            let reach = body.reach();
            let (left, right) = (reach - place.left, place.width - place.left - reach);
            let ceiling = place.top - body.height();
            let hit = body.x < left || body.x > right || body.y > ceiling;
            if hit {
                body.x = body.x.clamp(left, right.max(left));
                body.y = body.y.min(ceiling);
                if speed > BURST {
                    let gone = self.bodies.remove(index);
                    self.burst(&gone);
                    continue;
                }
                body.vx *= -0.3;
                body.vy = body.vy.min(0.0);
            }
            if self.bodies[index].vy < 0.0
                && let Some(base) = self.seat(index)
            {
                self.stack(base, index);
                // Whatever took its place in the list has yet to move.
                index = index.min(self.bodies.len());
                continue;
            }
            let body = &mut self.bodies[index];
            let over = (0.0..=place.field).contains(&body.x);
            if over && body.y <= ground && body.y > ground - 40.0 {
                let landing = -body.vy;
                body.y = ground;
                if landing > BURST {
                    let gone = self.bodies.remove(index);
                    self.burst(&gone);
                    continue;
                }
                if landing > 130.0 {
                    body.vy = landing * 0.25;
                } else {
                    (body.vy, body.grounded) = (0.0, true);
                }
                if landing > 200.0 {
                    let (x, y) = (body.x, body.y);
                    self.puff(x, y, 6, 60.0);
                }
            } else if body.y < place.top - place.height - 40.0 {
                // Fell past the field's end and out of the chat.
                self.bodies.remove(index);
                continue;
            }
            index += 1;
        }
        self.part();
    }

    /// How high a body stands at `x`: a little into the snow.
    fn rest(&self, x: f32) -> f32 {
        sample(&self.drift, x / COLUMN) * 0.55 - self.place.drop(x)
    }

    /// Brings the held body along: along the ground it rolls and gathers
    /// snow, a little behind the pointer as it grows heavy; raised well clear
    /// it is carried, and drawn onto a ball it is held over.
    fn carry(&mut self, dt: f32) {
        let Some(held) = self.held else {
            return;
        };
        let Some(index) = self.bodies.iter().position(|body| body.id == held.id) else {
            self.held = None;
            return;
        };
        let field = self.place.field;
        let aim = (held.x + held.offset.0, held.y + held.offset.1);
        let from = self.bodies[index].x;
        let reach = self.bodies[index].reach();
        let ground = self.rest(from.clamp(0.0, field));
        // Lifting takes a clear pull upward; once up it comes down at touch.
        let clear = if self.bodies[index].grounded {
            10.0 + reach * 0.4
        } else {
            1.0
        };
        let lifted = aim.1 > ground + clear;
        if lifted {
            let body = &mut self.bodies[index];
            body.grounded = false;
            let quick = 1.0 - (-dt * 30.0).exp();
            body.x += (aim.0 - body.x) * quick;
            body.y += (aim.1 - body.y) * quick;
            if let Some(base) = self.seat(index) {
                let (x, y) = {
                    let base = &self.bodies[base];
                    (base.x, base.y + base.height() * 0.94)
                };
                let body = &mut self.bodies[index];
                let drawn = 1.0 - (-dt * 40.0).exp();
                body.x += (x - body.x) * drawn;
                body.y += (y - body.y) * drawn;
            }
            return;
        }
        let margin = reach.max(12.0);
        let target = aim.0.clamp(margin, (field - margin).max(margin));
        let quick = 1.0 - (-dt * (26.0 - reach * 0.8)).exp();
        let to = from + (target - from) * quick;
        let single = self.bodies[index].balls.len() == 1;
        let mut radius = reach;
        if single {
            radius = self.gather(from, to, reach);
        }
        let y = self.rest(to);
        let body = &mut self.bodies[index];
        (body.x, body.grounded) = (to, true);
        body.y = y;
        if single {
            body.turn += (to - from) / reach.max(1.0);
            body.balls[0] = radius;
        }
    }

    /// Takes up the snow between two places a ball of `radius` rolls over,
    /// and answers how large that makes it.
    fn gather(&mut self, from: f32, to: f32, radius: f32) -> f32 {
        let moved = (to - from).abs();
        if moved < 0.01 || radius >= BALL_MAX {
            return radius;
        }
        let wide = (radius * 0.6).max(COLUMN);
        let low = ((from.min(to) - wide) / COLUMN).floor().max(0.0) as usize;
        let high = ((from.max(to) + wide) / COLUMN).ceil() as usize;
        let share = (moved / wide).min(1.0) * 0.85;
        let mut taken = 0.0;
        for depth in self.drift.iter_mut().take(high + 1).skip(low) {
            let part = *depth * share;
            *depth -= part;
            taken += part * COLUMN;
        }
        (radius * radius + taken * PACKED / std::f32::consts::PI)
            .sqrt()
            .min(BALL_MAX)
    }

    /// Keeps bodies on the ground from standing in one another. The one in
    /// hand pushes; two others share the way.
    fn part(&mut self) {
        let holding = self.holding();
        for a in 0..self.bodies.len() {
            for b in a + 1..self.bodies.len() {
                let (first, second) = (&self.bodies[a], &self.bodies[b]);
                if !first.grounded || !second.grounded {
                    continue;
                }
                let gap = (first.reach() + second.reach()) * 0.95;
                let apart = second.x - first.x;
                let over = gap - apart.abs();
                if over <= 0.01 {
                    continue;
                }
                let way = if apart < 0.0 { -1.0 } else { 1.0 };
                let (push_a, push_b) = match holding {
                    Some(id) if id == first.id => (0.0, over),
                    Some(id) if id == second.id => (over, 0.0),
                    _ => (over / 2.0, over / 2.0),
                };
                for (index, push) in [(a, -push_a * way), (b, push_b * way)] {
                    let field = self.place.field;
                    let body = &mut self.bodies[index];
                    let reach = body.reach().max(14.0);
                    let x = (body.x + push).clamp(reach, (field - reach).max(reach));
                    if body.balls.len() == 1 {
                        body.turn += (x - body.x) / body.reach().max(1.0);
                    }
                    body.x = x;
                }
            }
        }
    }

    /// Bursts a body where it is, its snow flying.
    fn burst(&mut self, body: &Body) {
        self.puff(body.x, body.y + body.height() / 2.0, 30, 190.0);
        self.crumble(body);
    }

    /// Gives a body's snow back to the drift around it.
    fn crumble(&mut self, body: &Body) {
        let lumps = 12;
        for index in 0..lumps {
            let along = (index as f32 / (lumps - 1) as f32 - 0.5) * 5.0;
            self.lay(
                body.x + along * body.reach().max(6.0),
                body.volume() / lumps as f32,
            );
        }
    }

    /// Bits of snow knocked loose at a point of the ground.
    fn puff(&mut self, x: f32, y: f32, count: usize, speed: f32) {
        for _ in 0..count {
            if self.bits.len() >= BITS {
                return;
            }
            let angle = self.random() * std::f32::consts::TAU;
            let fast = speed * self.between(0.3, 1.0);
            let bit = Bit {
                kind: Kind::Snow,
                x: self.place.left + x,
                y: self.place.top - y,
                vx: angle.cos() * fast,
                vy: angle.sin() * fast - speed * 0.4,
                size: self.between(0.9, 2.4),
                hue: 0,
                age: 0.0,
                life: self.between(0.35, 0.8),
            };
            self.bits.push(bit);
        }
    }

    fn move_bits(&mut self, dt: f32) {
        let place = self.place;
        let mut ready = 0;
        self.rockets.retain_mut(|wait| {
            *wait -= dt;
            ready += usize::from(*wait <= 0.0);
            *wait > 0.0
        });
        for _ in 0..ready {
            let burst = place.height * self.between(0.14, 0.42);
            let rocket = Bit {
                kind: Kind::Rocket { burst },
                x: place.left + place.field * self.between(0.12, 0.88),
                y: place.top,
                vx: self.between(-22.0, 22.0),
                vy: -self.between(520.0, 640.0),
                size: 1.8,
                hue: (self.random() * 5.0) as u8,
                age: 0.0,
                life: 3.0,
            };
            self.bits.push(rocket);
        }
        let mut bursts = Vec::new();
        self.bits.retain_mut(|bit| {
            bit.age += dt;
            bit.x += bit.vx * dt;
            bit.y += bit.vy * dt;
            match bit.kind {
                Kind::Snow => bit.vy += 520.0 * dt,
                Kind::Rocket { burst } => {
                    if bit.y <= burst {
                        bursts.push(*bit);
                        return false;
                    }
                }
                Kind::Spark => {
                    let drag = (-dt * 2.4).exp();
                    bit.vx *= drag;
                    bit.vy = bit.vy * drag + 70.0 * dt;
                }
            }
            bit.age < bit.life
        });
        for rocket in bursts {
            let sparks = 38;
            for index in 0..sparks {
                if self.bits.len() >= BITS {
                    return;
                }
                let angle = std::f32::consts::TAU * index as f32 / sparks as f32;
                let fast = self.between(90.0, 230.0);
                let spark = Bit {
                    kind: Kind::Spark,
                    x: rocket.x,
                    y: rocket.y,
                    vx: angle.cos() * fast,
                    vy: angle.sin() * fast,
                    size: self.between(1.1, 2.0),
                    hue: if index % 5 == 0 { 5 } else { rocket.hue },
                    age: 0.0,
                    life: self.between(0.9, 1.6),
                };
                self.bits.push(spark);
            }
        }
    }

    /// A finished snowman at `x`, for the picture in Settings, demos and
    /// tests.
    pub fn place_snowman(&mut self, x: f32) {
        let mut body = Body::standing();
        let balls = vec![BALL_MAX, BALL_MAX * TAPER, BALL_MAX * TAPER * TAPER];
        body.stand(x, self.rest(x), balls);
        body.id = self.next;
        self.next += 1;
        self.bodies.push(body);
    }
}

/// `values` at a fractional index, 0 past either end.
fn sample(values: &[f32], at: f32) -> f32 {
    if at.is_nan() || at < 0.0 {
        return 0.0;
    }
    let index = at as usize;
    let Some(&low) = values.get(index) else {
        return 0.0;
    };
    let high = values.get(index + 1).copied().unwrap_or(low);
    low + (high - low) * (at - index as f32)
}
