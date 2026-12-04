//! What is due at a moment: each reminder's state, and the alerts the due ones make — listed one
//! by one, or counted per topic — in the order they're shown; and, for the schedule, every
//! reminder grouped by when it comes next.
//!
//! A reminder shows from its notice ahead of its date — never before its date before has ended,
//! so a round marked keeps it quiet for the rest of its day. On the date it is due today; after
//! it, a sticky reminder is overdue until it is marked, and any other lapses. A chore is pending until it
//! is done. Sticky reminders and chores are counted per topic; the rest are listed.

use std::cmp::Ordering;

use jiff::Zoned;

use crate::done::{Entry, Record};
use crate::settings::Settings;
use crate::timing::{Occurrence, Timing};
use crate::topic::{Reminder, Topic};

/// Whether the most urgent topics come first — the reminders' order, which way it runs.
const MOST_URGENT_FIRST: bool = true;

/// The schedule's groups by priority, the most urgent first — the order they're shown in, and the
/// order a reminder is tried against them: it goes in the first that holds it, so it shows once,
/// where it is most urgent (the developer's design, 2026-12-04). The spans are the developer's
/// (2026-11-12), written as lengths are — the titles' words too, "Within 3 days" — each reaching
/// farther than the one before it.
pub const GROUPS: [When; 10] = [
    When::Overdue,
    When::Today,
    When::Within("3 days"),
    When::Within("1 week"),
    When::Within("1 month"),
    When::Within("3 months"),
    When::Within("1 year"),
    When::Later,
    When::Anytime,
    When::Missed,
];

/// The most missed to-dos the schedule lists, and the marking form offers to step: the latest —
/// the developer's number (2026-12-04), enough to put a few weeks' record right. The older ones
/// are left out at the Missed group's end, and counted.
pub const MISSED_SHOWN: usize = 40;

/// What a reminder is, at a moment.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Nothing to say: not within its notice yet, lapsed, or handled.
    Quiet,
    /// Its date is coming, within its notice.
    Upcoming(Occurrence),
    /// Its date is now: the day itself, for a whole-day one.
    Today(Occurrence),
    /// Its date has passed, and it isn't marked: a sticky reminder.
    Overdue(Occurrence),
    /// A chore: pending until it is done.
    Pending,
}

/// What `reminder` is at `now`, under its topic's `settings` — `round` being what its record holds
/// for it, if it is a recurring reminder with a round marked.
pub fn state(
    reminder: &Reminder,
    settings: &Settings,
    round: Option<&Entry>,
    now: &Zoned,
) -> State {
    if matches!(reminder.timing, Timing::None) {
        return State::Pending;
    }
    let handled = |occurrence: &Occurrence| {
        round.and_then(|entry| entry.due.as_deref()).is_some_and(|key| occurrence.handled_by(key))
    };
    let (latest, next) = reminder.timing.around(now);
    if let Some(latest) = &latest
        && !handled(latest)
    {
        if *now < latest.end() {
            return State::Today(latest.clone());
        }
        if settings.sticky {
            return State::Overdue(latest.clone());
        }
    }
    if let Some(next) = next
        && !handled(&next)
        && within_notice(&next, latest.as_ref(), settings.notice, now)
    {
        return State::Upcoming(next);
    }
    State::Quiet
}

/// Whether `now` is within `notice` before `occurrence` — always, for a notice too long to count
/// back — and past the end of `previous`, the date before it: a notice never reaches back into
/// the date before, so a round marked keeps its reminder quiet for the rest of its day (the
/// developer's call: a `daily` one marked today stays quiet until tomorrow, whatever its notice).
fn within_notice(
    occurrence: &Occurrence,
    previous: Option<&Occurrence>,
    notice: jiff::Span,
    now: &Zoned,
) -> bool {
    if previous.is_some_and(|previous| *now < previous.end()) {
        return false;
    }
    match occurrence.start.checked_sub(notice) {
        Ok(from) => *now >= from,
        Err(_) => true,
    }
}

/// The round a recurring `reminder` is marked for at `now`: the one showing now — today's,
/// overdue, or coming — or else the first not handled yet, marked ahead of time.
pub fn round_to_mark(
    reminder: &Reminder,
    settings: &Settings,
    round: Option<&Entry>,
    now: &Zoned,
) -> Option<Occurrence> {
    match state(reminder, settings, round, now) {
        State::Today(occurrence) | State::Overdue(occurrence) | State::Upcoming(occurrence) => {
            Some(occurrence)
        }
        State::Pending => None,
        State::Quiet => {
            let mut from = now.clone();
            loop {
                let next = reminder.timing.around(&from).1?;
                let handled = round
                    .and_then(|entry| entry.due.as_deref())
                    .is_some_and(|key| next.handled_by(key));
                if !handled {
                    return Some(next);
                }
                from = next.start;
            }
        }
    }
}

/// A reminder with something to say.
#[derive(Debug)]
pub struct Alert<'a> {
    pub topic: &'a Topic,
    pub reminder: &'a Reminder,
    pub state: State,
    /// In a yearly cycle ([`Topic::is_yearly_cycle`]), for a reminder written with its year: the
    /// years its date reaches — counted up to the date alerted of, so that a 30th anniversary says
    /// so ahead of the day.
    pub years: Option<i16>,
}

/// A topic's counted reminders: its sticky reminders with something to say, and its chores.
#[derive(Debug)]
pub struct Count<'a> {
    pub topic: &'a Topic,
    pub alerts: Vec<Alert<'a>>,
}

impl Count<'_> {
    /// How many of them are past their date.
    pub fn overdue(&self) -> usize {
        self.alerts.iter().filter(|alert| matches!(alert.state, State::Overdue(_))).count()
    }
}

/// Everything due at a moment, in the order it is shown.
#[derive(Debug, Default)]
pub struct Due<'a> {
    /// The reminders shown one by one.
    pub listed: Vec<Alert<'a>>,
    /// The reminders shown as a count, per topic.
    pub counted: Vec<Count<'a>>,
}

impl Due<'_> {
    /// Whether there's nothing to say.
    pub fn is_empty(&self) -> bool {
        self.listed.is_empty() && self.counted.is_empty()
    }
}

/// What is due in `shelf` — each topic with its record — at `now`.
pub fn due<'a>(shelf: &'a [(Topic, Record)], now: &Zoned) -> Due<'a> {
    let mut order: Vec<&(Topic, Record)> = shelf.iter().collect();
    order.sort_by(|(a, _), (b, _)| by_urgency(a, b));
    let mut due = Due::default();
    for (topic, record) in order {
        let yearly = topic.is_yearly_cycle(now.date());
        let mut counted = Vec::new();
        for reminder in &topic.reminders {
            let state = state(reminder, &topic.settings, record.round(&reminder.what), now);
            let years = if yearly { years_at(reminder, &state) } else { None };
            let alert = Alert { topic, reminder, state, years };
            match alert.state {
                State::Quiet => {}
                State::Pending | State::Overdue(_) => counted.push(alert),
                _ if topic.settings.sticky => counted.push(alert),
                _ => due.listed.push(alert),
            }
        }
        if !counted.is_empty() {
            due.counted.push(Count { topic, alerts: counted });
        }
    }
    due
}

/// The years `reminder`'s date reaches at the date `state` alerts of (see [`years_on`]).
fn years_at(reminder: &Reminder, state: &State) -> Option<i16> {
    let (State::Upcoming(at) | State::Today(at)) = state else { return None };
    years_on(reminder, at)
}

/// The years `reminder`'s date `at` reaches, from the date its year was written with — none below
/// one, and none for a reminder written without its year.
fn years_on(reminder: &Reminder, at: &Occurrence) -> Option<i16> {
    let since = reminder.timing.since()?;
    let years = at.start.date().year() - since.year();
    (years >= 1).then_some(years)
}

/// The to-dos missed — their dates gone by unmarked, never to come again — as the schedule's
/// Missed group lists them: the latest [`MISSED_SHOWN`], the latest first; and how many older
/// ones it leaves out.
pub fn missed<'a>(shelf: &'a [(Topic, Record)], now: &Zoned) -> (Vec<Coming<'a>>, usize) {
    grouped(shelf, now)
        .into_iter()
        .find(|group| group.when == When::Missed)
        .map_or((Vec::new(), 0), |group| (group.reminders, group.left_out))
}

/// When a reminder comes, as the schedule groups it: one of [`GROUPS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// Past its date, not marked: a sticky reminder.
    Overdue,
    /// Due today.
    Today,
    /// Coming within this length past today.
    Within(&'static str),
    /// Coming some day.
    Later,
    /// A chore: whenever it's done.
    Anytime,
    /// Not to come again: a to-do whose date went by unmarked — the developer's word (2026-12-04).
    Missed,
}

impl When {
    /// Whether this group holds a reminder in `state` at `now`, whose next date not handled yet is
    /// `next` — taken alone: a group before it in [`GROUPS`] may hold it too, and take it first.
    fn holds(self, state: &State, next: Option<&Occurrence>, now: &Zoned) -> bool {
        let today = now.date();
        match self {
            When::Overdue => matches!(state, State::Overdue(_)),
            When::Today => next.is_some_and(|at| at.start.date() <= today),
            When::Within(span) => {
                let span: jiff::Span = span.parse().expect("GROUPS' spans are written as lengths");
                let end = today.checked_add(span);
                next.is_some_and(|at| end.is_ok_and(|end| at.start.date() <= end))
            }
            When::Later => next.is_some(),
            When::Anytime => matches!(state, State::Pending),
            When::Missed => next.is_none(),
        }
    }

    /// How many reminders this group lists at most: the missed, [`MISSED_SHOWN`] — the latest, as
    /// they run; every other group, all it holds.
    fn listed_at_most(self) -> Option<usize> {
        (self == When::Missed).then_some(MISSED_SHOWN)
    }
}

/// A reminder in the schedule.
#[derive(Debug)]
pub struct Coming<'a> {
    pub topic: &'a Topic,
    pub reminder: &'a Reminder,
    /// What it is now: the colour it is told in, as its alert's.
    pub state: State,
    /// Its group.
    pub when: When,
    /// The date it is grouped by: the one it is overdue since, the next not handled yet — today's
    /// included — or, missed, the one it had; none for a chore.
    pub at: Option<Occurrence>,
    /// In a yearly cycle, the years its next date reaches (see [`Alert::years`]).
    pub years: Option<i16>,
}

/// One of the schedule's groups, and its reminders, in order.
#[derive(Debug)]
pub struct Group<'a> {
    pub when: When,
    pub reminders: Vec<Coming<'a>>,
    /// How many more it holds than it lists, left out at its end: the oldest missed, past
    /// [`MISSED_SHOWN`]; none in any other group.
    pub left_out: usize,
}

/// Every reminder of `shelf` — each topic with its record — at `now`, grouped by when it comes
/// next ([`When`]): each in one group, the groups in their order, the empty ones left out. Within
/// a group, as [`in_order`] says — the missed past [`MISSED_SHOWN`] left out, and counted.
pub fn grouped<'a>(shelf: &'a [(Topic, Record)], now: &Zoned) -> Vec<Group<'a>> {
    let mut coming = Vec::new();
    for (topic, record) in shelf {
        let yearly = topic.is_yearly_cycle(now.date());
        for reminder in &topic.reminders {
            let round = record.round(&reminder.what);
            let state = state(reminder, &topic.settings, round, now);
            let next = match state {
                State::Pending => None,
                _ => round_to_mark(reminder, &topic.settings, round, now),
            };
            // Every reminder has a group: Later holds any with a date to come, Missed the rest.
            let when = GROUPS
                .into_iter()
                .find(|when| when.holds(&state, next.as_ref(), now))
                .expect("Later or Missed holds every reminder");
            let at = if when == When::Missed { reminder.timing.around(now).0 } else { next };
            let years = at.as_ref().filter(|_| yearly).and_then(|at| years_on(reminder, at));
            coming.push(Coming { topic, reminder, state, when, at, years });
        }
    }
    let mut groups = Vec::new();
    for when in GROUPS {
        let (mut reminders, rest): (Vec<_>, Vec<_>) =
            coming.into_iter().partition(|coming| coming.when == when);
        coming = rest;
        reminders.sort_by(|a, b| in_order(when, a, b));
        let listed =
            when.listed_at_most().map_or(reminders.len(), |most| most.min(reminders.len()));
        let left_out = reminders.len() - listed;
        reminders.truncate(listed);
        if !reminders.is_empty() {
            groups.push(Group { when, reminders, left_out });
        }
    }
    groups
}

/// Two reminders' order in the group `when`. What is still to do goes by urgency, then by date
/// forward — the longest overdue, or the soonest, first. The missed go by date alone, backward —
/// the latest first, so that what a limit leaves out is the oldest (the developer's, 2026-12-04)
/// — then by urgency. Then by topic, then in their file's order.
fn in_order(when: When, a: &Coming, b: &Coming) -> Ordering {
    let date = |coming: &Coming| coming.at.as_ref().map(|at| at.start.timestamp());
    let urgency = || by_urgency_alone(a.topic, b.topic);
    let by_date_first = match when {
        When::Missed => date(b).cmp(&date(a)).then_with(urgency),
        _ => urgency().then_with(|| date(a).cmp(&date(b))),
    };
    by_date_first
        .then_with(|| a.topic.name.cmp(&b.topic.name))
        .then_with(|| a.reminder.line.cmp(&b.reminder.line))
}

/// The topics' order: by urgency, then by name.
fn by_urgency(a: &Topic, b: &Topic) -> Ordering {
    by_urgency_alone(a, b).then_with(|| a.name.cmp(&b.name))
}

/// Two topics' order by their urgency alone.
fn by_urgency_alone(a: &Topic, b: &Topic) -> Ordering {
    let urgency = a.settings.urgency.cmp(&b.settings.urgency);
    if MOST_URGENT_FIRST { urgency.reverse() } else { urgency }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::done::How;

    fn at(text: &str) -> Zoned {
        format!("{text}[Europe/London]").parse().unwrap()
    }

    fn topic(name: &str, text: &str) -> Topic {
        let topic = Topic::parse(Path::new(&format!("/r/{name}.toml")), text.to_owned());
        assert!(topic.problems.is_empty(), "{name}: {:?}", topic.problems);
        topic
    }

    fn round(reminder: &str, due: &str) -> Entry {
        Entry {
            reminder: reminder.to_owned(),
            marked: String::new(),
            how: How::Done,
            due: Some(due.to_owned()),
            row: None,
        }
    }

    fn state_at(topic: &Topic, round: Option<&Entry>, now: &str) -> State {
        state(&topic.reminders[0], &topic.settings, round, &at(now))
    }

    fn kind(state: &State) -> String {
        match state {
            State::Quiet => "quiet".into(),
            State::Upcoming(at) => format!("upcoming {}", at.key()),
            State::Today(at) => format!("today {}", at.key()),
            State::Overdue(at) => format!("overdue {}", at.key()),
            State::Pending => "pending".into(),
        }
    }

    /// A birthday reminds through its notice, is due on its day, and lapses after it.
    #[test]
    fn a_lapsing_reminder_shows_through_its_notice_and_its_day() {
        let birthday = topic(
            "birthday",
            "recurring = true\nnotice = \"1 week\"\npending = '''\n04-12  Dana\n'''\n",
        );
        let at = |now| kind(&state_at(&birthday, None, now));
        assert_eq!(at("2026-04-04T23:59"), "quiet");
        assert_eq!(at("2026-04-05T00:00"), "upcoming 2026-04-12", "a week ahead");
        assert_eq!(at("2026-04-12T23:00"), "today 2026-04-12");
        assert_eq!(at("2026-04-13T00:00"), "quiet", "lapsed");
    }

    /// A sticky reminder stays overdue after its date until its round is marked — however long ago,
    /// with nothing marked yet — and the next round reminds in its own notice.
    #[test]
    fn a_sticky_reminder_waits_to_be_marked() {
        let bills = topic(
            "bills",
            "recurring = true\nsticky = true\nnotice = \"5 days\"\npending = '''\n* * 1 * *  Rent\n03-01  Car tax\n'''\n",
        );
        let rent = |round: Option<&Entry>, now| {
            kind(&state(&bills.reminders[0], &bills.settings, round, &at(now)))
        };
        assert_eq!(rent(None, "2026-11-06T09:00"), "overdue 2026-11-01");
        assert_eq!(rent(Some(&round("Rent", "2026-11-01")), "2026-11-06T09:00"), "quiet");
        assert_eq!(
            rent(Some(&round("Rent", "2026-11-01")), "2026-11-26T00:00"),
            "upcoming 2026-12-01"
        );
        assert_eq!(
            rent(Some(&round("Rent", "2026-10-01")), "2026-11-06T09:00"),
            "overdue 2026-11-01",
            "last month's mark"
        );
        let car_tax =
            kind(&state(&bills.reminders[1], &bills.settings, None, &at("2026-11-06T09:00")));
        assert_eq!(
            car_tax, "overdue 2026-03-01",
            "written in November, pending since March until marked once"
        );
    }

    /// A chore is pending, whatever the date.
    #[test]
    fn a_chore_is_pending() {
        let chores = topic("housefix", "pending = '''\n-  Fix the door\n'''\n");
        assert_eq!(state_at(&chores, None, "2026-11-06T09:00"), State::Pending);
    }

    /// A notice never reaches back into the date before: a round marked keeps its reminder quiet
    /// for the rest of its day, however long the notice — and where the dates are further apart
    /// than the notice, nothing changes.
    #[test]
    fn a_marked_round_keeps_quiet_for_the_rest_of_its_day() {
        let routine = topic(
            "routine",
            "recurring = true\nnotice = \"1 week\"\npending = '''\ndaily  Water the plants\nmon  Trash\nlast  Pay the card\n'''\n",
        );
        let state_of = |index: usize, round: Option<&Entry>, now: &str| {
            kind(&state(&routine.reminders[index], &routine.settings, round, &at(now)))
        };
        let watered = round("Water the plants", "2026-11-09"); // a Monday
        assert_eq!(state_of(0, None, "2026-11-09T09:00"), "today 2026-11-09");
        assert_eq!(
            state_of(0, Some(&watered), "2026-11-09T09:00"),
            "quiet",
            "marked: quiet till the day is over"
        );
        assert_eq!(state_of(0, Some(&watered), "2026-11-10T00:00"), "today 2026-11-10");
        let trash = round("Trash", "2026-11-09");
        assert_eq!(
            state_of(1, Some(&trash), "2026-11-09T20:00"),
            "quiet",
            "Monday's round marked, on Monday"
        );
        assert_eq!(
            state_of(1, Some(&trash), "2026-11-10T00:00"),
            "upcoming 2026-11-16",
            "from Tuesday on"
        );
        assert_eq!(
            state_of(2, None, "2026-11-23T09:00"),
            "upcoming 2026-11-30",
            "a month apart: as before"
        );
    }

    /// A reminder timed later today is coming; once its moment is come, it lapses, or — sticky —
    /// is overdue.
    #[test]
    fn a_timed_reminder_turns_at_its_moment() {
        let dentist = topic("appointments", "pending = '''\n2026-11-20 10:30  Dentist\n'''\n");
        assert_eq!(
            kind(&state_at(&dentist, None, "2026-11-20T09:00")),
            "upcoming 2026-11-20T10:30"
        );
        assert_eq!(kind(&state_at(&dentist, None, "2026-11-20T10:30")), "quiet");
        let sticky =
            topic("forms", "sticky = true\npending = '''\n2026-11-20 10:30  Send the form\n'''\n");
        assert_eq!(kind(&state_at(&sticky, None, "2026-11-20T11:00")), "overdue 2026-11-20T10:30");
    }

    /// A round marked ahead of time is the next one not handled: marking twice reaches further.
    #[test]
    fn a_round_marked_early_is_the_next_one() {
        let bills = topic(
            "bills",
            "recurring = true\nsticky = true\npending = '''\n* * 1 * *  Rent\n'''\n",
        );
        let (reminder, settings) = (&bills.reminders[0], &bills.settings);
        let now = at("2026-11-10T09:00");
        let current = round("Rent", "2026-11-01");
        assert_eq!(
            round_to_mark(reminder, settings, None, &now).unwrap().key(),
            "2026-11-01",
            "the overdue one first"
        );
        assert_eq!(
            round_to_mark(reminder, settings, Some(&current), &now).unwrap().key(),
            "2026-12-01"
        );
        let ahead = round("Rent", "2026-12-01");
        assert_eq!(
            round_to_mark(reminder, settings, Some(&ahead), &now).unwrap().key(),
            "2027-01-01"
        );
    }

    /// A yearly cycle's alerts count the years their dates reach, up to the date alerted of — a
    /// birthday ahead says the age it brings — and a reminder written without its year counts none.
    /// A file that isn't a yearly cycle counts no years at all.
    #[test]
    fn a_yearly_cycle_counts_the_years_up_to_its_date() {
        let shelf = |text: &str| {
            let topic = topic("birthday", text);
            let record = Record::of(&topic.path);
            [(topic, record)]
        };
        let rows = "pending = '''\n1990-11-15  Dana\n1955-11-10  Grandpa\n11-15  Noa\n2025-11-12  Baby\n'''\n";
        let now = at("2026-11-10T09:00");
        let years = |shelf: &[(Topic, Record)]| -> Vec<(String, Option<i16>)> {
            due(shelf, &now)
                .listed
                .iter()
                .map(|alert| (alert.reminder.what.clone(), alert.years))
                .collect()
        };
        let birthdays = shelf(&format!("recurring = true\nnotice = \"1 week\"\n{rows}"));
        assert_eq!(
            years(&birthdays),
            [
                ("Dana".into(), Some(36)),
                ("Grandpa".into(), Some(71)),
                ("Noa".into(), None),
                ("Baby".into(), Some(1))
            ]
        );
        let ahead = "recurring = true\nnotice = \"1 week\"\npending = '''\n1990-11-15  Dana\n2027-06-01  Wedding\n'''\n";
        let ahead = shelf(ahead);
        assert!(
            years(&ahead).iter().all(|(_, years)| years.is_none()),
            "a date written ahead: not a yearly cycle"
        );
    }

    /// `shelf`'s topics as `(name, text)`, each with its record — `rounds` marked in it, as
    /// `(topic, reminder, round)`.
    fn shelf_of(files: &[(&str, &str)], rounds: &[(&str, &str, &str)]) -> Vec<(Topic, Record)> {
        files
            .iter()
            .map(|(name, text)| {
                let topic = topic(name, text);
                let mut record = Record::of(&topic.path);
                for (_, reminder, due) in rounds.iter().filter(|(of, ..)| of == name) {
                    record.entries.push(round(reminder, due));
                }
                (topic, record)
            })
            .collect()
    }

    /// The schedule's groups at `now`, each reminder as `topic:reminder`.
    fn grouped_at(shelf: &[(Topic, Record)], now: &str) -> Vec<(When, Vec<String>)> {
        grouped(shelf, &at(now))
            .iter()
            .map(|group| {
                let names = group
                    .reminders
                    .iter()
                    .map(|coming| format!("{}:{}", coming.topic.name, coming.reminder.what))
                    .collect();
                (group.when, names)
            })
            .collect()
    }

    /// Every reminder is in one group, by when it comes next: overdue; today; within 3 days, 1
    /// week, 1 month, 3 months, 1 year — each span's last day its own, the day after the next
    /// span's; later; the chores anytime; a to-do whose date has passed. Empty groups are left
    /// out. Within a group, by urgency first — a later date of a more urgent topic leads — then
    /// date, then topic.
    #[test]
    fn the_schedule_groups_each_reminder_once_by_when_it_comes_next() {
        // Thursday 2026-11-12.
        let shelf = shelf_of(
            &[
                (
                    "bills",
                    "recurring = true\nsticky = true\nurgency = 4\npending = '''\n1st  Rent\n20th  Internet\n'''\n",
                ),
                ("birthday", "recurring = true\npending = '''\n1990-11-14  Dana\n'''\n"),
                ("chores", "pending = '''\n2026-11-16  Mop\n'''\n"),
                ("deadlines", "urgency = 5\npending = '''\n2026-11-19  Report\n'''\n"),
                (
                    "events",
                    "pending = '''\n2026-12-12  Party\n2026-12-13  Concert\n2027-11-12  Expo\n2027-11-13  Fair\n2026-11-10  Fete\n'''\n",
                ),
                ("housefix", "urgency = 1\npending = '''\n-  Fix the door\n'''\n"),
                (
                    "routine",
                    "recurring = true\npending = '''\ndaily  Water\n15th  Trash\n16th  Gym\n19th  Yoga\n'''\n",
                ),
            ],
            &[("bills", "Internet", "2026-10-20")],
        );
        let names = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(
            grouped_at(&shelf, "2026-11-12T09:00"),
            [
                (When::Overdue, names(&["bills:Rent"])),
                (When::Today, names(&["routine:Water"])),
                (When::Within("3 days"), names(&["birthday:Dana", "routine:Trash"])),
                (
                    When::Within("1 week"),
                    names(&["deadlines:Report", "chores:Mop", "routine:Gym", "routine:Yoga"])
                ),
                (When::Within("1 month"), names(&["bills:Internet", "events:Party"])),
                (When::Within("3 months"), names(&["events:Concert"])),
                (When::Within("1 year"), names(&["events:Expo"])),
                (When::Later, names(&["events:Fair"])),
                (When::Anytime, names(&["housefix:Fix the door"])),
                (When::Missed, names(&["events:Fete"])),
            ]
        );
    }

    /// A reminder goes by the date it comes next not handled yet: a round marked moves it on to
    /// its next — and a yearly cycle counts the years that date reaches.
    #[test]
    fn a_handled_round_goes_by_its_next_date() {
        let shelf = shelf_of(
            &[
                ("bills", "recurring = true\nsticky = true\npending = '''\n1st  Rent\n'''\n"),
                ("birthday", "recurring = true\npending = '''\n1990-11-12  Dana\n'''\n"),
                ("routine", "recurring = true\npending = '''\ndaily  Water\n'''\n"),
            ],
            &[("bills", "Rent", "2026-11-01"), ("routine", "Water", "2026-11-12")],
        );
        let groups = grouped(&shelf, &at("2026-11-12T09:00"));
        let found = |what: &str| {
            groups
                .iter()
                .flat_map(|group| &group.reminders)
                .find(|coming| coming.reminder.what == what)
                .map(|coming| (coming.when, coming.at.as_ref().map(Occurrence::key), coming.years))
                .unwrap()
        };
        assert_eq!(found("Rent"), (When::Within("1 month"), Some("2026-12-01".into()), None));
        assert_eq!(found("Water"), (When::Within("3 days"), Some("2026-11-13".into()), None));
        assert_eq!(found("Dana"), (When::Today, Some("2026-11-12".into()), Some(36)));
    }

    /// The missed run the other way: by date alone, the latest first — a more urgent topic's older
    /// one after — so that the oldest are what a limit leaves out; a date shared goes by urgency.
    /// The marking form's missed are the schedule's, in its order.
    #[test]
    fn the_missed_run_latest_first() {
        let shelf = shelf_of(
            &[
                (
                    "deadlines",
                    "urgency = 5\npending = '''\n2026-11-02  Report\n2026-11-09  Taxes\n'''\n",
                ),
                ("events", "pending = '''\n2026-11-10  Fete\n2026-11-02  Fair\n'''\n"),
                ("errands", "urgency = 1\npending = '''\n2026-11-11  Library\n'''\n"),
            ],
            &[],
        );
        let latest_first: Vec<String> = [
            "errands:Library",
            "events:Fete",
            "deadlines:Taxes",
            "deadlines:Report",
            "events:Fair",
        ]
        .map(String::from)
        .into();
        let groups = grouped_at(&shelf, "2026-11-12T09:00");
        assert_eq!(groups, [(When::Missed, latest_first.clone())]);
        let missed: Vec<String> = missed(&shelf, &at("2026-11-12T09:00"))
            .0
            .iter()
            .map(|coming| format!("{}:{}", coming.topic.name, coming.reminder.what))
            .collect();
        assert_eq!(missed, latest_first);
    }

    /// The Missed group lists the latest [`MISSED_SHOWN`] alone: the older ones are left out, at
    /// its end, and counted — and the marking form's missed are what it lists.
    #[test]
    fn the_missed_past_the_limit_are_left_out_and_counted() {
        let first = jiff::civil::date(2026, 1, 1);
        let rows: String = (1..=MISSED_SHOWN + 2)
            .map(|day| {
                let date = first.checked_add(jiff::Span::new().days(day as i64)).unwrap();
                format!("{date}  To-do {day}\n")
            })
            .collect();
        let shelf = shelf_of(&[("errands", &format!("pending = '''\n{rows}'''\n"))], &[]);
        let now = at("2026-11-12T09:00");
        let groups = grouped(&shelf, &now);
        let [Group { when: When::Missed, reminders, left_out }] = &groups[..] else {
            panic!("{groups:?}")
        };
        assert_eq!((reminders.len(), *left_out), (MISSED_SHOWN, 2));
        let what = |coming: &Coming| coming.reminder.what.clone();
        assert_eq!(what(&reminders[0]), format!("To-do {}", MISSED_SHOWN + 2), "the latest");
        assert_eq!(what(&reminders[MISSED_SHOWN - 1]), "To-do 3", "To-dos 1 and 2 left out");
        let (missed, older) = missed(&shelf, &now);
        assert_eq!(
            missed.iter().map(what).collect::<Vec<_>>(),
            reminders.iter().map(what).collect::<Vec<_>>()
        );
        assert_eq!(older, 2);
    }

    /// Each span is a length, each reaching farther than the one before it — or the one after
    /// could never hold a reminder, the one before taking all it could.
    #[test]
    fn the_spans_reach_ever_farther() {
        let today = jiff::civil::date(2026, 1, 31);
        let ends: Vec<jiff::civil::Date> = GROUPS
            .iter()
            .filter_map(|when| match when {
                When::Within(span) => Some(today.checked_add(span.parse::<jiff::Span>().unwrap())),
                _ => None,
            })
            .map(Result::unwrap)
            .collect();
        assert_eq!(ends.len(), 5);
        assert!(ends.windows(2).all(|pair| pair[0] < pair[1]), "{ends:?}");
    }

    /// The groups hold their reminders alone, as well as in order: Today holds what Overdue takes
    /// first (a date before today), a wider span what a narrower one takes, Later any date to come
    /// — which is why the order is the priority.
    #[test]
    fn a_group_holds_more_than_the_groups_after_it_leave_it() {
        let now = at("2026-11-12T09:00");
        let on = |date: &str| Occurrence { start: at(&format!("{date}T00:00")), all_day: true };
        let overdue = State::Overdue(on("2026-11-01"));
        assert!(When::Overdue.holds(&overdue, Some(&on("2026-11-01")), &now));
        assert!(
            When::Today.holds(&overdue, Some(&on("2026-11-01")), &now),
            "Overdue takes it first"
        );
        let soon = on("2026-11-14");
        assert!(!When::Today.holds(&State::Quiet, Some(&soon), &now));
        assert!(When::Within("3 days").holds(&State::Quiet, Some(&soon), &now));
        assert!(When::Within("1 year").holds(&State::Quiet, Some(&soon), &now), "a wider span too");
        assert!(When::Later.holds(&State::Quiet, Some(&soon), &now));
        assert!(When::Missed.holds(&State::Quiet, None, &now));
        assert!(When::Missed.holds(&State::Pending, None, &now), "Anytime takes a chore first");
    }

    /// Sticky reminders and chores are counted per topic; the rest are listed — all by urgency,
    /// most urgent first, then by topic, then in their file's order.
    #[test]
    fn reminders_are_listed_or_counted_in_urgency_s_order() {
        let shelf: Vec<(Topic, Record)> = [
            topic("birthday", "recurring = true\nnotice = \"1 week\"\npending = '''\n11-12  Dana\n11-08  Grandpa\n'''\n"),
            topic("appointments", "urgency = 4\npending = '''\n2026-11-06 18:00  Dentist\n'''\n"),
            topic("bills", "recurring = true\nsticky = true\nurgency = 4\nnotice = \"5 days\"\npending = '''\n* * 1 * *  Rent\n* * 9 * *  Water\n* * 20 * *  Gym\n'''\n"),
            topic("housefix", "urgency = 1\npending = '''\n-  Fix the door\n-  Paint\n'''\n"),
        ]
        .into_iter()
        .map(|topic| {
            let mut record = Record::of(&topic.path);
            if topic.name == "bills" {
                // Written long since: last month's rounds are marked, as they would be by now.
                record.entries.push(round("Water", "2026-10-09"));
                record.entries.push(round("Gym", "2026-10-20"));
            }
            (topic, record)
        })
        .collect();
        let due = due(&shelf, &at("2026-11-06T09:00"));
        let listed: Vec<(&str, &str)> = due
            .listed
            .iter()
            .map(|alert| (alert.topic.name.as_str(), alert.reminder.what.as_str()))
            .collect();
        assert_eq!(
            listed,
            [("appointments", "Dentist"), ("birthday", "Dana"), ("birthday", "Grandpa")]
        );
        let counted: Vec<(&str, usize, usize)> = due
            .counted
            .iter()
            .map(|count| (count.topic.name.as_str(), count.alerts.len(), count.overdue()))
            .collect();
        assert_eq!(
            counted,
            [("bills", 2, 1), ("housefix", 2, 0)],
            "Rent overdue, Water coming; the gym's round marked"
        );
    }
}
