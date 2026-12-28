//! Calling a member of an object whose exact class the function itself knows.
//!
//! A local bound to an [`IrExpr::Allocation`] holds an object of exactly that class, whatever type
//! the local was declared with. A call of an interface or open member on it can have only one
//! target: the member that class overrides it with. The checked override edges name that member,
//! so the call becomes a direct call of it, which a later expansion can splice into the caller.
//!
//! Only an edge whose implementation takes and answers the types the call was checked at is used,
//! so the direct call needs no bridge. Anything else keeps its dispatching call.

use super::{Callee, ExprId, FunId, IrExpr, IrFile};
use crate::fir::ResolvedFunctionOverrideTarget;
use crate::fx_hash::{HashMap, HashSet};

impl IrFile {
    /// Replace each member call on an object of a known allocated class by a direct call of the
    /// class's own override. Returns how many it replaced.
    pub fn call_members_of_allocated_locals(&mut self) -> usize {
        let suspend: HashSet<u32> = self.suspend_funs.iter().copied().collect();
        let mut replaced = 0;
        for function in 0..self.functions.len() {
            let Some(body) = self.functions[function].body else {
                continue;
            };
            if suspend.contains(&(function as u32)) {
                continue;
            }
            replaced += self.call_allocated_members_in(body);
        }
        replaced
    }

    fn call_allocated_members_in(&mut self, body: ExprId) -> usize {
        let locals = Locals::of(self, body);
        let mut rewrites = Vec::new();
        for &site in &locals.calls {
            let IrExpr::Call {
                callee,
                dispatch_receiver: Some(receiver),
                args,
            } = self.expr(site)
            else {
                continue;
            };
            let Callee::External { target, .. } = &**callee else {
                continue;
            };
            let Some(class) = locals.exact_class(self, *receiver, 0) else {
                continue;
            };
            let Some(function) = self.override_of(class, *target, args.len()) else {
                continue;
            };
            rewrites.push((site, function));
        }
        let replaced = rewrites.len();
        for (site, function) in rewrites {
            let IrExpr::Call {
                dispatch_receiver,
                args,
                ..
            } = self.expr(site).clone()
            else {
                continue;
            };
            self.exprs[site as usize] = IrExpr::Call {
                callee: Box::new(Callee::Local {
                    function,
                    type_arguments: Box::new([]),
                }),
                dispatch_receiver,
                args,
            };
        }
        replaced
    }

    /// The function `class` implements the dependency member `target` with, when the class's own
    /// override edge names it and the implementation takes and answers what the member's use
    /// was checked at.
    fn override_of(
        &self,
        class: super::ClassId,
        target: crate::fir::ExternalCallableId,
        argument_count: usize,
    ) -> Option<FunId> {
        let owner = self.classes[class as usize].fq_name;
        let mut found = None;
        for edge in self.function_overrides.get(&owner)? {
            if edge.overridden != ResolvedFunctionOverrideTarget::External(target) {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(edge);
        }
        let edge = found?;
        if edge.suspend
            || edge.implementation_parameters.len() != argument_count
            || edge.applied_parameters != edge.implementation_parameters
            || edge.applied_result != edge.implementation_result
        {
            return None;
        }
        let function = match (edge.implementation_function, edge.implementation) {
            (Some(function), _) => function,
            (None, ResolvedFunctionOverrideTarget::Module(callable)) => {
                *self.checked_callable_functions.get(&callable)?
            }
            (None, ResolvedFunctionOverrideTarget::External(_)) => return None,
        };
        let declaration = self.functions.get(function as usize)?;
        (declaration.dispatch_receiver.is_some() && declaration.params.len() == argument_count)
            .then_some(function)
    }
}

/// The locals of `body` that hold an object the body allocated: declared once, never assigned
/// again, and bound to an allocation beneath blocks that only produce it. Such a local is never null.
pub(super) fn allocated_slots(ir: &IrFile, body: ExprId) -> HashSet<u32> {
    let locals = Locals::of(ir, body);
    locals
        .inits
        .iter()
        .filter(|(_, &init)| locals.exact_class(ir, init, 0).is_some())
        .map(|(&slot, _)| slot)
        .collect()
}

/// What one walk over a body learns about its locals and member calls.
struct Locals {
    /// The initializer of each local declared once with one and never assigned again.
    inits: HashMap<u32, ExprId>,
    calls: Vec<ExprId>,
}

impl Locals {
    fn of(ir: &IrFile, body: ExprId) -> Locals {
        let mut declared: HashMap<u32, Option<ExprId>> = HashMap::default();
        let mut assigned = HashSet::default();
        let mut calls = Vec::new();
        let mut pending = vec![body];
        let mut seen = HashSet::default();
        while let Some(node) = pending.pop() {
            if !seen.insert(node) {
                continue;
            }
            match ir.expr(node) {
                IrExpr::Variable { index, init, .. } => {
                    let twice = declared.contains_key(index);
                    declared.insert(*index, if twice { None } else { *init });
                }
                IrExpr::SetValue { var, .. } => {
                    assigned.insert(*var);
                }
                IrExpr::Call {
                    callee,
                    dispatch_receiver: Some(_),
                    ..
                } if matches!(**callee, Callee::External { .. }) => calls.push(node),
                _ => {}
            }
            crate::ir::for_each_child(&ir.exprs, node, &mut |child| pending.push(child));
        }
        let inits = declared
            .into_iter()
            .filter_map(|(slot, init)| Some((slot, init?)))
            .filter(|(slot, _)| !assigned.contains(slot))
            .collect();
        calls.sort_unstable();
        Locals { inits, calls }
    }

    /// The class `value` is an object of, when it is an allocation or a read of a local that
    /// holds one, beneath blocks that only produce it.
    fn exact_class(&self, ir: &IrFile, value: ExprId, depth: u32) -> Option<super::ClassId> {
        if depth > 16 {
            return None;
        }
        match ir.expr(value) {
            IrExpr::Allocation { class } => Some(*class),
            IrExpr::Block {
                value: Some(value), ..
            } => self.exact_class(ir, *value, depth + 1),
            IrExpr::GetValue(slot) => self.exact_class(ir, *self.inits.get(slot)?, depth + 1),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::fir_lower::single_source_lowering::lower_single_source_with_jvm_stdlib;
    use crate::ir::{Callee, IrExpr, IrFile};

    const SOURCE: &str = "class It(private val n: Int) : Iterator<Int> {\n\
         private var i = 0\n\
         override fun hasNext(): Boolean = i < n\n\
         override fun next(): Int = i++\n\
         }\n\
         class Rng(private val n: Int) : Iterable<Int> {\n\
         override fun iterator(): Iterator<Int> = It(n)\n\
         }\n\
         fun sum(r: Rng): Long { var s = 0L; for (x in r) s += x; return s }\n\
         fun viaInterface(r: Iterable<Int>): Long { var s = 0L; for (x in r) s += x; return s }\n";

    fn expanded() -> IrFile {
        let mut ir = lower_single_source_with_jvm_stdlib(SOURCE, "ExactLocalCalls");
        crate::backend::local_properties::realize_with(
            &mut ir,
            crate::backend::local_properties::MemberAccess::Resolved,
        )
        .expect("realized property accesses");
        let none = vec![false; ir.classes.len()];
        ir.expand_known_calls(&none);
        ir
    }

    fn external_member_calls(ir: &IrFile, function: &str) -> usize {
        let index = ir
            .functions
            .iter()
            .position(|f| f.name == function)
            .unwrap();
        let mut count = 0;
        let mut pending = vec![ir.functions[index].body.unwrap()];
        while let Some(node) = pending.pop() {
            if matches!(ir.expr(node), IrExpr::Call { callee, dispatch_receiver: Some(_), .. }
                if matches!(**callee, Callee::External { .. }))
            {
                count += 1;
            }
            crate::ir::for_each_child(&ir.exprs, node, &mut |child| pending.push(child));
        }
        count
    }

    #[test]
    fn the_loop_over_an_iterator_made_in_the_function_calls_its_class_directly() {
        let mut ir = expanded();
        assert_eq!(external_member_calls(&ir, "sum"), 2);
        assert_eq!(ir.call_members_of_allocated_locals(), 2);
        assert_eq!(external_member_calls(&ir, "sum"), 0);
    }

    #[test]
    fn a_loop_over_an_unknown_iterable_keeps_its_calls() {
        let mut ir = expanded();
        let before = external_member_calls(&ir, "viaInterface");
        assert_eq!(before, 3);
        ir.call_members_of_allocated_locals();
        assert_eq!(external_member_calls(&ir, "viaInterface"), before);
    }
}
