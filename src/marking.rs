//! Marking a reminder done or skipped, and undoing a mark.
//!
//! A recurring reminder's mark handles its round: the record says so, and the reminder stays in
//! its file. A to-do's reminder — or a recurring one marked for good — leaves its file, and its
//! line goes to the record whole, for undo to put back. Nothing is ever lost on the way: the
//! record is written before the file, and put back as it was if the file can't be written.
//!
//! A reminder's rounds stay on record from its latest date on — that date's round, and any marked
//! ahead of time — so undoing one goes back to the round before it. Only a round older than its
//! latest date is dropped: nothing reads it again (see [`due::state`]).

use jiff::Zoned;

use crate::done::{Entry, How, Record};
use crate::due::{self, State};
use crate::error::{Error, Result};
use crate::timing::{self, Occurrence};
use crate::topic::{Reminder, Topic};

/// Mark `reminder`, of `topic`, as `how` at `now` — for good, where a recurring reminder is to
/// leave its file rather than have its round handled. Returns the record's entry for it.
pub fn mark(
    topic: &Topic,
    reminder: &Reminder,
    how: How,
    for_good: bool,
    now: &Zoned,
) -> Result<Entry> {
    let mut record = Record::of(&topic.path);
    if let Some(err) = record.unreadable() {
        return Err(err);
    }
    let marked = now.strftime("%Y-%m-%dT%H:%M:%S%:z[%Q]").to_string();
    let round = || due::round_to_mark(reminder, &topic.settings, record.round(&reminder.what), now);
    if topic.settings.recurring && !for_good {
        let round = round().ok_or_else(|| Error::NoRound {
            topic: topic.name.clone(),
            reminder: reminder.what.clone(),
        })?;
        let entry = Entry {
            reminder: reminder.what.clone(),
            marked,
            how,
            due: Some(round.key()),
            row: None,
        };
        drop_spent_rounds(&mut record, reminder, now);
        record.entries.push(entry.clone());
        record.write()?;
        return Ok(entry);
    }
    let without = topic.without(reminder)?;
    let due = if topic.settings.recurring {
        round()
    } else {
        let (latest, next) = reminder.timing.around(now);
        latest.or(next)
    };
    let entry = Entry {
        reminder: reminder.what.clone(),
        marked,
        how,
        due: due.map(|occurrence| occurrence.key()),
        row: Some(reminder.row.clone()),
    };
    let before = record.entries.clone();
    drop_spent_rounds(&mut record, reminder, now);
    record.entries.push(entry.clone());
    record.write()?;
    if let Err(err) = topic.write(&without) {
        record.entries = before;
        let _ = record.write();
        return Err(err);
    }
    Ok(entry)
}

/// Take `reminder`'s rounds older than its latest date at `now` out of `record`: the latest date's
/// round stays, and any marked ahead of time, so that undoing a mark goes back to the round before
/// it — not to none, which would make a round long handled due again.
fn drop_spent_rounds(record: &mut Record, reminder: &Reminder, now: &Zoned) {
    let Some(latest) = reminder.timing.around(now).0 else { return };
    record.entries.retain(|kept| {
        let spent = kept.reminder == reminder.what
            && kept.is_round()
            && !kept.due.as_deref().is_some_and(|key| latest.handled_by(key));
        !spent
    });
}

/// The round marking `reminder` at `now` would handle ahead of time: its next, when nothing of it
/// is showing — not due today, overdue, or coming within its notice. `None` when marking handles a
/// round that is showing, or the reminder isn't recurring.
pub fn round_ahead(topic: &Topic, reminder: &Reminder, now: &Zoned) -> Result<Option<Occurrence>> {
    if !topic.settings.recurring {
        return Ok(None);
    }
    let record = Record::of(&topic.path);
    if let Some(err) = record.unreadable() {
        return Err(err);
    }
    let round = record.round(&reminder.what);
    Ok(match due::state(reminder, &topic.settings, round, now) {
        State::Quiet => due::round_to_mark(reminder, &topic.settings, round, now),
        _ => None,
    })
}

/// Undo `entry`, a mark in `topic`'s record: a round, made due again — or a reminder taken out,
/// put back at the end of its file's table. A round under a later one isn't undone: the later
/// round handles it too, so undoing it alone would change nothing.
pub fn undo(topic: &Topic, entry: &Entry) -> Result<()> {
    let mut record = Record::of(&topic.path);
    if let Some(err) = record.unreadable() {
        return Err(err);
    }
    let position = record.entries.iter().position(|kept| kept == entry).ok_or_else(|| {
        Error::NoReminder { topic: topic.name.clone(), reminder: entry.reminder.clone() }
    })?;
    if let Some(later) = later_round(&record, entry) {
        return Err(Error::Covered {
            topic: topic.name.clone(),
            reminder: entry.reminder.clone(),
            later: later.to_owned(),
        });
    }
    if let Some(row) = &entry.row {
        if topic.reminder(&entry.reminder).is_some() {
            return Err(Error::AlreadyThere {
                topic: topic.name.clone(),
                reminder: entry.reminder.clone(),
            });
        }
        topic.write(&topic.with(row)?)?;
    }
    record.entries.remove(position);
    record.write()
}

/// A later round of `entry`'s reminder in `record` — its key — when `entry` is a round.
fn later_round<'a>(record: &'a Record, entry: &Entry) -> Option<&'a str> {
    let this = entry.due.as_deref().filter(|_| entry.is_round()).and_then(timing::parse_key)?;
    record
        .entries
        .iter()
        .filter(|kept| kept.reminder == entry.reminder && kept.is_round())
        .filter_map(|kept| kept.due.as_deref())
        .find(|key| timing::parse_key(key).is_some_and(|at| at > this))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::due::State;

    fn at(text: &str) -> Zoned {
        format!("{text}[Europe/London]").parse().unwrap()
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("terminalert_marking_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(dir: &Path, name: &str, text: &str) -> Topic {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        Topic::read(&path).unwrap()
    }

    /// The dates of the rounds `topic`'s record holds, in its order.
    fn rounds(topic: &Topic) -> Vec<String> {
        Record::of(&topic.path)
            .entries
            .into_iter()
            .filter(Entry::is_round)
            .filter_map(|entry| entry.due)
            .collect()
    }

    const RENT: &str = "recurring = true\nsticky = true\npending = '''\n* * 1 * *  Rent\n'''\n";

    /// Marking a recurring reminder handles its round, and the reminder stays; marking it again
    /// handles the next round, ahead of time, beside it. Undoing that goes back to the round
    /// before — still handled — and undoing that too makes the reminder due again.
    #[test]
    fn a_round_is_marked_and_unmarked() {
        let dir = scratch("round");
        let bills = file(&dir, "bills.toml", RENT);
        let now = at("2026-11-06T09:00");
        let state = |topic: &Topic| {
            let record = Record::of(&topic.path);
            due::state(&topic.reminders[0], &topic.settings, record.round("Rent"), &now)
        };
        assert!(matches!(state(&bills), State::Overdue(_)));
        mark(&bills, &bills.reminders[0], How::Done, false, &now).unwrap();
        assert_eq!(
            std::fs::read_to_string(&bills.path).unwrap(),
            RENT,
            "the reminder stays as it was"
        );
        assert_eq!(state(&bills), State::Quiet);
        assert_eq!(rounds(&bills), ["2026-11-01"]);
        let record = Record::of(&bills.path);
        assert_eq!(record.entries[0].marked, "2026-11-06T09:00:00+00:00[Europe/London]");
        mark(&bills, &bills.reminders[0], How::Skipped, false, &now).unwrap();
        assert_eq!(rounds(&bills), ["2026-11-01", "2026-12-01"], "the next round, marked early");
        let record = Record::of(&bills.path);
        undo(&bills, &record.entries[1]).unwrap();
        assert_eq!(state(&bills), State::Quiet, "the round before is handled still");
        undo(&bills, &record.entries[0]).unwrap();
        assert!(
            matches!(state(&bills), State::Overdue(_)),
            "nothing recorded: overdue from its latest date"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Marking a round drops the reminder's rounds older than its latest date — nothing reads
    /// them again — so a record holds only rounds that can still count.
    #[test]
    fn rounds_older_than_the_latest_date_are_dropped() {
        let dir = scratch("spent");
        let bills = file(&dir, "bills.toml", RENT);
        let rent = &bills.reminders[0];
        mark(&bills, rent, How::Done, false, &at("2026-11-06T09:00")).unwrap();
        mark(&bills, rent, How::Done, false, &at("2026-11-06T09:00")).unwrap();
        assert_eq!(rounds(&bills), ["2026-11-01", "2026-12-01"]);
        mark(&bills, rent, How::Done, false, &at("2027-01-03T09:00")).unwrap();
        assert_eq!(rounds(&bills), ["2027-01-01"], "the 1st of January's, overdue, marked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A round under a later one isn't undone: the later round handles it too, so undoing it
    /// alone would change nothing. Undone later one first, it is.
    #[test]
    fn a_round_under_a_later_one_waits_for_it() {
        let dir = scratch("covered");
        let bills = file(&dir, "bills.toml", RENT);
        let now = at("2026-11-06T09:00");
        mark(&bills, &bills.reminders[0], How::Done, false, &now).unwrap();
        mark(&bills, &bills.reminders[0], How::Done, false, &now).unwrap();
        let record = Record::of(&bills.path);
        let refused = undo(&bills, &record.entries[0]).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "\"Rent\" in bills has its round of Tue 2026-12-01 marked too, which covers this one — undo that first"
        );
        assert_eq!(rounds(&bills), ["2026-11-01", "2026-12-01"], "nothing undone");
        undo(&bills, &record.entries[1]).unwrap();
        undo(&bills, &record.entries[0]).unwrap();
        assert!(rounds(&bills).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The round ahead of time is a recurring reminder's next, while nothing of it shows; due
    /// today, overdue or within its notice, marking handles the round showing. A to-do has none.
    #[test]
    fn a_round_ahead_is_the_next_while_nothing_shows() {
        let dir = scratch("ahead");
        let notice = RENT.replace("sticky = true\n", "sticky = true\nnotice = \"3 days\"\n");
        let bills = file(&dir, "bills.toml", &notice);
        let rent = &bills.reminders[0];
        let ahead = |now: &str| round_ahead(&bills, rent, &at(now)).unwrap().map(|at| at.key());
        assert_eq!(ahead("2026-11-06T09:00"), None, "overdue: the 1st's round shows");
        mark(&bills, rent, How::Done, false, &at("2026-11-06T09:00")).unwrap();
        assert_eq!(ahead("2026-11-06T09:00").as_deref(), Some("2026-12-01"), "quiet: the next");
        assert_eq!(ahead("2026-11-29T09:00"), None, "within its notice, the next shows");
        let chores = file(&dir, "housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
        let none = round_ahead(&chores, &chores.reminders[0], &at("2026-11-06T09:00"));
        assert!(none.unwrap().is_none(), "a to-do has no rounds");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Marking a to-do takes it out of its file, keeping everything else; undoing puts it back.
    #[test]
    fn a_to_do_leaves_its_file_and_comes_back() {
        let dir = scratch("todo");
        let text = "# chores\nurgency = 1\n\npending = '''\n# Timing  Reminder\n-  Fix the door   # the hinge\n-  Paint\n'''\n";
        let chores = file(&dir, "housefix.toml", text);
        mark(&chores, &chores.reminders[0], How::Done, false, &at("2026-11-06T09:00")).unwrap();
        let after = std::fs::read_to_string(&chores.path).unwrap();
        assert_eq!(after, text.replace("-  Fix the door   # the hinge\n", ""));
        let record = Record::of(&chores.path);
        assert_eq!(record.entries[0].row.as_deref(), Some("-  Fix the door   # the hinge"));
        assert_eq!(record.entries[0].due, None, "a chore has none");
        let chores = Topic::read(&chores.path).unwrap();
        undo(&chores, &record.entries[0]).unwrap();
        assert_eq!(
            std::fs::read_to_string(&chores.path).unwrap(),
            text.replace("-  Fix the door   # the hinge\n", "")
                .replace("-  Paint\n", "-  Paint\n-  Fix the door   # the hinge\n")
        );
        assert!(Record::of(&chores.path).entries.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A recurring reminder marked for good leaves its file like a to-do's. Its round stays on
    /// record, so undoing brings it back as it was: that round still handled.
    #[test]
    fn a_recurring_reminder_can_leave_for_good() {
        let dir = scratch("for_good");
        let bills = file(
            &dir,
            "bills.toml",
            "recurring = true\nsticky = true\npending = '''\n* * 20 * *  Gym\n* * 1 * *  Rent\n'''\n",
        );
        let now = at("2026-11-06T09:00");
        mark(&bills, &bills.reminders[0], How::Done, false, &now).unwrap();
        mark(&bills, &bills.reminders[0], How::Done, true, &now).unwrap();
        assert_eq!(
            std::fs::read_to_string(&bills.path).unwrap(),
            "recurring = true\nsticky = true\npending = '''\n* * 1 * *  Rent\n'''\n"
        );
        let record = Record::of(&bills.path);
        assert_eq!(rounds(&bills), ["2026-10-20"], "its round stays on record");
        assert_eq!(record.entries[1].row.as_deref(), Some("* * 20 * *  Gym"));
        undo(&Topic::read(&bills.path).unwrap(), &record.entries[1]).unwrap();
        let bills = Topic::read(&bills.path).unwrap();
        let gym = bills.reminder("Gym").unwrap();
        let round = Record::of(&bills.path).round("Gym").cloned();
        assert_eq!(due::state(gym, &bills.settings, round.as_ref(), &now), State::Quiet);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Undo won't write a reminder twice; a file changed since it was read isn't written over, and
    /// the record is left as it was.
    #[test]
    fn nothing_is_written_twice_or_lost() {
        let dir = scratch("guards");
        let chores = file(&dir, "housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
        mark(&chores, &chores.reminders[0], How::Done, false, &at("2026-11-06T09:00")).unwrap();
        let entry = Record::of(&chores.path).entries[0].clone();
        std::fs::write(&chores.path, "pending = '''\n-  Fix the door\n'''\n").unwrap();
        let rewritten = Topic::read(&chores.path).unwrap();
        assert!(matches!(undo(&rewritten, &entry), Err(Error::AlreadyThere { .. })));

        let stale = file(&dir, "deadlines.toml", "pending = '''\n2026-12-02  Renew\n'''\n");
        std::fs::write(&stale.path, "pending = '''\n2026-12-02  Renew\n2027-01-31  File\n'''\n")
            .unwrap();
        assert!(matches!(
            mark(&stale, &stale.reminders[0], How::Done, false, &at("2026-11-06T09:00")),
            Err(Error::Changed { .. })
        ));
        assert!(Record::of(&stale.path).entries.is_empty(), "the record rolled back");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
