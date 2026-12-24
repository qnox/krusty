//! A temporary that copies a local nothing writes, in a body that keeps its suspension markers:
//! kotlinc removes such an IR temporary (`JvmOptimizationLowering`) before codegen, and runs no
//! bytecode rule over the body afterwards, so the copy was never made. `aload y; astore t; aload t;
//! ifnull L; aload t` is `aload y; ifnull L; aload y`.

use super::super::insn_list::NodeId;
use super::adjacency::Body;
use super::shapes::{var_op, Kind, VarOp};

/// Forward each temporary of `temporaries` read more than once and stored right after a load of a
/// local that is never written; `true` when one went.
pub(super) fn apply(body: &mut Body, temporaries: &[(NodeId, Vec<NodeId>)]) -> bool {
    let written: Vec<u16> = body
        .instructions()
        .into_iter()
        .filter_map(|id| match var_op(body.insn(id)) {
            Some(VarOp::Store(_, slot) | VarOp::Iinc(slot)) => Some(slot),
            _ => None,
        })
        .collect();
    let mut changed = false;
    for (store, loads) in temporaries {
        if loads.len() < 2 || !body.has(*store) || loads.iter().any(|&load| !body.has(load)) {
            continue;
        }
        let Some(VarOp::Store(Kind::Reference, temporary)) = var_op(body.insn(*store)) else {
            continue;
        };
        let Some(source) = body.prev_insn(*store).filter(|_| !body.labelled(*store)) else {
            continue;
        };
        let Some(VarOp::Load(Kind::Reference, origin)) = var_op(body.insn(source)) else {
            continue;
        };
        if origin == temporary || written.contains(&origin) {
            continue;
        }
        let forwarded = body.insn(source).clone();
        for &load in loads {
            body.replace(load, forwarded.clone());
        }
        body.remove(*store);
        body.remove(source);
        changed = true;
    }
    changed
}
