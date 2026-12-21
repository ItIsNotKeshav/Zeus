//! The Christmas and New Year look: which part of the season it is.
//!
//! The look comes and goes with the calendar, as Telegram's does: it shows
//! from 1 December to 7 January, local time, while `Settings::festive` is on.
//! Outside those days nothing of it is drawn and Settings does not offer it.
//! The snow itself lives in [`crate::ui::snow`].

use std::cell::Cell;

use jiff::civil::Date;

/// Which part of the season it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Season {
    /// 1 to 26 December.
    Christmas,
    /// 27 December to 7 January.
    NewYear,
}

impl Season {
    /// The part of the season `date` falls in, if any.
    fn on(date: Date) -> Option<Self> {
        match (date.month(), date.day()) {
            (12, 1..=26) => Some(Self::Christmas),
            (12, _) | (1, 1..=7) => Some(Self::NewYear),
            _ => None,
        }
    }
}

/// How long after midnight a window that was away still greets the year.
const GREETING: i64 = 10 * 60;

/// What the calendar says, and until when it says so.
#[derive(Clone, Copy)]
struct Today {
    season: Option<Season>,
    /// When the day began and when the next one does, in Unix seconds.
    from: i64,
    until: i64,
    /// The day is 1 January.
    new_year: bool,
    /// The day after is.
    eve: bool,
}

thread_local! {
    /// Asked on every frame, so the calendar is read once a day. Kept by the
    /// thread that draws.
    static TODAY: Cell<Option<Today>> = const { Cell::new(None) };
    /// The season demos and tests say it is, so what they draw does not
    /// depend on the day they run.
    static PINNED: Cell<Option<Option<Season>>> =
        const { Cell::new(if cfg!(test) { Some(None) } else { None }) };
}

/// Fixes the season for this thread, whatever the calendar says.
#[cfg(any(test, feature = "demo"))]
pub fn pin(season: Option<Season>) {
    PINNED.set(Some(season));
}

fn today() -> Option<Today> {
    let now = crate::util::now();
    if let Some(today) = TODAY.get()
        && (today.from..today.until).contains(&now)
    {
        return Some(today);
    }
    let zone = crate::util::zone();
    let date = jiff::Timestamp::from_second(now)
        .ok()?
        .to_zoned(zone.clone())
        .date();
    let start = |date: Date| {
        date.to_zoned(zone.clone())
            .ok()
            .map(|at| at.timestamp().as_second())
    };
    let tomorrow = date.tomorrow().ok()?;
    let today = Today {
        season: Season::on(date),
        from: start(date)?,
        until: start(tomorrow)?,
        new_year: (date.month(), date.day()) == (1, 1),
        eve: (tomorrow.month(), tomorrow.day()) == (1, 1),
    };
    TODAY.set(Some(today));
    Some(today)
}

/// The part of the season it is now, if any.
pub fn season() -> Option<Season> {
    match PINNED.get() {
        Some(pinned) => pinned,
        None => today()?.season,
    }
}

/// Whether the year has only just begun.
pub fn year_just_began() -> bool {
    PINNED.get().is_none()
        && today().is_some_and(|today| {
            today.new_year && crate::util::now().saturating_sub(today.from) < GREETING
        })
}

/// How long until the new year, on its eve.
pub fn until_new_year() -> Option<std::time::Duration> {
    if PINNED.get().is_some() {
        return None;
    }
    let today = today().filter(|today| today.eve)?;
    let left = today.until.saturating_sub(crate::util::now()).max(0);
    Some(std::time::Duration::from_secs(left as u64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn the_season_runs_from_december_to_the_first_week_of_january() {
        for (day, season) in [
            (date(2026, 11, 30), None),
            (date(2026, 12, 1), Some(Season::Christmas)),
            (date(2026, 12, 26), Some(Season::Christmas)),
            (date(2026, 12, 27), Some(Season::NewYear)),
            (date(2027, 1, 7), Some(Season::NewYear)),
            (date(2027, 1, 8), None),
            (date(2027, 7, 1), None),
        ] {
            assert_eq!(Season::on(day), season, "{day}");
        }
    }

    #[test]
    fn tests_have_no_season_unless_they_ask_for_one() {
        assert_eq!(season(), None);
        pin(Some(Season::NewYear));
        assert_eq!(season(), Some(Season::NewYear));
        assert!(!year_just_began());
        assert_eq!(until_new_year(), None);
    }
}
