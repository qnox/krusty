//! Identity of two locals that hold boxed scalars under
//! [`Quirk::NativeBoxedLocalsAreIdenticalByValue`].
//!
//! kotlinc-native 2.4.21 folds `a === b` to a comparison of the scalars where both operands are
//! locals holding a box with a known scalar (a box made from one, or unboxed into one), and a box
//! from a call, a field, or a cast expression is tested as it is. A floating-point scalar is
//! folded only when both locals hold the same value.
//!
//! Whether an unboxing reached and dominates an identity test depends on the finished control flow:
//! an unboxing inside a `try`, `if`, or loop branch does not dominate a comparison after the merge,
//! so folding is decided once the function is complete.

use cranelift_codegen::dominator_tree::DominatorTree;
use cranelift_codegen::ir::{Inst, ProgramPoint, Value};
use krusty::kotlin_version::Quirk;

use super::*;

/// One identity test whose operands are locals holding boxes.
struct BoxedLocalIdentity {
    by_value: Inst,
    left_root: Value,
    right_root: Value,
}

/// The scalar a box is known to hold from `from` onwards.
#[derive(Clone, Copy)]
struct BoxPayload {
    from: ProgramPoint,
    scalar: Value,
    ty: Ty,
}

/// Boxed locals of one function whose scalars are known, and the `===` tests between locals.
#[derive(Default)]
pub(super) struct BoxedLocals {
    payloads: HashMap<Value, Vec<BoxPayload>>,
    identities: Vec<BoxedLocalIdentity>,
}

impl BoxedLocals {
    pub(super) fn is_empty(&self) -> bool {
        self.identities.is_empty()
    }

    pub(super) fn note_payload(
        &mut self,
        object: Value,
        scalar: Value,
        ty: Ty,
        from: ProgramPoint,
    ) {
        self.payloads
            .entry(object)
            .or_default()
            .push(BoxPayload { from, scalar, ty });
    }

    pub(super) fn record_identity(&mut self, by_value: Inst, left_root: Value, right_root: Value) {
        self.identities.push(BoxedLocalIdentity {
            by_value,
            left_root,
            right_root,
        });
    }

    /// Flip each `===` between locals whose boxes hold dominating scalars of the same type.
    pub(super) fn compare_by_value(self, function: &mut Function, dominators: &DominatorTree) {
        if self.identities.is_empty() || self.payloads.is_empty() {
            return;
        }
        let mut payloads: HashMap<Value, Vec<BoxPayload>> = HashMap::default();
        for (object, known) in self.payloads {
            payloads
                .entry(function.dfg.resolve_aliases(object))
                .or_default()
                .extend(known);
        }
        let layout = &function.layout;
        let known_at = |object: Value, at: Inst| -> Option<(Value, Ty)> {
            let block = layout.inst_block(at)?;
            if !dominators.is_reachable(block) {
                return None;
            }
            let object = function.dfg.resolve_aliases(object);
            payloads
                .get(&object)?
                .iter()
                .find(|entry| {
                    let def_block = match entry.from {
                        ProgramPoint::Inst(inst) => layout.inst_block(inst),
                        ProgramPoint::Block(block) => Some(block),
                    };
                    def_block.is_some_and(|block| dominators.is_reachable(block))
                        && dominators.dominates(entry.from, at, layout)
                })
                .map(|entry| (function.dfg.resolve_aliases(entry.scalar), entry.ty))
        };
        let by_value: Vec<Inst> = self
            .identities
            .into_iter()
            .filter(|identity| {
                let Some((left_scalar, left_ty)) = known_at(identity.left_root, identity.by_value)
                else {
                    return false;
                };
                let Some((right_scalar, right_ty)) =
                    known_at(identity.right_root, identity.by_value)
                else {
                    return false;
                };
                if left_ty != right_ty {
                    return false;
                }
                !matches!(left_ty, Ty::Float | Ty::Double) || left_scalar == right_scalar
            })
            .map(|identity| identity.by_value)
            .collect();
        for constant in by_value {
            function.replace(constant).iconst(types::I8, 1);
        }
    }
}

impl BodyLowering<'_, '_, '_> {
    pub(in super::super) fn folds_boxed_locals_by_value(&self) -> bool {
        self.file
            .ir
            .reference
            .has(Quirk::NativeBoxedLocalsAreIdenticalByValue)
    }

    /// Record that `object` holds `scalar` of `ty` from the current lowering point onwards.
    pub(in super::super) fn note_box_payload(&mut self, object: Value, scalar: Value, ty: Ty) {
        if !self.folds_boxed_locals_by_value()
            || self.builder.func.dfg.value_type(object) != types::I64
        {
            return;
        }
        let Some(block) = self.builder.current_block() else {
            return;
        };
        let point = match self.builder.func.layout.last_inst(block) {
            Some(inst) => ProgramPoint::Inst(inst),
            None => ProgramPoint::Block(block),
        };
        self.value_facts
            .boxed_locals
            .note_payload(object, scalar, ty, point);
    }
}
