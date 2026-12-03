//! The command line, as a library: all the `terminalert` binary is, and what a program embedding
//! terminalert — bashrs — reuses rather than restating the commands.
//!
//! Each command's arguments are a struct of their own, the folder among them ([`Folder`]), so a
//! program that lifts one command into a command of its own gets every option it takes, and can
//! hand it a folder of its own. [`Command::run`] does what a command says and returns the exit
//! status as a plain number. The commands' names are working names — each is its variant here.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use clap::{Args, ColorChoice, Parser, Subcommand};
use jiff::Zoned;

use crate::done::{Entry, How, Record};
use crate::error::{Error, Result};
use crate::render::{self, Colors};
use crate::topic::Topic;
use crate::{due, folder, marking};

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
    /// Mark reminders done or skipped: picked in a form, or named.
    Mark(MarkArgs),
    /// What was marked — done, skipped, handled or postponed — and undoing it: on a terminal, a
    /// form of each topic's marks, ticked to undo; otherwise, the list; with --undo, one by name.
    Done(DoneArgs),
    /// Spell out each topic's schedule: every timing in words with its next dates, and every
    /// problem in its file.
    Schedule(TopicsArgs),
    /// Open a topic's file in your editor: picked from a menu, or named — or a new topic, made
    /// from the template. Its problems are told once the editor closes.
    Edit(EditArgs),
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
            Command::Edit(args) => edit(&args),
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
    let schedules: Vec<String> =
        shelf.iter().map(|(topic, record)| render::schedule(topic, record, now, colors)).collect();
    if schedules.is_empty() {
        println!("No topics yet.");
    }
    print!("{}", schedules.join("\n"));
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
    let named = Picked {
        reminders: Vec::new(),
        how: if args.skipped { How::Skipped } else { How::Done },
        for_good: args.for_good,
    };
    let picked = match (&args.topic, &args.reminder) {
        (Some(_), Some(reminder)) => {
            Picked { reminders: vec![(&shelf[0].0, reminder.clone())], ..named }
        }
        _ => match pick_reminders(&shelf, named, now) {
            Ok(Some(picked)) => picked,
            Ok(None) => {
                eprintln!("Nothing marked.");
                return Exit::Clean;
            }
            Err(err) => return fatal(&err),
        },
    };
    let mut exit = Exit::Clean;
    for (topic, what) in picked.reminders {
        let done = topic
            .reminder(&what)
            .ok_or_else(|| Error::NoReminder { topic: topic.name.clone(), reminder: what.clone() })
            .and_then(|reminder| marking::mark(topic, reminder, picked.how, picked.for_good, now));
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
    let marked = shelf.iter().any(|(_, record)| !record.entries.is_empty());
    // Off a terminal — piped, or a script — and with nothing to pick, the view is the list.
    let picking = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if args.reminder.is_none() && !(picking && marked) {
        print!("{}", render::done_list(&shelf, args.color.colors()));
        return Exit::Clean;
    }
    let picked: Vec<(&Topic, Entry)> = match (&args.topic, &args.reminder) {
        (Some(_), Some(reminder)) => {
            let (topic, record) = &shelf[0];
            match record.entries.iter().rev().find(|entry| &entry.reminder == reminder) {
                Some(entry) => vec![(topic, entry.clone())],
                None => {
                    return fatal(&Error::NoReminder {
                        topic: topic.name.clone(),
                        reminder: reminder.clone(),
                    });
                }
            }
        }
        _ => match pick_marks(&shelf) {
            Ok(Some(picked)) => picked,
            Ok(None) => {
                eprintln!("Nothing undone.");
                return Exit::Clean;
            }
            Err(err) => return fatal(&err),
        },
    };
    let mut exit = Exit::Clean;
    for (topic, entry) in picked {
        match marking::undo(topic, &entry) {
            Ok(()) => println!("{}", render::undone(&topic.name, &entry)),
            Err(err) => exit = fatal(&err),
        }
    }
    exit
}

fn edit(args: &EditArgs) -> Exit {
    let dir = match args.folder.path() {
        Ok(dir) => dir,
        Err(err) => return fatal(&err),
    };
    let picked = match &args.topic {
        Some(name) => folder::topic_file(&dir, name).map(Some),
        None => pick_topic(&dir),
    };
    let path = match picked {
        Ok(Some(path)) => path,
        Ok(None) => {
            eprintln!("Nothing opened.");
            return Exit::Clean;
        }
        Err(err) => return fatal(&err),
    };
    let topic = match open_in_editor(&path).and_then(|()| Topic::read(&path)) {
        Ok(topic) => topic,
        Err(err) => return fatal(&err),
    };
    let problems = render::problems(&topic);
    for line in &problems {
        eprintln!("{line}");
    }
    if problems.is_empty() { Exit::Clean } else { Exit::Problems }
}

/// What to mark, and how.
struct Picked<'a> {
    reminders: Vec<(&'a Topic, String)>,
    how: How,
    for_good: bool,
}

/// The reminders to mark, and how, picked in a form that opens with `given`'s how — `None` when
/// it's left without submitting.
fn pick_reminders<'a>(
    shelf: &'a [(Topic, Record)],
    given: Picked<'a>,
    now: &Zoned,
) -> Result<Option<Picked<'a>>> {
    let mut form = marking_form(shelf, given.how, given.for_good, now);
    if !run_form(&mut form, NAME_THE_REMINDER)? {
        return Ok(None);
    }
    let how = match form.chosen(HOW) {
        Some(chosen) if chosen == How::Skipped.word() => How::Skipped,
        Some(_) => How::Done,
        None => given.how,
    };
    let for_good = form.chosen(RECURRING) == Some(FOR_GOOD);
    // The form's boxes are the reminders, in the order it lists them: the topics', each topic's in
    // its file's order — read by place, as two topics may each have a reminder of one name.
    let ticked = form.items.iter().flat_map(|item| match item {
        terminal_choice::Item::Checkboxes { options, .. } => {
            options.iter().map(|option| option.checked).collect()
        }
        _ => Vec::new(),
    });
    let reminders = shelf
        .iter()
        .flat_map(|(topic, _)| topic.reminders.iter().map(move |each| (topic, each.what.clone())))
        .zip(ticked)
        .filter_map(|(reminder, ticked)| ticked.then_some(reminder))
        .collect();
    Ok(Some(Picked { reminders, how, for_good }))
}

/// The marking form: how to mark first, opening on `how` (done, unless asked to skip); then every
/// reminder of the topics, a section per topic that folds away — titled with its name and how many
/// reminders it has — each noted with when it comes and, while due, how it stands; then whether a
/// recurring reminder goes for good, opening on `for_good`.
fn marking_form(
    shelf: &[(Topic, Record)],
    how: How,
    for_good: bool,
    now: &Zoned,
) -> terminal_choice::Form {
    let form = terminal_choice::Form::new()
        .title("Mark reminders")
        .comment("Tick what to mark, choose how, then Submit — Esc leaves everything as it is.");
    let hows = [How::Done, How::Skipped];
    let mut form =
        radio(form, HOW, &hows.map(How::word), hows.iter().position(|each| *each == how));
    let mut reminders = Vec::new();
    let colors = Color::default().colors();
    for (topic, record) in shelf {
        for (at, reminder) in topic.reminders.iter().enumerate() {
            let state = due::state(reminder, &topic.settings, record.round(&reminder.what), now);
            let mut choice = terminal_choice::Choice::named(reminder.what.clone()).note(
                render::mark_note(&reminder.timing, &state, topic.settings.urgency, now, colors),
            );
            if at == 0 {
                choice = choice.heading(format!("{} ({})", topic.name, topic.reminders.len()));
            }
            reminders.push(choice);
        }
    }
    if !reminders.is_empty() {
        // One group, no label of its own: the topics' headings title it, each folding its topic.
        form = form.choices("", reminders).collapsible();
    }
    radio(form, RECURRING, &[THIS_ROUND, FOR_GOOD], Some(usize::from(for_good)))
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

/// The marks to undo, picked in the done view's form: a section per topic that folds away, titled
/// with its name and how many marks it has, latest first, each noted as the list prints it —
/// `None` when it's left without submitting.
fn pick_marks(shelf: &[(Topic, Record)]) -> Result<Option<Vec<(&Topic, Entry)>>> {
    let marks: Vec<(&Topic, &Entry)> = shelf
        .iter()
        .flat_map(|(topic, record)| record.entries.iter().rev().map(move |entry| (topic, entry)))
        .collect();
    let widths = render::mark_widths(marks.iter().map(|(_, entry)| *entry));
    let colors = Color::default().colors();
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
    let mut form = terminal_choice::Form::new()
        .title("Marked reminders")
        .comment("Tick what to undo, then Submit — Esc leaves everything as it is.")
        .choices("", options)
        .collapsible();
    if !run_form(&mut form, NAME_THE_REMINDER)? {
        return Ok(None);
    }
    // Read by place, as the marking form is: one reminder may have several marks.
    let ticked = form.items.iter().flat_map(|item| match item {
        terminal_choice::Item::Checkboxes { options, .. } => {
            options.iter().map(|option| option.checked).collect()
        }
        _ => Vec::new(),
    });
    let picked = marks
        .into_iter()
        .zip(ticked)
        .filter(|(_, ticked)| *ticked)
        .map(|((topic, entry), _)| (topic, entry.clone()))
        .collect();
    Ok(Some(picked))
}

/// The marking form's radio groups, around its reminders. A radio rather than a box for "for good",
/// so Ctrl+A — which ticks every box in a form — can't take recurring reminders out with the rest.
const HOW: &str = "Mark as";
const RECURRING: &str = "Recurring reminders";
const THIS_ROUND: &str = "this round";
const FOR_GOOD: &str = "for good: out of their files";

/// The topic's file to open, picked by its number — or a new topic's, at 0, named and made from
/// the template; `None` when it's left without one.
fn pick_topic(dir: &Path) -> Result<Option<PathBuf>> {
    let files = folder::topic_files(dir)?;
    let mut menu = files
        .iter()
        .fold(terminal_choice::Menu::new(WHICH_TOPIC).zeroth(NEW_TOPIC), |menu, file| {
            menu.pick(file.file_name().unwrap_or_default().to_string_lossy())
        });
    // The zeroth pick is the new topic; each file's number is its index, from 1.
    let Some(at) = run_menu(&mut menu, NAME_THE_TOPIC)? else {
        return Ok(None);
    };
    if let Some(file) = at.checked_sub(1).and_then(|at| files.get(at)) {
        return Ok(Some(file.clone()));
    }
    let Some(name) = ask_new_name(dir)? else {
        return Ok(None);
    };
    let path = folder::new_topic(dir, &name)?;
    println!("{}", render::made(&path));
    Ok(Some(path))
}

/// A new topic's name, typed in a form that warns, as it is typed, of a name that can't be one —
/// and comes back while one is submitted; `None` when it's left without one.
fn ask_new_name(dir: &Path) -> Result<Option<String>> {
    let mut form = terminal_choice::Form::new()
        .title("A new topic")
        .comment("Its name is its file's: `car` makes car.toml. Type it, then Submit — Esc makes nothing.")
        .text(NAME, "");
    let typed = |form: &terminal_choice::Form| {
        folder::topic_name(form.text_value(NAME).unwrap_or_default()).to_owned()
    };
    let mut submitted = false;
    loop {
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
            return Ok(Some(name));
        }
        submitted = true;
    }
}

/// The editing menu's and form's words.
const WHICH_TOPIC: &str = "Which topic's file to open?";
const NEW_TOPIC: &str = "[NEW] from template";
const NAME: &str = "Name";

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
        let form = |how, for_good| marking_form(&shelf, how, for_good, &now);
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
        let form = marking_form(&shelf, How::Done, false, &now);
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
        assert_eq!(listed[1], (Some("house-setups (2)"), "Paint", "whenever"));
        assert_eq!(listed[2].0, None, "a heading opens its topic's section");
        assert!(listed[0].2.starts_with("weekly, on Monday"), "{:?}", listed[0]);
        assert!(
            listed[2].2.starts_with("on ") && listed[2].2.ends_with(" · today"),
            "{:?}",
            listed[2]
        );
    }
}
