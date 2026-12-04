//! The words of the files' format that aren't a setting's key — the timings' short forms,
//! urgency's words, the files' suffixes — plus the names the output uses for them, in one place:
//! renaming one is a change here. A setting's key is its field in [`crate::settings`]; the
//! reminders' phrasing is [`crate::render`]'s; a command's name, its variant in `cli`.

/// A topic's file: `bills.toml`.
pub const TOPIC_SUFFIX: &str = "toml";
/// The record beside it of the reminders marked: `bills.done`.
pub const DONE_SUFFIX: &str = "done";
/// The folder of example files beside the topics, never read as reminders.
pub const EXAMPLES_DIR: &str = "examples";

/// What opens an annotation, where `#` opens a note: annotate's words for a setting's value or a
/// reminder's timing — `#: monthly, on the 1st` — kept apart from what you write, and never shown
/// in alerts (the developer's pick, 2026-12-04).
pub const ANNOTATION: &str = "#:";

/// The timing of a reminder that has none: a chore.
pub const NO_TIMING: &str = "-";
/// A chore's state, as the output says it: with no timing, it has no date to be late for — it
/// waits until done. Never said of a dated reminder, which is due, or overdue.
pub const PENDING: &str = "pending";
/// A to-do's state once its date has gone by unmarked, never to come again: as the schedule groups
/// it, and the marking form offers it — to mark done or skipped after all.
pub const MISSED: &str = "missed";
/// The short form for every day.
pub const DAILY: &str = "daily";
/// The short form for every month's last day.
pub const LAST: &str = "last";
/// The endings that make a day of the month a short form for every month: `1st`, `2nd`, `3rd`,
/// `20th`.
pub const ORDINAL_SUFFIXES: [&str; 4] = ["st", "nd", "rd", "th"];
/// The weekdays as a timing writes them — cron's names, Sunday first, as cron numbers them
/// from 0 — and as the output spells them.
pub const WEEKDAYS: [(&str, &str); 7] = [
    ("sun", "Sunday"),
    ("mon", "Monday"),
    ("tue", "Tuesday"),
    ("wed", "Wednesday"),
    ("thu", "Thursday"),
    ("fri", "Friday"),
    ("sat", "Saturday"),
];
/// The months as the output spells them, January first.
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Urgency's words, for its numbers from 1 up: what a file writes as `urgency = 4` prints as
/// "pressing".
pub const URGENCY: [&str; 5] = ["whenever", "can-wait", "soon", "pressing", "ASAP"];

/// How a reminder was marked: done, or skipped — the marking form's words, and a finished
/// reminder's status in the done view.
pub const DONE: &str = "done";
/// See [`DONE`].
pub const SKIPPED: &str = "skipped";
/// A recurring reminder's round, marked done or skipped, as the done view and the marks' messages
/// say it: the reminder stays, only its round is.
pub const HANDLED: &str = "handled";
/// See [`HANDLED`].
pub const POSTPONED: &str = "postponed";

/// The columns of the alerts' table, in its order — the topic before the reminder, as the one-line
/// alert writes them (`birthday:Dana`) — the files' own column names among them.
pub const COLUMN_WHEN: &str = "When";
/// See [`COLUMN_WHEN`].
pub const COLUMN_TOPIC: &str = "Topic";
/// See [`COLUMN_WHEN`]: the files' "Reminder" column.
pub const COLUMN_REMINDER: &str = "Reminder";
/// See [`COLUMN_WHEN`].
pub const COLUMN_NOTE: &str = "Note";
