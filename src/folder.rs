//! Where the topics live: terminalert's own folder, or whichever folder it is handed — as bashrs
//! hands it its own — the topics in it, the example files a new one starts with, and a new
//! topic's file, made from the template.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::topic::{Problem, Topic};
use crate::words;

/// The folder when none is handed over: `$TERMINALERT_CONFIG_DIR`, else
/// `$XDG_CONFIG_HOME/terminalert`, else `~/.config/terminalert` — found as sequencer finds its
/// configuration folder.
pub fn default_folder() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("TERMINALERT_CONFIG_DIR") {
        return Ok(PathBuf::from(dir));
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return Ok(PathBuf::from(xdg).join("terminalert"));
    }
    let home = std::env::var_os("HOME").ok_or(Error::NoFolder)?;
    Ok(PathBuf::from(home).join(".config").join("terminalert"))
}

/// The topics' files in `folder`, in name order: its own `*.toml` files — a link to one counting
/// as one — and nothing hidden, nothing in a subfolder (`examples/` among them), nothing else (a
/// `.done` file, an editor's `bills.toml~`). A folder that isn't there has none.
pub fn topic_files(folder: &Path) -> Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::Read { path: folder.to_owned(), source }),
    };
    let is_topic = |path: &PathBuf| {
        let hidden = path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
        let suffix =
            path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case(words::TOPIC_SUFFIX));
        !hidden && suffix && path.is_file()
    };
    let mut files: Vec<PathBuf> =
        entries.flatten().map(|entry| entry.path()).filter(is_topic).collect();
    files.sort();
    Ok(files)
}

/// Every topic in `folder`, read, in name order. A file that can't be read is a topic still —
/// one with no reminders and that one problem — so it is reported with the rest.
pub fn topics(folder: &Path) -> Result<Vec<Topic>> {
    let read = |path: PathBuf| {
        Topic::read(&path).unwrap_or_else(|err| {
            let mut topic = Topic::parse(&path, String::new());
            topic.problems.push(Problem { line: None, message: err.to_string() });
            topic
        })
    };
    Ok(topic_files(folder)?.into_iter().map(read).collect())
}

/// The file of the topic named `name` in `folder`.
pub fn topic_file(folder: &Path, name: &str) -> Result<PathBuf> {
    let path = file_for(folder, name);
    if !path.is_file() {
        return Err(Error::NoTopic { name: name.to_owned(), folder: folder.to_owned() });
    }
    Ok(path)
}

/// The file a topic named `name` has in `folder`, or would have.
fn file_for(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.{}", words::TOPIC_SUFFIX))
}

/// A new topic's name, as typed: without the spaces around it, or a `.toml` typed after it.
pub fn topic_name(typed: &str) -> &str {
    let typed = typed.trim();
    match typed.rsplit_once('.') {
        Some((name, suffix)) if suffix.eq_ignore_ascii_case(words::TOPIC_SUFFIX) => name.trim_end(),
        _ => typed,
    }
}

/// Whether a new topic can be named `name` in `folder` — if not, the error making it would meet.
pub fn check_new_name(folder: &Path, name: &str) -> Result<()> {
    let bad = |why| Err(Error::BadName { name: name.to_owned(), why });
    if name.is_empty() {
        return Err(Error::NoName);
    }
    if name.contains('/') {
        return bad("`/` would put it in another folder");
    }
    if name.starts_with('.') {
        return bad("a name starting with `.` makes a hidden file, which isn't read as a topic");
    }
    // A topic of that name, whatever case its suffix is in — or anything at all at its path.
    let path = file_for(folder, name);
    let named = |file: &PathBuf| file.file_stem().is_some_and(|stem| stem == name);
    let there = topic_files(folder)?
        .into_iter()
        .find(named)
        .or_else(|| path.symlink_metadata().is_ok().then_some(path));
    match there {
        Some(path) => Err(Error::TopicThere { name: name.to_owned(), path }),
        None => Ok(()),
    }
}

/// What a new topic's file says, `{file}` its own name: every setting shown at its default but
/// commented out, so the file follows the defaults until one is set — none of them pinned at the
/// day it was made — then a one-line note on timings and an empty table.
const NEW_TOPIC: &str = include_str!("../new_topic.toml");

/// Make the topic `name` in `folder`: its file, as [`NEW_TOPIC`] writes it. Never over a file that
/// is there; the folder is made if it isn't. Returns the new file.
pub fn new_topic(folder: &Path, name: &str) -> Result<PathBuf> {
    check_new_name(folder, name)?;
    let path = file_for(folder, name);
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let text = NEW_TOPIC.replace("{file}", &file);
    std::fs::create_dir_all(folder)
        .map_err(|source| Error::Write { path: folder.to_owned(), source })?;
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    match written {
        Ok(()) => Ok(path),
        // Made meanwhile, since the check.
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            Err(Error::TopicThere { name: name.to_owned(), path })
        }
        Err(source) => Err(Error::Write { path, source }),
    }
}

/// The example files, as this repository's `examples/` holds them.
pub const EXAMPLES: &[(&str, &str)] = &[
    ("appointments.toml", include_str!("../examples/appointments.toml")),
    ("bills.toml", include_str!("../examples/bills.toml")),
    ("birthday.toml", include_str!("../examples/birthday.toml")),
    ("deadlines.toml", include_str!("../examples/deadlines.toml")),
    ("events.toml", include_str!("../examples/events.toml")),
    ("housefix.toml", include_str!("../examples/housefix.toml")),
    ("routine.toml", include_str!("../examples/routine.toml")),
];

/// What an installed example opens with: whose it is, and that it is rewritten.
pub const INSTALLED_NOTE: &str =
    "# terminalert's example, rewritten at every install: copy it up a folder to make it yours.\n";

/// Give `folder` the example files, in its `examples/` — anew each time, so they keep in step with
/// the format: they're terminalert's, never read as reminders, and each says so on its first line
/// ([`INSTALLED_NOTE`]). An example that is missing or changed is written; one as it is, left be.
/// Returns how many were written.
pub fn write_examples(folder: &Path) -> io::Result<usize> {
    let examples = folder.join(words::EXAMPLES_DIR);
    std::fs::create_dir_all(&examples)?;
    let mut written = 0;
    for (name, text) in EXAMPLES {
        let (path, wanted) = (examples.join(name), format!("{INSTALLED_NOTE}{text}"));
        if std::fs::read_to_string(&path).ok().as_deref() != Some(wanted.as_str()) {
            std::fs::write(&path, wanted)?;
            written += 1;
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings;

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("terminalert_folder_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// [`EXAMPLES`] is the repository's `examples/`, file for file: a new example is read, or
    /// this fails.
    #[test]
    fn the_examples_are_the_examples_folder() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        on_disk.sort();
        let embedded: Vec<&str> = EXAMPLES.iter().map(|(name, _)| *name).collect();
        assert_eq!(on_disk, embedded);
        for (name, text) in EXAMPLES {
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), *text, "{name}");
        }
    }

    /// Every example reads with no problem: they double as the reader's tests.
    #[test]
    fn every_example_reads_cleanly() {
        for (name, text) in EXAMPLES {
            let topic = Topic::parse(Path::new(name), (*text).to_owned());
            assert!(topic.problems.is_empty(), "{name}: {:?}", topic.problems);
            assert!(!topic.reminders.is_empty(), "{name}");
        }
    }

    /// The folder's own `.toml` files are its topics, in name order — nothing hidden, nothing
    /// in a subfolder, no `.done` file, no leftover — and a missing folder has none.
    #[test]
    fn only_the_folder_s_own_toml_files_are_topics() {
        let dir = scratch("topics");
        for name in [
            "bills.toml",
            "Birthday.TOML",
            "bills.done",
            "bills.toml~",
            ".hidden.toml",
            "notes.txt",
        ] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        std::fs::create_dir_all(dir.join("examples")).unwrap();
        std::fs::write(dir.join("examples/routine.toml"), "").unwrap();
        std::fs::create_dir_all(dir.join("folder.toml")).unwrap();
        std::os::unix::fs::symlink(dir.join("bills.toml"), dir.join("linked.toml")).unwrap();
        let names: Vec<String> = topic_files(&dir)
            .unwrap()
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Birthday.TOML", "bills.toml", "linked.toml"]);
        assert!(topic_files(&dir.join("never-made")).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The examples keep in step: each written anew when it is missing or changed — saying it is
    /// an example, and still reading cleanly — and left be when it is as it should be.
    #[test]
    fn the_examples_are_kept_in_step() {
        let dir = scratch("examples");
        assert_eq!(write_examples(&dir).unwrap(), EXAMPLES.len());
        let (bills, routine) = (dir.join("examples/bills.toml"), dir.join("examples/routine.toml"));
        let text = std::fs::read_to_string(&bills).unwrap();
        assert!(text.starts_with(INSTALLED_NOTE), "{text}");
        assert!(Topic::parse(&bills, text).problems.is_empty(), "the note is a comment");
        std::fs::remove_file(&bills).unwrap();
        std::fs::write(&routine, "edited").unwrap();
        assert_eq!(write_examples(&dir).unwrap(), 2, "the missing one and the changed one");
        assert_eq!(write_examples(&dir).unwrap(), 0, "nothing to do");
        assert!(topic_files(&dir).unwrap().is_empty(), "examples aren't topics");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A typed name loses the spaces around it and a `.toml` after it, in any case — nothing else.
    #[test]
    fn a_typed_name_drops_its_spaces_and_suffix() {
        assert_eq!(topic_name("  bills.toml "), "bills");
        assert_eq!(topic_name("bills.TOML"), "bills");
        assert_eq!(topic_name("car tax"), "car tax");
        assert_eq!(topic_name("car tax .toml"), "car tax");
        assert_eq!(topic_name("v1.2"), "v1.2");
        assert_eq!(topic_name(".toml"), "");
    }

    /// A new topic's name is refused when it is empty, would leave the folder or hide its file, or
    /// is taken — by a topic whatever its suffix's case, or by anything at its path.
    #[test]
    fn a_new_name_must_be_plain_and_free() {
        let dir = scratch("names");
        std::fs::write(dir.join("bills.toml"), "").unwrap();
        std::fs::write(dir.join("Birthday.TOML"), "").unwrap();
        std::fs::create_dir_all(dir.join("stuff.toml")).unwrap();
        let check = |name| check_new_name(&dir, name);
        assert!(matches!(check(""), Err(Error::NoName)));
        assert!(matches!(check("home/bills"), Err(Error::BadName { .. })));
        assert!(matches!(check(".hidden"), Err(Error::BadName { .. })));
        for (name, file) in
            [("bills", "bills.toml"), ("Birthday", "Birthday.TOML"), ("stuff", "stuff.toml")]
        {
            match check(name) {
                Err(Error::TopicThere { path, .. }) => assert_eq!(path, dir.join(file)),
                other => panic!("{name}: {other:?}"),
            }
        }
        assert!(check("routine").is_ok());
        assert!(check("car tax").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `settings` are the defaults — every field named, so a new setting is checked here too, or
    /// this doesn't build.
    fn assert_defaults(settings: settings::Settings) {
        let settings::Settings { recurring, notice, sticky, urgency } = settings;
        let defaults = settings::defaults();
        assert_eq!(
            (recurring, sticky, urgency),
            (defaults.recurring, defaults.sticky, defaults.urgency)
        );
        assert_eq!(notice.fieldwise(), defaults.notice.fieldwise());
    }

    /// A new topic's file names itself on its first line, follows the defaults and reminds of
    /// nothing — in a folder made for it if need be — and is never made over one that is there.
    #[test]
    fn a_new_topic_is_the_generic_file_named_for_it() {
        let dir = scratch("new").join("not yet made");
        let path = new_topic(&dir, "car tax").unwrap();
        assert_eq!(path, dir.join("car tax.toml"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# car tax.toml — "), "{text}");
        assert_eq!(text, NEW_TOPIC.replace("{file}", "car tax.toml"));
        let topic = Topic::read(&path).unwrap();
        assert!(topic.problems.is_empty(), "{:?}", topic.problems);
        assert!(topic.reminders.is_empty());
        assert_defaults(topic.settings);
        std::fs::write(&path, "pending = '''\n-  Mine\n'''\n").unwrap();
        assert!(matches!(new_topic(&dir, "car tax"), Err(Error::TopicThere { .. })));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "pending = '''\n-  Mine\n'''\n");
        assert!(matches!(new_topic(&dir, ""), Err(Error::NoName)));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The new topic's file shows every setting `template.toml` has, each at its default: taken
    /// out of their comments, its lines set exactly the defaults — so a default changed in the
    /// template, or a setting added to it, fails this until the file says it too.
    #[test]
    fn a_new_topic_shows_every_setting_at_its_default() {
        let is_setting =
            |text: &str| toml::from_str::<toml::Table>(text).is_ok_and(|set| set.len() == 1);
        let mut shown = Vec::new();
        let uncommented: String = NEW_TOPIC
            .lines()
            .map(|line| match line.strip_prefix("# ").filter(|rest| is_setting(rest)) {
                Some(setting) => {
                    shown.extend(
                        toml::from_str::<toml::Table>(setting)
                            .unwrap()
                            .into_iter()
                            .map(|(key, _)| key),
                    );
                    format!("{setting}\n")
                }
                None => format!("{line}\n"),
            })
            .collect();
        let set = Topic::parse(Path::new("car.toml"), uncommented);
        assert!(set.problems.is_empty(), "{:?}", set.problems);
        assert_defaults(set.settings);
        let mut in_template: Vec<String> = toml::from_str::<toml::Table>(settings::TEMPLATE)
            .unwrap()
            .into_iter()
            .map(|(key, _)| key)
            .filter(|key| key != "pending")
            .collect();
        in_template.sort();
        shown.sort();
        assert_eq!(shown, in_template);
    }

    /// A topic's file is found by its name, and a name with no file is no topic.
    #[test]
    fn a_topic_s_file_is_found_by_its_name() {
        let dir = scratch("by_name");
        std::fs::write(dir.join("bills.toml"), "").unwrap();
        assert_eq!(topic_file(&dir, "bills").unwrap(), dir.join("bills.toml"));
        assert!(matches!(topic_file(&dir, "bils"), Err(Error::NoTopic { .. })));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A topic's file that can't be read is reported as a problem of that topic.
    #[test]
    fn an_unreadable_file_is_a_problem_not_a_stop() {
        let dir = scratch("unreadable");
        std::fs::write(dir.join("ok.toml"), "pending = '''\n-  Fix it\n'''\n").unwrap();
        std::os::unix::fs::symlink(dir.join("gone"), dir.join("dangling.toml")).unwrap();
        std::fs::write(dir.join("binary.toml"), [0xff, 0xfe, 0x00]).unwrap();
        let topics = topics(&dir).unwrap();
        let names: Vec<&str> = topics.iter().map(|topic| topic.name.as_str()).collect();
        assert_eq!(names, ["binary", "ok"], "a dangling link isn't a file");
        assert_eq!(topics[0].problems.len(), 1);
        assert!(topics[0].problems[0].message.contains("can't read"), "{:?}", topics[0].problems);
        assert_eq!(topics[1].reminders.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new topic's settings are set where its file shows them: each on its own commented-out
    /// line, taken out of its comment, its note kept — and the file reads as they were asked.
    #[test]
    fn a_new_topic_s_settings_are_set_where_its_file_shows_them() {
        let dir = scratch("set");
        let topic = Topic::read(&new_topic(&dir, "car").unwrap()).unwrap();
        let wanted = settings::Settings {
            recurring: true,
            notice: jiff::Span::new().weeks(2),
            sticky: true,
            urgency: settings::Urgency::new(4).unwrap(),
        };
        let set = topic.with_settings(&wanted, crate::render::setting_annotation).unwrap();
        let made = std::fs::read_to_string(&topic.path).unwrap();
        assert_eq!(set.lines().count(), made.lines().count(), "no line added");
        let keys: Vec<&str> = made
            .lines()
            .zip(set.lines())
            .filter(|(was, is)| was != is)
            .map(|(was, is)| {
                let (setting, note) = is.split_once('#').unwrap_or((is, ""));
                assert!(was.starts_with("# ") && was.ends_with(note), "{was} → {is}");
                setting.split_once(" =").map_or(setting, |(key, _)| key)
            })
            .collect();
        assert_eq!(keys, ["recurring", "notice", "sticky", "urgency"]);
        let read = Topic::parse(&topic.path, set);
        assert!(read.problems.is_empty(), "{:?}", read.problems);
        assert!(read.settings.differing_from(&wanted).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
