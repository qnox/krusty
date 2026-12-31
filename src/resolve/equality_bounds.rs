//! The compiler-known equality bound a receiver's `equals` declaration carries.

mod boxed_operands;
mod operand_compatibility;
mod use_site;
pub(crate) use boxed_operands::EqualityPlans;

pub(super) use operand_compatibility::equality_types_compatible;

use super::{Checker, CheckerScope, Ty};
use crate::ast::{AnnotationRef, Expr, ExprId, Param};
use crate::diag::{names, Span};
use crate::fir::{
    CallableId, DeclarationId, ResolvedDelegatedMember, ResolvedFunctionOverrideTarget,
    ResolvedModuleIndex, ResolvedParameterIdentity, ResolvedTy,
};
use crate::symbol_source::SymbolSource;

fn declared_equality_bound(
    index: &ResolvedModuleIndex,
    source: &dyn SymbolSource,
    target: ResolvedFunctionOverrideTarget,
) -> Option<Ty> {
    match target {
        ResolvedFunctionOverrideTarget::Module(callable) => index
            .callable_equality_bound(callable)
            .map(|bound| bound.get()),
        ResolvedFunctionOverrideTarget::External(callable) => source
            .external_callable(callable)
            .and_then(|declaration| declaration.callable.equality_bound),
    }
}

fn inherited_bounds(
    index: &ResolvedModuleIndex,
    source: &dyn SymbolSource,
    callable: CallableId,
) -> Vec<Ty> {
    use ResolvedFunctionOverrideTarget::{External, Module};
    let mut pending = vec![Module(callable)];
    let mut visited = crate::fx_hash::HashSet::default();
    let mut bounds = Vec::new();
    while let Some(target) = pending.pop() {
        if !visited.insert(target) {
            continue;
        }
        let bound = match target {
            Module(selected) => match index.callable_equality_bound(selected) {
                Some(bound) => Some(bound.get()),
                None => {
                    if let Some(owner) = index
                        .callable(selected)
                        .and_then(|function| index.declaration_header(function.declaration))
                        .and_then(|header| header.owner)
                    {
                        pending.extend(index.function_overrides(owner).iter().rev().filter_map(
                            |edge| (edge.implementation == target).then_some(edge.overridden),
                        ));
                    }
                    None
                }
            },
            External(selected) => source
                .external_callable(selected)
                .and_then(|member| member.callable.equality_bound),
        };
        if let Some(bound) = bound {
            if !bounds.contains(&bound) {
                bounds.push(bound);
            }
        }
    }
    bounds
}

fn minimal_equality_bounds(
    source: &dyn SymbolSource,
    bounds: impl IntoIterator<Item = Ty>,
) -> Vec<Ty> {
    let mut projected = Vec::new();
    for bound in bounds {
        let bound = Checker::equality_bound_type_in(source, bound);
        if !projected.contains(&bound) {
            projected.push(bound);
        }
    }
    projected
        .iter()
        .copied()
        .filter(|&bound| {
            !projected.iter().copied().any(|other| {
                bound != other
                    && crate::symbol_resolver::resolution_subtype(source, other, bound)
                    && !crate::symbol_resolver::resolution_subtype(source, bound, other)
            })
        })
        .collect()
}

pub(crate) fn publish_inherited(
    files: &[crate::ast::File],
    index: &mut ResolvedModuleIndex,
    symbols: &super::SymbolTable,
) {
    if !files.iter().any(|file| file.language.strict_equality) {
        return;
    }
    let module = crate::module_symbols::ModuleSymbols::new(symbols);
    let source =
        crate::symbol_source::CompositeSource::new(vec![&module, symbols.libraries.as_ref()]);
    let inherited = (0..index.declaration_count())
        .filter_map(|raw| {
            let declaration = DeclarationId::from_raw(raw as u32);
            index.operator_equals_override(declaration)?;
            let anchor = index.declaration_anchor(declaration)?;
            if !files
                .get(anchor.source.raw() as usize)?
                .language
                .strict_equality
            {
                return None;
            }
            let callable = index.callable_for_declaration(declaration)?.id;
            if index.written_callable_equality_bound(callable).is_some() {
                return None;
            }
            let bounds =
                minimal_equality_bounds(&source, inherited_bounds(index, &source, callable));
            let [bound] = bounds.as_slice() else {
                return None;
            };
            Some((callable, ResolvedTy::new(*bound).ok()?))
        })
        .collect::<Vec<_>>();
    for (callable, bound) in inherited {
        index.publish_inherited_callable_equality_bound(callable, bound);
    }
}

impl Checker<'_> {
    pub(super) fn check_equality_bound_feature(
        &mut self,
        annotation: &AnnotationRef,
        identity: crate::types::TypeName,
    ) {
        if !identity.matches("kotlin/EqualityBound")
            || self.suppresses_diagnostic(names::UNSUPPORTED_FEATURE.as_str())
        {
            return;
        }
        if let Some(report) = &self.file.language.unsupported_strict_equality {
            self.diags.report_error(
                Span::new(annotation.at, annotation.application_end),
                report.clone(),
            );
        }
    }

    /// Compiler-known equality bound selected by the receiver's semantic `equals` declaration.
    /// The closest declaration wins; inherited bounds remain available when an override omits the
    /// annotation because the bound is part of the overridden parameter contract.
    pub(super) fn equality_bound_for_receiver(&self, receiver: Ty) -> Option<Ty> {
        if !self.file.language.strict_equality {
            return None;
        }

        receiver.non_null().obj_internal()?;
        // Current-module and dependency classifiers share the federated semantic provider. Walk
        // that one hierarchy so an inherited bound survives module boundaries without reopening a
        // parser-era class signature.
        let source = self.fed_source();
        let mut pending = vec![receiver.non_null()];
        let mut visited = crate::fx_hash::HashSet::default();
        while let Some(current) = pending.pop() {
            let Some(classifier) = current.obj_internal() else {
                continue;
            };
            if !visited.insert(classifier) {
                continue;
            }
            let callables =
                crate::symbol_resolver::declared_member_callables(&source, current, "equals");
            if let Some(bound) = callables
                .functions()
                .iter()
                .filter(|function| function.semantic_params().len() == 1)
                .find_map(|function| function.callable.equality_bound)
            {
                return Some(bound);
            }
            pending.extend(crate::symbol_resolver::direct_supertypes(&source, current));
        }
        None
    }

    /// An explicit replacement for an inherited equality bound must narrow the contract of every
    /// resolved member it implements. An unannotated override uses the inherited contract.
    pub(super) fn check_equality_bound_override(
        &mut self,
        declaration: DeclarationId,
        function: &crate::ast::FunDecl,
    ) {
        let diagnostic = names::EQUALITY_BOUND_MISMATCH_ON_INHERITANCE;
        if !self.file.language.strict_equality || self.signature_defaults_only {
            return;
        }
        let Some(index) = self.resolved_index else {
            return;
        };
        let Some(callable) = index.callable_for_declaration(declaration) else {
            return;
        };
        let Some(owner) = index
            .declaration_header(declaration)
            .and_then(|header| header.owner)
        else {
            return;
        };
        let Some(bound) = index.written_callable_equality_bound(callable.id) else {
            self.check_inherited_equality_intersection(index, callable.id, function);
            return;
        };
        if diagnostic
            .severity(self.file.language.reference.release())
            .is_none()
            || self.suppresses_diagnostic(diagnostic.as_str())
        {
            return;
        }
        let bound = self.equality_bound_type(bound.get());
        let source = self.fed_source();
        let mismatched = index.function_overrides(owner).iter().find(|edge| {
            if edge.implementation != ResolvedFunctionOverrideTarget::Module(callable.id) {
                return false;
            }
            declared_equality_bound(index, &source, edge.overridden).is_some_and(|overridden| {
                !self.receiver_is_assignable(bound, self.equality_bound_type(overridden))
            })
        });
        if let Some(edge) = mismatched {
            let message = self.equality_bound_mismatch_message(edge, edge.implementation_owner);
            self.diags
                .error_named(function.declaration_span, diagnostic, message);
        }
    }

    /// Check the exact implementation selected for an inherited interface slot. An inherited
    /// implementation without a published bound still accepts `Any?` as its equality contract.
    pub(super) fn check_inherited_equality_implementation(
        &mut self,
        class: &crate::ast::ClassDecl,
        owner: Option<crate::types::TypeName>,
    ) {
        let diagnostic = names::EQUALITY_BOUND_MISMATCH_ON_INHERITANCE;
        if !self.file.language.strict_equality
            || self.signature_defaults_only
            || diagnostic
                .severity(self.file.language.reference.release())
                .is_none()
        {
            return;
        }
        let Some((index, owner)) = self.resolved_index.zip(owner) else {
            return;
        };
        let Some(classifier) = index.classifier_declaration(owner) else {
            return;
        };
        if let Some(message) = self.delegated_equality_mismatch(index, classifier, owner) {
            self.diags.error_named(
                class.span,
                names::EQUALITY_BOUND_MISMATCH_BY_DELEGATION,
                message,
            );
            return;
        }
        if self.suppresses_diagnostic(diagnostic.as_str()) {
            return;
        }
        let source = self.fed_source();
        let mismatched = index.function_overrides(classifier).iter().find(|edge| {
            // The root Any implementation does not satisfy an abstract interface declaration.
            if edge.implementation_owner == owner
                || edge.implementation_owner == crate::types::wk::any()
            {
                return false;
            }
            declared_equality_bound(index, &source, edge.overridden).is_some_and(|contract| {
                let implementation = declared_equality_bound(index, &source, edge.implementation)
                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
                !self.receiver_is_assignable(
                    self.equality_bound_type(implementation),
                    self.equality_bound_type(contract),
                )
            })
        });
        if let Some(edge) = mismatched {
            let bounds = declared_equality_bound(index, &source, edge.implementation)
                .into_iter()
                .chain(
                    index
                        .function_overrides(classifier)
                        .iter()
                        .filter_map(|other| {
                            (other.implementation == edge.implementation)
                                .then(|| declared_equality_bound(index, &source, other.overridden))
                                .flatten()
                        }),
                )
                .collect::<Vec<_>>();
            if self.report_inherited_equality_intersection(class.span, "other", bounds) {
                return;
            }
            let implementation_owner = if class.is_enum() {
                owner
            } else {
                edge.implementation_owner
            };
            let message = self.equality_bound_mismatch_message(edge, implementation_owner);
            self.diags.error_named(class.span, diagnostic, message);
        }
    }

    /// A forwarding declaration gets its contract from the delegated interface,
    /// even when the receiver's implementation narrows that contract further.
    fn delegated_equality_mismatch(
        &self,
        index: &ResolvedModuleIndex,
        classifier: DeclarationId,
        owner: crate::types::TypeName,
    ) -> Option<String> {
        let diagnostic = names::EQUALITY_BOUND_MISMATCH_BY_DELEGATION;
        if diagnostic
            .severity(self.file.language.reference.release())
            .is_none()
            || self.suppresses_diagnostic(diagnostic.as_str())
        {
            return None;
        }
        let source = self.fed_source();
        let header = index.classifier_header(classifier)?;
        header.interface_delegations.iter().find_map(|delegation| {
            let delegated_owners =
                crate::symbol_resolver::applied_hierarchy(&source, delegation.interface.get())
                    .into_iter()
                    .map(|(owner, _, _)| owner)
                    .collect::<crate::fx_hash::HashSet<_>>();
            delegation.members.iter().find_map(|member| {
                let ResolvedDelegatedMember::Function(function) = member else {
                    return None;
                };
                let (forwarded, overridden) = function.overridden.split_first()?;
                // A fake override in the delegated interface can stand for several inherited
                // declarations. The generated body carries the intersection of those bounds.
                let inherited = function
                    .overridden
                    .iter()
                    .filter(|declaration| delegated_owners.contains(&declaration.owner))
                    .filter_map(|declaration| declared_equality_bound(index, &source, declaration.target))
                    .map(|bound| self.equality_bound_type(bound))
                    .collect::<Vec<_>>();
                let bound = if inherited.is_empty() {
                    Ty::nullable(Ty::obj("kotlin/Any"))
                } else {
                    Ty::intersection(&inherited)
                };
                let conflicting = overridden
                    .iter()
                    .filter(|obligation| !delegated_owners.contains(&obligation.owner))
                    .find(|obligation| {
                        declared_equality_bound(index, &source, obligation.target).is_some_and(
                            |required| {
                                !self.receiver_is_assignable(
                                    bound,
                                    self.equality_bound_type(required),
                                )
                            },
                        )
                    })?;
                let forwarder = self.equality_declaration_text(
                    owner,
                    &function.parameter_identities,
                    forwarded.parameters.first()?.get(),
                    forwarded.result.get(),
                );
                let conflicting = self.equality_declaration_text(
                    conflicting.owner,
                    &conflicting.parameter_identities,
                    conflicting.parameters.first()?.get(),
                    conflicting.result.get(),
                );
                Some(format!(
                    "{forwarder} clashes with {conflicting} from delegation: equality bounds are incompatible."
                ))
            })
        })
    }

    fn equality_declaration_text(
        &self,
        owner: crate::types::TypeName,
        parameters: &[ResolvedParameterIdentity],
        ty: Ty,
        result: Ty,
    ) -> String {
        let declaration = self
            .resolved_index
            .and_then(|index| Some((index, index.classifier_declaration(owner)?)));
        let parameter = match parameters.first() {
            Some(ResolvedParameterIdentity::Source(name)) => name.as_ref(),
            _ => "other",
        };
        let parameter_ty = self.diagnostic_type_name(ty, &[ty]);
        let result = self.diagnostic_type_name(result, &[result]);
        let function = format!("'fun equals({parameter}: {parameter_ty}): {result}'");
        if declaration.is_some_and(|(index, id)| index.local_class_name_provenance(id).is_some()) {
            return function;
        }
        let owner = declaration
            .and_then(|(index, id)| index.source_qualified_classifier_name(id))
            .map(String::from)
            .unwrap_or_else(|| owner.render().replace('/', "."));
        format!("{function} defined in '{owner}'")
    }

    fn equality_bound_mismatch_message(
        &self,
        edge: &crate::fir::ResolvedFunctionOverride,
        implementation_owner: crate::types::TypeName,
    ) -> String {
        let implementation = self.equality_declaration_text(
            implementation_owner,
            &edge.implementation_parameter_identities,
            edge.implementation_parameters[0].get(),
            edge.implementation_result.get(),
        );
        let overridden = self.equality_declaration_text(
            edge.overridden_owner,
            &edge.overridden_parameter_identities,
            edge.declared_parameters[0].get(),
            edge.declared_result.get(),
        );
        format!("{implementation} clashes with {overridden}: equality bounds are incompatible.")
    }

    /// An implicit bound is the conjunction of the exact overridden declarations' bounds.
    fn check_inherited_equality_intersection(
        &mut self,
        index: &crate::fir::ResolvedModuleIndex,
        callable: crate::fir::CallableId,
        function: &crate::ast::FunDecl,
    ) {
        let parameter = function
            .params
            .first()
            .map_or("other", |param| param.name.as_str());
        let bounds = inherited_bounds(index, &self.fed_source(), callable);
        self.report_inherited_equality_intersection(function.declaration_span, parameter, bounds);
    }

    fn report_inherited_equality_intersection(
        &mut self,
        span: Span,
        parameter: &str,
        incoming: Vec<Ty>,
    ) -> bool {
        let diagnostic = names::INHERITED_INTERSECTION_EQUALITY_BOUND;
        if diagnostic
            .severity(self.file.language.reference.release())
            .is_none()
        {
            return false;
        }
        let minimal = minimal_equality_bounds(&self.fed_source(), incoming);
        if minimal.len() < 2 {
            return false;
        }
        if !self.suppresses_diagnostic(diagnostic.as_str()) {
            let bound = self.diagnostic_type_name(Ty::intersection(&minimal), &minimal);
            self.diags.error_named(
                span,
                diagnostic,
                format!(
                    "Equality bound of 'fun equals({parameter}: Any?): Boolean' is inferred to intersection type '{bound}'. Specify explicit equality bound."
                ),
            );
        }
        true
    }

    pub(super) fn equality_bound_type(&self, bound: Ty) -> Ty {
        Self::equality_bound_type_in(&self.fed_source(), bound)
    }

    /// The type a value proven to satisfy `bound` has. A bound names its classifier without type
    /// arguments (a class literal or the generated `equals` of a generic data class), and kotlinc
    /// reads such a bound as the classifier with every argument star-projected, so a property of
    /// the type parameter's type reads as that parameter's upper bound.
    fn equality_bound_type_in(source: &dyn SymbolSource, bound: Ty) -> Ty {
        let Some(classifier) = bound.non_null().obj_internal() else {
            return bound;
        };
        if !bound.non_null().type_args().is_empty() {
            return bound;
        }
        let Some(declaration) = source.classifier(classifier) else {
            return bound;
        };
        if declaration.type_param_bounds.is_empty() {
            return bound;
        }
        let stars = declaration
            .type_param_bounds
            .iter()
            .map(|bounds| {
                Ty::star_projection(match bounds.as_slice() {
                    [] => Ty::nullable(Ty::obj("kotlin/Any")),
                    [only] => *only,
                    several => Ty::intersection(several),
                })
            })
            .collect::<Vec<_>>();
        let expanded = Ty::obj_args_name(classifier, &stars);
        if bound.is_nullable() {
            Ty::nullable(expanded)
        } else {
            expanded
        }
    }

    /// Kotlin's strict-equality contract keeps the declared `equals(Any?)` ABI while making an
    /// `@EqualityBound(C::class)` parameter read as `C` inside the body. Return only the semantic
    /// class-literal type; the lexical binding remains declared as `Any?`, so checked FIR emits an
    /// explicit smart-cast conversion instead of changing the function signature.
    pub(super) fn equality_bound_parameter_ty(
        &mut self,
        scope: &CheckerScope<'_>,
        parameter: &Param,
    ) -> Option<Ty> {
        if !self.file.language.strict_equality {
            return None;
        }
        let (_, arguments) = self.explicit_equality_bound(scope, parameter)?;
        let argument = *arguments.first()?;
        let receiver = self.equality_bound_class_literal(argument)?;
        self.resolve_equality_bound_class_literal(scope, argument, receiver)
    }

    fn resolve_equality_bound_class_literal(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        receiver: ExprId,
    ) -> Option<Ty> {
        match self.file.expr(receiver) {
            Expr::Name(name) => self
                .class_literal_unbound_ty(scope, argument, name)
                .map(|(ty, _)| ty),
            _ => self
                .callable_ref_lhs_classifier_type(scope, receiver, argument)
                .ok()
                .flatten()
                .map(|(_, ty, _)| ty)
                .filter(|&ty| ty != Ty::Error),
        }
    }

    fn explicit_equality_bound<'p>(
        &self,
        scope: &CheckerScope<'_>,
        parameter: &'p Param,
    ) -> Option<(&'p AnnotationRef, &'p [ExprId])> {
        parameter
            .annotations
            .iter()
            .zip(&parameter.annotation_args)
            .find(|(annotation, _)| {
                self.annotation_identity_in_scope(scope, annotation)
                    .is_some_and(|identity| identity.matches("kotlin/EqualityBound"))
            })
            .map(|(annotation, args)| (annotation, args.as_slice()))
    }

    fn equality_bound_class_literal(&self, argument: ExprId) -> Option<ExprId> {
        match self.file.expr(argument) {
            Expr::CallableRef { receiver, name } if name == "class" => *receiver,
            _ => None,
        }
    }

    /// Check the annotation where the declared parameter and its checked callable owner meet.
    /// The bound describes values accepted by this object's equality relation, so the object
    /// itself must satisfy the bound.
    pub(super) fn check_explicit_equality_bound(
        &mut self,
        scope: &CheckerScope<'_>,
        parameter: &Param,
        equals_owner: Option<Ty>,
    ) -> Option<Ty> {
        if !self.file.language.strict_equality {
            return None;
        }
        let (annotation, arguments) = self.explicit_equality_bound(scope, parameter)?;
        let check = !self.signature_defaults_only
            && names::EQUALITY_BOUND_NOT_SUPERTYPE_OF_CONTAINING_CLASS
                .severity(self.file.language.reference.release())
                .is_some();
        if check && equals_owner.is_none() {
            if !self.suppresses_diagnostic(names::UNSUPPORTED.as_str()) {
                let end = arguments
                    .iter()
                    .filter_map(|&argument| self.file.expr_span(argument))
                    .map(|span| span.hi)
                    .fold(annotation.name_end, u32::max);
                self.diags.error_named(
                    Span::new(annotation.at, end),
                    names::UNSUPPORTED,
                    "'EqualityBound' annotation is only supported for parameters of 'equals' operator.",
                );
            }
            return None;
        }
        let argument = *arguments.first()?;
        let receiver = self.equality_bound_class_literal(argument)?;
        if self.annotation_uses_type_alias(scope, annotation) {
            // Compiler-required annotation resolution does not interpret class literals through
            // a declaration-level alias, even though ordinary annotation binding finds its type.
            let diagnostic = names::UNRESOLVED_EQUALITY_BOUND_ARGUMENT;
            if check && !self.suppresses_diagnostic(diagnostic.as_str()) {
                self.diags.error_named(
                    self.span(receiver),
                    diagnostic,
                    "Equality bound argument was not resolved during type resolution.",
                );
            }
            return None;
        }
        let bound = self.resolve_equality_bound_class_literal(scope, argument, receiver)?;
        if check
            && bound
                .type_args()
                .iter()
                .any(|arg| !arg.is_star_projection())
        {
            // Generated stars fill omitted alias parameters. Arguments fixed by the alias remain
            // in the expansion. A directly written parameterized literal has its own diagnostic.
            let alias = match self.file.expr(receiver) {
                Expr::Name(name) => self.select_type_classifier_binding(scope, name).2.is_some(),
                _ => self
                    .bound_qualifier_segments
                    .get(&receiver)
                    .is_some_and(|segment| segment.alias && !segment.type_arguments),
            };
            let written_arguments = self
                .file
                .call_type_args
                .get(&receiver.0)
                .is_some_and(|arguments| !arguments.is_empty());
            if alias && !written_arguments {
                let name = names::EQUALITY_BOUND_ARGUMENT_EXPANDS_TO_NON_STAR_PROJECTED;
                if !self.suppresses_diagnostic(name.as_str()) {
                    let display = self.diagnostic_type_name(bound, &[bound]);
                    self.diags.error_named(
                        self.span(receiver),
                        name,
                        format!("Equality bound argument must be a star-projected type, but expands to '{display}'."),
                    );
                }
                return Some(bound);
            }
        }

        if let Some(owner) = equals_owner
            .and_then(|owner| owner.obj_internal())
            .filter(|_| {
                check
                    && self.file.language.strict_equality
                    && !self.suppresses_diagnostic(
                        names::EQUALITY_BOUND_NOT_SUPERTYPE_OF_CONTAINING_CLASS.as_str(),
                    )
            })
        {
            let owner_type = self.equality_bound_type(Ty::obj_name(owner));
            let checked_bound = self.equality_bound_type(bound);
            // The class literal of the exact owner always admits that owner, including an
            // inner class that carries its enclosing classifier's type arguments.
            if checked_bound.obj_internal() != Some(owner)
                && !self.receiver_is_assignable(owner_type, checked_bound)
            {
                let types = [checked_bound, owner_type];
                let bound_name = self.diagnostic_type_name(checked_bound, &types);
                let owner_name = self.diagnostic_type_name(owner_type, &types);
                self.diags.error_named(
                    self.span(receiver),
                    names::EQUALITY_BOUND_NOT_SUPERTYPE_OF_CONTAINING_CLASS,
                    format!("Equality bound '{bound_name}' is not containing class '{owner_name}' or its supertype."),
                );
            }
        }
        Some(bound)
    }
}
