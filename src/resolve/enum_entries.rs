use super::{
    Checker, CheckerScope, ClassSig, CtorDelegationCall, ExprLowering, ResolvedConstructor,
    ResolvedCtorDelegation, ResolvedCtorDelegationTarget, ResolvedEnumEntry,
    SourceConstructorSelection,
};
use crate::ast::{AstEnumEntry, ClassDecl, DeclId, ExprId};
use crate::symbol_resolver::ScopedValue;
use crate::types::{Ty, TypeName};

impl Checker<'_> {
    fn enum_entry_constructor_is_selected(
        &self,
        entry: &AstEnumEntry,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only && !default_owned_class {
            self.selected_signature_default_enum_entry_args(entry)
        } else {
            self.selected_body_declarations
                .as_ref()
                .is_none_or(|selected| selected.contains(&entry.span))
        }
    }

    /// Check enum entry constructor arguments (e.g. `RED(0xff0000)`) in a static
    /// classifier-receiver scope (`this` is the nearest companion published by the enum hierarchy).
    pub(super) fn check_enum_entry_constructors(
        &mut self,
        scope: &CheckerScope<'_>,
        cl: &ClassDecl,
        d: DeclId,
        current_owner: Option<TypeName>,
        default_owned_class: bool,
    ) {
        if !cl.is_enum() {
            return;
        }
        let has_selected_entry = cl
            .enum_entries
            .iter()
            .any(|entry| self.enum_entry_constructor_is_selected(entry, default_owned_class));
        if !has_selected_entry {
            return;
        }
        let static_this = current_owner.and_then(|owner| {
            crate::symbol_resolver::classifier_companion_instance(
                &self.fed_source(),
                Ty::obj_name(owner),
            )
        });
        let entry_scope = scope.singleton_receiver_child(
            static_this
                .as_ref()
                .map(|instance| Ty::obj_name(instance.companion)),
        );
        let scope = &entry_scope;
        let previous_static_this = std::mem::replace(&mut self.static_companion_this, static_this);
        let streamed_enum_owner = self
            .active_declarations
            .zip(self.resolved_index)
            .and_then(|(active, index)| active.canonical_classifier_declaration(d, index));
        let enum_signature = streamed_enum_owner.is_none().then(|| {
            current_owner
                .and_then(|owner| {
                    self.module
                        .legacy_symbols()
                        .and_then(|symbols| symbols.class_by_type_name(owner))
                })
                .expect("checked enum has a collected signature")
                .clone()
        });
        let constructor_candidates = if let Some(owner) = streamed_enum_owner {
            self.streamed_source_constructor_candidates(scope, owner, Some(cl))
        } else {
            self.source_constructor_candidates(
                scope,
                Some(cl),
                enum_signature
                    .as_ref()
                    .expect("legacy enum signature must be available"),
            )
        };
        for entry in &cl.enum_entries {
            if !self.enum_entry_constructor_is_selected(entry, default_owned_class) {
                continue;
            }
            self.with_scoped_capture_identities(|checker| {
                // Establish non-contextual argument types before selection, exactly as an ordinary
                // source-constructor call does. Lambdas and callable references remain postponed until
                // the selected parameter supplies their expected shape.
                for &argument in &entry.args {
                    if !checker.file.is_callable_syntax(argument) {
                        checker.expr(scope, argument);
                    }
                }
                let arguments =
                    CtorDelegationCall::new(entry.args.clone(), entry.arg_names.clone(), false);
                let selected = match checker.select_source_constructor(
                    scope,
                    &arguments,
                    &constructor_candidates,
                    false,
                ) {
                    SourceConstructorSelection::Selected { resolved, .. } => {
                        checker.record_whole_array_delegation_arguments(&arguments, &resolved);
                        *resolved
                    }
                    SourceConstructorSelection::NoMatch { rejected, .. } => {
                        if !checker.report_single_constructor_argument_mismatches(
                            scope,
                            &arguments,
                            &constructor_candidates,
                            &rejected,
                        ) {
                            checker.diags.error(
                                entry.span,
                                format!(
                                    "none of the constructors of '{}' can be called with the arguments supplied",
                                    cl.name
                                ),
                            );
                        }
                        for &argument in &entry.args {
                            checker.finish_executable_root(argument);
                        }
                        return;
                    }
                    SourceConstructorSelection::Ambiguous { .. } => {
                        checker.diags.error(
                            entry.span,
                            format!(
                                "overload resolution ambiguity for enum entry '{}' constructor",
                                entry.name
                            ),
                        );
                        for &argument in &entry.args {
                            checker.finish_executable_root(argument);
                        }
                        return;
                    }
                };
                for (source_index, (&argument, &expected)) in
                    entry.args.iter().zip(&selected.argument_types).enumerate()
                {
                    let has_receiver = selected
                        .argument_lambda_receivers
                        .get(source_index)
                        .copied()
                        .unwrap_or(false);
                    let actual = checker.check_argument_expected(
                        scope,
                        argument,
                        expected,
                        has_receiver,
                        None,
                    );
                    if !checker.commit_implicit_integer_coercion(
                        argument,
                        expected,
                        selected
                            .argument_implicit_integer_coercion
                            .get(source_index)
                            .copied()
                            .unwrap_or(false),
                    ) {
                        checker.expect_assignable(
                            expected,
                            actual,
                            checker.span(argument),
                            "enum entry argument",
                        );
                    }
                }
                checker.record_enum_entry_constructor(
                    scope,
                    entry,
                    streamed_enum_owner,
                    enum_signature.as_ref(),
                    selected,
                );
            });
        }
        self.static_companion_this = previous_static_this;
    }

    /// Finish the checked arguments of an enum `entry` and record the constructor it selects with
    /// its declaration-owned classifier identity.
    /// A deferred header does not erase the identity already bound for that same declaration.
    pub(super) fn record_enum_entry_constructor(
        &mut self,
        scope: &CheckerScope<'_>,
        entry: &crate::ast::AstEnumEntry,
        streamed_enum_owner: Option<crate::fir::DeclarationId>,
        enum_signature: Option<&ClassSig>,
        selected: ResolvedCtorDelegation,
    ) {
        for &argument in &entry.args {
            self.finish_executable_root(argument);
        }
        let (primary, stable_declaration) = match &selected.target {
            ResolvedCtorDelegationTarget::ThisPrimary { .. } => (
                true,
                streamed_enum_owner
                    .and_then(|owner| {
                        self.resolved_index?.owned_declaration(
                            owner,
                            crate::fir::DeclarationKind::Constructor,
                            0,
                        )
                    })
                    .or_else(|| {
                        enum_signature
                            .and_then(|signature| signature.primary_constructor_declaration)
                    }),
            ),
            ResolvedCtorDelegationTarget::ThisSecondary { index, .. } => {
                let sibling =
                    u32::try_from(*index + 1).expect("too many enum secondary constructors");
                (
                    false,
                    streamed_enum_owner
                        .and_then(|owner| {
                            self.resolved_index?.owned_declaration(
                                owner,
                                crate::fir::DeclarationKind::Constructor,
                                sibling,
                            )
                        })
                        .or_else(|| {
                            enum_signature.and_then(|signature| {
                                signature
                                    .secondary_constructor_declarations
                                    .get(*index)
                                    .copied()
                                    .flatten()
                            })
                        }),
                )
            }
            ResolvedCtorDelegationTarget::Super { .. } => {
                unreachable!("an enum entry selects a constructor of its enum class")
            }
        };
        // The entry's own annotations (`@OptIn(M::class) ENTRY`) accept what its call needs.
        let entry_policy_depth =
            self.push_declaration_policies(scope, &entry.annotations, &entry.annotation_args);
        self.check_enum_entry_opt_in(entry.span, entry.explicit_call, stable_declaration);
        self.active_lexical_policies.truncate(entry_policy_depth);
        let entry_span = entry.span;
        self.resolved_enum_entry_constructors.insert(
            (entry_span.lo, entry_span.hi),
            ResolvedConstructor::Source {
                // A deferred local enum publishes its classifier identity before its
                // header. The header remains authoritative when it exists; the identity
                // is the owner Pass 2 already bound for that same declaration.
                owner: streamed_enum_owner
                    .and_then(|owner| {
                        let index = self.resolved_index?;
                        index
                            .classifier_header(owner)
                            .map(|header| header.classifier)
                            .or_else(|| index.classifier_identity(owner))
                    })
                    .or_else(|| enum_signature.map(ClassSig::internal_name))
                    .expect("checked enum must have a semantic owner"),
                stable_declaration,
                access: enum_signature.map_or(
                    super::constructor_commitment::SourceConstructorAccess::Missing,
                    |signature| {
                        self.source_constructor_access(
                            signature,
                            &selected.target,
                            stable_declaration,
                        )
                    },
                ),
                outer: None,
                primary,
                context_args: selected.context_args,
                declaration_params: selected.target.params().to_vec(),
                params: selected.target.params().to_vec(),
                argument_slots: selected.argument_slots,
                argument_bindings: Vec::new(),
                argument_types: selected.argument_types,
                omitted: selected.omitted,
                vararg: selected.vararg,
                default_masks: selected.default_masks,
            },
        );
    }

    pub(super) fn classifier_enum_entry_ordinal(
        &self,
        owner: TypeName,
        name: &str,
    ) -> Option<usize> {
        self.resolver()
            .classifier(owner)?
            .enum_entries
            .iter()
            .position(|entry| entry == name)
    }

    pub(super) fn classifier_has_enum_entry(&self, owner: TypeName, name: &str) -> bool {
        self.classifier_enum_entry_ordinal(owner, name).is_some()
    }

    /// The enum whose companion is the already-bound receiver value. `Enum.entries` is a
    /// classifier property of the enum, not a member of the companion value. Inspecting the
    /// resolved receiver type preserves a local/property root that shadows the enum spelling.
    pub(super) fn enum_entries_value_classifier(
        &mut self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
    ) -> Option<TypeName> {
        let companion = self.expr(scope, receiver).non_null().obj_internal()?;
        let owner = companion.nested_owner()?;
        let declaration = self.resolver().classifier(owner)?;
        if !declaration.is_enum() {
            return None;
        }
        let declared_companion = declaration.companion_object.as_ref()?.1;
        (declared_companion == companion).then_some(owner)
    }

    pub(super) fn record_enum_entry(&mut self, expression: ExprId, owner: TypeName, name: &str) {
        let ordinal = self.classifier_enum_entry_ordinal(owner, name);
        if let Some(ordinal) = ordinal.and_then(|ordinal| u32::try_from(ordinal).ok()) {
            let declaration = self.resolved_index.and_then(|index| {
                let classifier = index.classifier_declaration(owner)?;
                index.owned_declaration(classifier, crate::fir::DeclarationKind::EnumEntry, ordinal)
            });
            self.resolved_enum_entries.insert(
                expression,
                ResolvedEnumEntry {
                    classifier: owner,
                    ordinal,
                    name: name.to_owned(),
                    declaration,
                    own_receiver: None,
                },
            );
        }
    }

    /// Inside an entry's own class, naming the entry reads that class's instance, so a class or
    /// lambda nested there captures it.
    pub(super) fn mark_own_entry_receiver_used(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) {
        let Some(entry) = self.resolved_enum_entries.get(&expression) else {
            return;
        };
        let Some(entry_class) =
            crate::types::existing_type_name_nested_child(entry.classifier, &entry.name)
        else {
            return;
        };
        let receiver = self
            .implicit_receivers(scope)
            .into_iter()
            .find(|receiver| receiver.ty.obj_internal() == Some(entry_class));
        if let Some(receiver) = receiver {
            self.mark_extension_receiver_used(expression, receiver);
            let selection = self.implicit_receiver_selection(receiver);
            if let Some(entry) = self.resolved_enum_entries.get_mut(&expression) {
                entry.own_receiver = Some(selection);
            }
        }
    }

    /// Read `name` as the enum entry an import rung offers. The nearest rung offering a value for
    /// the name decides: one enum entry binds, and an entry tied with any other value of that rung
    /// (another enum's entry, a static field, a top-level property) is kotlinc's ambiguity. A rung
    /// offering only properties is left to property selection, which owns their context arguments.
    pub(super) fn read_imported_enum_entry(
        &mut self,
        expression: ExprId,
        name: &str,
    ) -> Option<Ty> {
        if let Some(ty) = self.imported_classifier_property(expression, name) {
            return Some(ty);
        }
        let mut values = self.resolver().nearest_scope_level_values(name);
        let mut seen = Vec::new();
        values.retain(|value| match value {
            ScopedValue::EnumEntry { owner, name } => {
                let fresh = !seen.contains(&(*owner, name.clone()));
                seen.push((*owner, name.clone()));
                fresh
            }
            ScopedValue::Property(_) => true,
        });
        if !values
            .iter()
            .any(|value| matches!(value, ScopedValue::EnumEntry { .. }))
        {
            return None;
        }
        if let [ScopedValue::EnumEntry { owner, name }] = values.as_slice() {
            let owner = *owner;
            self.record_enum_entry(expression, owner, &name.clone());
            return Some(Ty::obj_name(owner));
        }
        let message = crate::diagnostic_wording::overload_resolution_ambiguity(
            values.iter().map(|value| self.scoped_value_display(value)),
        );
        self.diags.report_error(self.span(expression), message);
        Some(Ty::Error)
    }

    /// kotlinc's rendering of one candidate value: `enum entry SOME: SomeEnum`, a platform
    /// declaration's own label (`static field SOME: String`), or `val SOME: Int`. A candidate list
    /// renders a platform type by its lower bound.
    pub(super) fn scoped_value_display(&self, value: &ScopedValue) -> String {
        match value {
            ScopedValue::EnumEntry { owner, name } => {
                let ty = Ty::obj_name(*owner);
                format!(
                    "enum entry {name}: {}",
                    self.diagnostic_type_name(ty, &[ty])
                )
            }
            ScopedValue::Property(property) => {
                let ty = property.ty.platform_lower_bound();
                property
                    .getter
                    .external_property_identity
                    .and_then(|identity| {
                        self.libraries.external_property_diagnostic_label(
                            identity,
                            &property.name,
                            ty,
                        )
                    })
                    .unwrap_or_else(|| {
                        let keyword = if property.setter.is_some() {
                            "var"
                        } else {
                            "val"
                        };
                        let ty = self.diagnostic_type_name(ty, &[ty]);
                        format!("{keyword} {}: {ty}", property.name)
                    })
            }
        }
    }

    /// `import pkg.SomeEnum.entries` (or an alias of it): the explicit import names the enum's
    /// synthetic classifier property, which has no declaration of its own for the import scope
    /// to bind. The import scope has already resolved the owner path and alias to stable
    /// identities; [`crate::libraries::ImplicitClassifierProperty`] decides what the name is.
    pub(super) fn imported_classifier_property(
        &mut self,
        expression: ExprId,
        name: &str,
    ) -> Option<Ty> {
        let mut targets = self
            .function_import_scope
            .explicit_targets(name)
            .into_iter()
            .filter_map(|(namespace, declared_name)| {
                let crate::symbol_source::SymbolNamespace::Classifier(owner) = namespace else {
                    return None;
                };
                // A property the owner declares itself (a Java static field named `entries`)
                // is the import's value; the synthetic classifier property only fills a gap.
                if self
                    .resolver()
                    .associated_property(owner, &declared_name)
                    .is_some()
                {
                    return None;
                }
                self.classifier_property_for_owner(owner, &declared_name)
            })
            .collect::<Vec<_>>();
        if targets.len() != 1 {
            return None;
        }
        let (owner, property) = targets.pop()?;
        let crate::libraries::ImplicitClassifierProperty::EnumEntries = property.operation;
        let ty = property.ty;
        self.expr_lowers.insert(
            expression,
            ExprLowering::ClassifierPropertyRead {
                owner,
                property: Box::new(property),
            },
        );
        Some(self.set(expression, ty))
    }

    /// The synthetic classifier property on the owner the scope tower already selected.
    ///
    /// The prioritized rung carries that owner. `name` is only the lookup spelling;
    /// [`crate::libraries::ImplicitClassifierProperty`] decides the result.
    pub(super) fn prioritized_classifier_property(
        &mut self,
        expression: ExprId,
        name: &str,
        owner: TypeName,
    ) -> Option<Ty> {
        let (owner, property) = self.classifier_property_for_owner(owner, name)?;
        let crate::libraries::ImplicitClassifierProperty::EnumEntries = property.operation;
        let ty = property.ty;
        self.expr_lowers.insert(
            expression,
            ExprLowering::ClassifierPropertyRead {
                owner,
                property: Box::new(property),
            },
        );
        Some(ty)
    }
}

/// Publish the compact entry inventory into the transitional module table before any inferred
/// companion/member signature is solved, so the ordinary shared resolver exposes entries and the
/// synthetic `values`/`valueOf` callables, whether or not the legacy collector owns the class AST.
pub(super) fn publish_compact_enum_entries(
    headers: &crate::fir::StreamedHeaderModule,
    classifier_types: &crate::fx_hash::HashMap<crate::fir::DeclarationId, TypeName>,
    table: &mut super::SymbolTable,
) {
    for stub in &headers.stubs {
        if stub.kind != crate::fir::DeclarationKind::EnumEntry {
            continue;
        }
        let spelling = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name));
        let owner = headers
            .declarations
            .enclosing_classifier(stub.id, |owner| classifier_types.get(&owner).copied());
        if let Some((spelling, (declaration, classifier))) = spelling.zip(owner) {
            table
                .class_with_declaration_mut(classifier, declaration)
                .expect("a collected enum declaration")
                .declare_enum_entry(spelling);
        }
    }
}
