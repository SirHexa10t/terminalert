//! The command line, as a library: all the `terminalert` binary is, and what a program embedding
//! terminalert — bashrs — reuses rather than restating the commands.
//!
//! Each command's arguments are a struct of their own, the folder among them ([`Folder`]), so a
//! program that lifts one command into a command of its own gets every option it takes, and can
//! hand it a folder of its own. [`Command::run`] does what a command says and returns the exit
//! status as a plain number. The commands' names are working names — each is its variant here.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use clap::{ArgGroup, Args, ColorChoice, Parser, Subcommand};
use jiff::Zoned;

use crate::done::{Entry, How, Record};
use crate::error::{Error, Result};
use crate::render::{self, Colors};
use crate::settings::{self, Settings, Urgency};
use crate::topic::{Reminder, Topic};
use crate::{due, folder, marking, words};

/// Reminders for the terminal: what is due in your files of reminders — half calendar, half to-do
/// list.
///
/// `terminalert` alone is `terminalert show`.
#[derive(Parser, Debug)]
#[command(name = "terminalert", version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
    #[command(flatten)]
    pub folder: Folder,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Print what is due: the reminders coming up and due today, and how many are pending.
    Show(ShowArgs),
    /// Mark reminders done or skipped: picked in a form — where the latest missed to-dos can be
    /// set right too — or named.
    Mark(MarkArgs),
    /// What was marked — done, skipped, handled or postponed — and undoing it: on a terminal, a
    /// form of each topic's marks, ticked to undo; otherwise, the list; with --undo, one by name.
    Done(DoneArgs),
    /// Every reminder by when it comes next — overdue, today, within 3 days, 1 week, 1 month, 3
    /// months, 1 year, later; the chores anytime; the to-dos whose dates went by unmarked, missed
    /// — then every problem in the files. With --words, each topic spelled out instead: each
    /// timing in words, with its next dates.
    Schedule(TopicsArgs),
    /// Set a topic's settings in a form, then open its file in your editor: picked from a menu,
    /// or named — or a new topic, made from the template. Its problems are told after. Off a
    /// terminal, a named topic opens straight in the editor.
    Edit(EditArgs),
    /// Write each setting's value and each reminder's timing in words after it, as an annotation
    /// — `urgency = 4  #: pressing`, `1st  Rent  #: monthly, on the 1st` — where its line has no
    /// comment yet, and keep the annotations there are current; "(default)" first for a setting
    /// at its default. Unlike a `#` note, an annotation never shows in alerts. Chores, with no
    /// timing, are left as they are.
    Annotate(AnnotateArgs),
}

/// Where the reminder files are.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct Folder {
    /// The folder of reminder files [default: $TERMINALERT_CONFIG_DIR, else
    /// $XDG_CONFIG_HOME/terminalert, else ~/.config/terminalert].
    #[arg(long, value_name = "DIR")]
    pub folder: Option<PathBuf>,
}

impl Folder {
    /// The folder: the one handed over, or the default.
    pub fn path(&self) -> Result<PathBuf> {
        self.folder.clone().map_or_else(folder::default_folder, Ok)
    }
}

/// When the output is coloured — `--color`, as `ls`, `grep` and `git` take it.
#[derive(Args, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Color {
    /// When to colour the output: `auto` — printing to a terminal, unless NO_COLOR is set —
    /// `always` (for a program that captures it to print it on), or `never`.
    #[arg(long, value_enum, value_name = "WHEN", default_value_t = ColorChoice::Auto)]
    pub color: ColorChoice,
}

impl Color {
    /// The colours to print in, as asked.
    fn colors(self) -> Colors {
        let auto = || std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
        match self.color {
            ColorChoice::Always => Colors::Ansi,
            ColorChoice::Auto if auto() => Colors::Ansi,
            ColorChoice::Auto | ColorChoice::Never => Colors::Plain,
        }
    }
}

/// What `show` takes.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct ShowArgs {
    /// Say nothing when nothing is due — as a shell's start wants it. Asked without it, `show`
    /// says how far ahead it looked.
    #[arg(long)]
    pub quiet: bool,
    #[command(flatten)]
    pub color: Color,
    #[command(flatten)]
    pub folder: Folder,
}

/// What `schedule` takes.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct TopicsArgs {
    /// Only these topics — a file's name without `.toml`; all of them by default.
    pub topics: Vec<String>,
    /// Spell each topic out instead of grouping its reminders: its settings, then each timing in
    /// words, with its next dates.
    #[arg(long)]
    pub words: bool,
    #[command(flatten)]
    pub color: Color,
    #[command(flatten)]
    pub folder: Folder,
}

/// What `mark` takes.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkArgs {
    /// The topic — a file's name without `.toml`. Alone, it narrows the form to it.
    pub topic: Option<String>,
    /// The reminder, as its Reminder column says it. Named, there's no form.
    pub reminder: Option<String>,
    /// Mark it skipped, rather than done.
    #[arg(long)]
    pub skipped: bool,
    /// A recurring reminder: take it out of its file for good, rather than mark this round.
    #[arg(long)]
    pub for_good: bool,
    /// A recurring reminder not due yet: mark its next round now, ahead of time.
    #[arg(long, requires = "reminder", conflicts_with = "for_good")]
    pub ahead: bool,
    #[command(flatten)]
    pub folder: Folder,
}

/// What `done` takes.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct DoneArgs {
    /// The topic — a file's name without `.toml`. Alone, it narrows the view to it.
    pub topic: Option<String>,
    /// The reminder whose latest mark to undo, with --undo.
    #[arg(requires = "undo")]
    pub reminder: Option<String>,
    /// Undo the named reminder's latest mark, with no form: `done TOPIC REMINDER --undo`.
    #[arg(long, requires = "reminder")]
    pub undo: bool,
    #[command(flatten)]
    pub color: Color,
    #[command(flatten)]
    pub folder: Folder,
}

/// What `annotate` takes: the topics to annotate, or --all of them — one or the other.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
#[command(group(ArgGroup::new("which").required(true).args(["topics", "all"])))]
pub struct AnnotateArgs {
    /// The topics to annotate — a file's name without `.toml` — or --all.
    pub topics: Vec<String>,
    /// Annotate every topic.
    #[arg(short, long)]
    pub all: bool,
    /// Write over `#` comments too — your own notes — rather than leave their lines be.
    #[arg(short, long)]
    pub force: bool,
    /// First write each setting a file leaves out, at its default: `urgency = 3`.
    #[arg(short, long)]
    pub explicit: bool,
    #[command(flatten)]
    pub folder: Folder,
}

/// What `edit` takes.
#[derive(Args, Debug, Clone, Default, PartialEq, Eq)]
pub struct EditArgs {
    /// The topic — a file's name without `.toml`. Named, there's no menu.
    pub topic: Option<String>,
    #[command(flatten)]
    pub folder: Folder,
}

/// What a run's exit status says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Everything went through.
    Clean,
    /// It went through, but a file has problems; they were reported.
    Problems,
    /// It couldn't run at all — a usage error, a folder or file that couldn't be read or written.
    CouldNotRun,
}

impl Exit {
    pub fn code(self) -> u8 {
        match self {
            Exit::Clean => 0,
            Exit::Problems => 1,
            Exit::CouldNotRun => 2,
        }
    }
}

impl Cli {
    /// Does what the command line says; returns the exit status.
    pub fn run(self) -> u8 {
        match self.command {
            None => Command::Show(ShowArgs { folder: self.folder, ..ShowArgs::default() }).run(),
            Some(command) if self.folder == Folder::default() => command.run(),
            Some(_) => {
                eprintln!(
                    "error: options go after the command, as in `terminalert show --folder DIR`"
                );
                Exit::CouldNotRun.code()
            }
        }
    }
}

impl Command {
    /// Does what the command says, now; returns the exit status.
    pub fn run(self) -> u8 {
        let now = Zoned::now();
        let exit = match self {
            Command::Show(args) => show(&args, &now),
            Command::Mark(args) => mark(&args, &now),
            Command::Done(args) => done(&args),
            Command::Schedule(args) => schedule(&args, &now),
            Command::Edit(args) => edit(&args, &now),
            Command::Annotate(args) => annotate(&args),
        };
        exit.code()
    }
}

/// The topics in the folder — only those named, when some are — each with its record.
fn shelf(folder: &Folder, only: &[String]) -> Result<Vec<(Topic, Record)>> {
    let dir = folder.path()?;
    let mut topics = folder::topics(&dir)?;
    if let Some(missing) = only.iter().find(|name| !topics.iter().any(|topic| &topic.name == *name))
    {
        return Err(Error::NoTopic { name: missing.clone(), folder: dir });
    }
    if !only.is_empty() {
        topics.retain(|topic| only.contains(&topic.name));
    }
    Ok(topics
        .into_iter()
        .map(|topic| {
            let record = Record::of(&topic.path);
            (topic, record)
        })
        .collect())
}

fn show(args: &ShowArgs, now: &Zoned) -> Exit {
    let shelf = match shelf(&args.folder, &[]) {
        Ok(shelf) => shelf,
        Err(err) => return fatal(&err),
    };
    let due = due::due(&shelf, now);
    if due.is_empty() && !args.quiet {
        println!("{}", render::nothing_due(&shelf));
    }
    print!("{}", render::alerts(&due, now, args.color.colors()));
    report_briefly(&shelf)
}

fn schedule(args: &TopicsArgs, now: &Zoned) -> Exit {
    let shelf = match shelf(&args.folder, &args.topics) {
        Ok(shelf) => shelf,
        Err(err) => return fatal(&err),
    };
    let colors = args.color.colors();
    if shelf.is_empty() {
        println!("No topics yet.");
    } else if args.words {
        let schedules: Vec<String> = shelf
            .iter()
            .map(|(topic, record)| render::schedule(topic, record, now, colors))
            .collect();
        print!("{}", schedules.join("\n"));
    } else {
        print!("{}", render::grouped_schedule(&due::grouped(&shelf, now), now, colors));
        print!("{}", render::problems_listed(&shelf, colors));
    }
    let problems = shelf
        .iter()
        .any(|(topic, record)| !topic.problems.is_empty() || record.unreadable().is_some());
    if problems { Exit::Problems } else { Exit::Clean }
}

fn mark(args: &MarkArgs, now: &Zoned) -> Exit {
    let shelf = match shelf(&args.folder, args.topic.as_slice()) {
        Ok(shelf) => shelf,
        Err(err) => return fatal(&err),
    };
    let how = if args.skipped { How::Skipped } else { How::Done };
    let picked = match (&args.topic, &args.reminder) {
        (Some(_), Some(reminder)) => vec![ToMark {
            topic: &shelf[0].0,
            reminder: reminder.clone(),
            how,
            for_good: args.for_good,
        }],
        _ => match pick_reminders(&shelf, how, args.for_good, now) {
            Ok(Some(picked)) => picked,
            Ok(None) => {
                eprintln!("Nothing marked.");
                return Exit::Clean;
            }
            Err(err) => return fatal(&err),
        },
    };
    // A reminder named isn't seen before it is marked, as the form shows each one: its next round,
    // were nothing of it showing, takes --ahead — so marking twice doesn't quietly take the next.
    let named = args.reminder.is_some();
    let mut exit = Exit::Clean;
    for ToMark { topic, reminder: what, how, for_good } in picked {
        let done = topic
            .reminder(&what)
            .ok_or_else(|| Error::NoReminder { topic: topic.name.clone(), reminder: what.clone() })
            .and_then(|reminder| {
                if named
                    && !args.ahead
                    && !for_good
                    && let Some(next) = marking::round_ahead(topic, reminder, now)?
                {
                    return Err(Error::NotDue {
                        topic: topic.name.clone(),
                        reminder: what.clone(),
                        next: next.key(),
                    });
                }
                marking::mark(topic, reminder, how, for_good, now)
            });
        match done {
            Ok(entry) => println!("{}", render::marked(&topic.name, &entry)),
            Err(err) => exit = fatal(&err),
        }
    }
    exit
}

fn done(args: &DoneArgs) -> Exit {
    let shelf = match shelf(&args.folder, args.topic.as_slice()) {
        Ok(shelf) => shelf,
        Err(err) => return fatal(&err),
    };
    if let (Some(_), Some(reminder)) = (&args.topic, &args.reminder) {
        let (topic, record) = &shelf[0];
        return match latest_mark(topic, record, reminder) {
            Ok(entry) => undo_all(vec![(topic, entry.clone())]),
            Err(err) => fatal(&err),
        };
    }
    // A record that can't be read shows no marks: said, so that isn't taken for nothing marked.
    let unreadable: Vec<Error> =
        shelf.iter().filter_map(|(_, record)| record.unreadable()).collect();
    for err in &unreadable {
        eprintln!("{err}");
    }
    let read = if unreadable.is_empty() { Exit::Clean } else { Exit::Problems };
    let marked = shelf.iter().any(|(_, record)| !record.entries.is_empty());
    // Off a terminal — piped, or a script — and with nothing to pick, the view is the list.
    let picking = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if !(picking && marked) {
        print!("{}", render::done_list(&shelf, args.color.colors()));
        return read;
    }
    let picked = match pick_marks(&shelf, args.color.colors()) {
        Ok(Some(picked)) => picked,
        Ok(None) => {
            eprintln!("Nothing undone.");
            return read;
        }
        Err(err) => return fatal(&err),
    };
    match undo_all(picked) {
        Exit::Clean => read,
        failed => failed,
    }
}

/// `reminder`'s latest mark in `record`, `topic`'s — or why there's none to undo.
fn latest_mark<'a>(topic: &Topic, record: &'a Record, reminder: &str) -> Result<&'a Entry> {
    if let Some(err) = record.unreadable() {
        return Err(err);
    }
    record
        .entries
        .iter()
        .rev()
        .find(|entry| entry.reminder == reminder)
        .ok_or_else(|| Error::NoMark { topic: topic.name.clone(), reminder: reminder.to_owned() })
}

/// Undo each of `marks`, saying what each undo did — or why it couldn't.
fn undo_all(marks: Vec<(&Topic, Entry)>) -> Exit {
    let mut exit = Exit::Clean;
    for (topic, entry) in marks {
        match marking::undo(topic, &entry) {
            Ok(()) => println!("{}", render::undone(&topic.name, &entry)),
            Err(err) => exit = fatal(&err),
        }
    }
    exit
}

fn edit(args: &EditArgs, now: &Zoned) -> Exit {
    let dir = match args.folder.path() {
        Ok(dir) => dir,
        Err(err) => return fatal(&err),
    };
    let picked = match &args.topic {
        Some(name) => folder::topic_file(&dir, name).map(|path| Some(Editing::Topic(path))),
        None => pick_topic(&dir),
    };
    let settled = match picked {
        // Off a terminal there's no form to fill: a named topic opens straight in the editor.
        Ok(Some(Editing::Topic(path))) if !std::io::stdin().is_terminal() => Ok(Some((path, true))),
        Ok(Some(Editing::Topic(path))) => set_topic(path, now),
        Ok(Some(Editing::New)) => make_topic(&dir, now),
        Ok(None) => {
            eprintln!("Nothing opened.");
            return Exit::Clean;
        }
        Err(err) => Err(err),
    };
    let (path, open) = match settled {
        Ok(Some(settled)) => settled,
        Ok(None) => {
            eprintln!("Nothing changed.");
            return Exit::Clean;
        }
        Err(err) => return fatal(&err),
    };
    let opened = if open { open_in_editor(&path) } else { Ok(()) };
    let topic = match opened.and_then(|()| Topic::read(&path)) {
        Ok(topic) => topic,
        Err(err) => return fatal(&err),
    };
    let problems = render::problems(&topic);
    for line in &problems {
        eprintln!("{line}");
    }
    if problems.is_empty() { Exit::Clean } else { Exit::Problems }
}

fn annotate(args: &AnnotateArgs) -> Exit {
    let shelf = match shelf(&args.folder, &args.topics) {
        Ok(shelf) => shelf,
        Err(err) => return fatal(&err),
    };
    let mut exit = Exit::Clean;
    let mut annotated = false;
    for (topic, _) in &shelf {
        match annotate_topic(topic, args) {
            Ok(None) => {}
            Ok(Some(said)) => {
                annotated = true;
                println!("{said}");
            }
            Err(err) => exit = fatal(&err),
        }
    }
    if shelf.is_empty() {
        println!("No topics yet.");
    } else if !annotated && exit == Exit::Clean && args.force {
        println!("Nothing to annotate: every setting and timing is annotated already.");
    } else if !annotated && exit == Exit::Clean {
        println!(
            "Nothing to annotate: every setting and timing is annotated already, or has a note of its own."
        );
    }
    // A row that can't be read is left as it is, and told.
    let problems: Vec<String> =
        shelf.iter().flat_map(|(topic, _)| render::problems(topic)).collect();
    for line in &problems {
        eprintln!("{line}");
    }
    match exit {
        Exit::Clean if !problems.is_empty() => Exit::Problems,
        exit => exit,
    }
}

/// Annotate `topic`'s file as `args` ask, and say what was written — `None` when nothing was: with
/// --explicit, the settings it leaves out written first; then its settings' comments, then its
/// reminders' notes, each step reading what the one before it wrote. A file that doesn't read as
/// TOML has nothing to place them by: it's left to its problem's report.
fn annotate_topic(topic: &Topic, args: &AnnotateArgs) -> Result<Option<String>> {
    if topic.check_settable().is_err() {
        return Ok(None);
    }
    let mut step = topic.clone();
    let mut added = 0;
    if args.explicit {
        let text;
        (text, added) = topic.with_defaults()?;
        step = Topic::parse(&topic.path, text);
    }
    let setting_words = |key| render::setting_annotation(key, &step.settings);
    let (text, settings) = step.with_setting_notes(setting_words, args.force)?;
    let step = Topic::parse(&topic.path, text);
    let reminder_words = |reminder: &Reminder| render::annotation(&reminder.timing);
    let (text, reminders) = step.with_notes(reminder_words, args.force)?;
    if added + settings.count() + reminders.count() == 0 {
        return Ok(None);
    }
    topic.write(&text)?;
    Ok(Some(render::annotated(&topic.file_name(), added, settings, reminders)))
}

/// A reminder to mark — as its Reminder column says it — and how.
struct ToMark<'a> {
    topic: &'a Topic,
    reminder: String,
    how: How,
    /// A recurring reminder: out of its file, rather than its round handled.
    for_good: bool,
}

/// The reminders to mark, and how, picked in the marking form (see [`marking_form`]), opening on
/// `how` and `for_good` — `None` when it's left without submitting.
fn pick_reminders<'a>(
    shelf: &'a [(Topic, Record)],
    how: How,
    for_good: bool,
    now: &Zoned,
) -> Result<Option<Vec<ToMark<'a>>>> {
    let (mut form, offered) = marking_form(shelf, how, for_good, now, Color::default().colors());
    if !run_form(&mut form, NAME_THE_REMINDER)? {
        return Ok(None);
    }
    Ok(Some(picked_reminders(&form, offered)))
}

/// The reminders the marking form offers, in the order it shows them.
struct Offered<'a> {
    /// Its boxes', in its topics' sections: each marked as its radios say, when ticked.
    boxes: Vec<(&'a Topic, &'a Reminder)>,
    /// Its steppers', the latest missed to-dos: each marked as it is stepped to, if at all.
    missed: Vec<(&'a Topic, &'a Reminder)>,
}

/// The marking form: how to mark first, opening on `how` (done, unless asked to skip); then the
/// reminders of the topics, a section per topic that folds away — titled with its name and how
/// many reminders it shows — each noted with when it comes and, while due, how it stands; then
/// whether a recurring reminder goes for good, opening on `for_good`. Last, the latest missed
/// to-dos, newest first — [`due::MISSED_SHOWN`] at most, out of their topics' sections — each a
/// stepper that opens on missed, to step to done or skipped. The notes' dates are in `colors`.
/// With the form, the reminders it offers.
fn marking_form<'a>(
    shelf: &'a [(Topic, Record)],
    how: How,
    for_good: bool,
    now: &Zoned,
    colors: Colors,
) -> (terminal_choice::Form, Offered<'a>) {
    let form = terminal_choice::Form::new()
        .title("Mark reminders")
        .comment("Tick what to mark, choose how, then Submit — Esc leaves everything as it is.");
    let mut form =
        radio(form, HOW, &HOWS.map(How::word), HOWS.iter().position(|each| *each == how));
    let (missed, left_out) = due::missed(shelf, now);
    // The very reminder, not one of its name: a topic may have two.
    let stepped =
        |reminder: &Reminder| missed.iter().any(|coming| std::ptr::eq(coming.reminder, reminder));
    let mut boxes = Vec::new();
    let mut choices = Vec::new();
    for (topic, record) in shelf {
        let shown: Vec<&Reminder> =
            topic.reminders.iter().filter(|reminder| !stepped(reminder)).collect();
        for (at, reminder) in shown.iter().enumerate() {
            let state = due::state(reminder, &topic.settings, record.round(&reminder.what), now);
            let mut choice = terminal_choice::Choice::named(reminder.what.clone()).note(
                render::mark_note(&reminder.timing, &state, topic.settings.urgency, now, colors),
            );
            if at == 0 {
                choice = choice.heading(format!("{} ({})", topic.name, shown.len()));
            }
            choices.push(choice);
            boxes.push((topic, *reminder));
        }
    }
    if !choices.is_empty() {
        // One group, no label of its own: the topics' headings title it, each folding its topic.
        form = form.choices("", choices).collapsible();
    }
    let mut form = radio(form, RECURRING, &[THIS_ROUND, FOR_GOOD], Some(usize::from(for_good)));
    if !missed.is_empty() {
        form = form.comment(missed_heading(missed.len(), left_out));
        let steps: Vec<&str> = std::iter::once(words::MISSED).chain(HOWS.map(How::word)).collect();
        for label in render::missed_labels(&missed, now) {
            form = form.stepper(label, &steps, words::MISSED);
        }
    }
    let missed = missed.iter().map(|coming| (coming.topic, coming.reminder)).collect();
    (form, Offered { boxes, missed })
}

/// The reminders the marking form `form` picks to mark, `offered` being what it offers: each
/// ticked box's, as the radios say — read by place, as two topics may each have a reminder of one
/// name — then each missed to-do stepped to done or skipped.
fn picked_reminders<'a>(form: &terminal_choice::Form, offered: Offered<'a>) -> Vec<ToMark<'a>> {
    let how = form
        .chosen(HOW)
        .and_then(how_said)
        .expect("Mark as opens on a way to mark, and a radio doesn't un-pick");
    let for_good = form.chosen(RECURRING) == Some(FOR_GOOD);
    let to_mark = |(topic, reminder): (&'a Topic, &'a Reminder), how, for_good| ToMark {
        topic,
        reminder: reminder.what.clone(),
        how,
        for_good,
    };
    let ticked = form.items.iter().flat_map(|item| match item {
        terminal_choice::Item::Checkboxes { options, .. } => {
            options.iter().map(|option| option.checked).collect()
        }
        _ => Vec::new(),
    });
    let stepped = form.items.iter().filter_map(|item| match item {
        terminal_choice::Item::Stepper { options, chosen, .. } => {
            Some(options.get(*chosen).and_then(|word| how_said(word)))
        }
        _ => None,
    });
    let ticked = offered
        .boxes
        .into_iter()
        .zip(ticked)
        .filter(|(_, ticked)| *ticked)
        .map(|(reminder, _)| to_mark(reminder, how, for_good));
    // A missed reminder has no round left to mark: marked any way, it leaves its file.
    let missed = offered
        .missed
        .into_iter()
        .zip(stepped)
        .filter_map(|(reminder, how)| how.map(|how| to_mark(reminder, how, true)));
    ticked.chain(missed).collect()
}

/// The marking form's words over its missed to-dos, `offered` of them: what they are, how to mark
/// one — and, with `left_out` older ones, where those are.
fn missed_heading(offered: usize, left_out: usize) -> String {
    let heading = "Missed: to-dos whose dates went by unmarked — ←/→ marks one done or skipped.";
    if left_out == 0 {
        heading.to_owned()
    } else {
        let all = offered + left_out;
        format!("{heading}\nThe latest {offered} of {all}: the rest are in their topics' sections.")
    }
}

/// The way `word` says to mark, of [`HOWS`] — `None` for any other word: missed, say.
fn how_said(word: &str) -> Option<How> {
    HOWS.into_iter().find(|how| how.word() == word)
}

/// `form` with a radio group added, opening on `chosen`: the builder opens one with nothing
/// chosen, and its `chosen` is public for setting.
fn radio(
    form: terminal_choice::Form,
    label: &str,
    options: &[&str],
    chosen: Option<usize>,
) -> terminal_choice::Form {
    let mut form = form.radio(label, options);
    if let Some(terminal_choice::Item::Radio { chosen: opened, .. }) = form.items.last_mut() {
        *opened = chosen;
    }
    form
}

/// The marks to undo, picked in the done view's form (see [`marks_form`]) — `None` when it's left
/// without submitting.
fn pick_marks(shelf: &[(Topic, Record)], colors: Colors) -> Result<Option<Vec<(&Topic, Entry)>>> {
    let (mut form, marks) = marks_form(shelf, colors);
    if !run_form(&mut form, NAME_THE_REMINDER)? {
        return Ok(None);
    }
    Ok(Some(ticked_marks(&form, marks)))
}

/// The done view's form: a section per topic that folds away, titled with its name and how many
/// marks it has, latest first, each noted with the list's columns in `colors` — and the marks, in
/// the order of its boxes.
fn marks_form(
    shelf: &[(Topic, Record)],
    colors: Colors,
) -> (terminal_choice::Form, Vec<(&Topic, &Entry)>) {
    let marks: Vec<(&Topic, &Entry)> = shelf
        .iter()
        .flat_map(|(topic, record)| record.entries.iter().rev().map(move |entry| (topic, entry)))
        .collect();
    let widths = render::mark_widths(marks.iter().map(|(_, entry)| *entry));
    let mut options = Vec::new();
    for (topic, record) in shelf {
        for (at, entry) in record.entries.iter().rev().enumerate() {
            let mut choice = terminal_choice::Choice::named(entry.reminder.clone())
                .note(render::mark_columns(entry, widths, colors));
            if at == 0 {
                choice = choice.heading(format!("{} ({})", topic.name, record.entries.len()));
            }
            options.push(choice);
        }
    }
    let form = terminal_choice::Form::new()
        .title("Marked reminders")
        .comment("Tick what to undo, then Submit — Esc leaves everything as it is.")
        .choices("", options)
        .collapsible();
    (form, marks)
}

/// The marks `form` has ticked, `marks` being its boxes' — read by place, as the marking form is:
/// one reminder may have several marks.
fn ticked_marks<'a>(
    form: &terminal_choice::Form,
    marks: Vec<(&'a Topic, &'a Entry)>,
) -> Vec<(&'a Topic, Entry)> {
    let ticked = form.items.iter().flat_map(|item| match item {
        terminal_choice::Item::Checkboxes { options, .. } => {
            options.iter().map(|option| option.checked).collect()
        }
        _ => Vec::new(),
    });
    marks
        .into_iter()
        .zip(ticked)
        .filter(|(_, ticked)| *ticked)
        .map(|((topic, entry), _)| (topic, entry.clone()))
        .collect()
}

/// The marking form's radio groups, around its reminders. A radio rather than a box for "for good",
/// so Ctrl+A — which ticks every box in a form — can't take recurring reminders out with the rest.
const HOW: &str = "Mark as";
/// The ways the forms mark a reminder, as "Mark as" offers them.
const HOWS: [How; 2] = [How::Done, How::Skipped];
const RECURRING: &str = "Recurring reminders";
const THIS_ROUND: &str = "this round";
const FOR_GOOD: &str = "for good: out of their files";

/// What `edit` works on: a topic's file, or a new topic, still to be named.
enum Editing {
    Topic(PathBuf),
    New,
}

/// The topic's file to open, picked by its number — or a new topic, at 0; `None` when it's left
/// without one.
fn pick_topic(dir: &Path) -> Result<Option<Editing>> {
    let files = folder::topic_files(dir)?;
    let mut menu = files
        .iter()
        .fold(terminal_choice::Menu::new(WHICH_TOPIC).zeroth(NEW_TOPIC), |menu, file| {
            menu.pick(file.file_name().unwrap_or_default().to_string_lossy())
        });
    let Some(at) = run_menu(&mut menu, NAME_THE_TOPIC)? else {
        return Ok(None);
    };
    // The zeroth pick is the new topic; each file's number is its index, from 1.
    Ok(Some(match at.checked_sub(1).and_then(|at| files.get(at)) {
        Some(file) => Editing::Topic(file.clone()),
        None => Editing::New,
    }))
}

/// A topic's settings, set in a form; then its file, and whether to open it in the editor —
/// `None` when the form is left without submitting. A file whose settings can't be set says why,
/// and opens with no form.
fn set_topic(path: PathBuf, now: &Zoned) -> Result<Option<(PathBuf, bool)>> {
    let topic = Topic::read(&path)?;
    if let Err(err) = topic.check_settable() {
        eprintln!("{err}");
        return Ok(Some((path, true)));
    }
    let mut form = topic_form(&topic, now);
    if !run_form(&mut form, NAME_THE_TOPIC)? {
        return Ok(None);
    }
    set_settings(&topic, &form_settings(&form))?;
    Ok(Some((path, opens_editor(&form))))
}

/// A new topic, named and set in a form — which warns, as the name is typed, of one that can't be
/// one, and comes back while one is submitted — then made from the template, with the settings
/// changed written to it; its file, and whether to open it in the editor. `None` when the form is
/// left without submitting.
fn make_topic(dir: &Path, now: &Zoned) -> Result<Option<(PathBuf, bool)>> {
    let mut form = new_topic_form(now);
    let typed = |form: &terminal_choice::Form| {
        folder::topic_name(form.text_value(NAME).unwrap_or_default()).to_owned()
    };
    let mut submitted = false;
    let name = loop {
        // An empty name isn't warned of until it is submitted: not before a key is pressed.
        let warn =
            |form: &mut terminal_choice::Form| match folder::check_new_name(dir, &typed(form)) {
                Err(Error::NoName) if !submitted => Vec::new(),
                Err(err) => vec![err.to_string()],
                Ok(()) => Vec::new(),
            };
        if !run_form_warning(&mut form, NAME_THE_TOPIC, warn)? {
            return Ok(None);
        }
        let name = typed(&form);
        if folder::check_new_name(dir, &name).is_ok() {
            break name;
        }
        submitted = true;
    };
    let path = folder::new_topic(dir, &name)?;
    println!("{}", render::made(&path));
    set_settings(&Topic::read(&path)?, &form_settings(&form))?;
    Ok(Some((path, opens_editor(&form))))
}

/// Write `wanted` to `topic`'s file — the settings it changes; nothing, when it changes none — and
/// say what was set.
fn set_settings(topic: &Topic, wanted: &Settings) -> Result<()> {
    let changed = wanted.differing_from(&topic.settings);
    if changed.is_empty() {
        return Ok(());
    }
    topic.write(&topic.with_settings(wanted, render::setting_annotation)?)?;
    println!("{}", render::set(&topic.file_name(), &changed));
    Ok(())
}

/// The settings form of `topic`: its settings, as its file has them.
fn topic_form(topic: &Topic, now: &Zoned) -> terminal_choice::Form {
    let file = topic.file_name();
    let form = terminal_choice::Form::new()
        .title(format!("{} — settings", topic.name))
        .comment(format!("As {file} has them: what you change is written to it."));
    settings_form(form, &topic.settings, now, &file)
}

/// The settings form of a new topic: its name first, then the settings, at their defaults.
fn new_topic_form(now: &Zoned) -> terminal_choice::Form {
    let form =
        terminal_choice::Form::new().title("A new topic").comment(NEW_NAME).file_name(NAME, "");
    settings_form(form, settings::defaults(), now, "its file")
}

/// `form`, then `settings` — each a stepper opening on its value, in the files' words; the notice
/// among [`NOTICES`] — then a box to open `file` in the editor after, ticked as a suggestion: the
/// form recommends it, and clearing it is an ordinary answer.
fn settings_form(
    form: terminal_choice::Form,
    settings: &Settings,
    now: &Zoned,
    file: &str,
) -> terminal_choice::Form {
    let notices: Vec<String> =
        notices(settings.notice, now).into_iter().map(settings::notice_words).collect();
    let urgencies: Vec<String> = urgencies().map(urgency_words).collect();
    fn listed(values: &[String]) -> Vec<&str> {
        values.iter().map(String::as_str).collect()
    }
    let then_open = terminal_choice::Choice::named(format!("Then open {file} in your editor"));
    form.stepper(SET_RECURRING, &BOOLEANS, &settings.recurring.to_string())
        .stepper(SET_STICKY, &BOOLEANS, &settings.sticky.to_string())
        .stepper(SET_NOTICE, &listed(&notices), &settings::notice_words(settings.notice))
        .stepper(SET_URGENCY, &listed(&urgencies), &urgency_words(settings.urgency))
        .choices(THEN, vec![then_open.suggest()])
}

/// The notices the settings form steps through: [`NOTICES`] — and `own` among them, in order of
/// length counted from `now`, where it isn't one of them.
fn notices(own: jiff::Span, now: &Zoned) -> Vec<jiff::Span> {
    let mut notices: Vec<jiff::Span> = NOTICES
        .iter()
        .map(|text| settings::notice(text).expect("the form's notices read as notices: tested"))
        .collect();
    if !notices.iter().any(|notice| notice.fieldwise() == own.fieldwise()) {
        let shorter =
            |notice: &jiff::Span| notice.compare((own, now)).is_ok_and(|order| order.is_lt());
        let at = notices.partition_point(shorter);
        notices.insert(at, own);
    }
    notices
}

/// Every urgency, from the least.
fn urgencies() -> impl Iterator<Item = Urgency> {
    (1..).map_while(Urgency::new)
}

/// An urgency as the settings form says it, its number and its word: "4 (pressing)".
fn urgency_words(urgency: Urgency) -> String {
    format!("{} ({})", urgency.level(), urgency.word())
}

/// The settings the form stands on.
fn form_settings(form: &terminal_choice::Form) -> Settings {
    let chosen = |label| form.chosen(label).unwrap_or_default();
    Settings {
        recurring: chosen(SET_RECURRING) == "true",
        notice: settings::notice(chosen(SET_NOTICE)).expect("a notice's words read back: tested"),
        sticky: chosen(SET_STICKY) == "true",
        urgency: urgencies()
            .find(|urgency| urgency_words(*urgency) == chosen(SET_URGENCY))
            .expect("the form steps through urgencies() alone"),
    }
}

/// Whether the settings form asks to open the file in the editor after.
fn opens_editor(form: &terminal_choice::Form) -> bool {
    !form.checked(THEN).is_empty()
}

/// The editing menu's and forms' words.
const WHICH_TOPIC: &str = "Which topic's file to open?";
const NEW_TOPIC: &str = "[NEW] from template";
const NAME: &str = "Name";
const NEW_NAME: &str = "Its name is its file's: car-tax makes car-tax.toml.\nLetters, digits, - _ and . — a space types as -. Esc makes nothing.";
/// A setting's label: its key, as a form says it.
const SET_RECURRING: &str = "Recurring";
const SET_STICKY: &str = "Sticky";
const SET_NOTICE: &str = "Notice";
const SET_URGENCY: &str = "Urgency";
/// A setting that is true or false, in the files' words.
const BOOLEANS: [&str; 2] = ["false", "true"];
/// The notices the settings form steps through, in the files' words, the shortest first.
const NOTICES: [&str; 9] =
    ["0 days", "12 hours", "1 day", "2 days", "3 days", "5 days", "1 week", "2 weeks", "1 month"];
/// The box to open the file after the form: a group of its own, without a heading.
const THEN: &str = "";

/// What to name instead of picking, said when there's no terminal to pick in.
const NAME_THE_REMINDER: &str = "the TOPIC and the REMINDER";
const NAME_THE_TOPIC: &str = "the TOPIC";

/// Put `form` on the terminal; whether it was submitted.
fn run_form(form: &mut terminal_choice::Form, instead: &'static str) -> Result<bool> {
    run_form_warning(form, instead, |_| Vec::new())
}

/// [`run_form`], with a line of warning under the form for each that `warn` says — as the form
/// stands, at each key.
fn run_form_warning(
    form: &mut terminal_choice::Form,
    instead: &'static str,
    warn: impl FnMut(&mut terminal_choice::Form) -> Vec<String>,
) -> Result<bool> {
    needs_terminal(instead)?;
    let outcome =
        terminal_choice::run_with_warnings(form, warn).map_err(|source| Error::Form { source })?;
    Ok(outcome == terminal_choice::Outcome::Submitted)
}

/// Put `menu` on the terminal; what was picked — `None` when it's left without picking.
fn run_menu(menu: &mut terminal_choice::Menu, instead: &'static str) -> Result<Option<usize>> {
    needs_terminal(instead)?;
    match terminal_choice::run_menu(menu).map_err(|source| Error::Form { source })? {
        terminal_choice::Chosen::Picked(at) => Ok(Some(at)),
        terminal_choice::Chosen::Cancelled => Ok(None),
    }
}

/// Picking needs a terminal; without one, the error says what to name `instead`.
fn needs_terminal(instead: &'static str) -> Result<()> {
    if std::io::stdin().is_terminal() {
        Ok(())
    } else {
        Err(Error::NeedsTerminal { what: instead })
    }
}

/// Open `path` for editing, and wait: in `$EDITOR`, right here in the terminal — else in the
/// desktop's opener, `xdg-open` — as bashrs opens its own settings' file.
///
/// `$EDITOR` goes through the shell, as git runs it, so it may carry the editor's flags
/// (`code --wait`, `emacsclient -t`) — which only its writer knows; the file is handed over as
/// `$1`, one argument whatever it holds.
fn open_in_editor(path: &Path) -> Result<()> {
    let editor = std::env::var("EDITOR").ok();
    let editor = editor.as_deref().map(str::trim).filter(|editor| !editor.is_empty());
    let mut command = match editor {
        Some(editor) => {
            let mut shell = std::process::Command::new("sh");
            shell.arg("-c").arg(format!("{editor} \"$1\"")).arg("sh");
            shell
        }
        None => std::process::Command::new("xdg-open"),
    };
    let program = editor.unwrap_or("xdg-open");
    let status = command
        .arg(path)
        .status()
        .map_err(|source| Error::Editor { program: program.to_owned(), source })?;
    if !status.success() {
        return Err(Error::EditorFailed {
            program: program.to_owned(),
            path: path.to_owned(),
            status,
        });
    }
    Ok(())
}

/// Each topic's problems, a line each, where the reminders print.
fn report_briefly(shelf: &[(Topic, Record)]) -> Exit {
    let lines: Vec<String> = shelf
        .iter()
        .filter_map(|(topic, record)| render::problems_briefly(topic, record))
        .collect();
    for line in &lines {
        eprintln!("{line}");
    }
    if lines.is_empty() { Exit::Clean } else { Exit::Problems }
}

/// A run that can't go on, said as clap says a usage error: `error: …`, never naming this program
/// — through a program that offers a command as one of its own, the message is that command's.
fn fatal(err: &Error) -> Exit {
    eprintln!("error: {err}");
    Exit::CouldNotRun
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// A shelf of `files` — `(name, text)` — each topic with its record.
    fn shelf(files: &[(&str, &str)]) -> Vec<(Topic, Record)> {
        files
            .iter()
            .map(|(name, text)| {
                let topic = Topic::parse(&Path::new("/r").join(name), (*text).into());
                let record = Record::of(&topic.path);
                (topic, record)
            })
            .collect()
    }

    /// The marking form opens on how a mark would go: done — or skipped, when asked to skip — and
    /// on this round, never for good unless asked.
    #[test]
    fn the_marking_form_opens_on_done_and_this_round() {
        let shelf = shelf(&[("housefix.toml", "pending = '''\n-  Fix the door\n'''\n")]);
        let now = Zoned::now();
        let form = |how, for_good| marking_form(&shelf, how, for_good, &now, Colors::Plain).0;
        assert_eq!(form(How::Done, false).chosen(HOW), Some(How::Done.word()));
        assert_eq!(form(How::Skipped, false).chosen(HOW), Some(How::Skipped.word()));
        assert_eq!(form(How::Done, false).chosen(RECURRING), Some(THIS_ROUND));
        assert_eq!(form(How::Done, true).chosen(RECURRING), Some(FOR_GOOD));
        let boxes = form(How::Done, false)
            .items
            .iter()
            .filter(|item| matches!(item, terminal_choice::Item::Checkboxes { .. }))
            .count();
        assert_eq!(boxes, 1, "the reminders are its only boxes: Ctrl+A can't reach for good");
    }

    /// How to mark comes first; then the reminders, a folding section per topic titled with its
    /// name and count, each noted with when it comes — and, while due, how it stands.
    #[test]
    fn the_marking_form_sections_topics_and_notes_their_timings() {
        let now = Zoned::now();
        let today = now.date();
        let shelf = shelf(&[
            ("bills.toml", "recurring = true\npending = '''\nmon  Groceries\n'''\n"),
            ("house-setups.toml", &format!("pending = '''\n-  Paint\n{today}  Plumber\n'''\n")),
        ]);
        let (form, _) = marking_form(&shelf, How::Done, false, &now, Colors::Plain);
        assert!(form.collapsible);
        let first =
            form.items.iter().find(|item| !matches!(item, terminal_choice::Item::Comment(_)));
        assert!(
            matches!(first, Some(terminal_choice::Item::Radio { label, .. }) if label == HOW),
            "{first:?}"
        );
        let Some(terminal_choice::Item::Checkboxes { label, options }) =
            form.items.iter().find(|item| matches!(item, terminal_choice::Item::Checkboxes { .. }))
        else {
            panic!("no reminders")
        };
        assert_eq!(label, "", "the headings title it");
        let listed: Vec<(Option<&str>, &str, &str)> = options
            .iter()
            .map(|option| {
                (
                    option.heading.as_deref(),
                    option.name.as_str(),
                    option.note.as_deref().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(listed[0].0, Some("bills (1)"));
        assert_eq!(listed[1], (Some("house-setups (2)"), "Paint", "pending"), "a chore's state");
        assert_eq!(listed[2].0, None, "a heading opens its topic's section");
        assert!(listed[0].2.starts_with("weekly, on Monday"), "{:?}", listed[0]);
        assert!(
            listed[2].2.starts_with("on ") && listed[2].2.ends_with(" · today"),
            "{:?}",
            listed[2]
        );
    }

    /// The steppers of a marking form: each one's label, its options, and the one it stands on.
    fn steppers(form: &terminal_choice::Form) -> Vec<(&str, Vec<&str>, &str)> {
        form.items
            .iter()
            .filter_map(|item| match item {
                terminal_choice::Item::Stepper { label, options, chosen } => Some((
                    label.as_str(),
                    options.iter().map(String::as_str).collect(),
                    options[*chosen].as_str(),
                )),
                _ => None,
            })
            .collect()
    }

    /// The names of `reminders`, offered by a marking form.
    fn names<'a>(reminders: &[(&Topic, &'a Reminder)]) -> Vec<&'a str> {
        reminders.iter().map(|(_, reminder)| reminder.what.as_str()).collect()
    }

    /// The missed to-dos — dates gone by unmarked, in any topic — leave their topics' sections
    /// for a block of their own, last, under words that say what they are: newest first, each a
    /// stepper labelled with its date, topic and name, opening on missed, to step to done or
    /// skipped. A section counts what it shows.
    #[test]
    fn the_marking_form_steps_the_missed_to_dos_apart() {
        let now = Zoned::now();
        let shelf = shelf(&[
            (
                "appointments.toml",
                "pending = '''\n2020-03-02 10:30  Dentist\n2099-01-01  Vet\n2020-03-05  Optician\n'''\n",
            ),
            ("events.toml", "pending = '''\n2020-03-04  Fete\n'''\n"),
        ]);
        let (form, offered) = marking_form(&shelf, How::Done, false, &now, Colors::Plain);
        let Some(terminal_choice::Item::Checkboxes { options, .. }) =
            form.items.iter().find(|item| matches!(item, terminal_choice::Item::Checkboxes { .. }))
        else {
            panic!("no reminders")
        };
        let boxed: Vec<(Option<&str>, &str)> = options
            .iter()
            .map(|option| (option.heading.as_deref(), option.name.as_str()))
            .collect();
        assert_eq!(boxed, [(Some("appointments (1)"), "Vet")]);
        assert_eq!(names(&offered.boxes), ["Vet"]);
        assert_eq!(names(&offered.missed), ["Optician", "Fete", "Dentist"]);
        let steps = ["missed", "done", "skipped"];
        assert_eq!(
            steppers(&form),
            [
                ("Thu 2020-03-05           appointments  Optician", steps.to_vec(), "missed"),
                ("Wed 2020-03-04           events        Fete", steps.to_vec(), "missed"),
                ("Mon 2020-03-02 at 10:30  appointments  Dentist", steps.to_vec(), "missed"),
            ]
        );
        let at = |found: fn(&terminal_choice::Item) -> bool| form.items.iter().position(found);
        let recurring = at(
            |item| matches!(item, terminal_choice::Item::Radio { label, .. } if label == RECURRING),
        );
        let heading = at(
            |item| matches!(item, terminal_choice::Item::Comment(text) if text.starts_with("Missed")),
        );
        let first = at(|item| matches!(item, terminal_choice::Item::Stepper { .. }));
        assert!(recurring < heading && heading.map(|at| at + 1) == first, "{:?}", form.items);
        assert_eq!(
            form.items[heading.unwrap()],
            terminal_choice::Item::Comment(
                "Missed: to-dos whose dates went by unmarked — ←/→ marks one done or skipped."
                    .into()
            ),
            "all of them offered: nothing more to say"
        );
    }

    /// What the marking form picks comes back by place: each ticked box's reminder as the radios
    /// say, then each missed to-do stepped to done or skipped — for good, as it has no round left
    /// to mark — and none left at missed.
    #[test]
    fn the_marking_form_reads_back_the_ticked_and_the_stepped() {
        let now = Zoned::now();
        let text = "pending = '''\n2020-03-02  Dentist\n2099-01-01  Vet\n2020-03-05  Optician\n2020-03-04  Fete\n'''\n";
        let shelf = shelf(&[("appointments.toml", text)]);
        let (mut form, offered) = marking_form(&shelf, How::Done, false, &now, Colors::Plain);
        for item in &mut form.items {
            match item {
                terminal_choice::Item::Checkboxes { options, .. } => options[0].checked = true,
                terminal_choice::Item::Radio { label, chosen, .. } if label == HOW => {
                    *chosen = Some(1);
                }
                _ => {}
            }
        }
        step(&mut form, "Thu 2020-03-05  appointments  Optician", "done");
        step(&mut form, "Mon 2020-03-02  appointments  Dentist", "skipped");
        let picked = picked_reminders(&form, offered);
        let picked: Vec<(&str, &str, How, bool)> = picked
            .iter()
            .map(|each| (each.topic.name.as_str(), each.reminder.as_str(), each.how, each.for_good))
            .collect();
        assert_eq!(
            picked,
            [
                ("appointments", "Vet", How::Skipped, false),
                ("appointments", "Optician", How::Done, true),
                ("appointments", "Dentist", How::Skipped, true),
            ],
            "Fete, left at missed, isn't marked"
        );
    }

    /// Past [`due::MISSED_SHOWN`] missed to-dos, the form steps the latest alone, and says where the
    /// rest are: in their topics' sections, ticked as any reminder is.
    #[test]
    fn only_the_latest_missed_to_dos_are_stepped() {
        let now = Zoned::now();
        let first = jiff::civil::date(2020, 1, 1);
        let rows: String = (1..=due::MISSED_SHOWN + 2)
            .map(|day| {
                let date = first.checked_add(jiff::Span::new().days(day as i64)).unwrap();
                format!("{date}  To-do {day}\n")
            })
            .collect();
        let shelf = shelf(&[("errands.toml", &format!("pending = '''\n{rows}'''\n"))]);
        let (form, offered) = marking_form(&shelf, How::Done, false, &now, Colors::Plain);
        assert_eq!(names(&offered.boxes), ["To-do 1", "To-do 2"], "the oldest");
        assert_eq!(offered.missed.len(), due::MISSED_SHOWN);
        assert_eq!(steppers(&form).len(), due::MISSED_SHOWN);
        assert_eq!(
            offered.missed[0].1.what,
            format!("To-do {}", due::MISSED_SHOWN + 2),
            "newest first"
        );
        let heading = form.items.iter().find_map(|item| match item {
            terminal_choice::Item::Comment(text) if text.starts_with("Missed") => Some(text),
            _ => None,
        });
        let rest = format!(
            "\nThe latest {} of {}: the rest are in their topics' sections.",
            due::MISSED_SHOWN,
            due::MISSED_SHOWN + 2
        );
        assert!(heading.is_some_and(|text| text.ends_with(&rest)), "{heading:?}");
    }

    /// The done view's form: a folding section per topic, titled with its name and count, its
    /// marks latest first, each noted with the list's columns — and what is ticked comes back by
    /// place, two marks of one reminder told apart.
    #[test]
    fn the_done_form_sections_marks_and_reads_back_by_place() {
        let mut shelf = shelf(&[
            ("bills.toml", "recurring = true\npending = '''\n* * 1 * *  Rent\n'''\n"),
            ("housefix.toml", "pending = '''\n-  Paint\n'''\n"),
        ]);
        let mark = |reminder: &str, due: Option<&str>, row: Option<&str>| Entry {
            reminder: reminder.to_owned(),
            marked: "2026-12-03T05:57:00+00:00[UTC]".to_owned(),
            how: How::Done,
            due: due.map(str::to_owned),
            row: row.map(str::to_owned),
        };
        shelf[0].1.entries =
            vec![mark("Rent", Some("2026-11-01"), None), mark("Rent", Some("2026-12-01"), None)];
        shelf[1].1.entries = vec![mark("Fix the door", None, Some("-  Fix the door"))];
        let (mut form, marks) = marks_form(&shelf, Colors::Plain);
        assert!(form.collapsible);
        {
            let Some(terminal_choice::Item::Checkboxes { label, options }) = form
                .items
                .iter_mut()
                .find(|item| matches!(item, terminal_choice::Item::Checkboxes { .. }))
            else {
                panic!("no marks")
            };
            assert_eq!(label, "", "the headings title it");
            let listed: Vec<(Option<&str>, &str, String)> = options
                .iter()
                .map(|option| {
                    let note = option.note.as_deref().unwrap_or("");
                    let words = note.split_whitespace().collect::<Vec<_>>().join(" ");
                    (option.heading.as_deref(), option.name.as_str(), words)
                })
                .collect();
            assert_eq!(
                listed,
                [
                    (
                        Some("bills (2)"),
                        "Rent",
                        "(due Tue 2026-12-01) handled 2026-12-03_05:57".into()
                    ),
                    (None, "Rent", "(due Sun 2026-11-01) handled 2026-12-03_05:57".into()),
                    (Some("housefix (1)"), "Fix the door", "done 2026-12-03_05:57".into()),
                ],
                "latest first"
            );
            let column = |word: &str| {
                let at = |option: &terminal_choice::Choice| option.note.as_deref()?.find(word);
                options.iter().filter_map(at).collect::<Vec<_>>()
            };
            let statuses = [column("handled"), column("done")].concat();
            assert_eq!(statuses.len(), 3);
            assert!(statuses.iter().all(|at| *at == statuses[0]), "lined up: {statuses:?}");
            let stamps = column("2026-12-03_05:57");
            assert!(stamps.iter().all(|at| *at == stamps[0]), "lined up: {stamps:?}");
            options[1].checked = true;
            options[2].checked = true;
        }
        let ticked = ticked_marks(&form, marks);
        let picked: Vec<(&str, &str, Option<&str>)> = ticked
            .iter()
            .map(|(topic, entry)| {
                (topic.name.as_str(), entry.reminder.as_str(), entry.due.as_deref())
            })
            .collect();
        assert_eq!(
            picked,
            [("bills", "Rent", Some("2026-11-01")), ("housefix", "Fix the door", None)],
            "the earlier Rent, not the later"
        );
    }

    /// The settings form's stepper `label`, put on `value`.
    fn step(form: &mut terminal_choice::Form, label: &str, value: &str) {
        let stepper = form.items.iter_mut().find_map(|item| match item {
            terminal_choice::Item::Stepper { label: at, options, chosen } if at == label => {
                Some((options, chosen))
            }
            _ => None,
        });
        let (options, chosen) = stepper.unwrap_or_else(|| panic!("no stepper {label}"));
        *chosen = options.iter().position(|option| option == value).expect(value);
    }

    /// A topic's settings form opens on its settings, in the files' words, then the box to open
    /// its file after, ticked — and, untouched, reads back as the topic has them: nothing to write.
    #[test]
    fn the_settings_form_opens_on_the_topic_s_settings() {
        let shelf = shelf(&[(
            "bills.toml",
            "recurring = true\nnotice = \"5 days\"\nsticky = true\nurgency = 4\npending = '''\n1st  Rent\n'''\n",
        )]);
        let topic = &shelf[0].0;
        let form = topic_form(topic, &Zoned::now());
        let opened =
            [SET_RECURRING, SET_STICKY, SET_NOTICE, SET_URGENCY].map(|label| form.chosen(label));
        assert_eq!(opened, [Some("true"), Some("true"), Some("5 days"), Some("4 (pressing)")]);
        assert_eq!(form.checked(THEN), ["Then open bills.toml in your editor"]);
        assert!(opens_editor(&form));
        assert!(form_settings(&form).differing_from(&topic.settings).is_empty());
    }

    /// The form reads back as it is stepped — each setting as its stepper stands — and the box,
    /// cleared, opens nothing.
    #[test]
    fn the_settings_form_reads_back_as_it_is_stepped() {
        let defaults = settings::defaults();
        let mut form = settings_form(terminal_choice::Form::new(), defaults, &Zoned::now(), "x");
        step(&mut form, SET_RECURRING, "true");
        step(&mut form, SET_NOTICE, "2 weeks");
        step(&mut form, SET_URGENCY, "5 (ASAP)");
        let named: Vec<(&str, String)> = form_settings(&form)
            .differing_from(defaults)
            .into_iter()
            .map(|(key, value)| (key.name(), value))
            .collect();
        assert_eq!(
            named,
            [
                ("recurring", "true".to_owned()),
                ("notice", "\"2 weeks\"".to_owned()),
                ("urgency", "5".to_owned())
            ]
        );
        if let Some(terminal_choice::Item::Checkboxes { options, .. }) = form.items.last_mut() {
            options[0].checked = false;
        }
        assert!(!opens_editor(&form));
    }

    /// The form's notices are a file's own words, which read back as they are said, shortest
    /// first; a topic's own notice joins them where its length falls, and one of them isn't said
    /// twice. Untouched, a notice of its own reads back as the topic's.
    #[test]
    fn the_form_s_notices_run_shortest_first_the_topic_s_own_among_them() {
        let now = Zoned::now();
        let read: Vec<jiff::Span> =
            NOTICES.iter().map(|text| settings::notice(text).unwrap()).collect();
        let said: Vec<String> = read.iter().map(|notice| settings::notice_words(*notice)).collect();
        assert_eq!(said, NOTICES, "said as written");
        for pair in read.windows(2) {
            assert!(pair[0].compare((pair[1], &now)).unwrap().is_lt(), "{pair:?}");
        }
        let words = |own: &str| -> Vec<String> {
            let own = settings::notice(own).unwrap();
            notices(own, &now).into_iter().map(settings::notice_words).collect()
        };
        assert_eq!(words("1 day"), NOTICES);
        assert_eq!(words("P1W"), NOTICES, "a week, however it is written");
        assert_eq!(words("90 minutes")[..3], ["0 days", "90 minutes", "12 hours"]);
        assert_eq!(words("36 hours")[2..5], ["1 day", "36 hours", "2 days"]);
        assert_eq!(words("10 days")[6..], ["1 week", "10 days", "2 weeks", "1 month"]);
        assert_eq!(words("2 months").last().map(String::as_str), Some("2 months"));
        for own in ["10 days", "36 hours", "P1W", "90m", "2 months"] {
            let topic = Topic::parse(Path::new("/r/x.toml"), format!("notice = \"{own}\"\n"));
            let form = topic_form(&topic, &now);
            assert!(form_settings(&form).differing_from(&topic.settings).is_empty(), "{own}");
        }
    }

    /// A new topic's form asks its name first, in a field that takes only what a file's name can
    /// be; then its settings, at their defaults.
    #[test]
    fn a_new_topic_s_form_asks_its_name_first() {
        let form = new_topic_form(&Zoned::now());
        let first =
            form.items.iter().find(|item| !matches!(item, terminal_choice::Item::Comment(_)));
        assert!(
            matches!(
                first,
                Some(terminal_choice::Item::Text {
                    label,
                    accepts: terminal_choice::Accepts::FileName,
                    ..
                }) if label == NAME
            ),
            "{first:?}"
        );
        assert!(form_settings(&form).differing_from(settings::defaults()).is_empty());
        assert_eq!(form.checked(THEN), ["Then open its file in your editor"]);
    }
}
