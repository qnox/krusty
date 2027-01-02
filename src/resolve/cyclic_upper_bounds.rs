//! kotlinc's `CYCLIC_GENERIC_UPPER_BOUND`: type parameters of one declaration whose upper bounds
//! name one another (`class A<B : B>`, `class C<X : Y, Y : X>`).
//!
//! The rule works on resolved bounds: a bound that resolved to another type parameter of the same
//! declaration is an edge between the two. A bound that merely mentions a parameter
//! (`Comparable<X>`) resolves to a classifier application and is not an edge. A parameter is on a
//! cycle when its edges lead back to it; the cycle is the parameters that reach one another, listed
//! in declaration order.

use crate::diag::Span;
use crate::types::{Ty, TyKind};

/// Resolved bound `bound` of the declaration, which `owner` declares and which resolved to the
/// declaration's own parameter `target`; both are declaration ordinals.
#[derive(Clone, Copy)]
struct ParameterBound {
    owner: usize,
    target: usize,
}

/// What kotlinc reports for one declaration's bounds.
struct CyclicBounds {
    /// For each bound, in the order given, the cycle it closes rendered as kotlinc names it.
    closing: Vec<Option<String>>,
    /// For each type parameter, the cycle it sits on.
    members: Vec<Option<String>>,
}

/// The message kotlinc prints for a cycle of `names`.
fn message(names: &str) -> String {
    format!("type parameter has cyclic upper bounds: {names}.")
}

/// Find the cycles among `parameters` formed by `bounds`, where `bounds[i]` is `None` for a bound
/// that is not another parameter of the declaration.
fn find(parameters: &[String], bounds: &[Option<ParameterBound>]) -> CyclicBounds {
    let count = parameters.len();
    let mut reach = vec![vec![false; count]; count];
    for edge in bounds.iter().flatten() {
        reach[edge.owner][edge.target] = true;
    }
    for via in 0..count {
        let through = reach[via].clone();
        for row in reach.iter_mut().filter(|row| row[via]) {
            for (slot, reaches) in row.iter_mut().zip(&through) {
                *slot |= *reaches;
            }
        }
    }
    let cycle_of = |member: usize| {
        reach[member][member].then(|| {
            (0..count)
                .filter(|other| reach[member][*other] && reach[*other][member])
                .map(|other| parameters[other].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
    };
    CyclicBounds {
        closing: bounds
            .iter()
            .map(|bound| {
                bound
                    .filter(|edge| reach[edge.target][edge.owner])
                    .and_then(|edge| cycle_of(edge.owner))
            })
            .collect(),
        members: (0..count).map(cycle_of).collect(),
    }
}

/// One written upper bound of a declaration, with the type it resolved to.
struct WrittenBound<'a> {
    /// The source name of the type parameter that declares the bound.
    owner: &'a str,
    resolved: Ty,
    /// The bound as written.
    span: Span,
    /// The declaring type parameter as its `<…>` list wrote it.
    owner_span: Span,
}

/// What to report for a declaration, and which of its bounds are erroneous.
struct Analysis {
    /// For each bound, in the order given, whether it closes a cycle.
    cyclic: Vec<bool>,
    /// Where kotlinc reports, with its message: at each cyclic bound for a classifier, at each
    /// type parameter on a cycle for a callable.
    reports: Vec<(Span, String)>,
}

/// Find the cycles among a declaration's `parameters` formed by its resolved `bounds`.
/// `identities` are the declaration's own type-parameter identities in declaration order; a bound
/// that resolved to anything else is not an edge.
fn analyze(
    parameters: &[String],
    bounds: &[WrittenBound<'_>],
    identities: &[&str],
    at_classifier_bound: bool,
) -> Analysis {
    let edges = bounds
        .iter()
        .map(|bound| {
            let (TyKind::TyParam(target, _) | TyKind::Var(target, _)) =
                bound.resolved.non_null_keeping_mutability().kind()
            else {
                return None;
            };
            Some(ParameterBound {
                owner: parameters.iter().position(|name| name == bound.owner)?,
                target: identities.iter().position(|own| *own == target.as_str())?,
            })
        })
        .collect::<Vec<_>>();
    let found = find(parameters, &edges);
    let mut reports = Vec::new();
    if at_classifier_bound {
        for (bound, names) in bounds.iter().zip(&found.closing) {
            if let Some(names) = names {
                reports.push((bound.span, message(names)));
            }
        }
    } else {
        for (parameter, names) in found.members.iter().enumerate() {
            let Some(names) = names else { continue };
            let declared = edges
                .iter()
                .position(|edge| edge.is_some_and(|edge| edge.owner == parameter));
            if let Some(declared) = declared {
                reports.push((bounds[declared].owner_span, message(names)));
            }
        }
    }
    Analysis {
        cyclic: found.closing.iter().map(Option::is_some).collect(),
        reports,
    }
}

/// Kind of upper-bound diagnostic reported for a declaration's type parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UpperBoundDiagnostic {
    Cyclic,
    Array,
    ExtensionFunction,
}

impl UpperBoundDiagnostic {
    /// The factory a report of this kind carries when it is not named by its identity alone, as
    /// a cycle is.
    pub(super) fn factory_name(self) -> Option<crate::diag::DiagnosticName> {
        match self {
            Self::Cyclic => None,
            Self::Array => Some(crate::diag::names::UPPER_BOUND_CANNOT_BE_ARRAY),
            Self::ExtensionFunction => {
                Some(crate::diag::names::UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE)
            }
        }
    }

    /// Where kotlinc reports this: a function type bound at its whole `written` text,
    /// parentheses included, and the others at the span they are raised with.
    pub(super) fn anchor(self, span: Span, written: impl FnOnce(Span) -> Span) -> Span {
        match self {
            Self::ExtensionFunction => written(span),
            Self::Cyclic | Self::Array => span,
        }
    }

    /// The identity under which a signature records this report at `span`.
    pub(super) fn identity(self, span: Span) -> crate::diag::DiagnosticIdentity {
        match self {
            Self::Cyclic => crate::diag::DiagnosticIdentity::CyclicUpperBound { reference: span },
            Self::Array => crate::diag::DiagnosticIdentity::ArrayUpperBound { parameter: span },
            Self::ExtensionFunction => {
                crate::diag::DiagnosticIdentity::ExtensionFunctionUpperBound { reference: span }
            }
        }
    }
}

/// Whether `target` rejects an array as an upper bound, which only the JVM does.
pub(super) fn forbids_array_upper_bounds(
    target: crate::compilation_target::CompilationTarget,
) -> bool {
    target == crate::compilation_target::CompilationTarget::Jvm
}

/// Report cyclic, extension or contextual function, and (on JVM targets) array upper bounds among a declaration's type `parameters`,
/// from its written bounds (`owner` name, written span and the declaring parameter's span) beside
/// the resolved type of each bound. `identities` are the declaration's own type-parameter
/// identities in declaration order. `record` receives each report; the result says, per bound,
/// whether it closes a cycle and so must constrain nothing.
pub(super) fn report<'a>(
    parameters: &[String],
    written: impl Iterator<Item = (&'a str, Span, Span)>,
    resolved: &[Ty],
    identities: &[&str],
    at_classifier_bound: bool,
    forbid_array_upper_bounds: bool,
    record: &mut dyn FnMut(UpperBoundDiagnostic, Span, String),
) -> Vec<bool> {
    let bounds = written
        .zip(resolved)
        .map(|((owner, span, owner_span), resolved)| WrittenBound {
            owner,
            resolved: *resolved,
            span,
            owner_span,
        })
        .collect::<Vec<_>>();
    let analysis = analyze(parameters, &bounds, identities, at_classifier_bound);
    for (span, message) in analysis.reports {
        record(UpperBoundDiagnostic::Cyclic, span, message);
    }
    // `UPPER_BOUND_CANNOT_BE_ARRAY` is a JVM-only restriction in kotlinc; Native, Wasm, and JS
    // allow array types as upper bounds.
    if forbid_array_upper_bounds {
        report_array_upper_bounds(
            parameters,
            bounds.iter().map(|bound| (bound.owner, bound.owner_span)),
            resolved,
            &mut |span, message| record(UpperBoundDiagnostic::Array, span, message),
        );
    }
    for bound in &bounds {
        if is_extension_or_context_function(bound.resolved) {
            record(
                UpperBoundDiagnostic::ExtensionFunction,
                bound.span,
                "extension or contextual function type cannot be used as an upper bound."
                    .to_string(),
            );
        }
    }
    analysis.cyclic
}

/// Whether `ty`, nullable or not, is a function type with a receiver or context parameters.
fn is_extension_or_context_function(ty: Ty) -> bool {
    matches!(
        ty.non_null().kind(),
        TyKind::Fun(signature) if signature.has_receiver || signature.context_count > 0
    )
}

/// Report `UPPER_BOUND_CANNOT_BE_ARRAY` at each type parameter whose written upper bound resolved
/// to a non-unsigned reference or primitive array, once per offending parameter in declaration
/// order.
fn report_array_upper_bounds<'a>(
    parameters: &[String],
    bounds: impl IntoIterator<Item = (&'a str, Span)>,
    resolved: &[Ty],
    emit: &mut impl FnMut(Span, String),
) {
    let mut offending = vec![None::<Span>; parameters.len()];
    for ((owner, owner_span), &ty) in bounds.into_iter().zip(resolved) {
        let non_null = ty.non_null();
        if !non_null.is_array() || non_null.is_unsigned_array() {
            continue;
        }
        let Some(ordinal) = parameters.iter().position(|name| name == owner) else {
            continue;
        };
        offending[ordinal].get_or_insert(owner_span);
    }
    for span in offending.into_iter().flatten() {
        emit(
            span,
            "Upper bound of type parameter cannot be an array.".to_string(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(letters: &[&str]) -> Vec<String> {
        letters.iter().map(|letter| (*letter).to_owned()).collect()
    }

    fn edge(owner: usize, target: usize) -> Option<ParameterBound> {
        Some(ParameterBound { owner, target })
    }

    #[test]
    fn a_bound_naming_its_own_parameter_is_a_cycle_of_one() {
        let found = find(&names(&["B"]), &[edge(0, 0)]);
        assert_eq!(found.closing, [Some("B".to_owned())]);
        assert_eq!(found.members, [Some("B".to_owned())]);
    }

    #[test]
    fn a_cycle_lists_its_parameters_in_declaration_order_and_leaves_tails_out() {
        let found = find(
            &names(&["P", "Q", "R"]),
            &[edge(0, 1), edge(1, 0), edge(2, 0), None],
        );
        assert_eq!(
            found.closing,
            [Some("P, Q".to_owned()), Some("P, Q".to_owned()), None, None]
        );
        assert_eq!(
            found.members,
            [Some("P, Q".to_owned()), Some("P, Q".to_owned()), None]
        );
    }

    #[test]
    fn a_chain_of_bounds_is_not_a_cycle() {
        let found = find(&names(&["T", "U"]), &[edge(0, 1)]);
        assert!(found.closing.iter().all(Option::is_none));
        assert_eq!(found.members, [None, None]);
    }

    #[test]
    fn array_upper_bound_reports_reference_and_primitive_arrays_once_per_parameter() {
        let params = names(&["A", "B", "C", "D"]);
        let span_a = Span::new(10, 20);
        let span_b = Span::new(30, 40);
        let span_c = Span::new(50, 60);
        let span_d = Span::new(70, 80);
        let written = [
            ("A", span_a),
            ("A", Span::new(90, 100)),
            ("B", span_b),
            ("C", span_c),
            ("D", span_d),
        ];
        let resolved = [
            Ty::array(Ty::nullable(Ty::obj("kotlin/Any"))),
            Ty::array(Ty::String),
            Ty::nullable(Ty::obj("kotlin/IntArray")),
            Ty::obj("kotlin/UIntArray"),
            Ty::obj_args("kotlin/collections/List", &[Ty::obj("kotlin/Any")]),
        ];
        let mut reported = Vec::new();
        report_array_upper_bounds(&params, written, &resolved, &mut |span, msg| {
            reported.push((span, msg));
        });
        assert_eq!(
            reported,
            vec![
                (
                    span_a,
                    "Upper bound of type parameter cannot be an array.".to_string()
                ),
                (
                    span_b,
                    "Upper bound of type parameter cannot be an array.".to_string()
                ),
            ]
        );

        let cyclic_span = Span::new(110, 120);
        let check_report = |forbid_array_upper_bounds: bool| {
            let mut emitted = Vec::new();
            let cyclic = report(
                &names(&["T", "A"]),
                [
                    ("T", cyclic_span, cyclic_span),
                    ("A", Span::new(130, 140), span_b),
                ]
                .into_iter(),
                &[
                    Ty::ty_param("T", Ty::obj("kotlin/Any")),
                    Ty::array(Ty::String),
                ],
                &["T", "A"],
                true,
                forbid_array_upper_bounds,
                &mut |kind, span, _| emitted.push((kind, span)),
            );
            assert_eq!(cyclic, vec![true, false]);
            emitted
        };
        assert_eq!(
            check_report(true),
            vec![
                (UpperBoundDiagnostic::Cyclic, cyclic_span),
                (UpperBoundDiagnostic::Array, span_b),
            ]
        );
        assert_eq!(
            check_report(false),
            vec![(UpperBoundDiagnostic::Cyclic, cyclic_span)]
        );
    }
}
