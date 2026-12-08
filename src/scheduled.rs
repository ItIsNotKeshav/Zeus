//! Scheduled messages (beta): text written now, put back in front of the
//! person at a time they pick.
//!
//! Zeus never sends anything on its own: WhatsApp's terms forbid automated
//! use and ban accounts for it (see "Product boundaries" in `AGENTS.md`). So
//! a scheduled message is a reminder. At its time the worker moves the text
//! into the chat's draft and the window announces it; the person reads it
//! and presses Send, as with anything else they type.
//!
//! Where each piece lives:
//!
//! - This module is the pure logic: how long the worker may sleep, whether a
//!   reminder fired late, how its text joins a draft, and the dialog's draft
//!   with its date and time parsing. It reads no clock of its own: every
//!   function takes the time it is given, so tests drive it with
//!   [`FakeClock`].
//! - `archive/scheduled.rs` keeps the reminders in the encrypted archive (the
//!   text is message content) and hands out the due ones exactly once.
//! - `backend/worker.rs` sleeps until the next one is due and fires it.
//! - `app/scheduled.rs` and `ui/scheduled.rs` are the window's side.
//!
//! Times are Unix seconds, so a reminder stays fixed to its moment: a time
//! zone change or a daylight saving shift moves the clock reading it shows,
//! never when it fires. The dialog reads and shows local time.

use std::time::Duration;

use crate::model::ChatId;

/// One scheduled message as the archive stores it.
///
/// `text` is personal data: never log it. `Debug` leaves it out for that
/// reason.
#[derive(Clone, PartialEq, Eq)]
pub struct Scheduled {
    /// The archive's row id; stable for the reminder's whole life.
    pub id: i64,
    pub chat: ChatId,
    pub text: String,
    /// When it is due, in Unix seconds.
    pub due_at: i64,
}

impl std::fmt::Debug for Scheduled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scheduled")
            .field("id", &self.id)
            .field("due_at", &self.due_at)
            .field("text", &format_args!("<{} bytes>", self.text.len()))
            .finish_non_exhaustive()
    }
}

/// A reminder fired more than this many seconds after its time is "late":
/// Zeus was closed, the account was still loading, or the machine slept.
/// The window says so, so a message meant for 9:00 is not taken for one
/// that has just come due at 11:00.
pub const LATE_AFTER: i64 = 60;

/// The longest the worker sleeps before looking at the wall clock again.
///
/// The worker's timer runs on the monotonic clock, which on macOS stands
/// still while the machine sleeps, and the wall clock can be set forward or
/// back. Waking at least once a minute bounds how late either can make a
/// reminder, while a reminder due sooner still gets a timer of its own and
/// fires on the second.
pub const MAX_SLEEP: Duration = Duration::from_secs(60);

/// The longest a scheduled message may be. WhatsApp allows about 65,000
/// characters; the composer's own limit is the same.
pub const MAX_TEXT: usize = 65_536;

/// How far ahead a reminder may be set: a year is plenty for a beta, and
/// keeps a mistyped year from parking a message for a decade.
pub const MAX_AHEAD: i64 = 366 * 24 * 60 * 60;

/// A source of the current time in milliseconds since the Unix epoch.
///
/// The worker reads [`SystemClock`]; tests read [`FakeClock`] and move it
/// forward by hand.
pub trait Clock {
    fn now_ms(&self) -> i64;
}

/// The machine's wall clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or_default()
    }
}

/// A clock that moves only when told to, for tests.
#[derive(Debug, Default)]
pub struct FakeClock(std::cell::Cell<i64>);

impl FakeClock {
    /// A clock reading `seconds` past the epoch.
    pub fn at(seconds: i64) -> Self {
        Self(std::cell::Cell::new(seconds * 1000))
    }

    pub fn advance(&self, by: Duration) {
        self.0.set(self.0.get() + by.as_millis() as i64);
    }

    /// Jumps the clock, as setting the system time or waking from sleep
    /// does.
    pub fn set_ms(&self, ms: i64) {
        self.0.set(ms);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.0.get()
    }
}

/// The current second of `clock`, rounded down. A reminder is due once this
/// reaches its `due_at`.
pub fn now_seconds(clock: &impl Clock) -> i64 {
    clock.now_ms().div_euclid(1000)
}

/// How long the worker may sleep before the next reminder, given the
/// earliest `due_at` in the archive.
///
/// `None` means nothing is scheduled, so there is no timer at all. A
/// reminder already due gives [`Duration::ZERO`]. Anything else is the time
/// left to the due second, capped at [`MAX_SLEEP`].
pub fn wait(next_due: Option<i64>, now_ms: i64) -> Option<Duration> {
    let due_ms = next_due?.saturating_mul(1000);
    let left = due_ms.saturating_sub(now_ms).max(0) as u64;
    Some(Duration::from_millis(left).min(MAX_SLEEP))
}

/// Whether a reminder firing at `now` is late by more than [`LATE_AFTER`].
pub fn is_late(due_at: i64, now: i64) -> bool {
    now.saturating_sub(due_at) > LATE_AFTER
}

/// The draft a chat has once a reminder's `text` comes due: the text alone
/// when nothing was being written, else after what was there, on a line of
/// its own, so neither is lost.
pub fn merge_into_draft(draft: &str, text: &str) -> String {
    let kept = draft.trim_end();
    if kept.trim().is_empty() {
        text.to_owned()
    } else if text.trim().is_empty() {
        draft.to_owned()
    } else {
        format!("{kept}\n{text}")
    }
}

/// What the schedule dialog holds while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    /// The reminder being changed, or `None` for a new one.
    pub editing: Option<i64>,
    pub text: String,
    /// The day, as `YYYY-MM-DD`.
    pub date: String,
    /// The time of day, as `HH:MM` (or `h:MM AM`).
    pub time: String,
}

/// Why the dialog's Schedule button is off. Each is a sentence the dialog
/// shows under the fields, translated there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    NoText,
    TooLong,
    BadDate,
    BadTime,
    InThePast,
    TooFar,
}

impl Invalid {
    /// The English source of the message, for `gettext`.
    pub fn message(self) -> &'static str {
        match self {
            Self::NoText => "Write the message first.",
            Self::TooLong => "The message is too long.",
            Self::BadDate => "Enter the day as YYYY-MM-DD.",
            Self::BadTime => "Enter the time as HH:MM.",
            Self::InThePast => "Pick a time in the future.",
            Self::TooFar => "Pick a time within the next year.",
        }
    }
}

impl Draft {
    /// A new reminder for `text`, set by default to the next five-minute
    /// mark at least an hour from `now`.
    pub fn new(text: String, now: i64, zone: &jiff::tz::TimeZone) -> Self {
        let due = round_up_to_five_minutes(now + 60 * 60);
        let mut draft = Self {
            editing: None,
            text,
            ..Self::default()
        };
        draft.set_due(due, zone);
        draft
    }

    /// The dialog for an existing reminder, with its own text and time.
    pub fn editing(scheduled: &Scheduled, zone: &jiff::tz::TimeZone) -> Self {
        let mut draft = Self {
            editing: Some(scheduled.id),
            text: scheduled.text.clone(),
            ..Self::default()
        };
        draft.set_due(scheduled.due_at, zone);
        draft
    }

    /// Fills the date and time fields with `due` in `zone`.
    pub fn set_due(&mut self, due: i64, zone: &jiff::tz::TimeZone) {
        let Ok(timestamp) = jiff::Timestamp::from_second(due) else {
            return;
        };
        let when = timestamp.to_zoned(zone.clone());
        self.date = when.date().to_string();
        self.time = format!("{:02}:{:02}", when.hour(), when.minute());
    }

    /// The due time the fields name, checked against `now`, or why there
    /// is none.
    pub fn validated(&self, now: i64, zone: &jiff::tz::TimeZone) -> Result<i64, Invalid> {
        if self.text.trim().is_empty() {
            return Err(Invalid::NoText);
        }
        if self.text.chars().count() > MAX_TEXT {
            return Err(Invalid::TooLong);
        }
        let due = parse_local(&self.date, &self.time, zone)?;
        if due <= now {
            return Err(Invalid::InThePast);
        }
        if due - now > MAX_AHEAD {
            return Err(Invalid::TooFar);
        }
        Ok(due)
    }
}

/// Reads a day and a time of day typed in local time as Unix seconds.
///
/// The time takes 24-hour `14:05` or 12-hour `2:05 PM`. A time that a
/// daylight saving change skips (02:30 on the morning clocks go forward)
/// resolves to the moment after the gap, and one that happens twice to the
/// first, as `jiff`'s compatible disambiguation (and most calendars) do.
pub fn parse_local(date: &str, time: &str, zone: &jiff::tz::TimeZone) -> Result<i64, Invalid> {
    let date: jiff::civil::Date = date.trim().parse().map_err(|_| Invalid::BadDate)?;
    let time = parse_time(time).ok_or(Invalid::BadTime)?;
    let zoned = date
        .to_datetime(time)
        .to_zoned(zone.clone())
        .map_err(|_| Invalid::BadDate)?;
    Ok(zoned.timestamp().as_second())
}

fn parse_time(text: &str) -> Option<jiff::civil::Time> {
    let text = text.trim();
    // 12-hour first: "2:05 PM" would otherwise fail the 24-hour form, and a
    // plain "14:05" never matches %p.
    let upper = text.to_ascii_uppercase();
    jiff::civil::Time::strptime("%I:%M %p", &upper)
        .or_else(|_| jiff::civil::Time::strptime("%I:%M%p", &upper))
        .or_else(|_| jiff::civil::Time::strptime("%H:%M", text))
        .ok()
}

/// `seconds` moved up to the next whole five minutes (unchanged when it is
/// one already), so the default time reads like one a person would pick.
fn round_up_to_five_minutes(seconds: i64) -> i64 {
    const STEP: i64 = 5 * 60;
    let rest = seconds.rem_euclid(STEP);
    if rest == 0 {
        seconds
    } else {
        seconds + (STEP - rest)
    }
}

/// The reminders of one chat, soonest first, from the account's whole list.
pub fn of_chat<'a>(all: &'a [Scheduled], chat: &'a str) -> impl Iterator<Item = &'a Scheduled> {
    all.iter().filter(move |scheduled| scheduled.chat == chat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc() -> jiff::tz::TimeZone {
        jiff::tz::TimeZone::UTC
    }

    /// New York's rules since 2007, from a POSIX string rather than the time
    /// zone database, which the Nix build's sandbox does not have.
    fn new_york() -> jiff::tz::TimeZone {
        jiff::tz::TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap()
    }

    /// 2026-11-28 12:00:00 UTC.
    const NOON: i64 = 1_795_867_200;

    #[test]
    fn nothing_scheduled_means_no_timer() {
        assert_eq!(wait(None, NOON * 1000), None);
    }

    #[test]
    fn the_timer_ends_on_the_due_second_and_never_sleeps_past_a_minute() {
        let clock = FakeClock::at(NOON);
        assert_eq!(
            wait(Some(NOON + 10), clock.now_ms()),
            Some(Duration::from_secs(10))
        );
        // Part of a second already gone is taken off the wait.
        clock.advance(Duration::from_millis(250));
        assert_eq!(
            wait(Some(NOON + 10), clock.now_ms()),
            Some(Duration::from_millis(9750))
        );
        // A reminder an hour away still wakes the worker within a minute,
        // where it looks at the wall clock again.
        assert_eq!(wait(Some(NOON + 3600), clock.now_ms()), Some(MAX_SLEEP));
        // Due or overdue: no wait at all.
        assert_eq!(wait(Some(NOON), clock.now_ms()), Some(Duration::ZERO));
        assert_eq!(wait(Some(NOON - 500), clock.now_ms()), Some(Duration::ZERO));
    }

    /// Plays the worker's loop against a fake clock: sleep for what `wait`
    /// says, read the clock, fire what is due. Each reminder fires once, on
    /// its second, even across a clock that jumps.
    #[test]
    fn a_simulated_worker_fires_each_reminder_once_on_its_second() {
        let clock = FakeClock::at(NOON);
        let mut pending = vec![NOON + 5, NOON + 90, NOON + 3 * 3600];
        let mut fired = Vec::new();
        let mut wakes = 0;
        while let Some(sleep) = wait(pending.iter().copied().min(), clock.now_ms()) {
            clock.advance(sleep);
            wakes += 1;
            let now = now_seconds(&clock);
            // The archive's `take_due_scheduled`: what is due leaves the
            // list as it fires, so a later pass cannot fire it again.
            let (due, rest): (Vec<i64>, Vec<i64>) =
                pending.iter().partition(|due_at| **due_at <= now);
            pending = rest;
            for due_at in due {
                fired.push((due_at, now));
            }
            assert!(wakes < 1000, "the loop must settle");
        }
        assert_eq!(
            fired,
            vec![
                (NOON + 5, NOON + 5),
                (NOON + 90, NOON + 90),
                (NOON + 3 * 3600, NOON + 3 * 3600)
            ],
            "every reminder fires on its own second, once"
        );
        // Three hours of waiting took about three wakes a minute at most.
        assert!(wakes <= 3 * 60 + 3, "{wakes} wakes");
    }

    #[test]
    fn a_reminder_missed_while_closed_fires_at_once_and_is_marked_late() {
        // Due at noon; Zeus opens at 15:00.
        let clock = FakeClock::at(NOON + 3 * 3600);
        assert_eq!(wait(Some(NOON), clock.now_ms()), Some(Duration::ZERO));
        assert!(is_late(NOON, now_seconds(&clock)));
        // On time, or a few seconds behind a busy worker, is not late.
        assert!(!is_late(NOON, NOON));
        assert!(!is_late(NOON, NOON + LATE_AFTER));
        assert!(is_late(NOON, NOON + LATE_AFTER + 1));
    }

    #[test]
    fn a_clock_set_forward_fires_what_it_skipped_and_one_set_back_waits() {
        let clock = FakeClock::at(NOON);
        // Asleep for a minute, but the wall clock jumped an hour: overdue.
        clock.set_ms((NOON + 3600) * 1000);
        assert_eq!(wait(Some(NOON + 600), clock.now_ms()), Some(Duration::ZERO));
        // Set back an hour: the reminder is further away, so the worker
        // keeps waking each minute until it is really due.
        clock.set_ms((NOON - 3600) * 1000);
        assert_eq!(wait(Some(NOON + 600), clock.now_ms()), Some(MAX_SLEEP));
    }

    #[test]
    fn a_reminder_joins_the_draft_without_losing_either() {
        assert_eq!(merge_into_draft("", "Happy birthday!"), "Happy birthday!");
        assert_eq!(
            merge_into_draft("  \n", "Happy birthday!"),
            "Happy birthday!"
        );
        assert_eq!(
            merge_into_draft("half a thought  \n", "Happy birthday!"),
            "half a thought\nHappy birthday!"
        );
        assert_eq!(merge_into_draft("kept", " "), "kept");
    }

    #[test]
    fn a_new_draft_defaults_to_a_round_time_an_hour_ahead() {
        // 12:02 becomes 13:05.
        let draft = Draft::new("hi".into(), NOON + 120, &utc());
        assert_eq!(draft.date, "2026-11-28");
        assert_eq!(draft.time, "13:05");
        assert_eq!(draft.editing, None);
        // Already on a five-minute mark: exactly an hour.
        let draft = Draft::new("hi".into(), NOON, &utc());
        assert_eq!(draft.time, "13:00");
    }

    #[test]
    fn the_dialog_reads_local_time_in_either_clock_format() {
        let zone = new_york();
        // 07:00 in New York in November (EST, UTC-5) is 12:00 UTC.
        assert_eq!(parse_local("2026-11-28", "07:00", &zone), Ok(NOON));
        assert_eq!(parse_local(" 2026-11-28 ", "7:00 am", &zone), Ok(NOON));
        assert_eq!(parse_local("2026-11-28", "7:00AM", &zone), Ok(NOON));
        assert_eq!(
            parse_local("2026-11-28", "2:30 PM", &utc()),
            Ok(NOON + 9000)
        );
        assert_eq!(
            parse_local("28/11/2026", "07:00", &zone),
            Err(Invalid::BadDate)
        );
        assert_eq!(
            parse_local("2026-02-30", "07:00", &zone),
            Err(Invalid::BadDate)
        );
        assert_eq!(
            parse_local("2026-11-28", "25:00", &zone),
            Err(Invalid::BadTime)
        );
        assert_eq!(
            parse_local("2026-11-28", "soon", &zone),
            Err(Invalid::BadTime)
        );
    }

    #[test]
    fn daylight_saving_gaps_and_repeats_resolve_like_a_calendar() {
        let zone = new_york();
        // 2027-03-14: clocks go from 02:00 to 03:00. 02:30 does not exist and
        // lands after the gap, at 03:30 EDT (07:30 UTC).
        let skipped = parse_local("2027-03-14", "02:30", &zone).unwrap();
        let after = parse_local("2027-03-14", "03:30", &zone).unwrap();
        assert_eq!(skipped, after);
        // 2027-11-07: 01:30 happens twice; the first (EDT, 05:30 UTC) wins.
        let twice = parse_local("2027-11-07", "01:30", &zone).unwrap();
        let first = jiff::Timestamp::from_second(twice).unwrap();
        assert_eq!(first.to_string(), "2027-11-07T05:30:00Z");
    }

    #[test]
    fn a_reminder_is_fixed_to_its_moment_not_its_clock_reading() {
        // Set for 07:00 in New York, then shown after moving to UTC: the
        // fields read noon, the moment is the same.
        let scheduled = Scheduled {
            id: 1,
            chat: "1@s.whatsapp.net".into(),
            text: "hi".into(),
            due_at: parse_local("2026-11-28", "07:00", &new_york()).unwrap(),
        };
        let draft = Draft::editing(&scheduled, &utc());
        assert_eq!(
            (draft.date.as_str(), draft.time.as_str()),
            ("2026-11-28", "12:00")
        );
        assert_eq!(draft.validated(NOON - 60, &utc()), Ok(scheduled.due_at));
        assert_eq!(draft.editing, Some(1));
    }

    #[test]
    fn the_schedule_button_needs_text_and_a_future_time_within_a_year() {
        let zone = utc();
        let mut draft = Draft::new(String::new(), NOON, &zone);
        assert_eq!(draft.validated(NOON, &zone), Err(Invalid::NoText));
        draft.text = "hi".into();
        assert_eq!(draft.validated(NOON, &zone), Ok(NOON + 3600));
        draft.time = "12:00".into();
        assert_eq!(draft.validated(NOON, &zone), Err(Invalid::InThePast));
        draft.date = "2028-11-28".into();
        assert_eq!(draft.validated(NOON, &zone), Err(Invalid::TooFar));
        draft.date = "next week".into();
        assert_eq!(draft.validated(NOON, &zone), Err(Invalid::BadDate));
        draft.date = "2026-11-28".into();
        draft.time = "13:00".into();
        draft.text = "😀".repeat(MAX_TEXT);
        assert_eq!(draft.validated(NOON, &zone), Ok(NOON + 3600));
        draft.text = "x".repeat(MAX_TEXT + 1);
        assert_eq!(draft.validated(NOON, &zone), Err(Invalid::TooLong));
    }

    #[test]
    fn debug_output_leaves_the_text_out() {
        let scheduled = Scheduled {
            id: 7,
            chat: "1@s.whatsapp.net".into(),
            text: "a secret".into(),
            due_at: NOON,
        };
        let shown = format!("{scheduled:?}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(!shown.contains("s.whatsapp.net"), "{shown}");
    }
}
