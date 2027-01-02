//! Casts that have already run, for a later operand of the same expression.
//!
//! An eager operator evaluates its left operand completely before the right, so a non-null `as`
//! there has run. `&&` and `||` do not: their right operands can be skipped. A cast to a type
//! parameter also records the erasure the runtime checks.

use crate::ast::{Expr, ExprId, StmtId, TypeRef};
use crate::ir::{CastParameterNames, SelectedAliasShape, WrittenNameSource};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};

pub(crate) mod signature_evaluation;

use super::scope::{NarrowPath, PathRoot, ScopeKind};
use super::stable_path::StablePathRead;
use super::{Checker, CheckerScope, ExprLowering};

impl Checker<'_> {
    /// `Array` has no runtime type without its element: a bare `is Array`/`as Array` target is
    /// kotlinc's "one type argument expected".
    pub(super) fn reject_bare_array_type_ref(&mut self, ty: &crate::ast::TypeRef) -> bool {
        let bare = ty.name == "Array" && ty.targs.is_empty() && ty.arg.is_none();
        if bare {
            self.diags.error(
                ty.span,
                "one type argument expected. Use 'Array<*>' if you do not intend to pass type arguments."
                    .to_string(),
            );
        }
        bare
    }

    /// Publishes the runtime plan of the cast `e`: its type-parameter erasure, and whether the
    /// operand's type and the target erase to one classifier (the rule `is` plans with), so that
    /// the cast can only change type arguments or nullability.
    pub(super) fn plan_runtime_cast(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        operand: Ty,
        target: Ty,
        safe_cast: bool,
        trusts_smart_cast: bool,
    ) {
        let parameter_names = match self.file.expr(e) {
            Expr::As { ty, .. } if !safe_cast => {
                Some(self.written_cast_parameter_names(ty, target))
            }
            _ => None,
        }
        .filter(|names| !names.is_empty())
        .map(Box::new);
        // A written cast requires no narrowed operand, so kotlinc casts a smart-cast property
        // at its declared type, and the cast is planned against that type.
        // A value the narrowing makes a value class of the target's class is the one exception:
        // kotlinc keeps that narrowed value and writes no cast at all.
        let narrowed_value_class_of_target = self.ty_is_value_class(operand)
            && crate::symbol_resolver::resolution_subtype(
                &self.fed_source(),
                operand.non_null(),
                target.non_null(),
            );
        let declared_operand = self
            .declared_property_operand(scope, e, operand)
            .filter(|_| !narrowed_value_class_of_target);
        let operand = declared_operand.unwrap_or(operand);
        let erased = self.runtime_cast_erasure(scope, target, safe_cast);
        let same_erased_upper_bound =
            crate::erased_upper_bound::same_erased_upper_bound(&self.fed_source(), operand, target);
        let statically_satisfied = same_erased_upper_bound
            || crate::symbol_resolver::resolution_subtype(
                &self.fed_source(),
                operand.non_null(),
                target,
            );
        self.expr_lowers.insert(
            e,
            ExprLowering::RuntimeCast {
                erased,
                trusts_smart_cast,
                same_erased_upper_bound,
                statically_satisfied,
                parameter_names,
                declared_operand,
            },
        );
    }

    /// The declared type of the property the cast `e` reads, when a smart cast narrowed that read
    /// to `narrowed`.
    fn declared_property_operand(
        &self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        narrowed: Ty,
    ) -> Option<Ty> {
        let Expr::As { operand, .. } = self.file.expr(e) else {
            return None;
        };
        let path = self.expr_access_path(*operand)?;
        if path.segments.is_empty() && !matches!(path.root, PathRoot::TopLevel(_)) {
            return None;
        }
        self.lookup_path_narrowing(scope, &path)?;
        StablePathRead::new(self)
            .declared_ty(scope, &path)
            .filter(|declared| *declared != narrowed)
    }

    /// The parameter names `written` spells for the function types inside the checked `target`.
    fn written_cast_parameter_names(&self, written: &TypeRef, target: Ty) -> CastParameterNames {
        CastParameterNames::of_written(
            written,
            target,
            &WrittenNameSource {
                name_at: &|occurrence| {
                    self.file
                        .function_type_parameter_names
                        .get(&occurrence)
                        .map(|name| name.as_str().into())
                },
                alias_at: &|reference| {
                    self.selected_type_alias_applications
                        .get(&(reference.span.lo, reference.span.hi))
                        .map(|alias| SelectedAliasShape {
                            formals: alias.formals.clone(),
                            expansion: alias.expansion,
                            spelling: alias.expansion_spelling.clone(),
                        })
                },
            },
        )
    }

    /// What a runtime cast to `target` checks when `target` is a type parameter: its erasure over
    /// the bounds in scope. A reified parameter is specialized at its inline site, so it is
    /// checked as written.
    pub(super) fn runtime_cast_erasure(
        &self,
        scope: &CheckerScope<'_>,
        target: Ty,
        safe_cast: bool,
    ) -> Option<Ty> {
        crate::ir::cast_erasure(
            target,
            safe_cast,
            |parameter| match parameter.kind() {
                TyKind::TyParam(identity, _) | TyKind::Var(identity, _) => scope
                    .map_tparam_identity(identity, |_, _, reified| reified)
                    .unwrap_or(false),
                _ => false,
            },
            |_, parameter| {
                let (TyKind::TyParam(_, first) | TyKind::Var(_, first)) = parameter.kind() else {
                    return None;
                };
                let mut bounds = vec![first];
                bounds.extend(scope.tparam_extra_bounds(parameter));
                Some(bounds)
            },
            |owner| {
                Ok::<_, std::convert::Infallible>(
                    self.fed_source()
                        .classifier(owner)
                        .is_some_and(|classifier| classifier.is_interface()),
                )
            },
        )
        .unwrap_or_else(|never| match never {})
    }

    /// A cast target that resolves to a generic classifier with no arguments (`g as? Auto`) takes
    /// them from the operand's type, as a type test does: `Gen<*>` casts to `Auto<*>`,
    /// `Gen<String>` to `Auto<String>`. The decision is made on the resolved target, so an alias
    /// with a fixed application (`typealias IntAuto = Auto<Int>`) stays `Auto<Int>`, and a type
    /// parameter target (`x as T`) is already complete.
    pub(super) fn cast_target_with_operand_arguments(&self, operand: Ty, target: Ty) -> Ty {
        crate::symbol_resolver::hierarchy_projection::bare_cast_target(
            &self.fed_source(),
            target,
            || Ok::<_, std::convert::Infallible>(operand),
        )
        .unwrap_or(target)
    }

    /// Collect checked-cast facts from subexpressions that certainly ran when `expression` ran.
    pub(super) fn as_cast_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
    ) {
        let mut evaluated = Vec::new();
        crate::ast::definitely_evaluated::for_each_in_expression(
            self.file,
            expression,
            &mut |expression| evaluated.push(expression),
        );
        for expression in evaluated {
            self.append_as_cast_narrowing(scope, expression, out);
        }
    }

    /// Checked-cast facts established by every normally completing path through `statement`.
    pub(super) fn as_cast_narrowings_after_statement(
        &self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        out: &mut Vec<(NarrowPath, Ty)>,
    ) {
        let mut evaluated = Vec::new();
        crate::ast::definitely_evaluated::for_each_in_statement(
            self.file,
            statement,
            &mut |expression| evaluated.push(expression),
        );
        for expression in evaluated {
            self.append_as_cast_narrowing(scope, expression, out);
        }
    }

    fn append_as_cast_narrowing(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
    ) {
        let Expr::As {
            operand,
            ty,
            nullable: false,
        } = self.file.expr(expression)
        else {
            return;
        };
        let Some(path) = self.expr_access_path(*operand) else {
            return;
        };
        let Some(stable_ty) = self.stable_path_ty(scope, &path, self.span(expression)) else {
            return;
        };
        if let Some(narrowed) = self.proven_narrowed_ty(scope, &path.root, stable_ty, ty) {
            out.push((path, narrowed));
        }
    }

    /// Scope for the right operand of an eager operator. `None` when the left operand ran no
    /// non-null `as`.
    pub(super) fn evaluated_cast_scope<'a>(
        &mut self,
        scope: &'a CheckerScope<'_>,
        lhs: ExprId,
    ) -> Option<CheckerScope<'a>> {
        let mut casts = Vec::new();
        self.as_cast_narrowings(scope, lhs, &mut casts);
        if casts.is_empty() {
            return None;
        }
        let rhs_scope = scope.child(ScopeKind::Block);
        self.apply_narrowings(&rhs_scope, &casts, &[], false);
        Some(rhs_scope)
    }

    /// Exact function values proved for `expression` besides its current read type.
    ///
    /// A cast to the continuation-passing carrier leaves that carrier as the read projection and
    /// keeps the original suspend value in the intersection. The local's callable-reference
    /// signature is the same kind of fact. A nominal classifier's `operator invoke` is not: this
    /// walk never asks a classifier for callable signatures.
    pub(super) fn proven_function_value_facts(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> Vec<Ty> {
        let mut facts = Vec::new();
        let mut push = |ty: Ty| {
            if ty.non_null().is_fun() && !facts.contains(&ty) {
                facts.push(ty);
            }
        };
        let Some(path) = self.expr_access_path(expression) else {
            return facts;
        };
        for constituent in self.lookup_intersection_narrowing(scope, &path) {
            push(constituent);
        }
        if path.segments.is_empty() {
            if let super::scope::PathRoot::Value(identity) = path.root {
                if let Some((_, local)) = self.visible_flow_value(scope, identity) {
                    if !local.is_var {
                        if let Some(function) = local.callable_reference_type {
                            push(function);
                        }
                    }
                }
            }
        }
        facts
    }
}
