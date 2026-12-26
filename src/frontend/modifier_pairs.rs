//! kotlinc's rules over the modifiers one declaration writes together: `INCOMPATIBLE_MODIFIERS`
//! for a pair that cannot hold at once and `REPEATED_MODIFIER` for a keyword written twice.
//!
//! kotlinc (`FirModifierChecker`) walks the written modifiers in order and compares each with
//! every earlier one. An incompatible pair is reported on both keywords, each naming the other;
//! a keyword is reported at most once, so one the target or containing-declaration rule already
//! reported is not reported again, while its partner still is. The pair table is the set kotlinc
//! 2.5.0 reports, read from its output over every ordered pair of the thirty modifier keywords on
//! each declaration kind; `inline` with `value` was incompatible before `inline class` was
//! retired in 2.5.0.

use crate::ast::ModifierKeyword;
use crate::diag::names;
use crate::diag::{DiagnosticName, Span};
use crate::kotlin_version::{KotlinVersion, ReferenceProfile};

use ModifierKeyword::*;

/// Unordered pairs no declaration can write together.
const INCOMPATIBLE: &[(ModifierKeyword, ModifierKeyword)] = &[
    (Abstract, Const),
    (Abstract, Data),
    (Abstract, Final),
    (Actual, Expect),
    (Const, Open),
    (Const, Override),
    (Crossinline, Noinline),
    (Data, Expect),
    (Data, Inline),
    (Data, Inner),
    (Data, Open),
    (Data, Sealed),
    (Data, Value),
    (Final, Open),
    (Final, Sealed),
    (Inner, Sealed),
    (Internal, Private),
    (Internal, Protected),
    (Internal, Public),
    (Open, Sealed),
    (Override, Private),
    (Private, Protected),
    (Private, Public),
    (Protected, Public),
];

/// `private` cannot be written with these on a member or a parameter property, but a class may
/// be both.
const PRIVATE_WITH: &[ModifierKeyword] = &[Open, Abstract];

/// Pairs that stopped being incompatible in a later release.
const INCOMPATIBLE_BEFORE_2_5_0: &[(ModifierKeyword, ModifierKeyword)] = &[(Inline, Value)];

/// What the pair rules need to know about the declaration that wrote the modifiers.
#[derive(Clone, Copy)]
pub(super) struct Declared {
    /// A class, object or interface.
    pub(super) classifier: bool,
}

fn incompatible(
    first: ModifierKeyword,
    second: ModifierKeyword,
    declared: Declared,
    reference: ReferenceProfile,
) -> bool {
    let listed = |pairs: &[(ModifierKeyword, ModifierKeyword)]| {
        pairs
            .iter()
            .any(|&(a, b)| (a, b) == (first, second) || (a, b) == (second, first))
    };
    listed(INCOMPATIBLE)
        || (!reference.at_least(KotlinVersion::V2_5_0) && listed(INCOMPATIBLE_BEFORE_2_5_0))
        || (!declared.classifier
            && ((first == Private && PRIVATE_WITH.contains(&second))
                || (second == Private && PRIVATE_WITH.contains(&first))))
}

/// The pair reports for `modifiers`, written in source order. `reported` holds the keywords the
/// target and containing-declaration rules reported already.
pub(super) fn reports(
    modifiers: &[(ModifierKeyword, Span)],
    reported: &[Span],
    declared: Declared,
    reference: ReferenceProfile,
) -> Vec<(Span, DiagnosticName, String)> {
    let mut reported: Vec<Span> = reported.to_vec();
    let mut out = Vec::new();
    let mut report = |span: Span, name: DiagnosticName, message: String| {
        if !reported.contains(&span) {
            reported.push(span);
            out.push((span, name, message));
        }
    };
    for (index, &(second, second_span)) in modifiers.iter().enumerate() {
        for &(first, first_span) in &modifiers[..index] {
            if first == second {
                report(
                    second_span,
                    names::REPEATED_MODIFIER,
                    format!("Repeated '{}'.", second.keyword()),
                );
            } else if incompatible(first, second, declared, reference) {
                report(
                    second_span,
                    names::INCOMPATIBLE_MODIFIERS,
                    format!(
                        "Modifier '{}' is incompatible with '{}'.",
                        second.keyword(),
                        first.keyword()
                    ),
                );
                report(
                    first_span,
                    names::INCOMPATIBLE_MODIFIERS,
                    format!(
                        "Modifier '{}' is incompatible with '{}'.",
                        first.keyword(),
                        second.keyword()
                    ),
                );
            }
        }
    }
    out
}
