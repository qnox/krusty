//! `RETURN_TYPE_MISMATCH_ON_OVERRIDE`: an overriding function's result must be a subtype of the
//! result of every member it overrides, as that member is seen from the overriding class.
//!
//! The overridden member is the hierarchy declaration whose complete input shape the
//! implementation matches. Its result is compared with type arguments substituted along the
//! inheritance path and with a Java result's flexibility read at its lower bound, so a
//! `Supplier<String>.get()` override must return a `String`. kotlinc names the overridden member's
//! owner as the classifier that applies the substitution: the nearest class on the path whose
//! direct supertype carries type arguments, or the declaring classifier when no supertype does.

use crate::ast::{ClassDecl, DeclId, FunDecl};
use crate::libraries::{FunctionInfo, SourceMember};
use crate::types::any_member::AnyMember;
use crate::types::{Ty, TyKind, TypeName, Visibility};

use super::{declaration_rendering, selected_result_publication, Checker, CheckerScope};

/// One overriding method of the class being checked.
pub(super) struct OverrideResult {
    /// The method's index among its class's methods.
    pub(super) method: usize,
    pub(super) class: (DeclId, TypeName),
    pub(super) identity: (SourceMember, Option<crate::fir::DeclarationId>),
}

/// Overrides whose result is inferred from a body not checked yet. They are compared once the
/// class's method bodies have published their results.
#[derive(Default)]
pub(super) struct DeferredOverrideResults(Vec<(OverrideResult, FunctionInfo, Vec<FunctionInfo>)>);

impl Checker<'_> {
    /// The member declarations named `name` across `direct_supertypes`, each substituted at the
    /// supertype it is reached through.
    pub(super) fn override_candidates(
        &self,
        direct_supertypes: &[Ty],
        name: &str,
    ) -> Vec<FunctionInfo> {
        let source = self.fed_source();
        direct_supertypes
            .iter()
            .flat_map(|supertype| {
                crate::symbol_resolver::member_declarations_in_hierarchy(&source, *supertype, name)
                    .into_parts()
                    .0
                    .overloads
            })
            .collect()
    }

    /// Report the first overridden member of `implementation`, in supertype order, whose result
    /// does not accept the implementation's result; kotlinc reports one mismatch per override. An override whose result its body has
    /// yet to infer waits in `deferred`.
    pub(super) fn check_override_results(
        &mut self,
        class: &ClassDecl,
        result: OverrideResult,
        (implementation, candidates): (&FunctionInfo, Vec<FunctionInfo>),
        deferred: &mut DeferredOverrideResults,
    ) {
        let actual = implementation
            .ret
            .apply(implementation.callable.ret)
            .canonical_semantic();
        if matches!(actual.kind(), TyKind::Pending) {
            deferred
                .0
                .push((result, implementation.clone(), candidates));
            return;
        }
        self.report_override_results(class, &result, implementation, &candidates, actual);
    }

    /// Compare the overrides `deferred` with the results their checked bodies published.
    pub(super) fn check_deferred_override_results(
        &mut self,
        class: &ClassDecl,
        deferred: DeferredOverrideResults,
    ) {
        for (result, implementation, candidates) in deferred.0 {
            let (source_member, declaration) = result.identity;
            if let Some(actual) =
                self.checked_source_member_result(Some(source_member), declaration)
            {
                // A body's `null` result publishes as `Nothing?`.
                let actual = if actual == Ty::Null {
                    Ty::nullable(Ty::Nothing)
                } else {
                    actual
                };
                self.report_override_results(class, &result, &implementation, &candidates, actual);
            }
        }
    }

    fn report_override_results(
        &mut self,
        class: &ClassDecl,
        result: &OverrideResult,
        implementation: &FunctionInfo,
        candidates: &[FunctionInfo],
        actual: Ty,
    ) {
        let function = &class.methods[result.method];
        let source = self.fed_source();
        if actual == Ty::Error {
            return;
        }
        let mut mismatch = None;
        for candidate in candidates.iter().filter(|candidate| {
            candidate.visibility != Visibility::Private
                && !candidate.flags.is_final
                && crate::symbol_resolver::function_input_shapes_match(
                    &source,
                    candidate,
                    implementation,
                )
        }) {
            let expected = selected_result_publication::inherited_result(
                &candidate.callable,
                candidate.ret.apply(candidate.callable.ret),
            );
            let expected = if candidate.call_sig.result_enhancement
                == crate::libraries::ResultEnhancement::NotNull
            {
                expected.non_null_keeping_mutability()
            } else {
                expected
            };
            if expected == Ty::Error
                || crate::symbol_resolver::checked_function_result_refines(
                    &source,
                    (implementation, actual),
                    (candidate, expected),
                )
            {
                continue;
            }
            let declaring = candidate
                .callable
                .declaration_owner
                .map_or(candidate.callable.owner, |owner| owner.name());
            let owner = self.substituted_member_owner(result.class, declaring);
            let message = format!(
                "Return type of '{}' is not a subtype of the return type of the overridden \
                 member '{}' defined in '{owner}'.",
                declaration_rendering::declared_function(
                    &source,
                    &with_result(implementation, actual)
                ),
                declaration_rendering::declared_function(
                    &source,
                    &with_result(candidate, expected)
                ),
            );
            mismatch = Some(message);
            break;
        }
        if let Some(message) = mismatch {
            let span = function
                .ret
                .as_ref()
                .map_or(function.name_span, |result| result.span);
            self.diags.error_named(
                span,
                crate::diag::names::RETURN_TYPE_MISMATCH_ON_OVERRIDE,
                message,
            );
        }
    }

    /// The classifier kotlinc names as the owner of `declaring`'s member seen from `class`: the
    /// nearest class on an inheritance path whose direct supertype on that path carries type
    /// arguments, else `declaring` itself. The flag tells which of the two it is.
    pub(super) fn member_owner_classifier(
        &self,
        class: (DeclId, TypeName),
        declaring: TypeName,
    ) -> (TypeName, bool) {
        let (_, internal) = class;
        let mut queue = std::collections::VecDeque::from([(Ty::obj_name(internal), None)]);
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some((current, substituting)) = queue.pop_front() {
            let Some(current_name) = current.kotlin_class_internal() else {
                continue;
            };
            if current_name == declaring {
                return match substituting {
                    Some(owner) => (owner, true),
                    None => (declaring, false),
                };
            }
            if !seen.insert(current_name) {
                continue;
            }
            let supertypes = crate::assignable::with_implicit_any(
                current_name,
                <Self as crate::assignable::TypeOracle>::direct_supertypes(self, current),
            );
            for supertype in supertypes {
                let substitutes = !supertype.non_null().type_args().is_empty();
                let next = substituting.or(substitutes.then_some(current_name));
                queue.push_back((supertype.non_null(), next));
            }
        }
        (declaring, false)
    }

    /// [`Self::member_owner_classifier`] as the qualified name a message prints.
    fn substituted_member_owner(&self, class: (DeclId, TypeName), declaring: TypeName) -> String {
        let (declaration, internal) = class;
        match self.member_owner_classifier(class, declaring) {
            (owner, true) if owner == internal => self.declared_classifier_label(
                declaration,
                internal,
                self.file.is_anonymous_object_class(declaration),
            ),
            (owner, _) => super::access_control::owner_display(owner),
        }
    }

    /// Whether a source member is an `override`: by its modifier, or by the status a compiler
    /// plugin's transformer gave its declaration.
    pub(super) fn declares_override(
        &self,
        (class, owner, method): (DeclId, Option<TypeName>, usize),
        function: &FunDecl,
    ) -> bool {
        function.is_override()
            || self
                .member_declaration(class, owner, method)
                .and_then(|declaration| self.resolved_index?.declaration_header(declaration))
                .is_some_and(|header| {
                    // An `expect` class and its actual share an owner name, so the owner's
                    // member at this index can be the actual's. Only a header that agrees with
                    // this function's own `actual` keyword describes it.
                    header.flags.has(crate::fir::DeclarationFlags::OVERRIDE)
                        && header.flags.has(crate::fir::DeclarationFlags::ACTUAL)
                            == function.is_actual()
                })
    }

    pub(super) fn check_resolved_function_override(
        &mut self,
        scope: &CheckerScope<'_>,
        (declaration, class, owner): (DeclId, &ClassDecl, TypeName),
        function: &FunDecl,
        implementation: Option<&FunctionInfo>,
        mut overrides_super: bool,
        candidates: &[FunctionInfo],
    ) {
        // An override of a final member is reported even when the frozen plan records
        // an edge to an open declaration further up the hierarchy: the final member
        // is the one the override replaces.
        let declarations = candidates
            .iter()
            .filter(|candidate| candidate.visibility != Visibility::Private)
            .collect::<Vec<_>>();
        let final_owner = (!overrides_super)
            .then(|| self.final_overridden_owner(implementation, &declarations))
            .flatten();
        // A body group may be checked again after publishing a local classifier's
        // inherited visibility. Its frozen override plan is then authoritative: do
        // not try to rediscover the same edge from the transient local scope, whose
        // providers were consumed by the first traversal. Bind this parser method to
        // its stable declaration and consume the exact recorded implementation edge.
        if !overrides_super && final_owner.is_none() {
            overrides_super = self
                .resolved_index
                .zip(self.active_declarations)
                .is_some_and(|(index, active)| {
                    super::override_plans::published_function_override_matches(
                        index, active, self.file, owner, function,
                    )
                });
        }
        if !overrides_super {
            let depth = self.push_declaration_policies(
                scope,
                &function.annotations,
                &function.annotation_args,
            );
            self.report_unmatched_function_override(class, function, final_owner, &declarations);
            self.active_lexical_policies.truncate(depth);
        }
        if overrides_super || final_owner.is_some() {
            self.check_override_default_values(scope, function);
        }
        if let Some(implementation) = implementation {
            self.check_function_override_visibility(
                scope,
                (declaration, owner),
                function,
                implementation,
                candidates,
            );
        }
    }

    /// A body-local super member with an inferred result intentionally has no Pass-1 signature. Its
    /// stable header and active Pass-2 declaration still provide the non-extension override shape.
    pub(super) fn has_body_local_super_function_override(
        &self,
        function: &FunDecl,
        direct_supertypes: &[crate::types::Ty],
    ) -> bool {
        let Some(index) = self.resolved_index else {
            return false;
        };
        let Some(active) = self.active_declarations else {
            return false;
        };
        direct_supertypes.iter().any(|supertype| {
            let Some(owner_name) = supertype.non_null().kotlin_class_internal() else {
                return false;
            };
            let Some(owner) = index.classifier_declaration(owner_name) else {
                return false;
            };
            index
                .declarations_named(&function.name)
                .iter()
                .any(|declaration| {
                    let Some(header) = index.declaration_header(*declaration) else {
                        return false;
                    };
                    header.owner == Some(owner)
                        && header.kind == crate::fir::DeclarationKind::Function
                        && header.visibility != Visibility::Private
                        && !header.flags.has(crate::fir::DeclarationFlags::FINAL)
                        && index.signature(*declaration).is_none()
                        && active
                            .function(self.file, *declaration)
                            .is_some_and(|candidate| {
                                candidate.receiver.is_none()
                                    && candidate.params.len() == function.params.len()
                            })
                })
        })
    }

    /// The owner of a final declaration `implementation` would replace: an override of it is
    /// reported even when a plan edge reaches an open declaration further up the hierarchy.
    pub(super) fn final_overridden_owner(
        &self,
        implementation: Option<&FunctionInfo>,
        declarations: &[&FunctionInfo],
    ) -> Option<TypeName> {
        let implementation = implementation?;
        let source = self.fed_source();
        declarations
            .iter()
            .find(|candidate| {
                candidate.flags.is_final
                    && crate::symbol_resolver::function_input_shapes_match(
                        &source,
                        candidate,
                        implementation,
                    )
            })
            .map(|candidate| candidate.callable.owner)
    }

    /// An `override` that matches no overridable member. A declared supertype that did not resolve
    /// explains the miss: kotlinc reports that unresolved reference and does not also say the
    /// member overrides nothing.
    pub(super) fn report_unmatched_function_override(
        &mut self,
        class: &ClassDecl,
        method: &FunDecl,
        final_owner: Option<TypeName>,
        declarations: &[&FunctionInfo],
    ) {
        // kotlinc honours a suppression of this error: the member compiles as an ordinary one,
        // which still overrides on the JVM when the erased signatures agree.
        if final_owner.is_none()
            && (self.declared_supertype_unresolved(class)
                || self.suppresses_diagnostic(crate::diag::names::NOTHING_TO_OVERRIDE.as_str()))
        {
            return;
        }
        let (name, message) = if let Some(owner) = final_owner {
            (
                Some(crate::diag::names::OVERRIDING_FINAL_MEMBER),
                format!(
                    "'{}' in '{}' is final and cannot be overridden.",
                    method.name,
                    owner.segment().replace('$', ".")
                ),
            )
        } else {
            let source = self.fed_source();
            let potential = declaration_rendering::potential_overrides(
                &source,
                self.resolved_index,
                declarations
                    .iter()
                    .copied()
                    .filter(|candidate| !candidate.flags.is_final)
                    .filter(|candidate| {
                        // A data declaration supplies its own Any slots. Other inherited
                        // overloads of those names are still potential override candidates.
                        !(class.is_data
                            && !candidate.is_extension()
                            && !candidate.flags.suspend
                            && candidate.context_count == 0
                            && candidate.semantic_signature().formals.is_empty()
                            && AnyMember::from_input_signature(
                                &candidate.callable.name,
                                None,
                                &candidate.semantic_params(),
                            )
                            .is_some())
                    }),
            );
            (
                Some(crate::diag::names::NOTHING_TO_OVERRIDE),
                format!("'{}' overrides nothing.{potential}", method.name),
            )
        };
        self.diags.report_finding(
            // A plugin-made override has no modifier, and kotlinc reports it on the name.
            method.override_span.unwrap_or(method.name_span),
            crate::diag::Finding { name, message },
        );
    }

    fn declared_supertype_unresolved(&self, class: &ClassDecl) -> bool {
        let failed = |span: crate::diag::Span| {
            self.unresolved_type_segments
                .contains_key(&(span.lo, span.hi))
        };
        class.base_class_span.is_some_and(failed)
            || class
                .supertypes
                .iter()
                .any(|supertype| failed(supertype.span))
    }
}

/// `function` as rendered with the result `ret`: an inferred result once its body is checked, or
/// an overridden Java result at its lower bound.
fn with_result(function: &FunctionInfo, ret: Ty) -> FunctionInfo {
    let mut function = function.clone();
    function.callable.ret = ret;
    if let Some(signature) = function.generic_sig.as_mut() {
        signature.ret = ret;
    }
    function
}
