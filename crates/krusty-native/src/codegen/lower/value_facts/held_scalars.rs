//! `===` between two references that hold scalars, as kotlinc-native 2.4 compares them.
//!
//! kotlinc-native 2.4 types a variable by the values stored in it: a `val number: Any` given an
//! `Int` is an `Int` variable. `===` between two such variables has no box to compare and answers
//! `equals` on the numbers, where the declared types promise a comparison of the boxes. A class
//! value (`value class`) is typed the same way. kotlinc-native 2.5 compares the boxes again. This
//! is [`Quirk::NativeIdentityComparesHeldScalarsByValue`].
//!
//! The rule follows the values, not the declarations: a variable holds a scalar at a use when
//! every assignment that reaches the use stored one of the same type, so a reference assigned later in the
//! function, or on a path that leaves, does not count. A value read from memory (a property, a
//! captured `var`), received as an argument, or converted by a written cast is only what its type
//! says. That is a property of the SSA values and is decided on the finished function: each `===`
//! is emitted with both comparisons behind a constant that chooses the comparison of references,
//! and the constant is changed where both operands turn out to hold scalars.

use cranelift_codegen::ir::{ProgramPoint, ValueDef};
use krusty::kotlin_version::Quirk;

use super::*;

/// One `===` that compares references: the constant that chooses how, and the two operands.
struct Identity {
    by_value: Inst,
    left: Value,
    right: Value,
}

/// What a conversion of an expression says about what its answer holds.
pub(in super::super) enum Holding {
    /// Nothing more than its type.
    Unknown,
    /// A value of this scalar type or value class.
    Scalar(Ty),
    /// What a value of a nullable type holds, after a test for `null` that kotlinc-native's typing
    /// does not see: the value still counts as nullable, also once it is unboxed.
    NullExcluded,
    /// The number the converted value was: it counts as nullable when that value does.
    Converted,
}

/// Some reference is known to hold a value of the type `scalar`.
#[derive(Clone, Copy)]
struct Held {
    /// The position from which on it is known.
    from: ProgramPoint,
    /// The value the reference was made from.
    source: Value,
    scalar: Ty,
}

/// The references of one function known to hold scalars, and the `===` that may depend on it.
#[derive(Default)]
pub(super) struct HeldScalars {
    /// Each reference with the positions from which on it is known to hold a scalar.
    held: HashMap<Value, Vec<Held>>,
    /// Values of a nullable type that a test for `null` narrowed.
    null_excluded: krusty::fx_hash::HashSet<Value>,
    /// Numbers converted from another value, which they are unboxed from or narrowed to.
    converted_from: HashMap<Value, Value>,
    /// References that hide what they are made from.
    declared_only: krusty::fx_hash::HashSet<Value>,
    identities: Vec<Identity>,
}

/// What the assignments that reach one use are known to store so far.
#[derive(Default)]
struct Reaching {
    /// The one type of the scalars found.
    scalar: Option<Ty>,
    /// The merged values already asked. One that is reached again around a loop adds no assignment
    /// of its own.
    asked: krusty::fx_hash::HashSet<Value>,
}

/// The finished function, with what is asked of its control flow.
struct Finished<'f> {
    function: &'f Function,
    cfg: &'f ControlFlowGraph,
    dominators: &'f DominatorTree,
    held: HashMap<Value, Vec<Held>>,
    null_excluded: krusty::fx_hash::HashSet<Value>,
    converted_from: HashMap<Value, Value>,
    declared_only: krusty::fx_hash::HashSet<Value>,
}

impl HeldScalars {
    pub(super) fn is_empty(&self) -> bool {
        self.identities.is_empty()
    }

    /// Make each `===` whose two operands hold scalars compare them by value.
    pub(super) fn compare_by_value(
        self,
        function: &mut Function,
        cfg: &ControlFlowGraph,
        dominators: &DominatorTree,
    ) {
        if self.identities.is_empty() || self.held.is_empty() {
            return;
        }
        // A value read through a local the builder has since resolved is an alias of its
        // definition.
        let resolve = |values: krusty::fx_hash::HashSet<Value>| {
            values
                .into_iter()
                .map(|value| function.dfg.resolve_aliases(value))
                .collect()
        };
        let mut held: HashMap<Value, Vec<Held>> = HashMap::default();
        for (value, known) in self.held {
            held.entry(function.dfg.resolve_aliases(value))
                .or_default()
                .extend(known);
        }
        let finished = Finished {
            converted_from: self
                .converted_from
                .into_iter()
                .map(|(converted, source)| (function.dfg.resolve_aliases(converted), source))
                .collect(),
            null_excluded: resolve(self.null_excluded),
            declared_only: resolve(self.declared_only),
            function,
            cfg,
            dominators,
            held,
        };
        let by_value: Vec<Inst> = self
            .identities
            .iter()
            .filter(|identity| {
                [identity.left, identity.right].into_iter().all(|operand| {
                    let mut found = Reaching::default();
                    finished.holds_scalar(operand, identity.by_value, &mut found)
                })
            })
            .map(|identity| identity.by_value)
            .collect();
        for constant in by_value {
            function.replace(constant).iconst(types::I8, 1);
        }
    }
}

impl Finished<'_> {
    /// Whether `value` holds a scalar of the type `found` on every path that reaches `at`.
    fn holds_scalar(&self, value: Value, at: Inst, found: &mut Reaching) -> bool {
        let value = self.function.dfg.resolve_aliases(value);
        if let Some(scalar) = self.known_scalar(value, at) {
            return *found.scalar.get_or_insert(scalar) == scalar;
        }
        if self.declared_only.contains(&value) {
            return false;
        }
        let ValueDef::Param(block, position) = self.function.dfg.value_def(value) else {
            return false;
        };
        if !found.asked.insert(value) {
            return true;
        }
        let mut assignments = self.assignments(block, position).peekable();
        assignments.peek().is_some()
            && assignments.all(|(from, passed)| {
                passed.is_some_and(|value| self.holds_scalar(value, from, found))
            })
    }

    /// Whether every assignment that reaches `value` stored one of a nullable type. Merged with a
    /// number that never was nullable (`nullable ?: 0`), it is a number.
    fn was_nullable(&self, value: Value, asked: &mut krusty::fx_hash::HashSet<Value>) -> bool {
        let value = self.function.dfg.resolve_aliases(value);
        if self.null_excluded.contains(&value) {
            return true;
        }
        if let Some(&source) = self.converted_from.get(&value) {
            return self.was_nullable(source, asked);
        }
        let ValueDef::Param(block, position) = self.function.dfg.value_def(value) else {
            return false;
        };
        if !asked.insert(value) {
            return true;
        }
        let mut assignments = self.assignments(block, position).peekable();
        assignments.peek().is_some()
            && assignments
                .all(|(_, passed)| passed.is_some_and(|value| self.was_nullable(value, asked)))
    }

    /// The branches that go to `block`, each with what it passes as parameter `position`.
    fn assignments(
        &self,
        block: Block,
        position: usize,
    ) -> impl Iterator<Item = (Inst, Option<Value>)> + '_ {
        self.cfg
            .pred_iter(block)
            .filter(|predecessor| self.dominators.is_reachable(predecessor.block))
            .flat_map(move |predecessor| {
                self.passed_to(block, position, predecessor.inst)
                    .map(move |passed| (predecessor.inst, passed))
            })
    }

    /// The type of the scalar `value` is noted to hold by the time control reaches `at`.
    fn known_scalar(&self, value: Value, at: Inst) -> Option<Ty> {
        let layout = &self.function.layout;
        let reachable =
            |block: Option<Block>| block.is_some_and(|block| self.dominators.is_reachable(block));
        if !reachable(layout.inst_block(at)) {
            return None;
        }
        self.held
            .get(&value)?
            .iter()
            .find(|held| {
                let block = match held.from {
                    ProgramPoint::Inst(inst) => layout.inst_block(inst),
                    ProgramPoint::Block(block) => Some(block),
                };
                reachable(block)
                    && self.dominators.dominates(held.from, at, layout)
                    && !self.was_nullable(held.source, &mut Default::default())
            })
            .map(|held| held.scalar)
    }

    /// What `branch` passes as parameter `position` of `block`, once for each of its edges that
    /// go there. An edge that passes the outcome of a call passes no value.
    fn passed_to(
        &self,
        block: Block,
        position: usize,
        branch: Inst,
    ) -> impl Iterator<Item = Option<Value>> + '_ {
        let dfg = &self.function.dfg;
        dfg.insts[branch]
            .branch_destination(&dfg.jump_tables, &dfg.exception_tables)
            .iter()
            .filter(move |destination| destination.block(&dfg.value_lists) == block)
            .map(
                move |destination| match destination.args(&dfg.value_lists).nth(position) {
                    Some(BlockArg::Value(value)) => Some(value),
                    _ => None,
                },
            )
    }
}

impl BodyLowering<'_, '_, '_> {
    fn compares_held_scalars_by_value(&self) -> bool {
        self.file
            .ir
            .reference
            .has(Quirk::NativeIdentityComparesHeldScalarsByValue)
    }

    /// What the conversion of `arg` to `target` says about what its answer holds, where `===`
    /// asks for it.
    pub(in super::super) fn conversion_holding(&self, arg: u32, target: Ty) -> Holding {
        if !self.compares_held_scalars_by_value() {
            return Holding::Unknown;
        }
        // A read of a temporary the lowering made is typed by the temporary's declaration alone.
        let typed = |expression: u32| {
            self.file
                .ir
                .checked_type(expression)
                .or_else(|| self.physical_type(expression))
        };
        let Some(source) = typed(arg) else {
            return Holding::Unknown;
        };
        let narrowed = |wide: Ty, narrow: Ty| wide.is_nullable() && wide.non_null() == narrow;
        if self.carrier(target) != Carrier::Ref {
            return if narrowed(source, target) {
                Holding::NullExcluded
            } else {
                Holding::Converted
            };
        }
        let null_excluded = self
            .smart_cast_operand(arg, target)
            .and_then(typed)
            .is_some_and(|operand| narrowed(operand, source));
        if null_excluded {
            return Holding::NullExcluded;
        }
        self.scalar_type(source)
            .map_or(Holding::Unknown, Holding::Scalar)
    }

    /// Note what `answered`, converted from `source`, holds from here on.
    pub(in super::super) fn note_conversion(
        &mut self,
        source: Value,
        answered: Value,
        holding: Holding,
    ) {
        match holding {
            Holding::Unknown => {}
            Holding::NullExcluded => {
                self.value_facts.held_scalars.null_excluded.insert(answered);
            }
            Holding::Converted => {
                if source != answered {
                    self.value_facts
                        .held_scalars
                        .converted_from
                        .insert(answered, source);
                }
            }
            Holding::Scalar(scalar) => self.note_held_scalar(answered, source, scalar),
        }
    }

    /// Note that `reference`, made from `source`, holds a value of the scalar type or value class
    /// `scalar` from here on.
    fn note_held_scalar(&mut self, reference: Value, source: Value, scalar: Ty) {
        if self.builder.func.dfg.value_type(reference) != types::I64 {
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
            .held_scalars
            .held
            .entry(reference)
            .or_default()
            .push(Held {
                from: point,
                source,
                scalar,
            });
    }

    /// The scalar type or value class every value of `ty` is an instance of. A type parameter
    /// bounded by one has no other values.
    fn scalar_type(&self, ty: Ty) -> Option<Ty> {
        let mut ty = ty;
        while let Some(bound) = ty.ty_param_bound() {
            ty = bound;
        }
        if ty.is_nullable() {
            return None;
        }
        if let Some(class) = self.file.values.unboxed(ty) {
            return Some(Ty::obj_args_name(class, &[]));
        }
        matches!(machine_carrier(ty), Carrier::Scalar(..)).then_some(ty)
    }

    /// `reference` as a written cast answers it: a value of the type the cast names, whatever it
    /// was made from.
    pub(in super::super) fn as_declared(&mut self, reference: Value) -> Value {
        if !self.compares_held_scalars_by_value()
            || self.builder.func.dfg.value_type(reference) != types::I64
        {
            return reference;
        }
        let cast = self.builder.create_block();
        let answered = self.builder.append_block_param(cast, types::I64);
        self.builder.ins().jump(cast, &[BlockArg::Value(reference)]);
        self.continue_in(cast);
        self.builder.seal_block(cast);
        self.value_facts.held_scalars.declared_only.insert(answered);
        answered
    }

    /// Whether `left` and `right` are one object, or equal scalars where both are found to hold
    /// one.
    pub(in super::super) fn same_reference(
        &mut self,
        left: Value,
        right: Value,
        record_boxed_locals: bool,
    ) -> Result<Value, Unsupported> {
        let record_held = self.compares_held_scalars_by_value();
        let record_boxed = record_boxed_locals && self.folds_boxed_locals_by_value();
        if !record_held && !record_boxed {
            return Ok(self.builder.ins().icmp(IntCC::Equal, left, right));
        }
        let by_value = self.builder.ins().iconst(types::I8, 0);
        let constant = match self.builder.func.dfg.value_def(by_value) {
            ValueDef::Result(constant, _) => constant,
            _ => unreachable!("a constant is an instruction's result"),
        };
        let values = self.builder.create_block();
        let references = self.builder.create_block();
        let compared = self.builder.create_block();
        let same = self.builder.append_block_param(compared, types::I8);
        self.builder
            .ins()
            .brif(by_value, values, &[], references, &[]);
        self.continue_in(values);
        self.builder.seal_block(values);
        let equal = self
            .runtime_call("kt_equals", &[any(), any()], Ty::Boolean, &[left, right])?
            .expect("`kt_equals` returns a Boolean");
        self.builder.ins().jump(compared, &[BlockArg::Value(equal)]);
        self.continue_in(references);
        self.builder.seal_block(references);
        let identical = self.builder.ins().icmp(IntCC::Equal, left, right);
        self.builder
            .ins()
            .jump(compared, &[BlockArg::Value(identical)]);
        self.continue_in(compared);
        self.builder.seal_block(compared);
        if record_held {
            self.value_facts.held_scalars.identities.push(Identity {
                by_value: constant,
                left,
                right,
            });
        }
        if record_boxed {
            let left_root = self.object_root(left);
            let right_root = self.object_root(right);
            self.value_facts
                .boxed_locals
                .record_identity(constant, left_root, right_root);
        }
        Ok(same)
    }
}
