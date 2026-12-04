//! A table line, split into its columns by `table_formatter`'s rule: two or more spaces, or a
//! tab, between columns — so a single space stays inside one (`2026-11-20 10:30`, `Pay invoice
//! #1234`). A column starting with `#` is the line's comment, and runs to the end of the line: the
//! reminder's note — or, opened by `#:`, an annotation.

use crate::words;

/// A line's columns, and its comment.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Row<'a> {
    /// The columns before the comment.
    pub columns: Vec<&'a str>,
    /// Its comment, when a column opens with `#`.
    pub comment: Option<Comment<'a>>,
}

/// A comment after a reminder's row or a setting's value, from its `#` to the end of the line: a
/// note — what you write — or an annotation, annotate's words, opened by `#:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Comment<'a> {
    /// Where its `#` is, in bytes, in the text it was read from.
    pub at: usize,
    /// What it says after its `#` — or its `#:` — trimmed: nothing, for a bare `#`.
    pub text: &'a str,
    /// Whether it is an annotation rather than a note.
    pub annotation: bool,
}

impl<'a> Comment<'a> {
    /// The comment `text` is — it opens with `#` — at `at`.
    pub(crate) fn read(text: &'a str, at: usize) -> Comment<'a> {
        let (text, annotation) = match text.strip_prefix(words::ANNOTATION) {
            Some(words) => (words, true),
            None => (text.strip_prefix('#').unwrap_or(text), false),
        };
        Comment { at, text: text.trim(), annotation }
    }

    /// What it says, when it is a note — none for an annotation, or a bare `#`.
    pub(crate) fn note(self) -> Option<&'a str> {
        (!self.annotation && !self.text.is_empty()).then_some(self.text)
    }
}

/// The columns of `line` — `None` for a line that holds no reminder: a blank one, or a comment (a
/// `#` first).
pub(crate) fn split(line: &str) -> Option<Row<'_>> {
    let indent = line.len() - line.trim_start().len();
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut row = Row { columns: Vec::new(), comment: None };
    let mut rest = line;
    loop {
        if rest.starts_with('#') {
            // `rest` is always what is left of `line`, its end.
            row.comment = Some(Comment::read(rest, indent + line.len() - rest.len()));
            return Some(row);
        }
        let (column, after) = match separator(rest) {
            Some(gap) => (&rest[..gap.start], rest[gap.end..].trim_start()),
            None => (rest, ""),
        };
        row.columns.push(column);
        if after.is_empty() {
            return Some(row);
        }
        rest = after;
    }
}

/// Where the first separator in `text` is: a run of whitespace that is two spaces or more, or
/// holds a tab.
fn separator(text: &str) -> Option<std::ops::Range<usize>> {
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c != ' ' && c != '\t' {
            continue;
        }
        let mut end = start + c.len_utf8();
        let mut tabbed = c == '\t';
        while let Some(&(at, next)) = chars.peek().filter(|(_, next)| *next == ' ' || *next == '\t')
        {
            tabbed |= next == '\t';
            end = at + next.len_utf8();
            chars.next();
        }
        if tabbed || end - start >= 2 {
            return Some(start..end);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(line: &str) -> (Vec<&str>, Option<&str>) {
        let row = split(line).expect("a reminder's line");
        (row.columns, row.comment.and_then(Comment::note))
    }

    /// Two spaces or more, or a tab, part columns; one space stays inside a column.
    #[test]
    fn columns_part_at_two_spaces_or_a_tab() {
        assert_eq!(
            columns("2026-11-20 10:30  Dentist"),
            (vec!["2026-11-20 10:30", "Dentist"], None)
        );
        assert_eq!(columns("* * 9 2-12/2 *    Water"), (vec!["* * 9 2-12/2 *", "Water"], None));
        assert_eq!(columns("mon\tTake out the trash"), (vec!["mon", "Take out the trash"], None));
        assert_eq!(columns("mon \tTrash"), (vec!["mon", "Trash"], None), "a tab among spaces");
        assert_eq!(columns("04-12 Dana"), (vec!["04-12 Dana"], None), "one space: one column");
    }

    /// A column opening with `#` is the note — the rest of the line, its own spacing kept; a
    /// `#` inside a column is just text.
    #[test]
    fn a_column_opening_with_a_hash_is_the_note() {
        assert_eq!(
            columns("last  Electricity    # 5% off  if paid by the 25th"),
            (vec!["last", "Electricity"], Some("5% off  if paid by the 25th"))
        );
        assert_eq!(columns("-  Pay invoice #1234"), (vec!["-", "Pay invoice #1234"], None));
        assert_eq!(columns("-  Fix it  #"), (vec!["-", "Fix it"], None), "an empty note is none");
        assert_eq!(columns("-  Fix it  #tight"), (vec!["-", "Fix it"], Some("tight")));
    }

    /// A column opening with `#:` is an annotation, not a note — an empty one too — while `#`
    /// with anything else after it is a note.
    #[test]
    fn a_column_opening_with_hash_colon_is_an_annotation() {
        fn comment(line: &str) -> Comment<'_> {
            split(line).expect("a reminder's line").comment.unwrap()
        }
        let annotation = comment("1st  Rent  #:  monthly, on the 1st ");
        assert_eq!((annotation.text, annotation.annotation), ("monthly, on the 1st", true));
        assert_eq!(annotation.note(), None, "never a note");
        assert_eq!(
            (comment("1st  Rent  #:").text, comment("1st  Rent  #:").annotation),
            ("", true)
        );
        assert_eq!(comment("1st  Rent  # :)").note(), Some(":)"), "a note opening with a colon");
        assert_eq!(Comment::read("#: soon", 9), Comment { at: 9, text: "soon", annotation: true });
    }

    /// Blank lines and comments hold no reminder; indentation and trailing space don't count.
    #[test]
    fn blank_lines_and_comments_hold_no_reminder() {
        for nothing in ["", "   ", "# Timing  Reminder", "   # indented comment"] {
            assert_eq!(split(nothing), None, "{nothing:?}");
        }
        assert_eq!(columns("   mon   Trash   "), (vec!["mon", "Trash"], None));
    }

    /// A comment's place is where its `#` is in the line as written, indentation counted — an
    /// empty one has one too, and a `#` inside a column is no comment's.
    #[test]
    fn a_comment_s_place_is_its_hash_s() {
        let at = |line: &str| split(line).expect("a reminder's line").comment.map(|it| it.at);
        assert_eq!(at("1st  Rent   # x"), Some(12));
        assert_eq!(at("  1st  Rent   # x"), Some(14), "indented");
        assert_eq!(at("-  Fix it  #"), Some(11), "an empty note");
        assert_eq!(at("-  Pay invoice #1234"), None);
        assert_eq!(at("mon\tTrash\t# by the gate"), Some(10));
        assert_eq!(at("1st  Rent  #: monthly"), Some(11), "an annotation's");
    }

    /// More than two columns stay apart, for the reader to report.
    #[test]
    fn every_column_is_kept() {
        assert_eq!(columns("1  Rent  monthly"), (vec!["1", "Rent", "monthly"], None));
    }
}
