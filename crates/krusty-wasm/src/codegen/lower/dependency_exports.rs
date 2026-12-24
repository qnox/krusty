//! Exact dependency exports own calls and selected accessor operations before target primitives.
//! Checked instantiation proves operand roles; the stored export signature owns physical carriers.

use krusty::backend::{
    instantiate_dependency_signature, DependencyCallShape, DependencyExportCall,
};
use krusty::ir::IrCheckedOperation;

use super::*;

impl Body<'_> {
    pub(super) fn emitted_dependency_expression(
        &mut self,
        site: u32,
        node: &IrExpr,
    ) -> Option<Result<(), Unsupported>> {
        match node {
            IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
            } if let Callee::External { target, .. } = &**callee
                && self.calls.external(*target).is_some() =>
            {
                Some(self.emitted_dependency_call(site, callee, *dispatch_receiver, args))
            }
            IrExpr::Checked(operation) => self.emitted_dependency_property(site, operation),
            _ => None,
        }
    }

    fn emitted_dependency_property(
        &mut self,
        site: u32,
        operation: &IrCheckedOperation,
    ) -> Option<Result<(), Unsupported>> {
        let access = self.callables.dependency_accessor(operation)?;
        self.calls.external(access.target)?;
        Some((|| {
            let callee = access.callee().map_err(str::to_owned)?;
            self.emitted_dependency_call(site, &callee, access.receiver, access.arguments)
        })())
    }

    fn emitted_dependency_call(
        &mut self,
        site: u32,
        callee: &Callee,
        dispatch_receiver: Option<u32>,
        arguments: &[u32],
    ) -> Result<(), Unsupported> {
        let semantic_callee = self
            .ir
            .suspend_call_declarations
            .get(&site)
            .unwrap_or(callee);
        let Callee::External {
            params: semantic_params,
            ret: semantic_ret,
            extension_receiver_parameter: semantic_extension_receiver_parameter,
            ..
        } = semantic_callee
        else {
            return Err(
                "a dependency coroutine call without its checked source declaration".into(),
            );
        };
        let Callee::External {
            target,
            default_provider,
            params,
            ret,
            defaults,
            ..
        } = callee
        else {
            return Err("an emitted dependency call without a checked external identity".into());
        };
        let default_entry = match self.calls.external_default(*target) {
            _ if defaults.is_empty() => None,
            Some(entry) => Some(entry),
            None => {
                return Err(
                    "a dependency call with omitted arguments and no exported default bridge"
                        .into(),
                );
            }
        };
        if arguments.len() + defaults.len() != params.len() {
            return Err(
                "a dependency call whose operands disagree with its checked parameters".into(),
            );
        }
        let function = self
            .calls
            .external(*target)
            .ok_or_else(|| "an unregistered dependency callable identity".to_owned())?;
        // A call leaving arguments out goes through the default provider's entry, so its operands
        // and result take that declaration's own ABI: an override's can differ from the inherited
        // declaration's when the class it inherits from is generic.
        let own_signature = self
            .calls
            .signature(*target)
            .ok_or_else(|| "an emitted dependency without its declared signature".to_owned())?
            .clone();
        let signature = match default_entry {
            Some(_) => self
                .calls
                .external_default_signature(*target)
                .ok_or_else(|| {
                    "an emitted dependency default entry without its declared signature".to_owned()
                })?
                .clone(),
            None => own_signature.clone(),
        };
        if own_signature.parameters().len() != signature.parameters().len() {
            return Err(
                "an inherited default provider whose operands disagree with its override".into(),
            );
        }
        if let Some(source) = self.ir.suspend_call_declarations.get(&site) {
            let logical_result = self
                .ir
                .suspend_calls
                .get(&site)
                .copied()
                .ok_or_else(|| "a CPS dependency call without a logical result".to_string())?;
            krusty::backend::authenticate_dependency_coroutine_call(
                source,
                callee,
                logical_result,
                &own_signature,
            )
            .map_err(str::to_owned)?;
            if default_entry.is_some() {
                krusty::backend::authenticate_dependency_coroutine_call(
                    source,
                    callee,
                    logical_result,
                    &signature,
                )
                .map_err(str::to_owned)?;
            }
        }
        let callable = self
            .callables
            .callable(*target)
            .ok_or_else(|| "a dependency call without frozen callable facts".to_owned())?;
        let instantiated =
            instantiate_dependency_signature(callable, semantic_callee).map_err(str::to_owned)?;
        // An override's omitted arguments are the defaults of the declaration it inherits them
        // from, whose entry evaluates them before dispatching to the actual member.
        let provider = match default_provider {
            Some(provider) if !defaults.is_empty() => {
                self.callables.callable(*provider).ok_or_else(|| {
                    "an inherited default provider without frozen callable facts".to_owned()
                })?
            }
            _ => callable,
        };
        if callable
            .generic_sig
            .as_ref()
            .is_some_and(|s| !s.formals.is_empty())
            && instantiated.result != *semantic_ret
        {
            return Err("a dependency generic result disagrees with its checked call".into());
        }
        let unread = self.calls.singleton_extension_unread_receiver(*target);
        let singleton = self.calls.singleton_member_receiver(*target);
        let selected = self.callables.singleton_dispatch(site);
        let exact_singleton =
            if super::super::callable_registry::authenticated_singleton_member_call(
                dispatch_receiver,
                selected.is_some(),
                callable.is_member_function(),
            ) {
                selected
                    .zip(singleton)
                    .is_some_and(|(selected, effect)| selected.classifier == effect.classifier())
            } else if callable.is_extension() {
                dispatch_receiver.is_some_and(|receiver| {
                    unread.is_some_and(|effect| {
                        krusty::backend::authenticated_singleton_receiver(
                            Some(receiver),
                            selected.map(|s| s.classifier),
                            effect.semantic_type(),
                        )
                    })
                })
            } else {
                false
            };
        let call = DependencyCallShape {
            is_top_level_function: callable.is_top_level_function(),
            is_extension: callable.is_extension(),
            source_receiver: instantiated.receiver,
            context_count: callable.context_count,
            emitted_params: &instantiated.parameters,
            call_params: semantic_params,
            extension_receiver_parameter: *semantic_extension_receiver_parameter,
            has_dispatch_receiver: dispatch_receiver.is_some(),
            unread_receiver: unread.map(|effect| effect.semantic_type()),
            companion_receiver_position: callable.exported_companion_receiver_position(
                unread.is_some(),
                signature.parameters().len(),
                params.len(),
            ),
            member_receiver: self
                .calls
                .member_receiver(*target)
                .map(|r| r.semantic_type()),
            receiver_is_exact_singleton: exact_singleton,
        }
        .authenticate()
        .map_err(str::to_owned)?;
        let declared = signature.parameters();
        let inserts_receiver = matches!(
            call,
            DependencyExportCall::Member
                | DependencyExportCall::MemberExtension
                | DependencyExportCall::SourceExtension { .. }
                | DependencyExportCall::SourceSingletonExtension { .. }
                | DependencyExportCall::ClassifierAssociated { .. }
        );
        if declared.len() != params.len() + usize::from(inserts_receiver) {
            return Err(
                "a dependency export whose declared operand count disagrees with its call".into(),
            );
        }
        let coroutine = signature.has_coroutine_abi();
        // The operands the call supplies, at their declared positions. Only a value parameter
        // whose declaration owns a default is omitted, so it follows the contexts and receiver.
        let omitted = call
            .omitted_operands(
                defaults,
                krusty::backend::DeclaredOperandRoles {
                    context_count: callable.context_count,
                    defaults: provider
                        .klib_body_parameter_defaults
                        .map(|defaults| defaults.as_slice()),
                    declared: declared.len(),
                    coroutine,
                },
            )
            .map_err(str::to_owned)?;
        // A member's receiver leads its operands and a suspend declaration's continuation ends
        // them; a default-argument entry places the omission masks before that continuation.
        let ((arguments, continuation_argument), (abi, continuation_abi)) =
            if default_entry.is_some() && coroutine {
                let (&continuation, arguments) = arguments.split_last().ok_or_else(|| {
                    "a CPS dependency default call without its continuation".to_owned()
                })?;
                let (&continuation_ty, abi) = declared.split_last().ok_or_else(|| {
                    "a CPS dependency default signature without its continuation".to_owned()
                })?;
                (
                    (arguments, Some(continuation)),
                    (abi, Some(continuation_ty)),
                )
            } else {
                ((arguments, None), (declared, None))
            };
        // A member's receiver leads its operands but is not one of the parameters an omission
        // mask covers, so the masks number the parameters after it.
        let receiver_operands = call.unmasked_receiver_operands();
        let masked = omitted
            .iter()
            .map(|&position| position - receiver_operands)
            .collect::<Vec<_>>();
        match call {
            DependencyExportCall::TopLevel | DependencyExportCall::SerializedExtension => {
                self.dependency_arguments_omitting(arguments, abi, &omitted)?;
            }
            DependencyExportCall::SerializedClassifierAssociated { receiver } => {
                if !matches!(carrier(receiver)?, Some(ValType::Ref { .. })) {
                    return Err(
                        "a classifier-associated extension receiver without a reference carrier"
                            .into(),
                    );
                }
                self.dependency_arguments(arguments, abi)?;
            }
            DependencyExportCall::SingletonMember => {
                let effect = singleton.ok_or_else(|| {
                    "a receiver-erased dependency member without its singleton effect".to_owned()
                })?;
                if effect.evaluate_source() {
                    self.statement(dispatch_receiver.expect("validated singleton receiver"))?;
                }
                self.dependency_arguments_omitting(arguments, abi, &omitted)?;
            }
            DependencyExportCall::Member | DependencyExportCall::MemberExtension => {
                self.value(
                    dispatch_receiver.expect("validated member receiver"),
                    abi[0],
                )?;
                self.dependency_arguments_omitting(arguments, &abi[1..], &masked)?;
            }
            DependencyExportCall::SourceExtension {
                receiver_position, ..
            } => {
                self.dependency_arguments(
                    &arguments[..receiver_position],
                    &abi[..receiver_position],
                )?;
                self.value(
                    dispatch_receiver.expect("validated extension receiver"),
                    abi[receiver_position],
                )?;
                let values = receiver_position + 1;
                let omitted = omitted
                    .iter()
                    .map(|&position| position - values)
                    .collect::<Vec<_>>();
                self.dependency_arguments_omitting(
                    &arguments[receiver_position..],
                    &abi[values..],
                    &omitted,
                )?;
            }
            DependencyExportCall::SourceSingletonExtension {
                receiver,
                receiver_position,
            }
            | DependencyExportCall::ClassifierAssociated {
                receiver,
                receiver_position,
            } => {
                if !matches!(carrier(receiver)?, Some(ValType::Ref { .. }))
                    || !matches!(carrier(abi[receiver_position])?, Some(ValType::Ref { .. }))
                {
                    return Err("an unread extension receiver without a reference carrier".into());
                }
                self.dependency_arguments(
                    &arguments[..receiver_position],
                    &abi[..receiver_position],
                )?;
                if matches!(call, DependencyExportCall::SourceSingletonExtension { .. })
                    && unread.is_none_or(|effect| effect.evaluate_source())
                {
                    self.statement(
                        dispatch_receiver.expect("validated singleton extension receiver"),
                    )?;
                }
                self.code.ref_null(HeapType::None);
                self.dependency_arguments(
                    &arguments[receiver_position..],
                    &abi[receiver_position + 1..],
                )?;
            }
        }
        match default_entry {
            Some(entry) => {
                for mask in krusty::backend::default_arguments::omission_masks(
                    abi.len() - receiver_operands,
                    masked.iter().copied(),
                ) {
                    self.code.i32_const(mask as i32);
                }
                if let (Some(continuation), Some(continuation_ty)) =
                    (continuation_argument, continuation_abi)
                {
                    self.argument(continuation, continuation_ty)?;
                }
                self.code.call(entry);
            }
            None => {
                // An ordinary call to an overridable member runs the receiver's override.
                let dispatch = match call {
                    DependencyExportCall::Member | DependencyExportCall::MemberExtension => {
                        self.calls.external_dispatch(*target)
                    }
                    _ => None,
                };
                self.code.call(dispatch.unwrap_or(function));
            }
        }
        self.coerce_emitted_value(signature.result(), *ret)
    }

    /// `super.f(args)` of a method a dependency class declares, called directly through the entry
    /// its module exports under the selected declaration's identity: the receiver, then each
    /// operand at the carrier the declaration is exported with, and the result converted back to
    /// what the checked call takes.
    pub(super) fn dependency_super_call(
        &mut self,
        target: krusty::fir::ExternalCallableId,
        parameters: usize,
        ret: Ty,
        receiver: u32,
        arguments: &[u32],
    ) -> Result<(), Unsupported> {
        let function = self
            .calls
            .external(target)
            .ok_or_else(|| "a `super` call to a dependency member no module exports".to_owned())?;
        let signature = self
            .calls
            .signature(target)
            .ok_or_else(|| {
                "an exported dependency member without its declared signature".to_owned()
            })?
            .clone();
        let declared = signature.parameters();
        if parameters != arguments.len() || declared.len() != arguments.len() + 1 {
            return Err(
                "a `super` call whose operands disagree with the dependency member it selects"
                    .into(),
            );
        }
        self.value(receiver, declared[0])?;
        self.dependency_arguments(arguments, &declared[1..])?;
        self.code.call(function);
        self.coerce_emitted_value(signature.result(), ret)
    }

    /// The operands of `abi` in order: each supplied one evaluated, and a zero at each `omitted`
    /// position, whose default the declaration's default entry evaluates.
    fn dependency_arguments_omitting(
        &mut self,
        arguments: &[u32],
        abi: &[Ty],
        omitted: &[usize],
    ) -> Result<(), Unsupported> {
        if arguments.len() + omitted.len() != abi.len() {
            return Err(
                "a dependency export whose declared operand count disagrees with its call".into(),
            );
        }
        let mut supplied = arguments.iter();
        for (position, &parameter) in abi.iter().enumerate() {
            if omitted.contains(&position) {
                let carrier = super::parameter_carrier_of(parameter)?;
                super::absent_arguments::push_zero(&mut self.code, carrier);
            } else {
                let argument = supplied.next().expect("counted above");
                self.argument(*argument, parameter)?;
            }
        }
        Ok(())
    }

    fn dependency_arguments(&mut self, arguments: &[u32], abi: &[Ty]) -> Result<(), Unsupported> {
        if arguments.len() != abi.len() {
            return Err(
                "a dependency export whose declared operand count disagrees with its call".into(),
            );
        }
        for (&argument, &parameter) in arguments.iter().zip(abi) {
            self.argument(argument, parameter)?;
        }
        Ok(())
    }

    /// Another module's class, constructed through the entry its module exports under the
    /// selected constructor's identity; `None` when that module published none.
    pub(super) fn dependency_construction(
        &mut self,
        target: krusty::fir::ExternalCallableId,
        internal: krusty::types::TypeName,
        args: &[u32],
        omitted: OmittedArguments<'_>,
    ) -> Option<Result<(), Unsupported>> {
        if self.ir.class_id_by_name(internal).is_some() {
            return None;
        }
        let function = self.calls.external(target)?;
        // A construction leaving arguments out is the call of the default entry the constructor's
        // module exports, with a zero at each omitted operand and the omission masks after them.
        let default_entry = match omitted.ordinals.is_empty() {
            true => None,
            false => Some(self.calls.external_default(target)?),
        };
        Some((|| {
            let signature = match default_entry {
                Some(_) => self.calls.external_default_signature(target),
                None => self.calls.signature(target),
            }
            .ok_or("a dependency constructor without its declared signature")?
            .clone();
            // The ordinals number the source parameters, which follow the compiler's leading
            // operands; the masks number the source parameters alone.
            let prefix = omitted.prefix as usize;
            let omitted = omitted
                .ordinals
                .iter()
                .map(|&ordinal| ordinal as usize + prefix)
                .collect::<Vec<_>>();
            if signature.parameters().len() != args.len() + omitted.len() {
                return Err(
                    "a dependency construction whose operands disagree with its constructor"
                        .to_string(),
                );
            }
            self.dependency_arguments_omitting(args, signature.parameters(), &omitted)?;
            match default_entry {
                Some(entry) => {
                    for mask in krusty::backend::default_arguments::omission_masks(
                        signature.parameters().len() - prefix,
                        omitted.iter().map(|&position| position - prefix),
                    ) {
                        self.code.i32_const(mask as i32);
                    }
                    self.code.call(entry);
                }
                None => {
                    self.code.call(function);
                }
            }
            self.coerce_emitted_value(signature.result(), Ty::obj_name(internal))
        })())
    }
}

/// The arguments a construction leaves to their defaults: their source ordinals, which begin after
/// the `prefix` operands the compiler leads the constructor's frame with.
#[derive(Clone, Copy)]
pub(super) struct OmittedArguments<'a> {
    pub ordinals: &'a [u32],
    pub prefix: u32,
}
