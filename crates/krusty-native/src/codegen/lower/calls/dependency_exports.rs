//! Calls into a previously emitted dependency use its declaration-owned ABI, never the
//! specialized types of the current call. Checked instantiation validates operand roles first.

use super::super::implementor_dispatch::DependencyInterfaceMember;
use super::*;

impl BodyLowering<'_, '_, '_> {
    /// Whether the callable's declaring classifier is an annotation class. Its members are reached
    /// through the declaring module's exported accessors: an annotation has no implementor in
    /// source, so there is no interface table to look an override up in.
    fn owner_is_annotation(&self, realization: &krusty::backend::BackendCallableFact) -> bool {
        self.file
            .classifiers
            .classifier(realization.physical_owner)
            .is_some_and(|fact| fact.is_annotation())
    }

    /// An interface property without a concrete accessor export still dispatches through the
    /// exact property identity its declaring module and every implementor published. Runtime
    /// property operations have already had priority when this fallback is reached.
    pub(in super::super) fn dependency_interface_property(
        &mut self,
        operation: &IrCheckedOperation,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let access = self.file.callables.dependency_accessor(operation)?;
        let realization = access.callable;
        if !access.dispatches()
            || !realization.owner_is_interface
            || self.owner_is_annotation(realization)
            || !realization.is_member_function()
        {
            return None;
        }
        let identity = realization.dependency_callable.as_ref()?;
        Some((|| {
            // These properties may also be implemented by runtime-owned values. An unhandled
            // runtime operation must decline rather than send those values to source-only stubs.
            if !realization.builtin_implementations.is_empty() {
                return Err(
                    "an interface property with an unmodeled builtin implementation".into(),
                );
            }
            let callee = access.callee().map_err(Unsupported::from)?;
            let Callee::External { params, ret, .. } = &callee else {
                unreachable!("a frozen dependency accessor is an external call")
            };
            // The stub takes the declaration's own frame whatever types the access applies: an
            // applied primitive or value class crosses into the declared (erased) operand and
            // the declared result back into the applied one, as it does for a member function.
            let declared_params = realization
                .declared_params
                .as_deref()
                .unwrap_or(&realization.params);
            let declared_ret = realization.declared_ret.unwrap_or(realization.ret);
            if access.arguments.len() != params.len() {
                return Err("an interface property with an invalid accessor operand count".into());
            }
            let receiver = access
                .receiver
                .ok_or("an interface property without its receiver")?;
            // A property's getter and setter use the property's canonical identity and distinct
            // roles, exactly as the declaring interface and its implementations publish them.
            let member = krusty::backend::interface_identity::property_member_identity(
                identity,
                access.writes(),
            )
            .ok_or("a dependency interface property without an accessor identity")?;
            let name: &str = if access.writes() {
                &realization.name
            } else {
                &access.property.name
            };
            let signature = super::super::super::super::intrinsics::FunctionSignature::new(
                super::super::super::super::intrinsics::DeclarationOwner::callable(
                    realization.physical_owner,
                    realization.declaration_owner,
                ),
                name,
                declared_params,
                declared_ret,
            );
            let accessor = if access.writes() {
                DependencyInterfaceMember::Function(signature)
            } else {
                DependencyInterfaceMember::Getter(signature)
            };
            self.dependency_interface_stub(
                member,
                accessor,
                receiver,
                access.arguments,
                params,
                *ret,
            )
        })())
    }

    /// A selected property's exact accessor export owns the access before target storage helpers.
    /// No accessor spelling, overload reconstruction, or second evaluation of operands is needed.
    pub(in super::super) fn emitted_dependency_property(
        &mut self,
        site: u32,
        operation: &IrCheckedOperation,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let access = self.file.callables.dependency_accessor(operation)?;
        let realization = access.callable;
        let callee = access.callee();
        if access.dispatches() {
            let property_target = match operation {
                IrCheckedOperation::ExternalPropertyRead { target, .. }
                | IrCheckedOperation::ExternalPropertyWrite { target, .. } => *target,
                _ => return Some(Err(declined!("a checked dependency property operation"))),
            };
            let Some(property) = self.file.callables.property(property_target) else {
                return Some(Err(declined!("a selected dependency property identity")));
            };
            if let (Some(receiver), false) = (access.receiver, access.writes()) {
                if let Some(result) = self.inherited_collection_property(
                    realization,
                    &property.name,
                    receiver,
                    property.result,
                ) {
                    return Some(result);
                }
            }
            let key = if access.writes() {
                super::PlanKey::DependencySetter(property.getter)
            } else {
                super::PlanKey::DependencyGetter(property.getter)
            };
            if let Some(result) = self.published_dependency_member_call(
                super::super::dispatch::PublishedDependencyCall {
                    site,
                    target: access.target,
                    key,
                    slot_identity: property.getter,
                    fact: realization.clone(),
                    callee: callee.clone(),
                    receiver: access.receiver,
                    args: access.arguments,
                },
            ) {
                return Some(result);
            }
        }
        // A call through a dependency interface's property accessor is virtual: the receiver's
        // class may override it, even when the receiver is typed by a subinterface or lives in
        // another unit. The exported default body is what a class that inherits the default
        // reaches from its dispatch record, so a virtual access never enters it directly.
        if access.dispatches()
            && access.receiver.is_some()
            && super::is_virtual_interface_member(realization)
            && !self.owner_is_annotation(realization)
        {
            return None;
        }
        let identity = realization.dependency_callable.as_ref()?;
        let export = self.file.dependency_symbols.get(identity)?;
        Some((|| {
            let callee = callee.map_err(Unsupported::from)?;
            let selected = ExportedDeclaration {
                realization,
                export,
            };
            self.emitted_dependency_call(
                site,
                selected,
                selected,
                &callee,
                access.receiver,
                access.arguments,
            )
        })())
    }

    pub(super) fn emitted_dependency_call(
        &mut self,
        site: u32,
        selected: ExportedDeclaration<'_>,
        provider: ExportedDeclaration<'_>,
        callee: &Callee,
        dispatch_receiver: Option<u32>,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let ExportedDeclaration {
            realization,
            export,
        } = selected;
        let semantic_callee = self
            .file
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
            params,
            ret,
            defaults,
            ..
        } = callee
        else {
            return Err("an emitted dependency call without a checked external identity".into());
        };
        if let Some(source) = self.file.ir.suspend_call_declarations.get(&site) {
            let logical_result =
                self.file
                    .ir
                    .suspend_calls
                    .get(&site)
                    .copied()
                    .ok_or_else(|| {
                        Unsupported::from("a CPS dependency call without a logical result")
                    })?;
            krusty::backend::authenticate_dependency_coroutine_call(
                source,
                callee,
                logical_result,
                &export.signature,
            )
            .map_err(Unsupported::from)?;
            if !defaults.is_empty() {
                krusty::backend::authenticate_dependency_coroutine_call(
                    source,
                    callee,
                    logical_result,
                    &provider.export.signature,
                )
                .map_err(Unsupported::from)?;
            }
        }
        if args.len() + defaults.len() != params.len() {
            return Err(
                "a dependency call whose operands disagree with its checked parameters".into(),
            );
        }
        let instantiated =
            krusty::backend::instantiate_dependency_signature(realization, semantic_callee)
                .map_err(Unsupported::from)?;
        if realization
            .generic_sig
            .as_ref()
            .is_some_and(|signature| !signature.formals.is_empty())
            && instantiated.result != *semantic_ret
        {
            return Err("a dependency generic result disagrees with its checked call".into());
        }
        let unread_receiver = export
            .singleton_extension_receiver
            .map(|receiver| receiver.semantic_type());
        let selected_singleton = self.file.callables.singleton_dispatch(site);
        let receiver_is_exact_singleton = dispatch_receiver.is_some_and(|receiver| {
            if realization.is_member_function() {
                selected_singleton
                    .zip(export.singleton_member_receiver)
                    .is_some_and(|(selected, effect)| selected.classifier == effect.classifier())
            } else {
                unread_receiver.is_some_and(|expected| {
                    krusty::backend::authenticated_singleton_receiver(
                        Some(receiver),
                        selected_singleton.map(|dispatch| dispatch.classifier),
                        expected,
                    )
                })
            }
        });
        let call = DependencyCallShape {
            is_top_level_function: realization.is_top_level_function(),
            is_extension: realization.is_extension(),
            source_receiver: instantiated.receiver,
            context_count: realization.context_count,
            emitted_params: &instantiated.parameters,
            call_params: semantic_params,
            extension_receiver_parameter: *semantic_extension_receiver_parameter,
            has_dispatch_receiver: dispatch_receiver.is_some(),
            unread_receiver,
            companion_receiver_position: realization.exported_companion_receiver_position(
                unread_receiver.is_some(),
                export.signature.parameters().len(),
                params.len(),
            ),
            member_receiver: export
                .member_receiver
                .map(|receiver| receiver.semantic_type()),
            receiver_is_exact_singleton: receiver_is_exact_singleton
                && export.singleton_member_receiver.is_some(),
        }
        .authenticate()
        .map_err(Unsupported::from)?;
        // A call leaving arguments out goes through the default provider's entry, so its operands
        // and result take that declaration's own ABI: an override's can differ from the inherited
        // declaration's when the class it inherits from is generic.
        let abi_export = if defaults.is_empty() {
            export
        } else {
            provider.export
        };
        let coroutine = abi_export.signature.has_coroutine_abi();
        if abi_export.signature.parameters().len() != export.signature.parameters().len() {
            return Err(
                "an inherited default provider whose operands disagree with its override".into(),
            );
        }
        let declared = abi_export.signature.parameters();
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
        // The operands the call supplies, at their declared positions. Only a value parameter
        // whose declaration owns a default is omitted, so it follows the contexts and receiver.
        let omitted = call
            .omitted_operands(
                defaults,
                krusty::backend::DeclaredOperandRoles {
                    context_count: realization.context_count,
                    defaults: provider
                        .realization
                        .klib_body_parameter_defaults
                        .map(|defaults| defaults.as_slice()),
                    declared: declared.len(),
                    coroutine,
                },
            )
            .map_err(Unsupported::from)?;
        let supplied = declared
            .iter()
            .enumerate()
            .filter(|(position, _)| !omitted.contains(position))
            .map(|(_, ty)| *ty)
            .collect::<Vec<_>>();
        let abi = supplied.as_slice();
        let arguments = match call {
            DependencyExportCall::TopLevel | DependencyExportCall::SerializedExtension => {
                self.arguments(args, abi)?
            }
            DependencyExportCall::SingletonMember => {
                let receiver = dispatch_receiver.expect("validated singleton member receiver");
                let effect = export.singleton_member_receiver.ok_or_else(|| {
                    declined!("a receiver-erased dependency member without its singleton effect")
                })?;
                if effect.evaluate_source() {
                    self.statement(receiver)?;
                    if self.terminated {
                        return Ok(None);
                    }
                }
                self.arguments(args, abi)?
            }
            DependencyExportCall::Member | DependencyExportCall::MemberExtension => {
                let receiver = dispatch_receiver.expect("validated dependency member receiver");
                let receiver = self
                    .coerce(receiver, abi[0])?
                    .ok_or_else(|| declined!("a `Unit` dependency member receiver"))?;
                if self.terminated {
                    return Ok(None);
                }
                let mut arguments = vec![receiver];
                arguments.extend(self.arguments(args, &abi[1..])?);
                arguments
            }
            DependencyExportCall::SerializedClassifierAssociated { receiver } => {
                if self.carrier(receiver) != Carrier::Ref {
                    return Err(declined!(
                        "a classifier-associated extension receiver without a reference carrier"
                    ));
                }
                self.arguments(args, abi)?
            }
            DependencyExportCall::SourceExtension {
                receiver_position, ..
            } => {
                let receiver = dispatch_receiver.expect("validated source extension receiver");
                let mut arguments =
                    self.arguments(&args[..receiver_position], &abi[..receiver_position])?;
                if self.terminated {
                    return Ok(None);
                }
                let receiver = self
                    .coerce(receiver, abi[receiver_position])?
                    .ok_or_else(|| declined!("a `Unit` dependency receiver"))?;
                if self.terminated {
                    return Ok(None);
                }
                arguments.push(receiver);
                arguments.extend(
                    self.arguments(&args[receiver_position..], &abi[receiver_position + 1..])?,
                );
                arguments
            }
            DependencyExportCall::SourceSingletonExtension {
                receiver,
                receiver_position,
            } => {
                if self.carrier(receiver) != Carrier::Ref
                    || self.carrier(abi[receiver_position]) != Carrier::Ref
                {
                    return Err(declined!(
                        "an unread singleton extension receiver without a reference carrier"
                    ));
                }
                let mut arguments =
                    self.arguments(&args[..receiver_position], &abi[..receiver_position])?;
                if self.terminated {
                    return Ok(None);
                }
                if export
                    .singleton_extension_receiver
                    .is_none_or(|effect| effect.evaluate_source())
                {
                    let source = dispatch_receiver.expect("validated singleton extension receiver");
                    // Unread is not inert: initialization effects require their separate proof.
                    let _ = self.coerce(source, receiver)?;
                    if self.terminated {
                        return Ok(None);
                    }
                }
                arguments.push(self.builder.ins().iconst(types::I64, 0));
                arguments.extend(
                    self.arguments(&args[receiver_position..], &abi[receiver_position + 1..])?,
                );
                arguments
            }
            DependencyExportCall::ClassifierAssociated {
                receiver,
                receiver_position,
            } => {
                if self.carrier(receiver) != Carrier::Ref
                    || self.carrier(abi[receiver_position]) != Carrier::Ref
                {
                    return Err(declined!(
                        "a classifier-associated extension receiver without a reference carrier"
                    ));
                }
                let mut arguments =
                    self.arguments(&args[..receiver_position], &abi[..receiver_position])?;
                if self.terminated {
                    return Ok(None);
                }
                arguments.push(self.builder.ins().iconst(types::I64, 0));
                arguments.extend(
                    self.arguments(&args[receiver_position..], &abi[receiver_position + 1..])?,
                );
                arguments
            }
        };
        if self.terminated {
            return Ok(None);
        }
        let (symbol, signature, arguments) = match &provider.export.default_entry {
            Some(entry) if !omitted.is_empty() => {
                // A zero in each omitted slot and its bit in the mask; the entry evaluates the
                // marked defaults in the declaring module, in declaration order.
                let mut supplied = arguments.into_iter();
                // A member's receiver leads the operands and a suspend declaration's continuation
                // ends them; the masks number the parameters between.
                // A forwarder's entry numbers its receiver among the masked operands.
                let receiver_operands = match provider.export.forwards_receiver {
                    true => 0,
                    false => call.unmasked_receiver_operands(),
                };
                let parameters = declared.len() - receiver_operands - usize::from(coroutine);
                let masks = krusty::backend::default_arguments::omission_masks(
                    parameters,
                    omitted.iter().map(|&position| position - receiver_operands),
                );
                let mut values = Vec::with_capacity(declared.len());
                for (position, ty) in declared.iter().enumerate() {
                    if omitted.contains(&position) {
                        values.push(self.zero_of(*ty));
                    } else {
                        values.push(supplied.next().expect("one value per supplied operand"));
                    }
                }
                let masks = masks
                    .into_iter()
                    .map(|mask| {
                        self.builder
                            .ins()
                            .iconst(types::I32, i64::from(mask as i32))
                    })
                    .collect::<Vec<_>>();
                let operands =
                    krusty::backend::default_arguments::entry_frame(&values, coroutine, masks);
                let signature = krusty::backend::default_arguments::entry_frame(
                    declared,
                    coroutine,
                    std::iter::repeat_n(
                        Ty::Int,
                        krusty::backend::default_arguments::mask_words(parameters),
                    ),
                );
                (entry.as_str(), signature, operands)
            }
            // An ordinary call to an overridable member runs the receiver's override.
            _ => (
                match call {
                    DependencyExportCall::Member | DependencyExportCall::MemberExtension => {
                        export.dispatch_entry.as_deref()
                    }
                    _ => None,
                }
                .unwrap_or(export.symbol.as_str()),
                declared.to_vec(),
                arguments,
            ),
        };
        let id = self
            .file
            .import(symbol, &signature, abi_export.signature.result())?;
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        match self.builder.inst_results(call).first().copied() {
            Some(value) => self.convert(value, Some(abi_export.signature.result()), *ret),
            None => Ok(None),
        }
    }

    /// Another module's class, constructed through the entry its module exports under the
    /// selected constructor's identity, or through that constructor's default-argument entry when
    /// the construction leaves arguments out; `None` when that module published none.
    pub(in super::super) fn dependency_construction(
        &mut self,
        target: krusty::fir::ExternalCallableId,
        internal: krusty::types::TypeName,
        args: &[u32],
        defaults: &[u32],
        default_prefix_count: u32,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        if self.file.lays_out_class(internal) {
            return None;
        }
        let identity = self
            .file
            .callables
            .callable(target)?
            .dependency_callable
            .as_ref()?;
        let export = self.file.dependency_symbols.get(identity)?;
        let entry = match defaults.is_empty() {
            true => None,
            false => Some(export.default_entry.as_deref()?),
        };
        Some((|| {
            let parameters = export.signature.parameters().to_vec();
            let result = export.signature.result();
            if parameters.len() != args.len() + defaults.len() {
                return Err(
                    "a dependency construction whose operands disagree with its constructor".into(),
                );
            }
            // The ordinals number the source parameters, which follow the compiler's leading
            // operands; the masks number the source parameters alone.
            let prefix = default_prefix_count as usize;
            let omitted = defaults
                .iter()
                .map(|&ordinal| ordinal as usize + prefix)
                .collect::<Vec<_>>();
            let supplied = parameters
                .iter()
                .enumerate()
                .filter(|(position, _)| !omitted.contains(position))
                .map(|(_, ty)| *ty)
                .collect::<Vec<_>>();
            let arguments = self.arguments(args, &supplied)?;
            if self.terminated {
                return Ok(None);
            }
            let (symbol, signature, arguments) = match entry {
                Some(entry) => {
                    // A zero in each omitted slot and its bit in the mask; the entry evaluates
                    // the marked defaults in the declaring module, in declaration order.
                    let mut supplied = arguments.into_iter();
                    let mut operands = Vec::new();
                    for (position, ty) in parameters.iter().enumerate() {
                        if omitted.contains(&position) {
                            operands.push(self.zero_of(*ty));
                        } else {
                            operands.push(supplied.next().expect("one value per supplied operand"));
                        }
                    }
                    for mask in krusty::backend::default_arguments::omission_masks(
                        parameters.len() - prefix,
                        omitted.iter().map(|&position| position - prefix),
                    ) {
                        operands.push(
                            self.builder
                                .ins()
                                .iconst(types::I32, i64::from(mask as i32)),
                        );
                    }
                    let mut signature = parameters.clone();
                    signature.extend(std::iter::repeat_n(
                        Ty::Int,
                        krusty::backend::default_arguments::mask_words(parameters.len() - prefix),
                    ));
                    (entry, signature, operands)
                }
                None => (export.symbol.as_str(), parameters.clone(), arguments),
            };
            let id = self.file.import(symbol, &signature, result)?;
            let func_ref = self.func_ref(id);
            let call = self.emit_call(func_ref, &arguments)?;
            match self.builder.inst_results(call).first().copied() {
                Some(value) => self.convert(value, Some(result), Ty::obj_name(internal)),
                None => Err("a dependency constructor answering nothing".into()),
            }
        })())
    }
}
