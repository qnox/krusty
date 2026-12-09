use crate::fir::{
    BodyOwnerId, CallableId, CheckedBodySink, DeclarationId, DeclarationKind, FirBody,
    InlineBodyStore, OriginId, ResolvedModuleIndex, SourceFileId,
};
use crate::ir::{FnParamInfo, IrFile, IrFunction};

use super::{
    body_local_ownership::{semantic_owner, SemanticOwner},
    constructors::{
        accept_constructor_body, finalize_constructor_field_indices, finalize_constructors,
        predeclare_constructors,
    },
    data_classes::finalize_data_classes,
    finish_callable_body,
    generics::{
        attach_callable_generic_facts, attach_classifier_generic_facts,
        classifier_own_type_parameters, record_foreign_classifier_self_type,
    },
    initialization::{accept_non_callable_body, finalize_enum_entries},
    interface_delegation::{
        finalize_interface_delegations, predeclare_interface_delegation_fields,
    },
    lower_body_with_context,
    properties::{
        accept_inline_accessor_template, accept_property_body, finalize_properties,
        predeclare_properties,
    },
    tailrec::{finish_tailrec_body, Frame as TailrecFrame},
    FileLoweringContext, FirLoweringFailure,
};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirFileLoweringFailure {
    Body(FirLoweringFailure),
    MissingCallable(DeclarationId),
    MissingProperty(DeclarationId),
    MissingSourceOrder(DeclarationId),
    MissingPackageFunctionSignatureSpan(DeclarationId),
    MissingContinuationOrdinal(DeclarationId),
    MissingClassSourceQualifiedName(DeclarationId),
    MissingSourcePackage(crate::fir::SourceFileId),
    UnsupportedPropertyShape(DeclarationId),
    MissingClassifier(DeclarationId),
    MissingAnnotationPolicy(DeclarationId),
    IncompleteAnnotationConstruction(crate::types::TypeName),
    MissingModuleClassifier(crate::types::TypeName),
    UnsupportedCallableOwner(DeclarationId),
    UnsupportedInlinePayloadOwner {
        root: DeclarationId,
        declaration: DeclarationId,
    },
    MissingResultType(DeclarationId),
    ResultTypeMismatch(DeclarationId),
    /// A checked anonymous initializer did not publish its exact lowered root block identity.
    MissingInitializerRootBlock(DeclarationId),
    DuplicateBody(CallableId),
    DuplicateNonCallableBody(DeclarationId),
    InlineBodyOwnerMismatch(CallableId),
    BuiltinImplementationConflict(crate::fir::ExternalCallableId),
    InvalidDelegatedCallShape {
        expected: u32,
        actual: u32,
    },
    InvalidSuperclassConstructorTarget {
        class: crate::ir::ClassId,
        target: crate::ir::IrConstructorTarget,
    },
    InvalidSuperclassCapturePrefix {
        class: crate::ir::ClassId,
        expected: u32,
        actual: u32,
    },
    InvalidInlineParameterContract(CallableId),
    UndeterminedType(crate::ir::UndeterminedIrType),
    InvalidIrContract(crate::ir::InvalidIrContract),
    IncompleteFact(crate::ir::IncompleteIrFact),
    ValueIdentityOverflow,
    /// The frontend's selected entry point has no realization in this file's function arena.
    UnmappedEntryPoint(CallableId),
    /// A checked inline property accessor could not be expanded. The access stays unexpanded
    /// only when this failure is reported.
    InlineAccessor(DeclarationId, InlineAccessorFailure),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InlineAccessorFailure {
    InvalidSite,
    MissingFunction,
    MissingBody,
    OperandMismatch,
    ArityMismatch,
    MissingCopy,
    ValueRebase,
    Recursive,
}

fn lower_property_override_plans(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Vec<crate::ir::IrPropertyOverride> {
    index
        .property_overrides(declaration)
        .iter()
        .map(crate::ir::IrPropertyOverride::from_resolved)
        .collect()
}

fn lower_function_override_plans(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Vec<crate::ir::IrFunctionOverride> {
    index
        .function_overrides(declaration)
        .iter()
        .map(crate::ir::IrFunctionOverride::from_resolved)
        .collect()
}

/// One-file consuming FIR sink. It owns no syntax or checker side table: stable module headers
/// predeclare common-IR functions, and each accepted body is lowered and attached exactly once.
pub struct CommonIrBodySink<'a> {
    source: SourceFileId,
    ir: &'a mut IrFile,
    failure: Option<FirFileLoweringFailure>,
    lowering_context: FileLoweringContext,
    inline_payload_declarations: crate::fx_hash::HashSet<DeclarationId>,
    materialized_inline_callables: crate::fx_hash::HashSet<CallableId>,
}

impl<'a> CommonIrBodySink<'a> {
    pub fn new(
        index: &ResolvedModuleIndex,
        source: SourceFileId,
        ir: &'a mut IrFile,
    ) -> Result<Self, FirFileLoweringFailure> {
        let mut sink = Self {
            source,
            ir,
            failure: None,
            lowering_context: FileLoweringContext::default(),
            inline_payload_declarations: crate::fx_hash::HashSet::default(),
            materialized_inline_callables: crate::fx_hash::HashSet::default(),
        };
        sink.predeclare_classifiers(index, true)?;
        predeclare_properties(
            index,
            sink.source,
            &sink.inline_payload_declarations,
            sink.ir,
        )?;
        predeclare_interface_delegation_fields(
            index,
            sink.source,
            &sink.inline_payload_declarations,
            sink.ir,
        )?;
        sink.predeclare_functions(index)?;
        predeclare_constructors(
            index,
            sink.source,
            &sink.inline_payload_declarations,
            sink.ir,
            true,
        )?;
        super::package_declarations::publish(index, sink.source, sink.ir)?;
        Ok(sink)
    }

    pub fn finish(
        mut self,
        index: &ResolvedModuleIndex,
        redeclares_dependency: impl Fn(crate::types::TypeName) -> bool,
    ) -> Result<(), FirFileLoweringFailure> {
        if let Some(failure) = self.failure {
            return Err(failure);
        }
        // The initial sink is created before Pass 2 has entered any body-local lexical rung. Every
        // such classifier must be complete now; repeat the idempotent declaration publication with
        // deferral disabled so an unvisited/missing local header is an error rather than silently
        // producing partial common IR.
        self.predeclare_classifiers(index, false)?;
        predeclare_properties(
            index,
            self.source,
            &self.inline_payload_declarations,
            self.ir,
        )?;
        predeclare_interface_delegation_fields(
            index,
            self.source,
            &self.inline_payload_declarations,
            self.ir,
        )?;
        predeclare_constructors(
            index,
            self.source,
            &self.inline_payload_declarations,
            self.ir,
            false,
        )?;
        self.predeclare_functions(index)?;
        finalize_inherited_statuses(index, self.ir);
        finalize_constructors(index, self.ir)?;
        super::annotation_constructions::finalize_defaults(self.ir)?;
        super::annotation_constructions::normalize_declaration_defaults(self.ir);
        super::annotation_constructions::assign_evaluation_scopes(self.ir);
        super::constructors::finalize_local_superclass_captures(self.ir)?;
        finalize_enum_entries(self.ir)?;
        finalize_properties(
            index,
            self.ir,
            &mut self.lowering_context.dependency_templates,
        )?;
        finalize_constructor_field_indices(index, self.ir)?;
        super::annotation_constructions::publish_element_defaults(self.ir);
        let forwarder_methods = finalize_interface_delegations(index, self.ir)?;
        super::delegated_calls::rewrite_same_file_delegated_calls(self.ir, &forwarder_methods);
        super::inherited_superclass_members::finalize_inherited_superclass_members(index, self.ir)?;
        finalize_data_classes(index, self.ir)?;
        super::module_declarations::publish_referenced(index, self.ir, redeclares_dependency)?;
        super::companion_blocks::realize_companion_block_calls(self.ir);
        super::class_activation::record(index, self.ir);
        // Equality with a safe-call operand short-circuits the other operand when the receiver is
        // null. Record that source evaluation order in common IR before any backend consumes it.
        super::safe_call_equality::fold_safe_call_equalities(self.ir);
        super::version_wrappers::publish(index, self.source, self.ir, &mut self.lowering_context)?;
        super::delegated_calls::rewrite_same_file_delegated_calls(self.ir, &forwarder_methods);
        // Every inline lambda reaching a backend carries whether it leaves non-locally.
        self.ir.record_lambda_exits();
        // Every type operation, array literal and array read carries what each KLIB platform
        // checks there.
        self.ir.record_klib_checks();
        self.ir
            .validate_determined_types()
            .map_err(FirFileLoweringFailure::UndeterminedType)?;
        self.ir
            .validate_semantic_contracts()
            .map_err(FirFileLoweringFailure::InvalidIrContract)?;
        self.ir
            .validate_complete_facts(self.source)
            .map_err(FirFileLoweringFailure::IncompleteFact)
    }

    pub fn attached_body_count(&self) -> usize {
        self.ir
            .functions
            .iter()
            .filter(|function| function.body.is_some())
            .count()
    }

    pub(crate) fn ir_mut(&mut self) -> &mut IrFile {
        self.ir
    }

    /// Supply the templates a checked call of an inline dependency function expands from. Without
    /// a source, such a call stays a call of the dependency function.
    pub fn provide_dependency_templates(
        &mut self,
        templates: std::rc::Rc<dyn super::DependencyInlineTemplates>,
    ) {
        self.lowering_context
            .dependency_templates
            .provide(templates);
    }

    /// Add body-local callables/properties whose pending-free signatures were published by the
    /// active declaration group. Body-local classifier headers are also published at this Pass-2
    /// boundary, so their skeletons must precede constructors, properties, and methods from the
    /// same group.
    pub fn refresh_body_local_declarations(
        &mut self,
        index: &ResolvedModuleIndex,
    ) -> Result<(), FirFileLoweringFailure> {
        self.predeclare_classifiers(index, true)?;
        predeclare_properties(
            index,
            self.source,
            &self.inline_payload_declarations,
            self.ir,
        )?;
        predeclare_interface_delegation_fields(
            index,
            self.source,
            &self.inline_payload_declarations,
            self.ir,
        )?;
        super::constructors::predeclare_constructors(
            index,
            self.source,
            &self.inline_payload_declarations,
            self.ir,
            true,
        )?;
        self.predeclare_functions(index)
    }

    /// Consume retained Pass-1 inline FIR before ordinary Pass-2 bodies run. Local/anonymous
    /// classifiers that own a capture environment wait for their Pass-2 enclosing host body to
    /// establish constructor capture fields (or are materialized on demand as inline dependencies).
    pub fn accept_initial_inline_bodies(
        &mut self,
        index: &ResolvedModuleIndex,
        bodies: &InlineBodyStore,
    ) -> Result<(), FirFileLoweringFailure> {
        self.accept_inline_bodies_filtered(index, bodies, true)
    }

    /// Consume retained Pass-1 inline FIR whose exact semantic owners are complete.
    ///
    /// The compiler invokes this before ordinary callers for already-complete declarations and
    /// again after active Pass-2 groups for body-local owners completed there.
    pub fn accept_inline_bodies(
        &mut self,
        index: &ResolvedModuleIndex,
        bodies: &InlineBodyStore,
    ) -> Result<(), FirFileLoweringFailure> {
        self.accept_inline_bodies_filtered(index, bodies, false)
    }

    fn accept_inline_bodies_filtered(
        &mut self,
        index: &ResolvedModuleIndex,
        bodies: &InlineBodyStore,
        defer_local_capture_owners: bool,
    ) -> Result<(), FirFileLoweringFailure> {
        self.ir
            .record_external_builtin_implementations(bodies.builtin_implementations())
            .map_err(FirFileLoweringFailure::BuiltinImplementationConflict)?;
        // A retained body-local template whose exact owner is still deferred has no common-IR
        // callable yet; its first checked caller may materialize it through
        // `accept_inline_dependencies` after owner publication and declaration refresh. The final
        // source sweep materializes completed templates that had no caller.
        let mut callables = bodies
            .bodies_for_source(index, self.source)
            .into_iter()
            .map(|(callable, _)| callable)
            .chain(bodies.default_dependencies_for_source(index, self.source))
            .filter(|callable| {
                index.callable(*callable).is_none_or(|header| {
                    matches!(
                        semantic_owner(index, header.declaration),
                        SemanticOwner::Complete(_)
                    ) && (!defer_local_capture_owners
                        || index.enclosing_classifier(header.declaration).is_none_or(
                            |classifier| {
                                !index.owns_local_capture_environment(classifier.declaration)
                            },
                        ))
                })
            })
            .collect::<Vec<_>>();
        callables.sort_unstable_by_key(|callable| callable.raw());
        callables.dedup();
        let mut visiting = crate::fx_hash::HashSet::default();
        for callable in callables {
            self.accept_inline_payload_tree(index, bodies, callable, &mut visiting)?;
        }
        Ok(())
    }

    pub(crate) fn accept_inline_dependencies(
        &mut self,
        index: &ResolvedModuleIndex,
        bodies: &InlineBodyStore,
        caller: &FirBody,
    ) -> Result<(), FirFileLoweringFailure> {
        let mut pending = crate::fx_hash::HashSet::default();
        caller.collect_referenced_module_callables(&mut pending);
        let mut pending = pending.into_iter().collect::<Vec<_>>();
        pending.sort_unstable_by_key(|callable| callable.raw());
        let mut visiting = crate::fx_hash::HashSet::default();
        for callable in pending {
            self.accept_inline_payload_tree(index, bodies, callable, &mut visiting)?;
        }
        Ok(())
    }

    /// Materialize retained inline templates dependency-first. Their checked FIR is stored in a
    /// hash map, so iteration order cannot define whether a nested inline call sees its callee's
    /// common-IR template. A recursive inline cycle is left as a selected physical call at the
    /// cycle edge; valid acyclic chains are fully expanded independent of map order.
    fn accept_inline_payload_tree(
        &mut self,
        index: &ResolvedModuleIndex,
        bodies: &InlineBodyStore,
        callable: CallableId,
        visiting: &mut crate::fx_hash::HashSet<CallableId>,
    ) -> Result<(), FirFileLoweringFailure> {
        // A common call of an `expect` inlines the template of the `actual` replacing it.
        let callable = super::expect_realization::realized_callable(index, callable);
        if self.materialized_inline_callables.contains(&callable) {
            return Ok(());
        }
        let Some(body) = bodies.get(callable).cloned() else {
            return Ok(());
        };
        if !visiting.insert(callable) {
            return Ok(());
        }
        let declaration = DeclarationId::from_raw(body.owner().raw());
        let anchor = index
            .declaration_anchor(declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        if index
            .callable_for_declaration(declaration)
            .is_none_or(|header| header.id != callable || !header.is_inline())
        {
            return Err(FirFileLoweringFailure::InlineBodyOwnerMismatch(callable));
        }
        if anchor.source != self.source {
            self.predeclare_foreign_inline_template(index, callable)?;
        }
        self.predeclare_inline_payload(index, declaration, &body)?;
        let mut dependencies = crate::fx_hash::HashSet::default();
        body.collect_referenced_module_callables(&mut dependencies);
        let defaults = bodies.defaults(callable).map(<[FirBody]>::to_vec);
        if let Some(defaults) = &defaults {
            for default in defaults {
                default.collect_referenced_module_callables(&mut dependencies);
            }
        }
        let mut dependencies = dependencies.into_iter().collect::<Vec<_>>();
        dependencies.sort_unstable_by_key(|dependency| dependency.raw());
        for dependency in dependencies {
            self.accept_inline_payload_tree(index, bodies, dependency, visiting)?;
        }
        visiting.remove(&callable);

        let nested = body.inline_nested_declaration_bodies().to_vec();
        // A template from another source carries that file's line count. The caller's source map
        // identity range is the caller's own count, so the foreign count is rolled back after the
        // template, its nested declarations, and its defaults have been lowered.
        let caller_line_count = (anchor.source != self.source).then_some(self.ir.source_line_count);
        if let Err(error) = self.accept_body(index, body.owner(), body) {
            crate::trace_compiler!(
                "lower",
                "inline payload root lowering failed callable={callable:?} declaration={declaration:?}: {error:?}",
            );
            return Err(error);
        }
        for body in nested {
            let nested_declaration = DeclarationId::from_raw(body.owner().raw());
            if let Err(error) = self.accept_body(index, body.owner(), body) {
                crate::trace_compiler!(
                    "lower",
                    "inline payload nested lowering failed callable={callable:?} declaration={nested_declaration:?}: {error:?}",
                );
                return Err(error);
            }
        }
        // The template's checked defaults, which an omitted argument expands from, follow its body:
        // a default may itself call the template. A template from another source has no other
        // way to get them, since its own source consumed them first.
        let defaults_attached = self
            .ir
            .checked_callable_functions
            .get(&callable)
            .is_some_and(|function| self.ir.has_param_defaults(*function));
        if let Some(defaults) = defaults.filter(|_| !defaults_attached) {
            for default in defaults {
                self.accept_body(index, default.owner(), default)?;
            }
        }
        if let Some(caller_line_count) = caller_line_count {
            self.ir.source_line_count = caller_line_count;
        }
        self.materialized_inline_callables.insert(callable);
        Ok(())
    }

    pub(crate) fn accept_streamed_body(
        &mut self,
        index: &ResolvedModuleIndex,
        inline_bodies: &InlineBodyStore,
        owner: BodyOwnerId,
        body: FirBody,
    ) -> Result<(), FirFileLoweringFailure> {
        self.accept_inline_dependencies(index, inline_bodies, &body)?;
        self.accept_body(index, owner, body)
    }

    fn predeclare_inline_payload(
        &mut self,
        index: &ResolvedModuleIndex,
        root: DeclarationId,
        body: &FirBody,
    ) -> Result<(), FirFileLoweringFailure> {
        // Accessor bodies are lexically owned by their property: declarations discovered inside a
        // getter/setter therefore reach the property, rather than the accessor callable, when we
        // walk their stable ownership chain. The property is the payload boundary in that shape;
        // it is not itself a declaration copied by the inline accessor.
        let lexical_root = index
            .declaration_header(root)
            .and_then(|header| {
                (header.kind == DeclarationKind::Accessor)
                    .then_some(header.owner)
                    .flatten()
            })
            .unwrap_or(root);
        let mut declarations = crate::fx_hash::HashSet::default();
        body.collect_inline_local_declarations(&mut declarations);
        for nested in body.inline_nested_declaration_bodies() {
            let mut declaration = DeclarationId::from_raw(nested.owner().raw());
            loop {
                if declaration == root || declaration == lexical_root {
                    break;
                }
                declarations.insert(declaration);
                let Some(owner) = index
                    .local_classifier_lexical_root(declaration)
                    .or_else(|| {
                        index
                            .declaration_header(declaration)
                            .and_then(|header| header.owner)
                    })
                else {
                    return Err(FirFileLoweringFailure::UnsupportedInlinePayloadOwner {
                        root,
                        declaration,
                    });
                };
                declaration = owner;
            }
        }
        // A property synthesized from a local-class constructor parameter has no independent body,
        // so it cannot be discovered from the retained nested-body list. Close the declaration set
        // over stable ownership to carry every header belonging to the selected local classifiers.
        loop {
            let mut changed = false;
            let owners = declarations.iter().copied().collect::<Vec<_>>();
            for owner in owners {
                for &declaration in index.owned_declarations(owner) {
                    if declarations.insert(declaration) {
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.inline_payload_declarations.extend(declarations);
        self.predeclare_classifiers(index, false)?;
        predeclare_properties(
            index,
            self.source,
            &self.inline_payload_declarations,
            self.ir,
        )?;
        predeclare_interface_delegation_fields(
            index,
            self.source,
            &self.inline_payload_declarations,
            self.ir,
        )?;
        predeclare_constructors(
            index,
            self.source,
            &self.inline_payload_declarations,
            self.ir,
            false,
        )?;
        self.predeclare_functions(index)
    }

    fn predeclare_foreign_inline_template(
        &mut self,
        index: &ResolvedModuleIndex,
        callable_id: crate::fir::CallableId,
    ) -> Result<(), FirFileLoweringFailure> {
        if self
            .ir
            .checked_callable_functions
            .contains_key(&callable_id)
        {
            return Ok(());
        }
        let callable =
            index
                .callable(callable_id)
                .ok_or(FirFileLoweringFailure::MissingCallable(
                    DeclarationId::from_raw(callable_id.raw()),
                ))?;
        let declaration = callable.declaration;
        let signature = index
            .signature(declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        let header = index
            .declaration_header(declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        let flags = header.flags;
        let anchor = index
            .declaration_anchor(declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        let (placement_flags, associated_receiver, visibility, published_api_on_property) =
            if anchor.kind == DeclarationKind::Accessor {
                let property_declaration = anchor
                    .owner
                    .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                let property_header = index
                    .declaration_header(property_declaration)
                    .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                let associated_receiver = index
                    .property_for_declaration(property_declaration)
                    .and_then(|property| index.property(property))
                    .and_then(|shape| shape.extension_receiver)
                    .map(|receiver| receiver.get());
                let visibility = if anchor.sibling == 1 {
                    header.visibility
                } else {
                    property_header.visibility
                };
                let published_api_on_property = index
                    .declaration_annotations(property_declaration)
                    .contains(&crate::types::wk::published_api());
                (
                    property_header.flags,
                    associated_receiver,
                    visibility,
                    published_api_on_property,
                )
            } else {
                (
                    flags,
                    callable
                        .shape
                        .extension_receiver
                        .map(|receiver| receiver.get()),
                    header.visibility,
                    false,
                )
            };
        let placement = super::companion_blocks::static_placement(
            placement_flags,
            associated_receiver,
            FirFileLoweringFailure::MissingCallable(declaration),
        )?;
        let value_receiver = index
            .callable_receiver(callable)
            .and_then(crate::fir::DeclaredReceiver::value);
        let mut params = signature
            .parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        let mut identities = (0..index.callable_parameter_name_count(callable.id))
            .map(|ordinal| {
                super::callable_parameter_identity(
                    index,
                    callable.id,
                    ordinal as u32,
                    callable.shape.context_parameter_count,
                )
                .ok_or(FirFileLoweringFailure::MissingCallable(declaration))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(receiver) = value_receiver {
            let position = callable.shape.context_parameter_count as usize;
            if position > params.len() || position > identities.len() {
                return Err(FirFileLoweringFailure::MissingCallable(declaration));
            }
            params.insert(position, receiver.get());
            identities.insert(
                position,
                crate::ir::IrParameterIdentity::extension_receiver(),
            );
        }
        let dispatch_receiver = index
            .enclosing_classifier(declaration)
            .map(|classifier| classifier.classifier);
        let source_name = index
            .callable_name(callable.id)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?
            .to_owned();
        let function = self.ir.add_fun(IrFunction {
            name: source_name.clone(),
            param_checks: vec![None; params.len()],
            params,
            ret: signature.result.get(),
            body: None,
            is_static: dispatch_receiver.is_none(),
            dispatch_receiver,
        });
        self.ir.set_method_visibility(function, visibility);
        if let crate::ir::IrStaticPlacement::CompanionBlock { declaring_class } = placement {
            self.ir
                .companion_blocks
                .place_foreign_function(function, declaring_class);
        }
        let published_api = published_api_on_property
            || index
                .declaration_annotations(declaration)
                .contains(&crate::types::wk::published_api());
        if published_api {
            self.ir
                .function_annotations
                .entry(function)
                .or_default()
                .push_metadata_visible(crate::ir::RetainedAnnotation {
                    retention: crate::types::AnnotationRetention::Binary,
                    annotation: crate::ir::AppliedAnnotation {
                        written_order: None,
                        internal: crate::types::wk::published_api(),
                        values: Vec::new(),
                    },
                    facts: crate::types::AnnotationSemanticFacts::default(),
                });
        }
        self.ir.facts_mut(function).source_name = Some(source_name);
        self.ir.inline_fns.insert(function);
        self.ir.inline_only_fns.insert(function);
        self.ir.foreign_inline_templates.insert(function);
        let source = super::module_declarations::source(index, declaration)?;
        self.ir.record_foreign_template_source(function, source);
        if dispatch_receiver.is_none() {
            self.ir.top_level_inline_functions.insert(function);
        }
        // Its declaration line belongs to a source unit that is not active here; a body compiled
        // from it still names its receiver, parameters and locals.
        self.ir.facts_mut(function).debug_locals = true;
        if let Some(owner) = index.enclosing_classifier(declaration) {
            record_foreign_classifier_self_type(index, owner, self.ir);
        }
        // A member template's body may describe its classifiers' type parameters at run time.
        let mut classifier = index.enclosing_classifier(declaration);
        while let Some(header) = classifier {
            self.ir.record_foreign_template_classifier(
                header.classifier,
                classifier_own_type_parameters(index, header.declaration),
            );
            classifier = index
                .declaration_header(header.declaration)
                .and_then(|owner| owner.owner)
                .and_then(|owner| index.enclosing_classifier(owner));
        }
        if value_receiver.is_some() {
            self.ir.extension_receiver_fns.insert(function);
        }
        if callable.shape.context_parameter_count != 0 {
            self.ir.declared_parameters_mut(function).context_count =
                callable.shape.context_parameter_count as usize;
        }
        if flags.has(crate::fir::DeclarationFlags::SUSPEND) {
            self.ir.suspend_funs.push(function);
        }
        self.ir.facts_mut(function).params = Some(FnParamInfo::identities(identities));
        attach_callable_generic_facts(index, declaration, function, self.ir);
        let annotations = index
            .declaration_applied_annotations(declaration)
            .iter()
            .filter_map(|application| {
                index
                    .checked_annotation_retention(application.annotation)
                    .map(|retention| (application, retention))
            })
            .collect::<Vec<_>>();
        if !annotations.is_empty() {
            let annotations = crate::ir::DeclarationAnnotations::from_resolved(annotations);
            if annotations.declares_annotations() {
                self.ir.function_annotations.insert(function, annotations);
            }
        }
        self.ir
            .checked_callable_functions
            .insert(callable.id, function);
        Ok(())
    }

    /// Consume Pass-1 checked parameter defaults whose exact semantic owner is complete.
    ///
    /// Stable callable defaults are attached before ordinary bodies so tailrec lowering can expand
    /// an omitted self-call argument into the loop step. Defaults under an incomplete body-local
    /// classifier remain retained until its active Pass-2 group publishes that owner.
    pub fn accept_default_arguments(
        &mut self,
        index: &ResolvedModuleIndex,
        inline_bodies: &InlineBodyStore,
        bodies: &mut crate::fir::DefaultArgumentStore,
    ) -> Result<(), FirFileLoweringFailure> {
        self.ir
            .record_external_builtin_implementations(bodies.builtin_implementations())
            .map_err(FirFileLoweringFailure::BuiltinImplementationConflict)?;
        let ready = bodies.take_for_source_matching(index, self.source, |_, body| {
            let declaration = DeclarationId::from_raw(body.owner().raw());
            matches!(
                semantic_owner(index, declaration),
                SemanticOwner::Complete(_)
            )
        });
        for (callable, body) in ready {
            // A materialized inline template has already consumed its defaults.
            if self.materialized_inline_callables.contains(&callable) {
                continue;
            }
            let declaration = DeclarationId::from_raw(body.owner().raw());
            if index
                .callable_for_declaration(declaration)
                .is_none_or(|header| header.id != callable)
            {
                return Err(FirFileLoweringFailure::MissingCallable(declaration));
            }
            self.accept_streamed_body(index, inline_bodies, body.owner(), body)?;
        }
        Ok(())
    }

    pub fn indexed<'sink>(
        &'sink mut self,
        index: &'sink ResolvedModuleIndex,
    ) -> IndexedCommonIrBodySink<'sink, 'a> {
        IndexedCommonIrBodySink { sink: self, index }
    }

    fn predeclare_classifiers(
        &mut self,
        index: &ResolvedModuleIndex,
        allow_deferred_body_local: bool,
    ) -> Result<(), FirFileLoweringFailure> {
        for (&key, construction) in index.serialization_type_use_serializer_constructors() {
            let target = match construction.target {
                crate::fir::ResolvedCustomSerializerConstructorTarget::Module(declaration) => {
                    crate::ir::IrCustomSerializerConstructorTarget::Module(
                        super::constructors::module_constructor_target(index, declaration)
                            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?,
                    )
                }
                crate::fir::ResolvedCustomSerializerConstructorTarget::External(declaration) => {
                    crate::ir::IrCustomSerializerConstructorTarget::External(
                        crate::ir::IrExternalConstructorTarget::unresolved(declaration),
                    )
                }
            };
            let lowered = crate::ir::IrCustomSerializerConstruction {
                serializer: construction.serializer,
                parameters: construction
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect(),
                operands: construction.operands.clone(),
                target,
            };
            if let Some(existing) = self.ir.type_use_serializer_constructions.get(&key) {
                assert_eq!(existing, &lowered, "one checked type-use constructor plan");
            } else {
                self.ir
                    .type_use_serializer_constructions
                    .insert(key, lowered);
            }
        }
        let mut newly_declared = crate::fx_hash::HashSet::default();
        let mut pending_local_names = Vec::new();
        for declaration in
            super::declarations_for_lowering(index, self.source, &self.inline_payload_declarations)
        {
            let Some(anchor) = index.declaration_anchor(declaration) else {
                continue;
            };
            crate::trace_compiler!(
                "lower",
                "predeclare declaration={declaration:?} source={:?} active_source={:?} kind={:?} owner={:?} name={:?}",
                anchor.source,
                self.source,
                anchor.kind,
                anchor.owner,
                index.declaration_name(declaration),
            );
            if anchor.kind != DeclarationKind::Classifier {
                continue;
            }
            if self
                .ir
                .checked_classifier_classes
                .contains_key(&declaration)
            {
                if index.declaration_header(declaration).is_some_and(|header| {
                    header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                }) && index.has_property_override_plan(declaration)
                    && index.has_function_override_plan(declaration)
                {
                    let classifier_identity = index
                        .classifier_header(declaration)
                        .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?
                        .classifier;
                    if let Some(defaults) = index.inherited_defaults(declaration) {
                        self.ir
                            .inherited_defaults
                            .insert(classifier_identity, defaults.to_vec());
                    }
                    // A local classifier may have a stable skeleton before an inferred member is
                    // checked. Refresh only the semantic override payload once Pass 2 marks both
                    // plans complete; class identity and all already-attached bodies stay intact.
                    self.ir.property_overrides.insert(
                        classifier_identity,
                        lower_property_override_plans(index, declaration),
                    );
                    self.ir.function_overrides.insert(
                        classifier_identity,
                        lower_function_override_plans(index, declaration),
                    );
                }
                continue;
            }
            // Multiplatform actualization deliberately retains stable source anchors while removing
            // matched `expect` headers and their body work before Pass 2. Such an anchor has no common
            // declaration to realize; a present declaration header without its classifier header is
            // still an invalid index and remains an error below.
            let Some(declaration_header) = index.declaration_header(declaration) else {
                continue;
            };
            let Some(header) = index.classifier_header(declaration) else {
                if allow_deferred_body_local
                    && declaration_header
                        .flags
                        .has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                {
                    continue;
                }
                return Err(FirFileLoweringFailure::MissingClassifier(declaration));
            };
            let classifier_identity = header.classifier;
            let mut class = crate::ir::IrClass::source_skeleton(header, declaration_header.flags);
            if declaration_header.visibility != crate::types::Visibility::Public {
                assert!(
                    self.ir
                        .class_visibilities
                        .insert(classifier_identity, declaration_header.visibility)
                        .is_none(),
                    "a stable classifier may publish one visibility into common IR"
                );
            }
            if declaration_header
                .flags
                .has(crate::fir::DeclarationFlags::ANNOTATION_CLASS)
            {
                class.annotation_retention = Some(
                    index
                        .annotation_retention(classifier_identity)
                        .ok_or(FirFileLoweringFailure::MissingAnnotationPolicy(declaration))?,
                );
            }
            attach_classifier_generic_facts(index, declaration, header, &mut class, self.ir);
            let hierarchy = index
                .classifier_hierarchy(declaration)
                .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?
                .iter()
                .map(|entry| crate::ir::IrAppliedClassifier {
                    classifier: entry.classifier,
                    applied: entry.applied.get(),
                    depth: entry.depth,
                })
                .collect::<Vec<_>>();
            assert!(
                self.ir
                    .classifier_hierarchies
                    .insert(classifier_identity, hierarchy)
                    .is_none(),
                "a source classifier may publish one applied hierarchy per IR file"
            );
            assert!(
                self.ir
                    .superclass_chains
                    .insert(
                        classifier_identity,
                        index
                            .superclass_chain(declaration)
                            .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?
                            .to_vec(),
                    )
                    .is_none(),
                "a source classifier may publish one superclass chain per IR file"
            );
            if let Some(defaults) = index.inherited_defaults(declaration) {
                assert!(
                    self.ir
                        .inherited_defaults
                        .insert(classifier_identity, defaults.to_vec())
                        .is_none(),
                    "a source classifier may publish its inherited defaults once"
                );
            }
            let property_overrides = lower_property_override_plans(index, declaration);
            assert!(
                self.ir
                    .property_overrides
                    .insert(classifier_identity, property_overrides)
                    .is_none(),
                "a source classifier may publish property override edges once"
            );
            if let Some(families) = index.function_slot_families(declaration) {
                self.ir
                    .function_slot_families
                    .insert(classifier_identity, families.to_vec());
            }
            let function_overrides = lower_function_override_plans(index, declaration);
            assert!(
                self.ir
                    .function_overrides
                    .insert(classifier_identity, function_overrides)
                    .is_none(),
                "a source classifier may publish function override edges once"
            );
            if let Some((constructor, operands)) =
                index.serialization_custom_serializer_constructor(declaration)
            {
                let construction = crate::ir::IrCustomSerializerConstruction {
                    serializer: index
                        .enclosing_classifier(constructor)
                        .ok_or(FirFileLoweringFailure::MissingCallable(constructor))?
                        .classifier,
                    parameters: index
                        .signature(constructor)
                        .ok_or(FirFileLoweringFailure::MissingCallable(constructor))?
                        .parameters
                        .iter()
                        .map(|parameter| parameter.get())
                        .collect(),
                    operands: operands.into(),
                    target: crate::ir::IrCustomSerializerConstructorTarget::Module(
                        super::constructors::module_constructor_target(index, constructor)
                            .ok_or(FirFileLoweringFailure::MissingCallable(constructor))?,
                    ),
                };
                self.ir
                    .custom_serializer_constructions
                    .insert(classifier_identity, construction);
            }
            // Serialization/metadata external names use Kotlin's declaration spelling, where both
            // package and lexical-class boundaries are dots. Capture it while the stable owner/name
            // graph is available; common IR must not reconstruct those boundaries from a JVM `$`.
            let source_qualified_name = if let Some(name) = index.declaration_name(declaration) {
                let package = index
                    .source_package(anchor.source)
                    .ok_or(FirFileLoweringFailure::MissingSourcePackage(anchor.source))?
                    .render()
                    .replace('/', ".");
                Some(if package.is_empty() {
                    name.to_owned()
                } else {
                    format!("{package}.{name}")
                })
            } else {
                None
            };
            let source_order = index
                .source_order(declaration)
                .ok_or(FirFileLoweringFailure::MissingSourceOrder(declaration))?;
            let class = self.ir.add_class(class);
            self.ir.record_class_source_order(class, source_order);
            if let Some(source_qualified_name) = source_qualified_name {
                self.ir
                    .record_class_source_qualified_name(class, source_qualified_name);
            }
            assert!(
                self.ir
                    .checked_classifier_classes
                    .insert(declaration, class)
                    .is_none(),
                "a stable classifier has one common-IR realization per file"
            );
            if let Some(provenance) = index.local_class_name_provenance(declaration) {
                pending_local_names.push((class, provenance.clone()));
            }
            newly_declared.insert(declaration);
            let mut type_aliases = Vec::new();
            for alias in index.owned_declarations(declaration).iter().copied() {
                let Some(alias_anchor) = index.declaration_anchor(alias) else {
                    continue;
                };
                if alias_anchor.kind != DeclarationKind::TypeAlias {
                    continue;
                }
                let Some(alias_header) = index.type_alias_header(alias) else {
                    if declaration_header
                        .flags
                        .has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                    {
                        continue;
                    }
                    return Err(FirFileLoweringFailure::UnsupportedCallableOwner(alias));
                };
                let name = index
                    .declaration_name(alias)
                    .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(alias))?
                    .to_owned();
                let mut formals = Vec::new();
                for ordinal in 0.. {
                    let Some(parameter) = index.type_parameter(alias, ordinal) else {
                        break;
                    };
                    formals.push(crate::ir::IrTypeAliasFormal {
                        source_name: index
                            .type_parameter_name(parameter)
                            .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(alias))?
                            .to_owned(),
                        semantic_name: index
                            .type_parameter_semantic_name(parameter)
                            .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(alias))?
                            .to_owned(),
                    });
                }
                type_aliases.push(crate::ir::IrTypeAlias {
                    name,
                    formals,
                    expansion: alias_header.expansion.get(),
                    visibility: index
                        .declaration_header(alias)
                        .expect("a published alias must retain its declaration header")
                        .visibility,
                    expansion_spelling: alias_header.expansion_spelling.clone(),
                    source_order: index
                        .source_order(alias)
                        .ok_or(FirFileLoweringFailure::MissingSourceOrder(alias))?,
                });
            }
            if !type_aliases.is_empty() {
                assert!(
                    self.ir
                        .class_type_aliases
                        .insert(classifier_identity, type_aliases)
                        .is_none(),
                    "a source classifier may publish its type aliases only once"
                );
            }
            for entry in index.owned_declarations(declaration).iter().copied() {
                let Some(entry_anchor) = index.declaration_anchor(entry) else {
                    continue;
                };
                if entry_anchor.kind != DeclarationKind::EnumEntry {
                    continue;
                }
                let name = index
                    .declaration_name(entry)
                    .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(entry))?
                    .to_owned();
                let subclass = index
                    .enum_entry_has_body(entry)
                    .then(|| header.classifier.nested_child(&name));
                let subclass_declaration =
                    subclass.map(|_| crate::types::ClassifierDeclarationName::Nested {
                        owner: header.classifier,
                        name: name.clone().into(),
                    });
                let source_order = index
                    .source_order(entry)
                    .ok_or(FirFileLoweringFailure::MissingSourceOrder(entry))?;
                self.ir.classes[class as usize]
                    .enum_entries
                    .push(crate::ir::IrEnumEntry {
                        name,
                        // Source coordinates are transferred while the bounded Pass-2 classifier
                        // syntax is live; the finalized declaration index intentionally retains
                        // only structural identity here.
                        diagnostic_span: None,
                        argument_prelude: Vec::new(),
                        args: Vec::new(),
                        constructor_parameter_types: Vec::new(),
                        constructor: crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
                        default_parameters: Vec::new(),
                        decl_line: 0,
                        source_order,
                        subclass,
                    });
                if let Some(subclass) = subclass {
                    let mut entry_class = crate::ir::IrClass::synthetic(subclass);
                    entry_class.declaration_context =
                        Some(crate::ir::IrClassDeclarationContext::Member);
                    entry_class.declaration_name = subclass_declaration;
                    entry_class.superclass = header.classifier;
                    // The selected enum-entry constructor is executable FIR and may be a secondary
                    // constructor with a different parameter list. Finalization installs that
                    // already-selected list after the entry body arrives; predeclaration only marks
                    // this skeleton as an enum-entry subclass.
                    entry_class.is_enum_entry = true;
                    let entry_class = self.ir.add_class(entry_class);
                    // An inner class in the entry body stores this subclass as its enclosing
                    // instance. That field is authenticated against the declaration's self type.
                    self.ir.record_declared_class_self_type(
                        subclass,
                        crate::types::Ty::obj_name(subclass),
                    );
                    assert!(
                        self.ir
                            .property_overrides
                            .insert(subclass, lower_property_override_plans(index, entry))
                            .is_none(),
                        "an enum-entry subclass may publish property override edges once"
                    );
                    assert!(
                        self.ir
                            .function_overrides
                            .insert(subclass, lower_function_override_plans(index, entry))
                            .is_none(),
                        "an enum-entry subclass may publish function override edges once"
                    );
                    assert!(
                        self.ir
                            .checked_enum_entry_classes
                            .insert(entry, entry_class)
                            .is_none(),
                        "a stable enum entry has one common-IR subclass per file"
                    );
                }
            }
        }
        for (class, provenance) in pending_local_names {
            // An inline payload's local classifier may be owned by a classifier of its declaring
            // source that this file does not realize; that owner is named by its identity.
            let lexical_owner = provenance
                .lexical_owner
                .map(|owner| {
                    if let Some(&class) = self.ir.checked_classifier_classes.get(&owner) {
                        return Ok(crate::ir::IrLocalClassOwner::Class(class));
                    }
                    index
                        .classifier_header(owner)
                        .filter(|_| index.local_class_name_provenance(owner).is_none())
                        .map(|header| crate::ir::IrLocalClassOwner::External(header.classifier))
                        .ok_or(FirFileLoweringFailure::MissingClassifier(owner))
                })
                .transpose()?;
            assert!(
                self.ir
                    .local_class_name_provenance
                    .insert(
                        class,
                        crate::ir::IrLocalClassNameProvenance {
                            source: crate::ir::IrLocalClassNameRoot::Source(
                                crate::ir::IrModuleSource {
                                    source: provenance.source,
                                    package: index.source_package(provenance.source).ok_or(
                                        FirFileLoweringFailure::MissingSourcePackage(
                                            provenance.source,
                                        ),
                                    )?,
                                },
                            ),
                            lexical_owner,
                            segments: provenance.segments,
                            ordinal: provenance.ordinal,
                            parents: provenance.parents,
                        },
                    )
                    .is_none(),
                "a source classifier may publish one target-neutral naming plan"
            );
        }
        let mut declared = newly_declared.iter().copied().collect::<Vec<_>>();
        declared.sort_by_key(|declaration| declaration.raw());
        for declaration in declared {
            let Some(header) = index.declaration_header(declaration) else {
                continue;
            };
            if !header.flags.has(crate::fir::DeclarationFlags::INNER) {
                continue;
            }
            let anchor = index
                .declaration_anchor(declaration)
                .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?;
            if (anchor.source != self.source
                && !self.inline_payload_declarations.contains(&declaration))
                || anchor.kind != DeclarationKind::Classifier
            {
                continue;
            }
            let outer = anchor
                .owner
                .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?;
            let class = self
                .ir
                .checked_classifier_classes
                .get(&declaration)
                .copied()
                .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?;
            // The stable lexical owner may be an enum-entry declaration rather than a classifier
            // header. Pass 1 has already made that ownership exact; map it to the entry subclass
            // skeleton created above instead of walking out to the parent enum or guessing by name.
            // kotlinc types the field as the outer class's default type, its own type parameters
            // applied, so a generic outer gives it a `Signature`. A published classifier header
            // without that semantic self type is an incomplete frontend contract, not a raw-type
            // fallback. Enum-entry subclasses are the explicit alternate owner shape here.
            let (outer_ty, field_ty) = if let Some(outer_header) = index.classifier_header(outer) {
                let outer_ty = crate::types::Ty::obj_name(outer_header.classifier);
                let field_ty = index
                    .classifier_self_type(outer)
                    .ok_or(FirFileLoweringFailure::MissingClassifier(outer))?;
                (outer_ty, field_ty)
            } else if let Some(outer) = self.ir.checked_enum_entry_classes.get(&outer).copied() {
                let outer_ty = crate::types::Ty::obj_name(self.ir.classes[outer as usize].fq_name);
                (outer_ty, outer_ty)
            } else {
                return Err(FirFileLoweringFailure::MissingClassifier(outer));
            };
            let class = &mut self.ir.classes[class as usize];
            for argument in &mut class.ctor_args {
                if let crate::ir::IrCtorParameterProvenance::InterfaceDelegate { field, .. } =
                    &mut argument.provenance
                {
                    *field = field
                        .checked_add(1)
                        .expect("inner-class field index overflow");
                }
                if let Some(field) = &mut argument.field_index {
                    *field = field
                        .checked_add(1)
                        .expect("inner-class field index overflow");
                }
            }
            class.fields.insert(
                0,
                crate::ir::IrField::new("this$0".to_owned(), field_ty).with_is_final(true),
            );
            class.ctor_args.insert(
                0,
                crate::ir::IrCtorArg {
                    // The enclosing instance is a physical constructor prefix, not a Kotlin value
                    // parameter. Leaving it unnamed keeps it out of constructor metadata while the
                    // JVM descriptor and field store still retain the slot.
                    name: None,
                    context_kind: crate::types::ContextParameterKind::None,
                    ty: outer_ty,
                    declared_ty: None,
                    is_field: true,
                    field_index: Some(0),
                    has_default: false,
                    is_vararg: false,
                    type_param: None,
                    check: None,
                    anonymous_super_forward: None,
                    capture: None,
                    provenance: crate::ir::IrCtorParameterProvenance::EnclosingInstance,
                    capture_identity: None,
                },
            );
            class.ctor_param_count += 1;
            class.constructor_prefix_count += 1;
            class.pre_super_param_fields.push((0, 0));
        }
        let mut declared = newly_declared.iter().copied().collect::<Vec<_>>();
        declared.sort_by_key(|declaration| declaration.raw());
        for declaration in declared {
            let Some(header) = index.declaration_header(declaration) else {
                continue;
            };
            if !header.flags.has(crate::fir::DeclarationFlags::COMPANION) {
                continue;
            }
            let anchor = index
                .declaration_anchor(declaration)
                .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?;
            // The flag also marks associated companion-extension functions/properties. Only an
            // actual classifier declaration contributes an outer-to-companion singleton edge.
            if (anchor.source != self.source
                && !self.inline_payload_declarations.contains(&declaration))
                || anchor.kind != DeclarationKind::Classifier
            {
                continue;
            }
            let outer_declaration = anchor
                .owner
                .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?;
            let companion = index
                .classifier_header(declaration)
                .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?
                .classifier;
            let outer = self
                .ir
                .checked_classifier_classes
                .get(&outer_declaration)
                .copied()
                .ok_or(FirFileLoweringFailure::MissingClassifier(outer_declaration))?;
            self.ir.classes[outer as usize].companion_class = Some(companion);
        }
        Ok(())
    }

    fn predeclare_functions(
        &mut self,
        index: &ResolvedModuleIndex,
    ) -> Result<(), FirFileLoweringFailure> {
        for declaration in
            super::declarations_for_lowering(index, self.source, &self.inline_payload_declarations)
        {
            let Some(anchor) = index.declaration_anchor(declaration) else {
                continue;
            };
            if anchor.kind != DeclarationKind::Function {
                continue;
            }
            let Some(declaration_header) = index.declaration_header(declaration) else {
                // An actualized-away `expect` retains its stable anchor but has no published header.
                continue;
            };
            if index.is_suppressed_generated_callable(declaration) {
                continue;
            }
            let enclosing = match semantic_owner(index, declaration) {
                SemanticOwner::Complete(enclosing) => enclosing,
                SemanticOwner::Deferred => continue,
            };
            let Some(callable) = index.callable_for_declaration(declaration) else {
                if index.is_body_local_declaration(declaration) {
                    continue;
                }
                return Err(FirFileLoweringFailure::MissingCallable(declaration));
            };
            if self
                .ir
                .checked_callable_functions
                .contains_key(&callable.id)
            {
                continue;
            }
            let Some(signature) = index.signature(declaration) else {
                if index.is_body_local_declaration(declaration) {
                    continue;
                }
                return Err(FirFileLoweringFailure::MissingCallable(declaration));
            };
            // A companion-block declaration is represented during lookup as an extension on the
            // associated classifier, but the checked FIR deliberately carries no value receiver.
            // The association is a name-resolution coordinate, not a common-IR parameter.
            let value_receiver = index
                .callable_receiver(callable)
                .and_then(crate::fir::DeclaredReceiver::value);
            let (params, ret) = index
                .callable_carriers(callable.id)
                .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
            let mut identities = (0..index.callable_parameter_name_count(callable.id))
                .map(|ordinal| {
                    super::callable_parameter_identity(
                        index,
                        callable.id,
                        ordinal as u32,
                        callable.shape.context_parameter_count,
                    )
                    .expect("published parameter-name count must address every identity")
                })
                .collect::<Vec<_>>();
            if value_receiver.is_some() {
                let position = callable.shape.context_parameter_count as usize;
                if position > identities.len() {
                    return Err(FirFileLoweringFailure::MissingCallable(declaration));
                }
                identities.insert(
                    position,
                    crate::ir::IrParameterIdentity::extension_receiver(),
                );
            }
            let entry_class = anchor
                .owner
                .and_then(|owner| self.ir.checked_enum_entry_classes.get(&owner).copied());
            // A `companion { … }` member is a static member of the classifier whose block declared
            // it. Its receiver is that classifier's name-resolution coordinate, never a value.
            let placement = super::companion_blocks::static_placement(
                declaration_header.flags,
                callable
                    .shape
                    .extension_receiver
                    .map(|receiver| receiver.get()),
                FirFileLoweringFailure::MissingCallable(declaration),
            )?;
            let companion_block_owner = super::companion_blocks::declaring_class_in_file(
                self.ir,
                placement,
                FirFileLoweringFailure::MissingCallable(declaration),
            )?;
            let class = entry_class
                .map(Ok)
                .or_else(|| {
                    enclosing.map(|classifier| {
                        self.ir
                            .checked_classifier_classes
                            .get(&classifier.declaration)
                            .copied()
                            .ok_or(FirFileLoweringFailure::MissingClassifier(
                                classifier.declaration,
                            ))
                    })
                })
                .transpose()?;
            let source_name = index
                .callable_name(callable.id)
                .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?
                .to_owned();
            let function = self.ir.add_fun(IrFunction {
                name: source_name.clone(),
                param_checks: vec![None; params.len()],
                params,
                ret,
                body: None,
                is_static: class.is_none(),
                dispatch_receiver: class.map(|class| self.ir.classes[class as usize].fq_name_id()),
            });
            // A member of a class an inline template declares in another file is compiled only to
            // be read; its source unit is gone, so it carries no declaration line, but it still
            // names its receiver, parameters and locals as the declaring file's own does.
            if class.is_some() && anchor.source != self.source {
                self.ir.facts_mut(function).debug_locals = true;
            }
            if let Some(owner) = companion_block_owner {
                self.ir.classes[owner as usize].methods.push(function);
                self.ir.note_class_method(owner, function);
                self.ir.companion_blocks.place_function(function, owner);
            }
            self.ir.facts_mut(function).source_name = Some(source_name);
            self.ir.facts_mut(function).signature_span =
                class.and(index.callable_signature_span(declaration));
            self.ir.facts_mut(function).parameter_spans = class
                .and(index.callable_parameter_spans(declaration))
                .map(Box::from);
            self.ir.facts_mut(function).source_order = Some(
                index
                    .source_order(declaration)
                    .ok_or(FirFileLoweringFailure::MissingSourceOrder(declaration))?,
            );
            if value_receiver.is_some() {
                self.ir.extension_receiver_fns.insert(function);
            }
            if callable.shape.context_parameter_count != 0 {
                self.ir.declared_parameters_mut(function).context_count =
                    callable.shape.context_parameter_count as usize;
            }
            if declaration_header
                .flags
                .has(crate::fir::DeclarationFlags::SUSPEND)
            {
                // Only a suspend function with a body holds a continuation ordinal; one is
                // required when its body is accepted.
                if let Some(ordinal) = index.continuation_ordinal(declaration) {
                    self.ir.facts_mut(function).continuation_ordinal = Some(ordinal);
                }
                self.ir.suspend_funs.push(function);
            }
            if declaration_header
                .flags
                .has(crate::fir::DeclarationFlags::INLINE)
            {
                self.ir.inline_fns.insert(function);
                if index
                    .declaration_annotations(declaration)
                    .contains(&crate::types::type_name("kotlin/internal/InlineOnly"))
                {
                    self.ir.inline_only_fns.insert(function);
                }
            }
            if declaration_header
                .flags
                .has(crate::fir::DeclarationFlags::TAILREC)
            {
                self.ir.tailrec_fns.insert(function);
            }
            if index.has_function_typed_parameter(callable.id) {
                self.ir.function_typed_parameter_fns.insert(function);
            }
            if let Some(contract) = index.contract(declaration).filter(|_| class.is_some()) {
                self.ir.facts_mut(function).contract = Some(contract.clone());
            }
            // An override also inherits `operator` / `infix`; see `finalize_inherited_statuses`.
            if declaration_header
                .flags
                .has(crate::fir::DeclarationFlags::OPERATOR)
            {
                self.ir.operator_fns.insert(function);
            }
            if declaration_header
                .flags
                .has(crate::fir::DeclarationFlags::INFIX)
            {
                self.ir.infix_fns.insert(function);
            }
            if let Some(class) = class {
                self.ir.classes[class as usize].methods.push(function);
                self.ir.note_class_method(class, function);
            }
            if let Some(header) = index.declaration_header(declaration) {
                if header.flags.has(crate::fir::DeclarationFlags::OPEN)
                    || header.flags.has(crate::fir::DeclarationFlags::ABSTRACT)
                {
                    self.ir.open_methods.insert(function);
                }
                self.ir.set_method_visibility(function, header.visibility);
                if callable.is_inline() {
                    if class.is_none() {
                        self.ir.top_level_inline_functions.insert(function);
                    }
                    if header.visibility.is_public() {
                        self.ir.public_inline_functions.insert(function);
                    }
                }
            }
            self.ir.facts_mut(function).params = Some(FnParamInfo::identities(identities));
            if let Some(plugin) = index.callable_behavior(callable.id).plugin_expression {
                self.ir
                    .plugin_declaration_functions
                    .entry(plugin)
                    .or_default()
                    .push(function);
            }
            if let Some(vararg) = (0..signature.parameters.len()).find(|ordinal| {
                index
                    .callable_parameter(callable.id, *ordinal as u32)
                    .is_some_and(|parameter| parameter.flags().is_vararg())
            }) {
                self.ir.declared_parameters_mut(function).vararg =
                    Some(crate::ir::IrVarargParameter {
                        index: vararg,
                        is_last: vararg + 1 == signature.parameters.len(),
                    });
            }
            if let Some(bound) = index.callable_equality_bound(callable.id) {
                self.ir.declared_parameters_mut(function).equality_bound =
                    Some(crate::ir::IrEqualityBoundParameter {
                        index: callable.shape.context_parameter_count as usize,
                        bound: bound.get(),
                    });
            }
            attach_callable_generic_facts(index, declaration, function, self.ir);
            assert!(
                self.ir
                    .checked_callable_functions
                    .insert(callable.id, function)
                    .is_none(),
                "a stable callable has one realization per common-IR file"
            );
        }
        Ok(())
    }

    fn accept_body(
        &mut self,
        index: &ResolvedModuleIndex,
        owner: BodyOwnerId,
        body: FirBody,
    ) -> Result<(), FirFileLoweringFailure> {
        let declaration = DeclarationId::from_raw(owner.raw());
        if super::within_actualized_expect(index, declaration) {
            return Ok(());
        }
        let anchor = index.declaration_anchor(declaration).ok_or(
            FirFileLoweringFailure::UnsupportedCallableOwner(declaration),
        )?;
        if anchor.kind == DeclarationKind::Constructor {
            return accept_constructor_body(
                declaration,
                body,
                index,
                self.ir,
                &mut self.lowering_context,
            );
        }
        if anchor.kind == DeclarationKind::Accessor {
            let callable = index
                .callable_for_declaration(declaration)
                .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
            if let Some(function) = self
                .ir
                .checked_callable_functions
                .get(&callable.id)
                .copied()
                .filter(|function| self.ir.foreign_inline_templates.contains(function))
            {
                return accept_inline_accessor_template(
                    declaration,
                    body,
                    index,
                    self.ir,
                    &mut self.lowering_context,
                    function,
                );
            }
            return accept_property_body(
                declaration,
                body,
                index,
                self.ir,
                &mut self.lowering_context,
            );
        }
        if anchor.kind == DeclarationKind::Property {
            return accept_property_body(
                declaration,
                body,
                index,
                self.ir,
                &mut self.lowering_context,
            );
        }
        if matches!(
            anchor.kind,
            DeclarationKind::Initializer | DeclarationKind::EnumEntry
        ) {
            return accept_non_callable_body(
                declaration,
                body,
                index,
                self.ir,
                &mut self.lowering_context,
            );
        }
        let default_fragment = body.is_default_fragment();
        let callable = index
            .callable_for_declaration(declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        let function = self
            .ir
            .checked_callable_functions
            .get(&callable.id)
            .copied()
            .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                declaration,
            ))?;
        let declaration_header = index
            .declaration_header(declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        let value_receiver = index
            .callable_receiver(callable)
            .and_then(crate::fir::DeclaredReceiver::value)
            .is_some();
        if !default_fragment && self.ir.functions[function as usize].body.is_some() {
            return Err(FirFileLoweringFailure::DuplicateBody(callable.id));
        }
        if callable.is_inline() {
            let (modifiers, modes) = body.inline_parameter_contract();
            let info = self.ir.facts_mut(function).params.as_mut().ok_or(
                FirFileLoweringFailure::InvalidInlineParameterContract(callable.id),
            )?;
            if modifiers.len() != info.identities.len()
                || modes.len() != info.identities.len()
                || (!info.inline_modifiers.is_empty()
                    && info.inline_modifiers.as_slice() != modifiers)
                || (!info.expansion_modes.is_empty() && info.expansion_modes.as_slice() != modes)
            {
                return Err(FirFileLoweringFailure::InvalidInlineParameterContract(
                    callable.id,
                ));
            }
            info.inline_modifiers = modifiers.to_vec();
            info.expansion_modes = modes.to_vec();
        }
        let origin = body
            .roots()
            .first()
            .and_then(|root| body.statement(*root))
            .map_or(OriginId::from_raw(0), |statement| statement.origin);
        let expected_result = self.ir.functions[function as usize].ret;
        let header_line = body.header_line();
        let parameter_lines = body.parameter_lines().to_vec();
        let close_line = body.close_line();
        let lowered = lower_body_with_context(body, index, self.ir, &mut self.lowering_context)
            .map_err(FirFileLoweringFailure::Body)?;
        let result = lowered
            .result_type
            .ok_or(FirFileLoweringFailure::MissingResultType(declaration))?;
        if result != expected_result {
            return Err(FirFileLoweringFailure::ResultTypeMismatch(declaration));
        }
        if default_fragment {
            if !lowered.roots.is_empty() || lowered.implicit_return || lowered.defaults.is_empty() {
                return Err(FirFileLoweringFailure::DuplicateBody(callable.id));
            }
            return self.attach_callable_defaults(
                callable,
                function,
                lowered.defaults.into_vec(),
                value_receiver,
            );
        }
        let roots = lowered.roots.into_vec();
        self.ir.callable_scopes.extend(lowered.root_block);
        // The rewrite below covers a tail self-call whose whole frame is the parameter list it
        // reassigns, which is more shapes than "a top-level `fun` called by name".
        //
        // An EXTENSION qualifies: its receiver is inserted into that parameter list (at
        // `extension_position`) and passed as an ordinary argument, so `(this - 1).f(acc)` steps by
        // reassigning it like any other parameter — a self-call to a DIFFERENT receiver is a loop
        // step rather than a shape to decline.
        //
        // A MEMBER qualifies when the call dispatches on `this`, which is the same frame: the
        // instance does not change, so only the parameters are reassigned. `Other().f(n - 1)` is a
        // different instance, `is_self_call` says so, and it stays a call.
        //
        // A context parameter is still left recursing: it takes slots between the receiver and the
        // parameters, and nothing here tests that layout.
        //
        // An OVERRIDABLE member is never rewritten, and that is a soundness gate rather than a
        // limitation. A self-call on `this` in such a member is a VIRTUAL call: a subclass override
        // must win, and a loop step would devirtualize it into this frame and silently run the base
        // body. kotlinc rejects the declaration outright (`tailrec is prohibited on open members.`),
        // which krusty now reports too — this gate keeps the LOWERING safe if that diagnostic is
        // ever incomplete, because the cost of being wrong here is a miscompile rather than a
        // missed optimization.
        //
        // Overridable is the member AND its owner, which is the rule the reference compiler draws:
        // a bare `override` stays open, but only while something can subclass the class holding it,
        // so `class D : B() { tailrec override fun f(…) }` is accepted and looped while the same
        // member in an `open class D` is refused. Reading only the member's own flag would decline
        // that first program — legal, loopable, and looped by kotlinc.
        //
        // An owner that cannot be found is assumed subclassable: this errs toward not rewriting.
        let owner_is_subclassable = index
            .enclosing_classifier(declaration)
            .and_then(|classifier| index.declaration_header(classifier.declaration))
            .is_none_or(|owner| !owner.flags.has(crate::fir::DeclarationFlags::FINAL));
        let overridable = owner_is_subclassable
            && (declaration_header
                .flags
                .has(crate::fir::DeclarationFlags::OPEN)
                || declaration_header
                    .flags
                    .has(crate::fir::DeclarationFlags::ABSTRACT));
        let tailrec_declared = declaration_header
            .flags
            .has(crate::fir::DeclarationFlags::TAILREC);
        let tailrec =
            tailrec_declared && callable.shape.context_parameter_count == 0 && !overridable;
        let parameter_count = self.ir.functions[function as usize].params.len();
        let frame =
            tailrec.then(|| TailrecFrame::of_body(function, lowered.slots, parameter_count));
        // A `tailrec` KOTLIN loops and this lowering does not. Only the context-parameter shape
        // is one: an overridable member is one kotlinc refuses to loop as well, and a self-call
        // the sweep leaves behind is one kotlinc leaves too — it reports NON_TAIL_RECURSIVE_CALL
        // and emits the call. Recording either of those would have a backend decline programs
        // kotlinc compiles, and compiles the same way.
        if tailrec_declared && callable.shape.context_parameter_count != 0 {
            self.ir.unlooped_tailrec.insert(function);
        }
        let body = if let Some(frame) = frame {
            finish_tailrec_body(self.ir, roots, frame, lowered.implicit_return, origin)
                .map_err(FirFileLoweringFailure::Body)?
        } else {
            finish_callable_body(
                self.ir,
                roots,
                result,
                lowered.implicit_return,
                super::CallableBodyShape::DECLARED,
                Some(super::UnitReturnLine::ExpressionEnd),
                origin,
            )
            .map_err(FirFileLoweringFailure::Body)?
        };
        if declaration_header
            .flags
            .has(crate::fir::DeclarationFlags::SUSPEND)
        {
            let ordinal = index.continuation_ordinal(declaration).ok_or(
                FirFileLoweringFailure::MissingContinuationOrdinal(declaration),
            )?;
            self.ir.facts_mut(function).continuation_ordinal = Some(ordinal);
        }
        self.ir.functions[function as usize].body = Some(body);
        if header_line != 0 && self.ir.function_position(function).signature_line.is_none() {
            self.ir.function_position_mut(function).signature_line = Some(header_line);
        }
        if close_line != 0 {
            self.ir.function_position_mut(function).close_line = Some(close_line);
        }
        self.ir.function_position_mut(function).parameter_lines = parameter_lines;

        self.attach_callable_defaults(
            callable,
            function,
            lowered.defaults.into_vec(),
            value_receiver,
        )?;
        Ok(())
    }

    fn attach_callable_defaults(
        &mut self,
        callable: crate::fir::ResolvedCallableHeader,
        function: u32,
        lowered: Vec<(u32, crate::ir::ExprId)>,
        value_receiver: bool,
    ) -> Result<(), FirFileLoweringFailure> {
        if lowered.is_empty() {
            return Ok(());
        }
        let physical_count = self.ir.functions[function as usize].params.len();
        let info = self
            .ir
            .facts_mut(function)
            .params
            .get_or_insert_with(Default::default);
        let defaults = info
            .defaults
            .get_or_insert_with(|| vec![None; physical_count]);
        for (parameter, value) in lowered {
            let mut position = parameter as usize;
            if value_receiver && position >= callable.shape.context_parameter_count as usize {
                position += 1;
            }
            let Some(slot) = defaults.get_mut(position) else {
                return Err(FirFileLoweringFailure::MissingCallable(
                    callable.declaration,
                ));
            };
            if slot.replace(value).is_some() {
                return Err(FirFileLoweringFailure::DuplicateBody(callable.id));
            }
        }
        Ok(())
    }
}

/// Short-lived view that supplies the current stable module index only while one checked body is
/// consumed. The persistent file sink therefore does not pin an immutable index borrow across
/// Pass-2 local-signature publication.
pub struct IndexedCommonIrBodySink<'sink, 'ir> {
    sink: &'sink mut CommonIrBodySink<'ir>,
    index: &'sink ResolvedModuleIndex,
}

impl CheckedBodySink for IndexedCommonIrBodySink<'_, '_> {
    fn accept_finalized(&mut self, owner: BodyOwnerId, body: FirBody) {
        if self.sink.failure.is_none() {
            self.sink.failure = self.sink.accept_body(self.index, owner, body).err();
            if let Some(failure) = &self.sink.failure {
                crate::trace_compiler!(
                    "lower",
                    "checked FIR body lowering failed owner={owner:?} failure={failure:?}",
                );
            }
        }
    }
}

/// Record what each lowered callable inherits from the declarations it overrides: its return-value
/// status, `operator` / `infix`, and final visibility, and the language role of every
/// current-module function that has one, which a call in this file may select from another file.
/// Access checking already consumed the same corrected declaration header. This refresh is a
/// representation handoff for body-local methods, which can be predeclared before their local
/// classifier publishes its override plan.
fn finalize_inherited_statuses(index: &ResolvedModuleIndex, ir: &mut IrFile) {
    let mut visibilities = Vec::new();
    for (&callable, &function) in &ir.checked_callable_functions {
        if let Some(provider) = index.callable_default_provider(callable) {
            ir.function_facts
                .get_mut(function)
                .params
                .get_or_insert_with(Default::default)
                .inherited_default_provider = Some(provider);
        }
        let inherited = index.callable_inherited_status(callable);
        if inherited.return_value != crate::types::ReturnValueStatus::Unspecified {
            ir.function_facts.get_mut(function).return_value_status = Some(inherited.return_value);
        }
        if inherited.operator {
            ir.operator_fns.insert(function);
        }
        if inherited.infix {
            ir.infix_fns.insert(function);
        }
        if let Some(header) = index
            .callable(callable)
            .and_then(|callable| index.declaration_header(callable.declaration))
            .filter(|header| header.kind == DeclarationKind::Function)
        {
            visibilities.push((function, header.visibility));
        }
    }
    for (function, visibility) in visibilities {
        ir.set_method_visibility(function, visibility);
    }
    ir.callable_semantic_roles
        .extend(index.inherited_semantic_roles());
}
