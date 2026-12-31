//! Freezing the resolved module index after Pass 1 and forking it for one source file's Pass 2.

use super::ResolvedModuleIndex;

impl ResolvedModuleIndex {
    /// Move everything published so far behind shared handles, so [`Self::fork`] copies nothing.
    pub(crate) fn freeze(&mut self) {
        self.source_orders.freeze();
        self.declaration_headers.freeze();
        self.body_local_ownership.freeze();
        self.classifiers.freeze();
        self.override_relations.freeze();
        self.inherited.freeze();
        self.callable_inherited_statuses.freeze();
        self.return_value.freeze();
        self.signatures.freeze();
        self.declaration_spellings.freeze();
        self.deferred_declaration_spellings.freeze();
        self.compile_time_constants.freeze();
        self.callables.freeze();
        self.callable_by_declaration.freeze();
        self.callable_default_providers.freeze();
        self.callable_parameters.freeze();
        self.declaration_names.freeze();
        self.declaration_name_ids.freeze();
        self.properties.freeze();
        self.property_by_declaration.freeze();
        self.property_plugin_declarations.freeze();
        self.property_parameter_identities_published.freeze();
        self.property_setter_parameter_identities.freeze();
        self.type_parameters.freeze();
        self.type_parameter_owners.freeze();
        self.type_parameter_headers.freeze();
    }

    /// This frozen index with an empty local layer. Declarations published into the fork are
    /// seen through the fork only; the frozen index and its other forks never change.
    pub(crate) fn fork(&self) -> Self {
        Self {
            declarations: self.declarations.fork(),
            source_inventory: self.source_inventory.fork(),
            source_packages: self.source_packages.fork(),
            source_entry_points: self.source_entry_points.fork(),
            source_box_entries: self.source_box_entries.fork(),
            source_package_namespaces: self.source_package_namespaces.fork(),
            source_orders: self.source_orders.fork(),
            continuation_ordinals: self.continuation_ordinals.fork(),
            local_class_name_provenance: self.local_class_name_provenance.fork(),
            declaration_headers: self.declaration_headers.fork(),
            local_class_declarations: self.local_class_declarations.fork(),
            body_local_ownership: self.body_local_ownership.fork(),
            actualized_away_declarations: self.actualized_away_declarations.fork(),
            declaration_annotations: self.declaration_annotations.fork(),
            checked_annotation_applications: self.checked_annotation_applications.fork(),
            declaration_annotation_string_arguments: self
                .declaration_annotation_string_arguments
                .fork(),
            declaration_annotation_class_arguments: self
                .declaration_annotation_class_arguments
                .fork(),
            generated_classifiers: self.generated_classifiers.fork(),
            serialization: self.serialization.fork(),
            no_arg_constructors: self.no_arg_constructors.fork(),
            annotation_conventions: self.annotation_conventions.fork(),
            invisible_reference_suppressions: self.invisible_reference_suppressions.fork(),
            invisible_member_suppressions: self.invisible_member_suppressions.fork(),
            optional_declaration_usage_suppressions: self
                .optional_declaration_usage_suppressions
                .fork(),
            file_annotations: self.file_annotations.fork(),
            common_sources: self.common_sources.fork(),
            source_fragments: self.source_fragments.fork(),
            annotation_retentions: self.annotation_retentions.fork(),
            annotation_targets: self.annotation_targets.fork(),
            classifier_identities: self.classifier_identities.fork(),
            classifiers: self.classifiers.fork(),
            classifier_declarations: self.classifier_declarations.fork(),
            retained_expect_classifiers: self.retained_expect_classifiers.fork(),
            classifier_hierarchies: self.classifier_hierarchies.fork(),
            superclass_chains: self.superclass_chains.fork(),
            override_relations: self.override_relations.fork(),
            dependency_superclasses: self.dependency_superclasses.fork(),
            inherited: self.inherited.fork(),
            function_slot_families: self.function_slot_families.fork(),
            callable_inherited_statuses: self.callable_inherited_statuses.fork(),
            return_value: self.return_value.fork(),
            function_typed_parameter_callables: self.function_typed_parameter_callables.fork(),
            type_aliases: self.type_aliases.fork(),
            signatures: self.signatures.fork(),
            contracts: self.contracts.fork(),
            declaration_spellings: self.declaration_spellings.fork(),
            deferred_declaration_spellings: self.deferred_declaration_spellings.fork(),
            compile_time_constants: self.compile_time_constants.fork(),
            callables: self.callables.fork(),
            callable_by_declaration: self.callable_by_declaration.fork(),
            callable_default_providers: self.callable_default_providers.fork(),
            suppressed_generated_callables: self.suppressed_generated_callables.fork(),
            diagnostic_callables: self.diagnostic_callables.fork(),
            classifier_type_arguments: self.classifier_type_arguments.fork(),
            classifier_own_type_parameter_counts: self.classifier_own_type_parameter_counts.fork(),
            callable_parameters: self.callable_parameters.fork(),
            annotation_constructor_defaults: self.annotation_constructor_defaults.fork(),
            callable_equality_bounds: self.callable_equality_bounds.fork(),
            callable_behaviors: self.callable_behaviors.fork(),
            declaration_names: self.declaration_names.fork(),
            declaration_name_ids: self.declaration_name_ids.fork(),
            declarations_by_name: self.declarations_by_name.fork(),
            top_level_declarations_by_name: self.top_level_declarations_by_name.fork(),
            properties: self.properties.fork(),
            property_by_declaration: self.property_by_declaration.fork(),
            property_plugin_declarations: self.property_plugin_declarations.fork(),
            companion_block_properties: self.companion_block_properties.fork(),
            property_context_parameters: self.property_context_parameters.fork(),
            property_parameter_identities_published: self
                .property_parameter_identities_published
                .fork(),
            property_setter_parameter_identities: self.property_setter_parameter_identities.fork(),
            type_parameters: self.type_parameters.fork(),
            declaration_type_parameter_counts: self.declaration_type_parameter_counts.fork(),
            type_parameter_owners: self.type_parameter_owners.fork(),
            type_parameter_headers: self.type_parameter_headers.fork(),
            callable_origins: self.callable_origins.fork(),
        }
    }
}
