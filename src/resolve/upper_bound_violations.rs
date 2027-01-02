//! kotlinc's `UPPER_BOUND_VIOLATED`: a type argument that is not a subtype of its parameter's
//! declared upper bounds, substituted with the arguments of the same application
//! (`I<T : Comparable<T>>` applied as `I<Any>` requires `Comparable<Any>`). A star projection is
//! not checked; an `in`/`out` projection checks its projected type and is reported from the
//! projection keyword.
//!
//! The checker checks each classifier application it resolves itself. A declared type that Pass 1
//! finalized is not resolved again: its written syntax is walked beside the finalized type and the
//! alias spellings Pass 1 recorded for it, and each classifier application found there is checked
//! by the same operation.
//!
//! Until `ForbidUpperBoundsViolationOnTypeOperatorAndParameterBounds`, kotlinc does not check the
//! outermost application of a type operator's target (`a as B<String>`) or of a callable's
//! type-parameter bound (`fun <T : B<String>> f()`); the arguments nested inside them are checked.

use super::type_parameter_owners::{
    classifier_type_parameter_owner, mentioned_type_parameters, TypeParameterNumbering,
};
use super::{function_type_ref_shape, Checker, CheckerScope, ScopeKind};
use crate::ast::TypeRef;
use crate::diag::Span;
use crate::diagnostic_wording::BoundViolationSite;
use crate::libraries::LibraryType;
use crate::spelling::Spelled;
use crate::symbol_source::SymbolSource as _;
use crate::types::{Ty, TyKind, TypeName};

mod annotation_aliases;
pub(super) mod typealias_exposure;

#[cfg(test)]
mod tests;

/// Check finalized top-level type-alias targets while their source syntax is still live. Stable
/// declaration identity owns the semantic expansion; the parallel syntax supplies only spans.
pub(crate) fn check_finalized_top_level_type_alias_bounds(
    files: &[crate::ast::File],
    index: &crate::fir::ResolvedModuleIndex,
    symbols: &super::SymbolTable,
    diags: &mut crate::diag::DiagSink,
) {
    for (file_index, file) in files.iter().enumerate() {
        let source = crate::fir::SourceFileId::from_raw(file_index as u32);
        let mut declarations = index
            .source_inventory(source)
            .iter()
            .copied()
            .filter(|declaration| {
                index
                    .declaration_header(*declaration)
                    .is_some_and(|header| {
                        header.owner.is_none()
                            && header.kind == crate::fir::DeclarationKind::TypeAlias
                    })
            })
            .collect::<Vec<_>>();
        declarations.sort_unstable_by_key(|declaration| {
            index
                .source_order(*declaration)
                .expect("an inventoried top-level type alias has source order")
        });
        if declarations.is_empty() {
            continue;
        }

        // Earlier declaration validation may reject one alias while retaining its parser syntax
        // for the diagnostic ledger. The declaration anchor's sibling is the stable inventory edge
        // to that syntax; source order only orders the stable side and never substitutes for
        // identity by zipping lists whose rejected members differ.
        let declarations = declarations
            .into_iter()
            .filter_map(|declaration| {
                let header = index.type_alias_header(declaration)?;
                let anchor = index
                    .declaration_anchor(declaration)
                    .expect("an inventoried top-level type alias has an anchor");
                assert_eq!(anchor.source, source);
                assert_eq!(anchor.owner, None);
                assert_eq!(anchor.kind, crate::fir::DeclarationKind::TypeAlias);
                let sibling = usize::try_from(anchor.sibling)
                    .expect("a type-alias sibling fits the active parser arena");
                let syntax = file
                    .type_alias_decls
                    .get(sibling)
                    .expect("a stable type-alias sibling names its exact parser declaration");
                Some((syntax, header))
            })
            .collect::<Vec<_>>();

        diags.set_file(file_index as u32);
        let mut checker = super::make_checker_with_index(
            file,
            file_index as u32,
            Some(files),
            symbols,
            super::CheckerIndexes {
                resolved_index: Some(index),
                active_declarations: None,
                streamed_cache: None,
            },
            diags,
        );
        checker.push_file_policies(index.file_lexical_policies(source));
        for (syntax, header) in declarations {
            let depth = checker.push_declaration_policies(
                &CheckerScope::root(),
                &syntax.annotations,
                &syntax.annotation_args,
            );
            checker.check_type_alias_annotation_applications(&CheckerScope::root(), syntax);
            let directly_names_target = header.expansion_spelling.alias.is_none();
            let actual_alias = !header.expansion.get().mentions_error()
                && index
                    .declaration_header(header.declaration)
                    .is_some_and(|declaration| {
                        declaration.flags.has(crate::fir::DeclarationFlags::ACTUAL)
                    });
            if actual_alias && !directly_names_target {
                checker.diags.error_named(
                    syntax.declaration_span,
                    crate::diag::names::ACTUAL_TYPE_ALIAS_NOT_TO_CLASS,
                    "Right-hand side of 'actual' type alias must be a class, not another type alias.",
                );
            }
            if actual_alias
                && directly_names_target
                && checker
                    .resolver()
                    .classifier(header.target)
                    .is_some_and(|target| {
                        target
                            .type_param_variances()
                            .iter()
                            .any(|variance| *variance != crate::types::TypeVariance::Invariant)
                    })
            {
                checker.diags.error_named(
                    syntax.declaration_span,
                    crate::diag::names::ACTUAL_TYPE_ALIAS_TO_CLASS_WITH_DECLARATION_SITE_VARIANCE,
                    "Aliased class cannot have type parameters with declaration-site variance.",
                );
            }
            if actual_alias && has_use_site_variance_in_actual_alias(header) {
                checker.diags.error_named(
                    syntax.declaration_span,
                    crate::diag::names::ACTUAL_TYPE_ALIAS_WITH_USE_SITE_VARIANCE,
                    "Right-hand side of 'actual' type alias cannot contain use-site variance or star projections.",
                );
            } else if actual_alias && has_complex_actual_alias_substitution(index, header) {
                use crate::diag::names::ACTUAL_TYPE_ALIAS_WITH_COMPLEX_SUBSTITUTION;
                if !checker
                    .suppresses_diagnostic(ACTUAL_TYPE_ALIAS_WITH_COMPLEX_SUBSTITUTION.as_str())
                {
                    checker.diags.error_named(
                        syntax.declaration_span,
                        ACTUAL_TYPE_ALIAS_WITH_COMPLEX_SUBSTITUTION,
                        "Type arguments on the right-hand side of 'actual' type alias must be its type parameters in the same order, e.g. 'actual typealias Foo<A, B> = Bar<A, B>'.",
                    );
                }
            }
            checker.check_type_alias_annotation_target(
                syntax,
                header.expansion.get(),
                directly_names_target,
            );
            checker.check_type_alias_exposure(
                header.declaration_name.as_ref(),
                syntax.visibility,
                syntax.name_span,
                header.expansion.get(),
            );
            checker
                .check_finalized_type_reference_deprecation(&syntax.target, header.expansion.get());
            checker.check_type_alias_declaration_bounds(
                &syntax.target,
                header.expansion.get(),
                &header.expansion_spelling,
            );
            checker.active_lexical_policies.truncate(depth);
        }
    }
}

/// The arguments of the selected RHS application, in written order. A written alias application
/// uses its abbreviated arguments since expansion can reorder them.
fn actual_alias_arguments(header: &crate::fir::ResolvedTypeAliasHeader) -> Option<Vec<Ty>> {
    let spelling = &header.expansion_spelling;
    if spelling.alias.is_some() {
        return Some(spelling.alias_args.iter().map(|(ty, _)| *ty).collect());
    }
    match header.expansion.get().non_null().kind() {
        TyKind::Obj(_, arguments) => Some(arguments.as_slice().to_vec()),
        TyKind::Fun(function) => Some(
            function
                .params
                .iter()
                .copied()
                .chain(std::iter::once(function.ret))
                .collect(),
        ),
        _ => None,
    }
}

/// An argument of the selected RHS application that is a use-site projection or a star.
fn has_use_site_variance_in_actual_alias(header: &crate::fir::ResolvedTypeAliasHeader) -> bool {
    actual_alias_arguments(header).is_some_and(|arguments| {
        arguments.iter().any(|argument| {
            matches!(
                argument.kind(),
                TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_)
            )
        })
    })
}

/// Compare the selected RHS application's arguments against the alias's own semantic parameters.
fn has_complex_actual_alias_substitution(
    index: &crate::fir::ResolvedModuleIndex,
    header: &crate::fir::ResolvedTypeAliasHeader,
) -> bool {
    let Some(formals) = index.type_alias_substitution_formals(header.declaration) else {
        return false;
    };
    let Some(arguments) = actual_alias_arguments(header) else {
        return false;
    };
    if arguments.len() != formals.len() {
        return true;
    }
    // A bare type parameter must sit at its own position. An argument that is no type parameter
    // is a substitution only when it mentions one, as `List<T>` does; a closed type such as `Int`
    // does not take part in the order check.
    let same_order = arguments
        .into_iter()
        .zip(formals.iter())
        .all(|(argument, formal)| match argument.non_null().kind() {
            TyKind::TyParam(name, _) => name.as_str() == formal.as_str(),
            TyKind::DefinitelyNotNull(inner) => inner.ty_param_name() == Some(formal.as_str()),
            _ => !argument.mentions_ty_param(),
        });
    !same_order
}

/// Transient context owned by upper-bound checking while one type reference is resolved.
#[derive(Default)]
pub(super) struct UpperBoundViolationState {
    /// The type reference whose outermost application is exempt from the upper-bound check: a type
    /// operator's target or a callable's type-parameter bound.
    unchecked_reference: Option<Span>,
    /// A typealias declaration's right-hand side is being checked: an argument that is a type
    /// parameter or carries arguments is checked only through its nested applications.
    alias_declaration: bool,
    /// The outer written type supplying fallback source for synthesized nested alias arguments.
    written_source: Option<Span>,
    /// The references being resolved are the erased view of a declaration that is also resolved
    /// with its own type-parameter identities. The semantic view checks the bounds; the erased
    /// one reads a bounded parameter as its bound, which no argument of the written type needs
    /// to satisfy.
    erased_view: bool,
}

impl Checker<'_> {
    /// Resolve a written type and retain the root location while walking its arguments.
    pub(super) fn with_upper_bound_source<R>(
        &mut self,
        anchor: Span,
        resolve: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if self.upper_bound_violations.written_source.is_some() {
            return resolve(self);
        }
        self.upper_bound_violations.written_source = Some(self.file.written_type_span(anchor));
        let result = resolve(self);
        self.upper_bound_violations.written_source = None;
        result
    }

    /// Check the written arguments of `reference`, which the checker resolved to the classifier
    /// application `resolved`. Arguments nested in `reference` are applications of their own.
    pub(super) fn check_type_reference_bounds(&mut self, reference: &TypeRef, resolved: Ty) {
        if self.upper_bound_violations.erased_view
            || self.upper_bound_violations.unchecked_reference == Some(reference.span)
        {
            return;
        }
        self.check_written_application_bounds(&reference.targs, resolved);
    }

    /// Check the written type `arguments` of a classifier application outside a type reference
    /// (the left side of a callable reference), which resolved to `resolved`.
    pub(super) fn check_written_application_bounds(&mut self, arguments: &[TypeRef], resolved: Ty) {
        let TyKind::Obj(classifier, resolved) = resolved.non_null().kind() else {
            return;
        };
        let Some(declaration) = self.fed_source().classifier(classifier) else {
            return;
        };
        self.check_classifier_argument_bounds(
            classifier,
            &declaration,
            arguments,
            resolved.as_slice(),
        );
    }

    /// [`Self::check_type_parameter_bound`] for a callable's type parameter, whose outermost
    /// application kotlinc checks only under
    /// `ForbidUpperBoundsViolationOnTypeOperatorAndParameterBounds`.
    pub(super) fn check_callable_type_parameter_bound(
        &mut self,
        scope: &CheckerScope<'_>,
        bound: &TypeRef,
    ) -> Ty {
        self.with_unchecked_outermost_bounds(bound, |checker| {
            checker.check_type_parameter_bound(scope, bound)
        })
    }

    /// Check every declared bound of one callable after its type-parameter scope is installed.
    pub(super) fn check_callable_type_parameter_bounds(
        &mut self,
        scope: &CheckerScope<'_>,
        bounds: &[(String, TypeRef)],
    ) {
        for (_, bound) in bounds {
            self.check_callable_type_parameter_bound(scope, bound);
        }
    }

    /// Run `resolve` over the erased view of a declaration. When `checked_apart`, its semantic
    /// view is resolved and checked separately, so this one reports no bound violation.
    pub(super) fn with_physical_view<R>(
        &mut self,
        checked_apart: bool,
        resolve: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let previous = self.upper_bound_violations.erased_view;
        self.upper_bound_violations.erased_view = previous || checked_apart;
        let result = resolve(self);
        self.upper_bound_violations.erased_view = previous;
        result
    }

    /// The erased parameter and receiver types of a local function's lifted callable. With type
    /// parameters the semantic view resolves and checks the same references.
    pub(super) fn erased_local_signature(
        &mut self,
        annotations: &CheckerScope<'_>,
        erased: &CheckerScope<'_>,
        function: &crate::ast::FunDecl,
    ) -> (Vec<Ty>, Option<Ty>) {
        self.with_physical_view(!function.type_params.is_empty(), |checker| {
            let params = checker.local_parameter_types(annotations, erased, &function.params);
            let receiver = function
                .receiver
                .as_ref()
                .map(|receiver| checker.type_ref_ty(erased, receiver));
            (params, receiver)
        })
    }

    /// The erased declared result type of a local function.
    pub(super) fn erased_local_return(
        &mut self,
        erased: &CheckerScope<'_>,
        function: &crate::ast::FunDecl,
        written: &TypeRef,
    ) -> Ty {
        self.with_physical_view(!function.type_params.is_empty(), |checker| {
            checker.type_ref_ty(erased, written)
        })
    }

    /// Run `resolve` with the outermost application of `reference` exempt from the bound check.
    pub(super) fn with_unchecked_outermost_bounds<R>(
        &mut self,
        reference: &TypeRef,
        resolve: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if self
            .file
            .language
            .forbid_upper_bounds_violation_on_type_operator_and_parameter_bounds
        {
            return resolve(self);
        }
        let previous = self
            .upper_bound_violations
            .unchecked_reference
            .replace(reference.span);
        let result = resolve(self);
        self.upper_bound_violations.unchecked_reference = previous;
        result
    }

    /// Check a declared type that Pass 1 finalized: `reference` is its written syntax, `resolved`
    /// the finalized type, and `spelled` the alias spellings Pass 1 recorded for it.
    pub(super) fn check_finalized_type_bounds(
        &mut self,
        reference: &TypeRef,
        resolved: Ty,
        spelled: &Spelled,
    ) {
        self.with_upper_bound_source(reference.span, |checker| {
            checker.check_finalized_type_bounds_inner(reference, resolved, spelled);
        });
    }

    fn check_finalized_type_bounds_inner(
        &mut self,
        reference: &TypeRef,
        resolved: Ty,
        spelled: &Spelled,
    ) {
        if reference.is_star_projection() {
            return;
        }
        let resolved = match resolved.kind() {
            TyKind::InProjection(inner) | TyKind::OutProjection(inner) => inner,
            _ => resolved,
        }
        .non_null();
        if let Some(alias) = spelled.alias {
            let arguments = spelled
                .alias_args
                .iter()
                .map(|(resolved, _)| *resolved)
                .collect::<Vec<_>>();
            if let Some(binding) = self.source_alias_binding(alias) {
                self.check_alias_application_bounds(
                    &binding.formals,
                    binding.expansion,
                    &binding.expansion_spelling,
                    &reference.targs,
                    &arguments,
                    reference.span,
                );
            }
            // The written arguments of an alias application are applications of their own.
            for (argument, (resolved, spelled)) in reference.targs.iter().zip(&spelled.alias_args) {
                self.check_finalized_type_bounds_inner(argument, *resolved, spelled);
            }
            return;
        }
        if let Some(shape) = function_type_ref_shape(reference) {
            let TyKind::Fun(signature) = resolved.kind() else {
                return;
            };
            let components = shape.params.iter().zip(signature.params.iter().copied());
            for (index, (component, resolved)) in components.enumerate() {
                self.check_finalized_type_bounds_inner(component, resolved, spelled.arg(index));
            }
            if let Some(ret) = shape.ret {
                let spelled = spelled.function_result(signature.params.len(), signature.suspend);
                self.check_finalized_type_bounds_inner(ret, signature.ret, spelled);
            }
            return;
        }
        let TyKind::Obj(classifier, arguments) = resolved.kind() else {
            return;
        };
        if let Some(declaration) = self.fed_source().classifier(classifier) {
            self.check_classifier_argument_bounds(
                classifier,
                &declaration,
                &reference.targs,
                arguments.as_slice(),
            );
        }
        for (index, (argument, resolved)) in reference.targs.iter().zip(arguments).enumerate() {
            self.check_finalized_type_bounds_inner(argument, *resolved, spelled.arg(index));
        }
    }

    /// Check the application of a typealias with `formals` and expansion `template` to the written
    /// `arguments`, which resolved to `resolved` (projections kept), at `reference`.
    ///
    /// A violating argument supplied by the use site keeps its written span. Arguments created by
    /// expansion fall back to the alias reference. The outermost arguments receive this fallback
    /// as source, while deeper implicit arguments follow the release's deprecation cycle.
    pub(super) fn check_alias_application_bounds(
        &mut self,
        formals: &[String],
        template: Ty,
        spelling: &Spelled,
        arguments: &[TypeRef],
        resolved: &[Ty],
        reference: Span,
    ) {
        if self.upper_bound_violations.unchecked_reference == Some(reference) {
            return;
        }
        let bindings = formals
            .iter()
            .map(crate::types::TyParamName::from)
            .zip(resolved.iter().copied())
            .collect::<crate::symbol_resolver::GSigBinds>();
        let reference = self.file.written_type_span(reference);
        let application = AliasApplication {
            formals,
            bindings: &bindings,
            arguments,
            reference,
            fallback: self
                .upper_bound_violations
                .written_source
                .unwrap_or(reference),
        };
        self.check_alias_template_bounds(&application, template, spelling, true);
    }

    fn check_alias_template_bounds(
        &mut self,
        application: &AliasApplication<'_>,
        template: Ty,
        spelling: &Spelled,
        outermost: bool,
    ) {
        let template = match template.kind() {
            TyKind::InProjection(inner) | TyKind::OutProjection(inner) => inner,
            _ => template,
        }
        .non_null();
        let components = match template.kind() {
            TyKind::Obj(classifier, template_arguments) => {
                if let Some(declaration) = self.fed_source().classifier(classifier) {
                    let formals = bounded_formals(&declaration);
                    if formals.iter().any(|formal| !formal.bounds.is_empty()) {
                        let resolved = template_arguments
                            .iter()
                            .map(|argument| {
                                crate::types::ty_subst_alias_expansion(
                                    *argument,
                                    application.bindings,
                                )
                            })
                            .collect::<Vec<_>>();
                        let locations = template_arguments
                            .iter()
                            .zip(&resolved)
                            .map(|(argument, resolved)| {
                                if self.upper_bound_violations.alias_declaration
                                    && !is_alias_checked(*resolved)
                                {
                                    return None;
                                }
                                let (span, site) = match application.formal_argument(*argument) {
                                    Some(written) => (
                                        type_argument_span(self.file, written)?,
                                        if outermost || spelling.alias.is_some() {
                                            BoundViolationSite::TypealiasExpansion
                                        } else {
                                            BoundViolationSite::Application
                                        },
                                    ),
                                    None => (
                                        if outermost {
                                            application.reference
                                        } else {
                                            application.fallback
                                        },
                                        if outermost
                                            || self
                                                .file
                                                .language
                                                .enforce_implicit_argument_upper_bounds
                                        {
                                            BoundViolationSite::TypealiasExpansion
                                        } else {
                                            BoundViolationSite::ImplicitTypealiasExpansionWarning
                                        },
                                    ),
                                };
                                Some(BoundArgumentLocation { span, site })
                            })
                            .collect::<Vec<_>>();
                        let owner = classifier_type_parameter_owner(
                            &self.fed_source(),
                            classifier,
                            &declaration,
                        );
                        self.check_type_argument_bounds(
                            &formals,
                            &owner,
                            &resolved,
                            &locations,
                            &classifier_argument_bindings(&declaration, &resolved),
                        );
                    }
                }
                template_arguments.to_vec()
            }
            TyKind::Fun(signature) => signature
                .params
                .iter()
                .copied()
                .chain(std::iter::once(signature.ret))
                .collect(),
            _ => Vec::new(),
        };
        for (index, component) in components.into_iter().enumerate() {
            self.check_alias_template_bounds(application, component, spelling.arg(index), false);
        }
    }

    /// Check the right-hand side of a typealias declaration, which Pass 1 finalized as `expansion`
    /// with the alias spellings `spelled`. A type argument that is a type parameter or has type
    /// arguments of its own is not checked there; the applications nested in it are.
    pub(super) fn check_type_alias_declaration_bounds(
        &mut self,
        target: &TypeRef,
        expansion: Ty,
        spelled: &Spelled,
    ) {
        let previous = std::mem::replace(&mut self.upper_bound_violations.alias_declaration, true);
        self.check_finalized_type_bounds(target, expansion, spelled);
        self.check_finalized_package_type_arguments(target, expansion, spelled);
        self.upper_bound_violations.alias_declaration = previous;
    }

    /// Run `resolve`, the resolution of a typealias declaration's right-hand side, under the
    /// declaration's bound-check rule (see [`Self::check_type_alias_declaration_bounds`]).
    pub(super) fn resolving_alias_declaration<R>(
        &mut self,
        resolve: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let previous = std::mem::replace(&mut self.upper_bound_violations.alias_declaration, true);
        let result = resolve(self);
        self.upper_bound_violations.alias_declaration = previous;
        result
    }

    /// Resolve one lexical typealias target under the declaration-site bound rule.
    pub(super) fn resolve_alias_declaration_target(
        &mut self,
        scope: &CheckerScope<'_>,
        target: &TypeRef,
    ) -> Ty {
        self.resolving_alias_declaration(|checker| checker.type_ref_ty(scope, target))
    }

    /// Check the written `arguments` of the application of `classifier`, whose resolved arguments
    /// (projections kept, own arguments first) are `resolved`.
    pub(super) fn check_classifier_argument_bounds(
        &mut self,
        classifier: TypeName,
        declaration: &LibraryType,
        arguments: &[TypeRef],
        resolved: &[Ty],
    ) -> bool {
        self.check_classifier_argument_bounds_with_context(
            classifier,
            declaration,
            arguments,
            resolved,
            &Default::default(),
        )
    }

    /// An inner constructor's own formal bounds may refer to already selected enclosing
    /// arguments. These are declaration bindings, not constraints to infer again.
    pub(super) fn check_classifier_argument_bounds_with_context(
        &mut self,
        classifier: TypeName,
        declaration: &LibraryType,
        arguments: &[TypeRef],
        resolved: &[Ty],
        context: &crate::symbol_resolver::GSigBinds,
    ) -> bool {
        let formals = bounded_formals(declaration);
        if formals.iter().all(|formal| formal.bounds.is_empty()) {
            return false;
        }
        let locations = arguments
            .iter()
            .zip(resolved.iter().copied().chain(std::iter::repeat(Ty::Error)))
            .map(|(argument, resolved)| {
                BoundArgumentLocation::written(self.file, argument).filter(|_| {
                    !self.upper_bound_violations.alias_declaration || is_alias_checked(resolved)
                })
            })
            .collect::<Vec<_>>();
        let owner = classifier_type_parameter_owner(&self.fed_source(), classifier, declaration);
        let mut bindings = context.clone();
        bindings.extend(classifier_argument_bindings(declaration, resolved));
        self.check_type_argument_bounds(&formals, &owner, resolved, &locations, &bindings)
    }

    /// Report a constructor call whose explicit type arguments violate `classifier`'s bounds;
    /// `display` renders the rejected constructor.
    pub(super) fn report_explicit_constructor_type_argument_bounds(
        &mut self,
        call: crate::ast::ExprId,
        classifier: TypeName,
        has_value_arguments: bool,
        explicit: &[Ty],
        display: &str,
    ) -> bool {
        let Some(written) = self
            .file
            .call_type_args
            .get(&call.0)
            .map(|syntax| syntax.arguments.as_slice())
            .filter(|written| written.len() == explicit.len())
        else {
            return false;
        };
        let Some(declaration) = self.fed_source().classifier(classifier) else {
            return false;
        };
        if !self.check_classifier_argument_bounds(classifier, &declaration, written, explicit) {
            return false;
        }
        if has_value_arguments {
            self.report_bound_inapplicable_candidate(call, display);
        }
        true
    }

    fn report_bound_inapplicable_candidate(&mut self, call: crate::ast::ExprId, display: &str) {
        self.diags.report_error(
            self.call_callee_name_span(call),
            crate::diagnostic_wording::inapplicable_candidate(display),
        );
    }

    pub(super) fn report_bound_inner_constructor_type_arguments(
        &mut self,
        call: crate::ast::ExprId,
        explicit: &[Ty],
        bound: &super::library_constructor_failure::BoundConstructorDiagnostic,
        display: &str,
        report_candidate: bool,
    ) -> bool {
        let Some(written) = self.file.call_type_args.get(&call.0) else {
            return false;
        };
        let locations = written
            .arguments
            .iter()
            .map(|argument| BoundArgumentLocation::written(self.file, argument))
            .collect::<Vec<_>>();
        let formals = bound
            .signature
            .formals
            .iter()
            .zip(&bound.signature.formal_bounds)
            .map(|(identity, bounds)| BoundedFormal {
                identity: crate::types::intern(identity),
                bounds,
            })
            .collect::<Vec<_>>();
        let owner = Self::bound_constructor_type_parameter_owner(bound.outer, &bound.signature);
        if !self.check_type_argument_bounds(
            &formals,
            &owner,
            explicit,
            &locations,
            &Default::default(),
        ) {
            return false;
        }
        if report_candidate {
            self.report_bound_inapplicable_candidate(call, display);
        }
        true
    }

    /// Report each argument of `resolved` (parallel to `formals`, projections kept) that violates
    /// its formal's substituted bounds using the parallel source locations. Returns whether a
    /// bound caused an error.
    fn check_type_argument_bounds(
        &mut self,
        formals: &[BoundedFormal<'_>],
        owner: &str,
        resolved: &[Ty],
        locations: &[Option<BoundArgumentLocation>],
        context: &crate::symbol_resolver::GSigBinds,
    ) -> bool {
        let mut violated = false;
        let mut bindings = context.clone();
        bindings.extend(formals.iter().zip(resolved).map(|(formal, argument)| {
            (crate::types::TyParamName::from(formal.identity), *argument)
        }));
        for ((formal, argument), location) in formals.iter().zip(resolved).zip(locations) {
            let Some(BoundArgumentLocation { span, site }) = *location else {
                continue;
            };
            let actual = {
                let other = *argument;
                match other.kind() {
                    TyKind::StarProjection(_) => continue,
                    TyKind::InProjection(inner) | TyKind::OutProjection(inner) => inner,
                    _ => other,
                }
            };
            if !is_determined(actual) {
                continue;
            }
            let bounds = formal
                .bounds
                .iter()
                .map(|bound| crate::types::ty_subst_applied_arguments(*bound, &bindings))
                .filter(|bound| *bound != Ty::nullable(Ty::obj_name(crate::types::wk::any())))
                .collect::<Vec<_>>();
            if bounds.is_empty() || !bounds.iter().copied().all(is_determined) {
                continue;
            }
            let context = crate::assignable::TyCtx::new();
            if bounds
                .iter()
                .all(|bound| crate::assignable::is_subtype(&context, self, actual, *bound))
            {
                continue;
            }
            let message =
                self.upper_bound_violation_message(formal.identity, owner, site, &bounds, actual);
            if site == BoundViolationSite::ImplicitTypealiasExpansionWarning {
                self.diags
                    .warning_named(span, message.name, message.message);
            } else {
                self.diags.report_error(span, message);
                violated = true;
            }
        }
        violated
    }

    /// kotlinc's message, with same-named type parameters numbered across the bound, the actual
    /// argument, and the parameter, in that order. Several bounds are their intersection.
    fn upper_bound_violation_message(
        &self,
        parameter: &'static str,
        owner: &str,
        site: BoundViolationSite,
        bounds: &[Ty],
        actual: Ty,
    ) -> crate::diag::NamedMessage {
        let mut mentioned = Vec::new();
        for bound in bounds {
            mentioned_type_parameters(*bound, &mut mentioned);
        }
        mentioned_type_parameters(actual, &mut mentioned);
        mentioned.push(parameter);
        let numbering = TypeParameterNumbering::new(mentioned);
        let context = bounds
            .iter()
            .copied()
            .chain(std::iter::once(actual))
            .collect::<Vec<_>>();
        let bound = bounds
            .iter()
            .map(|bound| self.numbered_diagnostic_type_name(*bound, &context, &numbering))
            .collect::<Vec<_>>()
            .join(" & ");
        crate::diagnostic_wording::upper_bound_violated(
            site,
            &format!("{} (of {owner})", numbering.name(parameter)),
            &bound,
            &self.numbered_diagnostic_type_name(actual, &context, &numbering),
        )
    }
}

impl<'a> Checker<'a> {
    /// Check stable aliases owned by `declaration`. Pass 1's declaration identities and source
    /// order pair retained syntax with finalized headers; target spellings are never resolved again.
    pub(super) fn check_stable_nested_type_alias_bounds(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &crate::ast::ClassDecl,
        declaration: crate::fir::DeclarationId,
    ) {
        let Some(index) = self.resolved_index else {
            return;
        };
        let mut declarations = index
            .owned_declarations(declaration)
            .iter()
            .copied()
            .filter(|owned| index.type_alias_header(*owned).is_some())
            .collect::<Vec<_>>();
        declarations.sort_unstable_by_key(|owned| index.source_order(*owned).unwrap_or(u32::MAX));
        if declarations.len() != class.type_aliases.len() {
            return;
        }
        let aliases = class
            .type_aliases
            .iter()
            .cloned()
            .zip(declarations)
            .filter_map(|(syntax, declaration)| {
                index
                    .type_alias_header(declaration)
                    .cloned()
                    .map(|header| (syntax, header))
            })
            .collect::<Vec<_>>();
        for (syntax, header) in aliases {
            let depth =
                self.push_declaration_policies(scope, &syntax.annotations, &syntax.annotation_args);
            self.check_type_alias_annotation_target(
                &syntax,
                header.expansion.get(),
                header.expansion_spelling.alias.is_none(),
            );
            self.check_type_alias_exposure(
                header.declaration_name.as_ref(),
                syntax.visibility,
                syntax.name_span,
                header.expansion.get(),
            );
            self.check_finalized_type_reference_deprecation(&syntax.target, header.expansion.get());
            self.check_type_alias_declaration_bounds(
                &syntax.target,
                header.expansion.get(),
                &header.expansion_spelling,
            );
            self.active_lexical_policies.truncate(depth);
        }
    }

    /// Check the supertypes of `class`, which Pass 1 finalized in the header of `declaration`.
    pub(super) fn check_finalized_supertype_bounds(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &crate::ast::ClassDecl,
        declaration: crate::fir::DeclarationId,
    ) -> bool {
        let Some(parents) = self
            .resolved_index
            .and_then(|index| index.classifier_header(declaration))
            .and_then(|header| header.checked_parents.as_ref())
        else {
            return false;
        };
        if class.base_class.is_some() != class.base_class_span.is_some() {
            return false;
        }
        // Pass 1 sees the whole file and promotes a parenless superclass written without a
        // primary constructor out of the supertype list; a bounded Pass-2 declaration unit cannot
        // see a base declared in another unit and keeps it among the supertypes. The semantic
        // header already decided which written entry is the superclass.
        let promoted = if class.base_class.is_none() && parents.explicit_superclass.is_some() {
            crate::ast::parenless_base_supertype(class, |name| {
                self.select_classifier(scope, name)
                    .found()
                    .and_then(|owner| self.resolver().classifier(owner))
                    .is_some_and(|classifier| !classifier.is_interface())
            })
            .and_then(|name| {
                class
                    .supertypes
                    .iter()
                    .position(|reference| reference.name == name)
            })
        } else {
            None
        };
        if parents.supertypes.len() + usize::from(promoted.is_some()) != class.supertypes.len() {
            return false;
        }
        let spellings = self.finalized_declaration_spellings(Some(declaration));
        for (index, reference) in class.supertypes.iter().enumerate() {
            if promoted == Some(index) {
                if let Some(superclass) = parents.explicit_superclass {
                    let policy_depth = self.push_type_use_policies(scope, reference.span.lo);
                    self.record_finalized_declaration_type(
                        reference,
                        superclass.get(),
                        &spellings.superclass,
                    );
                    self.active_lexical_policies.truncate(policy_depth);
                }
                continue;
            }
            let slot = index - usize::from(promoted.is_some_and(|promoted| promoted < index));
            if let Some(resolved) = parents.supertypes[slot] {
                let spelling = match parents.listed_superclass {
                    Some(superclass) if slot == superclass => &spellings.superclass,
                    Some(superclass) if slot > superclass => spellings.supertype(slot - 1),
                    _ => spellings.supertype(slot),
                };
                let policy_depth = self.push_type_use_policies(scope, reference.span.lo);
                self.record_finalized_declaration_type(reference, resolved.get(), spelling);
                self.active_lexical_policies.truncate(policy_depth);
            }
        }
        if let (Some(name), Some(span), Some(superclass)) = (
            class.base_class.as_deref(),
            class.base_class_span,
            parents.explicit_superclass,
        ) {
            let reference = super::base_class_type_ref(name, &class.base_type_args, span);
            let policy_depth = self.push_type_use_policies(scope, span.lo);
            self.record_finalized_declaration_type(
                &reference,
                superclass.get(),
                &spellings.superclass,
            );
            self.active_lexical_policies.truncate(policy_depth);
        }
        true
    }

    /// Check the declared types of a member without a body (an abstract or interface function or
    /// property), which no body check visits: `receiver`, the value `parameters` (each under its
    /// own annotations' policies), and the declared result `ret`, against the header Pass 1
    /// finalized for `declaration`.
    pub(super) fn check_bodyless_member_bounds(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: Option<crate::fir::DeclarationId>,
        receiver: Option<&TypeRef>,
        parameters: &[crate::ast::Param],
        ret: Option<&TypeRef>,
        getter_ret: Option<&TypeRef>,
    ) -> bool {
        let Some((declaration, index)) = declaration.zip(self.resolved_index) else {
            return false;
        };
        let spellings = self.finalized_declaration_spellings_for_binding(Some(declaration));
        let finalized_receiver = index
            .callable_for_declaration(declaration)
            .and_then(|callable| callable.shape.extension_receiver)
            .or_else(|| {
                index
                    .property_for_declaration(declaration)
                    .and_then(|property| index.property(property))
                    .and_then(|property| property.extension_receiver)
            });
        if receiver.is_some() != finalized_receiver.is_some() {
            return false;
        }
        if let (Some(reference), Some(finalized)) = (receiver, finalized_receiver) {
            self.record_or_bind_deferred_declaration_type(
                scope,
                declaration,
                reference,
                finalized.get(),
                spellings
                    .as_ref()
                    .and_then(|spellings| spellings.receiver()),
            );
        }
        let Some(signature) = index.signature(declaration) else {
            return false;
        };
        if signature.parameters.len() != parameters.len() {
            return false;
        }
        for (position, (parameter, finalized)) in parameters
            .iter()
            .zip(signature.parameters.iter())
            .enumerate()
        {
            self.with_parameter_policies(scope, parameter.into(), |checker| {
                checker.record_or_bind_deferred_parameter_type(
                    scope,
                    declaration,
                    &parameter.ty,
                    parameter.is_vararg,
                    finalized.get(),
                    spellings
                        .as_ref()
                        .and_then(|spellings| spellings.param(position)),
                )
            });
        }
        if let Some(reference) = ret {
            self.record_or_bind_deferred_declaration_type(
                scope,
                declaration,
                reference,
                signature.result.get(),
                spellings.as_ref().and_then(|spellings| spellings.ret()),
            );
        }
        if let Some(reference) = getter_ret {
            self.record_or_bind_deferred_declaration_type(
                scope,
                declaration,
                reference,
                signature.result.get(),
                spellings
                    .as_ref()
                    .and_then(|spellings| spellings.getter_ret()),
            );
        }
        true
    }

    /// [`Self::check_bodyless_member_bounds`] for a method of the class rung `scope`, when it has
    /// no body, under its own type parameters as [`Self::check_method`] binds them.
    pub(super) fn check_bodyless_method_bounds(
        &mut self,
        scope: &CheckerScope<'_>,
        function: &crate::ast::FunDecl,
        declaration: Option<crate::fir::DeclarationId>,
    ) {
        if !matches!(function.body, crate::ast::FunBody::None) {
            return;
        }
        let method_scope = scope.child(ScopeKind::Function { receiver: None });
        let finalized_local_header =
            declaration
                .zip(self.resolved_index)
                .is_some_and(|(declaration, index)| {
                    index.declaration_header(declaration).is_some_and(|header| {
                        header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                    }) && !self.has_deferred_local_header(Some(declaration))
                });
        let deferred_local_header = self.has_deferred_local_header(declaration);
        let visible = method_scope.visible_tparams();
        let parameters = if finalized_local_header {
            declaration
                .and_then(|declaration| {
                    self.finalized_type_parameters(&visible, declaration, &function.type_params)
                })
                .unwrap_or_else(|| {
                    if let Some(declaration) = declaration {
                        self.failed_local_declaration_bindings.insert(declaration);
                    }
                    visible.clone()
                })
        } else if deferred_local_header {
            self.bind_deferred_type_parameters(
                &method_scope,
                &function.type_params,
                &function.type_param_bounds,
                function.signature_span.lo,
                true,
            )
        } else {
            visible
                .symbolic_extended_with(
                    &function.type_params,
                    &function.type_param_bounds,
                    &|name| self.select_classifier(&method_scope, name).found(),
                )
                .alpha_renamed_declaration(
                    &function.type_params,
                    self.compilation_id,
                    self.file_index,
                    function.signature_span.lo,
                )
        };
        method_scope.declare_tparams(&function.type_params, &parameters, |name| {
            function.reified_type_params.contains(name)
        });
        let owned = self.publish_function_type_parameter_owner(&method_scope, function);
        // The declaration's own `@Suppress` covers the types written in its signature.
        let policy_depth = self.push_declaration_policies(
            &method_scope,
            &function.annotations,
            &function.annotation_args,
        );
        if finalized_local_header {
            if let Some(declaration) = declaration {
                if !self.record_finalized_type_parameter_bounds(
                    &method_scope,
                    declaration,
                    &function.type_params,
                    &function.type_param_bounds,
                ) {
                    self.failed_local_declaration_bindings.insert(declaration);
                }
            }
        } else if !deferred_local_header {
            self.check_callable_type_parameter_bounds(&method_scope, &function.type_param_bounds);
        }
        if deferred_local_header {
            if let Some(receiver) = function.receiver.as_ref() {
                self.check_declaration_type(&method_scope, receiver);
            }
            for parameter in &function.params {
                self.with_parameter_policies(&method_scope, parameter.into(), |checker| {
                    checker.check_declaration_type(&method_scope, &parameter.ty)
                });
            }
            if let Some(result) = function.ret.as_ref() {
                self.check_declaration_type(&method_scope, result);
            }
            self.active_lexical_policies.truncate(policy_depth);
            self.restore_type_parameter_owners(owned);
            return;
        }
        if !self.check_bodyless_member_bounds(
            &method_scope,
            declaration,
            function.receiver.as_ref(),
            &function.params,
            function.ret.as_ref(),
            None,
        ) {
            if let Some(declaration) = declaration {
                self.failed_local_declaration_bindings.insert(declaration);
            }
        }
        self.active_lexical_policies.truncate(policy_depth);
        self.restore_type_parameter_owners(owned);
    }

    /// [`Self::check_bodyless_member_bounds`] for a property of the class rung `scope`, when it
    /// has neither an initializer, a delegate, a backing field, nor an accessor body.
    pub(super) fn check_bodyless_property_bounds(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &crate::ast::PropDecl,
        declaration: Option<crate::fir::DeclarationId>,
    ) {
        let bodyless = property.init.is_none()
            && property.delegate.is_none()
            && property.explicit_backing_field.is_none()
            && property.getter.is_none()
            && property
                .setter
                .as_ref()
                .is_none_or(|setter| setter.body.is_none());
        if !bodyless {
            return;
        }
        let property_scope = scope.child(ScopeKind::Function { receiver: None });
        let finalized_local_header =
            declaration
                .zip(self.resolved_index)
                .is_some_and(|(declaration, index)| {
                    index.declaration_header(declaration).is_some_and(|header| {
                        header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                    }) && !self.has_deferred_local_header(Some(declaration))
                });
        let deferred_local_header = self.has_deferred_local_header(declaration);
        let visible = property_scope.visible_tparams();
        let parameters = if finalized_local_header {
            declaration
                .and_then(|declaration| {
                    self.finalized_type_parameters(&visible, declaration, &property.type_params)
                })
                .unwrap_or_else(|| {
                    if let Some(declaration) = declaration {
                        self.failed_local_declaration_bindings.insert(declaration);
                    }
                    visible.clone()
                })
        } else if deferred_local_header {
            self.bind_deferred_type_parameters(
                &property_scope,
                &property.type_params,
                &property.type_param_bounds,
                property.span.lo,
                true,
            )
        } else {
            visible
                .symbolic_extended_with(
                    &property.type_params,
                    &property.type_param_bounds,
                    &|name| self.select_classifier(&property_scope, name).found(),
                )
                .alpha_renamed_declaration(
                    &property.type_params,
                    self.compilation_id,
                    self.file_index,
                    property.span.lo,
                )
        };
        property_scope.declare_property_tparams(property, &parameters);
        let owned = self.publish_property_type_parameter_owner(&property_scope, property);
        // The declaration's own `@Suppress` covers the types written in its signature.
        let policy_depth = self.push_property_declaration_policies(
            &property_scope,
            &property.annotations,
            &property.annotation_args,
        );
        if finalized_local_header {
            if let Some(declaration) = declaration {
                if !self.record_finalized_type_parameter_bounds(
                    &property_scope,
                    declaration,
                    &property.type_params,
                    &property.type_param_bounds,
                ) {
                    self.failed_local_declaration_bindings.insert(declaration);
                }
            }
        } else if !deferred_local_header {
            self.check_callable_type_parameter_bounds(&property_scope, &property.type_param_bounds);
        }
        if deferred_local_header {
            if let Some(receiver) = property.receiver.as_ref() {
                self.check_declaration_type(&property_scope, receiver);
            }
            for parameter in &property.context_params {
                self.check_declaration_type(&property_scope, &parameter.ty);
            }
            let property_type = property
                .ty
                .as_ref()
                .map(|declared| self.check_declaration_type(&property_scope, declared));
            let getter_type = property
                .getter_ty
                .as_ref()
                .map(|declared| self.check_declaration_type(&property_scope, declared));
            if let (Some(property_type), Some(getter_type)) = (property_type, getter_type) {
                if property_type != Ty::Error
                    && getter_type != Ty::Error
                    && property_type != getter_type
                {
                    self.diags.error(
                        property
                            .getter_ty
                            .as_ref()
                            .expect("getter annotation exists")
                            .span,
                        format!(
                            "getter return type '{}' must be equal to the property type '{}'",
                            getter_type.source_name(),
                            property_type.source_name(),
                        ),
                    );
                }
            }
            self.active_lexical_policies.truncate(policy_depth);
            self.restore_type_parameter_owners(owned);
            return;
        }
        if !self.check_bodyless_member_bounds(
            &property_scope,
            declaration,
            property.receiver.as_ref(),
            &property.context_params,
            property.ty.as_ref(),
            property.getter_ty.as_ref(),
        ) {
            if let Some(declaration) = declaration {
                self.failed_local_declaration_bindings.insert(declaration);
            }
        }
        self.active_lexical_policies.truncate(policy_depth);
        self.restore_type_parameter_owners(owned);
    }

    /// The alias spellings Pass 1 recorded for the declared types of `declaration`; none for a
    /// declaration without a finalized header or whose types spell no alias.
    pub(super) fn finalized_declaration_spellings(
        &self,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> &'a crate::spelling::DeclaredSpellings {
        declaration
            .zip(self.resolved_index)
            .and_then(|(declaration, index)| index.declaration_spellings(declaration))
            .unwrap_or(crate::spelling::DeclaredSpellings::NONE)
    }
}

/// The source and diagnostic factory for one checked type argument.
#[derive(Clone, Copy)]
struct BoundArgumentLocation {
    span: Span,
    site: BoundViolationSite,
}

impl BoundArgumentLocation {
    fn written(file: &crate::ast::File, argument: &TypeRef) -> Option<Self> {
        type_argument_span(file, argument).map(|span| Self {
            span,
            site: BoundViolationSite::Application,
        })
    }
}

/// One formal of the declaration a type argument list applies to.
struct BoundedFormal<'a> {
    /// The formal's semantic identity.
    identity: &'static str,
    /// Its declared upper bounds, over the declaration's own formals.
    bounds: &'a [Ty],
}

/// Where kotlinc reports a violating argument: the written type, including its projection if any.
fn type_argument_span(file: &crate::ast::File, argument: &TypeRef) -> Option<Span> {
    if argument.is_star_projection() {
        return None;
    }
    let full = file.written_type_span(argument.span);
    let start = file
        .type_projection_spans
        .get(&argument.span)
        .map_or(full.lo, |projection| projection.lo);
    Some(Span::new(start, full.hi))
}

/// A type the check can decide: resolved and no longer pending inference.
fn is_determined(ty: Ty) -> bool {
    !ty.contains_error() && !ty.mentions_pending()
}

/// Complete application bindings, including enclosing parameters used by own bounds.
fn classifier_argument_bindings(
    declaration: &LibraryType,
    resolved: &[Ty],
) -> crate::symbol_resolver::GSigBinds {
    declaration
        .type_params()
        .iter()
        .map(crate::types::TyParamName::from)
        .zip(resolved.iter().copied())
        .collect()
}

/// The own formals of a classifier declaration with their declared bounds.
fn bounded_formals(declaration: &LibraryType) -> Vec<BoundedFormal<'_>> {
    let own = declaration.own_type_parameter_count;
    assert!(
        own <= declaration.type_params().len() && own <= declaration.type_param_bounds().len(),
        "classifier-owned formals and bounds must contain the declared own prefix"
    );
    declaration.type_params()[..own]
        .iter()
        .zip(&declaration.type_param_bounds()[..own])
        .map(|(identity, bounds)| BoundedFormal {
            identity: crate::types::intern(identity),
            bounds,
        })
        .collect()
}

/// Whether a typealias declaration's right-hand side checks an argument that resolved to
/// `argument`: not a type parameter and without type arguments of its own.
fn is_alias_checked(argument: Ty) -> bool {
    let argument = match argument.kind() {
        TyKind::InProjection(inner) | TyKind::OutProjection(inner) => inner,
        _ => argument,
    }
    .non_null();
    !argument.is_ty_param() && argument.type_args().is_empty()
}

/// One application of a typealias, as its expansion's bound check reads it.
struct AliasApplication<'a> {
    formals: &'a [String],
    bindings: &'a crate::symbol_resolver::GSigBinds,
    arguments: &'a [TypeRef],
    reference: Span,
    fallback: Span,
}

impl AliasApplication<'_> {
    /// The written use-site argument when the template argument `template` is exactly a formal.
    fn formal_argument(&self, template: Ty) -> Option<&TypeRef> {
        let template = match template.kind() {
            TyKind::InProjection(inner) | TyKind::OutProjection(inner) => inner,
            _ => template,
        };
        let (TyKind::TyParam(parameter, _) | TyKind::Var(parameter, _)) =
            template.non_null().kind()
        else {
            return None;
        };
        let index = self.formals.iter().position(|formal| formal == parameter)?;
        self.arguments.get(index)
    }
}
