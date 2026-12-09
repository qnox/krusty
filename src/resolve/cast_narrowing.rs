//! Casts that have already run, for a later operand of the same expression.
//!
//! An eager operator evaluates its left operand completely before the right, so a non-null `as`
//! there has run. `&&` and `||` do not: their right operands can be skipped. A cast to a type
//! parameter also records the erasure the runtime checks.

use crate::ast::{Expr, ExprId, StmtId, TypeRef};
use crate::ir::CastParameterNames;
use crate::spelling::Spelled;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TyParamName};

use super::alias_projection::SelectedAliasApplication;

use super::scope::{NarrowPath, ScopeKind};
use super::{Checker, CheckerScope, ExprLowering};

/// One written `x as T` / `x as? T`: the cast, its operand and the type as it was written.
#[derive(Clone, Copy)]
pub(super) struct RuntimeCastSite<'a> {
    pub(super) expr: ExprId,
    pub(super) operand: ExprId,
    pub(super) operand_ty: Ty,
    pub(super) nullable: bool,
    pub(super) written: &'a TypeRef,
}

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
        site: &RuntimeCastSite<'_>,
        target: Ty,
        trusts_smart_cast: bool,
    ) {
        let RuntimeCastSite {
            expr: e,
            operand_ty: operand,
            nullable: safe_cast,
            written,
            ..
        } = *site;
        let parameter_names = (!safe_cast)
            .then(|| self.written_cast_parameter_names(written, target))
            .filter(|names| !names.is_empty())
            .map(Box::new);
        let erased = self.runtime_cast_erasure(scope, target, safe_cast);
        let same_erased_upper_bound =
            crate::erased_upper_bound::same_erased_upper_bound(&self.fed_source(), operand, target);
        self.expr_lowers.insert(
            e,
            ExprLowering::RuntimeCast {
                erased,
                trusts_smart_cast,
                same_erased_upper_bound,
                parameter_names,
            },
        );
    }

    /// The parameter names `written` spells for the function types inside the checked `target`,
    /// node for node. A written node whose argument count differs from its checked type's records
    /// nothing below it.
    fn written_cast_parameter_names(&self, written: &TypeRef, target: Ty) -> CastParameterNames {
        let mut node = CastParameterNames {
            name: self
                .file
                .function_type_parameter_names
                .get(&written.span.lo)
                .map(|name| name.as_str().into()),
            args: Vec::new(),
        };
        let checked = stripped_cast_target(target);
        // A use of a typealias takes the names its right-hand side spelled, and the use's own
        // arguments take the places of the alias's formals.
        if let Some(alias) = self
            .selected_type_alias_applications
            .get(&(written.span.lo, written.span.hi))
        {
            let mut expanded = self.alias_cast_parameter_names(
                alias,
                alias.expansion,
                &alias.expansion_spelling,
                written,
                checked,
            );
            expanded.name = node.name;
            return expanded;
        }
        let (written_arguments, checked_arguments): (Vec<&TypeRef>, Vec<Ty>) = match checked.kind()
        {
            TyKind::Fun(signature) => (
                written
                    .fun_params
                    .iter()
                    .chain(written.arg.as_deref())
                    .collect(),
                function_type_arguments(signature),
            ),
            TyKind::Obj(_, types) => (written.targs.iter().collect(), types.to_vec()),
            _ => return node,
        };
        if written_arguments.len() != checked_arguments.len() {
            return node;
        }
        node.args = written_arguments
            .into_iter()
            .zip(checked_arguments)
            .map(|(written_argument, checked_argument)| {
                let mut child =
                    self.written_cast_parameter_names(written_argument, checked_argument);
                // An extension function type's receiver starts where the whole type does, so the
                // name recorded at that offset is the type's own.
                if written_argument.span.lo == written.span.lo {
                    child.name = None;
                }
                child
            })
            .collect();
        node
    }

    /// The names of `checked`, a use of `alias` written as `written`, by walking the alias's
    /// expansion beside its recorded spelling. Where the expansion has a formal, the use's
    /// corresponding argument supplies the subtree.
    fn alias_cast_parameter_names(
        &self,
        alias: &SelectedAliasApplication,
        expansion: Ty,
        spelling: &Spelled,
        written: &TypeRef,
        checked: Ty,
    ) -> CastParameterNames {
        let name = spelling.parameter_name.clone();
        if let TyKind::TyParam(formal, _) = stripped_cast_target(expansion).kind() {
            let position = alias
                .formals
                .iter()
                .position(|candidate| TyParamName::from(candidate) == formal);
            let mut names = position
                .and_then(|position| written.targs.get(position))
                .map(|argument| self.written_cast_parameter_names(argument, checked))
                .unwrap_or_default();
            names.name = name;
            return names;
        }
        let mut node = CastParameterNames {
            name,
            args: Vec::new(),
        };
        let (expanded_arguments, checked_arguments): (Vec<Ty>, Vec<Ty>) = match (
            stripped_cast_target(expansion).kind(),
            stripped_cast_target(checked).kind(),
        ) {
            (TyKind::Fun(expanded), TyKind::Fun(checked)) => (
                function_type_arguments(expanded),
                function_type_arguments(checked),
            ),
            (TyKind::Obj(_, expanded), TyKind::Obj(_, checked)) => {
                (expanded.to_vec(), checked.to_vec())
            }
            _ => return node,
        };
        if expanded_arguments.len() != checked_arguments.len() {
            return node;
        }
        let none = Spelled::default();
        node.args = expanded_arguments
            .into_iter()
            .zip(checked_arguments)
            .enumerate()
            .map(|(position, (expanded, checked))| {
                self.alias_cast_parameter_names(
                    alias,
                    expanded,
                    spelling.args.get(position).unwrap_or(&none),
                    written,
                    checked,
                )
            })
            .collect();
        node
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
        // The operand's type arguments are read, not written: a capture among them is the
        // projection it was made from (`Gen<Cap(*)>` is `Gen<*>`).
        let operand = operand.approximate_captures();
        let classifier = target.non_null();
        if !classifier.type_args().is_empty()
            || classifier.is_ty_param()
            || operand.contains_error()
        {
            return target;
        }
        let applied = crate::symbol_resolver::apply_subtype_arguments_from_supertype(
            &self.fed_source(),
            target.non_null(),
            operand.non_null(),
        );
        if target.is_nullable() {
            Ty::nullable(applied)
        } else {
            applied
        }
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
        if let Some(narrowed) = self.proven_narrowed_ty(scope, Some(stable_ty), ty) {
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

/// `ty` without the wrappers that never change which type's arguments a cast names.
fn stripped_cast_target(ty: Ty) -> Ty {
    let mut stripped = ty;
    while let TyKind::Nullable(inner)
    | TyKind::PlatformNullable(inner)
    | TyKind::MutabilityFlexible(inner)
    | TyKind::DefinitelyNotNull(inner) = stripped.kind()
    {
        stripped = inner;
    }
    stripped
}

/// A function type's value parameters, then its result: the occurrences a written function type
/// names, in order.
fn function_type_arguments(signature: &crate::types::FnSig) -> Vec<Ty> {
    signature
        .params
        .iter()
        .copied()
        .chain([signature.ret])
        .collect()
}
