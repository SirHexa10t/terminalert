//! The binary, driven as a user drives it: a folder of files, the commands, what they print and
//! what they leave on disk. Dates are written relative to today, so the tests hold any day.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A scratch folder of reminder files, removed when dropped.
struct Folder {
    dir: PathBuf,
}

impl Folder {
    fn new(tag: &str) -> Folder {
        let dir =
            std::env::temp_dir().join(format!("terminalert_cli_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder { dir }
    }

    fn write(&self, name: &str, text: &str) -> &Folder {
        std::fs::write(self.dir.join(name), text).unwrap();
        self
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap()
    }

    /// `terminalert ARGS --folder <this>`.
    fn run(&self, args: &[&str]) -> Output {
        terminalert(args, Some(&self.dir), None)
    }

    /// `terminalert edit ARGS --folder <this>`, with `editor` as `$EDITOR` — always one, so no
    /// test falls back to the desktop's opener.
    fn edit(&self, args: &[&str], editor: &str) -> Output {
        let mut command = command(&[&["edit"], args].concat());
        command.arg("--folder").arg(&self.dir).env("EDITOR", editor);
        command.output().unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `terminalert ARGS`, handed `folder` with `--folder`, or `config_dir` as
/// `TERMINALERT_CONFIG_DIR` — never the real user's.
fn terminalert(args: &[&str], folder: Option<&Path>, config_dir: Option<&Path>) -> Output {
    let mut command = command(args);
    if let Some(folder) = folder {
        command.arg("--folder").arg(folder);
    }
    if let Some(dir) = config_dir {
        command.env("TERMINALERT_CONFIG_DIR", dir);
    }
    command.output().unwrap()
}

/// `terminalert ARGS`, its environment never the real user's: no folder of theirs, no colours.
fn command(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_terminalert"));
    command
        .args(args)
        .env_remove("TERMINALERT_CONFIG_DIR")
        .env("XDG_CONFIG_HOME", "/nonexistent")
        .env("NO_COLOR", "1");
    command
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Today plus `days`, as a timing writes a yearly date: `MM-DD`.
fn month_day(days: i64) -> String {
    let date = jiff::Zoned::now().date().checked_add(jiff::Span::new().days(days)).unwrap();
    format!("{:02}-{:02}", date.month(), date.day())
}

/// Today plus `days`, as a timing writes a full date.
fn full_date(days: i64) -> String {
    jiff::Zoned::now().date().checked_add(jiff::Span::new().days(days)).unwrap().to_string()
}

/// What is due prints as alerts — a listed reminder as a sentence, the chores as a count. With
/// nothing due, a shell's start (`--quiet`) hears nothing, and anyone asking hears so.
#[test]
fn show_says_what_is_due_and_nothing_else() {
    let folder = Folder::new("show");
    let quiet = folder.run(&["show", "--quiet"]);
    assert_eq!(
        (stdout(&quiet), stderr(&quiet), quiet.status.code()),
        (String::new(), String::new(), Some(0))
    );
    assert_eq!(stdout(&folder.run(&["show"])), "Nothing due: no reminder has a date.\n");
    folder.write(
        "birthday.toml",
        &format!(
            "recurring = true\nnotice = \"1 week\"\npending = '''\n{}  Dana\n'''\n",
            month_day(1)
        ),
    );
    folder.write("housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
    let shown = folder.run(&["show"]);
    assert_eq!(
        stdout(&shown),
        "Upcoming in 1 day: birthday:Dana\nYou have 1 pending reminder for housefix.\n"
    );
    assert_eq!(shown.status.code(), Some(0));
    assert_eq!(stdout(&folder.run(&[])), stdout(&shown), "terminalert alone is show");
}

/// A broken file is told briefly, on stderr, and the rest still remind.
#[test]
fn show_tells_a_broken_file_briefly() {
    let folder = Folder::new("broken");
    folder.write("housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
    folder.write("bills.toml", "recurring = true\npending = '''\n-  Rent\n'''\n");
    let shown = folder.run(&["show"]);
    assert_eq!(stdout(&shown), "You have 1 pending reminder for housefix.\n");
    assert_eq!(
        stderr(&shown),
        "reminders: bills.toml, line 3: `-` (no timing) is for to-do files: in a recurring file, a reminder needs a timing to come back by\n"
    );
    assert_eq!(shown.status.code(), Some(1));
}

/// With --words, the schedule spells every timing out, with its next dates and every problem in
/// full.
#[test]
fn schedule_spells_timings_out() {
    let folder = Folder::new("schedule");
    folder.write("bills.toml", "recurring = true\nsticky = true\nurgency = 4\npending = '''\n* * 9 2-12/2 *  Water\n* * 32 * *  Broken\n'''\n");
    let schedule = folder.run(&["schedule", "bills", "--words"]);
    let said = stdout(&schedule);
    assert!(
        said.starts_with("bills.toml — recurring, sticky, notice 1 day, urgency 4 (pressing)\n"),
        "{said}"
    );
    assert!(said.contains("  Water  in even-months, on every 9th\n"), "{said}");
    assert!(said.contains("next: "), "{said}");
    assert!(said.contains("  line 6: can't read the cron `* * 32 * *`"), "{said}");
    assert_eq!(schedule.status.code(), Some(1));
}

/// The schedule groups the reminders by when they come next — a title over each group, empty
/// groups left out — then tells every file's problems, in full. The topics named alone are
/// grouped the same way; when they're one topic, its name isn't on every row.
#[test]
fn schedule_groups_every_reminder_by_when_it_comes() {
    let folder = Folder::new("grouped");
    folder.write(
        "deadlines.toml",
        &format!("sticky = true\npending = '''\n{}  Report\n'''\n", full_date(-3)),
    );
    folder.write(
        "appointments.toml",
        &format!(
            "pending = '''\n{}  Dentist  # bring the X-rays\n{}  Optician\n{}  Vet\n'''\n",
            full_date(0),
            full_date(20),
            full_date(-2)
        ),
    );
    folder.write("housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
    let schedule = |args: &[&str]| {
        let schedule = folder.run(args);
        let said = stdout(&schedule);
        let lines: Vec<String> = said
            .lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        let titles: Vec<String> =
            said.lines().filter(|line| !line.starts_with(' ')).map(str::to_owned).collect();
        (schedule.status.code(), said, lines, titles)
    };
    let (code, said, lines, titles) = schedule(&["schedule"]);
    assert_eq!(titles, ["Overdue", "Today", "Within 1 month", "Anytime", "Missed"], "{said}");
    let row = |after: &str| lines[lines.iter().position(|line| line == after).unwrap() + 1].clone();
    assert!(row("Overdue").starts_with("since ") && row("Overdue").contains(&full_date(-3)));
    assert!(row("Overdue").ends_with(" deadlines Report"), "{said}");
    assert_eq!(row("Today"), "today appointments Dentist bring the X-rays");
    assert!(row("Within 1 month").starts_with("in 20 days · "), "{said}");
    assert!(row("Within 1 month").ends_with(&format!("{} appointments Optician", full_date(20))));
    assert_eq!(row("Anytime"), "- housefix Fix the door");
    assert!(row("Missed").ends_with(&format!("{} appointments Vet", full_date(-2))), "{said}");
    assert_eq!(code, Some(0));
    let (code, said, lines, titles) = schedule(&["schedule", "appointments"]);
    assert_eq!(titles, ["Today", "Within 1 month", "Missed"], "{said}");
    let row = |after: &str| lines[lines.iter().position(|line| line == after).unwrap() + 1].clone();
    assert_eq!(row("Today"), "today Dentist bring the X-rays", "no topic column");
    assert!(row("Missed").ends_with(&format!(" {} Vet", full_date(-2))), "{said}");
    assert!(!said.contains("appointments"), "{said}");
    assert_eq!(code, Some(0));
    folder.write("bills.toml", "recurring = true\npending = '''\n-  Rent\n'''\n");
    let broken = folder.run(&["schedule"]);
    assert!(
        stdout(&broken).ends_with("Problems\n  bills.toml, line 3: `-` (no timing) is for to-do files: in a recurring file, a reminder needs a timing to come back by\n"),
        "{}",
        stdout(&broken)
    );
    assert_eq!(broken.status.code(), Some(1));
}

/// `annotate` writes each setting's value and each reminder's timing in words after it, as an
/// annotation — `#:` — where its line has no comment yet, lined up with the comments there, in the
/// topics named or --all of them; it leaves a line with a note, and a chore. Once done, there's
/// nothing more to annotate. It's told which topics, or --all, not both. A table it can't write
/// says so; a row it can't read is told.
#[test]
fn annotate_writes_settings_and_timings_in_words_where_lines_have_none() {
    let folder = Folder::new("annotate");
    folder.write(
        "bills.toml",
        "recurring = true\npending = '''\n1st  Rent\nlast  Power  # by the 25th\n'''\n",
    );
    folder.write("routine.toml", "recurring = true\npending = '''\nmon  Trash\n'''\n");
    folder.write("housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
    let annotated = folder.run(&["annotate", "bills"]);
    assert_eq!(
        (stdout(&annotated), annotated.status.code()),
        ("Annotated 1 setting and 1 reminder in bills.toml.\n".to_owned(), Some(0))
    );
    assert_eq!(
        folder.read("bills.toml"),
        "recurring = true  #: reminders repeat, each by its timing\npending = '''\n1st  Rent    #: monthly, on the 1st\nlast  Power  # by the 25th\n'''\n"
    );
    assert_eq!(folder.read("routine.toml"), "recurring = true\npending = '''\nmon  Trash\n'''\n");
    assert_eq!(
        stdout(&folder.run(&["annotate", "--all"])),
        "Annotated 1 setting and 1 reminder in routine.toml.\n"
    );
    assert_eq!(folder.read("housefix.toml"), "pending = '''\n-  Fix the door\n'''\n", "a chore");
    let again = folder.run(&["annotate", "-a"]);
    assert_eq!(
        (stdout(&again), again.status.code()),
        (
            "Nothing to annotate: every setting and timing is annotated already, or has a note of its own.\n"
                .to_owned(),
            Some(0)
        )
    );
    for unclear in [&["annotate"][..], &["annotate", "bills", "--all"]] {
        let refused = folder.run(unclear);
        assert!(stderr(&refused).contains("--all"), "{unclear:?}: {}", stderr(&refused));
        assert_eq!(refused.status.code(), Some(2), "{unclear:?}");
    }
    folder.write("quoted.toml", "recurring = true\npending = \"\"\"\nmon  Trash\n\"\"\"\n");
    let unwritable = folder.run(&["annotate", "--all"]);
    assert!(
        stderr(&unwritable).contains("quoted.toml's table isn't between ''' marks"),
        "{}",
        stderr(&unwritable)
    );
    assert_eq!(unwritable.status.code(), Some(2));
    let fresh = Folder::new("annotate_broken");
    fresh.write("bills.toml", "recurring = true\npending = '''\n1st  Rent\n-  Gym\n'''\n");
    fresh.write("unread.toml", "recurring = \npending = '''\n1st  Rent\n'''\n");
    let broken = fresh.run(&["annotate", "--all"]);
    assert_eq!(stdout(&broken), "Annotated 1 setting and 1 reminder in bills.toml.\n");
    assert!(
        stderr(&broken).starts_with("bills.toml, line 4: `-` (no timing)"),
        "{}",
        stderr(&broken)
    );
    assert!(stderr(&broken).contains("unread.toml, line 1:"), "{}", stderr(&broken));
    assert_eq!(broken.status.code(), Some(1));
    assert_eq!(
        fresh.read("bills.toml"),
        "recurring = true  #: reminders repeat, each by its timing\npending = '''\n1st  Rent  #: monthly, on the 1st\n-  Gym\n'''\n"
    );
    assert_eq!(
        fresh.read("unread.toml"),
        "recurring = \npending = '''\n1st  Rent\n'''\n",
        "a file that doesn't read as TOML is left as it is"
    );
}

/// With --explicit, the settings a file leaves out are written first, at their defaults —
/// "(default)" in their annotations. A `#` comment that says the words annotate writes becomes an
/// annotation, lined up with the rest; with --force, one that doesn't is written over too, a note
/// of the user's own. The short flags combine.
#[test]
fn annotate_writes_defaults_explicitly_and_over_comments_by_force() {
    let folder = Folder::new("annotate_flags");
    folder.write(
        "bills.toml",
        "recurring = true\nurgency = 4  # pressing\npending = '''\n1st  Rent  # rent\n'''\n",
    );
    let explicit = folder.run(&["annotate", "bills", "--explicit"]);
    assert_eq!(
        (stdout(&explicit), explicit.status.code()),
        (
            "Annotated 4 settings in bills.toml (2 settings added at their defaults, 1 annotation refreshed).\n"
                .to_owned(),
            Some(0)
        )
    );
    let explicit_text = concat!(
        "recurring = true  #: reminders repeat, each by its timing\n",
        "urgency = 4       #: pressing\n",
        "notice = \"1 day\"  #: (default) starts reminding 1 day ahead of a date\n",
        "sticky = false    #: (default) stops once its date has passed\n",
        "pending = '''\n",
        "1st  Rent  # rent\n",
        "'''\n",
    );
    assert_eq!(folder.read("bills.toml"), explicit_text);
    let forced = folder.run(&["annotate", "-ef", "bills"]);
    assert_eq!(
        stdout(&forced),
        "Annotated 1 reminder in bills.toml (1 comment replaced).\n",
        "every setting written, each annotated already"
    );
    assert_eq!(
        folder.read("bills.toml"),
        explicit_text.replace("# rent", "#: monthly, on the 1st"),
        "a note of the user's own, written over"
    );
    assert_eq!(
        stdout(&folder.run(&["annotate", "-af"])),
        "Nothing to annotate: every setting and timing is annotated already.\n"
    );
}

/// A reminder named is marked without a form: a to-do leaves its file for its record, and undoing
/// puts it back.
#[test]
fn a_named_reminder_is_marked_and_unmarked() {
    let folder = Folder::new("mark");
    let text = "# my chores\npending = '''\n-  Fix the door   # the hinge\n-  Paint\n'''\n";
    folder.write("housefix.toml", text);
    let marked = folder.run(&["mark", "housefix", "Fix the door"]);
    assert_eq!(
        stdout(&marked),
        "Marked housefix:Fix the door done — taken out of its file, kept in its record.\n"
    );
    assert_eq!(folder.read("housefix.toml"), "# my chores\npending = '''\n-  Paint\n'''\n");
    assert!(folder.read("housefix.done").contains("row = \"-  Fix the door   # the hinge\""));
    let undone = folder.run(&["done", "housefix", "Fix the door", "--undo"]);
    assert!(
        stdout(&undone).starts_with("Undid housefix:Fix the door, done on "),
        "{}",
        stdout(&undone)
    );
    assert_eq!(
        folder.read("housefix.toml"),
        "# my chores\npending = '''\n-  Paint\n-  Fix the door   # the hinge\n'''\n"
    );
}

/// A recurring reminder's round is marked, skipped or done, and the reminder stays in its file.
#[test]
fn a_round_is_marked_and_the_reminder_stays() {
    let folder = Folder::new("round");
    let text = format!(
        "recurring = true\nsticky = true\npending = '''\n{}  Insurance\n'''\n",
        month_day(-3)
    );
    folder.write("bills.toml", &text);
    assert!(stdout(&folder.run(&["show"])).contains("(1 overdue)"), "overdue from its latest date");
    let marked = folder.run(&["mark", "bills", "Insurance", "--skipped"]);
    assert!(
        stdout(&marked).starts_with("Marked bills:Insurance postponed — the round of "),
        "{}",
        stdout(&marked)
    );
    assert_eq!(folder.read("bills.toml"), text);
    assert_eq!(
        stdout(&folder.run(&["show"])),
        "Nothing due within 1 day.\n",
        "the default notice's"
    );
}

/// A recurring reminder named while nothing of it shows isn't marked: its next round is marked
/// ahead of time with --ahead alone, so marking twice can't quietly take the next round. Undoing
/// that early mark goes back to the round before it, which stays handled.
#[test]
fn a_named_round_ahead_takes_ahead_and_undoes_back_a_round() {
    let folder = Folder::new("ahead");
    let text = format!(
        "recurring = true\nsticky = true\npending = '''\n{}  Insurance\n'''\n",
        month_day(-3)
    );
    folder.write("bills.toml", &text);
    folder.run(&["mark", "bills", "Insurance"]);
    let before = folder.read("bills.done");
    let again = folder.run(&["mark", "bills", "Insurance"]);
    assert!(
        stderr(&again).starts_with("error: \"Insurance\" isn't due in bills — its next round is "),
        "{}",
        stderr(&again)
    );
    assert!(stderr(&again).ends_with(": --ahead marks it ahead of time\n"), "{}", stderr(&again));
    assert_eq!(again.status.code(), Some(2));
    assert_eq!(folder.read("bills.done"), before, "nothing marked");
    let ahead = folder.run(&["mark", "bills", "Insurance", "--ahead"]);
    assert!(
        stdout(&ahead).starts_with("Marked bills:Insurance handled — the round of "),
        "{}",
        stdout(&ahead)
    );
    folder.run(&["done", "bills", "Insurance", "--undo"]);
    assert_eq!(
        stdout(&folder.run(&["show"])),
        "Nothing due within 1 day.\n",
        "the round before is handled still"
    );
    let alone = folder.run(&["mark", "--ahead"]);
    assert_eq!(alone.status.code(), Some(2), "--ahead names a reminder: {}", stderr(&alone));
    let both = folder.run(&["mark", "bills", "Insurance", "--ahead", "--for-good"]);
    assert_eq!(both.status.code(), Some(2), "ahead of a round, or out for good: {}", stderr(&both));
}

/// `done TOPIC REMINDER --undo` undoes the reminder's latest mark: a round undone makes it due
/// again.
#[test]
fn done_undoes_a_round_by_name() {
    let folder = Folder::new("done_round");
    let text = format!(
        "recurring = true\nsticky = true\npending = '''\n{}  Insurance\n'''\n",
        month_day(-3)
    );
    folder.write("bills.toml", &text);
    folder.run(&["mark", "bills", "Insurance"]);
    let undone = folder.run(&["done", "bills", "Insurance", "--undo"]);
    assert!(
        stdout(&undone).starts_with("Undid bills:Insurance, handled on "),
        "{}",
        stdout(&undone)
    );
    assert_eq!(undone.status.code(), Some(0));
    assert!(stdout(&folder.run(&["show"])).contains("(1 overdue)"), "due again");
    assert_eq!(folder.read("bills.toml"), text, "its file untouched throughout");
}

/// What `done` can't read or undo it says: a record it can't read is told beside the list — never
/// taken for nothing marked — and a mark that isn't there, or a topic, is an error.
#[test]
fn done_says_what_it_can_t_read_or_undo() {
    let folder = Folder::new("done_errors");
    folder.write("housefix.toml", "pending = '''\n-  Paint\n'''\n");
    let never = folder.run(&["done", "housefix", "Paint", "--undo"]);
    assert_eq!(stderr(&never), "error: \"Paint\" has no mark in housefix to undo\n");
    assert_eq!(never.status.code(), Some(2));
    let no_topic = folder.run(&["done", "bils"]);
    assert!(stderr(&no_topic).starts_with("error: no topic bils: "), "{}", stderr(&no_topic));
    assert_eq!(no_topic.status.code(), Some(2));
    let bare = folder.run(&["done", "--undo"]);
    assert_eq!(bare.status.code(), Some(2), "--undo names a reminder: {}", stderr(&bare));
    folder.write("housefix.done", "not = [toml");
    let listed = folder.run(&["done"]);
    assert_eq!(stdout(&listed), "Nothing marked yet.\n");
    assert!(stderr(&listed).starts_with("can't read "), "{}", stderr(&listed));
    assert!(stderr(&listed).contains("housefix.done (terminalert keeps it"), "{}", stderr(&listed));
    assert_eq!(listed.status.code(), Some(1));
    let by_name = folder.run(&["done", "housefix", "Paint", "--undo"]);
    assert!(stderr(&by_name).starts_with("error: can't read "), "{}", stderr(&by_name));
    assert_eq!(by_name.status.code(), Some(2));
    assert_eq!(folder.read("housefix.done"), "not = [toml", "never written over");
}

/// Picking needs a terminal; without one, it says what to do instead.
#[test]
fn picking_without_a_terminal_says_to_name_the_reminder() {
    let folder = Folder::new("picking");
    folder.write("housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
    let picked = folder.run(&["mark"]);
    assert_eq!(
        stderr(&picked),
        "error: picking needs a terminal — or name the TOPIC and the REMINDER\n"
    );
    assert_eq!(picked.status.code(), Some(2));
}

/// A named topic opens in the editor; once it closes, the file is read and its problems told —
/// nothing, when it reads cleanly. An editor that can't run, or fails, says so.
#[test]
fn edit_opens_the_file_then_tells_its_problems() {
    let folder = Folder::new("edit");
    folder.write("housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
    folder.write("bills.toml", "urgency = 9\npending = '''\n-  Rent\n'''\n");
    let clean = folder.edit(&["housefix"], " true ");
    assert_eq!((stdout(&clean), stderr(&clean)), (String::new(), String::new()));
    assert_eq!(clean.status.code(), Some(0));
    assert_eq!(folder.read("housefix.toml"), "pending = '''\n-  Fix the door\n'''\n", "untouched");
    let broken = folder.edit(&["bills"], "true");
    assert_eq!(
        stderr(&broken),
        "bills.toml, line 1: urgency 9 isn't one: it's 1 (whenever) to 5 (ASAP)\n"
    );
    assert_eq!(broken.status.code(), Some(1));
    let failed = folder.edit(&["housefix"], "false");
    assert!(
        stderr(&failed).starts_with("error: false ended with exit status: 1, so "),
        "{}",
        stderr(&failed)
    );
    assert!(stderr(&failed).ends_with("housefix.toml wasn't checked\n"), "{}", stderr(&failed));
    assert_eq!(failed.status.code(), Some(2));
    // Through the shell, a missing editor is the shell's "not found", its status 127.
    let missing = folder.edit(&["housefix"], "/nonexistent/editor");
    assert!(stderr(&missing).contains("/nonexistent/editor"), "{}", stderr(&missing));
    assert!(
        stderr(&missing).contains("error: /nonexistent/editor ended with exit status: 127, so "),
        "{}",
        stderr(&missing)
    );
    assert_eq!(missing.status.code(), Some(2));
    let no_topic = folder.edit(&["bils"], "true");
    assert!(
        stderr(&no_topic).starts_with("error: no topic bils: no bils.toml in "),
        "{}",
        stderr(&no_topic)
    );
    assert_eq!(no_topic.status.code(), Some(2));
}

/// `$EDITOR` runs through the shell, as git runs it: the editor's flags can be written in it, and
/// the file arrives as one argument, spaces and all — `test -f` succeeds only on a whole path.
#[test]
fn edit_takes_the_editor_s_flags_and_the_file_whole() {
    let folder = Folder::new("edit_flags");
    folder.write("car tax.toml", "pending = '''\n-  Pay it\n'''\n");
    let flagged = folder.edit(&["car tax"], "true --wait");
    assert_eq!((stderr(&flagged), flagged.status.code()), (String::new(), Some(0)));
    let whole = folder.edit(&["car tax"], "test -f");
    assert_eq!((stderr(&whole), whole.status.code()), (String::new(), Some(0)));
}

/// Picking a topic — or making one — needs a terminal; without one, it says to name the topic.
#[test]
fn edit_without_a_terminal_says_to_name_the_topic() {
    let folder = Folder::new("edit_picking");
    folder.write("housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
    let picked = folder.edit(&[], "true");
    assert_eq!(stderr(&picked), "error: picking needs a terminal — or name the TOPIC\n");
    assert_eq!(picked.status.code(), Some(2));
}

/// What can't run says why, as an error, with exit status 2.
#[test]
fn what_can_t_run_says_why() {
    let folder = Folder::new("errors");
    folder.write("housefix.toml", "pending = '''\n-  Fix the door\n'''\n");
    let missing = folder.run(&["schedule", "bils"]);
    assert!(
        stderr(&missing).starts_with("error: no topic bils: no bils.toml in "),
        "{}",
        stderr(&missing)
    );
    assert_eq!(missing.status.code(), Some(2));
    let no_reminder = folder.run(&["mark", "housefix", "Paint"]);
    assert_eq!(stderr(&no_reminder), "error: no reminder \"Paint\" in housefix\n");
    let early = terminalert(&["--folder", folder.dir.to_str().unwrap(), "show"], None, None);
    assert!(stderr(&early).contains("options go after the command"), "{}", stderr(&early));
    assert_eq!(early.status.code(), Some(2));
}

/// Off a terminal, `done` lists each topic's marks, latest first — the reminder, the date its
/// mark was for, its status (finished done or skipped; a round handled or postponed) and when it
/// was marked — its columns lined up through the list. A topic narrows it; a reminder needs --undo.
#[test]
fn done_lists_what_was_marked() {
    let folder = Folder::new("done_list");
    folder.write("housefix.toml", "pending = '''\n-  Fix the door\n-  Paint\n'''\n");
    let bills = format!(
        "recurring = true\nsticky = true\npending = '''\n{}  Insurance\n'''\n",
        month_day(-3)
    );
    folder.write("bills.toml", &bills);
    assert_eq!(stdout(&folder.run(&["done"])), "Nothing marked yet.\n");
    folder.run(&["mark", "housefix", "Fix the door"]);
    folder.run(&["mark", "housefix", "Paint", "--skipped"]);
    folder.run(&["mark", "bills", "Insurance"]);
    let listed = stdout(&folder.run(&["done"]));
    let lines: Vec<&str> = listed.lines().collect();
    assert_eq!(lines.len(), 5, "{listed}");
    assert_eq!((lines[0], lines[2]), ("bills (1)", "housefix (2)"), "{listed}");
    assert!(
        lines[1].starts_with("  Insurance     (due ") && lines[1].contains(")  handled  "),
        "{listed}"
    );
    let status_at =
        |line: &str, word: &str| line.find(word).unwrap_or_else(|| panic!("{word}: {listed}"));
    assert_eq!(
        status_at(lines[1], "handled"),
        status_at(lines[3], "skipped"),
        "lined up: {listed}"
    );
    assert!(
        lines[3].starts_with("  Paint ") && lines[4].starts_with("  Fix the door "),
        "latest first: {listed}"
    );
    let marked = lines[4].rsplit("  ").next().unwrap();
    assert!(
        marked.len() == 16 && marked.as_bytes()[10] == b'_',
        "marked as 2026-12-03_05:57: {marked}"
    );
    let coloured = stdout(&folder.run(&["done", "--color", "always"]));
    assert!(
        coloured.contains("\x1b[92mdone\x1b[0m") && coloured.contains("\x1b[93mskipped\x1b[0m"),
        "{coloured}"
    );
    assert!(coloured.contains("\x1b[32mhandled\x1b[0m"), "a round's darker shade: {coloured}");
    assert_eq!(stdout(&folder.run(&["done", "bills"])).lines().next(), Some("bills (1)"));
    let unsure = folder.run(&["done", "housefix", "Paint"]);
    assert_eq!(unsure.status.code(), Some(2), "a reminder needs --undo: {}", stderr(&unsure));
}

/// `--color always` colours even into a pipe, NO_COLOR or not — a program capturing the output to
/// print it on asks for that; `never` never does, and `auto` (the default) not into a pipe.
#[test]
fn colour_is_as_asked() {
    let folder = Folder::new("colour");
    folder.write("appointments.toml", &format!("pending = '''\n{}  Dentist\n'''\n", full_date(0)));
    let shown = |args: &[&str]| stdout(&folder.run(args));
    assert_eq!(
        shown(&["show", "--color", "always"]),
        "\x1b[1;31mDue today\x1b[0m: appointments:Dentist\n"
    );
    assert_eq!(shown(&["show", "--color", "never"]), "Due today: appointments:Dentist\n");
    assert_eq!(shown(&["show"]), "Due today: appointments:Dentist\n", "auto: no terminal here");
    assert!(shown(&["schedule", "--color", "always"]).starts_with("\x1b[1mToday\x1b[0m\n"));
    assert!(
        shown(&["schedule", "appointments", "--color", "always"])
            .starts_with("\x1b[1mToday\x1b[0m\n")
    );
    assert!(
        shown(&["schedule", "appointments", "--words", "--color", "always"])
            .starts_with("\x1b[1mappointments.toml\x1b[0m")
    );
    let wrong = folder.run(&["show", "--color", "sometimes"]);
    assert_eq!(wrong.status.code(), Some(2), "clap refuses it: {}", stderr(&wrong));
}

/// With no folder handed over, `TERMINALERT_CONFIG_DIR` is the folder.
#[test]
fn the_folder_comes_from_the_environment() {
    let folder = Folder::new("environment");
    folder.write("appointments.toml", &format!("pending = '''\n{}  Dentist\n'''\n", full_date(0)));
    let shown = terminalert(&["show"], None, Some(&folder.dir));
    assert_eq!(stdout(&shown), "Due today: appointments:Dentist\n");
}
