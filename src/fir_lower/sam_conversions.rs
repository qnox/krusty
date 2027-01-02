//! Lowering of frontend-selected functional-interface conversions.

use crate::fir::FirSamConversion;
use crate::ir::{ExprId, IrExpr, IrSamTarget};
use crate::types::Ty;

pub(super) fn ir_sam_method(method: crate::fir::FirSamMethod) -> crate::ir::IrSamMethod {
    match method {
        crate::fir::FirSamMethod::Declared(crate::fir::ResolvedFunctionOverrideTarget::Module(
            callable,
        )) => crate::ir::IrSamMethod::Module(callable),
        crate::fir::FirSamMethod::Declared(
            crate::fir::ResolvedFunctionOverrideTarget::External(callable),
        ) => crate::ir::IrSamMethod::External(callable),
        crate::fir::FirSamMethod::FunctionTypeInvoke => crate::ir::IrSamMethod::FunctionTypeInvoke,
    }
}

pub(super) fn ir_sam_frames(
    frames: &[crate::fir::FirSamMethodFrame],
) -> Vec<crate::ir::IrSamMethodFrame> {
    frames
        .iter()
        .map(|frame| crate::ir::IrSamMethodFrame {
            method: frame.method.map(ir_sam_method),
            parameters: frame.parameters.iter().map(|ty| ty.get()).collect(),
            result: frame.result.get(),
            answers_function_invoke: frame.answers_function_invoke,
        })
        .collect()
}

pub(super) fn direct_lambda_target(
    ir: &crate::ir::IrFile,
    conversion: FirSamConversion,
) -> IrSamTarget {
    let class_realization =
        conversion.intersection_argument || ir.sam_projection_is_class(&conversion);
    IrSamTarget {
        classifier: conversion.classifier,
        method: conversion.method.into(),
        method_target: ir_sam_method(conversion.method_target),
        parameters: conversion.parameters.iter().map(|ty| ty.get()).collect(),
        contravariant_parameters: conversion.contravariant_parameters.to_vec(),
        result: conversion.result.get(),
        declared_parameters: conversion
            .declared_parameters
            .iter()
            .map(|ty| ty.get())
            .collect(),
        declared_result: conversion.declared_result.get(),
        interface_parameters: conversion
            .interface_parameters
            .iter()
            .map(|ty| ty.get())
            .collect(),
        interface_result: conversion.interface_result.get(),
        context_count: conversion.context_count,
        has_receiver: conversion.has_receiver,
        suspend: conversion.suspend,
        source_suspend: conversion.source_suspend,
        requires_object_dispatch: conversion.requires_object_dispatch,
        class_realization,
        overridden_results: conversion
            .overridden_results
            .iter()
            .map(|ty| ty.get())
            .collect(),
        dispatch_methods: ir_sam_frames(&conversion.dispatch_methods),
        default_methods: ir_sam_frames(&conversion.default_methods),
        function_adapter: false,
        wraps_function_value: false,
        // The lambda object is created here. A null check applies to a captured
        // function value, not to this literal.
        nullable: false,
        kotlin_interface: conversion.kotlin_interface,
        parameter_identities: conversion.parameter_identities.to_vec(),
        type_parameters: conversion
            .type_parameters
            .iter()
            .map(crate::ir::IrSamTypeParameter::lowered)
            .collect(),
        placement: crate::ir::IrSamPlacement::ThisFile,
    }
}

use super::BodyLowering;

impl BodyLowering<'_> {
    /// kotlinc builds a function reference converted to a Java functional interface as the
    /// interface's own implementation (`FunctionReferenceLowering` with a SAM super type): the
    /// reference's adapter is the method body, its captures and bound receiver are the object's
    /// state, and no `FunctionN` value exists to wrap. The reference becomes the lambda the
    /// conversion then targets, realized as every SAM-converted lambda is.
    ///
    /// A Kotlin fun interface keeps the reference as a value: its implementation is a
    /// `FunctionAdapter` whose delegate is that reference.
    pub(super) fn fold_sam_converted_reference(
        &mut self,
        conversion: &FirSamConversion,
        expression: ExprId,
    ) {
        if conversion.kotlin_interface || conversion.suspend {
            return;
        }
        let IrExpr::CallableReference(reference) = self.ir.expr(expression) else {
            return;
        };
        if reference.declaration_suspend
            || matches!(
                reference.target,
                crate::ir::IrCallableReferenceTarget::Property(_)
            )
        {
            return;
        }
        let Some((impl_fn, captures, arity)) =
            self.ir.reference_as_lambda_implementation(expression)
        else {
            return;
        };
        let Ok(arity) = u8::try_from(arity) else {
            return;
        };
        self.ir.exprs[expression as usize] = IrExpr::Lambda {
            impl_fn,
            arity,
            captures,
            sam: None,
            inline_body: None,
        };
    }

    /// A lambda implements a method whose declared result is flexible (`T!`) as returning that
    /// instantiation, a Java value: the implementation function returns the reference type, not
    /// the primitive its body computes, as kotlinc's does.
    pub(super) fn give_lambda_flexible_sam_result(
        functions: &mut [crate::ir::IrFunction],
        implementation: crate::ir::FunId,
        result: Ty,
        declared_result: Ty,
        suspend: bool,
    ) {
        use crate::types::TyKind;
        let flexible = match result.kind() {
            TyKind::PlatformNullable(_) => result,
            _ if matches!(declared_result.kind(), TyKind::PlatformNullable(_))
                && !result.is_nullable() =>
            {
                Ty::platform_nullable(result)
            }
            _ => return,
        };
        let function = &mut functions[implementation as usize];
        if !suspend && function.ret.non_null() == flexible.non_null() && !function.ret.is_nullable()
        {
            function.ret = flexible;
        }
    }

    /// Adapt an already-materialized function value to the selected SAM declaration. The generated
    /// implementation captures that value and forwards the interface method's checked arguments to
    /// `FunctionN.invoke`; target representation remains a backend decision.
    pub(super) fn sam_function_value_adapter(
        &mut self,
        conversion: &FirSamConversion,
        function: ExprId,
    ) -> Option<ExprId> {
        if let IrExpr::Lambda { impl_fn, .. } = self.ir.expr(function) {
            let impl_fn = *impl_fn;
            Self::give_lambda_flexible_sam_result(
                &mut self.ir.functions,
                impl_fn,
                conversion.result.get(),
                conversion.declared_result.get(),
                conversion.suspend,
            );
        }
        let target = IrSamTarget {
            classifier: conversion.classifier,
            method: conversion.method.to_string(),
            method_target: ir_sam_method(conversion.method_target),
            parameters: conversion
                .parameters
                .iter()
                .map(|parameter| parameter.get())
                .collect(),
            contravariant_parameters: conversion.contravariant_parameters.to_vec(),
            result: conversion.result.get(),
            declared_parameters: conversion
                .declared_parameters
                .iter()
                .map(|parameter| parameter.get())
                .collect(),
            declared_result: conversion.declared_result.get(),
            interface_parameters: conversion
                .interface_parameters
                .iter()
                .map(|parameter| parameter.get())
                .collect(),
            interface_result: conversion.interface_result.get(),
            context_count: conversion.context_count,
            has_receiver: conversion.has_receiver,
            suspend: conversion.suspend,
            source_suspend: conversion.source_suspend,
            requires_object_dispatch: conversion.requires_object_dispatch,
            class_realization: false,
            overridden_results: conversion
                .overridden_results
                .iter()
                .map(|result| result.get())
                .collect(),
            dispatch_methods: ir_sam_frames(&conversion.dispatch_methods),
            default_methods: ir_sam_frames(&conversion.default_methods),
            function_adapter: false,
            wraps_function_value: true,
            nullable: conversion.nullable,
            kotlin_interface: conversion.kotlin_interface,
            parameter_identities: conversion.parameter_identities.to_vec(),
            type_parameters: conversion
                .type_parameters
                .iter()
                .map(crate::ir::IrSamTypeParameter::lowered)
                .collect(),
            placement: crate::ir::IrSamPlacement::ThisFile,
        };
        let name = format!(
            "$fir_sam_delegate_{}_{}",
            self.body.owner().raw(),
            self.ir.functions.len()
        );
        let (implementation, expression) =
            self.ir.sam_function_value_adapter(target, function, name)?;
        // The adapter forwards values typed by the type parameters of the callable it is written
        // in; the frame it runs in publishes their declarations, as a lambda's closure does.
        let named = {
            let adapter = &self.ir.functions[implementation as usize];
            adapter
                .params
                .iter()
                .copied()
                .chain(std::iter::once(adapter.ret))
                .collect::<Vec<_>>()
        };
        let closure = self.declared_type_parameters_named_by(named);
        if !closure.is_empty()
            && self
                .ir
                .recorded_lambda_closure_type_parameters(implementation)
                .is_none()
        {
            self.ir
                .record_lambda_closure_type_parameters(implementation, closure);
        }
        // A Kotlin fun interface wraps the value in the file's shared `$sam$` class, not a lifted
        // lambda method, so kotlinc's `$lambda$N` sequence does not count it.
        if !conversion.kotlin_interface {
            self.record_sam_adapter_origin(implementation);
            self.place_sam_adapter_in_lifting_sequence(implementation);
        }
        // The conversion's value is the interface, also for a call argument, which records no
        // type of its own.
        self.ir
            .set_logical_type_if_absent(expression, Ty::obj_name(conversion.classifier));
        Some(expression)
    }

    /// Name the adapter as the next `$lambda$N` of the enclosing callable. kotlinc counts it in
    /// the same sequence as a source lambda written at the conversion. The origin ordinal is the
    /// temporary spelling; [`Self::place_sam_adapter_in_lifting_sequence`] is what the lifted-name
    /// pass reads, so a nested adapter is `outer$lambda$0$1` rather than another `outer$lambda$N`.
    fn record_sam_adapter_origin(&mut self, function: crate::ir::FunId) {
        let implementation_name = self.body.debug_name().unwrap_or_default().to_owned();
        let lexical_owner = self.sam_adapter_lexical_owner();
        let next = |select: &dyn Fn(&crate::ir::IrLambdaOrigin) -> Option<u32>| {
            self.ir
                .lambda_origins
                .values()
                .filter_map(select)
                .max()
                .map_or(0, |ordinal| ordinal.saturating_add(1))
        };
        let identity = next(&|origin| Some(origin.identity));
        let implementation_ordinal = next(&|origin| {
            (origin.lexical_owner == lexical_owner
                && origin.implementation_name == implementation_name)
                .then_some(origin.implementation_ordinal)
        });
        self.ir.lambda_origins.insert(
            function,
            crate::ir::IrLambdaOrigin {
                identity,
                lexical_owner,
                enclosing_name: implementation_name.clone(),
                binding_name: None,
                ordinal: implementation_ordinal,
                implementation_name,
                implementation_ordinal,
                receiver_parameter: None,
                label: None,
                // kotlinc emits this adapter as a lambda method, which carries no generic
                // `Signature`. A literal origin is that method. It records no value-parameter
                // identities, so the null checks a source lambda writes for its own parameters
                // are not applied to arguments this method only forwards.
                form: crate::ir::IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            },
        );
    }

    /// Count this adapter in the enclosing callable's lifting sequence, immediately after every
    /// callable that lowering has already placed there. Source order is depth-first, so that
    /// frontier is the value the adapter wraps; later source callables keep their positions and
    /// take the next number.
    fn place_sam_adapter_in_lifting_sequence(&mut self, function: crate::ir::FunId) {
        let Some((sequence, parent_path, declaration, in_parameter_default)) =
            self.sam_adapter_lifting_parent()
        else {
            return;
        };
        let lowered = self
            .ir
            .lifted_functions
            .iter()
            .filter(|(_, (existing, _))| existing == &sequence)
            .filter_map(|(_, (_, site))| site.path.last().map(|step| step.position))
            .collect::<crate::fx_hash::HashSet<_>>();
        let owner_is_local = in_local_classifier(self.index, self.body);
        let entries = self
            .ir
            .lifting_sequences
            .entry(sequence.clone())
            .or_default();
        let frontier = entries
            .iter()
            .filter(|(position, _)| lowered.contains(position))
            .map(|(_, entry)| entry.order)
            .max();
        let order = frontier.map_or(0, |order| order.saturating_add(1));
        for entry in entries.values_mut() {
            if entry.order >= order {
                entry.order = entry.order.saturating_add(1);
            }
        }
        let position = entries
            .keys()
            .next_back()
            .map_or(0, |key| key.saturating_add(1));
        let parent_position = parent_path.last().map(|step| step.position);
        let container = parent_position
            .and_then(|position| entries.get(&position))
            .and_then(|entry| entry.container)
            .or(self.enclosure);
        let scope = parent_path
            .iter()
            .rev()
            .find(|step| step.kind == crate::lifting_provenance::LiftingCallableKind::Lambda)
            .map(|step| step.position);
        entries.insert(
            position,
            crate::ir::IrLiftingEntry {
                owner_is_local,
                kind: crate::lifting_provenance::LiftingCallableKind::Lambda,
                name: None,
                lifted: true,
                scope,
                container,
                order,
                added_member: None,
            },
        );
        let mut path = parent_path;
        path.push(crate::fir::FirLiftingStep {
            kind: crate::lifting_provenance::LiftingCallableKind::Lambda,
            name: None,
            position,
        });
        self.ir.lifted_functions.insert(
            function,
            (
                sequence.clone(),
                crate::fir::FirLiftingSite {
                    owner: sequence.owner.clone(),
                    owner_is_local,
                    container: sequence.container.clone(),
                    path: path.into(),
                    lifted: true,
                    in_parameter_default,
                },
            ),
        );
        if let Some(source_order) = self.index.source_order(declaration) {
            self.ir
                .lifting_sequence_source_order
                .entry(sequence)
                .or_insert(source_order);
        }
    }

    /// The sequence the adapter shares, and the path of the callable whose body contains it.
    fn sam_adapter_lifting_parent(
        &self,
    ) -> Option<(
        crate::ir::IrLiftingSequence,
        Vec<crate::fir::FirLiftingStep>,
        crate::fir::DeclarationId,
        bool,
    )> {
        let declaration = crate::fir::DeclarationId::from_raw(self.body.owner().raw());
        let source = self.index.declaration_anchor(declaration)?.source;
        if let Some(site) = self.body.lifting_site() {
            return Some((
                crate::ir::IrLiftingSequence {
                    source,
                    owner: site.owner.clone(),
                    container: site.container.clone(),
                },
                site.path.to_vec(),
                declaration,
                // An adapter inside a default's lambda is lifted with that default.
                site.in_parameter_default,
            ));
        }
        let mut nested = Vec::new();
        self.body.collect_lifting_sites(&mut nested);
        if let Some(site) = nested.first() {
            return Some((
                crate::ir::IrLiftingSequence {
                    source,
                    owner: site.owner.clone(),
                    container: site.container.clone(),
                },
                Vec::new(),
                declaration,
                false,
            ));
        }
        Some((
            crate::ir::IrLiftingSequence {
                source,
                owner: lifting_owner_label(self.index, self.body),
                container: lifting_container_label(self.index, self.body, declaration),
            },
            Vec::new(),
            declaration,
            false,
        ))
    }

    fn sam_adapter_lexical_owner(&self) -> Option<crate::types::TypeName> {
        let owner = self.body.lexical_class_owner()?;
        let class = self
            .ir
            .checked_classifier_classes
            .get(&owner)
            .or_else(|| self.ir.checked_enum_entry_classes.get(&owner))
            .copied()?;
        Some(self.ir.classes[class as usize].fq_name_id())
    }
}

/// Whether `body` is written in a local class or an anonymous object.
fn in_local_classifier(
    index: &crate::fir::ResolvedModuleIndex,
    body: &crate::fir::FirBody,
) -> bool {
    body.lexical_class_owner()
        .and_then(|owner| index.declaration_header(owner))
        .is_some_and(|header| {
            header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                || header
                    .flags
                    .has(crate::fir::DeclarationFlags::ANONYMOUS_OBJECT)
        })
}

/// The frontend's lifting owner for a declaration that lifts nothing else: a file member, or
/// `class:<name>` for a classifier member. A body that already lifts a callable keeps that
/// callable's owner instead.
fn lifting_owner_label(
    index: &crate::fir::ResolvedModuleIndex,
    body: &crate::fir::FirBody,
) -> Box<str> {
    match body
        .lexical_class_owner()
        .and_then(|owner| index.declaration_name(owner))
    {
        Some(name) => format!("class:{name}").into(),
        None => "file".into(),
    }
}

/// The outermost declaration name the lifting sequence is keyed by.
fn lifting_container_label(
    index: &crate::fir::ResolvedModuleIndex,
    body: &crate::fir::FirBody,
    declaration: crate::fir::DeclarationId,
) -> Box<str> {
    let anchor = index.declaration_anchor(declaration);
    match anchor.map(|anchor| anchor.kind) {
        Some(crate::fir::DeclarationKind::Constructor) => "<init>".into(),
        Some(crate::fir::DeclarationKind::Accessor) => {
            let name = anchor
                .and_then(|anchor| anchor.owner)
                .and_then(|property| index.declaration_name(property))
                .unwrap_or("x");
            let verb = if anchor.is_some_and(|anchor| anchor.sibling == 1) {
                "set"
            } else {
                "get"
            };
            format!("<{verb}-{name}>").into()
        }
        _ => body
            .debug_name()
            .or_else(|| index.declaration_name(declaration))
            .unwrap_or("")
            .into(),
    }
}
