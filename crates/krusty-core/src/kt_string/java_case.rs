//! `String.toLowerCase(Locale.ROOT)` as the JDK defines it.
//!
//! Each character takes its Unicode lowercase mapping, with the two entries of the JDK's
//! `ConditionalSpecialCasing` that apply to the root locale: U+0130 becomes `i` followed by a
//! combining dot above, and U+03A3 becomes the final sigma when it ends a word. A word is
//! delimited by the JDK's word `BreakIterator` ([`super::word_break`]) and is cased by
//! `Character.getType` plus the `Other_Lowercase`/`Other_Uppercase` ranges the JDK lists, which
//! differs from the contextual sigma rule of Rust's `str::to_lowercase`.

use unicode_general_category::{get_general_category, GeneralCategory as Gc};

use super::word_break::{Boundaries, CodePoint, WordText};
use super::{KtString, KtStringBuf};

const CAPITAL_SIGMA: u16 = 0x03A3;
const SMALL_SIGMA: &str = "\u{03C3}";
const FINAL_SIGMA: &str = "\u{03C2}";

pub(super) fn to_lowercase(value: &KtString) -> KtString {
    let units: Vec<u16> = value.units().collect();
    let words = units
        .contains(&CAPITAL_SIGMA)
        .then(|| WordText::new(&units));
    let mut output = KtStringBuf::new();
    let mut at = 0;
    for decoded in char::decode_utf16(units.iter().copied()) {
        match decoded {
            Err(unpaired) => {
                output.push_unit(unpaired.unpaired_surrogate());
                at += 1;
            }
            Ok(c) => {
                match (c, &words) {
                    ('\u{3A3}', Some(words)) => output.push_str(
                        if is_final_cased(&units, &mut Boundaries::new(words), at) {
                            FINAL_SIGMA
                        } else {
                            SMALL_SIGMA
                        },
                    ),
                    ('\u{130}', _) => output.push_str("i\u{307}"),
                    _ => output.push_str(simple_lowercase(c).encode_utf8(&mut [0; 4])),
                }
                at += c.len_utf16();
            }
        }
    }
    output.finish()
}

/// `Character.toLowerCase(int)`: the one-to-one mapping.
fn simple_lowercase(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => c,
    }
}

/// `String.codePointBefore` for an offset after the first unit.
fn code_point_before(units: &[u16], at: usize) -> CodePoint {
    let low = units[at - 1];
    match at.checked_sub(2).map(|high| units[high]) {
        Some(high) if (0xD800..0xDC00).contains(&high) && (0xDC00..0xE000).contains(&low) => {
            0x10000 + ((CodePoint::from(high) - 0xD800) << 10) + (CodePoint::from(low) - 0xDC00)
        }
        _ => CodePoint::from(low),
    }
}

/// `String.codePointAt`.
fn code_point_at(units: &[u16], at: usize) -> CodePoint {
    match (units[at], units.get(at + 1)) {
        (high, Some(&low))
            if (0xD800..0xDC00).contains(&high) && (0xDC00..0xE000).contains(&low) =>
        {
            0x10000 + ((CodePoint::from(high) - 0xD800) << 10) + (CodePoint::from(low) - 0xDC00)
        }
        (unit, _) => CodePoint::from(unit),
    }
}

fn char_count(c: CodePoint) -> usize {
    if c >= 0x10000 {
        2
    } else {
        1
    }
}

/// `ConditionalSpecialCasing.isFinalCased`: within the word containing the character at `index`
/// there is a cased letter before it and none after it.
fn is_final_cased(units: &[u16], boundaries: &mut Boundaries, index: usize) -> bool {
    let mut at = index;
    while !boundaries.is_boundary(at) {
        let before = code_point_before(units, at);
        if is_cased(before) {
            let mut after = index + char_count(code_point_at(units, index));
            while after < units.len() && !boundaries.is_boundary(after) {
                let next = code_point_at(units, after);
                if is_cased(next) {
                    return false;
                }
                after += char_count(next);
            }
            return true;
        }
        at -= char_count(before);
    }
    false
}

/// `ConditionalSpecialCasing.isCased`.
fn is_cased(c: CodePoint) -> bool {
    if let Some(c) = char::from_u32(c) {
        if matches!(
            get_general_category(c),
            Gc::LowercaseLetter | Gc::UppercaseLetter | Gc::TitlecaseLetter
        ) {
            return true;
        }
    }
    // `Other_Lowercase` and `Other_Uppercase`, as the JDK enumerates them.
    matches!(
        c,
        0x02B0..=0x02B8
            | 0x02C0..=0x02C1
            | 0x02E0..=0x02E4
            | 0x0345
            | 0x037A
            | 0x1D2C..=0x1D61
            | 0x2160..=0x217F
            | 0x24B6..=0x24E9
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lower(value: &str) -> String {
        String::from_utf16_lossy(
            &to_lowercase(&KtString::from(value))
                .units()
                .collect::<Vec<_>>(),
        )
    }

    /// Each pair is a string and what the JDK's `String.toLowerCase(Locale.ROOT)` returns for it.
    #[test]
    fn a_sigma_ends_a_word_by_the_jdk_word_rules() {
        let cases = [
            ("ΑΣ", "ας"),
            ("Σ", "σ"),
            ("ΑΣΑ", "ασα"),
            ("ΑΣ ΑΣ", "ας ας"),
            ("ΑΣΣ", "ασς"),
            ("1Σ", "1σ"),
            ("ΑΣ1", "ας1"),
            // Punctuation inside a word joins its letters only where the JDK rules say so.
            ("ΑΣ:Α", "ας:α"),
            ("ΑΣ,Α", "ας,α"),
            ("ΑΣ,1", "ας,1"),
            ("ΑΣ.Α", "ασ.α"),
            ("ΑΣ-Α", "ασ-α"),
            ("ΑΣ_Α", "ασ_α"),
            ("Α.Σ", "α.ς"),
            ("ΑΣ'", "ας'"),
            // Format characters and marks do not end a word.
            ("Α\u{ad}Σ", "α\u{ad}ς"),
            ("ΑΣ\u{200b}", "ας\u{200b}"),
            ("ΑΣ\u{301}", "ας\u{301}"),
            // A cased modifier letter after the sigma keeps the word going.
            ("ΑΣ\u{2b0}", "ασ\u{2b0}"),
            ("ΑΣ\u{345}", "ασ\u{345}"),
            // Supplementary letters are cased, and break iteration treats them as the JDK does.
            ("\u{10400}Σ", "\u{10428}ς"),
            ("Σ\u{10400}", "σ\u{10428}"),
        ];
        for (input, expected) in cases {
            assert_eq!(lower(input), expected, "lowercase of {input:?}");
        }
    }

    #[test]
    fn dotted_capital_i_lowercases_to_i_and_a_combining_dot() {
        assert_eq!(lower("İ"), "i\u{307}");
        assert_eq!(lower("İΣ"), "i\u{307}ς");
    }

    #[test]
    fn an_unpaired_surrogate_is_kept_and_is_not_a_cased_letter() {
        let value = KtString::from_units(vec![0x391, 0xD800, 0x3A3]);
        assert_eq!(
            to_lowercase(&value).units().collect::<Vec<_>>(),
            [0x3B1, 0xD800, 0x3C3]
        );
    }

    #[test]
    fn many_short_segments_before_a_sigma_are_segmented_in_linear_time() {
        let text = format!("{}ΑΣ", "!".repeat(20_000));
        let expected = format!("{}ας", "!".repeat(20_000));
        assert_eq!(lower(&text), expected);
    }
}
