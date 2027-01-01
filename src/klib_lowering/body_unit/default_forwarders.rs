//! A call of a dependency member that leaves arguments to their defaults, realized the way
//! kotlinc-native realizes it: the caller's module builds the member's default-argument entry from
//! the defaults the library's KLIB declares. An interface member, with a body or without one, exports
//! no entry of its own, so the unit declares a static forwarder that takes the member's dispatch
//! receiver as its first parameter and calls the member through it. The shared default-argument
//! lowering builds the forwarder's entry, which fills the omitted arguments and calls it. A call
//! that supplies every argument never reaches a forwarder.

use super::pending_bodies::PendingBody;
use super::*;
use crate::ir::IrExpr;

impl<'s> Linker<'_, 's> {
    /// The forwarder of the dependency member `callee`, which `linked` calls, when the
    /// member declares a default a call may leave out; `None` for any other call.
    pub(super) fn default_forwarder_of(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
        linked: &LinkedCallee,
    ) -> Result<Option<FunId>, KlibBodyDeclineReason> {
        if !matches!(linked.callee, Callee::External { .. })
            || linked.receiver.is_none()
            || !linked.parameter_defaults.contains(&true)
        {
            return Ok(None);
        }
        let identity = self.callee_identity(callee)?;
        let (arena, declaration) = self
            .sources
            .bodies
            .function(&identity)
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        if let Some(&function) = self.default_forwarders.get(&identity) {
            return Ok(Some(function));
        }
        let root = self.root.filter(|root| &identity == root.identity());
        let selected = selected_callables(root.as_ref(), self.sources.callees, &identity, callee)?;
        // A member with a body is reached through dispatch like a bodyless one: the forwarder
        // fills the omitted defaults and calls the member virtually, so an override wins over
        // the interface's own body, as it does for kotlinc's default entry. Such a member is
        // called, not emitted, so no emitted-external record backs it.
        let purpose = match self.sources.externals.get(&identity).copied() {
            Some(emitted) => self.external_header_purpose(
                &identity,
                emitted,
                arena,
                declaration,
                selected.is_none(),
            ),
            None if declaration.body.is_some() => HeaderPurpose::External,
            None => return Ok(None),
        };
        let selected = selected_callable_for_header_purpose(
            selected,
            purpose,
            arena,
            declaration,
            Some(self.sources.bodies),
        )?;
        let (header, _) = self.outside_member_header(selected, purpose, arena, declaration)?;
        let Some(header) = header.with_receiver_parameter() else {
            return Ok(None);
        };
        let function = declare_function(ir, &header);
        // A generic member's forwarder declares the member's type parameters, which the calls of
        // the forwarder pass.
        if !declaration.type_parameters.is_empty() {
            super::super::function_lowering::sign_type_parameters(
                ir,
                function,
                declaration,
                &header,
                selected,
                &mut |name| {
                    self.bound_is_interface(&identity.module, header.type_parameters(), name)
                },
            )?;
        }
        ir.facts_mut(function).forwards_receiver = true;
        let ret = header.ret();
        let mut operands = header
            .params()
            .iter()
            .enumerate()
            .map(|(slot, &ty)| {
                let read = ir.add_expr(IrExpr::GetValue(
                    u32::try_from(slot).expect("a parameter list fits u32"),
                ));
                ir.set_logical_type(read, ty);
                read
            })
            .collect::<Vec<_>>();
        let receiver = operands.remove(0);
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(linked.callee.clone()),
            dispatch_receiver: Some(receiver),
            args: operands,
        });
        ir.set_logical_type(call, ret);
        // A suspend member's forwarder suspends at the call, whose source result is the member's.
        if matches!(&linked.callee, Callee::External { target, .. } if self.is_suspend_callable(*target))
        {
            ir.suspend_calls.insert(call, ret);
        }
        // A body returns its result explicitly; a `Unit` one ends after the call.
        let last = match ret {
            Ty::Unit => call,
            _ => ir.add_expr(IrExpr::Return(Some(call))),
        };
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![last],
            value: None,
        });
        ir.functions[function as usize].body = Some(body);
        self.pending.push_back(PendingBody {
            identity: identity.clone(),
            arena,
            symbol: &declaration.base.symbol,
            statements: &[],
            header,
            function,
            initialization: None,
            value_member: None,
            local_body: None,
            static_initialization: None,
            constructor_instance: None,
            abstract_slot: true,
        });
        self.default_forwarders.insert(identity, function);
        Ok(Some(function))
    }
}

impl DependencyBodyUnit {
    /// Declare the forwarder of the bodyless member `identity`, which fills the defaults a call of
    /// the member leaves out and dispatches to it, with the member's receiver as its first
    /// parameter. `None` when the member declares no default a call may leave out.
    pub(crate) fn lower_default_forwarder<'a>(
        &mut self,
        identity: &KlibDependencyCallable,
        bodies: &'a KlibDeclarationBodies,
        callees: &'a KlibCalleeFacts<'a>,
        intrinsics: &'a KlibIntrinsicFacts,
        externals: &'a HashMap<KlibDependencyCallable, EmittedDependencyCallable>,
        declarations: &'a dyn crate::symbol_source::SymbolSource,
    ) -> Result<Option<FunId>, KlibBodyDecline> {
        let KlibDeclarationSignature::Public(signature) = &identity.declaration else {
            return Ok(None);
        };
        let checkpoint = UnitCheckpoint::of(self);
        let lowered = self.lower_seeded(
            None,
            identity,
            Sources {
                bodies,
                callees,
                intrinsics,
                externals,
                declarations,
            },
            |linker, ir| {
                let linked = linker.link(ir, signature)?;
                linker.default_forwarder_of(ir, signature, &linked)
            },
        );
        lowered.inspect_err(|_| checkpoint.restore(self))
    }
}
