//! The walk of one declaration's body, in evaluation order.

use std::collections::{BTreeMap, BTreeSet};

use super::facts::{Facts, Term};
use super::CheckedBackendCallables;
use super::{array_operation, ArrayOperation};
use crate::ir::{
    value_namespace_expressions, Callee, EmittedDeclaration, EmittedRoot, ExprId, IrBinOp,
    IrCheckedOperation, IrConst, IrExpr, IrFile, IrIntrinsic, IrTypeOp,
};
use crate::types::Ty;

/// The state at a program point; `None` where the point is never reached.
type State = Option<Facts>;

/// What a value slot holds, as far as this proof reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotKind {
    Integer { min: i128, max: i128 },
    Array,
}

fn integer_range(ty: Ty) -> Option<(i128, i128)> {
    Some(if ty == Ty::Int {
        (i32::MIN.into(), i32::MAX.into())
    } else if ty == Ty::Long {
        (i64::MIN.into(), i64::MAX.into())
    } else if ty == Ty::Byte {
        (i8::MIN.into(), i8::MAX.into())
    } else if ty == Ty::Short {
        (i16::MIN.into(), i16::MAX.into())
    } else if ty == Ty::Char {
        (0, u16::MAX.into())
    } else {
        return None;
    })
}

fn slot_kind(ty: Ty) -> Option<SlotKind> {
    if let Some((min, max)) = integer_range(ty) {
        return Some(SlotKind::Integer { min, max });
    }
    ty.non_null()
        .array_read_elem()
        .is_some()
        .then_some(SlotKind::Array)
}

const MAX_LENGTH: i128 = i32::MAX as i128;

/// The bounds of one integer: `value <= term + offset` for every entry of `upper`, and
/// `value >= term + offset` for every entry of `lower`.
#[derive(Clone, Debug, Default)]
struct Range {
    upper: Vec<(Term, i128)>,
    lower: Vec<(Term, i128)>,
}

impl Range {
    fn exactly(term: Term) -> Self {
        Self {
            upper: vec![(term, 0)],
            lower: vec![(term, 0)],
        }
    }

    fn constant(value: i128) -> Self {
        Self {
            upper: vec![(Term::ZERO, value)],
            lower: vec![(Term::ZERO, value)],
        }
    }

    fn between(min: i128, max: i128) -> Self {
        Self {
            upper: vec![(Term::ZERO, max)],
            lower: vec![(Term::ZERO, min)],
        }
    }

    fn shifted(mut self, by_at_least: i128, by_at_most: i128) -> Self {
        for (_, offset) in &mut self.upper {
            *offset = offset.saturating_add(by_at_most);
        }
        for (_, offset) in &mut self.lower {
            *offset = offset.saturating_add(by_at_least);
        }
        self
    }

    /// The numbers the value is between in `facts`.
    fn numeric(&self, facts: &Facts) -> (i128, i128) {
        // Past every Kotlin integer, so that a value without a bound never passes a range check.
        let mut min = i128::MIN / 4;
        for &(term, offset) in &self.lower {
            if let Some(above) = facts.bound(Term::ZERO, term) {
                min = min.max(offset.saturating_sub(above));
            }
        }
        let mut max = i128::MAX / 4;
        for &(term, offset) in &self.upper {
            if let Some(above) = facts.bound(term, Term::ZERO) {
                max = max.min(above.saturating_add(offset));
            }
        }
        (min, max)
    }

    /// Record in `facts` that `name` has these bounds.
    /// Answers `false` where no value has them.
    #[must_use]
    fn constrain(&self, facts: &mut Facts, name: Term) -> bool {
        self.upper
            .iter()
            .all(|&(term, offset)| facts.assume(name, term, offset))
            && self
                .lower
                .iter()
                .all(|&(term, offset)| facts.assume(term, name, -offset))
    }
}

/// What an expression answers.
#[derive(Clone, Debug)]
enum Value {
    Unknown,
    Integer(Range),
    /// An array, by the bounds of its length.
    Array(Range),
}

/// Record that `left <= right - slack` holds.
fn assume_order(state: &mut State, left: &Range, right: &Range, slack: i128) {
    let Some(facts) = state else {
        return;
    };
    // `left >= a + p` and `right <= b + q` give `a - b <= q - p - slack`.
    for &(a, p) in &left.lower {
        for &(b, q) in &right.upper {
            let bound = q.saturating_sub(p).saturating_sub(slack);
            let possible = if a == b {
                bound >= 0
            } else {
                facts.assume(a, b, bound)
            };
            if !possible {
                *state = None;
                return;
            }
        }
    }
}

/// Whether `left <= right` holds in `facts`.
fn holds_order(facts: &Facts, left: &Range, right: &Range) -> bool {
    left.upper.iter().any(|&(a, p)| {
        right
            .lower
            .iter()
            .any(|&(b, q)| facts.implies(a, b, q.saturating_sub(p)))
    })
}

/// The state on each edge out of a comparison `left op right`.
fn compared(state: State, op: IrBinOp, left: &Range, right: &Range) -> (State, State) {
    let order = |mut state: State, small: &Range, large: &Range, slack| {
        assume_order(&mut state, small, large, slack);
        state
    };
    let equal = |state: State| order(order(state, left, right, 0), right, left, 0);
    let differing = |state: State| {
        let Some(facts) = &state else {
            return None;
        };
        let at_most = holds_order(facts, left, right);
        let at_least = holds_order(facts, right, left);
        match (at_most, at_least) {
            (true, true) => None,
            (true, false) => order(state, left, right, 1),
            (false, true) => order(state, right, left, 1),
            (false, false) => state,
        }
    };
    match op {
        IrBinOp::Lt => (
            order(state.clone(), left, right, 1),
            order(state, right, left, 0),
        ),
        IrBinOp::Le => (
            order(state.clone(), left, right, 0),
            order(state, right, left, 1),
        ),
        IrBinOp::Gt => (
            order(state.clone(), right, left, 1),
            order(state, left, right, 0),
        ),
        IrBinOp::Ge => (
            order(state.clone(), right, left, 0),
            order(state, left, right, 1),
        ),
        IrBinOp::Eq => (equal(state.clone()), differing(state)),
        IrBinOp::Ne => (differing(state.clone()), equal(state)),
        _ => (state.clone(), state),
    }
}

/// The states that leave one loop by `break` and by `continue`.
struct LoopExits {
    label: Option<String>,
    breaks: State,
    continues: State,
}

/// What a loop is, however often it is walked.
struct LoopShape {
    /// The value slots it assigns or declares.
    written: BTreeSet<u32>,
    /// Whether no other loop is inside it.
    innermost: bool,
}

/// The mathematical sum or difference of two integers.
fn combined(facts: &Facts, op: IrBinOp, left: Range, right: Range) -> Range {
    let (c, d) = right.numeric(facts);
    if op == IrBinOp::Sub {
        return left.shifted(d.saturating_neg(), c.saturating_neg());
    }
    let (a, b) = left.numeric(facts);
    let mut sum = left.shifted(c, d);
    let other = right.shifted(a, b);
    sum.upper.extend(other.upper);
    sum.lower.extend(other.lower);
    sum
}

struct Walk<'a> {
    ir: &'a IrFile,
    operations: BTreeMap<ExprId, ArrayOperation>,
    slots: BTreeMap<u32, (SlotKind, Term)>,
    /// How many terms the facts speak of.
    terms: usize,
    loops: Vec<LoopExits>,
    /// The relations each loop is so far taken to keep.
    kept: BTreeMap<ExprId, Vec<(Term, Term, i128)>>,
    shapes: BTreeMap<ExprId, LoopShape>,
    /// Whether the iteration in progress had to give up a relation, so that another one is due.
    weakened: bool,
    /// Whether the walk met a transfer it cannot follow, so that nothing it proved stands.
    unmodeled: bool,
    /// Each access walked, with whether every visit of it proved its index.
    accesses: BTreeMap<ExprId, bool>,
}

/// Every array read and write of `root`, with whether its index is inside the array on every path
/// that reaches it. Where `root` does anything this walk does not model, none of them is.
pub(super) fn index_proofs(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    root: EmittedRoot,
) -> BTreeMap<ExprId, bool> {
    let expressions = value_namespace_expressions(ir, root.root);
    let mut has_loop = false;
    // Which expressions are array operations is asked at every visit, so it is read once.
    let mut operations = BTreeMap::new();
    let mut modeled = true;
    for &expression in &expressions {
        match ir.expr(expression) {
            IrExpr::While { .. } => has_loop = true,
            // These write a value slot this walk does not follow, or stand for code it cannot read.
            IrExpr::SetFrameResult { .. } | IrExpr::PluginPlaceholder { .. } => modeled = false,
            IrExpr::Checked(operation)
                if matches!(**operation, IrCheckedOperation::ForeignStructCall { .. }) =>
            {
                modeled = false;
            }
            IrExpr::Try {
                finally: Some(finally),
                ..
            } if !written_slots(ir, &[*finally]).is_empty() => modeled = false,
            _ => {}
        }
        if let Some(operation) = array_operation(ir, callables, expression) {
            operations.insert(expression, operation);
        }
    }
    let unproven: BTreeMap<ExprId, bool> = operations
        .iter()
        .filter(|(_, operation)| !matches!(operation, ArrayOperation::Length { .. }))
        .map(|(&access, _)| (access, false))
        .collect();
    if !modeled || !has_loop || unproven.is_empty() {
        return unproven;
    }
    let mut walk = Walk {
        ir,
        operations: BTreeMap::new(),
        slots: BTreeMap::new(),
        terms: Term::FIRST,
        loops: Vec::new(),
        kept: BTreeMap::new(),
        shapes: BTreeMap::new(),
        weakened: false,
        unmodeled: false,
        accesses: BTreeMap::new(),
    };
    let mut parameters = Vec::new();
    if let EmittedDeclaration::Function(function) = root.declaration {
        let function = &ir.functions[function as usize];
        let first = u32::from(function.dispatch_receiver.is_some());
        parameters.extend((first..).zip(function.params.iter().copied()));
    }
    // A slot declared twice with different kinds is not followed.
    let mut declared = BTreeMap::new();
    let declarations = parameters
        .iter()
        .copied()
        .chain(
            expressions
                .iter()
                .filter_map(|&expression| match ir.expr(expression) {
                    IrExpr::Variable { index, ty, .. } => Some((*index, *ty)),
                    _ => None,
                }),
        );
    for (slot, ty) in declarations {
        let kind = slot_kind(ty);
        if *declared.entry(slot).or_insert(kind) != kind {
            declared.insert(slot, None);
        }
    }
    let relevant = bounding_slots(ir, &expressions, &operations);
    walk.operations = operations;
    for (slot, kind) in declared {
        if let Some(kind) = kind.filter(|_| relevant.contains(&slot)) {
            walk.slots.insert(slot, (kind, Term(walk.terms)));
            walk.terms += 1;
        }
    }
    // Each loop that no other loop contains repeats until it and those inside it keep every
    // relation they assumed; an innermost loop repeats on its own as well. Relations are only
    // ever given up, so this ends. An access is proven only where every visit of it was, so the
    // visits that assumed more than holds can cost a proof and never grant one.
    let mut state = Some(Facts::new(walk.terms));
    for &(slot, _) in &parameters {
        walk.assign(&mut state, slot, Value::Unknown);
    }
    walk.eval(&mut state, root.root);
    if walk.unmodeled {
        return unproven;
    }
    let mut proofs = unproven;
    proofs.extend(walk.accesses);
    proofs
}

/// The slots that can bear on whether an index is inside an array: those read by an index, an
/// array, an allocation's size or a comparison, and those read by what is assigned to one of them.
/// Following only these keeps the facts small in a body with many other locals.
fn bounding_slots(
    ir: &IrFile,
    expressions: &[ExprId],
    operations: &BTreeMap<ExprId, ArrayOperation>,
) -> BTreeSet<u32> {
    let mut assignments: BTreeMap<u32, Vec<ExprId>> = BTreeMap::new();
    let mut pending = Vec::new();
    for &expression in expressions {
        match ir.expr(expression) {
            IrExpr::Variable {
                index,
                init: Some(init),
                ..
            } => assignments.entry(*index).or_default().push(*init),
            IrExpr::SetValue { var, value } => assignments.entry(*var).or_default().push(*value),
            IrExpr::NewArray { size, .. } => pending.push(*size),
            IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } if comparison(*op) => {
                pending.extend([*lhs, *rhs])
            }
            _ => {}
        }
        match operations.get(&expression) {
            Some(&ArrayOperation::Read { array, index })
            | Some(&ArrayOperation::Write { array, index, .. }) => pending.extend([array, index]),
            Some(&ArrayOperation::Length { array }) => pending.push(array),
            None => {}
        }
    }
    let mut slots = BTreeSet::new();
    let mut seen = BTreeSet::new();
    while let Some(root) = pending.pop() {
        if !seen.insert(root) {
            continue;
        }
        for expression in value_namespace_expressions(ir, root) {
            if let IrExpr::GetValue(slot) = ir.expr(expression) {
                if slots.insert(*slot) {
                    pending.extend(assignments.get(slot).into_iter().flatten().copied());
                }
            }
        }
    }
    slots
}

fn children_of(ir: &IrFile, expression: ExprId) -> Vec<ExprId> {
    let mut children = Vec::new();
    crate::ir::for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
    children
}

/// The value slots the expressions under `roots` assign or declare.
fn written_slots(ir: &IrFile, roots: &[ExprId]) -> BTreeSet<u32> {
    let mut written = BTreeSet::new();
    for &root in roots {
        for expression in value_namespace_expressions(ir, root) {
            match ir.expr(expression) {
                IrExpr::SetValue { var, .. } => {
                    written.insert(*var);
                }
                IrExpr::Variable { index, .. } => {
                    written.insert(*index);
                }
                IrExpr::Try { catches, .. } => {
                    written.extend(catches.iter().map(|catch| catch.var));
                }
                _ => {}
            }
        }
    }
    written
}

impl Walk<'_> {
    fn term(&self, slot: u32) -> Option<Term> {
        self.slots.get(&slot).map(|&(_, term)| term)
    }

    fn assign(&mut self, state: &mut State, slot: u32, value: Value) {
        let (Some(facts), Some(&(kind, name))) = (state.as_mut(), self.slots.get(&slot)) else {
            return;
        };
        let range = match (kind, value) {
            (SlotKind::Integer { .. }, Value::Integer(range))
            | (SlotKind::Array, Value::Array(range)) => Some(range),
            _ => None,
        };
        let possible = range
            .as_ref()
            .is_none_or(|range| range.constrain(facts, Term::ASSIGNED));
        facts.forget(name);
        facts.name_assigned(name);
        let (min, max) = match kind {
            SlotKind::Integer { min, max } => (min, max),
            SlotKind::Array => (0, MAX_LENGTH),
        };
        if !(possible && Range::between(min, max).constrain(facts, name)) {
            *state = None;
        }
    }

    fn read(&self, slot: u32) -> Value {
        match self.slots.get(&slot) {
            Some(&(SlotKind::Integer { .. }, term)) => Value::Integer(Range::exactly(term)),
            Some(&(SlotKind::Array, term)) => Value::Array(Range::exactly(term)),
            None => Value::Unknown,
        }
    }

    /// The value `range` of an integer operation of type `ty`, when the operation cannot wrap.
    fn unwrapped(&self, facts: &Facts, range: Range, ty: (i128, i128)) -> Value {
        let (min, max) = range.numeric(facts);
        Value::Integer(if min >= ty.0 && max <= ty.1 {
            range
        } else {
            Range::between(ty.0, ty.1)
        })
    }

    fn arithmetic(&self, state: &State, op: IrBinOp, left: Value, right: Value, ty: Ty) -> Value {
        let (Some(facts), Some(ty)) = (state, integer_range(ty)) else {
            return Value::Unknown;
        };
        let (Value::Integer(left), Value::Integer(right)) = (left, right) else {
            return Value::Integer(Range::between(ty.0, ty.1));
        };
        let (a, b) = left.numeric(facts);
        let (c, d) = right.numeric(facts);
        let range = match op {
            IrBinOp::Add | IrBinOp::Sub => combined(facts, op, left, right),
            IrBinOp::Mul => {
                let products = [(a, c), (a, d), (b, c), (b, d)].map(|(x, y)| x.saturating_mul(y));
                Range::between(
                    products.into_iter().min().expect("four products"),
                    products.into_iter().max().expect("four products"),
                )
            }
            IrBinOp::Div if c > 0 && a >= 0 => Range::between(a / d, b / c),
            IrBinOp::Rem if c > 0 => Range::between(if a >= 0 { 0 } else { 1 - d }, d - 1),
            IrBinOp::BitAnd if a >= 0 || c >= 0 => Range::between(
                0,
                match (a >= 0, c >= 0) {
                    (true, true) => b.min(d),
                    (true, false) => b,
                    _ => d,
                },
            ),
            IrBinOp::Shr | IrBinOp::Ushr if a >= 0 && c == d && (0..31).contains(&c) => {
                Range::between(a >> c, b >> c)
            }
            _ => return Value::Integer(Range::between(ty.0, ty.1)),
        };
        self.unwrapped(facts, range, ty)
    }

    /// Run `expression` and answer its value.
    fn eval(&mut self, state: &mut State, expression: ExprId) -> Value {
        if state.is_none() {
            return Value::Unknown;
        }
        let ir = self.ir;
        if let Some(&operation) = self.operations.get(&expression) {
            return self.array_operation(state, expression, operation);
        }
        match ir.expr(expression) {
            IrExpr::Const(constant) => match *constant {
                IrConst::Byte(value) => Value::Integer(Range::constant(value.into())),
                IrConst::Short(value) => Value::Integer(Range::constant(value.into())),
                IrConst::Int(value) => Value::Integer(Range::constant(value.into())),
                IrConst::Long(value) => Value::Integer(Range::constant(value.into())),
                _ => Value::Unknown,
            },
            IrExpr::GetValue(slot) => self.read(*slot),
            IrExpr::Variable {
                index, init, ty, ..
            } => {
                let value = init.map_or(Value::Unknown, |init| self.eval(state, init));
                if slot_kind(*ty).is_some() {
                    self.assign(state, *index, value);
                }
                Value::Unknown
            }
            IrExpr::SetValue { var, value } => {
                let value = self.eval(state, *value);
                self.assign(state, *var, value);
                Value::Unknown
            }
            IrExpr::Block { stmts, value } => {
                for &statement in stmts {
                    self.eval(state, statement);
                }
                value.map_or(Value::Unknown, |value| self.eval(state, value))
            }
            IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } => {
                if comparison(*op) {
                    let (yes, no) = self.condition(state.take(), expression);
                    *state = Facts::either(yes, no);
                    return Value::Unknown;
                }
                let (left, right) = self.operands(state, *lhs, *rhs);
                let ty = ir.checked_type(expression).unwrap_or(Ty::Unit);
                self.arithmetic(state, *op, left, right, ty)
            }
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } => {
                let value = self.eval(state, *arg);
                match (value, integer_range(*type_operand), &*state) {
                    (Value::Integer(range), Some(ty), Some(facts)) => {
                        self.unwrapped(facts, range, ty)
                    }
                    (value @ Value::Array(_), _, _) if slot_kind(*type_operand).is_some() => value,
                    _ => Value::Unknown,
                }
            }
            IrExpr::NewArray { size, .. } => Value::Array(self.allocated_length(state, *size)),
            IrExpr::Vararg {
                spreads, elements, ..
            } => {
                for &element in elements {
                    self.eval(state, element);
                }
                if spreads.contains(&true) {
                    Value::Array(Range::between(0, MAX_LENGTH))
                } else {
                    Value::Array(Range::constant(elements.len() as i128))
                }
            }
            IrExpr::When { .. } if ir.checked_type(expression) != Some(Ty::Boolean) => {
                self.when(state, expression);
                Value::Unknown
            }
            IrExpr::When { .. } => {
                let (yes, no) = self.condition(state.take(), expression);
                *state = Facts::either(yes, no);
                Value::Unknown
            }
            IrExpr::While { .. } => {
                self.while_loop(state, expression);
                Value::Unknown
            }
            IrExpr::Break { label, .. } => {
                self.leave(state, label.as_deref(), false);
                Value::Unknown
            }
            IrExpr::Continue { label } => {
                self.leave(state, label.as_deref(), true);
                Value::Unknown
            }
            IrExpr::Return(value) => {
                if let Some(value) = value {
                    self.eval(state, *value);
                }
                *state = None;
                Value::Unknown
            }
            IrExpr::Throw { operand } => {
                self.eval(state, *operand);
                *state = None;
                Value::Unknown
            }
            IrExpr::Try {
                body,
                catches,
                finally,
                ..
            } => {
                // A handler may start anywhere in the body, so it knows nothing the body writes.
                let mut parts = vec![*body];
                parts.extend(catches.iter().map(|catch| catch.body));
                let mut unknown = state.clone();
                for slot in written_slots(ir, &[expression]) {
                    self.assign(&mut unknown, slot, Value::Unknown);
                }
                let mut body_state = state.clone();
                self.eval(&mut body_state, *body);
                for catch in catches {
                    let mut handler = unknown.clone();
                    self.eval(&mut handler, catch.body);
                }
                if let Some(finally) = finally {
                    let mut last = unknown.clone();
                    self.eval(&mut last, *finally);
                }
                *state = unknown;
                Value::Unknown
            }
            // A lambda's body numbers its own values; only the captures are read here.
            IrExpr::Lambda { captures, .. } => {
                for &capture in captures {
                    self.eval(state, capture);
                }
                Value::Unknown
            }
            // An operation the backend still resolves: the order it evaluates its operands in is
            // its own, so none of them learns from another and what any of them writes is unknown.
            IrExpr::Checked(_) => {
                let written = written_slots(ir, &[expression]);
                for &slot in &written {
                    self.assign(state, slot, Value::Unknown);
                }
                for child in children_of(ir, expression) {
                    let mut branch = state.clone();
                    self.eval(&mut branch, child);
                }
                self.typed(expression)
            }
            // These evaluate their children once each, in the order `for_each_child` names them,
            // and transfer control nowhere themselves. Every kind is listed, so that a new one is
            // classified before it can be walked.
            IrExpr::BottomValue { .. }
            | IrExpr::CallableReference(_)
            | IrExpr::ClassConst { .. }
            | IrExpr::KClassLiteral { .. }
            | IrExpr::LocalPropertyReference(_)
            | IrExpr::LocalDelegateAccess(_)
            | IrExpr::SingletonValue { .. }
            | IrExpr::Call { .. }
            | IrExpr::TypeOp { .. }
            | IrExpr::Equality { .. }
            | IrExpr::PrimitiveNeg { .. }
            | IrExpr::StringConcat(..)
            | IrExpr::PropertyRead { .. }
            | IrExpr::PropertyWrite { .. }
            | IrExpr::EnclosingInstance { .. }
            | IrExpr::GetField { .. }
            | IrExpr::LateinitInitialized { .. }
            | IrExpr::SetField { .. }
            | IrExpr::GetStatic(_)
            | IrExpr::SetStatic { .. }
            | IrExpr::New { .. }
            | IrExpr::MethodCall { .. }
            | IrExpr::EnumEntry { .. }
            | IrExpr::StaticInstance { .. }
            | IrExpr::ExternalStaticField { .. }
            | IrExpr::EnumValues { .. }
            | IrExpr::EnumValueOf { .. }
            | IrExpr::EnumEntries { .. }
            | IrExpr::RunClassActivation(_)
            | IrExpr::EnumConstant { .. }
            | IrExpr::EnumAllocation { .. }
            | IrExpr::EnumEntriesList { .. }
            | IrExpr::NoSuchEnumConstant { .. }
            | IrExpr::EnumSwitchOrdinal { .. }
            | IrExpr::EnumSwitchKey { .. }
            | IrExpr::ReifiedClassMarker { .. }
            | IrExpr::ReifiedTypeOp { .. }
            | IrExpr::UnitInstance
            | IrExpr::NoResult
            | IrExpr::CurrentContinuation
            | IrExpr::InlineFrameMarker
            | IrExpr::AbsentArgument { .. }
            | IrExpr::InvokeFunction { .. }
            | IrExpr::NotNullAssert { .. }
            | IrExpr::LateinitCheck { .. }
            | IrExpr::ExternalStaticInstance { .. }
            | IrExpr::RefNew { .. }
            | IrExpr::RefGet { .. }
            | IrExpr::RefSet { .. }
            | IrExpr::ForwardedSuperArgument { .. }
            | IrExpr::LocalClassDeclaration(_) => {
                for child in children_of(ir, expression) {
                    self.eval(state, child);
                }
                self.typed(expression)
            }
            // A root with one of these is not walked at all.
            IrExpr::SetFrameResult { .. } | IrExpr::PluginPlaceholder { .. } => {
                self.unmodeled = true;
                Value::Unknown
            }
        }
    }

    /// What is known of an expression by its type alone.
    fn typed(&self, expression: ExprId) -> Value {
        match self.ir.checked_type(expression).and_then(integer_range) {
            Some((min, max)) => Value::Integer(Range::between(min, max)),
            None => Value::Unknown,
        }
    }

    /// Run the size of an allocation and answer the length of the array it yields. A negative size
    /// yields none, and a sum or difference that wraps past `Int.MAX_VALUE` is negative, so where
    /// its mathematical value cannot wrap below `Int.MIN_VALUE` the length is that value.
    fn allocated_length(&mut self, state: &mut State, size: ExprId) -> Range {
        let ir = self.ir;
        let mathematical = match ir.expr(size) {
            IrExpr::PrimitiveBinOp {
                op: op @ (IrBinOp::Add | IrBinOp::Sub),
                lhs,
                rhs,
                ..
            } if ir.checked_type(size) == Some(Ty::Int) => {
                let (op, lhs, rhs) = (*op, *lhs, *rhs);
                match (self.operands(state, lhs, rhs), &*state) {
                    ((Value::Integer(left), Value::Integer(right)), Some(facts)) => {
                        let sum = combined(facts, op, left, right);
                        let (min, max) = sum.numeric(facts);
                        (min >= i32::MIN.into() && max <= u32::MAX.into()).then_some(sum)
                    }
                    _ => None,
                }
            }
            _ => match self.eval(state, size) {
                Value::Integer(range) => Some(range),
                _ => None,
            },
        };
        match mathematical {
            Some(mut length) => {
                length.lower.push((Term::ZERO, 0));
                length.upper.push((Term::ZERO, MAX_LENGTH));
                length
            }
            None => Range::between(0, MAX_LENGTH),
        }
    }

    /// Two operands in order. Where the second writes a slot the first was read from, the first
    /// keeps only what is left of it.
    fn operands(&mut self, state: &mut State, lhs: ExprId, rhs: ExprId) -> (Value, Value) {
        let mut left = self.eval(state, lhs);
        if matches!(self.ir.expr(rhs), IrExpr::Const(_) | IrExpr::GetValue(_)) {
            return (left, self.eval(state, rhs));
        }
        let written = written_slots(self.ir, &[rhs])
            .into_iter()
            .filter_map(|slot| self.term(slot))
            .collect::<Vec<_>>();
        if let Value::Integer(range) | Value::Array(range) = &mut left {
            let stale = |&(term, _): &(Term, i128)| !written.contains(&term);
            range.upper.retain(stale);
            range.lower.retain(stale);
        }
        let right = self.eval(state, rhs);
        (left, right)
    }

    fn array_operation(
        &mut self,
        state: &mut State,
        expression: ExprId,
        operation: ArrayOperation,
    ) -> Value {
        let (array, index, value) = match operation {
            ArrayOperation::Length { array } => {
                return match self.eval(state, array) {
                    Value::Array(length) => Value::Integer(length),
                    _ => Value::Integer(Range::between(0, MAX_LENGTH)),
                };
            }
            ArrayOperation::Read { array, index } => (array, index, None),
            ArrayOperation::Write {
                array,
                index,
                value,
            } => (array, index, Some(value)),
        };
        let (length, index_value) = self.operands(state, array, index);
        {
            let inside = match (&length, &index_value, &*state) {
                (Value::Array(length), Value::Integer(index), Some(facts)) => {
                    holds_order(facts, &Range::constant(0), index)
                        && holds_order(facts, index, &length.clone().shifted(-1, -1))
                }
                (_, _, None) => true,
                _ => false,
            };
            *self.accesses.entry(expression).or_insert(true) &= inside;
        }
        if let Some(value) = value {
            self.eval(state, value);
        }
        match self.ir.checked_type(expression).and_then(integer_range) {
            Some((min, max)) if value.is_none() => Value::Integer(Range::between(min, max)),
            _ => Value::Unknown,
        }
    }

    /// The state where the Boolean `expression` answers `true`, and where it answers `false`.
    fn condition(&mut self, mut state: State, expression: ExprId) -> (State, State) {
        let ir = self.ir;
        if state.is_none() {
            return (None, None);
        }
        match ir.expr(expression) {
            IrExpr::Const(IrConst::Boolean(true)) => (state, None),
            IrExpr::Const(IrConst::Boolean(false)) => (None, state),
            IrExpr::Block {
                stmts,
                value: Some(value),
            } => {
                for &statement in stmts {
                    self.eval(&mut state, statement);
                }
                self.condition(state, *value)
            }
            IrExpr::When { branches, .. } => {
                let (mut yes, mut no) = (None, None);
                for &(guard, result) in branches {
                    let (taken, skipped) = match guard {
                        Some(guard) => self.condition(state.take(), guard),
                        None => (state.take(), None),
                    };
                    let (result_yes, result_no) = self.condition(taken, result);
                    yes = Facts::either(yes, result_yes);
                    no = Facts::either(no, result_no);
                    state = skipped;
                }
                (yes, Facts::either(no, state))
            }
            IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } if comparison(*op) => {
                let (op, lhs, rhs) = (*op, *lhs, *rhs);
                // `!x` is `x == false`.
                if let (IrBinOp::Eq | IrBinOp::Ne, IrExpr::Const(IrConst::Boolean(expected))) =
                    (op, ir.expr(rhs))
                {
                    let (yes, no) = self.condition(state, lhs);
                    return if *expected == (op == IrBinOp::Eq) {
                        (yes, no)
                    } else {
                        (no, yes)
                    };
                }
                // An ordering of two integers is their `compareTo` against zero.
                if let (
                    IrExpr::Call {
                        callee,
                        dispatch_receiver: Some(first),
                        args,
                    },
                    IrExpr::Const(IrConst::Int(0)),
                ) = (ir.expr(lhs), ir.expr(rhs))
                {
                    if let (
                        Callee::Intrinsic {
                            operation: IrIntrinsic::PrimitiveCompare { .. },
                            ..
                        },
                        &[second],
                    ) = (&**callee, args.as_slice())
                    {
                        return match self.operands(&mut state, *first, second) {
                            (Value::Integer(left), Value::Integer(right)) => {
                                compared(state, op, &left, &right)
                            }
                            _ => (state.clone(), state),
                        };
                    }
                }
                match self.operands(&mut state, lhs, rhs) {
                    (Value::Integer(left), Value::Integer(right)) => {
                        compared(state, op, &left, &right)
                    }
                    _ => (state.clone(), state),
                }
            }
            _ => {
                self.eval(&mut state, expression);
                (state.clone(), state)
            }
        }
    }

    fn when(&mut self, state: &mut State, expression: ExprId) {
        let IrExpr::When { branches, .. } = self.ir.expr(expression) else {
            unreachable!("only a `when` is walked as one");
        };
        let mut current = state.take();
        let mut joined = None;
        for &(guard, result) in branches {
            let (mut taken, skipped) = match guard {
                Some(guard) => self.condition(current.take(), guard),
                None => (current.take(), None),
            };
            self.eval(&mut taken, result);
            joined = Facts::either(joined, taken);
            current = skipped;
        }
        *state = Facts::either(joined, current);
    }

    fn leave(&mut self, state: &mut State, label: Option<&str>, to_continue: bool) {
        let target = match label {
            Some(label) => self
                .loops
                .iter_mut()
                .rev()
                .find(|exits| exits.label.as_deref() == Some(label)),
            None => self.loops.last_mut(),
        };
        let left = state.take();
        let Some(exits) = target else {
            self.unmodeled = true;
            return;
        };
        let into = if to_continue {
            &mut exits.continues
        } else {
            &mut exits.breaks
        };
        *into = Facts::either(into.take(), left);
    }

    /// One pass over a loop from the facts that hold each time it starts over. Answers the facts
    /// that hold when it starts over again, and those that hold once it is left.
    fn iteration(&mut self, head: State, expression: ExprId) -> (State, State) {
        let IrExpr::While {
            cond,
            body,
            update,
            post_test,
            label,
            ..
        } = self.ir.expr(expression)
        else {
            unreachable!("only a loop is iterated");
        };
        // The loop's exits are collected while its condition is walked too: a `break` or `continue`
        // there leaves or restarts this loop.
        self.loops.push(LoopExits {
            label: label.clone(),
            breaks: None,
            continues: None,
        });
        let (mut current, mut exit) = if *post_test {
            (head, None)
        } else {
            self.condition(head, *cond)
        };
        self.eval(&mut current, *body);
        let exits = self.loops.last_mut().expect("pushed above");
        // In a pre-tested loop this holds the condition's `continue`s too, which start over.
        let mut next = Facts::either(current, exits.continues.take());
        if let Some(update) = update {
            self.eval(&mut next, *update);
        }
        if *post_test {
            let (mut again, mut done) = self.condition(next.clone(), *cond);
            let exits = self.loops.last_mut().expect("pushed above");
            if exits.continues.take().is_some() {
                // A `continue` in a post-tested condition starts the condition over, after
                // whatever part of it ran. Only the slots it writes can have changed since.
                for slot in written_slots(self.ir, &[*cond]) {
                    self.assign(&mut next, slot, Value::Unknown);
                }
                (again, done) = self.condition(next, *cond);
            }
            next = again;
            exit = done;
        }
        let exits = self.loops.pop().expect("pushed above");
        (next, Facts::either(exit, exits.breaks))
    }

    /// A loop keeps the relations that hold when it is entered and again each time it starts over,
    /// given that they held before. They are assumed here and checked against both; one that does
    /// not hold is weakened or given up, and calls for another pass over the whole declaration.
    fn while_loop(&mut self, state: &mut State, expression: ExprId) {
        let Some(entry) = state.take() else {
            return;
        };
        let shape = match self.shapes.remove(&expression) {
            Some(shape) => shape,
            None => LoopShape {
                written: written_slots(self.ir, &[expression]),
                innermost: !value_namespace_expressions(self.ir, expression)
                    .into_iter()
                    .any(|inner| {
                        inner != expression && matches!(self.ir.expr(inner), IrExpr::While { .. })
                    }),
            },
        };
        let mut kept = match self.kept.remove(&expression) {
            Some(kept) => kept,
            None => self.candidates(&entry, expression, &shape.written),
        };
        let repeats = self.loops.is_empty() || shape.innermost;
        let weakened_before = std::mem::take(&mut self.weakened);
        let exit = loop {
            // Only what the back edge gives up calls for another iteration: what entry gives up
            // is dropped before anything assumes it.
            self.keep_holding(&entry, &mut kept);
            let mut head = Some(entry.clone());
            for &slot in &shape.written {
                self.assign(&mut head, slot, Value::Unknown);
            }
            for &(left, right, bound) in &kept {
                if let Some(facts) = &mut head {
                    if !facts.assume(left, right, bound) {
                        head = None;
                    }
                }
            }
            let (next, exit) = self.iteration(head, expression);
            if let Some(next) = next {
                self.weakened |= self.keep_holding(&next, &mut kept);
            }
            if !(repeats && std::mem::take(&mut self.weakened)) {
                break exit;
            }
        };
        self.weakened |= weakened_before;
        self.shapes.insert(expression, shape);
        self.kept.insert(expression, kept);
        *state = exit;
    }

    /// The relations a loop might keep: between each slot it writes and each term it reads, as
    /// close as they are on entry.
    fn candidates(
        &self,
        entry: &Facts,
        expression: ExprId,
        written: &BTreeSet<u32>,
    ) -> Vec<(Term, Term, i128)> {
        let mut terms = BTreeSet::from([Term::ZERO.0]);
        for inner in value_namespace_expressions(self.ir, expression) {
            if let IrExpr::GetValue(slot) = self.ir.expr(inner) {
                terms.extend(self.term(*slot).map(|term| term.0));
            }
        }
        let moving = written
            .iter()
            .filter_map(|slot| match *self.slots.get(slot)? {
                (SlotKind::Integer { .. }, term) => Some(term),
                (SlotKind::Array, _) => None,
            })
            .collect::<Vec<_>>();
        terms.extend(moving.iter().map(|term| term.0));
        let mut candidates = BTreeMap::new();
        for &moved in &moving {
            for &term in &terms {
                let term = Term(term);
                for (left, right) in [(moved, term), (term, moved)] {
                    if left == right {
                        continue;
                    }
                    // One short of equal is the closest a loop's bound is asked for.
                    if let Some(on_entry) = entry.bound(left, right) {
                        candidates.insert((left.0, right.0), on_entry.max(-1));
                    }
                }
            }
        }
        candidates
            .into_iter()
            .map(|((left, right), bound)| (Term(left), Term(right), bound))
            .collect()
    }

    /// Drop from `kept` what `next` does not show, or weaken it to a bound that still says
    /// something. Answers whether it changed.
    fn keep_holding(&self, next: &Facts, kept: &mut Vec<(Term, Term, i128)>) -> bool {
        let mut changed = false;
        kept.retain_mut(|(left, right, bound)| {
            if next.implies(*left, *right, *bound) {
                return true;
            }
            changed = true;
            let Some(follows) = next.bound(*left, *right) else {
                return false;
            };
            // Equal, then room for one more step inside the slot's type.
            let room = self.room_to_step(*left, *right);
            match [Some(0), room]
                .into_iter()
                .flatten()
                .find(|&weaker| *bound < weaker && follows <= weaker)
            {
                Some(weaker) => {
                    *bound = weaker;
                    true
                }
                None => false,
            }
        });
        changed
    }

    /// The bound of `left - right` that says a slot compared with zero can still step by one
    /// without wrapping.
    fn room_to_step(&self, left: Term, right: Term) -> Option<i128> {
        let range = |term| {
            self.slots.values().find_map(|&(kind, found)| match kind {
                SlotKind::Integer { min, max } if found == term => Some((min, max)),
                _ => None,
            })
        };
        if right == Term::ZERO {
            Some(range(left)?.1 - 1)
        } else if left == Term::ZERO {
            Some(-(range(right)?.0 + 1))
        } else {
            None
        }
    }
}

fn comparison(op: IrBinOp) -> bool {
    matches!(
        op,
        IrBinOp::Lt | IrBinOp::Le | IrBinOp::Gt | IrBinOp::Ge | IrBinOp::Eq | IrBinOp::Ne
    )
}
