//! Storage accounting of the resolved module index.

use super::*;

impl ResolvedModuleIndex {
    /// Persistent signature payload only. Temporary graph nodes and source bodies cannot contribute
    /// because neither type is a field of this index.
    pub fn storage_payload_bytes(&self) -> usize {
        self.declarations.storage_payload_bytes()
            + self.source_packages.len()
                * (std::mem::size_of::<SourceFileId>() + std::mem::size_of::<TypeName>())
            + self.source_package_namespaces.len() * std::mem::size_of::<TypeName>()
            + self.source_entry_points.len()
                * std::mem::size_of::<(SourceFileId, crate::fir::ResolvedEntryPoint)>()
            + self.source_box_entries.len() * std::mem::size_of::<(SourceFileId, CallableId)>()
            + self.source_inventory.len()
                * (std::mem::size_of::<SourceFileId>()
                    + std::mem::size_of::<Box<[DeclarationId]>>())
            + self
                .source_inventory
                .values()
                .map(|declarations| declarations.len() * std::mem::size_of::<DeclarationId>())
                .sum::<usize>()
            + self.source_orders.storage_payload_bytes()
            + self.callable_origins.storage_payload_bytes()
            + self.declaration_headers.storage_payload_bytes()
            + self.local_class_declarations.len() * std::mem::size_of::<DeclarationId>()
            + self.body_local_ownership.storage_payload_bytes()
            + self.actualized_away_declarations.len() * std::mem::size_of::<DeclarationId>()
            + self.declaration_annotations.len()
                * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<Box<[TypeName]>>())
            + self
                .declaration_annotations
                .values()
                .map(|annotations| annotations.len() * std::mem::size_of::<TypeName>())
                .sum::<usize>()
            + self.checked_annotation_applications.storage_payload_bytes()
            + self.declaration_annotation_string_arguments.len()
                * (std::mem::size_of::<(DeclarationId, u32)>()
                    + std::mem::size_of::<Box<[Box<str>]>>())
            + self.declaration_annotation_class_arguments.len()
                * (std::mem::size_of::<(DeclarationId, u32)>()
                    + std::mem::size_of::<Box<[TypeName]>>())
            + self
                .declaration_annotation_string_arguments
                .values()
                .map(|arguments| {
                    arguments.len() * std::mem::size_of::<Box<str>>()
                        + arguments
                            .iter()
                            .map(|argument| argument.len())
                            .sum::<usize>()
                })
                .sum::<usize>()
            + self
                .declaration_annotation_class_arguments
                .values()
                .map(|arguments| arguments.len() * std::mem::size_of::<TypeName>())
                .sum::<usize>()
            + self.generated_classifiers.len()
                * (std::mem::size_of::<DeclarationId>()
                    + std::mem::size_of::<Box<[crate::types::GeneratedClassifierFact]>>())
            + self
                .generated_classifiers
                .values()
                .map(|classifiers| {
                    classifiers.len() * std::mem::size_of::<crate::types::GeneratedClassifierFact>()
                        + classifiers
                            .iter()
                            .map(|classifier| classifier.source_name.len())
                            .sum::<usize>()
                })
                .sum::<usize>()
            + self.serialization.retained_bytes()
            + self.no_arg_constructors.len()
                * std::mem::size_of::<(DeclarationId, NoArgSuperConstructor)>()
            + std::mem::size_of_val(&*self.annotation_conventions.sam_with_receiver)
            + std::mem::size_of_val(&*self.annotation_conventions.assignment)
            + (self.invisible_reference_suppressions.len()
                + self.invisible_member_suppressions.len()
                + self.optional_declaration_usage_suppressions.len())
                * std::mem::size_of::<DeclarationId>()
            + self
                .file_annotations
                .values()
                .map(FileAnnotationFacts::heap_size)
                .sum::<usize>()
            + self.classifiers.len()
                * (std::mem::size_of::<DeclarationId>()
                    + std::mem::size_of::<ResolvedClassifierHeader>())
            + self.classifier_hierarchies.len()
                * (std::mem::size_of::<DeclarationId>()
                    + std::mem::size_of::<Box<[ResolvedAppliedClassifier]>>())
            + self
                .classifier_hierarchies
                .values()
                .map(|hierarchy| hierarchy.len() * std::mem::size_of::<ResolvedAppliedClassifier>())
                .sum::<usize>()
            + self.superclass_chains.len()
                * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<Box<[TypeName]>>())
            + self
                .superclass_chains
                .values()
                .map(|chain| chain.len() * std::mem::size_of::<TypeName>())
                .sum::<usize>()
            + self.override_relations.storage_bytes()
            + self.function_slot_families_storage_bytes()
            + self.inherited.storage_bytes()
            + self
                .classifiers
                .values()
                .map(|classifier| {
                    classifier.interfaces.len() * std::mem::size_of::<ResolvedTy>()
                        + classifier.checked_parents.as_ref().map_or(0, |parents| {
                            parents.supertypes.len() * std::mem::size_of::<Option<ResolvedTy>>()
                        })
                })
                .sum::<usize>()
            + self
                .classifiers
                .values()
                .map(|classifier| {
                    classifier.interface_delegations.len()
                        * std::mem::size_of::<ResolvedInterfaceDelegation>()
                        + classifier
                            .interface_delegations
                            .iter()
                            .map(ResolvedInterfaceDelegation::storage_payload_bytes)
                            .sum::<usize>()
                })
                .sum::<usize>()
            + self.type_aliases.len()
                * (std::mem::size_of::<DeclarationId>()
                    + std::mem::size_of::<ResolvedTypeAliasHeader>())
            + self
                .type_aliases
                .values()
                .map(|alias| alias.expansion_spelling.storage_payload_bytes())
                .sum::<usize>()
            + self.signatures.len()
                * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<ResolvedSignature>())
            + self.contracts.len()
                * (std::mem::size_of::<DeclarationId>()
                    + std::mem::size_of::<crate::contracts::ResolvedContract>())
            + self
                .contracts
                .values()
                .map(crate::contracts::ResolvedContract::storage_payload_bytes)
                .sum::<usize>()
            + self.declaration_spellings.len()
                * (std::mem::size_of::<DeclarationId>()
                    + std::mem::size_of::<crate::spelling::DeclaredSpellings>())
            + self
                .declaration_spellings
                .values()
                .map(crate::spelling::DeclaredSpellings::storage_payload_bytes)
                .sum::<usize>()
            + self.compile_time_constants.len()
                * (std::mem::size_of::<DeclarationId>()
                    + std::mem::size_of::<crate::libraries::LibraryConst>())
            + self.callables.len()
                * (std::mem::size_of::<CallableId>()
                    + std::mem::size_of::<ResolvedCallableHeader>())
            + self.callable_by_declaration.len()
                * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<CallableId>())
            + self.callable_default_providers.len()
                * std::mem::size_of::<(CallableId, super::ResolvedFunctionOverrideTarget)>()
            + self.diagnostic_callables.len() * std::mem::size_of::<CallableId>()
            + self.classifier_type_arguments.len()
                * (std::mem::size_of::<DeclarationId>()
                    + std::mem::size_of::<Box<[TypeParameterId]>>())
            + self
                .classifier_type_arguments
                .values()
                .map(|parameters| parameters.len() * std::mem::size_of::<TypeParameterId>())
                .sum::<usize>()
            + self.classifier_own_type_parameter_counts.len()
                * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<u32>())
            + self.declaration_type_parameter_counts.len()
                * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<u32>())
            + self.callable_parameter_storage_payload_bytes()
            + self.annotation_constructor_defaults.len()
                * (std::mem::size_of::<CallableId>()
                    + std::mem::size_of::<Box<[Option<crate::libraries::DefaultValue>]>>())
            + self
                .annotation_constructor_defaults
                .values()
                .map(|defaults| {
                    defaults.len() * std::mem::size_of::<Option<crate::libraries::DefaultValue>>()
                })
                .sum::<usize>()
            + self
                .declaration_names
                .iter()
                .map(|name| name.len())
                .sum::<usize>()
            + self.declaration_name_ids.len()
                * (std::mem::size_of::<Box<str>>() + std::mem::size_of::<DeclarationNameId>())
            + self.declarations_by_name.len()
                * (std::mem::size_of::<DeclarationNameId>()
                    + std::mem::size_of::<Vec<DeclarationId>>())
            + self
                .declarations_by_name
                .values()
                .map(|declarations| declarations.len() * std::mem::size_of::<DeclarationId>())
                .sum::<usize>()
            + self.top_level_declarations_by_name.len()
                * (std::mem::size_of::<DeclarationNameId>()
                    + std::mem::size_of::<Vec<DeclarationId>>())
            + self
                .top_level_declarations_by_name
                .values()
                .map(|declarations| declarations.len() * std::mem::size_of::<DeclarationId>())
                .sum::<usize>()
            + self.properties.len()
                * (std::mem::size_of::<PropertyId>() + std::mem::size_of::<DeclarationId>())
            + self.property_by_declaration.len()
            + self.property_plugin_declarations.len()
                * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<PropertyId>())
            + self.property_context_parameters.len()
                * (std::mem::size_of::<PropertyId>()
                    + std::mem::size_of::<Box<[ResolvedPropertyContextParameter]>>())
            + self
                .property_context_parameters
                .values()
                .map(|parameters| {
                    parameters.len() * std::mem::size_of::<ResolvedPropertyContextParameter>()
                        + parameters
                            .iter()
                            .map(|parameter| parameter.source_name.len())
                            .sum::<usize>()
                })
                .sum::<usize>()
            + self.property_parameter_identities_published.len() * std::mem::size_of::<PropertyId>()
            + self.property_setter_parameter_identities.len()
                * (std::mem::size_of::<PropertyId>()
                    + std::mem::size_of::<ResolvedParameterIdentity>())
            + self
                .property_setter_parameter_identities
                .values()
                .map(|identity| match identity {
                    ResolvedParameterIdentity::Source(name) => name.len(),
                    _ => 0,
                })
                .sum::<usize>()
            + self.type_parameter_storage_payload_bytes()
            + self
                .signatures
                .values()
                .map(|signature| signature.parameters.len() * std::mem::size_of::<ResolvedTy>())
                .sum::<usize>()
    }
}
