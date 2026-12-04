//! A topic's settings — said once, at the top of its file — and their defaults, which are the
//! project's own: the values `template.toml` writes, read from it, so that the format's reference
//! and the program can't disagree on them. A setting is written back as it is read: by its key,
//! its value in the file's words ([`Settings::differing_from`]).

use std::ops::Range;
use std::sync::LazyLock;

use jiff::fmt::friendly::{Designator, Spacing, SpanPrinter};
use serde::Deserialize;
use toml::Spanned;

use crate::words;

/// `template.toml`: the files' format reference, every field at its default — and so the
/// defaults' source.
pub const TEMPLATE: &str = include_str!("../template.toml");

/// How soon a topic's reminders want doing: 1 to 5 in the file, a word when printed
/// ([`words::URGENCY`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Urgency(u8);

impl Urgency {
    /// The urgency `level` names, if it names one.
    pub fn new(level: i64) -> Option<Self> {
        let level = u8::try_from(level).ok()?;
        (1..=words::URGENCY.len()).contains(&usize::from(level)).then_some(Urgency(level))
    }

    /// Its number, as a file writes it.
    pub fn level(self) -> u8 {
        self.0
    }

    /// Its word, as the output prints it.
    pub fn word(self) -> &'static str {
        words::URGENCY[usize::from(self.0) - 1]
    }
}

/// A topic's settings, each resolved: the file's own where it writes one, the default where
/// not.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Its reminders come back, each by its timing (bills, birthdays) — or it is a to-do list.
    pub recurring: bool,
    /// How long ahead of its date a reminder starts reminding.
    pub notice: jiff::Span,
    /// A reminder keeps reminding past its date until it is marked — or lapses once it has
    /// passed.
    pub sticky: bool,
    /// Where the topic comes in the reminders' order.
    pub urgency: Urgency,
}

/// A setting's key, as a file writes it: its field in [`Written`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Recurring,
    Notice,
    Sticky,
    Urgency,
}

impl Key {
    /// The key as the file writes it.
    pub fn name(self) -> &'static str {
        match self {
            Key::Recurring => "recurring",
            Key::Notice => "notice",
            Key::Sticky => "sticky",
            Key::Urgency => "urgency",
        }
    }
}

impl Settings {
    /// Every setting as a file writes it — its key, and its value as TOML — in the template's
    /// order. Two settings are the same when they're written the same.
    pub fn values(&self) -> [(Key, String); 4] {
        // Every field named, so a new setting doesn't build until it can be written too.
        let Settings { recurring, notice, sticky, urgency } = self;
        [
            (Key::Recurring, toml::Value::from(*recurring)),
            (Key::Notice, toml::Value::from(notice_words(*notice))),
            (Key::Sticky, toml::Value::from(*sticky)),
            (Key::Urgency, toml::Value::from(i64::from(urgency.level()))),
        ]
        .map(|(key, value)| (key, value.to_string()))
    }

    /// Each of these settings that `before` doesn't share, as [`Settings::values`] writes it.
    pub fn differing_from(&self, before: &Settings) -> Vec<(Key, String)> {
        let differing = self.values().into_iter().zip(before.values());
        differing.filter(|(now, was)| now != was).map(|(now, _)| now).collect()
    }

    /// Whether the setting `key` is at its default.
    pub fn is_default(&self, key: Key) -> bool {
        self.values()
            .into_iter()
            .zip(defaults().values())
            .any(|((each, value), (_, default))| each == key && value == default)
    }
}

/// The project's defaults: every setting as `template.toml` writes it.
pub fn defaults() -> &'static Settings {
    static DEFAULTS: LazyLock<Settings> = LazyLock::new(|| {
        let written: Written = toml::from_str(TEMPLATE).expect("template.toml reads: tested");
        written.complete().expect("template.toml writes every setting, each valid: tested")
    });
    &DEFAULTS
}

/// What a file writes, before the defaults fill in what it leaves out: its settings, and its
/// table. The field names are the keys; a key that isn't one of them is refused, a misspelled
/// setting along with it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Written {
    recurring: Option<Spanned<bool>>,
    notice: Option<Spanned<String>>,
    sticky: Option<Spanned<bool>>,
    urgency: Option<Spanned<i64>>,
    pub(crate) pending: Option<Spanned<String>>,
}

/// A setting a file writes that can't be used, where it is, and why.
pub(crate) type Misset = (Range<usize>, String);

impl Written {
    /// The settings, the defaults filling in what the file leaves out — and in place of what it
    /// writes wrongly, which comes back as a problem each.
    pub(crate) fn settings(&self, defaults: &Settings) -> (Settings, Vec<Misset>) {
        let mut missets = Vec::new();
        let notice = self.notice.as_ref().map(spanned(|text: &String| notice(text)));
        let notice = or_default(notice, defaults.notice, &mut missets);
        let urgency = self.urgency.as_ref().map(spanned(|level: &i64| urgency(*level)));
        let urgency = or_default(urgency, defaults.urgency, &mut missets);
        let settings = Settings {
            recurring: self.recurring.as_ref().map_or(defaults.recurring, |set| *set.get_ref()),
            notice,
            sticky: self.sticky.as_ref().map_or(defaults.sticky, |set| *set.get_ref()),
            urgency,
        };
        (settings, missets)
    }

    /// Where the last setting the file writes ends, if it writes one.
    pub(crate) fn settings_end(&self) -> Option<usize> {
        // Every field named, so a new setting doesn't build until it is counted here too.
        let Written { recurring, notice, sticky, urgency, pending: _ } = self;
        [
            recurring.as_ref().map(Spanned::span),
            notice.as_ref().map(Spanned::span),
            sticky.as_ref().map(Spanned::span),
            urgency.as_ref().map(Spanned::span),
        ]
        .into_iter()
        .flatten()
        .map(|at| at.end)
        .max()
    }

    /// Where the file writes `key`'s value, if it does.
    pub(crate) fn value_at(&self, key: Key) -> Option<Range<usize>> {
        match key {
            Key::Recurring => self.recurring.as_ref().map(Spanned::span),
            Key::Notice => self.notice.as_ref().map(Spanned::span),
            Key::Sticky => self.sticky.as_ref().map(Spanned::span),
            Key::Urgency => self.urgency.as_ref().map(Spanned::span),
        }
    }

    /// The settings of a file that writes every one of them, each valid — the template.
    fn complete(&self) -> Result<Settings, String> {
        let missing = |name: &str| format!("no {name}");
        let notice = self.notice.as_ref().ok_or_else(|| missing("notice"))?;
        let urgency = self.urgency.as_ref().ok_or_else(|| missing("urgency"))?;
        let recurring = self.recurring.as_ref().ok_or_else(|| missing("recurring"))?;
        let sticky = self.sticky.as_ref().ok_or_else(|| missing("sticky"))?;
        Ok(Settings {
            recurring: *recurring.get_ref(),
            notice: self::notice(notice.get_ref())?,
            sticky: *sticky.get_ref(),
            urgency: self::urgency(*urgency.get_ref())?,
        })
    }
}

/// `read` applied to a spanned value, its failure placed where the value is.
fn spanned<T, U>(
    read: impl Fn(&T) -> Result<U, String>,
) -> impl Fn(&Spanned<T>) -> Result<U, Misset> {
    move |value| read(value.get_ref()).map_err(|why| (value.span(), why))
}

/// The value a file wrote, if it could be read; the default if not — the problem kept — or if it
/// wrote none.
fn or_default<T>(found: Option<Result<T, Misset>>, default: T, missets: &mut Vec<Misset>) -> T {
    match found {
        Some(Ok(value)) => value,
        Some(Err(misset)) => {
            missets.push(misset);
            default
        }
        None => default,
    }
}

/// A notice as a file writes it: a length — "3 days", "2 weeks", "12 hours" — never negative.
pub(crate) fn notice(text: &str) -> Result<jiff::Span, String> {
    let span: jiff::Span = text.parse().map_err(|_| {
        format!("can't read the notice {text:?}: write a length, like \"3 days\", \"2 weeks\" or \"12 hours\"")
    })?;
    if span.is_negative() {
        return Err(format!(
            "the notice {text:?} is negative: it's how long AHEAD of a reminder's date to start"
        ));
    }
    Ok(span)
}

/// A notice in words: "1 week", "5 days" — "0 days" for none, which a span would call 0 seconds.
/// The words a file writes it in, read back as [`notice`] reads them, and the output's.
pub(crate) fn notice_words(notice: jiff::Span) -> String {
    if notice.is_zero() {
        return "0 days".to_owned();
    }
    SpanPrinter::new()
        .designator(Designator::Verbose)
        .spacing(Spacing::BetweenUnitsAndDesignators)
        .span_to_string(&notice)
}

/// An urgency as a file writes it: one of its numbers.
fn urgency(level: i64) -> Result<Urgency, String> {
    Urgency::new(level).ok_or_else(|| {
        let last = words::URGENCY.len();
        format!(
            "urgency {level} isn't one: it's 1 ({}) to {last} ({})",
            words::URGENCY[0],
            words::URGENCY[last - 1]
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The template writes every setting, each valid — the defaults the program runs on are
    /// those, exactly as the reference shows them.
    #[test]
    fn the_defaults_are_the_template_s_settings() {
        let defaults = defaults();
        assert!(!defaults.recurring);
        assert_eq!(defaults.notice.fieldwise(), jiff::Span::new().days(1).fieldwise());
        assert!(!defaults.sticky);
        assert_eq!(defaults.urgency.word(), "soon");
    }

    /// Urgency's numbers are 1 to 5, each printed as its word.
    #[test]
    fn urgency_runs_from_whenever_to_asap() {
        let words: Vec<&str> = (1..=5).map(|level| Urgency::new(level).unwrap().word()).collect();
        assert_eq!(words, ["whenever", "can-wait", "soon", "pressing", "ASAP"]);
        for outside in [0, 6, -1, 300] {
            assert_eq!(Urgency::new(outside), None, "{outside}");
        }
        assert!(Urgency::new(5) > Urgency::new(1), "the more urgent, the higher");
    }

    /// What a file leaves out comes from the defaults; what it writes wrongly comes from them
    /// too, and is reported where it was written.
    #[test]
    fn a_file_s_own_settings_stand_and_the_defaults_fill_the_rest() {
        let text = "notice = \"2 weeks\"\nurgency = 9\nsticky = true\n";
        let written: Written = toml::from_str(text).unwrap();
        let (settings, missets) = written.settings(defaults());
        assert_eq!(settings.notice.fieldwise(), jiff::Span::new().weeks(2).fieldwise());
        assert!(settings.sticky && !settings.recurring);
        assert_eq!(settings.urgency, defaults().urgency, "a wrong urgency falls back");
        assert_eq!(missets.len(), 1);
        assert_eq!(&text[missets[0].0.clone()], "9", "reported where it is written");
        assert!(missets[0].1.contains("1 (whenever) to 5 (ASAP)"), "{}", missets[0].1);
    }

    /// A notice is a length, and never a negative one.
    #[test]
    fn a_notice_is_a_length_ahead_of_the_date() {
        for good in ["1 day", "5 days", "2 weeks", "12 hours", "1 day 12 hours", "0 days"] {
            assert!(notice(good).is_ok(), "{good}");
        }
        assert!(notice("a week").unwrap_err().contains("\"3 days\""));
        assert!(notice("-2 days").unwrap_err().contains("negative"));
    }

    /// A misspelled setting is refused, not ignored.
    #[test]
    fn a_misspelled_setting_is_refused() {
        let refused = toml::from_str::<Written>("stiky = true\n").unwrap_err();
        assert!(refused.message().contains("stiky"), "{refused}");
    }

    /// A setting differing is named as a file writes it — its key, its value as TOML — in the
    /// template's order; one that doesn't, not at all.
    #[test]
    fn settings_differing_are_named_as_a_file_writes_them() {
        let before = defaults();
        assert!(before.differing_from(before).is_empty());
        let after = Settings {
            recurring: true,
            notice: notice("2 weeks").unwrap(),
            sticky: true,
            urgency: Urgency::new(5).unwrap(),
        };
        let named: Vec<(&str, String)> = after
            .differing_from(before)
            .into_iter()
            .map(|(key, value)| (key.name(), value))
            .collect();
        assert_eq!(
            named,
            [
                ("recurring", "true".to_owned()),
                ("notice", "\"2 weeks\"".to_owned()),
                ("sticky", "true".to_owned()),
                ("urgency", "5".to_owned()),
            ]
        );
    }

    /// A setting is at its default when it's written as the default is — the rest, one by one,
    /// aren't.
    #[test]
    fn a_setting_is_default_when_it_is_written_as_the_default_is() {
        let keys = defaults().values().map(|(key, _)| key);
        assert!(keys.iter().all(|&key| defaults().is_default(key)));
        let mut settings = defaults().clone();
        settings.notice = notice("24 hours").unwrap();
        assert!(!settings.is_default(Key::Notice), "a day's hours, written otherwise");
        assert!(
            keys.iter().filter(|&&key| key != Key::Notice).all(|&key| settings.is_default(key))
        );
        settings.notice = notice("1 day").unwrap();
        settings.urgency = Urgency::new(4).unwrap();
        assert!(settings.is_default(Key::Notice) && !settings.is_default(Key::Urgency));
    }

    /// Each key is the field a file writes the setting under: written under its name, it reads,
    /// found where it is written.
    #[test]
    fn each_key_is_its_setting_s_field() {
        let every = Settings {
            recurring: true,
            notice: notice("2 weeks").unwrap(),
            sticky: true,
            urgency: Urgency::new(5).unwrap(),
        };
        for (key, value) in every.differing_from(defaults()) {
            let text = format!("{} = {value}\n", key.name());
            let written: Written = toml::from_str(&text).unwrap();
            let at = written.value_at(key).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(&text[at.clone()], value);
            assert_eq!(written.settings_end(), Some(at.end));
        }
    }

    /// A notice said in words reads back as the same notice: the words the output says it in are
    /// the words a file can write.
    #[test]
    fn a_notice_s_words_read_back_as_it() {
        for text in ["0 days", "12 hours", "1 week", "1 day 12 hours", "36 hours", "P1M", "90m"] {
            let read = notice(text).unwrap();
            let again = notice(&notice_words(read)).unwrap();
            assert_eq!(again.fieldwise(), read.fieldwise(), "{text} → {}", notice_words(read));
        }
        assert_eq!(notice_words(notice("P1M").unwrap()), "1 month");
        assert_eq!(notice_words(jiff::Span::new()), "0 days");
    }
}
