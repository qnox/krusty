//! Inlining of tiny leaf functions into the callers of the same compilation unit.
//!
//! A property getter, a value-class accessor or a constant function compiles to a handful of
//! instructions behind a full call: the frame is set up and torn down for a single load. A function
//! whose lowered body has no call, no data address and no frame object of its own is a leaf, and
//! Cranelift's inliner can paste its body at every direct call of it. The callers must be lowered
//! after the leaves, which [`first_lowered`] arranges, and a call to a function outside the unit, or
//! to one that is not a leaf, stays a call.

use cranelift_codegen::inline::{Inline, InlineCommand};
use cranelift_codegen::ir::{ExternalName, FuncRef, Function, Inst, Opcode, Value};
use cranelift_codegen::Context;
use cranelift_module::FuncId;
use krusty::fx_hash::HashMap;
use krusty::ir::{ExprId, IrFile};
use std::borrow::Cow;

/// How many instructions a leaf may have to be worth pasting at each of its callers.
const LEAF_INSTRUCTIONS: usize = 12;

/// Past this many expression nodes, bodies are lowered in their own order after the shorter ones.
const ORDERED_NODES: usize = 48;

/// The lowered bodies of the leaves of one unit, by function.
#[derive(Default)]
pub(super) struct LeafBodies {
    bodies: HashMap<FuncId, Function>,
}

impl LeafBodies {
    /// Keep `function`, the lowered body of `id`, when it is a leaf.
    pub(super) fn remember(&mut self, id: FuncId, function: &Function) {
        if is_leaf(function) {
            self.bodies.insert(id, function.clone());
        }
    }

    /// Paste the body of each leaf called directly from `context`'s function.
    pub(super) fn inline_into(&self, context: &mut Context) -> Result<(), String> {
        if self.bodies.is_empty() || !calls_a_leaf(&context.func, &self.bodies) {
            return Ok(());
        }
        context
            .inline(Leaves {
                bodies: &self.bodies,
            })
            .map(drop)
            .map_err(|error| format!("inlining a leaf function ({error:?})"))
    }
}

/// The function a direct call names, when it is one this module declared.
pub(super) fn callee_id(caller: &Function, callee: FuncRef) -> Option<FuncId> {
    let ExternalName::User(name) = caller.dfg.ext_funcs[callee].name else {
        return None;
    };
    let user = &caller.params.user_named_funcs()[name];
    // `cranelift-module` names a declared function in namespace 0 by its id.
    (user.namespace == 0).then(|| FuncId::from_u32(user.index))
}

fn calls_a_leaf(caller: &Function, bodies: &HashMap<FuncId, Function>) -> bool {
    caller.dfg.ext_funcs.iter().any(|(reference, _)| {
        callee_id(caller, reference).is_some_and(|id| bodies.contains_key(&id))
    })
}

/// A function with no call, no frame object, no data address and no constant pool entry, which is
/// short enough that its copy costs less than the call it replaces.
fn is_leaf(function: &Function) -> bool {
    if !function.stencil.dfg.ext_funcs.is_empty()
        || !function.stencil.global_values.is_empty()
        || !function.stencil.sized_stack_slots.is_empty()
        || !function.stencil.dynamic_stack_slots.is_empty()
        || !function.stencil.dfg.jump_tables.is_empty()
        || function.stencil.dfg.constants.len() != 0
    {
        return false;
    }
    let mut instructions = 0;
    for block in function.layout.blocks() {
        for inst in function.layout.block_insts(block) {
            instructions += 1;
            if instructions > LEAF_INSTRUCTIONS || function.dfg.insts[inst].opcode().is_call() {
                return false;
            }
        }
    }
    instructions > 0
}

struct Leaves<'a> {
    bodies: &'a HashMap<FuncId, Function>,
}

impl Inline for Leaves<'_> {
    fn inline(
        &mut self,
        caller: &Function,
        _call_inst: Inst,
        call_opcode: Opcode,
        callee: FuncRef,
        _call_args: &[Value],
    ) -> InlineCommand<'_> {
        if call_opcode != Opcode::Call {
            return InlineCommand::KeepCall;
        }
        match callee_id(caller, callee).and_then(|id| self.bodies.get(&id)) {
            Some(body) => InlineCommand::Inline {
                callee: Cow::Borrowed(body),
                visit_callee: false,
            },
            None => InlineCommand::KeepCall,
        }
    }
}

/// The functions of `ir` in the order they are lowered: the shorter a body, the earlier, since a
/// leaf is short and its callers are not, and functions of the same size in their own order.
pub(super) fn first_lowered(ir: &IrFile) -> Vec<usize> {
    let mut order: Vec<usize> = (0..ir.functions.len()).collect();
    order.sort_by_cached_key(|&index| {
        ir.functions[index]
            .body
            .map_or(usize::MAX, |body| size_up_to(ir, body, ORDERED_NODES))
    });
    order
}

/// How many expression nodes `body` has, counted no further than `limit`.
fn size_up_to(ir: &IrFile, body: ExprId, limit: usize) -> usize {
    let mut pending = vec![body];
    let mut seen = 0;
    while let Some(expression) = pending.pop() {
        seen += 1;
        if seen >= limit {
            break;
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    seen
}
