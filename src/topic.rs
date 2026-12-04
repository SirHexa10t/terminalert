//! A topic's file: its settings and its table of reminders, read — every problem in it placed on
//! its line, and the rest still read — and edited, when a reminder is taken out of the table or
//! put back, a setting is set or written at its default, or annotations are written after the
//! reminders and the settings.
//!
//! An edit changes the table's lines and nothing else, byte for byte: the table must be between
//! `'''` marks, whose text in the file is exactly the value read. Setting a setting changes its
//! value — and the annotation after it, or a comment that says the value it had — or the line it
//! is commented out on, and nothing else. Either way the file must be as it was read when the edit is written, or
//! the edit is refused rather than lose what changed.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use toml::Spanned;

use crate::error::{Error, Result};
use crate::row::{self, Comment};
use crate::settings::{self, Key, Settings, Written};
use crate::timing::Timing;
use crate::words;

/// A topic: its file, read.
#[derive(Debug, Clone)]
pub struct Topic {
    /// Its name: its file's, without the suffix — `bills` for `bills.toml`.
    pub name: String,
    /// Its file.
    pub path: PathBuf,
    /// Its settings, the defaults filling in what the file leaves out.
    pub settings: Settings,
    /// Its reminders, in the order the file writes them — every one that could be read.
    pub reminders: Vec<Reminder>,
    /// What is wrong in the file, each where it is.
    pub problems: Vec<Problem>,
    /// The file as read: what an edit starts from, and checks the file against.
    text: String,
    /// Where the table's text is in the file — when it is between `'''` marks.
    table: Option<Range<usize>>,
}

/// A reminder: one row of a topic's table.
#[derive(Debug, Clone)]
pub struct Reminder {
    /// When it is due.
    pub timing: Timing,
    /// What it is — its Reminder column.
    pub what: String,
    /// Its note: what follows its `#`.
    pub note: Option<String>,
    /// Its line in the file, from 1.
    pub line: usize,
    /// Its line as written: what is kept of it when it is taken out, to put back.
    pub row: String,
}

/// Something wrong in a topic's file, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Its line, from 1 — none where the file as a whole is at fault.
    pub line: Option<usize>,
    /// What is wrong, said to the writer.
    pub message: String,
}

/// How many annotations an edit writes: on lines with no comment, over annotations that said
/// other words, and over notes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Noted {
    /// Written on a line that had no comment.
    pub new: usize,
    /// Written over an annotation that said other words — or a note that said these, as annotate
    /// wrote them before annotations had a mark of their own.
    pub refreshed: usize,
    /// Written over a note of the user's.
    pub replaced: usize,
}

impl Noted {
    /// Every annotation written.
    pub fn count(self) -> usize {
        self.new + self.refreshed + self.replaced
    }

    /// Whether annotating a line with `words` writes over its `comment` — counted, when it does.
    /// It does where there's none, and over an annotation of other words; over a note that says
    /// the words, which it marks as the annotation it is; and over any other note only to
    /// `replace` it.
    fn writes(&mut self, comment: Option<Comment>, words: &str, replace: bool) -> bool {
        let counted = match comment {
            None => &mut self.new,
            Some(comment) if comment.annotation && comment.text == words => return false,
            Some(comment) if comment.annotation || comment.text == words => &mut self.refreshed,
            Some(_) if replace => &mut self.replaced,
            Some(_) => return false,
        };
        *counted += 1;
        true
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl Topic {
    /// The topic whose file is `path`.
    pub fn read(path: &Path) -> Result<Topic> {
        let text = std::fs::read_to_string(path)
            .map_err(|source| Error::Read { path: path.to_owned(), source })?;
        Ok(Topic::parse(path, text))
    }

    /// The topic `text` writes, as the file at `path`.
    pub fn parse(path: &Path, text: String) -> Topic {
        let name =
            path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let mut topic = Topic {
            name,
            path: path.to_owned(),
            settings: settings::defaults().clone(),
            reminders: Vec::new(),
            problems: Vec::new(),
            text,
            table: None,
        };
        let written: Written = match toml::from_str(&topic.text) {
            Ok(written) => written,
            Err(why) => {
                let line = why.span().map(|span| line_of(&topic.text, span.start));
                topic.problems.push(Problem { line, message: why.message().trim().to_owned() });
                return topic;
            }
        };
        let (settings, missets) = written.settings(settings::defaults());
        topic.settings = settings;
        for (span, message) in missets {
            topic.problems.push(Problem { line: Some(line_of(&topic.text, span.start)), message });
        }
        if let Some(pending) = &written.pending {
            topic.read_table(pending);
        }
        topic
    }

    /// Read the table's rows into reminders, each row that can't be one into a problem.
    fn read_table(&mut self, pending: &Spanned<String>) {
        let (table, first_line) = locate(&self.text, pending);
        self.table = table;
        for (index, line) in pending.get_ref().lines().enumerate() {
            let number = first_line + index;
            let Some(row) = row::split(line) else { continue };
            let mut problem = |message: String| {
                self.problems.push(Problem { line: Some(number), message });
            };
            let [timing, what] = row.columns[..] else {
                problem(columns_wrong(row.columns.len()));
                continue;
            };
            let timing = match Timing::parse(timing, self.settings.recurring) {
                Ok(timing) => timing,
                Err(why) => {
                    problem(why);
                    continue;
                }
            };
            if let Some(first) = self.reminders.iter().find(|reminder| reminder.what == what) {
                problem(format!(
                    "`{what}` is on line {} too: a reminder can be in its file once",
                    first.line
                ));
                continue;
            }
            self.reminders.push(Reminder {
                timing,
                what: what.to_owned(),
                note: row.comment.and_then(Comment::note).map(str::to_owned),
                line: number,
                row: line.to_owned(),
            });
        }
    }

    /// The file's text with `reminder`'s line taken out of the table.
    pub fn without(&self, reminder: &Reminder) -> Result<String> {
        let table = self.table.clone().ok_or_else(|| self.not_editable())?;
        let row = self.row_at(reminder, &table)?;
        Ok(format!("{}{}", &self.text[..row.start], &self.text[row.end..]))
    }

    /// Where `reminder`'s row is in the `table`, its line break included — checked to be the row
    /// read. A table's first or last line may share its line in the file with the `'''` marks.
    fn row_at(&self, reminder: &Reminder, table: &Range<usize>) -> Result<Range<usize>> {
        let changed = || Error::Changed { path: self.path.clone() };
        let line = line_range(&self.text, reminder.line).ok_or_else(changed)?;
        let row = line.start.max(table.start)..line.end.min(table.end);
        if row.start > row.end
            || self.text[row.clone()].trim_end_matches(['\n', '\r']) != reminder.row
        {
            return Err(changed());
        }
        Ok(row)
    }

    /// The file's text with `row` put back, at the end of the table.
    pub fn with(&self, row: &str) -> Result<String> {
        let table = self.table.clone().ok_or_else(|| self.not_editable())?;
        let content = &self.text[table.clone()];
        let added = if content.is_empty() || content.ends_with('\n') {
            format!("{row}\n")
        } else {
            format!("\n{row}")
        };
        Ok(format!("{}{added}{}", &self.text[..table.end], &self.text[table.end..]))
    }

    /// The file's text with an annotation written after each reminder `words` has one for — `1st
    /// Rent  #: monthly, on the 1st` — and how many were written: where its row has no comment, or
    /// an annotation of other words; over a note only as [`Noted::writes`] tells. They line up:
    /// past the longest row they're written after, and as far as the comments the table has —
    /// while a row parted by tabs, whose columns can't be counted, takes a tab before its own.
    /// Nothing else changes.
    pub fn with_notes(
        &self,
        words: impl Fn(&Reminder) -> Option<String>,
        replace: bool,
    ) -> Result<(String, Noted)> {
        let mut noted = Noted::default();
        let mut noting = Vec::new();
        for reminder in &self.reminders {
            let Some(words) = words(reminder) else { continue };
            let comment = row::split(&reminder.row).and_then(|row| row.comment);
            if noted.writes(comment, &words, replace) {
                noting.push((reminder, comment.map(|comment| comment.at), words));
            }
        }
        if noting.is_empty() {
            return Ok((self.text.clone(), noted));
        }
        let table = self.table.clone().ok_or_else(|| self.not_editable())?;
        let mut notes = Vec::new();
        for (reminder, comment_at, words) in noting {
            let row = self.row_at(reminder, &table)?;
            let says = reminder.row[..comment_at.unwrap_or(reminder.row.len())].trim_end();
            let end = row.start + reminder.row.len();
            notes.push((NotePlace { after: row.start + says.len(), end }, words));
        }
        let mut line_start = table.start;
        let mut commented = Vec::new();
        for line in self.text[table.clone()].split_inclusive('\n') {
            let row = row::split(line.trim_end_matches(['\n', '\r']));
            commented.extend(row.and_then(|row| row.comment).map(|it| line_start + it.at));
            line_start += line.len();
        }
        Ok((with_notes_at(&self.text, &notes, &commented), noted))
    }

    /// The file's text with an annotation written after each setting it writes — what `words` says
    /// of it: `urgency = 4  #: pressing` — and how many were written, where [`Noted::writes`] tells,
    /// as after a reminder ([`Topic::with_notes`]). They line up past the longest setting they're
    /// written after, and as far as the settings' comments are.
    pub fn with_setting_notes(
        &self,
        words: impl Fn(Key) -> String,
        replace: bool,
    ) -> Result<(String, Noted)> {
        let written = self.written()?;
        let mut noted = Noted::default();
        let (mut notes, mut commented) = (Vec::new(), Vec::new());
        // Every key, in the template's order.
        for (key, _) in self.settings.values() {
            let Some(value) = written.value_at(key) else { continue };
            let (end, hash) = after_value(&self.text, value.end);
            let comment = hash.map(|at| Comment::read(&self.text[at..end], at));
            let words = words(key);
            commented.extend(hash);
            if noted.writes(comment, &words, replace) {
                notes.push((NotePlace { after: value.end, end }, words));
            }
        }
        Ok((with_notes_at(&self.text, &notes, &commented), noted))
    }

    /// Whether its settings can be set in its file — if not, the error setting one would meet: they
    /// are found in its text, which must read as TOML for that.
    pub fn check_settable(&self) -> Result<()> {
        self.written().map(|_| ())
    }

    /// The file's text with its settings as `wanted`. Each that differs from what it reads is
    /// written over its value, where the file writes one; else on the line that has it commented
    /// out — `# notice = "1 day"`, as a new topic's file has each — taken out of its comment; else
    /// on a line of its own, after the last setting the file writes, or before its table. The
    /// annotation after a value — or a comment saying what `words` say of the value it had — then
    /// says what they say of the value set: `urgency = 4  # pressing`, set to 5, says `# ASAP`.
    /// Nothing else changes: any other comment stays, and the rest of the file byte for byte.
    pub fn with_settings(
        &self,
        wanted: &Settings,
        words: impl Fn(Key, &Settings) -> String,
    ) -> Result<String> {
        let written = self.written()?;
        let changes = wanted.differing_from(&self.settings);
        let mut edits = self.setting_edits(&written, &changes);
        for (key, _) in &changes {
            let Some(value) = written.value_at(*key) else { continue };
            let (end, Some(hash)) = after_value(&self.text, value.end) else { continue };
            let comment = Comment::read(&self.text[hash..end], hash);
            if comment.annotation || comment.text == words(*key, &self.settings) {
                let mark = if comment.annotation { words::ANNOTATION } else { "#" };
                edits.push((hash..end, format!("{mark} {}", words(*key, wanted))));
            }
        }
        Ok(edited(&self.text, edits))
    }

    /// The file's text with each setting it doesn't write — a wrong value is written — at its
    /// default, as [`Topic::with_settings`] writes a setting; and how many.
    pub fn with_defaults(&self) -> Result<(String, usize)> {
        let written = self.written()?;
        let missing: Vec<(Key, String)> = settings::defaults()
            .values()
            .into_iter()
            .filter(|(key, _)| written.value_at(*key).is_none())
            .collect();
        let edits = self.setting_edits(&written, &missing);
        Ok((edited(&self.text, edits), missing.len()))
    }

    /// The edits writing `values` — each a setting's key, and its value as TOML — into the file
    /// `written` reads: over the setting's value, where it writes one; else on the line that has it
    /// commented out, out of its comment; else on a line of its own, after the last setting the
    /// file writes, or before its table.
    fn setting_edits(&self, written: &Written, values: &[(Key, String)]) -> Vec<Edit> {
        let table = written.pending.as_ref().map(Spanned::span);
        let newline = if self.text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut edits = Vec::new();
        let mut added = String::new();
        for (key, value) in values {
            if let Some(at) = written.value_at(*key) {
                edits.push((at, value.clone()));
            } else if let Some(edit) = commented_out(&self.text, key.name(), value, table.as_ref())
            {
                edits.push(edit);
            } else {
                added.push_str(&format!("{} = {value}{newline}", key.name()));
            }
        }
        if !added.is_empty() {
            let at = new_settings_at(&self.text, written.settings_end(), table.as_ref());
            if at == self.text.len() && !self.text.is_empty() && !self.text.ends_with('\n') {
                added.insert_str(0, newline);
            }
            edits.push((at..at, added));
        }
        edits
    }

    /// The file's settings and table as it writes them, each where it is.
    fn written(&self) -> Result<Written> {
        toml::from_str(&self.text)
            .map_err(|_| Error::SettingsUnreadable { path: self.path.clone() })
    }

    /// Write `new` over the file — once it is checked to be as it was read: an edit made to it
    /// since would be lost. Written in place, so a file that is a link stays one.
    pub fn write(&self, new: &str) -> Result<()> {
        let now = std::fs::read_to_string(&self.path)
            .map_err(|source| Error::Read { path: self.path.clone(), source })?;
        if now != self.text {
            return Err(Error::Changed { path: self.path.clone() });
        }
        std::fs::write(&self.path, new)
            .map_err(|source| Error::Write { path: self.path.clone(), source })
    }

    /// Whether it is a yearly cycle — birthdays, memorials, holidays, anniversaries — whose alerts
    /// count the years since each date written with its year: its reminders recur and lapse
    /// (`recurring`, not `sticky`), each on one day a year, and none is written with a date still
    /// ahead of `today`.
    pub fn is_yearly_cycle(&self, today: Date) -> bool {
        let looks_back =
            |reminder: &Reminder| reminder.timing.since().is_none_or(|since| since <= today);
        self.settings.recurring
            && !self.settings.sticky
            && self.reminders.iter().all(|reminder| reminder.timing.is_once_a_year())
            && self.reminders.iter().all(looks_back)
    }

    /// Whether a reminder named `what` is in the file.
    pub fn reminder(&self, what: &str) -> Option<&Reminder> {
        self.reminders.iter().find(|reminder| reminder.what == what)
    }

    /// Its file's name: `bills.toml`.
    pub fn file_name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    fn not_editable(&self) -> Error {
        Error::NotEditable { path: self.path.clone() }
    }
}

/// An edit of a file's text: the text in the range, replaced.
type Edit = (Range<usize>, String);

/// `text` with each of `edits` made — from the end back, so each edit's place is still where it was
/// read; at one place, what is written over goes before what is put in.
fn edited(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|(at, _)| std::cmp::Reverse((at.start, at.end)));
    let mut text = text.to_owned();
    for (at, with) in edits {
        text.replace_range(at, &with);
    }
    text
}

/// Where a note goes on a line: after what the line says, which ends at `after` — its row, or its
/// setting's value — over the rest of the line, to `end`: spaces, or the note it replaces.
struct NotePlace {
    after: usize,
    end: usize,
}

/// `text` with each of `notes` written in its place as an annotation — `  #: words` — lined up:
/// past the longest line they're written on, and as far as the comments already there, whose `#`s
/// are at `commented`. Columns count from the start of their line in the file, which a table's
/// first row may share with its `'''` marks; a line parted by tabs, whose columns can't be counted,
/// takes a tab before its annotation.
fn with_notes_at(text: &str, notes: &[(NotePlace, String)], commented: &[usize]) -> String {
    let column = |at: usize| {
        let line = &text[text[..at].rfind('\n').map_or(0, |newline| newline + 1)..at];
        (!line.contains('\t')).then(|| line.chars().count())
    };
    let past_lines =
        notes.iter().filter_map(|(place, _)| column(place.after).map(|width| width + 2));
    let aligned =
        past_lines.chain(commented.iter().filter_map(|&at| column(at))).max().unwrap_or(0);
    let edits = notes.iter().map(|(place, words)| {
        let gap = column(place.after).map_or("\t".to_owned(), |width| " ".repeat(aligned - width));
        (place.after..place.end, format!("{gap}{} {words}", words::ANNOTATION))
    });
    edited(text, edits.collect())
}

/// The rest of the line a setting's value ends on, at `value_end`: where the line ends, before its
/// break — and where a comment on it starts, its `#`, if one does.
fn after_value(text: &str, value_end: usize) -> (usize, Option<usize>) {
    let mut end = text[value_end..].find('\n').map_or(text.len(), |newline| value_end + newline);
    if end > value_end && text[..end].ends_with('\r') {
        end -= 1;
    }
    (end, text[value_end..end].find('#').map(|hash| value_end + hash))
}

/// What a row with the wrong number of columns is told.
fn columns_wrong(count: usize) -> String {
    if count == 1 {
        "one column where there are two: put two spaces (or a tab) between the timing and the reminder — `-` first, for a reminder with no timing".to_owned()
    } else {
        format!(
            "{count} columns where there are two, the timing and the reminder: inside a column, keep to single spaces — and start a note with `#`"
        )
    }
}

/// Where the table's text sits in the file — only for a table between `'''` marks, whose text in
/// the file is exactly its value — and the line its first line is on.
fn locate(text: &str, pending: &Spanned<String>) -> (Option<Range<usize>>, usize) {
    let span = pending.span();
    let raw = &text[span.clone()];
    let delimiter = if raw.starts_with("'''") || raw.starts_with("\"\"\"") { 3 } else { 1 };
    let mut start = span.start + delimiter;
    for newline in ["\r\n", "\n"] {
        if delimiter == 3 && text[start..].starts_with(newline) {
            start += newline.len();
            break;
        }
    }
    let literal = raw.starts_with("'''") && span.end - 3 >= start;
    let table = literal
        .then(|| start..span.end - 3)
        .filter(|range| text[range.clone()] == **pending.get_ref());
    (table, line_of(text, start))
}

/// The line of `text` that has the setting `key` commented out — `# notice = "1 day"` — outside
/// the `table`, and that line with `value` set, out of its comment: what follows the value, a
/// comment, stays.
fn commented_out(
    text: &str,
    key: &str,
    value: &str,
    table: Option<&Range<usize>>,
) -> Option<(Range<usize>, String)> {
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let at = start..start + line.trim_end_matches(['\n', '\r']).len();
        start += line.len();
        if table.is_some_and(|table| table.contains(&at.start)) {
            continue;
        }
        let Some(setting) = text[at.clone()].trim_start().strip_prefix('#').map(str::trim_start)
        else {
            continue;
        };
        let Ok(set) = toml::from_str::<BTreeMap<String, Spanned<toml::Value>>>(setting) else {
            continue;
        };
        if set.len() == 1
            && let Some(was) = set.get(key)
        {
            let was = was.span();
            return Some((at, format!("{}{value}{}", &setting[..was.start], &setting[was.end..])));
        }
    }
    None
}

/// Where a setting the file doesn't write yet goes, on a line of its own: after the line of the
/// last setting it writes, which ends at `settings_end`; else before the `table`'s line; else at
/// the end.
fn new_settings_at(text: &str, settings_end: Option<usize>, table: Option<&Range<usize>>) -> usize {
    match (settings_end, table) {
        (Some(end), _) => text[end..].find('\n').map_or(text.len(), |at| end + at + 1),
        (None, Some(table)) => text[..table.start].rfind('\n').map_or(0, |at| at + 1),
        (None, None) => text.len(),
    }
}

/// The line `offset` is on, from 1.
fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].bytes().filter(|&byte| byte == b'\n').count() + 1
}

/// Where line `number` (from 1) is in `text`, its line break included.
fn line_range(text: &str, number: usize) -> Option<Range<usize>> {
    let mut start = 0;
    for _ in 1..number {
        start += text[start..].find('\n')? + 1;
    }
    let end = text[start..].find('\n').map_or(text.len(), |at| start + at + 1);
    (start < text.len()).then_some(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Topic {
        Topic::parse(Path::new("/reminders/bills.toml"), text.to_owned())
    }

    fn problems(topic: &Topic) -> Vec<String> {
        topic.problems.iter().map(ToString::to_string).collect()
    }

    /// The template reads as a topic of its own, with no problem: it doubles as the reader's
    /// test, as sequencer's reference does.
    #[test]
    fn the_template_reads_cleanly() {
        let template = parsed(settings::TEMPLATE);
        assert_eq!(problems(&template), Vec::<String>::new());
        let whats: Vec<&str> =
            template.reminders.iter().map(|reminder| reminder.what.as_str()).collect();
        assert_eq!(whats, ["Dentist", "Dana's school play", "Fix the squeaky door"]);
        assert_eq!(template.reminders[0].note.as_deref(), Some("bring the X-rays"));
    }

    /// A topic is named by its file; its reminders keep the file's order and their lines.
    #[test]
    fn a_topic_is_its_file_s_name_and_rows() {
        let topic = parsed(
            "recurring = true\n\npending = '''\n# Timing  Reminder\n* * 1 * *  Rent\n\nlast  Power  # by the 25th\n'''\n",
        );
        assert_eq!(topic.name, "bills");
        let rows: Vec<(usize, &str)> = topic
            .reminders
            .iter()
            .map(|reminder| (reminder.line, reminder.what.as_str()))
            .collect();
        assert_eq!(rows, [(5, "Rent"), (7, "Power")]);
        assert_eq!(topic.reminders[1].row, "last  Power  # by the 25th");
    }

    /// Every problem is reported on its line, and the rows around it are still read.
    #[test]
    fn problems_are_placed_and_the_rest_still_read() {
        let topic = parsed(concat!(
            "recurring = true\n",
            "urgency = 7\n",
            "pending = '''\n",
            "04-12 Dana\n",
            "* * 1 * *  Rent  monthly\n",
            "-  Fix the door\n",
            "11-03  Grandpa\n",
            "11-04  Grandpa\n",
            "'''\n",
        ));
        assert_eq!(
            problems(&topic),
            [
                "line 2: urgency 7 isn't one: it's 1 (whenever) to 5 (ASAP)",
                "line 4: one column where there are two: put two spaces (or a tab) between the timing and the reminder — `-` first, for a reminder with no timing",
                "line 5: 3 columns where there are two, the timing and the reminder: inside a column, keep to single spaces — and start a note with `#`",
                "line 6: `-` (no timing) is for to-do files: in a recurring file, a reminder needs a timing to come back by",
                "line 8: `Grandpa` is on line 7 too: a reminder can be in its file once",
            ]
        );
        assert_eq!(topic.reminders.len(), 1, "Grandpa, once");
    }

    /// A yearly cycle recurs and lapses, each reminder on one day a year, nothing written ahead of
    /// today — a file it holds of anything else, or anything still to come, is not one.
    #[test]
    fn a_yearly_cycle_recurs_lapses_and_looks_back() {
        let today = jiff::civil::date(2026, 11, 10);
        let file =
            |settings: &str, rows: &str| parsed(&format!("{settings}pending = '''\n{rows}'''\n"));
        let birthdays = "1990-11-15  Dana\n1955-11-10  Grandpa\n11-15  Noa\n";
        let with = |row: &str| format!("{birthdays}{row}\n");
        assert!(file("recurring = true\n", birthdays).is_yearly_cycle(today));
        assert!(
            file("recurring = true\n", &with("2026-11-10  Born today")).is_yearly_cycle(today),
            "today isn't ahead"
        );
        assert!(
            file("recurring = true\n", &with("* * 1 5 *  May Day")).is_yearly_cycle(today),
            "cron, one day a year"
        );
        assert!(
            !file("recurring = true\nsticky = true\n", birthdays).is_yearly_cycle(today),
            "sticky: things to do"
        );
        assert!(
            !file("recurring = true\n", &with("mon  Trash")).is_yearly_cycle(today),
            "a weekly one"
        );
        assert!(
            !file("recurring = true\n", &with("2027-06-01  Wedding")).is_yearly_cycle(today),
            "a year ahead"
        );
        assert!(
            !file("recurring = true\n", &with("2026-12-25  Party")).is_yearly_cycle(today),
            "a date ahead"
        );
        assert!(!file("", "2026-11-20  Dentist\n").is_yearly_cycle(today), "a to-do list");
    }

    /// A file that isn't TOML, or writes a key that isn't one, says so — and reads as no reminders.
    #[test]
    fn a_broken_file_says_where() {
        let topic = parsed("recurring = true\nstiky = true\n");
        assert_eq!(topic.problems.len(), 1);
        assert_eq!(topic.problems[0].line, Some(2));
        assert!(topic.problems[0].message.contains("stiky"), "{:?}", topic.problems);
        let topic = parsed("pending = '''\n-  never closed\n");
        assert_eq!(topic.problems.len(), 1, "{:?}", topic.problems);
        assert!(topic.reminders.is_empty());
    }

    /// What the tests say of a setting: urgency's word — `pressing` — and any other's value.
    fn said(key: Key, settings: &Settings) -> String {
        match key {
            Key::Urgency => settings.urgency.word().to_owned(),
            _ => settings.values().into_iter().find(|(each, _)| *each == key).unwrap().1,
        }
    }

    /// The settings of a bills file, all but one changed.
    fn changed(topic: &Topic, notice: &str, urgency: i64) -> Settings {
        Settings {
            notice: settings::notice(notice).unwrap(),
            urgency: settings::Urgency::new(urgency).unwrap(),
            ..topic.settings.clone()
        }
    }

    /// A setting the file writes is set over its value — a comment after it that says the value it
    /// had then says the value set; any other stays — and nothing else in the file changes; the
    /// result reads as the settings asked for.
    #[test]
    fn a_setting_is_set_over_its_value() {
        let text = "# Bills\n\nrecurring = true\nnotice = \"5 days\"  # the bank's\nsticky = true  # till paid\nurgency = 4      #pressing \n\npending = '''\n1st  Rent\n'''\n";
        let topic = parsed(text);
        let wanted = changed(&topic, "2 weeks", 5);
        let set = topic.with_settings(&wanted, said).unwrap();
        assert_eq!(
            set,
            "# Bills\n\nrecurring = true\nnotice = \"2 weeks\"  # the bank's\nsticky = true  # till paid\nurgency = 5      # ASAP\n\npending = '''\n1st  Rent\n'''\n"
        );
        let read = parsed(&set);
        assert!(read.problems.is_empty(), "{:?}", read.problems);
        assert!(read.settings.differing_from(&wanted).is_empty());
        assert_eq!(read.reminders.len(), 1);
    }

    /// A setting the file has commented out is set on that line, out of its comment — never on
    /// one in the table; one it has nowhere goes on a line of its own: after the settings the
    /// file writes, else before its table, else at its end.
    #[test]
    fn a_setting_the_file_lacks_is_uncommented_or_added() {
        let text = "# car.toml\n# recurring = false   # true: they repeat\n#notice = \"1 day\"\n\npending = '''\n# urgency = 3\n'''\n";
        let topic = parsed(text);
        let wanted = Settings { recurring: true, ..changed(&topic, "3 days", 4) };
        assert_eq!(
            topic.with_settings(&wanted, said).unwrap(),
            "# car.toml\nrecurring = true   # true: they repeat\nnotice = \"3 days\"\n\nurgency = 4\npending = '''\n# urgency = 3\n'''\n"
        );
        let sticky = |text: &str| {
            let topic = parsed(text);
            topic.with_settings(&Settings { sticky: true, ..topic.settings.clone() }, said).unwrap()
        };
        assert_eq!(
            sticky("urgency = 1   # whenever\n\npending = '''\n-  Fix\n'''\n"),
            "urgency = 1   # whenever\nsticky = true\n\npending = '''\n-  Fix\n'''\n",
            "after the settings it writes"
        );
        assert_eq!(sticky(""), "sticky = true\n");
        assert_eq!(sticky("# no table"), "# no table\nsticky = true\n", "at its end, on a line");
        assert_eq!(
            sticky("pending = \"\"\"\n-  Fix\n\"\"\"\n"),
            "sticky = true\npending = \"\"\"\n-  Fix\n\"\"\"\n",
            "whatever marks the table, it isn't touched"
        );
    }

    /// A file with Windows line ends keeps them, on the lines set and the lines added alike — and
    /// a setting's annotation, of whatever words, says the value set.
    #[test]
    fn a_setting_keeps_the_file_s_line_ends() {
        let topic = parsed(
            "# sticky = false\r\nurgency = 1  #: soon\r\n\r\npending = '''\r\n-  Fix\r\n'''\r\n",
        );
        let wanted = Settings {
            sticky: true,
            recurring: true,
            urgency: settings::Urgency::new(2).unwrap(),
            ..topic.settings.clone()
        };
        assert_eq!(
            topic.with_settings(&wanted, said).unwrap(),
            "sticky = true\r\nurgency = 2  #: can-wait\r\nrecurring = true\r\n\r\npending = '''\r\n-  Fix\r\n'''\r\n"
        );
    }

    /// Each setting the file doesn't write is written at its default — out of its comment where
    /// it's commented out, else after the settings it writes — a wrong value counting as written;
    /// a file writing every one is as it was.
    #[test]
    fn the_settings_a_file_leaves_out_are_written_at_their_defaults() {
        let topic =
            parsed("# Bills\n# sticky = true   # till paid\nurgency = 9\npending = '''\n'''\n");
        assert_eq!(
            topic.with_defaults().unwrap(),
            (
                "# Bills\nsticky = false   # till paid\nurgency = 9\nrecurring = false\nnotice = \"1 day\"\npending = '''\n'''\n"
                    .to_owned(),
                3
            )
        );
        let full = parsed(&topic.with_defaults().unwrap().0);
        assert_eq!(full.with_defaults().unwrap(), (full.text.clone(), 0));
        let broken = parsed("recurring = \n");
        assert!(matches!(broken.with_defaults(), Err(Error::SettingsUnreadable { .. })));
    }

    /// Each setting the file writes gets an annotation, what the words say of it, after its value —
    /// lined up past the longest setting annotated and as far as the settings' comments are; a
    /// setting with a note keeps it. Its line's end, and the rest of the file, stay byte for byte;
    /// annotated, there's nothing more to write.
    #[test]
    fn settings_are_annotated_after_their_values_lined_up() {
        let topic = parsed(concat!(
            "# Bills: settings, then reminders\r\n",
            "recurring = true\r\n",
            "notice = \"5 days\"   \r\n",
            "sticky = true    # till paid\r\n",
            "\r\n",
            "pending = '''\r\n",
            "1st  Rent\r\n",
            "'''\r\n",
            "urgency = 4\r\n",
        ));
        let (text, noted) =
            topic.with_setting_notes(|key| said(key, &topic.settings), false).unwrap();
        assert_eq!(
            text,
            concat!(
                "# Bills: settings, then reminders\r\n",
                "recurring = true   #: true\r\n",
                "notice = \"5 days\"  #: \"5 days\"\r\n",
                "sticky = true    # till paid\r\n",
                "\r\n",
                "pending = '''\r\n",
                "1st  Rent\r\n",
                "'''\r\n",
                "urgency = 4        #: pressing\r\n",
            )
        );
        assert_eq!(noted, Noted { new: 3, refreshed: 0, replaced: 0 });
        let again = parsed(&text);
        assert_eq!(
            again.with_setting_notes(|key| said(key, &again.settings), false).unwrap(),
            (text, Noted::default())
        );
        let broken = parsed("recurring = \n");
        assert!(matches!(
            broken.with_setting_notes(|_| String::new(), false),
            Err(Error::SettingsUnreadable { .. })
        ));
    }

    /// An annotation of other words is refreshed, and a note saying the words becomes the
    /// annotation it is; a note saying anything else — an empty one too — is written over only to
    /// replace it.
    #[test]
    fn settings_annotations_are_refreshed_and_notes_replaced_only_when_asked() {
        let text = "recurring = true # yes\nsticky = true  #\nnotice = \"5 days\"  #: \"1 day\"\nurgency = 4        #  pressing\n";
        let topic = parsed(text);
        let words = |key| said(key, &topic.settings);
        let (kept, noted) = topic.with_setting_notes(words, false).unwrap();
        assert_eq!(
            kept,
            "recurring = true # yes\nsticky = true  #\nnotice = \"5 days\"  #: \"5 days\"\nurgency = 4        #: pressing\n"
        );
        assert_eq!(noted, Noted { new: 0, refreshed: 2, replaced: 0 });
        let (replaced, noted) = topic.with_setting_notes(words, true).unwrap();
        assert_eq!(
            replaced,
            "recurring = true   #: true\nsticky = true      #: true\nnotice = \"5 days\"  #: \"5 days\"\nurgency = 4        #: pressing\n"
        );
        assert_eq!(noted, Noted { new: 0, refreshed: 2, replaced: 2 });
    }

    /// Each reminder its words give an annotation gets one, after its row — lined up past the
    /// longest row annotated and as far as the comments the table has; a row parted by tabs takes
    /// a tab before its own. A row with a note, an empty `#` too, and a reminder the words give
    /// none, keep their rows; everything else stays byte for byte.
    #[test]
    fn reminders_are_annotated_after_their_rows_lined_up() {
        let topic = parsed(concat!(
            "recurring = true\n",
            "pending = '''\n",
            "# Timing          Reminder\n",
            "1st               Rent\n",
            "last              Electricity    # 5% off\n",
            "mon\tTrash\n",
            "20th  Gym  #\n",
            "* * 9 2-12/2 *    Water\n",
            "15th  Skip\n",
            "'''\n",
        ));
        let words =
            |reminder: &Reminder| (reminder.what != "Skip").then(|| reminder.what.to_lowercase());
        assert_eq!(
            topic.with_notes(words, false).unwrap(),
            (
                concat!(
                    "recurring = true\n",
                    "pending = '''\n",
                    "# Timing          Reminder\n",
                    "1st               Rent           #: rent\n",
                    "last              Electricity    # 5% off\n",
                    "mon\tTrash\t#: trash\n",
                    "20th  Gym  #\n",
                    "* * 9 2-12/2 *    Water          #: water\n",
                    "15th  Skip\n",
                    "'''\n",
                )
                .to_owned(),
                Noted { new: 3, refreshed: 0, replaced: 0 }
            )
        );
        let annotated = parsed(&topic.with_notes(words, false).unwrap().0);
        assert_eq!(annotated.reminders[0].note, None, "an annotation is no note");
        assert_eq!(annotated.reminders[1].note.as_deref(), Some("5% off"));
    }

    /// An annotation of other words is refreshed, and a note saying the words becomes the
    /// annotation it is — in line with the comments the table had; a note saying anything else,
    /// an empty one too, is written over only to replace it; a reminder the words give none keeps
    /// its row.
    #[test]
    fn annotations_are_refreshed_and_notes_replaced_only_when_asked() {
        let topic = parsed(concat!(
            "recurring = true\n",
            "pending = '''\n",
            "1st   Rent         #: weekly\n",
            "20th  Gym  #\n",
            "mon   Trash    # trash\n",
            "last\tPower\t# old\n",
            "15th  Skip  # mine\n",
            "'''\n",
        ));
        let words =
            |reminder: &Reminder| (reminder.what != "Skip").then(|| reminder.what.to_lowercase());
        let (kept, noted) = topic.with_notes(words, false).unwrap();
        assert_eq!(
            kept,
            concat!(
                "recurring = true\n",
                "pending = '''\n",
                "1st   Rent         #: rent\n",
                "20th  Gym  #\n",
                "mon   Trash        #: trash\n",
                "last\tPower\t# old\n",
                "15th  Skip  # mine\n",
                "'''\n",
            )
        );
        assert_eq!(noted, Noted { new: 0, refreshed: 2, replaced: 0 });
        let (replaced, noted) = topic.with_notes(words, true).unwrap();
        assert_eq!(
            replaced,
            concat!(
                "recurring = true\n",
                "pending = '''\n",
                "1st   Rent         #: rent\n",
                "20th  Gym          #: gym\n",
                "mon   Trash        #: trash\n",
                "last\tPower\t#: power\n",
                "15th  Skip  # mine\n",
                "'''\n",
            )
        );
        assert_eq!(noted, Noted { new: 0, refreshed: 2, replaced: 2 });
    }

    /// A table's line ends stay, and its first row — written on the `'''` line — counts that
    /// line's start toward its column.
    #[test]
    fn notes_keep_line_ends_and_count_from_the_line_s_start() {
        let topic = parsed("recurring = true\r\npending = '''1st  Rent\r\n20th  Gym\r\n'''\r\n");
        let (text, noted) =
            topic.with_notes(|reminder| Some(reminder.what.clone()), false).unwrap();
        assert_eq!(
            text,
            "recurring = true\r\npending = '''1st  Rent  #: Rent\r\n20th  Gym               #: Gym\r\n'''\r\n"
        );
        assert_eq!(noted.count(), 2);
    }

    /// With nothing to note, the text is as it was — whatever its table; something to note in a
    /// table that isn't between `'''` marks can't be written, and says so.
    #[test]
    fn notes_need_a_table_they_can_write_in() {
        let text = "recurring = true\npending = \"\"\"\n1st  Rent  # due\n\"\"\"\n";
        let topic = parsed(text);
        assert_eq!(
            topic.with_notes(|_| Some("x".into()), false).unwrap(),
            (text.to_owned(), Noted::default())
        );
        let unwritable = parsed("recurring = true\npending = \"\"\"\n1st  Rent\n\"\"\"\n");
        assert!(matches!(
            unwritable.with_notes(|_| Some("x".into()), false),
            Err(Error::NotEditable { .. })
        ));
    }

    /// Settings as the file has them change nothing; a file that doesn't read as TOML has no
    /// settings to set, and says so.
    #[test]
    fn settings_are_set_only_where_they_differ_and_can_be_found() {
        let text = "urgency = 9\npending = '''\n-  Fix\n'''\n";
        let topic = parsed(text);
        assert_eq!(
            topic.with_settings(&topic.settings, said).unwrap(),
            text,
            "a wrong value stays"
        );
        assert!(topic.check_settable().is_ok());
        let broken = parsed("recurring = \npending = '''\n'''\n");
        assert!(matches!(broken.check_settable(), Err(Error::SettingsUnreadable { .. })));
        let wanted = Settings { sticky: true, ..broken.settings.clone() };
        assert!(matches!(
            broken.with_settings(&wanted, said),
            Err(Error::SettingsUnreadable { .. })
        ));
    }

    /// Taking a reminder out changes its line and nothing else; putting it back adds it at the end.
    #[test]
    fn an_edit_changes_the_table_and_nothing_else() {
        let text = "# my chores\nurgency = 1   # whenever\n\npending = '''\n# Timing  Reminder\n-  Fix the door\n-  Paint   # blue\n'''\n# after\n";
        let topic = parsed(text);
        let out = topic.without(&topic.reminders[0]).unwrap();
        assert_eq!(out, text.replace("-  Fix the door\n", ""));
        assert_eq!(
            parsed(&out).with("-  Fix the door").unwrap(),
            text.replace("-  Fix the door\n", "")
                .replace("# blue\n'''", "# blue\n-  Fix the door\n'''")
        );
        let tight = parsed("pending = '''-  Paint'''\n");
        assert_eq!(tight.with("-  Fix").unwrap(), "pending = '''-  Paint\n-  Fix'''\n");
        assert_eq!(
            tight.without(&tight.reminders[0]).unwrap(),
            "pending = ''''''\n",
            "a one-line table too"
        );
    }

    /// A table between `"""` marks reads, but isn't edited: its text in the file isn't its value.
    #[test]
    fn only_a_literal_table_is_edited() {
        let topic = parsed("pending = \"\"\"\n-  Fix the door\n\"\"\"\n");
        assert_eq!(topic.reminders.len(), 1);
        assert!(matches!(topic.without(&topic.reminders[0]), Err(Error::NotEditable { .. })));
        assert!(matches!(topic.with("-  x"), Err(Error::NotEditable { .. })));
    }

    /// An edit isn't written over a file that changed since it was read.
    #[test]
    fn a_file_changed_meanwhile_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("terminalert_topic_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chores.toml");
        std::fs::write(&path, "pending = '''\n-  Fix the door\n'''\n").unwrap();
        let topic = Topic::read(&path).unwrap();
        let out = topic.without(&topic.reminders[0]).unwrap();
        std::fs::write(&path, "pending = '''\n-  Fix the door\n-  Added meanwhile\n'''\n").unwrap();
        assert!(matches!(topic.write(&out), Err(Error::Changed { .. })));
        assert!(std::fs::read_to_string(&path).unwrap().contains("Added meanwhile"));
        let topic = Topic::read(&path).unwrap();
        topic.write(&topic.without(&topic.reminders[0]).unwrap()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "pending = '''\n-  Added meanwhile\n'''\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
