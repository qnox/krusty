//! The word boundaries of the JDK's default `BreakIterator.getWordInstance`, which Java's
//! `String.toLowerCase` consults to decide where a Greek capital sigma ends a word.
//!
//! The rules are those of `sun.text.resources.BreakIteratorRules` (`WordBreakRules`), kept as the
//! same character classes and regular expressions rather than reimplemented as special cases:
//! every position starts the longest segment that any rule matches there, and the rule `.` makes a
//! single character a segment of its own.
//!
//! `BreakIterator.isBoundary` is answered the way `RuleBasedBreakIterator` answers it, not by
//! comparing with the segments: it asks for the first break after the previous offset, resuming
//! from the last break it found. That answer differs from the segments only for an offset that
//! follows a supplementary character, where the previous offset is inside the surrogate pair.
//! [`Boundaries`] keeps that behavior because the case mapping is defined by it.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use unicode_general_category::{get_general_category, GeneralCategory as Gc};

/// A code point, or an unpaired surrogate (which Java treats as a character of category `Cs`).
pub(super) type CodePoint = u32;

/// One named character set of the rule source.
#[derive(Clone, Copy)]
enum Class {
    /// `.`: any character.
    Any,
    Danda,
    Kanji,
    /// `[<kata><cjk-diacrit>]`.
    KataRun,
    /// `[<hira><cjk-diacrit>]`.
    HiraRun,
    LetterBase,
    DigitBase,
    Enclosing,
    MidWord,
    MidNum,
    PreNum,
    PostNum,
    CarriageReturn,
    LineSeparator,
    WhitespaceBase,
    /// `<base>`: everything but enclosing marks, controls, format characters and separators.
    Base,
}

fn category(c: CodePoint) -> Gc {
    match char::from_u32(c) {
        Some(c) => get_general_category(c),
        None => Gc::Surrogate,
    }
}

fn is_cjk_diacritic(c: CodePoint) -> bool {
    matches!(c, 0x3099..=0x309C | 0x30FB | 0x30FC)
}

fn is_kanji(c: CodePoint) -> bool {
    matches!(c, 0x3005 | 0x4E00..=0x9FA5 | 0xF900..=0xFA2D)
}

fn is_kata(c: CodePoint) -> bool {
    matches!(c, 0x30A1..=0x30FA | 0x30FD | 0x30FE)
}

fn is_hira(c: CodePoint) -> bool {
    matches!(c, 0x3041..=0x3094 | 0x309D | 0x309E)
}

fn is_enclosing(c: CodePoint) -> bool {
    matches!(category(c), Gc::NonspacingMark | Gc::EnclosingMark)
}

/// `<ignore>`: format characters do not influence the rules; they stay with the character before.
/// A format character that another class names (the soft hyphen is a `<mid-word>`) is not ignored.
fn is_ignored(c: CodePoint) -> bool {
    category(c) == Gc::Format && !Class::MidWord.contains(c)
}

impl Class {
    fn contains(self, c: CodePoint) -> bool {
        use Gc::*;
        let cat = category(c);
        match self {
            Class::Any => true,
            Class::Danda => matches!(c, 0x0964 | 0x0965),
            Class::Kanji => is_kanji(c),
            Class::KataRun => is_kata(c) || is_cjk_diacritic(c),
            Class::HiraRun => is_hira(c) || is_cjk_diacritic(c),
            Class::LetterBase => {
                (matches!(
                    cat,
                    UppercaseLetter
                        | LowercaseLetter
                        | TitlecaseLetter
                        | ModifierLetter
                        | OtherLetter
                ) || cat == SpacingMark)
                    && !is_kanji(c)
                    && !is_kata(c)
                    && !is_hira(c)
                    && !is_cjk_diacritic(c)
            }
            Class::DigitBase => matches!(cat, DecimalNumber | LetterNumber | OtherNumber),
            Class::Enclosing => is_enclosing(c),
            Class::MidWord => {
                matches!(cat, DashPunctuation | ConnectorPunctuation)
                    || matches!(c, 0x00AD | 0x2027 | 0x22 | 0x27 | 0x2E)
            }
            Class::MidNum => matches!(c, 0x22 | 0x27 | 0x2C | 0x066B | 0x2E),
            Class::PreNum => (cat == CurrencySymbol && c != 0x00A2) || matches!(c, 0x23 | 0x2E),
            Class::PostNum => matches!(c, 0x25 | 0x26 | 0x00A2 | 0x066A | 0x2030 | 0x2031),
            Class::CarriageReturn => c == 0x0D,
            Class::LineSeparator => matches!(c, 0x0A | 0x0C | 0x2028 | 0x2029),
            Class::WhitespaceBase => cat == SpaceSeparator || c == 0x09,
            Class::Base => {
                !is_enclosing(c)
                    && !matches!(cat, Control | Format | LineSeparator | ParagraphSeparator)
            }
        }
    }
}

/// A regular expression over [`Class`]es.
enum Re {
    Class(Class),
    Seq(Vec<Re>),
    Alt(Vec<Re>),
    Star(Box<Re>),
    Opt(Box<Re>),
}

fn class(c: Class) -> Re {
    Re::Class(c)
}

fn seq(parts: Vec<Re>) -> Re {
    Re::Seq(parts)
}

fn star(re: Re) -> Re {
    Re::Star(Box::new(re))
}

fn plus(make: fn() -> Re) -> Re {
    seq(vec![make(), star(make())])
}

fn opt(re: Re) -> Re {
    Re::Opt(Box::new(re))
}

/// `<letter-base><enclosing>*`.
fn let_() -> Re {
    seq(vec![
        class(Class::LetterBase),
        star(class(Class::Enclosing)),
    ])
}

/// `<digit-base><enclosing>*`.
fn dgt() -> Re {
    seq(vec![class(Class::DigitBase), star(class(Class::Enclosing))])
}

/// `<let>+ (<mid-word> <let>+)*` with an optional trailing danda.
fn word() -> Re {
    seq(vec![
        plus(let_),
        star(seq(vec![class(Class::MidWord), plus(let_)])),
        opt(class(Class::Danda)),
    ])
}

/// `<dgt>+ (<mid-num> <dgt>+)*`.
fn number() -> Re {
    seq(vec![
        plus(dgt),
        star(seq(vec![class(Class::MidNum), plus(dgt)])),
    ])
}

/// `(<number><word>)* {<number>{<post-num>}}`, the tail shared by the number-bearing rules.
fn number_tail() -> Vec<Re> {
    vec![
        star(seq(vec![number(), word()])),
        opt(seq(vec![number(), opt(class(Class::PostNum))])),
    ]
}

/// The alternatives of `WordBreakRules`, in source order.
fn rules() -> &'static Re {
    static RULES: OnceLock<Re> = OnceLock::new();
    RULES.get_or_init(|| {
        let mut words = vec![opt(word())];
        words.extend(number_tail());
        let mut prefixed = vec![class(Class::PreNum)];
        prefixed.extend(number_tail());
        Re::Alt(vec![
            // `.`: break after every character unless a longer rule applies.
            class(Class::Any),
            seq(words),
            seq(prefixed),
            // Whitespace, optionally with one trailing CR and one trailing line separator.
            seq(vec![
                star(seq(vec![
                    class(Class::WhitespaceBase),
                    star(class(Class::Enclosing)),
                ])),
                opt(class(Class::CarriageReturn)),
                opt(class(Class::LineSeparator)),
            ]),
            star(class(Class::KataRun)),
            star(class(Class::HiraRun)),
            star(class(Class::Kanji)),
            // Anything else with its enclosing marks.
            seq(vec![
                class(Class::Base),
                class(Class::Enclosing),
                star(class(Class::Enclosing)),
            ]),
        ])
    })
}

/// The characters the rules see (those that are not `<ignore>`), each with the UTF-16 offset where
/// it starts and the offset where its text ends once the format characters after it are attached.
struct Stream {
    chars: Vec<CodePoint>,
    begin: Vec<usize>,
    end: Vec<usize>,
}

impl Stream {
    fn new(units: &[u16]) -> Self {
        let mut stream = Stream {
            chars: Vec::new(),
            begin: Vec::new(),
            end: Vec::new(),
        };
        let mut at = 0;
        for unit in char::decode_utf16(units.iter().copied()) {
            let (c, len) = match unit {
                Ok(c) => (c as CodePoint, c.len_utf16()),
                Err(unpaired) => (CodePoint::from(unpaired.unpaired_surrogate()), 1),
            };
            if is_ignored(c) {
                if let Some(end) = stream.end.last_mut() {
                    *end = at + len;
                }
            } else {
                stream.chars.push(c);
                stream.begin.push(at);
                stream.end.push(at + len);
            }
            at += len;
        }
        stream
    }

    /// Every stream index at which a match of `re` can end, given the indices it may start at.
    fn ends(&self, re: &Re, starts: &BTreeSet<usize>) -> BTreeSet<usize> {
        match re {
            Re::Class(class) => starts
                .iter()
                .filter(|&&at| self.chars.get(at).is_some_and(|&c| class.contains(c)))
                .map(|&at| at + 1)
                .collect(),
            Re::Seq(parts) => parts
                .iter()
                .fold(starts.clone(), |current, part| self.ends(part, &current)),
            Re::Alt(options) => options
                .iter()
                .flat_map(|option| self.ends(option, starts))
                .collect(),
            Re::Opt(inner) => {
                let mut ends = self.ends(inner, starts);
                ends.extend(starts);
                ends
            }
            Re::Star(inner) => {
                let mut ends = starts.clone();
                let mut frontier = starts.clone();
                while !frontier.is_empty() {
                    let next = self.ends(inner, &frontier);
                    frontier = next.difference(&ends).copied().collect();
                    ends.extend(&frontier);
                }
                ends
            }
        }
    }
}

/// The UTF-16 offset of the first break after `start` when the rules begin matching at `start`
/// (`RuleBasedBreakIterator.handleNext`), or `None` at the end of the text. `start` is the offset
/// of a character; format characters at `start` do not take part in the match.
fn next_break(units: &[u16], stream: &Stream, start: usize) -> Option<usize> {
    if start >= units.len() {
        return None;
    }
    // The state machine always advances over at least one character.
    let first = match char::decode_utf16(units[start..].iter().copied().take(2)).next() {
        Some(Ok(c)) => c.len_utf16(),
        _ => 1,
    };
    let from = stream.begin.partition_point(|&begin| begin < start);
    let longest = stream
        .ends(rules(), &BTreeSet::from([from]))
        .into_iter()
        .max()
        .filter(|&end| end > from)
        .map_or(0, |end| stream.end[end - 1] - start);
    Some(start + longest.max(first))
}

/// The segmentation of one text: its breaks as the rules give them from the start of the text.
pub(super) struct WordText<'a> {
    units: &'a [u16],
    stream: Stream,
    breaks: Vec<usize>,
}

impl<'a> WordText<'a> {
    pub(super) fn new(units: &'a [u16]) -> Self {
        let stream = Stream::new(units);
        let mut breaks = vec![0];
        while let Some(next) = next_break(units, &stream, *breaks.last().unwrap_or(&0)) {
            breaks.push(next);
        }
        WordText {
            units,
            stream,
            breaks,
        }
    }

    /// `RuleBasedBreakIterator.handlePrevious`: an offset known to be a break at or before
    /// `offset`. From the low surrogate of a pair, whose high surrogate is not the first unit, the
    /// backward state machine stops at the high surrogate and reports the offset after the pair.
    fn safe_break_before(&self, offset: usize) -> usize {
        let inside_pair = offset >= 1
            && self
                .units
                .get(offset - 1)
                .is_some_and(|&u| (0xD800..0xDC00).contains(&u))
            && self
                .units
                .get(offset)
                .is_some_and(|&u| (0xDC00..0xE000).contains(&u));
        if inside_pair {
            return if offset > 1 { offset + 1 } else { 0 };
        }
        let after = self.breaks.partition_point(|&b| b <= offset);
        self.breaks[after - 1]
    }
}

/// One `BreakIterator` over a [`WordText`], with the break it remembers between calls.
pub(super) struct Boundaries<'a, 'text> {
    text: &'a WordText<'text>,
    last_known_break: Option<usize>,
}

impl<'a, 'text> Boundaries<'a, 'text> {
    pub(super) fn new(text: &'a WordText<'text>) -> Self {
        Boundaries {
            text,
            last_known_break: None,
        }
    }

    /// `BreakIterator.isBoundary`: whether the first break after `offset - 1` is `offset`.
    pub(super) fn is_boundary(&mut self, offset: usize) -> bool {
        offset == 0 || self.following(offset - 1) == Some(offset)
    }

    /// `RuleBasedBreakIterator.following`.
    fn following(&mut self, offset: usize) -> Option<usize> {
        let (units, stream) = (self.text.units, &self.text.stream);
        if offset == 0 {
            self.last_known_break = next_break(units, stream, 0);
            return self.last_known_break;
        }
        let mut result = match self.last_known_break {
            Some(known) if known < offset => Some(known),
            _ => Some(self.text.safe_break_before(offset)),
        };
        while let Some(at) = result.filter(|&at| at <= offset) {
            result = next_break(units, stream, at);
        }
        self.last_known_break = result;
        result
    }
}
