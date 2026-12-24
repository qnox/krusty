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

use super::common_supertype::definitely_non_null_ty;
use super::{Checker, CheckerScope};

/// A bare generic type reference before its arguments are known: the classifier it denotes, and
/// whether the written reference or the alias expansion is nullable.
struct BareType {
    classifier: Ty,
    nullable: bool,
}

impl Checker<'_> {
    /// The formals and expansion of the generic alias `reference` names without arguments.
    fn bare_alias_shape(
        &self,
        scope: &CheckerScope<'_>,
        reference: &TypeRef,
    ) -> Option<(Vec<String>, Ty)> {
        (reference.targs.is_empty() && reference.arg.is_none() && reference.fun_params.is_empty())
            .then(|| {
                scope
                    .type_alias(&reference.name)
                    .map(|alias| (alias.formals, alias.expansion))
                    .or_else(|| {
                        self.scoped_source_alias_identity(scope, &reference.name)
                            .and_then(|identity| self.source_alias_expansion(identity))
                    })
                    .filter(|(formals, _)| !formals.is_empty())
            })
            .flatten()
    }

    /// Resolve the type operand of `is`/`as`. Kotlin permits a generic typealias to be written as a
    /// bare runtime type (`value is Alias`, `value as Alias`): every omitted alias parameter is a
    /// star projection, while fixed components of the expansion remain exact. This is deliberately
    /// separate from [`Self::type_ref_ty`], because an omitted argument in a declaration type is
    /// still an arity error.
    pub(super) fn runtime_type_ref_ty(
        &mut self,
        scope: &CheckerScope<'_>,
        reference: &TypeRef,
    ) -> Ty {
        let bare_alias = self.bare_alias_shape(scope, reference);
        let Some((formals, expansion)) = bare_alias else {
            return self.with_bare_outermost_type(reference, |checker| {
                checker.type_ref_ty(scope, reference)
            });
        };

        // Source alias parameters cannot declare bounds, so their star-projected readable upper
        // bound is `Any?`, exactly as for an explicit `Alias<*>` application.
        let star = Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")));
        let bindings = formals
            .into_iter()
            .map(|formal| (crate::types::TyParamName::from(formal), star))
            .collect::<crate::symbol_resolver::GSigBinds>();
        let mut resolved = crate::types::ty_subst_alias_expansion(expansion, &bindings);
        if reference.definitely_non_null() {
            resolved = definitely_non_null_ty(resolved);
        }
        if reference.nullable() && resolved != Ty::Error {
            resolved = Ty::nullable(resolved);
        }
        if resolved != Ty::Error && !reference.is_import() {
            self.resolved_type_tys
                .insert((reference.span.lo, reference.span.hi), resolved);
        }
        resolved
    }

    /// Check a bare generic right-hand side of `is` or `as` against `operand_ty`.
    ///
    /// Returns `Some(target)` when the reference either is not bare or takes its arguments from
    /// `operand_ty` (with a bare reference normalized to its raw classifier and nullability for
    /// downstream argument application), or `None` after reporting `NO_TYPE_ARGUMENTS_ON_RHS`.
    pub(super) fn check_bare_rhs_type(
        &mut self,
        scope: &CheckerScope<'_>,
        reference: &TypeRef,
        operand_ty: Ty,
        resolved: Ty,
    ) -> Option<Ty> {
        match self.bare_type_reference(scope, reference, resolved) {
            None => Some(resolved),
            Some(Ok(bare))
                if self
                    .bare_type_application(operand_ty, bare.classifier)
                    .is_some() =>
            {
                Some(if bare.nullable {
                    Ty::nullable(bare.classifier)
                } else {
                    bare.classifier
                })
            }
            Some(Ok(BareType { classifier, .. })) | Some(Err(classifier)) => {
                self.report_no_type_arguments_on_rhs(reference, classifier);
                None
            }
        }
    }

    /// The classifier a bare generic type reference denotes, or `None` when the reference gives
    /// its arguments (or is no generic classifier). `resolved` is the type the reference resolved
    /// to with its alias expanded over star projections.
    fn bare_type_reference(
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
            let name = class.kotlin_class_internal()?;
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
    fn bare_type_application(&self, operand: Ty, classifier: Ty) -> Option<Ty> {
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
    fn report_no_type_arguments_on_rhs(&mut self, reference: &TypeRef, classifier: Ty) {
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
