//! Everything terminalert prints — the alerts, the schedule grouped by when reminders come, a
//! topic's schedule in words, the notes `annotate` writes — its wording and its look, in one place.
//! A first look, to be designed with use.

use std::fmt::Write as _;
use std::path::Path;

use jiff::Zoned;
use jiff::civil::{Date, Time};

use crate::done::{Entry, How, Record};
use crate::due::{self, Alert, Coming, Count, Due, Group, State, When};
use crate::settings::{self, Key, Settings, Urgency};
use crate::timing::{Occurrence, Repeat, Timing};
use crate::topic::{Noted, Topic};
use crate::words;

/// Whether the output is coloured — when it goes to a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    Plain,
    Ansi,
}

/// The colours a reminder's state is told in — one palette for the alerts, the schedule and the
/// marking form (the developer's, 2026-12-03): overdue black on red, due today red, coming within
/// its notice orange — yellow when its topic's urgency is below 3 (whenever, can-wait); and a
/// quiet reminder's dates green, its name left plain. Orange is 256-colour's 208: the 16 colours
/// have none.
const OVERDUE: &str = "\x1b[30;41m";
const TODAY: &str = "\x1b[1;31m";
const UPCOMING: &str = "\x1b[38;5;208m";
const UPCOMING_LOW: &str = "\x1b[93m";
const QUIET: &str = "\x1b[32m";
const RESET: &str = "\x1b[0m";

/// A mark's status colours: a reminder finished bright — done green, skipped yellow — and a
/// recurring reminder's round in the darker shades, as the terminal's own palette has them.
const DONE: &str = "\x1b[92m";
const SKIPPED: &str = "\x1b[93m";
const HANDLED: &str = "\x1b[32m";
const POSTPONED: &str = "\x1b[33m";

/// The schedule's: a file's name or a group's title, what is said beside a file's name (its
/// settings, the next dates), and a problem in it — plain red, apart from an overdue reminder's
/// bold red.
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const PROBLEM: &str = "\x1b[31m";

impl Colors {
    fn paint(self, color: &str, text: &str) -> String {
        match self {
            Colors::Plain => text.to_owned(),
            Colors::Ansi => format!("{color}{text}{RESET}"),
        }
    }

    fn state(self, state: &State, urgency: Urgency, text: &str) -> String {
        match state_colour(state, urgency) {
            Some(colour) => self.paint(colour, text),
            None => text.to_owned(),
        }
    }

    /// `text` with its dates — its [`date_word`]s — in `state`'s colour, a quiet reminder's in
    /// green; the rest as written.
    fn dates(self, state: &State, urgency: Urgency, text: &str) -> String {
        let color = match (state_colour(state, urgency), state) {
            (Some(colour), _) => colour,
            (None, State::Quiet) => QUIET,
            (None, _) => return text.to_owned(),
        };
        let mut out = String::new();
        let mut word = String::new();
        let flush = |word: &mut String, out: &mut String| {
            let taken = std::mem::take(word);
            *out += &if date_word(&taken) { self.paint(color, &taken) } else { taken };
        };
        for ch in text.chars() {
            if ch.is_alphanumeric() || "-:/_".contains(ch) {
                word.push(ch);
            } else {
                flush(&mut word, &mut out);
                out.push(ch);
            }
        }
        flush(&mut word, &mut out);
        out
    }
}

/// The colour a reminder in `state` is told in, its topic's `urgency` choosing the shade of coming
/// within its notice; none for a quiet reminder or a chore.
fn state_colour(state: &State, urgency: Urgency) -> Option<&'static str> {
    match state {
        State::Overdue(_) => Some(OVERDUE),
        State::Today(_) => Some(TODAY),
        State::Upcoming(_) if urgency.level() < 3 => Some(UPCOMING_LOW),
        State::Upcoming(_) => Some(UPCOMING),
        State::Quiet | State::Pending => None,
    }
}

/// Whether `word` is a date, or part of one, as terminalert writes them: anything starting with a
/// digit — "15th", "2026-11-20", "18:00", the 4 of "in 4 days" — a weekday's or a month's name,
/// in full or three letters, alone or `/`-joined ("Mon/Thu"), a quarter ("Q2"), or the six odd or
/// even months.
fn date_word(word: &str) -> bool {
    let named = |part: &str| {
        let full_or_short = |name: &str| part == name || part == &name[..3];
        words::WEEKDAYS.iter().any(|(_, name)| full_or_short(name))
            || words::MONTHS.iter().any(|name| full_or_short(name))
    };
    word.starts_with(|ch: char| ch.is_ascii_digit())
        || matches!(word, "Q1" | "Q2" | "Q3" | "Q4" | "uneven-months" | "even-months")
        || (!word.is_empty() && word.split('/').all(named))
}

/// The alerts: one listed reminder as a sentence, several as a table with headers — then the
/// counted reminders, as one sentence of counts. Nothing at all when nothing is due.
pub fn alerts(due: &Due, now: &Zoned, colors: Colors) -> String {
    let mut out = String::new();
    match due.listed.as_slice() {
        [] => {}
        [one] => {
            let urgency = one.topic.settings.urgency;
            let when = colors.state(&one.state, urgency, &sentence_when(&one.state, now));
            let note =
                one.reminder.note.as_ref().map(|note| format!(" — {note}")).unwrap_or_default();
            writeln!(out, "{when}: {}:{}{note}", one.topic.name, what(one)).unwrap();
        }
        many => {
            let has_notes = many.iter().any(|alert| alert.reminder.note.is_some());
            let mut rows = vec![Row::header(has_notes)];
            rows.extend(many.iter().map(|alert| Row::of(alert, now, has_notes)));
            out += &table(&rows, colors);
            if !due.counted.is_empty() {
                out.push('\n');
            }
        }
    }
    if !due.counted.is_empty() {
        writeln!(out, "You have {}.", counts(&due.counted, colors)).unwrap();
    }
    out
}

/// "1 pending reminder for bills"; "2 pending reminders for bills (1 overdue), 5 for housefix and
/// 3 for organizing" — the noun said once, agreeing with the first count.
fn counts(counted: &[Count], colors: Colors) -> String {
    let parts: Vec<String> = counted
        .iter()
        .enumerate()
        .map(|(at, count)| {
            let how_many = count.alerts.len();
            let noun = match (at, how_many) {
                (0, 1) => " pending reminder",
                (0, _) => " pending reminders",
                _ => "",
            };
            let overdue = count.overdue();
            let overdue = if overdue > 0 {
                format!(" ({})", colors.paint(OVERDUE, &format!("{overdue} overdue")))
            } else {
                String::new()
            };
            format!("{how_many}{noun} for {}{overdue}", count.topic.name)
        })
        .collect();
    list(&parts)
}

/// A reminders table's row: its cells, the state colouring the first — in its topic's urgency's
/// shade.
struct Row {
    cells: Vec<String>,
    state: State,
    urgency: Urgency,
}

impl Row {
    fn header(has_notes: bool) -> Row {
        // The topic before the reminder, as the one-line alert writes them: `birthday:Dana`.
        let mut cells = [words::COLUMN_WHEN, words::COLUMN_TOPIC, words::COLUMN_REMINDER]
            .map(String::from)
            .to_vec();
        if has_notes {
            cells.push(words::COLUMN_NOTE.to_owned());
        }
        Row { cells, state: State::Quiet, urgency: settings::defaults().urgency }
    }

    fn of(alert: &Alert, now: &Zoned, has_notes: bool) -> Row {
        let mut cells = vec![table_when(&alert.state, now), alert.topic.name.clone(), what(alert)];
        if has_notes {
            cells.push(alert.reminder.note.clone().unwrap_or_default());
        }
        Row { cells, state: alert.state.clone(), urgency: alert.topic.settings.urgency }
    }
}

/// `rows` as columns two spaces apart, each as wide as its widest cell; the first column coloured
/// by its row's state.
fn table(rows: &[Row], colors: Colors) -> String {
    let columns = rows.iter().map(|row| row.cells.len()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.cells.get(column))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = String::new();
    for row in rows {
        let cells: Vec<String> = row
            .cells
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(column, (cell, width))| {
                let padded = format!("{cell:<width$}");
                if column == 0 { colors.state(&row.state, row.urgency, &padded) } else { padded }
            })
            .collect();
        writeln!(out, "{}", cells.join("  ").trim_end()).unwrap();
    }
    out
}

/// What an alert reminds of: the reminder, and the years its date reaches (see [`with_years`]).
fn what(alert: &Alert) -> String {
    with_years(&alert.reminder.what, alert.years)
}

/// A reminder, and the years its date reaches, where they're counted — "Dana (36 years)".
fn with_years(what: &str, years: Option<i16>) -> String {
    match years {
        Some(1) => format!("{what} (1 year)"),
        Some(years) => format!("{what} ({years} years)"),
        None => what.to_owned(),
    }
}

/// A listed reminder's time, as a sentence opens with it: "Upcoming in 3 days", "Due today".
fn sentence_when(state: &State, now: &Zoned) -> String {
    match state {
        State::Today(_) => "Due today".to_owned(),
        State::Upcoming(at) => match days_until(at, now) {
            0 => format!("Due today{}", at_time(at)),
            1 => format!("Upcoming in 1 day{}", at_time(at)),
            days => format!("Upcoming in {days} days{}", at_time(at)),
        },
        State::Overdue(at) => format!("Overdue since {}", date_words(at.start.date())),
        State::Quiet | State::Pending => "Pending".to_owned(),
    }
}

/// A reminder's time, as a table's When column says it: "in 3 days", "today", "overdue since …".
fn table_when(state: &State, now: &Zoned) -> String {
    match state {
        State::Today(_) => "today".to_owned(),
        State::Upcoming(at) => match days_until(at, now) {
            0 => format!("today{}", at_time(at)),
            1 => format!("in 1 day{}", at_time(at)),
            days => format!("in {days} days{}", at_time(at)),
        },
        State::Overdue(at) => format!("overdue since {}", date_words(at.start.date())),
        State::Quiet | State::Pending => words::NO_TIMING.to_owned(),
    }
}

/// " at 18:00" for a moment; nothing for a whole day.
fn at_time(at: &Occurrence) -> String {
    if at.all_day { String::new() } else { clock(at.start.time()) }
}

/// Days from `now`'s date to the occurrence's.
fn days_until(at: &Occurrence, now: &Zoned) -> i32 {
    now.date().until(at.start.date()).map(|span| span.get_days()).unwrap_or(0)
}

/// The titles of [`due::GROUPS`]: "Overdue", "Today", "Within 3 days" — each span its own —
/// "Later", "Anytime", "Missed".
fn title(when: When) -> String {
    match when {
        When::Overdue => "Overdue".to_owned(),
        When::Today => "Today".to_owned(),
        When::Within(span) => format!("Within {span}"),
        When::Later => "Later".to_owned(),
        When::Anytime => "Anytime".to_owned(),
        When::Missed => "Missed".to_owned(),
    }
}

/// How far ahead a date is told with no date beside it — a week (the layout the developer saw,
/// 2026-11-12): "in 4 days". Past it, "in 147 days" is hard to picture, so the date comes too.
const DAYS_TOLD_ALONE: i32 = 7;

/// How many whole months ahead a date is told in months rather than days: "in 49 days" still
/// reads, "in 130 days" doesn't — "in 4 months" does.
const MONTHS_TOLD_AS_MONTHS: i32 = 3;

/// The schedule: its reminders grouped by when they come next (see [`due::grouped`]), a bold title
/// over each group — each reminder when it comes, its topic, its name and its note, in columns
/// lined up through the groups; no topic column when every reminder is one topic's, as it would
/// say the same on every row (the developer's call, 2026-12-04); a group with reminders left out
/// ends with how many — "… and 12 older" (the developer's, 2026-12-04). Coloured as a topic's
/// schedule is: a reminder's name in its alert's colour, and its dates too — green when it is
/// quiet, dim when it was missed.
pub fn grouped_schedule(groups: &[Group], now: &Zoned, colors: Colors) -> String {
    if groups.is_empty() {
        return "No reminders yet.\n".to_owned();
    }
    let comings = || groups.iter().flat_map(|group| &group.reminders);
    let first = comings().next().map(|coming| &coming.topic.name);
    let one_topic = comings().all(|coming| Some(&coming.topic.name) == first);
    let cells = |coming: &Coming| {
        let note = coming.reminder.note.clone().unwrap_or_default();
        let what = with_years(&coming.reminder.what, coming.years);
        [coming_when(coming, now), coming.topic.name.clone(), what, note]
    };
    let rows: Vec<Vec<[String; 4]>> =
        groups.iter().map(|group| group.reminders.iter().map(cells).collect()).collect();
    let widths = [0, 1, 2].map(|column| {
        rows.iter().flatten().map(|row| row[column].chars().count()).max().unwrap_or(0)
    });
    let pad = |text: &str, column: usize| " ".repeat(widths[column] - text.chars().count());
    let mut out = String::new();
    for (group, rows) in groups.iter().zip(&rows) {
        writeln!(out, "{}", colors.paint(BOLD, &title(group.when))).unwrap();
        for (coming, [when, topic, what, note]) in group.reminders.iter().zip(rows) {
            let (state, urgency) = (&coming.state, coming.topic.settings.urgency);
            let when_painted = match coming.when {
                When::Missed => colors.paint(DIM, when),
                _ => colors.dates(state, urgency, when),
            };
            let topic =
                if one_topic { String::new() } else { format!("{topic}{}  ", pad(topic, 1)) };
            let line = format!(
                "  {when_painted}{}  {topic}{}{}  {note}",
                pad(when, 0),
                colors.state(state, urgency, what),
                pad(what, 2),
            );
            writeln!(out, "{}", line.trim_end()).unwrap();
        }
        if group.left_out > 0 {
            let older = format!("… and {} older", group.left_out);
            writeln!(out, "  {}", colors.paint(DIM, &older)).unwrap();
        }
    }
    out
}

/// When a reminder in the schedule comes, as its group tells it: overdue "since Sun 2026-11-01";
/// "today", "in 4 days" — or farther, its date beside it, "in 8 days · Fri 2026-11-20", "in 4
/// months · Mon 2027-04-12" — and later, its date alone; missed, the date it had; a chore `-`.
fn coming_when(coming: &Coming, now: &Zoned) -> String {
    let Some(at) = &coming.at else { return words::NO_TIMING.to_owned() };
    let dated = date_words(at.start.date()) + &at_time(at);
    match coming.when {
        When::Overdue => format!("since {dated}"),
        When::Later | When::Missed | When::Anytime => dated,
        When::Today | When::Within(_) => {
            let days = days_until(at, now);
            let months = now
                .date()
                .until((jiff::Unit::Month, at.start.date()))
                .map_or(0, |span| span.get_months());
            match days {
                ..=0 => format!("today{}", at_time(at)),
                1 => format!("in 1 day{}", at_time(at)),
                _ if days <= DAYS_TOLD_ALONE => format!("in {days} days{}", at_time(at)),
                _ if months < MONTHS_TOLD_AS_MONTHS => format!("in {days} days · {dated}"),
                _ => format!("in {months} months · {dated}"),
            }
        }
    }
}

/// The marking form's missed to-dos, a label each, its columns lined up through them all: the date
/// it had, its topic and its name — "Fri 2026-11-20 at 10:30  appointments  Dentist".
pub fn missed_labels(missed: &[Coming], now: &Zoned) -> Vec<String> {
    let cells: Vec<[String; 3]> = missed
        .iter()
        .map(|coming| {
            [coming_when(coming, now), coming.topic.name.clone(), coming.reminder.what.clone()]
        })
        .collect();
    let widths = [0, 1]
        .map(|column| cells.iter().map(|cells| cells[column].chars().count()).max().unwrap_or(0));
    let pad = |text: &str, column: usize| " ".repeat(widths[column] - text.chars().count());
    cells
        .iter()
        .map(|[when, topic, what]| {
            format!("{when}{}  {topic}{}  {what}", pad(when, 0), pad(topic, 1))
        })
        .collect()
}

/// Every file's problems in full, under a title of their own — as the schedule of every topic
/// ends: "bills.toml, line 6: …", a record that can't be read among them. Nothing when there are
/// none.
pub fn problems_listed(shelf: &[(Topic, Record)], colors: Colors) -> String {
    let lines: Vec<String> = shelf
        .iter()
        .flat_map(|(topic, record)| {
            record.unreadable().map(|err| err.to_string()).into_iter().chain(problems(topic))
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let mut out = format!("{}\n", colors.paint(BOLD, "Problems"));
    for line in lines {
        writeln!(out, "  {}", colors.paint(PROBLEM, &line)).unwrap();
    }
    out
}

/// A topic's schedule: its settings, each reminder's timing in words with its next dates — none
/// for a date that comes once — and every problem in its file. Coloured, the file's name is bold
/// and its settings dim; a reminder's name has its alert's colour — overdue, due today, or coming
/// within its notice — and so have the dates in its timing, green when it is none of those; its
/// next dates are dim, and the file's problems red.
pub fn schedule(topic: &Topic, record: &Record, now: &Zoned, colors: Colors) -> String {
    let settings = &topic.settings;
    let mut out = String::new();
    let said = format!(
        "— {}, {}, notice {}, urgency {} ({})",
        if settings.recurring { "recurring" } else { "a to-do list" },
        if settings.sticky { "sticky" } else { "not sticky" },
        settings::notice_words(settings.notice),
        settings.urgency.level(),
        settings.urgency.word()
    );
    writeln!(out, "{} {}", colors.paint(BOLD, &topic.file_name()), colors.paint(DIM, &said))
        .unwrap();
    let width =
        topic.reminders.iter().map(|reminder| reminder.what.chars().count()).max().unwrap_or(0);
    for reminder in &topic.reminders {
        let state = due::state(reminder, settings, record.round(&reminder.what), now);
        // Padded by the name's own width: colour codes take no column.
        let pad = " ".repeat(width - reminder.what.chars().count());
        let name = colors.state(&state, settings.urgency, &reminder.what);
        let timing = colors.dates(&state, settings.urgency, &describe(&reminder.timing));
        writeln!(out, "  {name}{pad}  {timing}").unwrap();
        // A date that comes once says it already: its next date would be the same.
        let next: Vec<String> = match reminder.timing {
            Timing::Once { .. } => Vec::new(),
            _ => reminder
                .timing
                .upcoming(now, 3)
                .iter()
                .map(|at| date_words(at.start.date()) + &at_time(at))
                .collect(),
        };
        if !next.is_empty() {
            let next = colors.paint(DIM, &format!("next: {}", next.join(", ")));
            writeln!(out, "  {:<width$}  {next}", "").unwrap();
        }
    }
    if let Some(err) = record.unreadable() {
        writeln!(out, "  {}", colors.paint(PROBLEM, &err.to_string())).unwrap();
    }
    for problem in &topic.problems {
        writeln!(out, "  {}", colors.paint(PROBLEM, &problem.to_string())).unwrap();
    }
    out
}

/// What `show` says, asked, when nothing is due: how far ahead it looked — each topic's notice,
/// the defaults' where a file sets none, so a change to either changes the words: "Nothing due
/// within 1 week." Where the notices differ, each is named with its topics.
pub fn nothing_due(shelf: &[(Topic, Record)]) -> String {
    let mut notices: Vec<(String, Vec<&str>)> = Vec::new();
    let dated = |topic: &Topic| {
        topic.reminders.iter().any(|reminder| !matches!(reminder.timing, Timing::None))
    };
    for (topic, _) in shelf.iter().filter(|(topic, _)| dated(topic)) {
        let notice = settings::notice_words(topic.settings.notice);
        match notices.iter_mut().find(|(words, _)| *words == notice) {
            Some((_, topics)) => topics.push(&topic.name),
            None => notices.push((notice, vec![&topic.name])),
        }
    }
    match notices.as_slice() {
        [] => "Nothing due: no reminder has a date.".to_owned(),
        [(notice, _)] => format!("Nothing due within {notice}."),
        many => {
            let each: Vec<String> = many
                .iter()
                .map(|(notice, topics)| format!("{notice} ({})", topics.join(", ")))
                .collect();
            format!("Nothing due within {}.", list(&each))
        }
    }
}

/// A topic's problems, briefly — its first, and how many more: a line where the reminders are
/// printed, which the schedule tells in full.
pub fn problems_briefly(topic: &Topic, record: &Record) -> Option<String> {
    if let Some(err) = record.unreadable() {
        return Some(format!("reminders: {err}"));
    }
    let first = topic.problems.first()?;
    let more = match topic.problems.len() - 1 {
        0 => String::new(),
        1 => " — and 1 more problem".to_owned(),
        more => format!(" — and {more} more problems"),
    };
    Some(format!("reminders: {}, {first}{more}", topic.file_name()))
}

/// A topic's problems in full, a line each — "bills.toml, line 4: …" — as an edit is told them.
pub fn problems(topic: &Topic) -> Vec<String> {
    let file = topic.file_name();
    topic.problems.iter().map(|problem| format!("{file}, {problem}")).collect()
}

/// What `annotate` notes a reminder with: when its timing comes, in words, as the schedule says it
/// — "monthly, on the 1st" — and nothing for a chore, which has no timing to tell.
pub fn annotation(timing: &Timing) -> Option<String> {
    (!matches!(timing, Timing::None)).then(|| comes(timing))
}

/// What `annotate` comments a setting with: its value in words, as `template.toml` tells them —
/// "reminders repeat, each by its timing", "pressing" — "(default)" first when it is the default:
/// "(default) soon".
pub fn setting_annotation(key: Key, settings: &Settings) -> String {
    let words = match key {
        Key::Recurring if settings.recurring => "reminders repeat, each by its timing".to_owned(),
        Key::Recurring => "a to-do list: a reminder marked done is put away".to_owned(),
        Key::Notice if settings.notice.is_zero() => {
            "starts reminding on the date itself".to_owned()
        }
        Key::Notice => {
            format!("starts reminding {} ahead of a date", settings::notice_words(settings.notice))
        }
        Key::Sticky if settings.sticky => "keeps reminding after its date, until marked".to_owned(),
        Key::Sticky => "stops once its date has passed".to_owned(),
        Key::Urgency => settings.urgency.word().to_owned(),
    };
    if settings.is_default(key) { format!("(default) {words}") } else { words }
}

/// What annotating a topic's file says: "Annotated 4 settings and 6 reminders in bills.toml." —
/// and in brackets, the settings `added` at their defaults, the annotations refreshed and the
/// comments written over: "(2 settings added at their defaults, 1 annotation refreshed, 3 comments
/// replaced)".
pub fn annotated(file: &str, added: usize, settings: Noted, reminders: Noted) -> String {
    let counted =
        |count: usize, noun: &str| format!("{count} {noun}{}", if count == 1 { "" } else { "s" });
    let noted: Vec<String> = [(settings, "setting"), (reminders, "reminder")]
        .into_iter()
        .filter(|(noted, _)| noted.count() > 0)
        .map(|(noted, noun)| counted(noted.count(), noun))
        .collect();
    let at_defaults = if added == 1 { "at its default" } else { "at their defaults" };
    if noted.is_empty() {
        return format!("Added {} to {file}, {at_defaults}.", counted(added, "setting"));
    }
    let refreshed = settings.refreshed + reminders.refreshed;
    let replaced = settings.replaced + reminders.replaced;
    let asides: Vec<String> = [
        (added > 0).then(|| format!("{} added {at_defaults}", counted(added, "setting"))),
        (refreshed > 0).then(|| format!("{} refreshed", counted(refreshed, "annotation"))),
        (replaced > 0).then(|| format!("{} replaced", counted(replaced, "comment"))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let asides =
        if asides.is_empty() { String::new() } else { format!(" ({})", asides.join(", ")) };
    format!("Annotated {} in {file}{asides}.", list(&noted))
}

/// What making a new topic says: where its file is.
pub fn made(path: &Path) -> String {
    format!("Made {} from the template.", path.display())
}

/// What setting a topic's settings says: each as its file writes it now — "Set in bills.toml:
/// notice = "5 days", urgency = 4."
pub fn set(file: &str, settings: &[(Key, String)]) -> String {
    let settings: Vec<String> =
        settings.iter().map(|(key, value)| format!("{} = {value}", key.name())).collect();
    format!("Set in {file}: {}.", settings.join(", "))
}

/// A mark's status (the developer's words, 2026-12-03): a reminder finished — out of its file, a
/// to-do or a recurring one for good — "done" or "skipped"; a recurring reminder's round "handled"
/// or "postponed". The marking form still asks only done or skipped.
pub fn status(entry: &Entry) -> &'static str {
    status_and_colour(entry).0
}

/// A mark's [`status`], and the colour it is told in.
fn status_and_colour(entry: &Entry) -> (&'static str, &'static str) {
    match (entry.is_round(), entry.how) {
        (false, How::Done) => (words::DONE, DONE),
        (false, How::Skipped) => (words::SKIPPED, SKIPPED),
        (true, How::Done) => (words::HANDLED, HANDLED),
        (true, How::Skipped) => (words::POSTPONED, POSTPONED),
    }
}

/// What a mark did: "Marked bills:Rent handled — the round of Sun 2026-11-01."
pub fn marked(topic: &str, entry: &Entry) -> String {
    let round = match (&entry.row, &entry.due) {
        (None, Some(key)) => format!(" — the round of {}", key_words(key)),
        (Some(_), _) => " — taken out of its file, kept in its record".to_owned(),
        (None, None) => String::new(),
    };
    format!("Marked {topic}:{} {}{round}.", entry.reminder, status(entry))
}

/// What an undo did: "Undid bills:Rent, handled on Fri 2026-11-06 at 09:00."
pub fn undone(topic: &str, entry: &Entry) -> String {
    let back = if entry.row.is_some() { " — back in its file" } else { "" };
    format!(
        "Undid {topic}:{}, {} {}{back}.",
        entry.reminder,
        status(entry),
        marked_words(&entry.marked)
    )
}

/// The done view's columns after a mark's reminder: the date it was for — "(due Thu 2026-12-04)",
/// nothing for a chore — its [`status`], coloured, and when it was marked, "2026-12-03_05:57".
/// The first two padded to `widths`, by their words alone: colour takes no column.
pub fn mark_columns(entry: &Entry, widths: [usize; 2], colors: Colors) -> String {
    let [due, _, marked] = mark_cells(entry);
    let pad = |text: &str, width: usize| " ".repeat(width.saturating_sub(text.chars().count()));
    let (status_word, color) = status_and_colour(entry);
    // No due date anywhere — chores alone — and the column isn't there at all, gap included.
    let due =
        if widths[0] == 0 { String::new() } else { format!("{due}{}  ", pad(&due, widths[0])) };
    format!("{due}{}{}  {marked}", colors.paint(color, status_word), pad(status_word, widths[1]))
}

/// The widths [`mark_columns`] pads to, for `entries` to line up.
pub fn mark_widths<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> [usize; 2] {
    entries.into_iter().fold([0, 0], |[due, status_word], entry| {
        let [this_due, this_status, _] = mark_cells(entry);
        [due.max(this_due.chars().count()), status_word.max(this_status.chars().count())]
    })
}

/// A mark's cells, uncoloured: its due date, its status, and when it was marked.
fn mark_cells(entry: &Entry) -> [String; 3] {
    let due = entry.due.as_deref().map(|key| format!("(due {})", key_words(key)));
    let marked = entry
        .marked
        .parse::<Zoned>()
        .map_or_else(|_| entry.marked.clone(), |at| at.strftime("%Y-%m-%d_%H:%M").to_string());
    [due.unwrap_or_default(), status(entry).to_owned(), marked]
}

/// The done view, printed: each topic that has marks, its name bold with how many, then its marks,
/// latest first — the reminder, then [`mark_columns`] — every column lined up through the list.
pub fn done_list(shelf: &[(Topic, Record)], colors: Colors) -> String {
    let marked: Vec<(&Topic, Vec<&Entry>)> = shelf
        .iter()
        .map(|(topic, record)| (topic, record.entries.iter().rev().collect::<Vec<_>>()))
        .filter(|(_, entries)| !entries.is_empty())
        .collect();
    if marked.is_empty() {
        return "Nothing marked yet.\n".to_owned();
    }
    let all = || marked.iter().flat_map(|(_, entries)| entries.iter().copied());
    let widths = mark_widths(all());
    let name_width = all().map(|entry| entry.reminder.chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    for (topic, entries) in &marked {
        writeln!(out, "{}", colors.paint(BOLD, &format!("{} ({})", topic.name, entries.len())))
            .unwrap();
        for entry in entries {
            let columns = mark_columns(entry, widths, colors);
            writeln!(out, "  {:<name_width$}  {columns}", entry.reminder).unwrap();
        }
    }
    out
}

/// When a mark was made, in words: "on Fri 2026-11-06 at 09:00".
fn marked_words(marked: &str) -> String {
    match marked.parse::<Zoned>() {
        Ok(at) => format!("on {}{}", date_words(at.date()), clock(at.time())),
        Err(_) => marked.to_owned(),
    }
}

/// A recorded round's key in words: "Sun 2026-11-01", "Mon 2026-11-09 at 18:00".
pub(crate) fn key_words(key: &str) -> String {
    // A whole day's key is its date alone, which a date and time would also read — as midnight.
    if key.contains('T')
        && let Ok(at) = key.parse::<jiff::civil::DateTime>()
    {
        return format!("{}{}", date_words(at.date()), clock(at.time()));
    }
    key.parse::<Date>().map(date_words).unwrap_or_else(|_| key.to_owned())
}

/// A timing in words: when it comes, as [`comes`] says it — and a chore said in full.
pub fn describe(timing: &Timing) -> String {
    match timing {
        Timing::None => "no timing: a chore, pending until done".to_owned(),
        Timing::Once { .. } | Timing::Repeating(_) | Timing::Interval(_) => comes(timing),
    }
}

/// When a timing comes, how often first: "weekly, on Monday", "monthly, on the 15th", "yearly,
/// on March 1st", "every 2 weeks, from Mon 2026-11-09" — a date with no rhythm "on Fri 2026-11-20",
/// as it comes once; a chore, with none, "pending" — its state.
fn comes(timing: &Timing) -> String {
    match timing {
        Timing::None => words::PENDING.to_owned(),
        Timing::Once { date, time } => {
            format!("on {}{}", date_words(*date), time.map(clock).unwrap_or_default())
        }
        Timing::Repeating(repeat) => repeating(repeat),
        Timing::Interval(interval) => {
            let time = interval.time().map(|time| format!(",{}", clock(time))).unwrap_or_default();
            let period = period_words(interval.period());
            format!("{period}, from {}{time}", date_words(interval.start()))
        }
    }
}

/// A reminder's note in the marking form: when it comes — "weekly, on Monday", "on Fri
/// 2026-11-20", "pending" for a chore — then, while it is due, coming within its notice or
/// overdue, how it stands: "weekly, on Monday · today". Coloured, its dates take the state's
/// colour, as the schedule's do.
pub(crate) fn mark_note(
    timing: &Timing,
    state: &State,
    urgency: Urgency,
    now: &Zoned,
    colors: Colors,
) -> String {
    let note = match state {
        State::Today(_) | State::Upcoming(_) | State::Overdue(_) => {
            format!("{} · {}", comes(timing), table_when(state, now))
        }
        State::Quiet | State::Pending => comes(timing),
    };
    colors.dates(state, urgency, &note)
}

/// A repeat's period in words, how often first: one unit once is its adverb — "yearly",
/// "monthly", "weekly", "daily" — any other "every 2 weeks", "every 1 year and 6 months".
fn period_words(period: jiff::Span) -> String {
    let units = [
        (i64::from(period.get_years()), "year", "yearly"),
        (i64::from(period.get_months()), "month", "monthly"),
        (i64::from(period.get_weeks()), "week", "weekly"),
        (i64::from(period.get_days()), "day", "daily"),
    ];
    let parts: Vec<(i64, &str, &str)> =
        units.into_iter().filter(|(count, ..)| *count != 0).collect();
    match parts.as_slice() {
        [(1, _, adverb)] => (*adverb).to_owned(),
        _ => {
            let parts: Vec<String> = parts
                .iter()
                .map(|(count, unit, _)| {
                    format!("{count} {unit}{}", if *count == 1 { "" } else { "s" })
                })
                .collect();
            format!("every {}", list(&parts))
        }
    }
}

/// A repeating timing in words, how often first — "daily", "weekly, on Monday and Thursday",
/// "monthly, on the 1st and 15th", "yearly, on April 12th"; on some months, named as
/// [`months_words`] names them, "in Q1, on the 15th" — then its time, and the date it starts
/// from.
fn repeating(repeat: &Repeat) -> String {
    let [_, _, day, _, weekday] = repeat.fields();
    let months = repeat.months();
    let every_month = months.len() == 12;
    let ordinals = || list(&repeat.days().iter().map(|&day| ordinal(day)).collect::<Vec<_>>());
    // "on the 15th" of every month, but "on every 15th" of some — each of theirs (the developer's
    // words, 2026-12-03).
    let article = if months.len() > 1 && !every_month { "every" } else { "the" };
    let days = (day != "*").then(|| {
        if day == "L" { format!("{article} last day") } else { format!("{article} {}", ordinals()) }
    });
    let weekdays =
        (weekday != "*").then(|| format!("weekly, on {}", weekdays_words(&repeat.weekdays())));
    let named = months_words(&months);
    let dates = match (days, weekdays) {
        (None, None) if every_month => "daily".to_owned(),
        (None, None) => format!("daily, in {named}"),
        // One month: a date of the year, the month before the day — "yearly, on April 12th".
        (Some(_), None) if months.len() == 1 && day != "L" => {
            format!("yearly, on {named} {}", ordinals())
        }
        (Some(days), None) if every_month => format!("monthly, on {days}"),
        (Some(days), None) => format!("in {named}, on {days}"),
        (None, Some(weekdays)) if every_month => weekdays,
        (None, Some(weekdays)) => format!("{weekdays}, in {named}"),
        (Some(days), Some(weekdays)) if every_month => {
            format!("monthly, on {days}, and {weekdays}")
        }
        (Some(days), Some(weekdays)) => format!("in {named}, on {days}, and {weekdays}"),
    };
    let since =
        repeat.since().map(|since| format!(", since {}", date_words(since))).unwrap_or_default();
    format!("{dates}{}{since}", times(repeat))
}

/// A repeating timing's time, in words: nothing for a whole day.
fn times(repeat: &Repeat) -> String {
    if repeat.all_day() {
        return String::new();
    }
    let (hours, minutes) = repeat.times();
    if hours.len() * minutes.len() > 4 {
        let [minute, hour, ..] = repeat.fields();
        return format!(", at the times cron writes as `{minute} {hour}`");
    }
    let times: Vec<String> = hours
        .iter()
        .flat_map(|hour| minutes.iter().map(move |minute| format!("{hour:02}:{minute:02}")))
        .collect();
    format!(", at {}", list(&times))
}

/// `1st`, `2nd`, `3rd`, `4th` … `11th` … `21st`.
fn ordinal(number: u16) -> String {
    let suffix = match (number % 10, number % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{number}{suffix}")
}

/// "a", "a and b", "a, b and c".
fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// A date, year first, as the files write one — "Fri 2026-11-20" — its weekday ahead of it: the
/// one way terminalert writes a date (the developer's call, 2026-12-03: year, month, then day).
fn date_words(date: Date) -> String {
    let weekday =
        words::WEEKDAYS[usize::from(date.weekday().to_sunday_zero_offset().unsigned_abs())].1;
    format!("{} {date}", &weekday[..3])
}

/// " at 18:00" — nothing for midnight, which is the day itself.
fn clock(time: Time) -> String {
    if time == Time::midnight() { String::new() } else { format!(" at {}", time.strftime("%H:%M")) }
}

/// Weekdays in words: one in full — "Monday"; several shortened, `/` between — "Mon/Thu" (the
/// developer's words, 2026-12-03), as several months are.
fn weekdays_words(weekdays: &[u16]) -> String {
    let name = |day: u16| words::WEEKDAYS[usize::from(day)].1;
    match weekdays {
        [one] => name(*one).to_owned(),
        _ => weekdays.iter().map(|&day| &name(day)[..3]).collect::<Vec<_>>().join("/"),
    }
}

/// Months in words: one in full — "April"; a quarter's three as "Q1" to "Q4"; the six odd ones
/// "uneven-months", the six even "even-months"; any others shortened, `/` between —
/// "Jan/Apr/Jul/Oct" (the developer's words, 2026-12-03).
fn months_words(months: &[u16]) -> String {
    let name = |month: u16| words::MONTHS[usize::from(month) - 1];
    match months {
        [one] => name(*one).to_owned(),
        [first, second, third] if first % 3 == 1 && *second == first + 1 && *third == first + 2 => {
            format!("Q{}", first / 3 + 1)
        }
        [1, 3, 5, 7, 9, 11] => "uneven-months".to_owned(),
        [2, 4, 6, 8, 10, 12] => "even-months".to_owned(),
        _ => months.iter().map(|&month| &name(month)[..3]).collect::<Vec<_>>().join("/"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::due;

    fn at(text: &str) -> Zoned {
        format!("{text}[Europe/London]").parse().unwrap()
    }

    fn words(timing: &str) -> String {
        describe(&Timing::parse(timing, true).unwrap())
    }

    /// Each timing says when it is in words, how often first — "monthly, on the 15th", "yearly,
    /// on March 1st" — a date year first, "Fri 2026-11-20", and a time only when it isn't
    /// midnight, which is the day itself (the developer's wording, 2026-12-03).
    #[test]
    fn timings_in_words() {
        assert_eq!(words("* * 1 * *"), "monthly, on the 1st");
        assert_eq!(words("30 9 1,15 * *"), "monthly, on the 1st and 15th, at 09:30");
        assert_eq!(words("last"), "monthly, on the last day");
        assert_eq!(words("20th"), "monthly, on the 20th");
        assert_eq!(words("04-12"), "yearly, on April 12th");
        assert_eq!(words("* * 1,15 4 *"), "yearly, on April 1st and 15th");
        assert_eq!(words("1990-04-12"), "yearly, on April 12th, since Thu 1990-04-12");
        assert_eq!(words("daily"), "daily");
        assert_eq!(words("0 9,18 * * *"), "daily, at 09:00 and 18:00");
        assert_eq!(words("*/15 * * * *"), "daily, at the times cron writes as `*/15 *`");
        assert_eq!(words("mon,thu 18:00"), "weekly, on Mon/Thu, at 18:00");
        assert_eq!(words("* * * * mon-fri"), "weekly, on Mon/Tue/Wed/Thu/Fri");
        assert_eq!(words("* * 13 * fri"), "monthly, on the 13th, and weekly, on Friday");
        assert_eq!(words("* * * 4 mon"), "weekly, on Monday, in April");
        assert_eq!(
            words("* * * * sat,sun"),
            "weekly, on Sun/Sat",
            "a week from Sunday, as cron counts"
        );
        assert_eq!(words("R/2028-07-14/P4Y"), "every 4 years, from Fri 2028-07-14");
        assert_eq!(words("R/2026-11-09/P2W 18:00"), "every 2 weeks, from Mon 2026-11-09, at 18:00");
        assert_eq!(words("R/2026-01-31/P1M"), "monthly, from Sat 2026-01-31");
        assert_eq!(words("R/2026-01-01/P1Y6M"), "every 1 year and 6 months, from Thu 2026-01-01");
        let once = |written| describe(&Timing::parse(written, false).unwrap());
        assert_eq!(once("2026-11-20 10:30"), "on Fri 2026-11-20 at 10:30");
        assert_eq!(once("-"), "no timing: a chore, pending until done");
        // Midnight is the day: no time said.
        assert_eq!(words("0 0 15 * *"), "monthly, on the 15th");
        assert_eq!(words("R/2026-11-09/P2W 00:00"), "every 2 weeks, from Mon 2026-11-09");
        assert_eq!(once("2026-11-20 00:00"), "on Fri 2026-11-20");
    }

    /// Some months are named, so `*/2` and `2-12/2` can't be told apart wrongly: one in full; a
    /// quarter's three as Q1 to Q4; the six odd ones, or the six even, by that; any others
    /// shortened, `/` between — and across several, a day is each of theirs: "on every 15th".
    #[test]
    fn months_are_named_by_what_they_make() {
        assert_eq!(words("* * 9 */2 *"), "in uneven-months, on every 9th");
        assert_eq!(words("* * 9 2-12/2 *"), "in even-months, on every 9th");
        assert_eq!(words("* * 15 1-3 *"), "in Q1, on every 15th");
        assert_eq!(words("* * 15 10-12 *"), "in Q4, on every 15th");
        assert_eq!(words("* * 15 2-4 *"), "in Feb/Mar/Apr, on every 15th", "not a quarter");
        assert_eq!(words("* * 15 1,4,7,10 *"), "in Jan/Apr/Jul/Oct, on every 15th");
        assert_eq!(words("* * 1,15 2,10,12 *"), "in Feb/Oct/Dec, on every 1st and 15th");
        assert_eq!(words("* * * 6 *"), "daily, in June");
    }

    /// One listed reminder is a sentence; several, a table with headers; the counts follow.
    #[test]
    fn alerts_read_as_a_sentence_or_a_table_then_counts() {
        let topic = |name: &str, text: &str| {
            let topic = Topic::parse(Path::new(&format!("/r/{name}.toml")), text.to_owned());
            let record = Record::of(&topic.path);
            (topic, record)
        };
        let now = at("2026-11-06T09:00");
        let birthday = topic(
            "birthday",
            "recurring = true\nnotice = \"1 week\"\npending = '''\n11-07  Dana\n'''\n",
        );
        let one = [birthday.clone()];
        assert_eq!(
            alerts(&due::due(&one, &now), &now, Colors::Plain),
            "Upcoming in 1 day: birthday:Dana\n"
        );
        let shelf = [
            birthday,
            topic(
                "appointments",
                "pending = '''\n2026-11-06 18:00  Dentist  # bring the X-rays\n'''\n",
            ),
            topic("housefix", "pending = '''\n-  Fix the door\n-  Paint\n'''\n"),
            topic(
                "bills",
                "recurring = true\nsticky = true\npending = '''\n* * 1 * *  Rent\n'''\n",
            ),
        ];
        assert_eq!(
            alerts(&due::due(&shelf, &now), &now, Colors::Plain),
            concat!(
                "When            Topic         Reminder  Note\n",
                "today at 18:00  appointments  Dentist   bring the X-rays\n",
                "in 1 day        birthday      Dana\n",
                "\n",
                "You have 1 pending reminder for bills (1 overdue) and 2 for housefix.\n",
            )
        );
        let chores = [topic("housefix", "pending = '''\n-  Fix the door\n-  Paint\n'''\n")];
        assert_eq!(
            alerts(&due::due(&chores, &now), &now, Colors::Plain),
            "You have 2 pending reminders for housefix.\n",
            "the noun agrees with the first count"
        );
        assert_eq!(
            alerts(&due::due(&[], &now), &now, Colors::Plain),
            "",
            "nothing due: nothing said"
        );
    }

    /// A yearly cycle's alert says its years after the reminder — "(1 year)" for one.
    #[test]
    fn a_yearly_alert_says_its_years() {
        let now = at("2026-11-10T09:00");
        let shelf = |rows: &str| {
            let text = format!("recurring = true\nnotice = \"1 week\"\npending = '''\n{rows}'''\n");
            let topic = Topic::parse(Path::new("/r/birthday.toml"), text);
            let record = Record::of(&topic.path);
            [(topic, record)]
        };
        let said = |rows: &str| alerts(&due::due(&shelf(rows), &now), &now, Colors::Plain);
        assert_eq!(said("1990-11-15  Dana\n"), "Upcoming in 5 days: birthday:Dana (36 years)\n");
        assert_eq!(
            said("2025-11-12  Baby  # cake\n"),
            "Upcoming in 2 days: birthday:Baby (1 year) — cake\n"
        );
        assert_eq!(
            said("11-15  Noa\n"),
            "Upcoming in 5 days: birthday:Noa\n",
            "no year written: none counted"
        );
    }

    /// A mark says which round it was for: a whole day's by its date alone, a timed one with its
    /// time.
    #[test]
    fn a_mark_names_its_round() {
        let entry = |due: &str| Entry {
            reminder: "Rent".into(),
            marked: "2026-11-02T10:15:00+00:00[UTC]".into(),
            how: crate::done::How::Done,
            due: Some(due.into()),
            row: None,
        };
        assert_eq!(
            marked("bills", &entry("2026-11-01")),
            "Marked bills:Rent handled — the round of Sun 2026-11-01."
        );
        assert_eq!(
            marked("bills", &entry("2026-11-01T09:30")),
            "Marked bills:Rent handled — the round of Sun 2026-11-01 at 09:30."
        );
    }

    /// Nothing due says how far ahead it looked: the one notice of every topic with a date, or each
    /// notice with its topics; a topic of chores only, having no dates, isn't named.
    #[test]
    fn nothing_due_says_how_far_ahead_it_looked() {
        let shelf = |topics: &[(&str, &str)]| -> Vec<(Topic, Record)> {
            topics
                .iter()
                .map(|(name, text)| {
                    let topic =
                        Topic::parse(Path::new(&format!("/r/{name}.toml")), text.to_string());
                    let record = Record::of(&topic.path);
                    (topic, record)
                })
                .collect()
        };
        let birthday = (
            "birthday",
            "recurring = true\nnotice = \"1 week\"\npending = '''\n04-12  Dana\n'''\n",
        );
        let bills =
            ("bills", "recurring = true\nnotice = \"5 days\"\npending = '''\n1st  Rent\n'''\n");
        let events =
            ("events", "recurring = true\nnotice = \"1 week\"\npending = '''\n12-31  Party\n'''\n");
        let chores = ("housefix", "pending = '''\n-  Fix the door\n'''\n");
        let routine =
            ("routine", "recurring = true\nnotice = \"0 days\"\npending = '''\nmon  Trash\n'''\n");
        assert_eq!(nothing_due(&shelf(&[birthday, chores])), "Nothing due within 1 week.");
        assert_eq!(
            nothing_due(&shelf(&[birthday, bills, events])),
            "Nothing due within 1 week (birthday, events) and 5 days (bills)."
        );
        assert_eq!(nothing_due(&shelf(&[routine])), "Nothing due within 0 days.");
        assert_eq!(nothing_due(&shelf(&[chores])), "Nothing due: no reminder has a date.");
        assert_eq!(nothing_due(&[]), "Nothing due: no reminder has a date.");
    }

    /// Coloured, the state's colour wraps its words — and nothing else changes.
    #[test]
    fn colour_marks_the_state_only() {
        let (topic, record) = {
            let topic = Topic::parse(
                Path::new("/r/bills.toml"),
                "recurring = true\nsticky = true\npending = '''\n* * 1 * *  Rent\n'''\n".to_owned(),
            );
            let record = Record::of(&topic.path);
            (topic, record)
        };
        let now = at("2026-11-06T09:00");
        let shelf = [(topic, record)];
        let colored = alerts(&due::due(&shelf, &now), &now, Colors::Ansi);
        assert_eq!(
            colored,
            "You have 1 pending reminder for bills (\x1b[30;41m1 overdue\x1b[0m).\n"
        );
    }

    /// Coloured, a schedule's file name is bold and its settings dim, each reminder's name in its
    /// alert's colour — none for one not yet due — and its timing's dates in that colour, green
    /// for one not yet due; its next dates dim, the file's problems red; plain, it is the same
    /// words, laid out the same.
    #[test]
    fn a_schedule_colours_its_parts_and_names_by_state() {
        let topic = Topic::parse(
            Path::new("/r/bills.toml"),
            "recurring = true\nsticky = true\npending = '''\n* * 1 * *  Rent\nR/2026-12-01/P1M  Internet\nmon  x  y\n'''\n"
                .to_owned(),
        );
        let record = Record::of(&topic.path);
        let now = at("2026-11-06T09:00");
        let colored = schedule(&topic, &record, &now, Colors::Ansi);
        let lines: Vec<&str> = colored.lines().collect();
        assert!(
            lines[0].starts_with("\x1b[1mbills.toml\x1b[0m \x1b[2m— recurring, sticky"),
            "{}",
            lines[0]
        );
        let late = |text: &str| format!("\x1b[30;41m{text}\x1b[0m");
        assert_eq!(
            lines[1],
            format!("  {}      monthly, on the {}", late("Rent"), late("1st")),
            "overdue"
        );
        assert!(lines[2].trim_start().starts_with("\x1b[2mnext: "), "{}", lines[2]);
        let quiet = |text: &str| format!("\x1b[32m{text}\x1b[0m");
        assert_eq!(
            lines[3],
            format!("  Internet  monthly, from {} {}", quiet("Tue"), quiet("2026-12-01")),
            "not due: its name plain, its dates green"
        );
        assert_eq!(*lines.last().unwrap(), format!("  \x1b[31m{}\x1b[0m", topic.problems[0]));
        let plain = schedule(&topic, &record, &now, Colors::Plain);
        assert_eq!(console_free(&colored), plain);
        assert!(plain.starts_with("bills.toml — recurring, sticky"), "{plain}");
    }

    /// Topics as `(name, text)`, each with its (empty) record.
    fn shelf_of(files: &[(&str, &str)]) -> Vec<(Topic, Record)> {
        files
            .iter()
            .map(|(name, text)| {
                let topic = Topic::parse(&Path::new("/r").join(name), (*text).to_owned());
                let record = Record::of(&topic.path);
                (topic, record)
            })
            .collect()
    }

    /// The schedule of every topic: a title over each group, then each reminder when it comes —
    /// the date beside it past a week, months past 3 of them, the date alone later or missed, `-`
    /// for a chore — its topic, its name with its years, and its note; columns lined up through
    /// the groups, no space trailing.
    #[test]
    fn the_schedule_reads_as_titled_groups_lined_up() {
        // Thursday 2026-11-12.
        let shelf = shelf_of(&[
            (
                "bills.toml",
                "recurring = true\nsticky = true\npending = '''\n1st 09:00  Rent  # by transfer\n'''\n",
            ),
            (
                "birthday.toml",
                "recurring = true\npending = '''\n1990-11-14  Dana\n04-12  Noa\n'''\n",
            ),
            (
                "events.toml",
                "pending = '''\n2026-11-12 18:00  Piano\n2026-11-20  Dentist\n2027-01-30  Ski trip\n2028-07-14  Olympics\n2026-11-02  Fete\n'''\n",
            ),
            ("housefix.toml", "pending = '''\n-  Fix the door\n'''\n"),
        ]);
        let now = at("2026-11-12T09:00");
        let plain = grouped_schedule(&due::grouped(&shelf, &now), &now, Colors::Plain);
        assert_eq!(
            plain,
            concat!(
                "Overdue\n",
                "  since Sun 2026-11-01 at 09:00  bills     Rent             by transfer\n",
                "Today\n",
                "  today at 18:00                 events    Piano\n",
                "Within 3 days\n",
                "  in 2 days                      birthday  Dana (36 years)\n",
                "Within 1 month\n",
                "  in 8 days · Fri 2026-11-20     events    Dentist\n",
                "Within 3 months\n",
                "  in 79 days · Sat 2027-01-30    events    Ski trip\n",
                "Within 1 year\n",
                "  in 5 months · Mon 2027-04-12   birthday  Noa\n",
                "Later\n",
                "  Fri 2028-07-14                 events    Olympics\n",
                "Anytime\n",
                "  -                              housefix  Fix the door\n",
                "Missed\n",
                "  Mon 2026-11-02                 events    Fete\n",
            )
        );
        assert_eq!(grouped_schedule(&[], &now, Colors::Plain), "No reminders yet.\n");
    }

    /// One topic's schedule — the topic named, or the only one with reminders — leaves the topic
    /// column out: it would say the same on every row.
    #[test]
    fn one_topic_s_schedule_leaves_its_name_out() {
        let shelf = shelf_of(&[(
            "events.toml",
            "pending = '''\n2026-11-12 18:00  Piano  # bring the music\n2026-11-20  Dentist\n'''\n",
        )]);
        let now = at("2026-11-12T09:00");
        assert_eq!(
            grouped_schedule(&due::grouped(&shelf, &now), &now, Colors::Plain),
            concat!(
                "Today\n",
                "  today at 18:00              Piano    bring the music\n",
                "Within 1 month\n",
                "  in 8 days · Fri 2026-11-20  Dentist\n",
            )
        );
    }

    /// Past the missed the schedule lists, a dim line at the group's end counts the older ones
    /// left out.
    #[test]
    fn the_missed_left_out_are_counted_at_the_group_s_end() {
        let first = jiff::civil::date(2026, 1, 1);
        let rows: String = (1..=due::MISSED_SHOWN + 2)
            .map(|day| {
                let date = first.checked_add(jiff::Span::new().days(day as i64)).unwrap();
                format!("{date}  To-do {day}\n")
            })
            .collect();
        let shelf = shelf_of(&[("errands.toml", &format!("pending = '''\n{rows}'''\n"))]);
        let now = at("2026-11-12T09:00");
        let groups = due::grouped(&shelf, &now);
        let plain = grouped_schedule(&groups, &now, Colors::Plain);
        assert_eq!(plain.lines().count(), 1 + due::MISSED_SHOWN + 1, "{plain}");
        assert!(plain.ends_with("  Sun 2026-01-04  To-do 3\n  … and 2 older\n"), "{plain}");
        let colored = grouped_schedule(&groups, &now, Colors::Ansi);
        assert!(colored.ends_with("  \x1b[2m… and 2 older\x1b[0m\n"), "{colored}");
    }

    /// The marking form's missed to-dos are labelled by date, topic and name, the columns lined up.
    #[test]
    fn missed_to_dos_are_labelled_by_date_topic_and_name() {
        let shelf = shelf_of(&[
            ("appointments.toml", "pending = '''\n2026-11-02 10:30  Dentist\n'''\n"),
            ("events.toml", "pending = '''\n2026-11-10  Fete\n'''\n"),
        ]);
        let now = at("2026-11-12T09:00");
        assert_eq!(
            missed_labels(&due::missed(&shelf, &now).0, &now),
            [
                "Tue 2026-11-10           events        Fete",
                "Mon 2026-11-02 at 10:30  appointments  Dentist",
            ]
        );
    }

    /// Coloured, a group's title is bold; a reminder's name has its alert's colour, and its dates
    /// too — a quiet one's green, its name plain — as a topic's schedule colours them; a missed
    /// one's date is dim.
    #[test]
    fn the_schedule_colours_titles_names_and_dates() {
        let shelf = shelf_of(&[
            ("bills.toml", "recurring = true\nsticky = true\npending = '''\n1st  Rent\n'''\n"),
            ("events.toml", "pending = '''\n2026-11-20  Dentist\n2026-11-02  Fete\n'''\n"),
        ]);
        let now = at("2026-11-12T09:00");
        let groups = due::grouped(&shelf, &now);
        let colored = grouped_schedule(&groups, &now, Colors::Ansi);
        let late = |text: &str| format!("\x1b[30;41m{text}\x1b[0m");
        let quiet = |text: &str| format!("\x1b[32m{text}\x1b[0m");
        assert_eq!(
            colored.lines().collect::<Vec<_>>(),
            [
                "\x1b[1mOverdue\x1b[0m".to_owned(),
                format!(
                    "  since {} {}        bills   {}",
                    late("Sun"),
                    late("2026-11-01"),
                    late("Rent")
                ),
                "\x1b[1mWithin 1 month\x1b[0m".to_owned(),
                format!(
                    "  in {} days · {} {}  events  Dentist",
                    quiet("8"),
                    quiet("Fri"),
                    quiet("2026-11-20")
                ),
                "\x1b[1mMissed\x1b[0m".to_owned(),
                "  \x1b[2mMon 2026-11-02\x1b[0m              events  Fete".to_owned(),
            ]
        );
        assert_eq!(console_free(&colored), grouped_schedule(&groups, &now, Colors::Plain));
    }

    /// The schedule of every topic ends with every file's problems, in full, under a title — and
    /// nothing at all when there are none.
    #[test]
    fn problems_close_the_schedule() {
        let shelf = shelf_of(&[
            ("bills.toml", "recurring = true\npending = '''\n-  Rent\n'''\n"),
            ("housefix.toml", "pending = '''\n-  Paint\n'''\n"),
        ]);
        assert_eq!(
            problems_listed(&shelf, Colors::Plain),
            "Problems\n  bills.toml, line 3: `-` (no timing) is for to-do files: in a recurring file, a reminder needs a timing to come back by\n"
        );
        assert_eq!(problems_listed(&shelf[1..], Colors::Plain), "");
    }

    /// A reminder's annotation is its timing in words, as the schedule says it — none for a
    /// chore; annotating says how many, in which file.
    #[test]
    fn an_annotation_is_the_timing_in_words() {
        let annotation_of = |timing: &str| annotation(&Timing::parse(timing, true).unwrap());
        assert_eq!(
            annotation_of("* * 9 2-12/2 *").as_deref(),
            Some("in even-months, on every 9th")
        );
        assert_eq!(annotation_of("mon,thu 18:00").as_deref(), Some("weekly, on Mon/Thu, at 18:00"));
        assert_eq!(annotation(&Timing::parse("-", false).unwrap()), None, "a chore");
    }

    /// A setting's annotation is its value in words, as the template tells it — "(default)" first
    /// when the value is the default.
    #[test]
    fn a_setting_s_annotation_is_its_value_in_words() {
        let defaults = settings::defaults();
        let words = |settings: &Settings| {
            settings.values().map(|(key, _)| setting_annotation(key, settings))
        };
        assert_eq!(
            words(defaults),
            [
                "(default) a to-do list: a reminder marked done is put away",
                "(default) starts reminding 1 day ahead of a date",
                "(default) stops once its date has passed",
                "(default) soon",
            ]
        );
        let set = Settings {
            recurring: true,
            notice: settings::notice("5 days").unwrap(),
            sticky: true,
            urgency: Urgency::new(4).unwrap(),
        };
        assert_eq!(
            words(&set),
            [
                "reminders repeat, each by its timing",
                "starts reminding 5 days ahead of a date",
                "keeps reminding after its date, until marked",
                "pressing",
            ]
        );
        let none = Settings { notice: jiff::Span::new(), ..defaults.clone() };
        assert_eq!(setting_annotation(Key::Notice, &none), "starts reminding on the date itself");
    }

    /// Annotating says how many settings and reminders, in which file — and in brackets, the
    /// settings added at their defaults, the annotations refreshed and the comments written over.
    #[test]
    fn annotating_says_what_it_wrote() {
        let noted = |new, refreshed, replaced| Noted { new, refreshed, replaced };
        let none = Noted::default();
        assert_eq!(
            annotated("bills.toml", 0, none, noted(4, 0, 0)),
            "Annotated 4 reminders in bills.toml."
        );
        assert_eq!(
            annotated("bills.toml", 0, noted(1, 0, 0), noted(1, 0, 0)),
            "Annotated 1 setting and 1 reminder in bills.toml."
        );
        assert_eq!(
            annotated("bills.toml", 2, noted(4, 0, 0), noted(2, 1, 3)),
            "Annotated 4 settings and 6 reminders in bills.toml (2 settings added at their \
             defaults, 1 annotation refreshed, 3 comments replaced)."
        );
        assert_eq!(
            annotated("bills.toml", 0, noted(0, 2, 1), none),
            "Annotated 3 settings in bills.toml (2 annotations refreshed, 1 comment replaced)."
        );
        assert_eq!(
            annotated("new.toml", 1, none, none),
            "Added 1 setting to new.toml, at its default.",
            "added with a comment of its own, so not annotated"
        );
    }

    /// `text` without its colour codes.
    fn console_free(text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find('\x1b') {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            rest = &rest[rest.find('m').map_or(rest.len(), |end| end + 1)..];
        }
        out + rest
    }

    /// The marking form notes a reminder with when it comes — and, only while it is due, coming
    /// within its notice or overdue, how it stands.
    #[test]
    fn a_mark_note_is_the_timing_then_the_state_while_due() {
        let now = at("2026-11-06T09:00");
        let rent = Timing::parse("* * 1 * *", true).unwrap();
        let overdue = due::State::Overdue(rent.around(&now).0.unwrap());
        assert_eq!(
            mark_note(&rent, &overdue, Urgency::new(3).unwrap(), &now, Colors::Plain),
            "monthly, on the 1st · overdue since Sun 2026-11-01"
        );
        assert_eq!(
            mark_note(&rent, &due::State::Quiet, Urgency::new(3).unwrap(), &now, Colors::Plain),
            "monthly, on the 1st"
        );
        assert_eq!(
            mark_note(
                &Timing::None,
                &due::State::Pending,
                Urgency::new(3).unwrap(),
                &now,
                Colors::Plain
            ),
            "pending"
        );
        let once = Timing::parse("2026-11-20 10:30", false).unwrap();
        assert_eq!(
            mark_note(&once, &due::State::Quiet, Urgency::new(3).unwrap(), &now, Colors::Plain),
            "on Fri 2026-11-20 at 10:30"
        );
    }

    /// A date that comes once has no "next:" line — it would only say that date again — while a
    /// full date in a recurring file, which comes yearly, keeps its next three.
    #[test]
    fn a_date_that_comes_once_has_no_next_line() {
        let now = at("2026-11-06T09:00");
        let schedule_of = |text: &str| {
            let topic = Topic::parse(Path::new("/r/t.toml"), text.to_owned());
            let record = Record::of(&topic.path);
            schedule(&topic, &record, &now, Colors::Plain)
        };
        let once = schedule_of("pending = '''\n2026-12-20  Paint the fence\n'''\n");
        assert!(
            once.contains("Paint the fence  on Sun 2026-12-20\n") && !once.contains("next:"),
            "{once}"
        );
        let yearly = schedule_of("recurring = true\npending = '''\n2026-12-20  Concert\n'''\n");
        assert!(
            yearly.contains("next: Sun 2026-12-20, Mon 2027-12-20, Wed 2028-12-20"),
            "{yearly}"
        );
    }

    /// A date is anything starting with a digit, a weekday's or a month's name — full, three
    /// letters, `/`-joined — a quarter, or the six odd or even months; the words around them are not.
    #[test]
    fn dates_are_told_from_the_words_around_them() {
        for word in [
            "15th",
            "2026-11-20",
            "18:00",
            "4",
            "Q2",
            "uneven-months",
            "even-months",
            "Jan/Apr/Oct",
            "Mon/Thu",
            "Monday",
            "May",
            "Sun",
        ] {
            assert!(date_word(word), "{word}");
        }
        for word in [
            "monthly", "on", "the", "every", "today", "last", "day", "weeks", "Q5", "Mond", "",
            "since",
        ] {
            assert!(!date_word(word), "{word}");
        }
    }

    /// Coloured, only the dates of a timing take its state's colour — green for a quiet one, none
    /// for a chore — and the rest stays as written; plain, nothing changes.
    #[test]
    fn dates_take_the_state_s_colour() {
        let at = |text: &str| at(text);
        let soon = State::Upcoming(
            Timing::parse("mon 18:00", true).unwrap().around(&at("2026-11-06T09:00")).1.unwrap(),
        );
        let urgent = Urgency::new(3).unwrap();
        let orange = |text: &str| format!("\x1b[38;5;208m{text}\x1b[0m");
        assert_eq!(
            Colors::Ansi.dates(&soon, urgent, "weekly, on Mon/Thu, at 18:00 · in 4 days"),
            format!(
                "weekly, on {}, at {} · in {} days",
                orange("Mon/Thu"),
                orange("18:00"),
                orange("4")
            )
        );
        assert_eq!(
            Colors::Ansi.dates(&State::Quiet, urgent, "in Q2, on every 15th"),
            "in \x1b[32mQ2\x1b[0m, on every \x1b[32m15th\x1b[0m"
        );
        assert_eq!(Colors::Ansi.dates(&State::Pending, urgent, "pending"), "pending");
        assert_eq!(Colors::Plain.dates(&soon, urgent, "on Fri 2026-11-20"), "on Fri 2026-11-20");
    }

    /// Coming within its notice is orange when its topic's urgency is 3 or more — soon, pressing,
    /// ASAP — and yellow below (whenever, can-wait): in the alerts, the schedule and the form's
    /// notes alike. Due today and overdue don't depend on it.
    #[test]
    fn within_notice_is_yellow_below_urgency_3() {
        let now = at("2026-11-06T09:00");
        let shelf = |urgency: u8| {
            let text = format!("urgency = {urgency}\npending = '''\n2026-11-07  Dentist\n'''\n");
            let topic = Topic::parse(Path::new("/r/appointments.toml"), text);
            let record = Record::of(&topic.path);
            [(topic, record)]
        };
        let (orange, yellow) = ("\x1b[38;5;208m", "\x1b[93m");
        for (urgency, colour) in [(1, yellow), (2, yellow), (3, orange), (5, orange)] {
            let shelf = shelf(urgency);
            let said = alerts(&due::due(&shelf, &now), &now, Colors::Ansi);
            assert_eq!(said, format!("{colour}Upcoming in 1 day\x1b[0m: appointments:Dentist\n"));
            let (topic, record) = &shelf[0];
            let listed = schedule(topic, record, &now, Colors::Ansi);
            assert!(
                listed.contains(&format!("  {colour}Dentist\x1b[0m  on ")),
                "{urgency}: {listed}"
            );
            let state = due::state(&topic.reminders[0], &topic.settings, None, &now);
            let urgency = topic.settings.urgency;
            let note = mark_note(&topic.reminders[0].timing, &state, urgency, &now, Colors::Ansi);
            assert!(note.contains(&format!("{colour}2026-11-07\x1b[0m")), "{note}");
        }
        let today =
            State::Today(Timing::parse("2026-11-06", false).unwrap().around(&now).0.unwrap());
        let calm = Urgency::new(1).unwrap();
        assert_eq!(Colors::Ansi.state(&today, calm, "Due today"), "\x1b[1;31mDue today\x1b[0m");
    }

    /// A mark is final when it took its reminder out of its file — done or skipped — and a
    /// recurring reminder's round otherwise: handled or postponed.
    #[test]
    fn a_mark_s_status_says_final_or_round() {
        let entry = |how, row: Option<&str>| Entry {
            reminder: "Rent".into(),
            marked: "2026-11-02T10:15:00+00:00[UTC]".into(),
            how,
            due: Some("2026-11-01".into()),
            row: row.map(str::to_owned),
        };
        let statuses: Vec<&str> = [
            (How::Done, Some("1st  Rent")),
            (How::Skipped, Some("1st  Rent")),
            (How::Done, None),
            (How::Skipped, None),
        ]
        .into_iter()
        .map(|(how, row)| status(&entry(how, row)))
        .collect();
        assert_eq!(statuses, ["done", "skipped", "handled", "postponed"]);
        assert_eq!(
            marked("bills", &entry(How::Skipped, Some("1st  Rent"))),
            "Marked bills:Rent skipped — taken out of its file, kept in its record."
        );
        let widths = mark_widths([&entry(How::Done, None), &entry(How::Skipped, None)]);
        assert_eq!(
            mark_columns(&entry(How::Done, None), widths, Colors::Plain),
            "(due Sun 2026-11-01)  handled    2026-11-02_10:15"
        );
    }

    /// A file's problems are told briefly where the reminders print: the first, and a count.
    #[test]
    fn problems_are_told_briefly() {
        let topic = Topic::parse(
            Path::new("/r/bills.toml"),
            "urgency = 9\npending = '''\nmon  x\n-  y\n'''\n".to_owned(),
        );
        let record = Record::of(&topic.path);
        assert_eq!(
            problems_briefly(&topic, &record).unwrap(),
            "reminders: bills.toml, line 1: urgency 9 isn't one: it's 1 (whenever) to 5 (ASAP) — and 1 more problem"
        );
    }

    /// After an edit, a file's problems are told in full: every one, a line each, with its file.
    #[test]
    fn problems_are_told_in_full_after_an_edit() {
        let topic = Topic::parse(
            Path::new("/r/bills.toml"),
            "urgency = 9\npending = '''\nmon  x\n-  y\n'''\n".to_owned(),
        );
        let told = problems(&topic);
        assert_eq!(told.len(), 2, "{told:?}");
        assert_eq!(
            told[0],
            "bills.toml, line 1: urgency 9 isn't one: it's 1 (whenever) to 5 (ASAP)"
        );
        assert!(told[1].starts_with("bills.toml, line 3: "), "{told:?}");
        let clean =
            Topic::parse(Path::new("/r/bills.toml"), "pending = '''\n-  y\n'''\n".to_owned());
        assert!(problems(&clean).is_empty());
    }

    /// Setting settings says each as the file writes it now.
    #[test]
    fn what_was_set_is_said_as_the_file_writes_it() {
        let set = [(Key::Notice, "\"5 days\"".to_owned()), (Key::Urgency, "4".to_owned())];
        assert_eq!(
            super::set("bills.toml", &set),
            "Set in bills.toml: notice = \"5 days\", urgency = 4."
        );
    }

    /// Ordinals and lists read as English writes them.
    #[test]
    fn ordinals_and_lists() {
        let ordinals: Vec<String> = [1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 31].map(ordinal).to_vec();
        assert_eq!(
            ordinals,
            ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd", "31st"]
        );
        let items =
            |n: usize| ["a", "b", "c"][..n].iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            [list(&items(1)), list(&items(2)), list(&items(3))],
            ["a", "a and b", "a, b and c"]
        );
    }

    /// The README's *The words it uses* defines each word the output tells a reminder's state or
    /// its mark by — each found in a sentence the output really says, wherever it says it. A
    /// sentence reworded, or a word renamed in `words.rs`, fails this until the word here and the
    /// README's list follow.
    #[test]
    fn the_readme_defines_the_words_the_output_says() {
        let now = at("2026-11-12T09:00");
        let on = |date: &str| Occurrence { start: at(&format!("{date}T00:00")), all_day: true };
        let bills = shelf_of(&[(
            "bills.toml",
            "recurring = true\nsticky = true\npending = '''\n1st  Rent\n'''\n",
        )]);
        let (rent, urgency) = (&bills[0].0.reminders[0], bills[0].0.settings.urgency);
        let note =
            |timing: &Timing, state: &State| mark_note(timing, state, urgency, &now, Colors::Plain);
        // "You have 1 pending reminder for bills (1 overdue)."
        let counted = alerts(&due::due(&bills, &now), &now, Colors::Plain);
        let mark = |how, row: Option<&str>| {
            let entry = Entry {
                reminder: "Rent".into(),
                marked: "2026-11-02T10:15:00+00:00[UTC]".into(),
                how,
                due: Some("2026-11-01".into()),
                row: row.map(str::to_owned),
            };
            status(&entry).to_owned()
        };
        let said = [
            ("upcoming", sentence_when(&State::Upcoming(on("2026-11-15")), &now)),
            ("due today", sentence_when(&State::Today(on("2026-11-12")), &now)),
            ("overdue", counted.clone()),
            ("overdue", note(&rent.timing, &State::Overdue(on("2026-11-01")))),
            ("overdue", title(When::Overdue)),
            ("missed", title(When::Missed)),
            ("missed", words::MISSED.to_owned()),
            ("pending", counted),
            ("pending", note(&Timing::None, &State::Pending)),
            ("done", mark(How::Done, Some("1st  Rent"))),
            ("skipped", mark(How::Skipped, Some("1st  Rent"))),
            ("handled", mark(How::Done, None)),
            ("postponed", mark(How::Skipped, None)),
        ];
        let readme = include_str!("../README.md");
        let start = readme.find("### The words it uses").expect("the README's list of words");
        let section = &readme[start..];
        // The list runs to the next heading, or the file's end.
        let section = &section[..section[1..].find("\n#").map_or(section.len(), |next| next + 1)];
        for (word, sentence) in said {
            assert!(sentence.to_lowercase().contains(word), "{sentence:?} doesn't say {word}");
            assert!(section.contains(&format!("**{word}**")), "the README doesn't define {word}");
        }
    }
}
