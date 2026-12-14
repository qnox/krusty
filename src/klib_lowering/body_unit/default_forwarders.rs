//! A call of a dependency member that leaves arguments to their defaults, realized the way
//! kotlinc-native realizes it: the caller's module builds the member's default-argument entry from
//! the defaults the library's KLIB declares. A bodyless member (an interface function) exports no
//! entry of its own, so the unit declares a static forwarder that takes the member's dispatch
//! receiver as its first parameter and calls the member through it. The shared default-argument
//! lowering builds the forwarder's entry, which fills the omitted arguments and calls it.

use super::pending_bodies::PendingBody;
use super::*;
use crate::ir::IrExpr;

impl<'s> Linker<'_, 's> {
    /// `linked`, a call of a dependency member realized outside the unit, as a call of the
    /// forwarder of that member when the member declares a default a call may leave out.
    pub(super) fn with_default_forwarder(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
        (selected, purpose): (Option<KlibBodyCallable<'s>>, HeaderPurpose),
        (arena, declaration): (&'s KlibIrArena, &'s KlibIrFunction),
        linked: LinkedCallee,
    ) -> Result<LinkedCallee, KlibBodyDeclineReason> {
        if !matches!(linked.callee, Callee::External { .. })
            || linked.receiver.is_none()
            || !linked.parameter_defaults.contains(&true)
        {
            return Ok(linked);
        }
        let function = match self.default_forwarders.get(identity) {
            Some(&function) => function,
            None => {
                let (header, _) =
                    self.outside_member_header(selected, purpose, arena, declaration)?;
                let Some(header) = header.with_receiver_parameter() else {
                    return Ok(linked);
                };
                let function = declare_function(ir, &header);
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
                self.default_forwarders.insert(identity.clone(), function);
                function
            }
        };
        Ok(LinkedCallee {
            callee: Callee::Local(function),
            ..linked
        })
    }
}
