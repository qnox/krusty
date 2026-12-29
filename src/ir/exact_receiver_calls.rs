//! Calling a class's own member where the receiver is known to be an instance of exactly it.
//!
//! An expanded library body calls a supertype's member on a value it knows only by its bound:
//! `Comparable.compareTo` on the result of a selector. Where the receiver is declared a class
//! nothing extends, the member that runs is the one that class overrides the supertype's with,
//! which the member hierarchy's override edges name. The call is made of that member, so a
//! target calls it as it calls any member of the class, with no dispatch through the supertype
//! and no box for a value class.
//!
//! The override is a checked fact ([`crate::fir::ExternalMemberFacts`]); this pass only replaces
//! the call's declaration, and only where every argument already holds the override's parameter
//! type beneath the widening the supertype's parameter asked for.

use super::held_types::admits_no_subclass;
use super::{Callee, ExprId, IrExpr, IrFile};
use crate::fir::ClassMemberOverride;
use crate::types::TypeName;

impl IrFile {
    /// Replace each call of a dependency supertype's member on a receiver declared a class
    /// `exact` says nothing extends by a call of the member the checker recorded that the class
    /// overrides it with.
    pub fn call_members_of_exact_receivers(&mut self, exact: &dyn Fn(TypeName) -> bool) {
        for call in 0..self.exprs.len() as ExprId {
            let Some((member, arguments)) = self.exact_member_of(call, exact) else {
                continue;
            };
            for (&argument, &parameter) in arguments.iter().zip(&member.params) {
                self.store_unwidened(argument, parameter);
            }
            let IrExpr::Call { callee, .. } = &mut self.exprs[call as usize] else {
                continue;
            };
            let Callee::External { target, params, .. } = &mut **callee else {
                continue;
            };
            *target = member.function;
            *params = member.params.into_vec();
        }
    }

    /// The member `call` runs and its arguments, when `call` is a plain call of a dependency
    /// member on a receiver of an exact class whose override takes what the arguments hold.
    fn exact_member_of(
        &self,
        call: ExprId,
        exact: &dyn Fn(TypeName) -> bool,
    ) -> Option<(ClassMemberOverride, Vec<ExprId>)> {
        let IrExpr::Call {
            callee,
            dispatch_receiver: Some(receiver),
            args,
        } = self.expr(call)
        else {
            return None;
        };
        let Callee::External {
            target,
            default_provider: None,
            ret,
            substitutions,
            defaults,
            extension_receiver_parameter: None,
            delegated_forwarder: None,
            ..
        } = &**callee
        else {
            return None;
        };
        if !substitutions.is_empty() || !defaults.is_empty() {
            return None;
        }
        let class = self.checked_type(*receiver)?;
        if !admits_no_subclass(class, exact) {
            return None;
        }
        let member = self
            .external_member_facts
            .class_override(*target, class.obj_internal()?)?;
        if member.ret != *ret || member.params.len() != args.len() {
            return None;
        }
        let holds_parameters = args
            .iter()
            .zip(&member.params)
            .all(|(&argument, parameter)| {
                self.checked_type(self.beneath_widenings(argument)) == Some(*parameter)
            });
        holds_parameters.then(|| (member.clone(), args.clone()))
    }
}
