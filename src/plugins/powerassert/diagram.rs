//! The message Power-Assert builds for a failed call: the call's source text with each value the
//! condition evaluated drawn under the position it was evaluated at, as kotlinc's plugin lays it
//! out.
//!
//! A diagram is a sequence of [`Piece`]s, so that the values, known only at run time, are
//! concatenated between constant text.

use crate::diag::Span;

/// One part of a diagram: constant text, or the value the caller numbered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Value(usize),
}

/// One value to draw: the byte offset in the file it belongs under, and the caller's number for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub offset: u32,
    pub value: usize,
}

/// The diagram of the call at `call` in `text`, with `marks` drawn under it. It begins and ends
/// with a newline.
pub fn render(text: &str, call: Span, marks: &[Mark]) -> Vec<Piece> {
    let lines = call_lines(text, call);
    let mut ordered = marks.to_vec();
    // Rightmost first; two values at one column keep the order they were evaluated in.
    ordered.sort_by_key(|mark| std::cmp::Reverse(mark.offset));

    let mut pieces = Pieces::default();
    pieces.text("\n");
    for (number, line) in lines.iter().enumerate() {
        pieces.text(&line.shown);
        pieces.text("\n");
        let columns = ordered
            .iter()
            .filter(|mark| line.start <= mark.offset && mark.offset < line.end)
            .map(|mark| (line.column(text, mark.offset), mark.value))
            .collect::<Vec<_>>();
        if columns.is_empty() {
            continue;
        }
        // Columns run right to left here, so the ones still to draw are the tail.
        pieces.text(&stems(&line.shown, &columns, None));
        pieces.text("\n");
        for (position, &(column, value)) in columns.iter().enumerate() {
            pieces.text(&stems(&line.shown, &columns[position + 1..], Some(column)));
            pieces.value(value);
            pieces.text("\n");
        }
        // A blank line of the source already separates the values from what follows.
        if lines
            .get(number + 1)
            .is_some_and(|next| !next.shown.chars().all(char::is_whitespace))
        {
            pieces.text("\n");
        }
    }
    pieces.0
}

/// A line of the call's source text.
struct Line {
    /// The text drawn: the source line less the indentation all the call's lines share.
    shown: String,
    /// The offsets in the file the drawn source text covers.
    start: u32,
    end: u32,
    /// The columns of `shown` before the text at `start`.
    padding: usize,
}

impl Line {
    fn column(&self, text: &str, offset: u32) -> usize {
        self.padding + text[self.start as usize..offset as usize].chars().count()
    }
}

/// The lines of the call, laid out as kotlinc lays them out: the first one indented to the column
/// the call starts at, then all of them less the indentation the non-blank ones share.
fn call_lines(text: &str, call: Span) -> Vec<Line> {
    let (lo, hi) = (call.lo as usize, call.hi as usize);
    let line_start = text[..lo].rfind('\n').map_or(0, |newline| newline + 1);
    let column = text[line_start..lo].chars().count();
    let lines = || {
        text[lo..hi]
            .split('\n')
            .enumerate()
            .map(|(number, raw)| (if number == 0 { column } else { 0 }, raw))
    };
    let shared = lines()
        .filter(|(_, raw)| !raw.chars().all(char::is_whitespace))
        .map(|(before, raw)| before + raw.chars().take_while(|c| c.is_whitespace()).count())
        .min()
        .unwrap_or(0);
    let mut start = lo;
    lines()
        .map(|(before, raw)| {
            let padding = before.saturating_sub(shared);
            let skipped = raw
                .char_indices()
                .nth(shared.saturating_sub(before))
                .map_or(raw.len(), |(offset, _)| offset);
            let line = Line {
                shown: " ".repeat(padding) + raw[skipped..].trim_end_matches('\r'),
                start: (start + skipped) as u32,
                end: (start + raw.len() + 1) as u32,
                padding,
            };
            start += raw.len() + 1;
            line
        })
        .collect()
}

/// A row with a `|` at each of `columns` (given right to left), padded out to `end` when a value
/// follows there. The padding has a tab wherever `shown`, the line above, has one, so that the
/// columns stay under it however wide a tab is drawn.
fn stems(shown: &str, columns: &[(usize, usize)], end: Option<usize>) -> String {
    let pad = |row: &mut String, width: usize, until: usize| {
        let mut above = shown.chars().skip(width);
        row.extend((width..until).map(|_| match above.next() {
            Some('\t') => '\t',
            _ => ' ',
        }));
    };
    let mut row = String::new();
    let mut width = 0;
    for &(column, _) in columns.iter().rev() {
        if column < width || end.is_some_and(|end| column >= end) {
            continue;
        }
        pad(&mut row, width, column);
        row.push('|');
        width = column + 1;
    }
    if let Some(end) = end {
        pad(&mut row, width, end);
    }
    row
}

#[derive(Default)]
struct Pieces(Vec<Piece>);

impl Pieces {
    fn text(&mut self, text: &str) {
        match self.0.last_mut() {
            Some(Piece::Text(last)) => last.push_str(text),
            _ => self.0.push(Piece::Text(text.to_string())),
        }
    }

    fn value(&mut self, value: usize) {
        self.0.push(Piece::Value(value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The diagram of the first call of `call` in `source`, with each value drawn at the first
    /// occurrence of its anchor after the call starts.
    fn rendered(source: &str, call: &str, values: &[(&str, usize, &str)]) -> String {
        let lo = source.find(call).expect("the call is in the source");
        let marks = values
            .iter()
            .enumerate()
            .map(|(value, &(anchor, skip, _))| Mark {
                offset: (lo
                    + source[lo..]
                        .match_indices(anchor)
                        .nth(skip)
                        .expect("anchor")
                        .0) as u32,
                value,
            })
            .collect::<Vec<_>>();
        render(
            source,
            Span::new(lo as u32, (lo + call.len()) as u32),
            &marks,
        )
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Value(value) => values[value].2.to_string(),
        })
        .collect()
    }

    // The expected messages are kotlinc 2.5.0's for the same source.

    #[test]
    fn draws_one_value_per_row_from_the_right() {
        assert_eq!(
            rendered(
                "    t { require(a == b) }\n",
                "require(a == b)",
                &[("a", 0, "1"), ("==", 0, "false"), ("b", 0, "2")],
            ),
            "\nrequire(a == b)\n        | |  |\n        | |  2\n        | false\n        1\n"
        );
    }

    #[test]
    fn removes_the_call_line_indentation_and_separates_drawn_lines() {
        assert_eq!(
            rendered(
                "    t { require(\n        a ==\n            b) }\n",
                "require(\n        a ==\n            b)",
                &[("a ==", 0, "1"), ("==", 0, "false"), ("b)", 0, "2")],
            ),
            "\nrequire(\na ==\n| |\n| false\n1\n\n    b)\n    |\n    2\n"
        );
    }

    #[test]
    fn indents_the_first_line_when_a_later_line_starts_left_of_the_call() {
        assert_eq!(
            rendered(
                "  t { require(a ||\n b) }\n",
                "require(a ||\n b)",
                &[("a", 0, "1"), ("b)", 0, "2")],
            ),
            "\n     require(a ||\n             |\n             1\n\nb)\n|\n2\n"
        );
    }

    #[test]
    fn pads_a_row_with_the_tabs_of_the_line_above() {
        assert_eq!(
            rendered(
                "require(a\t==\tb)",
                "require(a\t==\tb)",
                &[("a", 0, "1"), ("==", 0, "false"), ("b)", 0, "2")],
            ),
            "\nrequire(a\t==\tb)\n        |\t| \t|\n        |\t| \t2\n        |\tfalse\n        1\n"
        );
    }
}
