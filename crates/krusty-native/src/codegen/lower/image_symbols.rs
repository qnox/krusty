//! How emitted code names a symbol: relative to the instruction, never by a 64-bit address.
//!
//! Every function and variable a program names is inside the one image the link writes: a
//! definition of one of the objects, a runtime definition, or for a shared library's function the
//! stub the link puts in the image for it (the link imports no variables). Cranelift assumes the
//! opposite of a symbol a unit only imports, that it may be anywhere in the address space, and
//! calls it through a register; marked colocated, the call is one direct branch and the address is
//! formed from the instruction's own.

use cranelift_codegen::ir::{Function, GlobalValueData};

/// Mark every symbol `function` names as part of the image it is linked into.
pub(super) fn mark_in_image(function: &mut Function) {
    for external in function.dfg.ext_funcs.values_mut() {
        external.colocated = true;
    }
    for global in function.global_values.values_mut() {
        if let GlobalValueData::Symbol { colocated, .. } = global {
            *colocated = true;
        }
    }
}
