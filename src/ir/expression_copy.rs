//! What a copy of an expression inherits from the expression it copies.
//!
//! Every [`IrFile`] field is classified here, once, by destructuring the file without a rest
//! pattern: a field added to [`IrFile`] does not compile until its author decides whether it is a
//! fact about one expression, and if so whether a copy of that expression inherits it. A field that
//! holds several tables of its own is classified by its owning module's [`InheritedFacts`] impl,
//! which destructures that struct the same way. `deny(unused_variables)` keeps the two lists honest:
//! a field named as inherited must be copied.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use super::{ExprId, IrExpr, IrFile};

/// Facts recorded about expressions that a copy of an expression inherits.
pub(super) trait InheritedFacts {
    /// Give `target`, a copy of `source`, the facts this table records about `source`.
    fn inherit(&mut self, source: ExprId, target: ExprId);

    /// Move an operation-owned fact to a relocated expression, retiring it from the old slot.
    /// The default retains source-owned facts; operation owners in a relocation plan override it.
    fn relocate(&mut self, _source: ExprId, _target: ExprId) {}

    /// Remove expression-keyed facts for every node at or after a truncated arena boundary.
    fn truncate_from(&mut self, first: ExprId);
}

impl<V: Clone, S: BuildHasher> InheritedFacts for HashMap<ExprId, V, S> {
    fn inherit(&mut self, source: ExprId, target: ExprId) {
        if let Some(value) = self.get(&source).cloned() {
            self.insert(target, value);
        }
    }

    fn relocate(&mut self, source: ExprId, target: ExprId) {
        if let Some(value) = self.remove(&source) {
            self.entry(target).or_insert(value);
        }
    }

    fn truncate_from(&mut self, first: ExprId) {
        self.retain(|expression, _| *expression < first);
    }
}

impl<S: BuildHasher> InheritedFacts for HashSet<ExprId, S> {
    fn inherit(&mut self, source: ExprId, target: ExprId) {
        if self.contains(&source) {
            self.insert(target);
        }
    }

    fn relocate(&mut self, source: ExprId, target: ExprId) {
        if self.remove(&source) {
            self.insert(target);
        }
    }

    fn truncate_from(&mut self, first: ExprId) {
        self.retain(|expression| *expression < first);
    }
}

#[derive(Clone, Copy)]
enum ExpressionFactAction {
    Copy,
    Relocate,
    Truncate(ExprId),
}

/// Give `target`, a structural copy of `source`, every fact a copy inherits.
#[deny(unused_variables)]
pub(super) fn copy_expression_facts(ir: &mut IrFile, source: ExprId, target: ExprId) {
    expression_facts(ir, source, target, ExpressionFactAction::Copy);
}

/// Give `target` a structural copy of `source`'s facts, then move operation-owned facts from the
/// old expression identity. Source/value facts remain available to the replacement expression.
pub(super) fn relocate_expression_facts(ir: &mut IrFile, source: ExprId, target: ExprId) {
    expression_facts(ir, source, target, ExpressionFactAction::Relocate);
}

/// Remove facts owned by the exhaustive expression-copy classification when an arena suffix is
/// rolled back. Declaration-owned records remain untouched.
pub(crate) fn truncate_expression_facts(ir: &mut IrFile, first: ExprId) {
    expression_facts(ir, first, first, ExpressionFactAction::Truncate(first));
}

#[deny(unused_variables)]
fn expression_facts(ir: &mut IrFile, source: ExprId, target: ExprId, action: ExpressionFactAction) {
    let IrFile {
        // Facts about the expression itself. A copy is the same source operation, so it inherits
        // its origin, position, types, checked selections and lowering roles.
        exprs,
        callable_reference_provenance,
        callable_reference_enclosures,
        expression_owners,
        module_constructions,
        generated_secondary_constructor_calls,
        fir_origins,
        checked_return_depths,
        inline_return_frames,
        inline_cleanup_results,
        annotation_constructions,
        property_initializer_stores,
        positions,
        generated_lines,
        value_names,
        debug_local_provenance,
        inline_expansions,
        types,
        deferred_local_types,
        whens,
        binding_read_stability,
        null_guards,
        safe_cast_temporaries,
        lateinit_initialization_probes,
        short_circuits,
        plain_updates,
        postfix_updates,
        negations,
        transparent_loop_bodies,
        for_loop_next_loops,
        written_casts,
        elvis_safe_call_guards,
        jvm_value_class_null_guards,
        jvm_erased_primitive_wrapper_values,
        compiled_inline_calls,
        module_inline_calls,
        inline_call_sites,
        inline_callable_reference_receiver_bindings,
        inline_regions,
        callable_scopes,
        builtin_calls,
        safe_calls,
        elvis_temporaries,
        call_operand_bindings,
        argument_evaluation_bindings,
        invocation_operand_bindings,
        destructuring_containers,
        inline_synthetic_lines,
        external_inline_expansions,
        external_frame_lines,
        external_frame_closes,
        module_member_accesses,
        jvm_protected_dependency_calls,
        value_class_constructor_facts,
        value_class_suspend_calls,
        suspend_calls,
        suspend_call_declarations,
        suspend_lambda_placements,
        suspend_call_overridden_results,
        intrinsic_suspension_points,
        erased_value_constructions,
        reified_call_subst,
        reified_markers,
        lambda_exits,
        inline_call_type_arguments,
        ext_call_source_receiver,
        external_singleton_dispatches,
        dispatch_classes,
        call_declared_ret,
        declaration_result_coercions,
        jvm_external_result_coercions,
        jvm_storage_coercions,
        declaration_argument_boundaries,
        call_declared_params,
        physical_call_parameters,
        continuation_parameter_types,
        construction_targets,
        static_extension_receivers,
        inline_default_masks,
        call_inline_modifiers,
        synthesized_accessor_calls,
        private_property_accessor_calls,

        // Facts about one expression that a copy does not inherit.
        //
        // The class name a target chose for one source callable reference or lambda; the JVM
        // names each copy itself (`realize_copied_lambda_class_names`).
        callable_reference_names: _,
        // Constructor statements the JVM's in-place delegate realization recorded.
        jvm_in_place_delegates: _,
        // The role the JVM value-class pass gave one physical type operation, and the unbox call
        // it selected as that operation's receiver. Operation relocation moves them with the
        // operation.
        value_class_type_operations,
        value_class_unbox_type_operation_edges,
        value_class_null_safe_unbox_type_operation_edges,
        // The accessor bodies materialized for one inline property access.
        inline_property_access: _,
        // A callable reference consumed as an inline argument: the expansion that consumes the
        // argument edge records it.
        inline_callable_reference_arguments: _,
        // Its value is another expression of the adapter body, which a copy does not remap.
        callable_reference_adapter_results: _,
        // The one block a class initializer runs as its `init { … }` body. Whoever places a copy
        // in another initializer marks it there (the serialization plugin's constructors).
        initializer_blocks: _,
        // JVM realization of one physical call: the exact static it calls, its overridden-call
        // plan and its language-member role. Operation relocation moves them with the call.
        jvm_member_targets,
        jvm_overridden_call_realizations,
        jvm_inline_member_dispatch,
        semantic_call_roles,
        // Keyed by the property operation identity, which a copy keeps (`IrFile::add_expr`), not
        // by the expression.
        property_declaration_types: _,
        property_selected_accessors: _,
        property_external_accessors: _,
        property_accessor_jvm_realizations: _,

        // The file, its declarations, classes, functions, statics and lifted callables. None is
        // keyed by an expression, so an expression copy leaves them alone.
        package: _,
        package_keyword_span: _,
        source_line_count: _,
        source_debug: _,
        recursive_type_of: _,
        wraps_tail_call_continuations: _,
        companion_blocks_enabled: _,
        reference: _,
        source_language: _,
        floating_point_text_at_run_time: _,
        string_length_at_run_time: _,
        null_receiver_is_unchecked: _,
        equality_receiver_is_unchecked: _,
        primitive_bound_crashes: _,
        file_annotations: _,
        file_annotations_attached: _,
        functions: _,
        function_bridge_parameters: _,
        local_delegate_plans: _,
        local_delegate_plan_ids: _,
        jvm_suspend_impl_bodies: _,
        jvm_continuation_functions: _,
        generated_member_publications: _,
        generated_facade_functions: _,
        synthesized_data_class_members: _,
        checked_callable_functions: _,
        plugin_declaration_functions: _,
        referenced_module_callables: _,
        referenced_module_properties: _,
        referenced_module_classifiers: _,
        classifier_hierarchies: _,
        superclass_chains: _,
        inherited_defaults: _,
        function_slot_families: _,
        custom_serializer_constructions: _,
        type_use_serializer_constructions: _,
        property_overrides: _,
        function_overrides: _,
        checked_classifier_classes: _,
        local_class_name_provenance: _,
        lifting_sequences: _,
        lifting_sequence_source_order: _,
        lifted_functions: _,
        lifted_names: _,
        local_function_spans: _,
        lambda_class_names: _,
        declaration_paths: _,
        class_source_qualified_names: _,
        class_source_orders: _,
        class_diagnostic_spans: _,
        checked_interface_delegation_fields: _,
        checked_interface_delegation_initializers: _,
        checked_interface_delegate_calls: _,
        checked_enum_entry_classes: _,
        checked_constructor_bodies: _,
        checked_properties: _,
        local_property_layouts: _,
        checked_class_initializers: _,
        secondary_initializer_value_bases: _,
        checked_enum_entry_bodies: _,
        shared_capture_parameters: _,
        shared_class_capture_fields: _,
        shared_super_capture_parameters: _,
        shared_secondary_super_capture_parameters: _,
        class_capture_identities: _,
        class_capture_order: _,
        anonymous_super_forwards: _,
        class_static_local_functions: _,
        multifile_private_names: _,
        classes: _,
        generated_classes: _,
        generated_functions: _,
        generated_secondary_constructors: _,
        class_type_aliases: _,
        package_functions: _,
        entry_point: _,
        box_entry: _,
        package_properties: _,
        package_type_aliases: _,
        jvm_value_class_secondary_ctors: _,
        statics: _,
        jvm_companion_hoisted_statics: _,
        companion_clinit_bodies: _,
        jvm_static_field_names: _,
        jvm_field_statics: _,
        jvm_companion_property_statics: _,
        jvm_companion_delegate_statics: _,
        jvm_property_accessor_names: _,
        jvm_static_accessor_names: _,
        function_annotations: _,
        function_source_annotations: _,
        compose: _,
        plugin_facts: _,
        parcelize: _,
        plugin_extended_signatures: _,
        property_annotation_markers: _,
        jvm_package_property_annotation_markers: _,
        public_abi_annotation_implementations: _,
        annotation_element_defaults: _,
        super_constructor_default_arguments: _,
        external_super_constructors: _,
        external_secondary_super_constructors: _,
        lambda_origins: _,
        specialized_functions: _,
        specialized_expansion_order: _,
        specialized_anonymous_classes: _,
        reified_anonymous_declarations: _,
        runtime_reified_lambda_implementations: _,
        inline_anonymous_lambdas: _,
        class_method_owners: _,
        default_entries: _,
        constructor_default_entries: _,
        construction_entries: _,
        dispatch_entries: _,
        runtime_bindings: _,
        enum_initializers: _,
        host_imports: _,
        js_externals: _,
        dependency_file_initializers: _,
        class_declared_spellings: _,
        class_superclass_positions: _,
        prop_declared_spellings: _,
        extension_receiver_fns: _,
        companion_blocks: _,
        class_declarations: _,
        member_ext_props: _,
        type_reflection: _,
        inline_fns: _,
        function_typed_parameter_fns: _,
        operator_fns: _,
        infix_fns: _,
        tailrec_fns: _,
        accessor_annotations: _,
        package_property_annotations: _,
        companion_block_field_annotations: _,
        class_ctor_defaults: _,
        open_methods: _,
        method_visibilities: _,
        function_reference_access_bridges: _,
        must_inline_lambdas: _,
        synthetic_methods: _,
        jvm_value_class_representation_order: _,
        jvm_value_class_constructor_impls: _,
        jvm_value_class_member_signatures: _,
        jvm_nullability_unannotated_methods: _,
        jvm_unrealized_lambda_classes: _,
        jvm_value_class_receiver_impls: _,
        jvm_value_class_generated_any: _,
        jvm_value_class_any_delegators: _,
        bridge_methods: _,
        default_stub_boxed_params: _,
        module_source_value_classes: _,
        module_readable_value_classes: _,
        synthetic_classes: _,
        declarationless_classes: _,
        generated_static_facts: _,
        deprecated_methods: _,
        deprecated_classes: _,
        inline_only_fns: _,
        foreign_inline_templates: _,
        top_level_inline_functions: _,
        suspend_funs: _,
        coroutine_runtime: _,
        range_runtime: _,
        interface_delegation_forwarders: _,
        interface_delegation_origins: _,
        unlooped_tailrec: _,
        fresh_method_decls: _,
        suspend_declared_sigs: _,
        vc_declared_sigs: _,
        value_class_renamed_functions: _,
        value_class_mangle_suffixes: _,
        top_level_function_fids: _,
        public_inline_functions: _,
        value_class_suspend_returns: _,
        signatures: _,
        callable_bound_type_parameters: _,
        member_semantic_sigs: _,
        prop_visibilities: _,
        class_visibilities: _,
        ctor_close_lines: _,
        ctor_open_lines: _,
        secondary_ctor_lines: _,
        ctor_visibilities: _,
        ctor_return_value_statuses: _,
        declared_class_statics: _,
        prop_decl_lines: _,
        function_positions: _,
        function_facts: _,
        declared_parameters: _,
        class_signatures: _,
        declared_class_self_types: _,
        lowered_class_signatures: _,
        field_signatures: _,
        external_value_classes: _,
        external_value_class_declarations: _,
        classifier_roles: _,
        serialization_cache_methods: _,
        singleton_extension_unread_receivers: _,
        external_builtin_implementations: _,
        external_overridden_declarations: _,
        dependency_methods: _,
        callable_semantic_roles: _,
        lambda_own_params_from: _,
        lambda_inferred_results: _,
        lambda_sam_signature: _,
        lambda_sam_jvm_signature: _,
    } = ir;

    let inherited: &mut [&mut dyn InheritedFacts] = &mut [
        callable_reference_provenance,
        callable_reference_enclosures,
        expression_owners,
        fir_origins,
        checked_return_depths,
        inline_return_frames,
        inline_cleanup_results,
        property_initializer_stores,
        positions,
        generated_lines,
        value_names,
        debug_local_provenance,
        inline_expansions,
        deferred_local_types,
        whens,
        binding_read_stability,
        null_guards,
        safe_cast_temporaries,
        lateinit_initialization_probes,
        short_circuits,
        plain_updates,
        postfix_updates,
        negations,
        transparent_loop_bodies,
        for_loop_next_loops,
        written_casts,
        elvis_safe_call_guards,
        jvm_value_class_null_guards,
        jvm_erased_primitive_wrapper_values,
        inline_callable_reference_receiver_bindings,
        inline_regions,
        callable_scopes,
        safe_calls,
        elvis_temporaries,
        destructuring_containers,
        inline_synthetic_lines,
        external_frame_lines,
        external_frame_closes,
        erased_value_constructions,
        reified_markers,
        lambda_exits,
    ];
    for facts in inherited {
        match action {
            ExpressionFactAction::Copy | ExpressionFactAction::Relocate => {
                facts.inherit(source, target)
            }
            ExpressionFactAction::Truncate(first) => facts.truncate_from(first),
        }
    }
    match action {
        ExpressionFactAction::Copy => {
            inherit_declaration_argument_boundaries(
                exprs,
                declaration_argument_boundaries,
                source,
                target,
            );
        }
        ExpressionFactAction::Relocate => {
            inherit_declaration_argument_boundaries(
                exprs,
                declaration_argument_boundaries,
                source,
                target,
            );
            declaration_argument_boundaries.remove(&source);
        }
        ExpressionFactAction::Truncate(first) => {
            declaration_argument_boundaries.retain(|expression, boundaries| {
                *expression < first && boundaries.iter().all(|boundary| boundary.argument < first)
            })
        }
    }
    let operation_facts: &mut [(&mut dyn InheritedFacts, bool)] = &mut [
        (compiled_inline_calls, true),
        (module_inline_calls, true),
        (inline_call_sites, true),
        (builtin_calls, true),
        (call_operand_bindings, true),
        (argument_evaluation_bindings, true),
        (invocation_operand_bindings, true),
        (external_inline_expansions, true),
        (module_member_accesses, true),
        (jvm_protected_dependency_calls, true),
        (value_class_constructor_facts, true),
        (value_class_suspend_calls, true),
        (suspend_calls, true),
        (suspend_call_declarations, true),
        (suspend_lambda_placements, true),
        (suspend_call_overridden_results, true),
        (intrinsic_suspension_points, true),
        (reified_call_subst, true),
        (inline_call_type_arguments, true),
        (ext_call_source_receiver, true),
        (external_singleton_dispatches, true),
        (dispatch_classes, true),
        (call_declared_ret, true),
        (declaration_result_coercions, true),
        (jvm_external_result_coercions, true),
        (jvm_storage_coercions, true),
        (call_declared_params, true),
        (physical_call_parameters, true),
        (continuation_parameter_types, true),
        (static_extension_receivers, true),
        (inline_default_masks, true),
        (call_inline_modifiers, true),
        (synthesized_accessor_calls, true),
        (private_property_accessor_calls, true),
        (types, true),
        (module_constructions, true),
        (generated_secondary_constructor_calls, true),
        (annotation_constructions, true),
        (construction_targets, true),
        // A copied call still calls the declaration whose role the provider selected.
        (semantic_call_roles, true),
        (value_class_type_operations, false),
        (value_class_unbox_type_operation_edges, false),
        (value_class_null_safe_unbox_type_operation_edges, false),
        (jvm_member_targets, false),
        (jvm_overridden_call_realizations, false),
        // A copied call still dispatches to the member its realization selected.
        (jvm_inline_member_dispatch, true),
    ];
    for (facts, copy_on_clone) in operation_facts {
        match action {
            ExpressionFactAction::Copy => {
                if *copy_on_clone {
                    facts.inherit(source, target);
                }
            }
            ExpressionFactAction::Relocate => {
                if *copy_on_clone {
                    facts.inherit(source, target);
                }
                facts.relocate(source, target);
            }
            ExpressionFactAction::Truncate(first) => facts.truncate_from(first),
        }
    }
}

/// A copied call's argument boundaries name the copy's own arguments, at the same positions.
///
/// They are facts about a call's operands. A rewrite that turns a call into another operation in
/// place (a coercion around it, the block that realizes or expands it) leaves no operands for
/// them to name, so a copy of that operation has none.
fn inherit_declaration_argument_boundaries(
    exprs: &[IrExpr],
    boundaries: &mut crate::fx_hash::HashMap<ExprId, Box<[super::IrDeclarationArgumentBoundary]>>,
    source: ExprId,
    target: ExprId,
) {
    let Some(recorded) = boundaries.get(&source) else {
        return;
    };
    let supplied = |expression: ExprId| match &exprs[expression as usize] {
        IrExpr::Call { args, .. } => args.clone(),
        IrExpr::MethodCall { args, .. } => args.iter().copied().flatten().collect(),
        _ => Vec::new(),
    };
    if !matches!(
        exprs[source as usize],
        IrExpr::Call { .. } | IrExpr::MethodCall { .. }
    ) {
        return;
    }
    let source_arguments = supplied(source);
    let target_arguments = supplied(target);
    let copied = recorded
        .iter()
        .map(|boundary| {
            let position = source_arguments
                .iter()
                .position(|argument| *argument == boundary.argument)
                .expect("recorded declaration argument belongs to cloned call");
            let mut boundary = *boundary;
            boundary.argument = target_arguments[position];
            boundary
        })
        .collect::<Box<[_]>>();
    boundaries.insert(target, copied);
}

/// A call rewritten in place into another operation, or into a call with other operands. Its
/// declaration argument boundaries name the replaced call's operands, so they go with it.
pub(crate) fn replace_call(ir: &mut IrFile, call: ExprId, replacement: IrExpr) {
    ir.declaration_argument_boundaries.remove(&call);
    ir.exprs[call as usize] = replacement;
}

/// A call whose supplied operands were replaced in place, in order (`previous[i]` by
/// `replaced[i]`), keeps each declaration argument boundary on the operand now in its position.
pub(crate) fn rebind_declaration_argument_boundaries(
    ir: &mut IrFile,
    call: ExprId,
    previous: &[ExprId],
    replaced: &[ExprId],
) {
    debug_assert_eq!(previous.len(), replaced.len());
    let Some(boundaries) = ir.declaration_argument_boundaries.get_mut(&call) else {
        return;
    };
    for boundary in boundaries.iter_mut() {
        let position = previous
            .iter()
            .position(|argument| *argument == boundary.argument)
            .expect("recorded declaration argument belongs to the rewritten call");
        boundary.argument = replaced[position];
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Callee, IrConst, IrDeclarationArgumentBoundary, IrExpr, IrFile};
    use super::{
        copy_expression_facts, rebind_declaration_argument_boundaries, relocate_expression_facts,
    };
    use crate::fir::SourceFileId;
    use crate::types::{type_name, Ty};

    #[test]
    fn rewritten_call_operands_keep_their_argument_boundaries_through_a_copy() {
        let mut ir = IrFile::default();
        let call_with = |ir: &mut IrFile, args: Vec<u32>| {
            ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::local(0)),
                dispatch_receiver: None,
                args,
            })
        };
        let first = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let second = ir.add_expr(IrExpr::Const(IrConst::Int(2)));
        let call = call_with(&mut ir, vec![first, second]);
        ir.declaration_argument_boundaries.insert(
            call,
            vec![IrDeclarationArgumentBoundary {
                argument: second,
                parameter: 1,
                declaration: Ty::Int,
                retarget_coercion: false,
            }]
            .into_boxed_slice(),
        );
        // An operand is bound to a temporary ahead of the call, which then reads the temporary.
        let temporary = ir.add_expr(IrExpr::GetValue(0));
        rebind_declaration_argument_boundaries(
            &mut ir,
            call,
            &[first, second],
            &[first, temporary],
        );
        let IrExpr::Call { args, .. } = &mut ir.exprs[call as usize] else {
            unreachable!()
        };
        *args = vec![first, temporary];

        let copied_temporary = ir.add_expr(IrExpr::GetValue(0));
        let copy = call_with(&mut ir, vec![first, copied_temporary]);
        copy_expression_facts(&mut ir, call, copy);

        assert_eq!(
            ir.declaration_argument_boundaries[&call][0].argument,
            temporary
        );
        assert_eq!(
            ir.declaration_argument_boundaries[&copy][0].argument,
            copied_temporary
        );
    }

    #[test]
    fn a_call_rewritten_into_another_operation_copies_without_argument_boundaries() {
        let mut ir = IrFile::default();
        let argument = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(0)),
            dispatch_receiver: None,
            args: vec![argument],
        });
        ir.declaration_argument_boundaries.insert(
            call,
            vec![IrDeclarationArgumentBoundary {
                argument,
                parameter: 0,
                declaration: Ty::Int,
                retarget_coercion: false,
            }]
            .into_boxed_slice(),
        );
        // A later rewrite puts another operation where the call stood.
        let moved = ir.add_expr(ir.exprs[call as usize].clone());
        ir.exprs[call as usize] = IrExpr::Block {
            stmts: vec![],
            value: Some(moved),
        };

        let copy = ir.add_expr(IrExpr::Block {
            stmts: vec![],
            value: Some(moved),
        });
        copy_expression_facts(&mut ir, call, copy);

        assert!(!ir.declaration_argument_boundaries.contains_key(&copy));
    }

    #[test]
    fn a_copy_inherits_the_facts_its_owning_modules_record() {
        let mut ir = IrFile::default();
        let source = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let target = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        ir.set_source_line(source, 4);
        ir.set_statement_line(source, 3);
        ir.mark_positionless(source);
        ir.mark_value_class_parameter_construction(source);
        ir.record_inline_copy_owner(source, 2, None, SourceFileId::from_raw(0));
        // The copy already sits in another expansion's frame.
        ir.record_inline_copy_owner(target, 3, None, SourceFileId::from_raw(1));

        copy_expression_facts(&mut ir, source, target);

        assert_eq!(ir.source_line(target), Some(4));
        assert_eq!(ir.statement_line(target), Some(3));
        assert!(ir.is_positionless(target));
        assert!(ir.has_value_class_parameter_construction(target));
        let frames = ir
            .inline_copy_provenance(target)
            .expect("the copy keeps its frames")
            .iter()
            .map(|frame| (frame.function, frame.source))
            .collect::<Vec<_>>();
        assert_eq!(
            frames,
            [
                (3, SourceFileId::from_raw(1)),
                (2, SourceFileId::from_raw(0))
            ]
        );
    }

    #[test]
    fn a_copy_does_not_inherit_the_physical_realization_of_its_source() {
        let mut ir = IrFile::default();
        let source = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let target = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        ir.jvm_member_targets.insert(source, 5);
        ir.initializer_blocks.insert(source);
        // Class ids and expression ids use separate namespaces, even when their values coincide.
        ir.jvm_continuation_functions.insert(source, 5);
        ir.jvm_continuation_functions.insert(target, 6);
        let continuation_functions = ir.jvm_continuation_functions.clone();

        copy_expression_facts(&mut ir, source, target);

        assert_eq!(ir.jvm_member_targets.get(&target), None);
        assert!(!ir.initializer_blocks.contains(&target));
        assert_eq!(ir.jvm_member_targets.get(&source), Some(&5));
        assert!(ir.initializer_blocks.contains(&source));
        assert_eq!(ir.jvm_continuation_functions, continuation_functions);
    }

    #[test]
    fn relocation_moves_selected_call_facts_but_keeps_source_value_type() {
        let mut ir = IrFile::default();
        let argument = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let source_callee = Callee::External {
            delegated_forwarder: None,
            target: crate::fir::ExternalCallableId::from_raw(3),
            default_provider: None,
            params: vec![Ty::Int],
            ret: Ty::Int,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        };
        let source = ir.add_expr(IrExpr::Call {
            callee: Box::new(source_callee.clone()),
            dispatch_receiver: None,
            args: vec![argument],
        });
        let singleton = type_name("sample/Companion");
        ir.external_singleton_dispatches.insert(source, singleton);
        ir.suspend_call_declarations
            .insert(source, source_callee.clone());
        ir.call_declared_ret.insert(source, Ty::Int);
        ir.set_logical_type(source, Ty::Int);
        ir.set_physical_type(source, Ty::Int);
        let call = ir.expr(source).clone();
        let target = ir.add_expr(call);

        relocate_expression_facts(&mut ir, source, target);

        assert!(!ir.external_singleton_dispatches.contains_key(&source));
        assert_eq!(
            ir.external_singleton_dispatches.get(&target),
            Some(&singleton)
        );
        assert!(!ir.suspend_call_declarations.contains_key(&source));
        assert_eq!(
            ir.suspend_call_declarations.get(&target),
            Some(&source_callee)
        );
        assert!(!ir.call_declared_ret.contains_key(&source));
        assert_eq!(ir.call_declared_ret.get(&target).copied(), Some(Ty::Int));
        assert_eq!(ir.logical_type(source), Some(Ty::Int));
        assert_eq!(ir.physical_type(source), None);
        assert_eq!(ir.physical_type(target), Some(Ty::Int));
    }
}
