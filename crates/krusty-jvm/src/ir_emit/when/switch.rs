//! kotlinc's `SwitchGenerator`: a `when` comparing one local or literal string against constants
//! can dispatch through a JVM switch. An `Int`, `UInt`, or `Char` local switches on its value; a
//! `String` switches on its `hashCode()` and resolves each hash bucket with `equals`.

use super::*;
use krusty::kt_string::KtString;

mod type_switch;

/// A switch subject, its dispatch, the bodies of the branches a case still reaches, and the
/// optional final `else` body.
pub(in crate::ir_emit) struct SwitchPlan {
    subject: u32,
    literal_subject_line: Option<u32>,
    /// The line of an `if` that dispatches through a type switch: kotlinc's `SwitchGenerator`
    /// marks it on the switch instruction, after the subject and the bootstrap call.
    pub(super) switch_line: Option<u32>,
    dispatch: Dispatch,
    bodies: Vec<u32>,
    default: Option<u32>,
    /// An exhaustive `when` without `else` gets fir2ir's `else -> throw
    /// NoWhenBranchMatchedException()`, at the `when`'s line when it has one.
    pub(super) no_branch_matched: Option<Option<u32>>,
}

enum Dispatch {
    /// Each distinct key, in source order, with the branch it selects.
    Int(Vec<(i32, usize)>),
    String(StringDispatch),
    Type(type_switch::TypeDispatch),
}

/// `StringSwitch`: the hash buckets in the iteration order of kotlinc's `HashMap<Integer, …>`, each
/// holding its strings in source order as the constant to load and the branch it selects.
struct StringDispatch {
    nullable: bool,
    null_branch: Option<usize>,
    buckets: Vec<(i32, Vec<(u32, usize)>)>,
}

/// One clause's constant.
#[derive(PartialEq)]
enum Key {
    Int(i32),
    String(KtString),
    Null,
}

/// The kind of local a switch can dispatch on.
#[derive(Clone, Copy, PartialEq)]
enum SubjectKind {
    Int,
    UInt,
    Char,
    String,
}

impl Emitter<'_> {
    pub(in crate::ir_emit) fn switch_plan(
        &self,
        expression: u32,
        branches: &[(Option<u32>, u32)],
    ) -> Option<SwitchPlan> {
        self.constant_switch_plan(expression, branches).or_else(|| {
            if self.expression_modes.type_switches {
                self.type_switch_plan(branches)
            } else {
                None
            }
        })
    }

    /// Flatten a chained `if ... else if ... else ...` into sequential `(condition, body)`
    /// branches, matching kotlinc's `SwitchGenerator` (`if` chains without intervening blocks or
    /// `when` expressions).
    fn flattened_if_branches(
        &self,
        expression: u32,
        branches: &[(Option<u32>, u32)],
    ) -> Option<Vec<(Option<u32>, u32)>> {
        if !matches!(
            self.ir.expr(expression),
            IrExpr::When {
                origin: krusty::ir::IrWhenOrigin::If,
                ..
            }
        ) {
            return None;
        }
        let mut flat = Vec::new();
        let mut current = branches;
        let mut chained = false;
        loop {
            let Some((None, last_body)) = current.last().copied() else {
                flat.extend_from_slice(current);
                break;
            };
            flat.extend_from_slice(&current[..current.len() - 1]);
            let mut next = last_body;
            while let IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } = self.ir.expr(next)
            {
                next = *arg;
            }
            if !self.machine_suspensions.contains_key(&next) {
                if let IrExpr::When {
                    branches: inner,
                    origin: krusty::ir::IrWhenOrigin::If,
                } = self.ir.expr(next)
                {
                    current = inner;
                    chained = true;
                    continue;
                }
            }
            flat.push((None, last_body));
            break;
        }
        chained.then_some(flat)
    }

    /// Every clause compares the same subject against a constant. Duplicate keys and branches
    /// with no remaining keys are unreachable. Local strings switch with at least three hash
    /// buckets, while literal strings switch with any non-empty bucket set.
    fn constant_switch_plan(
        &self,
        expression: u32,
        branches: &[(Option<u32>, u32)],
    ) -> Option<SwitchPlan> {
        let flattened = self.flattened_if_branches(expression, branches);
        let branches = flattened.as_deref().unwrap_or(branches);
        let mut subject = None;
        let mut cases: Vec<(Key, u32, usize)> = Vec::new();
        let mut bodies = Vec::new();
        let mut default = None;
        for (index, (cond, body)) in branches.iter().enumerate() {
            let Some(cond) = cond else {
                if index + 1 != branches.len() {
                    return None;
                }
                default = Some(*body);
                continue;
            };
            let mut clauses = Vec::new();
            self.switch_clauses(*cond, &mut clauses);
            let branch = bodies.len();
            let mut reachable = false;
            for clause in clauses {
                let (read, constant) = self.switch_clause(clause)?;
                match subject {
                    None => subject = Some(read),
                    Some(first) if self.same_switch_subject(first, read) => {}
                    Some(_) => return None,
                }
                let key = self.switch_key(constant)?;
                if cases.iter().all(|(seen, _, _)| *seen != key) {
                    cases.push((key, constant, branch));
                    reachable = true;
                }
            }
            if reachable {
                bodies.push(*body);
            }
        }
        let subject = subject?;
        let literal = matches!(self.ir.expr(subject), IrExpr::Const(IrConst::String(_)));
        if literal && !self.ir.whens.temporary_subjects.contains(&expression) {
            return None;
        }
        // A string subject's checked type says whether it may be null, including platform types.
        // `UInt` shares `Int`'s JVM carrier, so checked logical type distinguishes it from `Int`.
        let kind = match (self.ir.expr(subject), self.value_ty(subject)) {
            (IrExpr::GetValue(_), Ty::Int | Ty::UInt) => {
                if self
                    .ir
                    .logical_type(subject)
                    .is_some_and(|ty| ty.canonical_semantic() == Ty::UInt)
                    || self.value_ty(subject) == Ty::UInt
                {
                    SubjectKind::UInt
                } else {
                    SubjectKind::Int
                }
            }
            (IrExpr::GetValue(_), Ty::Char) => SubjectKind::Char,
            (IrExpr::GetValue(_) | IrExpr::Const(IrConst::String(_)), Ty::String) => {
                SubjectKind::String
            }
            _ => return None,
        };
        let dispatch = match kind {
            SubjectKind::Int | SubjectKind::UInt | SubjectKind::Char => Dispatch::Int(
                cases
                    .into_iter()
                    .map(|(key, constant, branch)| match key {
                        Key::Int(key) if self.int_key_kind(constant) == Some(kind) => {
                            Some((key, branch))
                        }
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?,
            ),
            SubjectKind::String => Dispatch::String(StringDispatch::new(
                self.ir.logical_type(subject)?.admits_null(),
                cases,
            )?),
        };
        let enough = match &dispatch {
            Dispatch::Int(cases) => cases.len() > 1,
            Dispatch::String(strings) => strings.buckets.len() > if literal { 0 } else { 2 },
            Dispatch::Type(_) => unreachable!("a constant switch has no type cases"),
        };
        let literal_subject_line = if literal {
            self.ir.whens.source_lines.get(&expression).copied()
        } else {
            None
        };
        enough.then_some(SwitchPlan {
            subject,
            literal_subject_line,
            switch_line: None,
            dispatch,
            bodies,
            default,
            no_branch_matched: None,
        })
    }

    /// The clauses of a branch condition: the leaves of an `||` chain, or the condition itself.
    fn switch_clauses(&self, condition: u32, clauses: &mut Vec<u32>) {
        if self.ir.short_circuits.get(&condition) == Some(&krusty::ir::IrShortCircuitKind::Or) {
            if let IrExpr::When { branches, .. } = self.ir.expr(condition) {
                if let [(Some(first), _), (None, rest)] = branches.as_slice() {
                    self.switch_clauses(*first, clauses);
                    self.switch_clauses(*rest, clauses);
                    return;
                }
            }
        }
        clauses.push(condition);
    }

    /// The two sides of a candidate switch equality.
    fn switch_clause(&self, clause: u32) -> Option<(u32, u32)> {
        match self.ir.expr(clause) {
            IrExpr::PrimitiveBinOp {
                op: IrBinOp::Eq,
                lhs,
                rhs,
                ..
            }
            | IrExpr::Equality {
                op: IrBinOp::Eq,
                mode: krusty::ir::EqualityMode::Primitive | krusty::ir::EqualityMode::Structural,
                lhs,
                rhs,
            } => Some((*lhs, *rhs)),
            _ => None,
        }
    }

    fn same_switch_subject(&self, first: u32, next: u32) -> bool {
        match (self.ir.expr(first), self.ir.expr(next)) {
            (IrExpr::GetValue(first), IrExpr::GetValue(next)) => first == next,
            (IrExpr::Const(IrConst::String(first)), IrExpr::Const(IrConst::String(next))) => {
                first == next
            }
            _ => false,
        }
    }

    fn switch_key(&self, constant: u32) -> Option<Key> {
        Some(match self.ir.expr(constant) {
            IrExpr::Const(IrConst::Int(key)) => Key::Int(*key),
            IrExpr::Const(IrConst::UInt(key)) => Key::Int(*key as i32),
            IrExpr::Const(IrConst::Char(key)) => Key::Int(i32::from(*key)),
            IrExpr::Const(IrConst::String(key)) => Key::String(key.clone()),
            IrExpr::Const(IrConst::Null) => Key::Null,
            IrExpr::EnumSwitchKey { classifier, name } => {
                Key::Int(self.enum_switch_key(*classifier, name))
            }
            _ => return None,
        })
    }

    /// Which subject an integral constant can be a key of.
    fn int_key_kind(&self, constant: u32) -> Option<SubjectKind> {
        match self.ir.expr(constant) {
            IrExpr::Const(IrConst::Int(_)) | IrExpr::EnumSwitchKey { .. } => Some(SubjectKind::Int),
            IrExpr::Const(IrConst::UInt(_)) => Some(SubjectKind::UInt),
            IrExpr::Const(IrConst::Char(_)) => Some(SubjectKind::Char),
            _ => None,
        }
    }

    /// The line a source `if` marks on its type switch instead of at its start, when it
    /// dispatches that way.
    pub(in crate::ir_emit) fn if_type_switch_line(&self, expression: u32) -> Option<u32> {
        let IrExpr::When {
            branches,
            origin: krusty::ir::IrWhenOrigin::If,
        } = self.ir.expr(expression)
        else {
            return None;
        };
        let plan = self.switch_plan(expression, branches)?;
        matches!(plan.dispatch, Dispatch::Type(_))
            .then(|| self.ir.source_line(expression))
            .flatten()
    }

    /// Emit the dispatch, then the reachable branch bodies in source order with `else` last.
    pub(in crate::ir_emit) fn emit_switch(
        &mut self,
        plan: &SwitchPlan,
        coerces_to_unit: bool,
        emission: Emission,
        code: &mut CodeBuilder,
    ) {
        let default = code.new_label();
        let branch_labels: Vec<Label> = plan.bodies.iter().map(|_| code.new_label()).collect();
        let type_switch_index = matches!(plan.dispatch, Dispatch::Type(_))
            .then(|| self.frame.enter_temp(TempRole::TypeSwitchIndex, Ty::Int));
        for &label in branch_labels.iter().chain(std::iter::once(&default)) {
            self.record_label_assignment_state(label, code);
        }
        // The JVM substitutes the initializer at the subject's own position. The
        // bucket comparisons themselves have no source line.
        if let Some(line) = plan.literal_subject_line {
            code.mark_line(line);
        }
        match &plan.dispatch {
            Dispatch::Int(cases) => {
                // kotlinc loads the `when`'s subject once, not a condition's read of it, so the
                // load carries none of the conditions' source lines.
                self.emit_switch_subject(plan.subject, code);
                let cases: Vec<(i32, Label)> = cases
                    .iter()
                    .map(|(key, branch)| (*key, branch_labels[*branch]))
                    .collect();
                emit_int_switch(&cases, default, code);
            }
            Dispatch::Type(types) => self.emit_type_dispatch(
                plan.subject,
                (types, plan.switch_line),
                &branch_labels,
                default,
                code,
            ),
            Dispatch::String(strings) => {
                self.emit_string_dispatch(plan.subject, strings, &branch_labels, default, code)
            }
        }

        let merge = emission.terminal_target.unwrap_or(emission.end);
        for (label, body) in branch_labels.iter().zip(&plan.bodies) {
            self.bind(*label, code);
            code.restore_stack(&emission.entry_stack);
            if self.emit_switch_body(*body, coerces_to_unit, &emission, code) {
                code.goto(merge);
            }
        }
        self.bind(default, code);
        code.restore_stack(&emission.entry_stack);
        match plan.default {
            Some(body) => {
                if self.emit_switch_body(body, coerces_to_unit, &emission, code)
                    && emission.terminal_target.is_some()
                {
                    code.goto(merge);
                }
            }
            None => match plan.no_branch_matched {
                Some(line) => {
                    if let Some(line) = line {
                        code.mark_line(line);
                    }
                    self.emit_no_when_branch_matched(code);
                }
                None => {
                    if emission.terminal_target.is_some() {
                        code.goto(merge);
                    }
                }
            },
        }
        if let Some(index) = type_switch_index {
            self.frame.leave_temp(index);
        }
        if emission.terminal_target.is_none() {
            self.bind(emission.end, code);
        }
    }

    /// Load a subject read or a key constant without the source line its node carries.
    fn emit_switch_subject(&mut self, operand: u32, code: &mut CodeBuilder) {
        let node = self.ir.expr(operand).clone();
        self.emit_value_node(operand, &node, code);
    }

    /// `StringSwitch.genSwitch`: a `null` subject goes to the `null` case or the default, any
    /// other switches on its hash, and each bucket tests its strings with `equals` in source
    /// order before falling to the default.
    fn emit_string_dispatch(
        &mut self,
        subject: u32,
        strings: &StringDispatch,
        branch_labels: &[Label],
        default: Label,
        code: &mut CodeBuilder,
    ) {
        if strings.nullable {
            self.emit_switch_subject(subject, code);
            code.ifnull(
                strings
                    .null_branch
                    .map_or(default, |branch| branch_labels[branch]),
            );
        }
        self.emit_switch_subject(subject, code);
        let hash_code = self.cw.methodref("java/lang/String", "hashCode", "()I");
        code.invokevirtual(hash_code, 0, 1);
        let bucket_labels: Vec<Label> = strings.buckets.iter().map(|_| code.new_label()).collect();
        for &label in &bucket_labels {
            self.record_label_assignment_state(label, code);
        }
        let cases: Vec<(i32, Label)> = strings
            .buckets
            .iter()
            .zip(&bucket_labels)
            .map(|((hash, _), label)| (*hash, *label))
            .collect();
        emit_int_switch(&cases, default, code);
        for ((_, entries), label) in strings.buckets.iter().zip(bucket_labels) {
            self.bind(label, code);
            let bucket_stack = code.stack_snapshot();
            for &(constant, branch) in entries {
                // Neither read carries a source line: the bucket belongs to the `when`'s line.
                self.emit_switch_subject(subject, code);
                self.emit_switch_subject(constant, code);
                let equals =
                    self.cw
                        .methodref("java/lang/String", "equals", "(Ljava/lang/Object;)Z");
                code.invokevirtual(equals, 1, 1);
                code.ifne(branch_labels[branch]);
            }
            code.goto(default);
            code.restore_stack(&bucket_stack);
        }
    }

    /// Emit one case body and report whether it reaches the merge.
    fn emit_switch_body(
        &mut self,
        body: u32,
        coerces_to_unit: bool,
        emission: &Emission,
        code: &mut CodeBuilder,
    ) -> bool {
        if emission.is_stmt {
            self.emit(body, code);
            !self.discarding_diverges(body)
        } else if matches!(self.ir.expr(body), IrExpr::Block { stmts, value } if stmts.is_empty() && value.is_none())
        {
            // An empty arm of a `Unit` switch has no statement to carry a line: kotlinc
            // materializes its `Unit` on the line before it.
            let unit = self.cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
            code.getstatic(unit, 1);
            true
        } else if let Some(operand) = coerces_to_unit
            .then(|| {
                emission
                    .discarded_join
                    .then(|| self.unit_coercion_operand(body))
                    .flatten()
            })
            .flatten()
        {
            if self.ir.calls_default_stub(operand) {
                // The stub's erased result is narrowed to `Unit` in front of the join's `pop`.
                self.emit_value(operand, code);
                let completes = !self.diverges(operand);
                if completes {
                    let unit = self.cw.class_ref("kotlin/Unit");
                    code.checkcast(unit);
                }
                return completes;
            }
            // A joined `Unit` that is only popped is not read, so the coercion of an erased generic
            // result to `Unit` casts nothing: kotlinc discards the result where an inlined body
            // produces it and materializes the join's `Unit`.
            self.emit(operand, code);
            let completes = !self.discarding_diverges(operand);
            if completes {
                let unit = self.cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
                code.getstatic(unit, 1);
            }
            completes
        } else if coerces_to_unit && !self.yields_unit(body) {
            // A `when` ending in an open `else -> if` is `Unit` without changing its other arms'
            // types: kotlinc discards such an arm's value and materializes the join's `Unit`.
            self.emit(body, code);
            let completes = !self.discarding_diverges(body);
            if completes {
                let unit = self.cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
                code.getstatic(unit, 1);
            }
            completes
        } else if emission.discarded_join
            && self.emit_local_update_as_arm_value(body, emission.result_ty, code)
        {
            true
        } else {
            self.emit_value(body, code);
            // A branch converted to its consumer here converts from its own type, with no step to
            // the join's between them.
            let source = self.value_ty(body);
            let own_type = emission.branch_cast.is_some_and(|target| {
                !crate::ir_emit::declaration_types::jvm_is_erased_top(ir_ty_to_jvm(&target))
            }) && source.is_reference()
                && emission.result_ty.is_reference();
            let arm_ty = if own_type { source } else { emission.result_ty };
            self.adapt_physical_operand_for(body, source, arm_ty, code);
            let diverges = self.diverges(body);
            // From its own type a branch already is the consumer's where that type names it.
            if let (Some(target), false) = (
                emission.branch_cast.filter(|&target| {
                    !own_type
                        || matches!(
                            self.reference_coercion(arm_ty, target),
                            super::super::operand_representation::ReferenceCoercion::Cast(_)
                        )
                }),
                diverges,
            ) {
                super::super::implicit_reference_coercion::emit(
                    self.ir.expr(body),
                    self.distributed_branch_source(body, arm_ty),
                    target,
                    None,
                    self.cw,
                    code,
                );
            }
            !diverges
        }
    }

    /// The operand an `ImplicitCoercion` to `Unit` wraps.
    fn unit_coercion_operand(&self, body: u32) -> Option<u32> {
        match self.ir.expr(body) {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand: Ty::Unit,
                ..
            } if self.ir.compiled_inline_call(*arg).is_some() => Some(*arg),
            _ => None,
        }
    }

    /// Whether `body`'s own value is `Unit` (or never completes), so it materializes the `Unit` a
    /// switch arm yields itself.
    fn yields_unit(&self, body: u32) -> bool {
        let ty = self.value_ty(body);
        ty == Ty::Unit || ty == Ty::obj("kotlin/Unit") || ty == Ty::Nothing
    }
}

impl StringDispatch {
    fn new(nullable: bool, cases: Vec<(Key, u32, usize)>) -> Option<Self> {
        let mut null_branch = None;
        let mut buckets: Vec<(i32, Vec<(u32, usize)>)> = Vec::new();
        for (key, constant, branch) in cases {
            match key {
                // `null` never reaches the hash switch.
                Key::Null => null_branch = Some(branch),
                Key::String(string) => {
                    let hash = java_string_hash(&string);
                    match buckets.iter_mut().find(|(seen, _)| *seen == hash) {
                        Some((_, entries)) => entries.push((constant, branch)),
                        None => buckets.push((hash, vec![(constant, branch)])),
                    }
                }
                Key::Int(_) => return None,
            }
        }
        hash_map_iteration_order(&mut buckets);
        Some(Self {
            nullable,
            null_branch,
            buckets,
        })
    }
}

/// `tableswitch` when the key range is at most twice the number of keys, else `lookupswitch`.
fn emit_int_switch(cases: &[(i32, Label)], default: Label, code: &mut CodeBuilder) {
    let low = cases.iter().map(|(key, _)| *key).min().expect("keys");
    let high = cases.iter().map(|(key, _)| *key).max().expect("keys");
    let span = i64::from(high) - i64::from(low) + 1;
    if span <= 2 * cases.len() as i64 {
        let mut targets = vec![default; span as usize];
        for (key, label) in cases {
            targets[(i64::from(*key) - i64::from(low)) as usize] = *label;
        }
        code.tableswitch(low, high, default, &targets);
    } else {
        let mut pairs = cases.to_vec();
        pairs.sort_by_key(|(key, _)| *key);
        code.lookupswitch(default, &pairs);
    }
}

/// `java.lang.String.hashCode()`: `s[0]*31^(n-1) + … + s[n-1]` over UTF-16 units, wrapping.
fn java_string_hash(string: &KtString) -> i32 {
    string.units().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// Reorder hash buckets, given in insertion order, as kotlinc's `HashMap<Integer, …>` iterates
/// them.
fn hash_map_iteration_order<T>(buckets: &mut Vec<(i32, T)>) {
    let keys: Vec<i32> = buckets.iter().map(|(hash, _)| *hash).collect();
    let mut slots: Vec<Option<(i32, T)>> = std::mem::take(buckets).into_iter().map(Some).collect();
    *buckets = super::integer_bucket_order::iteration_order(&keys)
        .into_iter()
        .map(|index| slots[index].take().expect("each key iterates once"))
        .collect();
}
