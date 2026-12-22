//! The snowmen of whoever is in the open chat (`Settings::festive_direct`,
//! `Settings::festive_people`):
//! one each for the reader and for those who are about, who throw a snowball
//! as they write. One thrown at someone, for a reply, knocks their snowman
//! down, and what they write next builds it up again, a ball at a time.
//!
//! They are apart from the bodies a reader rolls: nothing picks them up, and
//! they take no room from those. Standing still, they ask for no frames.

use super::scene::{BALL_MAX, Body, DRESSING, Place, TAPER, WAVING};

/// The most that stand on the field, the reader's own among them.
pub const MOST: usize = 5;
/// The least a reader can choose: one would only ever be their own.
pub const LEAST: usize = 2;
/// How much smaller they are than one rolled by hand.
const SIZE: f32 = 0.62;
/// How long one takes to come up out of the snow, and to melt once its person
/// has gone.
const RISE: f32 = 0.4;
const MELT: f32 = 1.8;
/// How many balls make one whole, and how long each takes to be put on.
const WHOLE: u8 = 3;
const BUILD: f32 = 0.35;
/// What is left of the lowest ball of one that was knocked down.
const LUMP: f32 = 0.45;
/// How long a snowball is in the air, and how high it goes over a straight
/// line: within the strip the snow falls in.
const FLIGHT: f32 = 0.62;
const ARC: f32 = 46.0;
/// One snowball from each in this time, so an album is not a volley.
const PAUSE: f32 = 1.0;
/// How many are in the air at once.
const BALLS: usize = 8;
/// The room each needs along the field.
const ROOM: f32 = 72.0;
/// Where they stand, as shares of the field, in the order they are taken:
/// the reader's own first, then the one across from it.
const SPOTS: [f32; MOST] = [0.07, 0.93, 0.5, 0.715, 0.285];
/// How near the field's rounded ends one stands.
const END: f32 = 30.0;

/// Where a share of the field is along it.
fn along(share: f32, place: Place) -> f32 {
    (share * place.field).clamp(END, (place.field - END).max(END))
}

/// One person's snowman.
pub struct Person {
    pub id: String,
    pub name: String,
    spot: usize,
    pub body: Body,
    /// How far it has come up, 0 to 1, or how much is left as it melts.
    up: f32,
    leaving: bool,
    /// How many of its balls it has, and how many it shows so far.
    balls: u8,
    built: f32,
    /// Seconds since it last threw.
    threw: f32,
}

impl Person {
    fn moving(&self) -> bool {
        self.leaving
            || self.up < 1.0
            || self.built < f32::from(self.balls)
            || (self.balls == WHOLE && self.body.dressed < DRESSING)
            || self.body.waved < WAVING
    }

    /// How much of it stands, eased.
    fn standing(&self) -> f32 {
        self.up * self.up * (3.0 - 2.0 * self.up)
    }

    /// The puddle it leaves as it melts: how far it reaches to each side, and
    /// how much of it shows.
    pub fn puddle(&self) -> Option<(f32, f32)> {
        let gone = 1.0 - self.standing();
        let shown = (gone * std::f32::consts::PI).sin();
        self.leaving
            .then_some((BALL_MAX * SIZE * (1.0 + gone), shown))
    }

    /// The radii of the balls it shows, from the bottom up.
    fn radii(&self) -> Vec<f32> {
        let size = BALL_MAX * SIZE;
        let mut radii = Vec::with_capacity(usize::from(WHOLE));
        for ball in 0..WHOLE {
            let on = (self.built - f32::from(ball)).clamp(0.0, 1.0);
            let on = crate::theme::ease_out(on);
            // The lowest goes first as it melts, so the head and its hat sink.
            let gone = (1.0 - self.standing()) * (1.3 - 0.15 * f32::from(ball));
            let radius = size * TAPER.powi(i32::from(ball)) * (1.0 - gone).max(0.0);
            if ball == 0 {
                radii.push(radius * (LUMP + (1.0 - LUMP) * on));
            } else if on > 0.0 {
                radii.push(radius * on);
            }
        }
        radii
    }
}

/// A snowball on its way.
struct Ball {
    from: String,
    /// At someone, or at the open snow at this share of the field.
    to: Result<String, f32>,
    age: f32,
}

/// Where a snowball burst.
pub struct Splash {
    pub x: f32,
    pub y: f32,
    pub hit: bool,
}

#[derive(Default)]
pub struct People {
    pub all: Vec<Person>,
    balls: Vec<Ball>,
}

impl People {
    /// Has a snowman stand for each of `wanted`, most welcome first, as far
    /// as `most` and the field allow. The others go; those who stay keep
    /// their places.
    pub fn seat(&mut self, wanted: &[(String, String)], most: usize, field: f32) {
        let room = ((field / ROOM) as usize).min(most).min(MOST);
        let wanted = &wanted[..wanted.len().min(room)];
        for person in &mut self.all {
            person.leaving = !wanted.iter().any(|(id, _)| *id == person.id);
        }
        for (id, name) in wanted {
            if self.all.iter().any(|person| person.id == *id) {
                continue;
            }
            // One on its way out still has its place for a moment.
            let free = (0..MOST).find(|spot| self.all.iter().all(|person| person.spot != *spot));
            let Some(spot) = free else {
                continue;
            };
            self.all.push(Person {
                id: id.clone(),
                name: name.clone(),
                spot,
                body: Body::standing(),
                up: 0.0,
                leaving: false,
                balls: WHOLE,
                built: f32::from(WHOLE),
                threw: PAUSE,
            });
        }
    }

    /// `from` wrote, replying to `to` if anyone. A reply throws at whoever it
    /// answers. Anything else puts a ball back on a snowman that was knocked
    /// down, and one that is whole throws into the open snow. Out of sight
    /// (`seen`) nothing is thrown, but it is still built up.
    pub fn wrote(&mut self, from: &str, to: Option<&str>, seen: bool) {
        let at = to.filter(|to| *to != from && self.all.iter().any(|person| person.id == *to));
        if at.is_none()
            && let Some(person) = self.all.iter_mut().find(|person| person.id == from)
            && person.balls < WHOLE
        {
            person.balls += 1;
            return;
        }
        if seen {
            self.throw(from, at);
        }
    }

    /// `from` throws a snowball: at `to` when they are here, or else into the
    /// open snow. False when nothing is thrown.
    pub fn throw(&mut self, from: &str, to: Option<&str>) -> bool {
        let here = |id: &str| {
            self.all
                .iter()
                .find(|person| person.id == id && !person.leaving)
        };
        let Some(thrower) = here(from) else {
            return false;
        };
        if thrower.threw < PAUSE || self.balls.len() >= BALLS {
            return false;
        }
        let share = SPOTS[thrower.spot];
        // Clear of the others, who stand further off than this.
        let open = if share > 0.5 {
            share - 0.095
        } else {
            share + 0.095
        };
        let to = match to.filter(|to| *to != from).and_then(here) {
            Some(target) => Ok(target.id.clone()),
            None => Err(open),
        };
        // One still coming up out of the snow throws once it stands.
        let wait = (1.0 - thrower.up) * RISE;
        self.balls.push(Ball {
            from: from.to_owned(),
            to,
            age: -wait,
        });
        if let Some(thrower) = self.all.iter_mut().find(|person| person.id == from) {
            thrower.threw = -wait;
        }
        true
    }

    /// Whether anyone or any snowball moves.
    pub fn moving(&self) -> bool {
        !self.balls.is_empty() || self.all.iter().any(Person::moving)
    }

    /// Puts everything where it ends up, for a reader who asked for less
    /// motion.
    pub fn still(&mut self) {
        self.balls.clear();
        self.all.retain(|person| !person.leaving);
        for person in &mut self.all {
            (person.up, person.built) = (1.0, f32::from(person.balls));
            (person.body.dressed, person.body.waved) = (DRESSING, WAVING);
        }
    }

    /// Carries them on by `dt`, and answers where snowballs burst. `rest` is
    /// how high something stands at a place along the field.
    pub fn step(&mut self, dt: f32, place: Place, rest: impl Fn(f32) -> f32) -> Vec<Splash> {
        for person in &mut self.all {
            let way = if person.leaving {
                -dt / MELT
            } else {
                dt / RISE
            };
            person.up = (person.up + way).clamp(0.0, 1.0);
            person.built = (person.built + dt / BUILD).min(f32::from(person.balls));
            // It is dressed once its head is on.
            person.body.dressed = if person.built < f32::from(WHOLE) {
                0.0
            } else {
                person.body.dressed + dt
            };
            person.threw += dt;
            person.body.waved += dt;
        }
        self.all.retain(|person| !person.leaving || person.up > 0.0);
        let mut splashes = Vec::new();
        let mut landed = Vec::new();
        for ball in &mut self.balls {
            let before = ball.age;
            ball.age += dt;
            if before <= 0.0
                && ball.age > 0.0
                && let Some(person) = self.all.iter_mut().find(|person| person.id == ball.from)
            {
                // The arm goes up as it lets go.
                person.body.waved = 0.0;
            }
            if ball.age >= FLIGHT {
                landed.push(ball.to.clone().ok());
            }
        }
        for ball in self.balls.iter().filter(|ball| ball.age >= FLIGHT) {
            if let Some((x, y)) = self.at(ball, place, &rest) {
                splashes.push(Splash {
                    x,
                    y,
                    hit: ball.to.is_ok(),
                });
            }
        }
        self.balls.retain(|ball| ball.age < FLIGHT);
        for person in &mut self.all {
            if landed.iter().flatten().any(|id| *id == person.id) {
                (person.balls, person.built) = (0, 0.0);
                person.body.dressed = 0.0;
            }
            let x = along(SPOTS[person.spot], place);
            let radii = person.radii();
            person.body.stand(x, rest(x), radii);
        }
        splashes
    }

    /// Where a snowball is, on the ground: none before it leaves the hand,
    /// or when who threw it is gone.
    fn at(&self, ball: &Ball, place: Place, rest: impl Fn(f32) -> f32) -> Option<(f32, f32)> {
        let person = |id: &str| self.all.iter().find(|person| person.id == id);
        if ball.age <= 0.0 {
            return None;
        }
        let from = &person(&ball.from)?.body;
        let to = match &ball.to {
            Ok(id) => {
                let body = &person(id)?.body;
                (body.x, body.y + body.height() * 0.72)
            }
            Err(share) => {
                let x = along(*share, place);
                (x, rest(x))
            }
        };
        let from = (from.x, from.y + from.height() * 0.8);
        let t = (ball.age / FLIGHT).clamp(0.0, 1.0);
        let x = from.0 + (to.0 - from.0) * t;
        let y = from.1 + (to.1 - from.1) * t + ARC * 4.0 * t * (1.0 - t);
        Some((x, y))
    }

    /// Where the snowballs in the air are.
    pub fn flying(&self, place: Place, rest: impl Fn(f32) -> f32) -> Vec<(f32, f32)> {
        self.balls
            .iter()
            .filter_map(|ball| self.at(ball, place, &rest))
            .collect()
    }
}
