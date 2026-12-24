//! The type arguments of a bare generic type written as the right-hand side of `is` or `as`
//! (`x is List`, `x as Alias`): kotlinc takes them from the operand's type and reports
//! `NO_TYPE_ARGUMENTS_ON_RHS` where they cannot be taken.
//!
//! A bare alias denotes the classifier its expansion applies. It must apply that classifier to
//! distinct alias parameters or star projections, so each argument has one meaning; an expansion
//! that fixes an argument (`MutableMap<String, T>`), repeats a parameter (`MutableMap<T, T>`) or
//! projects one (`MutableList<out T>`) has none, and kotlinc reports it.

use crate::ast::TypeRef;
use crate::symbol_source::SymbolSource as _;
use crate::types::{Ty, TyKind};

use super::{Checker, CheckerScope};

/// A bare generic type reference before its arguments are known: the classifier it denotes, and
/// whether the written reference or the alias expansion is nullable.
pub(super) struct BareType {
    pub(super) classifier: Ty,
    pub(super) nullable: bool,
}

impl Checker<'_> {
    /// The classifier a bare generic type reference denotes, or `None` when the reference gives
    /// its arguments (or is no generic classifier). `resolved` is the type the reference resolved
    /// to with its alias expanded over star projections.
    pub(super) fn bare_type_reference(
        &mut self,
        scope: &CheckerScope<'_>,
        reference: &TypeRef,
        resolved: Ty,
    ) -> Option<Result<BareType, Ty>> {
        if resolved.contains_error() || resolved.non_null().is_ty_param() {
            return None;
        }
        if let Some((formals, expansion)) = self.bare_alias_shape(scope, reference) {
            let class = expansion.non_null();
            let Some(name) = class.kotlin_class_internal() else {
                return None;
            };
            let mut seen = Vec::new();
            let parameters_only = class
                .type_args()
                .iter()
                .all(|argument| match argument.kind() {
                    TyKind::StarProjection(_) => true,
                    TyKind::TyParam(identity, _) => {
                        let known = formals.iter().any(|formal| {
                            crate::types::TyParamName::from(formal.clone()) == identity
                        }) && !seen.contains(&identity);
                        seen.push(identity);
                        known
                    }
                    _ => false,
                });
            let raw = Ty::obj_name(name);
            if !parameters_only {
                return Some(Err(raw));
            }
            return Some(Ok(BareType {
                classifier: raw,
                nullable: expansion.is_nullable() || reference.nullable(),
            }));
        }
        let class = resolved.non_null();
        if !class.type_args().is_empty() || !reference.targs.is_empty() {
            return None;
        }
        let name = class.kotlin_class_internal()?;
        let generic = self
            .fed_source()
            .classifier(name)
            .is_some_and(|shape| !shape.type_params.is_empty());
        generic.then(|| {
            Ok(BareType {
                classifier: Ty::obj_name(name),
                nullable: reference.nullable(),
            })
        })
    }

    /// The type a bare reference applies to the arguments `operand` proves, or `None` when it
    /// proves none.
    pub(super) fn bare_type_application(&self, operand: Ty, classifier: Ty) -> Option<Ty> {
        let operand = operand.approximate_captures();
        if operand.contains_error() {
            return Some(classifier);
        }
        let applied = crate::symbol_resolver::apply_subtype_arguments_from_supertype(
            &self.fed_source(),
            classifier,
            operand.non_null(),
        );
        (applied != classifier).then_some(applied)
    }

    /// Report `NO_TYPE_ARGUMENTS_ON_RHS` for the bare `classifier` written at `reference`.
    pub(super) fn report_no_type_arguments_on_rhs(&mut self, reference: &TypeRef, classifier: Ty) {
        let Some(name) = classifier.kotlin_class_internal() else {
            return;
        };
        let count = self
            .fed_source()
            .classifier(name)
            .map_or(0, |shape| shape.type_params.len());
        let star = Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")));
        let starred = Ty::obj_args_name(name, &vec![star; count]);
        let rendered = self.diagnostic_type_name(starred, &[starred]);
        self.diags.report_error(
            self.file.written_type_span(reference.span),
            crate::diagnostic_wording::no_type_arguments_on_rhs(count, &rendered),
        );
    }
}
