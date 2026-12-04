//! A reminder's timing: what its first column says, and when that is.
//!
//! A timing is a date — `2026-11-20` once, `04-12` every year — or, for anything else, cron as
//! crontab writes it: five fields, minute hour day-of-month month weekday. A few short forms are
//! cron underneath (`daily`, `mon`, `mon,thu`, `20th`, `last`). What cron can't say — every 4
//! years, every other week — is ISO 8601's repeat: `R/2028-07-14/P4Y`, a first date and a period.
//! A date, a short form or a repeat may carry a time after it (`2026-11-20 10:30`, `mon 18:00`);
//! cron says its own time, `* *` for the whole day. `-` is no timing: a chore.
//!
//! Where a timing may be written depends on its file: a recurring file's reminders come back, so
//! they take repeating timings — a full date there repeats every year from it — and a to-do
//! file's take full dates, or `-`.

use std::str::FromStr;

use jiff::Zoned;
use jiff::civil::{Date, DateTime, Time};

use crate::words;

/// When a reminder is due.
#[derive(Debug, Clone)]
pub enum Timing {
    /// None: a chore, pending until done.
    None,
    /// Once: a full date in a to-do file — the whole day, or a moment on it.
    Once { date: Date, time: Option<Time> },
    /// Repeating: cron, as the short forms are too.
    Repeating(Box<Repeat>),
    /// Repeating by a period from a first date: ISO 8601's repeat, `R/2028-07-14/P4Y`.
    Interval(Interval),
}

/// ISO 8601's repeat — a first date, and the period between its dates — unbounded.
#[derive(Debug, Clone)]
pub struct Interval {
    /// The first date.
    start: Date,
    /// Each date's time, if it has one; the whole day if not.
    time: Option<Time>,
    /// The period between the dates: whole days, weeks, months or years.
    period: jiff::Span,
}

/// A repeating timing: a cron pattern, and the date it starts from, if any.
#[derive(Debug, Clone)]
pub struct Repeat {
    cron: croner::Cron,
    /// The pattern's five fields, as cron reads them.
    fields: [String; 5],
    /// The full date a recurring file wrote (`1990-04-12`): none of its dates comes before it.
    since: Option<Date>,
}

/// One of a timing's dates: a whole day, or a moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence {
    /// When it starts: the day's first moment, or the moment itself.
    pub start: Zoned,
    /// A whole day, which ends when the day does — or a moment, over once it has come.
    pub all_day: bool,
}

impl Occurrence {
    /// When it is over: the day's end, or the moment itself.
    pub fn end(&self) -> Zoned {
        if !self.all_day {
            return self.start.clone();
        }
        let tomorrow = self.start.date().tomorrow().expect("a date before the end of time");
        day_start(tomorrow, &self.start)
    }

    /// It as a `.done` file records a round: the date, or the date and the time.
    pub fn key(&self) -> String {
        if self.all_day {
            self.start.date().to_string()
        } else {
            self.start.datetime().strftime("%Y-%m-%dT%H:%M").to_string()
        }
    }

    /// Whether a round recorded as `key` (see [`Occurrence::key`]) is this one or a later one.
    pub fn handled_by(&self, key: &str) -> bool {
        parse_key(key).is_some_and(|handled| handled >= self.start.datetime())
    }
}

/// A recorded round's key, as a date and time (a day's key, at its start).
pub(crate) fn parse_key(key: &str) -> Option<DateTime> {
    key.parse::<DateTime>()
        .ok()
        .or_else(|| key.parse::<Date>().ok().map(|date| date.at(0, 0, 0, 0)))
}

impl Timing {
    /// The timing `text` writes, in a recurring file or a to-do file — or what's wrong with it,
    /// said to the writer.
    pub fn parse(text: &str, recurring: bool) -> Result<Timing, String> {
        let text = text.trim();
        if text == words::NO_TIMING {
            return if recurring {
                Err(format!(
                    "`{text}` (no timing) is for to-do files: in a recurring file, a reminder needs a timing to come back by"
                ))
            } else {
                Ok(Timing::None)
            };
        }
        if text.starts_with('@') {
            return Err(format!(
                "cron's `{text}` isn't taken: write `{}`, or cron's five fields (`* * 1 * *`)",
                words::DAILY
            ));
        }
        let tokens: Vec<&str> = text.split_whitespace().collect();
        let timing = match tokens[..] {
            [_, _, _, _, _] => Timing::Repeating(Box::new(Repeat::cron(text, None)?)),
            [form] => short(form, None, recurring)?,
            // Midnight is the day itself, as no time is (the developer's call, 2026-12-03): a
            // reminder at 00:00 would otherwise pass as its day begins, never due today.
            [form, time] => {
                let time = parse_time(time)?;
                short(form, (time != Time::midnight()).then_some(time), recurring)?
            }
            _ => return Err(unreadable(text)),
        };
        if !recurring && matches!(timing, Timing::Repeating(_) | Timing::Interval(_)) {
            return Err(format!(
                "`{text}` repeats, and this is a to-do file: give a full date (2026-04-12), or set `recurring = true`"
            ));
        }
        Ok(timing)
    }

    /// The timing's date `now` is on, or the last before it — and its first after.
    pub fn around(&self, now: &Zoned) -> (Option<Occurrence>, Option<Occurrence>) {
        match self {
            Timing::None => (None, None),
            Timing::Once { date, time } => {
                let once = occurrence_on(*date, *time, now);
                if once.start <= *now { (Some(once), None) } else { (None, Some(once)) }
            }
            Timing::Repeating(repeat) => (repeat.latest(now), repeat.next(now)),
            Timing::Interval(interval) => (interval.latest(now), interval.next(now)),
        }
    }

    /// The timing's first `count` dates after `now`.
    pub fn upcoming(&self, now: &Zoned, count: usize) -> Vec<Occurrence> {
        let mut found = Vec::new();
        let mut from = now.clone();
        while found.len() < count {
            let Some(next) = self.around(&from).1 else { break };
            from = next.start.clone();
            found.push(next);
        }
        found
    }

    /// The full date a recurring file wrote it with (`1990-04-12`): the date its dates count their
    /// years from.
    pub fn since(&self) -> Option<Date> {
        match self {
            Timing::Repeating(repeat) => repeat.since(),
            Timing::Interval(interval) => Some(interval.start),
            Timing::None | Timing::Once { .. } => None,
        }
    }

    /// Whether it names one day a year: `04-12`, `1990-04-12`, or cron naming one day of one
    /// month (`* * 12 4 *`, `0 9 12 4 *`) — and no weekday, which comes every week.
    pub fn is_once_a_year(&self) -> bool {
        match self {
            Timing::Repeating(repeat) => {
                let [_, _, day, _, weekday] = repeat.fields();
                weekday == "*"
                    && day != "L"
                    && repeat.days().len() == 1
                    && repeat.months().len() == 1
            }
            Timing::Interval(interval) => {
                interval.period.fieldwise() == jiff::Span::new().years(1).fieldwise()
            }
            Timing::None | Timing::Once { .. } => false,
        }
    }
}

/// What can't be read as a timing, said with what can.
fn unreadable(text: &str) -> String {
    format!(
        "can't read the timing `{text}`: write a date (2026-11-20; 04-12 yearly), `{}`, a weekday (`mon`, `mon,thu`), a day of the month (`20th`), `{}`, a repeat (`R/2028-07-14/P4Y`), cron's five fields, or `{}` for none",
        words::DAILY,
        words::LAST,
        words::NO_TIMING
    )
}

/// A date or a short form, and the time it may carry.
fn short(form: &str, time: Option<Time>, recurring: bool) -> Result<Timing, String> {
    let (minute, hour) = match time {
        Some(time) => (time.minute().to_string(), time.hour().to_string()),
        None => ("*".to_owned(), "*".to_owned()),
    };
    let cron = |day: &str, month: &str, weekday: &str| {
        Repeat::pattern(&format!("{minute} {hour} {day} {month} {weekday}"), None)
            .map(|repeat| Timing::Repeating(Box::new(repeat)))
    };
    if form.eq_ignore_ascii_case(words::DAILY) {
        return cron("*", "*", "*");
    }
    if form.eq_ignore_ascii_case(words::LAST) {
        return cron("L", "*", "*");
    }
    if let Some(days) = weekdays(form) {
        return cron("*", "*", &days);
    }
    if let Some(day) = ordinal(form) {
        return cron(&day?.to_string(), "*", "*");
    }
    if let Some(repeat) = form.strip_prefix(['R', 'r'])
        && repeat.contains('/')
    {
        return Interval::parse(form, repeat, time).map(Timing::Interval);
    }
    let parts: Vec<&str> = form.split('-').collect();
    if !parts.iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())) {
        return Err(unreadable(form));
    }
    let number = |part: &str| part.parse::<i16>().map_err(|_| unreadable(form));
    match parts[..] {
        [year, month, day] if year.len() == 4 => {
            let (year, month, day) = (number(year)?, number(month)?, number(day)?);
            let date = date(year, month, day, form)?;
            if !recurring {
                return Ok(Timing::Once { date, time });
            }
            let pattern = format!("{minute} {hour} {} {} *", date.day(), date.month());
            Ok(Timing::Repeating(Box::new(Repeat::pattern(&pattern, Some(date))?)))
        }
        [month, day] => {
            let (month, day) = (number(month)?, number(day)?);
            // Checked against a leap year, where every day of the year is: `02-29` is a date.
            let date = self::date(2024, month, day, form)?;
            cron(&date.day().to_string(), &date.month().to_string(), "*")
        }
        _ => Err(unreadable(form)),
    }
}

/// The day of the month an ordinal names — `1st`, `2nd`, `20th`, `31st` — if `form` is one; or why
/// it can't be one.
fn ordinal(form: &str) -> Option<Result<u8, String>> {
    let lower = form.to_ascii_lowercase();
    let digits = words::ORDINAL_SUFFIXES.iter().find_map(|suffix| lower.strip_suffix(suffix))?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let day = digits.parse::<u8>().ok().filter(|day| (1..=31).contains(day));
    Some(day.ok_or_else(|| format!("`{form}` isn't a day of the month: 1st to 31st")))
}

/// `year-month-day`, if that is a date.
fn date(year: i16, month: i16, day: i16, written: &str) -> Result<Date, String> {
    let (Ok(month), Ok(day)) = (i8::try_from(month), i8::try_from(day)) else {
        return Err(not_a_date(written));
    };
    Date::new(year, month, day).map_err(|_| not_a_date(written))
}

/// What a date that isn't one is told.
fn not_a_date(written: &str) -> String {
    format!("`{written}` isn't a date: year-month-day, MONTH BEFORE DAY (April 12th is 04-12)")
}

/// The weekdays `form` names, comma-joined as cron's weekday field writes them — if every name
/// in it is one.
fn weekdays(form: &str) -> Option<String> {
    let names: Vec<String> = form.split(',').map(str::to_ascii_lowercase).collect();
    let known = |name: &String| words::WEEKDAYS.iter().any(|(short, _)| short == name);
    names.iter().all(known).then(|| names.join(","))
}

/// A time as a timing writes it: 24-hour, `H:MM` or `HH:MM`.
fn parse_time(text: &str) -> Result<Time, String> {
    let wrong = || format!("can't read the time `{text}`: write it 24-hour, like 09:30 or 18:00");
    let (hour, minute) = text.split_once(':').ok_or_else(wrong)?;
    let digits = |part: &str, most: usize| {
        (1..=most).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())
    };
    if !digits(hour, 2) || !digits(minute, 2) || minute.len() != 2 {
        return Err(wrong());
    }
    let (hour, minute) =
        (hour.parse::<i8>().map_err(|_| wrong())?, minute.parse().map_err(|_| wrong())?);
    Time::new(hour, minute, 0, 0).map_err(|_| wrong())
}

/// The characters each of cron's fields may hold, as crontab writes them — names in the month and
/// the weekday only. croner reads more (`L`, `W`, `#`, `?`, a seconds field), none of it crontab's.
fn crontab_field(field: &str, index: usize) -> bool {
    let named = index >= 3;
    field
        .chars()
        .all(|c| c.is_ascii_digit() || "*,-/".contains(c) || (named && c.is_ascii_alphabetic()))
}

impl Repeat {
    /// The cron a file writes — five fields, as crontab writes them — starting from `since`.
    fn cron(text: &str, since: Option<Date>) -> Result<Repeat, String> {
        let fields: Vec<&str> = text.split_whitespace().collect();
        if let Some(i) = (0..fields.len()).find(|&i| !crontab_field(fields[i], i)) {
            return Err(format!(
                "`{}` isn't cron as crontab writes it: digits, month and weekday names, `*`, `,`, `-` and `/` only",
                fields[i]
            ));
        }
        Repeat::pattern(text, since)
    }

    /// A pattern croner reads, starting from `since` — a short form's translation (`last` is
    /// croner's `L`) or the cron a file writes, already checked.
    fn pattern(text: &str, since: Option<Date>) -> Result<Repeat, String> {
        let fields: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
        let fields: [String; 5] = fields.try_into().map_err(|_| unreadable(text))?;
        let text = fields.join(" ");
        let cron = croner::Cron::from_str(&text)
            .map_err(|why| format!("can't read the cron `{text}`: {why}"))?;
        let repeat = Repeat { cron, fields, since };
        let from = since.unwrap_or(Date::constant(2000, 1, 1));
        let reference = from.to_zoned(jiff::tz::TimeZone::UTC).expect("a day in UTC");
        if repeat.cron.find_next_occurrence(&reference, true).is_err() {
            return Err(format!("`{text}` never comes: no date matches it"));
        }
        Ok(repeat)
    }

    /// The pattern's five fields, as cron reads them.
    pub fn fields(&self) -> &[String; 5] {
        &self.fields
    }

    /// The full date it starts from, if a recurring file wrote one.
    pub fn since(&self) -> Option<Date> {
        self.since
    }

    /// Whether each of its dates is a whole day: its time is cron's `* *` — or midnight alone,
    /// `0 0`, which is the day itself as no time is.
    pub fn all_day(&self) -> bool {
        (self.fields[0] == "*" && self.fields[1] == "*") || self.times() == (vec![0], vec![0])
    }

    /// The days of the month it names, from 1 (empty for the month's last day, `last`).
    pub fn days(&self) -> Vec<u16> {
        self.cron.pattern.days.values()
    }

    /// The months it names, from 1.
    pub fn months(&self) -> Vec<u16> {
        self.cron.pattern.months.values()
    }

    /// The weekdays it names, Sunday as 0.
    pub fn weekdays(&self) -> Vec<u16> {
        let mut days: Vec<u16> =
            self.cron.pattern.days_of_week.values().into_iter().map(|day| day % 7).collect();
        days.sort_unstable();
        days.dedup();
        days
    }

    /// The hours and minutes of the day it names — its dates' time, when they have one.
    pub fn times(&self) -> (Vec<u16>, Vec<u16>) {
        (self.cron.pattern.hours.values(), self.cron.pattern.minutes.values())
    }

    /// Its date `now` is on, or the last before it.
    fn latest(&self, now: &Zoned) -> Option<Occurrence> {
        let found = if self.all_day() {
            let today = day_start(now.date(), now);
            let day = if self.cron.is_time_matching(&today).unwrap_or(false) {
                Some(today)
            } else {
                self.cron.find_previous_occurrence(&today, false).ok()
            };
            day.map(|day| self.on(&day))
        } else {
            self.cron.find_previous_occurrence(now, true).ok().map(|at| self.on(&at))
        };
        found.filter(|occurrence| self.since.is_none_or(|since| occurrence.start.date() >= since))
    }

    /// Its first date after `now`.
    fn next(&self, now: &Zoned) -> Option<Occurrence> {
        let after = match self.since.map(|since| day_start(since, now)) {
            Some(since) if since > *now => {
                return self.cron.find_next_occurrence(&since, true).ok().map(|at| self.on(&at));
            }
            _ => now,
        };
        if self.all_day() {
            let tomorrow = day_start(after.date().tomorrow().ok()?, after);
            self.cron.find_next_occurrence(&tomorrow, true).ok().map(|day| self.on(&day))
        } else {
            self.cron.find_next_occurrence(after, false).ok().map(|at| self.on(&at))
        }
    }

    /// The occurrence a match at `at` is: its whole day, or the moment.
    fn on(&self, at: &Zoned) -> Occurrence {
        if self.all_day() {
            Occurrence { start: day_start(at.date(), at), all_day: true }
        } else {
            Occurrence { start: at.clone(), all_day: false }
        }
    }
}

impl Interval {
    /// The repeat `written` writes — `R/2028-07-14/P4Y`, `R/2026-11-09/P2W`; `repeat` is what follows
    /// its `R` — with the time written after it, if any.
    fn parse(written: &str, repeat: &str, time: Option<Time>) -> Result<Interval, String> {
        let wrong = || {
            format!(
                "can't read the repeat `{written}`: write R/<first date>/<period>, like R/2028-07-14/P4Y"
            )
        };
        let Some(("", rest)) = repeat.split_once('/') else {
            return Err(format!(
                "`{written}` gives a count of repeats, which isn't taken: write R/<first date>/<period>, for no end"
            ));
        };
        let (start, period) = rest.split_once('/').ok_or_else(wrong)?;
        let (start, start_time) = match start.split_once(['T', 't']) {
            Some((date, at)) => (date, Some(parse_time(at)?)),
            None => (start, None),
        };
        let start: Date = start.parse().map_err(|_| not_a_date(start))?;
        let time = match (time, start_time) {
            (Some(_), Some(_)) => return Err(format!("`{written}` has a time already: write one")),
            (time, start_time) => time.or(start_time),
        };
        // Whole days at the least: a period that is its own years, months, weeks and days.
        let whole = |span: &jiff::Span| {
            let calendar = jiff::Span::new()
                .years(span.get_years())
                .months(span.get_months())
                .weeks(span.get_weeks())
                .days(span.get_days());
            span.fieldwise() == calendar.fieldwise()
        };
        let period = period
            .starts_with(['P', 'p'])
            .then(|| period.parse::<jiff::Span>().ok())
            .flatten()
            .filter(|span| whole(span) && span.is_positive())
            .ok_or_else(|| {
                format!(
                    "can't read the period `{period}`: write whole years, months, weeks or days, ISO 8601's way — P4Y, P2M, P2W, P10D"
                )
            })?;
        Ok(Interval { start, time, period })
    }

    /// Its first date.
    pub fn start(&self) -> Date {
        self.start
    }

    /// Each date's time, if it has one.
    pub fn time(&self) -> Option<Time> {
        self.time
    }

    /// The period between its dates.
    pub fn period(&self) -> jiff::Span {
        self.period
    }

    /// Its date number `index`, from 0: the first date and the period `index` times — counted from
    /// the first each time, so a month's end doesn't drift (January 31st, February 28th, March 31st).
    fn nth(&self, index: i64) -> Option<Date> {
        self.start.checked_add(self.period.checked_mul(index).ok()?).ok()
    }

    /// The number of its last date on or before `day` — none before its first.
    fn on_or_before(&self, day: Date) -> Option<i64> {
        if day < self.start {
            return None;
        }
        let span = |unit: i64, days: f64| unit as f64 * days;
        let period = &self.period;
        let days = span(period.get_years().into(), 365.2425)
            + span(period.get_months().into(), 30.436875)
            + span(period.get_weeks().into(), 7.0)
            + span(period.get_days().into(), 1.0);
        let elapsed = self.start.until(day).map_or(0, |span| span.get_days());
        // An estimate from the average length of the period, then put right, a step or two.
        let mut index = (f64::from(elapsed) / days).floor() as i64;
        while index > 0 && self.nth(index).is_none_or(|date| date > day) {
            index -= 1;
        }
        while self.nth(index + 1).is_some_and(|date| date <= day) {
            index += 1;
        }
        Some(index)
    }

    /// Its date `now` is on, or the last before it.
    fn latest(&self, now: &Zoned) -> Option<Occurrence> {
        let index = self.on_or_before(now.date())?;
        let on = occurrence_on(self.nth(index)?, self.time, now);
        if on.start <= *now {
            return Some(on);
        }
        let before = index.checked_sub(1).filter(|before| *before >= 0)?;
        Some(occurrence_on(self.nth(before)?, self.time, now))
    }

    /// Its first date after `now`.
    fn next(&self, now: &Zoned) -> Option<Occurrence> {
        let Some(index) = self.on_or_before(now.date()) else {
            return Some(occurrence_on(self.start, self.time, now));
        };
        let on = occurrence_on(self.nth(index)?, self.time, now);
        if on.start > *now {
            return Some(on);
        }
        Some(occurrence_on(self.nth(index + 1)?, self.time, now))
    }
}

/// A once-only timing's date, on its day in `now`'s time zone.
fn occurrence_on(date: Date, time: Option<Time>, now: &Zoned) -> Occurrence {
    match time {
        Some(time) => Occurrence {
            start: date
                .to_datetime(time)
                .to_zoned(now.time_zone().clone())
                .expect("a time on a date"),
            all_day: false,
        },
        None => Occurrence { start: day_start(date, now), all_day: true },
    }
}

/// `date`'s first moment, in `zone_of`'s time zone — midnight, or the first moment after it where
/// a clock change skips midnight.
fn day_start(date: Date, zone_of: &Zoned) -> Zoned {
    date.to_zoned(zone_of.time_zone().clone())
        .and_then(|midnight| midnight.start_of_day())
        .expect("a day has a first moment")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Zoned {
        format!("{text}[Europe/London]").parse().unwrap()
    }

    fn recurring(text: &str) -> Timing {
        Timing::parse(text, true).unwrap_or_else(|why| panic!("{text}: {why}"))
    }

    fn days(occurrences: &[Occurrence]) -> Vec<String> {
        occurrences.iter().map(Occurrence::key).collect()
    }

    /// Midnight is the day itself, as no time is: written after a date, a short form or a repeat,
    /// or as cron's `0 0`, it makes a whole day — due today until the day ends, not a moment that
    /// passes as it begins. Midnight among other times stays a moment.
    #[test]
    fn midnight_is_the_whole_day() {
        let now = at("2026-11-15T09:00");
        for written in ["0 0 15 * *", "15th 00:00", "* * 15 * *", "R/2026-11-15/P1M 00:00"] {
            let (latest, _) = recurring(written).around(&now);
            let latest = latest.unwrap_or_else(|| panic!("{written}: no date"));
            assert!(latest.all_day, "{written}");
            assert_eq!(latest.end(), at("2026-11-16T00:00"), "{written}: over when the day is");
        }
        let once = Timing::parse("2026-11-20 00:00", false).unwrap();
        assert!(matches!(once, Timing::Once { time: None, .. }), "{once:?}");
        let Timing::Repeating(twice) = recurring("0 0,12 * * *") else { panic!("cron") };
        assert!(!twice.all_day(), "midnight and noon: two moments");
    }

    /// Every form the template shows is read, in the files it belongs in.
    #[test]
    fn every_form_reads_where_it_belongs() {
        for written in ["2026-11-20", "2026-11-20 10:30", "-"] {
            assert!(Timing::parse(written, false).is_ok(), "to-do: {written}");
        }
        for written in [
            "1990-04-12",
            "04-12",
            "4-12",
            "daily",
            "mon",
            "mon,thu",
            "MON,Thu",
            "last",
            "mon 18:00",
            "* * 1 * *",
            "30 9 1 * *",
            "* * 9 */2 *",
            "* * 9 2-12/2 *",
            "* * 15 1,4,7,10 *",
            "* * * * mon-fri",
            "02-29",
        ] {
            assert!(Timing::parse(written, true).is_ok(), "recurring: {written}");
        }
    }

    /// A timing in the wrong kind of file is told where it goes.
    #[test]
    fn a_timing_in_the_wrong_file_says_where_it_goes() {
        let chore = Timing::parse("-", true).unwrap_err();
        assert!(chore.contains("for to-do files"), "{chore}");
        for repeating in ["04-12", "daily", "mon", "* * 1 * *"] {
            let why = Timing::parse(repeating, false).unwrap_err();
            assert!(why.contains("repeats, and this is a to-do file"), "{repeating}: {why}");
        }
    }

    /// What isn't a timing is told so — with what is.
    #[test]
    fn what_isn_t_a_timing_says_what_is() {
        let cases = [
            ("tomorrow", "can't read the timing"),
            ("04-31", "isn't a date"),
            ("13-01", "isn't a date"),
            ("2026-02-30", "isn't a date"),
            ("mon 25:00", "can't read the time"),
            ("mon 9:5", "can't read the time"),
            ("@daily", "`@daily` isn't taken: write `daily`"),
            ("@monthly", "`@monthly` isn't taken: write `daily`, or cron's five fields"),
            ("* * L * *", "isn't cron as crontab writes it"),
            ("0 * * 9 * *", "can't read the timing"),
            ("* * 31 2 *", "never comes"),
            ("* * 32 * *", "can't read the cron"),
            ("mon,funday", "can't read the timing"),
        ];
        for (written, said) in cases {
            let why = Timing::parse(written, true).unwrap_err();
            assert!(why.contains(said), "{written}: {why}");
        }
    }

    /// A whole-day timing is the day: on it, it's the latest; after it, the next one is ahead.
    #[test]
    fn a_whole_day_timing_is_its_day() {
        let rent = recurring("* * 1 * *");
        let (latest, next) = rent.around(&at("2026-11-01T18:00"));
        assert_eq!(latest.unwrap().key(), "2026-11-01", "the day itself, all of it");
        assert_eq!(next.unwrap().key(), "2026-12-01");
        let (latest, _) = rent.around(&at("2026-11-06T09:00"));
        let latest = latest.unwrap();
        assert!(latest.all_day && latest.end() == at("2026-11-02T00:00"), "over when the day is");
    }

    /// The template's two every-other-month patterns name different months — the difference the
    /// schedule's words exist to show.
    #[test]
    fn every_second_month_starts_where_it_says() {
        let now = at("2026-11-06T09:00");
        assert_eq!(
            days(&recurring("* * 9 */2 *").upcoming(&now, 3)),
            ["2026-11-09", "2027-01-09", "2027-03-09"]
        );
        assert_eq!(
            days(&recurring("* * 9 2-12/2 *").upcoming(&now, 3)),
            ["2026-12-09", "2027-02-09", "2027-04-09"]
        );
        assert_eq!(days(&recurring("* * 9 2,4,6,8,10,12 *").upcoming(&now, 1)), ["2026-12-09"]);
    }

    /// The short forms are the cron they stand for.
    #[test]
    fn the_short_forms_are_cron() {
        let now = at("2026-11-06T09:00"); // a Friday
        assert_eq!(days(&recurring("daily").upcoming(&now, 2)), ["2026-11-07", "2026-11-08"]);
        assert_eq!(days(&recurring("mon,thu").upcoming(&now, 2)), ["2026-11-09", "2026-11-12"]);
        assert_eq!(days(&recurring("last").upcoming(&now, 2)), ["2026-11-30", "2026-12-31"]);
        assert_eq!(days(&recurring("04-12").upcoming(&now, 1)), ["2027-04-12"]);
        assert_eq!(days(&recurring("mon 18:00").upcoming(&now, 1)), ["2026-11-09T18:00"]);
        assert_eq!(days(&recurring("02-29").upcoming(&now, 1)), ["2028-02-29"], "leap days only");
    }

    /// A day-of-month and a weekday both set: a day matching either — cron's own rule.
    #[test]
    fn a_day_and_a_weekday_together_match_either() {
        let now = at("2026-11-06T09:00"); // a Friday
        assert_eq!(
            days(&recurring("* * 13 * fri").upcoming(&now, 3)),
            ["2026-11-13", "2026-11-20", "2026-11-27"]
        );
        assert_eq!(
            days(&recurring("* * 10 * fri").upcoming(&now, 2)),
            ["2026-11-10", "2026-11-13"]
        );
    }

    /// A full date in a recurring file repeats every year from it — and not before it.
    #[test]
    fn a_full_date_repeats_yearly_from_itself() {
        let birthday = recurring("1990-04-12");
        let (latest, next) = birthday.around(&at("2026-11-06T09:00"));
        assert_eq!(
            (latest.unwrap().key(), next.unwrap().key()),
            ("2026-04-12".into(), "2027-04-12".into())
        );
        let wedding = recurring("2027-06-01");
        let (latest, next) = wedding.around(&at("2026-11-06T09:00"));
        assert!(latest.is_none(), "nothing before its first date");
        assert_eq!(next.unwrap().key(), "2027-06-01");
    }

    /// A one-off timing is its day or its moment: ahead of it, next; from it on, latest.
    #[test]
    fn a_one_off_timing_comes_once() {
        let dentist = Timing::parse("2026-11-20 10:30", false).unwrap();
        let (latest, next) = dentist.around(&at("2026-11-20T10:00"));
        assert!(latest.is_none());
        assert_eq!(next.unwrap().key(), "2026-11-20T10:30");
        let (latest, next) = dentist.around(&at("2026-11-20T10:30"));
        assert_eq!(latest.unwrap().key(), "2026-11-20T10:30");
        assert!(next.is_none() && dentist.upcoming(&at("2026-12-01T00:00"), 3).is_empty());
    }

    /// A timing with a time is a moment: the latest is the last one come, inclusive of now.
    #[test]
    fn a_timing_with_a_time_is_a_moment() {
        let lesson = recurring("0 18 * * mon,thu");
        let (latest, next) = lesson.around(&at("2026-11-09T18:00"));
        assert_eq!(latest.unwrap().key(), "2026-11-09T18:00");
        assert_eq!(next.unwrap().key(), "2026-11-12T18:00");
    }

    /// One day a year: a date, without its year or with it, or cron naming one day of one month —
    /// never a weekday, nor more days than one.
    #[test]
    fn once_a_year_is_one_day_of_one_month() {
        for yearly in ["04-12", "1990-04-12", "04-12 09:00", "02-29", "* * 12 4 *", "0 9 12 4 *"] {
            assert!(recurring(yearly).is_once_a_year(), "{yearly}");
        }
        for not in
            ["daily", "mon", "last", "* * 1 * *", "* * 12 4,5 *", "* * 1,2 4 *", "* * 12 4 mon"]
        {
            assert!(!recurring(not).is_once_a_year(), "{not}");
        }
        assert!(
            !Timing::parse("2026-11-20", false).unwrap().is_once_a_year(),
            "once is not yearly"
        );
        assert_eq!(recurring("1990-04-12").since(), Some(jiff::civil::date(1990, 4, 12)));
        assert_eq!(recurring("04-12").since(), None);
    }

    /// A day of the month as an ordinal is that day of every month; a month without the day is
    /// skipped, as cron skips it.
    #[test]
    fn an_ordinal_is_that_day_of_every_month() {
        let now = at("2026-11-10T09:00");
        assert_eq!(days(&recurring("20th").upcoming(&now, 2)), ["2026-11-20", "2026-12-20"]);
        assert_eq!(days(&recurring("1st").upcoming(&now, 1)), ["2026-12-01"]);
        assert_eq!(
            days(&recurring("31st").upcoming(&now, 2)),
            ["2026-12-31", "2027-01-31"],
            "no 31st in November"
        );
        assert_eq!(days(&recurring("2ND 09:00").upcoming(&now, 1)), ["2026-12-02T09:00"]);
        for wrong in ["32nd", "0th"] {
            let why = Timing::parse(wrong, true).unwrap_err();
            assert!(why.contains("isn't a day of the month"), "{wrong}: {why}");
        }
        assert!(
            Timing::parse("20th", false).unwrap_err().contains("repeats"),
            "a to-do file's dates come once"
        );
    }

    /// ISO 8601's repeat: a first date and a period of whole days or more — each date counted from
    /// the first, so a month's end doesn't drift — and nothing before the first date.
    #[test]
    fn a_repeat_counts_its_periods_from_its_first_date() {
        let now = at("2026-11-10T09:00");
        let olympics = recurring("R/2028-07-14/P4Y");
        assert_eq!(olympics.around(&now).0, None, "nothing before its first date");
        assert_eq!(days(&olympics.upcoming(&now, 3)), ["2028-07-14", "2032-07-14", "2036-07-14"]);
        let (latest, next) = recurring("R/2026-11-09/P2W").around(&now);
        assert_eq!(
            (latest.unwrap().key(), next.unwrap().key()),
            ("2026-11-09".into(), "2026-11-23".into())
        );
        let month_ends = recurring("R/2026-01-31/P1M").upcoming(&at("2026-01-31T12:00"), 3);
        assert_eq!(days(&month_ends), ["2026-02-28", "2026-03-31", "2026-04-30"]);
        assert_eq!(
            days(&recurring("R/2026-11-09/P2W 18:00").upcoming(&now, 1)),
            ["2026-11-23T18:00"]
        );
        assert_eq!(
            days(&recurring("R/2026-11-09T18:00/P2W").upcoming(&now, 1)),
            ["2026-11-23T18:00"]
        );
        assert_eq!(
            days(&recurring("r/2000-01-01/P1D").upcoming(&now, 1)),
            ["2026-11-11"],
            "far from its first date"
        );
        assert!(recurring("R/1990-04-12/P1Y").is_once_a_year() && !olympics.is_once_a_year());
        assert_eq!(olympics.since(), Some(jiff::civil::date(2028, 7, 14)));
    }

    /// What isn't a repeat says what is — and a repeat is no to-do.
    #[test]
    fn what_isn_t_a_repeat_says_what_is() {
        let cases = [
            ("R5/2026-01-01/P1M", "count of repeats"),
            ("R/2026-13-01/P1M", "isn't a date"),
            ("R/2026-01-01/1M", "can't read the period"),
            ("R/2026-01-01/PT12H", "can't read the period"),
            ("R/2026-01-01/P0D", "can't read the period"),
            ("R/2026-01-01", "can't read the repeat"),
            ("R/2026-01-01T18:00/P1W 09:00", "has a time already"),
        ];
        for (written, said) in cases {
            let why = Timing::parse(written, true).unwrap_err();
            assert!(why.contains(said), "{written}: {why}");
        }
        assert!(Timing::parse("R/2026-01-01/P1M", false).unwrap_err().contains("repeats"));
    }

    /// A round recorded for one date handles it and every one before it.
    #[test]
    fn a_recorded_round_handles_its_date_and_earlier() {
        let rent = recurring("* * 1 * *");
        let (latest, next) = rent.around(&at("2026-11-06T09:00"));
        let (latest, next) = (latest.unwrap(), next.unwrap());
        assert!(latest.handled_by("2026-11-01") && latest.handled_by("2026-12-01"));
        assert!(!next.handled_by("2026-11-01") && !latest.handled_by("2026-10-01"));
        assert!(!latest.handled_by("garbage"));
    }

    /// Across a clock change, a day is still a day, starting at its own midnight.
    #[test]
    fn a_day_holds_across_a_clock_change() {
        let sunday = recurring("* * * * sun");
        let (latest, _) = sunday.around(&at("2026-10-25T12:00")); // clocks went back that morning
        let latest = latest.unwrap();
        assert_eq!(latest.start, at("2026-10-25T00:00"));
        assert_eq!(latest.end(), at("2026-10-26T00:00"));
    }
}
