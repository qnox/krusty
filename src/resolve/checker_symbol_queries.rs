//! Stable declaration views shared by a checker's body-resolution queries.

use super::*;

/// The receiver, the name, the lexical classes and whether `@Suppress` exempts invisible members:
/// a receiver inventory keeps only the callables its scope may see, so that scope is the key.
pub(super) type StableReceiverCallableKey = (Ty, String, Vec<TypeName>, bool);

/// The memoized records a checker's stable source views publish. A module-only view answers
/// differently from the module-over-classpath federation, so each keeps a cache of its own.
#[derive(Default)]
pub(super) struct StableSymbolCaches {
    pub(super) federated: SymbolQueryCache,
    pub(super) module: SymbolQueryCache,
}

impl Checker<'_> {
    pub(super) fn resolver(&self) -> crate::symbol_resolver::SymbolResolver<'_> {
        self.with_stable_symbol_records(
            crate::symbol_resolver::SymbolResolver::new_import_scoped_with_module(
                self.libraries,
                &self.module,
                &self.function_import_scope,
            ),
        )
        .with_access_context(
            self.source_package_name(),
            self.file_index,
            self.access_context_class_names(),
        )
        .with_numeric_classes(self.numeric_classes_convert())
        .with_eager_lambda_results(self.file.language.eager_lambda_analysis)
        .with_companion_extensions(self.file.language.companion_extensions)
        .with_visibility_suppression(self.visibility_access_suppressed())
        .with_reference_visibility(self.file.language.reference)
        .with_callable_access(self)
    }

    /// Why a reference to `classifier` is denied here, if it is. A visibility denial is exempted by
    /// `INVISIBLE_REFERENCE` alone (`INVISIBLE_MEMBER` exempts members); a package its module does
    /// not export is reported whatever the visibility suppression, and the caller honours the
    /// denial's own [`suppression_name`](crate::symbol_resolver::ClassifierDenial::suppression_name).
    pub(super) fn inaccessible_classifier_reference(
        &self,
        classifier: TypeName,
    ) -> Option<crate::symbol_resolver::ClassifierDenial> {
        self.resolver()
            .with_visibility_suppression(self.suppresses_diagnostic("INVISIBLE_REFERENCE"))
            .inaccessible_classifier_access(classifier)
    }

    /// Whether the classifier's own visibility hides it from this site.
    pub(super) fn classifier_hidden(&self, classifier: TypeName) -> bool {
        matches!(
            self.inaccessible_classifier_reference(classifier),
            Some(crate::symbol_resolver::ClassifierDenial::Access(_))
        )
    }

    pub(super) fn resolver_in_scope<'s>(
        &'s self,
        scope: &'s [TypeName],
    ) -> crate::symbol_resolver::SymbolResolver<'s> {
        self.with_stable_symbol_records(
            crate::symbol_resolver::SymbolResolver::new_scoped_with_module(
                self.libraries,
                &self.module,
                scope,
            ),
        )
        .with_access_context(
            self.source_package_name(),
            self.file_index,
            self.lexical_source_class_names(),
        )
        .with_visibility_suppression(self.visibility_access_suppressed())
        .with_reference_visibility(self.file.language.reference)
        .with_callable_access(self)
    }

    /// A resolver over this checker's own federation (the module over the platform) shares the
    /// records `fed_source` memoizes once the declaration index is finalized. Pass 2 checks one
    /// bounded source unit against an immutable module and classpath, while mutable Pass-1 checks
    /// continue to read their providers directly.
    fn with_stable_symbol_records<'s>(
        &'s self,
        resolver: crate::symbol_resolver::SymbolResolver<'s>,
    ) -> crate::symbol_resolver::SymbolResolver<'s> {
        if self.resolved_index.is_some() {
            resolver.with_symbol_query_cache(&self.stable_symbol_caches.federated)
        } else {
            resolver
        }
    }

    /// Module-first symbol source used for receiver and extension ranking.
    pub(super) fn fed_source(&self) -> CachedCompositeSource<'_> {
        CachedCompositeSource::new(
            vec![
                &self.module as &dyn SymbolSource,
                self.libraries as &dyn SymbolSource,
            ],
            &self.stable_symbol_caches.federated,
        )
        .with_precise_flexible_lower(
            self.file
                .language
                .precise_simplification_to_flexible_lower_constraint,
        )
        .with_numeric_classes(self.numeric_classes_convert())
    }

    /// The member family of `receiver.name` among the current module's own declarations only: a
    /// classpath receiver answers empty here, so lambda typing never arity-binds a Java member.
    /// Once the declaration index is finalized the family is read through the module-only memo;
    /// before that the module is still being built and is read directly.
    pub(super) fn module_members_in_hierarchy(
        &self,
        receiver: Ty,
        name: &str,
    ) -> crate::libraries::Callables {
        if self.resolved_index.is_some() {
            let source = CachedCompositeSource::new(
                vec![&self.module as &dyn SymbolSource],
                &self.stable_symbol_caches.module,
            );
            crate::symbol_resolver::members_in_hierarchy(&source, receiver, name)
        } else {
            crate::symbol_resolver::members_in_hierarchy(&self.module, receiver, name)
        }
    }

    /// Receiver declarations from the finalized module and dependency providers. Body-local
    /// classifier overlays are deliberately unioned by their owning selectors after this query, so
    /// publishing a later local method cannot invalidate the stable portion cached here.
    pub(super) fn stable_receiver_callables(
        &self,
        receiver: Ty,
        name: &str,
    ) -> crate::libraries::Callables {
        // A receiver over a postponed call's type variables is matched against extension receivers
        // with those variables free. The variable set is checker state, so it bypasses the cache.
        let type_variables = self.postponed_type_variables_in(receiver);
        if !type_variables.is_empty() {
            return self
                .resolver()
                .with_type_variables(&type_variables)
                .receiver_callables(receiver, name);
        }
        if self.resolved_index.is_none() {
            return self.resolver().receiver_callables(receiver, name);
        }
        let key = (
            receiver,
            name.to_owned(),
            self.lexical_source_class_names(),
            self.visibility_access_suppressed(),
        );
        if let Some(callables) = self.stable_receiver_callable_cache.borrow().get(&key) {
            return callables.clone();
        }
        let callables = self.resolver().receiver_callables(receiver, name);
        self.stable_receiver_callable_cache
            .borrow_mut()
            .insert(key, callables.clone());
        callables
    }

    /// Private members declared on the receiver's type before a smart cast. A cast of `this` to a
    /// subclass does not inherit them, but the declaring class still calls them when the subclass
    /// has no member of that name. They are one rank behind the narrowed type, which lets a subclass
    /// member that overrides the same slot hide them; any other overload competes on applicability.
    pub(super) fn private_members_hidden_by_smart_cast(
        &self,
        declared: Ty,
        name: &str,
    ) -> Vec<crate::libraries::FunctionInfo> {
        self.stable_receiver_callables(declared, name)
            .functions()
            .iter()
            .filter(|candidate| {
                candidate.kind == crate::libraries::FnKind::Member
                    && candidate.visibility == Visibility::Private
                    && candidate.receiver_rank == 0
            })
            .cloned()
            .map(|mut candidate| {
                candidate.receiver_rank = candidate.receiver_rank.saturating_add(1);
                candidate
            })
            .collect()
    }

    /// Every variable currently owned by a postponed body-call frame. Nested member selection may
    /// observe these variables in an applied receiver or parameter, but their constraints must be
    /// committed by the owning frame after the nested candidate is selected.
    pub(super) fn active_postponed_type_variables(&self) -> Vec<crate::types::TyParamName> {
        let mut variables = Vec::new();
        for frame in &self.postponed_call_constraints {
            for formal in &frame.formals {
                if !variables.contains(formal) {
                    variables.push(*formal);
                }
            }
        }
        variables
    }

    /// The type variables of active postponed calls that `ty` mentions.
    pub(super) fn postponed_type_variables_in(&self, ty: Ty) -> Vec<crate::types::TyParamName> {
        let mut variables = Vec::new();
        for frame in &self.postponed_call_constraints {
            for formal in &frame.formals {
                if !variables.contains(formal)
                    && ty_mentions_param(ty, std::slice::from_ref(formal))
                {
                    variables.push(*formal);
                }
            }
        }
        variables
    }

    pub(super) fn stable_classifier_callable_signatures(&self, ty: Ty) -> Vec<Ty> {
        if self.resolved_index.is_none() {
            return crate::symbol_resolver::classifier_callable_signatures(&self.fed_source(), ty);
        }
        if let Some(signatures) = self.stable_callable_shape_cache.borrow().get(&ty) {
            return signatures.clone();
        }
        let signatures =
            crate::symbol_resolver::classifier_callable_signatures(&self.fed_source(), ty);
        self.stable_callable_shape_cache
            .borrow_mut()
            .insert(ty, signatures.clone());
        signatures
    }

    /// The unique current-module top-level declaration visible at this call-site rung.
    ///
    /// Pass 2 obtains this shape from finalized provider headers. In particular, it must not reopen
    /// the temporary Pass-1 signature graph merely to contextually type arguments before ordinary
    /// overload selection runs.
    pub(super) fn stable_single_top_level_signature(&self, name: &str) -> Option<Signature> {
        let mut declarations = self
            .resolver()
            .owning_level_top_level_functions(name)
            .overloads
            .into_iter()
            .filter(|function| {
                function.stable_declaration.is_some() && self.source_callable_visible(function)
            });
        let declaration = declarations.next()?;
        declarations
            .next()
            .is_none()
            .then(|| signature_from_resolved_function(&declaration))
    }
}
