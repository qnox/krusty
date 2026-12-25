//! A call of a dependency member that leaves arguments to their defaults, realized the way
//! kotlinc-native realizes it: the caller's module builds the member's default-argument entry from
//! the defaults the library's KLIB declares. A bodyless member (an interface function) exports no
//! entry of its own, so the unit declares a static forwarder that takes the member's dispatch
//! receiver as its first parameter and calls the member through it. The shared default-argument
//! lowering builds the forwarder's entry, which fills the omitted arguments and calls it. A call
//! that supplies every argument, and a member with a body, never reach a forwarder.

use super::pending_bodies::PendingBody;
use super::*;
use crate::ir::IrExpr;

impl<'s> Linker<'_, 's> {
    /// The forwarder of the bodyless dependency member `callee`, which `linked` calls, when the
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
        if declaration.body.is_some() {
            return Ok(None);
        }
        if let Some(&function) = self.default_forwarders.get(&identity) {
            return Ok(Some(function));
        }
        let Some(&emitted) = self.sources.externals.get(&identity) else {
            return Ok(None);
        };
        let root = self.root.filter(|root| &identity == root.identity());
        let selected = selected_callables(root.as_ref(), self.sources.callees, &identity, callee)?;
        let purpose = self.external_header_purpose(
            &identity,
            emitted,
            arena,
            declaration,
            selected.is_none(),
        );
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
        // The forwarder declares the type parameters of the member it forwards to, which a call of
        // it binds as it binds the member's own.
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

/// The position of `declaration`'s vararg parameter among the parameters its lowered function
/// declares, in the order [`parameter_defaults`] lists them.
pub(super) fn parameter_vararg(declaration: &KlibIrFunction) -> Option<usize> {
    declaration
        .context_parameters
        .iter()
        .chain(&declaration.extension_receiver)
        .chain(&declaration.regular_parameters)
        .position(|parameter| parameter.vararg_element_type.is_some())
}

/// Whether each value parameter of `declaration`, in the order its lowered function declares
/// them, has a serialized default a call may leave it to.
pub(super) fn parameter_defaults(declaration: &KlibIrFunction) -> Vec<bool> {
    declaration
        .context_parameters
        .iter()
        .chain(&declaration.extension_receiver)
        .chain(&declaration.regular_parameters)
        .map(|parameter| parameter.default_value.is_some())
        .collect()
}
