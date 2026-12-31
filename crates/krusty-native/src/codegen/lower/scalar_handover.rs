//! Scalars that stay scalars on their way through erased code.
//!
//! A body compiled for every element type reads an element as a reference, passes it on as a
//! reference, and leaves the unboxing to whoever needs the number. Expanded where the element is
//! an `Int`, that makes a box at each end only for the other end to open it. Two rules take the
//! boxes out and leave everything a program can observe where it was:
//!
//! * A scalar under coercions that only widen it to an erased reference is handed over as the
//!   scalar. Whoever receives it converts from that, so a receiver that wants the number takes it
//!   and one that wants a reference boxes it then.
//! * A reference local assigned once from a call, whose unboxing is the first thing evaluated
//!   after the call returns, holds the scalar instead, and the call is asked for the scalar. The
//!   unboxing that would have run next runs as part of the call's result conversion: the same
//!   check on the same value with nothing evaluated in between, so a value of another type fails
//!   exactly as it did. A local that is not unboxed first stays the reference it was.
//!
//! Both decide from the IR the lowering already has; neither names a declaration.
//!
//! A program can see one thing: an element such a body stores again is a new box, where
//! kotlinc-native's body stores the box it read. `-Xkotlinc-native-runtime` asks for that box
//! (`Quirk::NativeLibraryLoopHandsOnTheBoxItRead`), and then neither rule applies.

use super::*;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ExprId, IrFile};

/// Whether the program asked for the boxes kotlinc-native's library bodies hand on.
fn library_bodies_hand_on_every_box(ir: &IrFile) -> bool {
    ir.reference
        .has(krusty::kotlin_version::Quirk::NativeLibraryLoopHandsOnTheBoxItRead)
}

/// Declare each local of an expanded inline body at the builtin scalar it holds, so the scalar is
/// not boxed for the local. Kotlin/Native keeps the box, which a program can tell from a new one,
/// so a program that asked for its boxes keeps the locals as they are.
pub(in crate::codegen) fn type_inline_locals(ir: &mut IrFile) {
    if !library_bodies_hand_on_every_box(ir) {
        ir.type_inline_locals_by_what_they_hold();
    }
}

/// The reads of one body that answer a scalar where their declaration answers a reference.
#[derive(Default)]
pub(super) struct ScalarReads {
    /// Each local that holds a scalar in place of the reference it is declared at.
    locals: HashMap<u32, Ty>,
    /// Each call asked for that scalar, which initializes such a local.
    calls: HashMap<ExprId, Ty>,
}

impl ScalarReads {
    /// The scalar the local `slot` holds, when it holds one in place of its declared reference.
    pub(super) fn local(&self, slot: u32) -> Option<Ty> {
        self.locals.get(&slot).copied()
    }

    /// The scalar the call `id` is asked for, when it is asked for one.
    pub(super) fn call(&self, id: ExprId) -> Option<Ty> {
        self.calls.get(&id).copied()
    }
}

/// What one walk over a body learns about its locals.
#[derive(Default)]
struct LocalFacts {
    /// How many declarations name each local.
    declarations: HashMap<u32, u32>,
    /// The locals something assigns after their declaration.
    assigned: HashSet<u32>,
    /// The locals some node reads that would not convert a scalar it was handed.
    read_as_declared: HashSet<u32>,
    /// Every block, as the sequence it evaluates.
    sequences: Vec<Vec<ExprId>>,
}

impl BodyLowering<'_, '_, '_> {
    /// Whether `ty` is a scalar a box holds: a primitive carried as its own machine value.
    fn boxable_scalar(&self, ty: Ty) -> bool {
        scalar_suffix(ty).is_some() && matches!(self.carrier(ty), Carrier::Scalar(..))
    }

    /// The operand of `id` when `id` only widens it to an erased reference: an implicit coercion
    /// to `Any` or to a type parameter, which checks nothing and converts nothing but the carrier.
    fn widened_operand(&self, id: ExprId) -> Option<ExprId> {
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.file.ir.expr(id)
        else {
            return None;
        };
        let target = type_operand.non_null();
        let erased = target.is_ty_param() || target == any().non_null();
        (erased
            && self.carrier(*type_operand) == Carrier::Ref
            && !self.file.ir.declaration_result_coercions.contains(&id))
        .then_some(*arg)
    }

    /// The scalar expression `id` boxes, when `id` is nothing but widenings of one to an erased
    /// reference; `id` itself otherwise.
    pub(super) fn beneath_boxing(&self, id: ExprId) -> ExprId {
        if self.hands_on_every_box() {
            return id;
        }
        let mut operand = id;
        while let Some(inner) = self.widened_operand(operand) {
            operand = inner;
        }
        let scalar = operand != id
            && self
                .physical_type(operand)
                .is_some_and(|ty| self.boxable_scalar(ty));
        if scalar {
            operand
        } else {
            id
        }
    }

    /// An operand evaluated once for receivers that each convert it: its value and the type the
    /// value is carried at. A scalar that the operand would only box is handed over unboxed.
    pub(super) fn handed_over(
        &mut self,
        argument: ExprId,
    ) -> Result<Option<(Value, Option<Ty>)>, Unsupported> {
        self.operand(self.beneath_boxing(argument))
    }

    /// `arg` for a position that wants the scalar `target`: the scalar expression beneath, when
    /// `arg` would only box a value of that type for the position to unbox again.
    pub(super) fn scalar_operand(&self, arg: ExprId, target: Ty) -> ExprId {
        if !self.boxable_scalar(target) {
            return arg;
        }
        let operand = self.beneath_boxing(arg);
        if self.physical_type(operand) == Some(target) {
            operand
        } else {
            arg
        }
    }

    /// Whether the program asked for the boxes kotlinc-native's bodies hand on, so that no scalar
    /// is handed over in place of its box.
    fn hands_on_every_box(&self) -> bool {
        library_bodies_hand_on_every_box(self.file.ir)
    }

    /// The callee of the call `id` as this lowering asks it: `callee`, answering the scalar the
    /// call's local holds where it holds one.
    pub(super) fn asked_callee(&self, id: ExprId, mut callee: Box<Callee>) -> Box<Callee> {
        if let (Some(scalar), Callee::External { ret, .. }) =
            (self.scalar_reads.call(id), &mut *callee)
        {
            *ret = scalar;
        }
        callee
    }

    /// The type `argument` is handed over at; see [`Self::handed_over`].
    pub(super) fn handed_over_type(&self, argument: ExprId) -> Option<Ty> {
        self.physical_type(self.beneath_boxing(argument))
    }

    /// The locals of `body` that hold a scalar in place of a reference, and the calls that
    /// initialize them.
    pub(super) fn scalar_reads(&self, body: ExprId) -> ScalarReads {
        if self.hands_on_every_box() {
            return ScalarReads::default();
        }
        let ir = self.file.ir;
        let mut facts = LocalFacts::default();
        let mut pending = vec![body];
        let mut seen = HashSet::default();
        while let Some(parent) = pending.pop() {
            if !seen.insert(parent) {
                continue;
            }
            match ir.expr(parent) {
                IrExpr::Variable { index, .. } => {
                    *facts.declarations.entry(*index).or_default() += 1;
                }
                IrExpr::SetValue { var, .. } => {
                    facts.assigned.insert(*var);
                }
                IrExpr::Block { stmts, value } => {
                    facts
                        .sequences
                        .push(stmts.iter().copied().chain(*value).collect());
                }
                _ => {}
            }
            let converts = self.converts_its_operands(parent);
            krusty::ir::for_each_child(&ir.exprs, parent, &mut |child| {
                if let IrExpr::GetValue(slot) = ir.expr(child) {
                    if !converts {
                        facts.read_as_declared.insert(*slot);
                    }
                }
                pending.push(child);
            });
        }
        let mut reads = ScalarReads::default();
        for sequence in &facts.sequences {
            for (position, &declaration) in sequence.iter().enumerate() {
                let Some(&next) = sequence.get(position + 1) else {
                    continue;
                };
                let Some((slot, call)) = self.erased_call_result(declaration, &facts) else {
                    continue;
                };
                if let Some(scalar) = self.unboxed_first(next, slot) {
                    reads.locals.insert(slot, scalar);
                    reads.calls.insert(call, scalar);
                }
            }
        }
        reads
    }

    /// Whether `reader` converts each operand from the type it is carried at, so that it reads a
    /// local holding a scalar as well as one holding the box.
    fn converts_its_operands(&self, reader: ExprId) -> bool {
        match self.file.ir.expr(reader) {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                ..
            } => !self.file.ir.declaration_result_coercions.contains(&reader),
            IrExpr::Call { callee, .. } => matches!(**callee, Callee::External { .. }),
            _ => false,
        }
    }

    /// The local `declaration` declares and the call that initializes it, when the local is a
    /// reference assigned once from the erased result of a dependency call that binds no type
    /// parameter of its own, and every read of it
    /// converts what it reads.
    fn erased_call_result(&self, declaration: ExprId, facts: &LocalFacts) -> Option<(u32, ExprId)> {
        let ir = self.file.ir;
        let IrExpr::Variable {
            index,
            ty,
            init: Some(init),
            ..
        } = *ir.expr(declaration)
        else {
            return None;
        };
        let IrExpr::Call { callee, .. } = ir.expr(init) else {
            return None;
        };
        // A declaration with type parameters of its own is authenticated against the result its
        // call was checked at, so only a result erased from its class's parameters is asked.
        let Callee::External {
            ret, substitutions, ..
        } = &**callee
        else {
            return None;
        };
        if !substitutions.is_empty() {
            return None;
        }
        let erased = |ty: Ty| {
            let ty = ty.non_null();
            (ty.is_ty_param() || ty == any().non_null()) && self.carrier(ty) == Carrier::Ref
        };
        let plain = facts.declarations.get(&index) == Some(&1)
            && !facts.assigned.contains(&index)
            && !facts.read_as_declared.contains(&index)
            && !ir.deferred_local_types.contains_key(&declaration)
            && !self.file.inert_singleton_bindings.contains(&declaration)
            && ir.erased_inline_declaration_type(declaration).is_none()
            && !self.guarded_inline_primitive_boxes.contains_key(&index)
            && !self.erased_value_types.contains_key(&index);
        (plain && erased(ty) && erased(*ret)).then_some((index, init))
    }

    /// The scalar the local `slot` is unboxed to when that unboxing is the first thing `next`
    /// evaluates other than reads of locals and constants.
    fn unboxed_first(&self, next: ExprId, slot: u32) -> Option<Ty> {
        let ir = self.file.ir;
        let mut current = next;
        loop {
            let first = |operands: &[ExprId]| {
                operands.iter().copied().find(|operand| {
                    !matches!(
                        ir.expr(*operand),
                        IrExpr::GetValue(_) | IrExpr::Const(_) | IrExpr::InlineFrameMarker
                    )
                })
            };
            current = match ir.expr(current) {
                IrExpr::Variable {
                    ty,
                    init: Some(init),
                    ..
                } => {
                    if self.boxable_scalar(*ty) && self.reads_widened(*init, slot) {
                        return Some(*ty);
                    }
                    *init
                }
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if !ir.declaration_result_coercions.contains(&current) => {
                    if self.boxable_scalar(*type_operand) && self.reads_widened(*arg, slot) {
                        return Some(*type_operand);
                    }
                    *arg
                }
                IrExpr::Block { stmts, value } => {
                    first(&stmts.iter().copied().chain(*value).collect::<Vec<_>>())?
                }
                IrExpr::Call {
                    dispatch_receiver,
                    args,
                    ..
                } => first(
                    &dispatch_receiver
                        .iter()
                        .chain(args.iter())
                        .copied()
                        .collect::<Vec<_>>(),
                )?,
                IrExpr::InvokeFunction { func, args, .. } => first(
                    &std::iter::once(*func)
                        .chain(args.iter().copied())
                        .collect::<Vec<_>>(),
                )?,
                IrExpr::PrimitiveBinOp { lhs, rhs, .. } => first(&[*lhs, *rhs])?,
                IrExpr::When { branches, .. } => branches.first()?.0?,
                _ => return None,
            };
        }
    }

    /// Whether `id` reads the local `slot` through nothing but widenings to an erased reference.
    fn reads_widened(&self, id: ExprId, slot: u32) -> bool {
        let mut operand = id;
        while let Some(inner) = self.widened_operand(operand) {
            operand = inner;
        }
        matches!(self.file.ir.expr(operand), IrExpr::GetValue(read) if *read == slot)
    }
}
