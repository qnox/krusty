//! kotlinc's optimizer pass sequence (`OptimizationMethodVisitor.performTransformations`) over a
//! [`MethodNode`]: one ordered list, [`ORDER`], that names every optimization kotlinc runs and runs
//! the ones krusty has.
//!
//! kotlinc 2.4.20 runs, after its mandatory normalization: `CapturedVars`, `RedundantNullCheck`,
//! `RedundantCheckCast`, `ConstantCondition`, `RedundantBoxing`, `TemporaryVariablesElimination`,
//! `StackPeephole`, `PopBackwardPropagation`, `DeadCode`, `RedundantGoto`, `RedundantNopsCleanup`,
//! `NegatedJumps`, `RedundantCheckcastsBeforeAastore`, then `DeadCode` once more, and closes the
//! slots left unused (`removeUnusedLocalVariables`, which kotlinc also runs after several passes;
//! closing the gaps once at the end numbers the slots the same). A pass krusty does not have yet
//! would be a named step that changes nothing, so the list reads as kotlinc's does. Each step runs
//! over what the one before it left.
//!
//! kotlinc runs the optimizations only over a method whose analysis frames would weigh less than
//! its memory limit (`canBeOptimized`, see [`fits_optimization`]), which it checks once, before
//! the first of them; every other method gets only the final dead-code step, which also closes the
//! unused slots ([`Pass::runs_on_every_method`]).
//!
//! The class-file boundary (`classfile::method_rewrite`) builds the node, supplies the facts only it
//! has ([`PassContext`]), and lays the result out again.

use std::collections::{BTreeMap, BTreeSet};

use super::optimization_limits::fits_optimization;
use super::redundant_boxing::{self, ValueClasses};
use super::{
    captured_vars, checkcasts_before_aastore, constant_conditions, dead_code, local_slots,
    negated_jumps, pop_backward, redundant_checkcasts, redundant_gotos, redundant_nops,
    redundant_null_checks, stack_peephole, temporaries,
};
use crate::jvm::method_node::{LabelId, MethodNode};

/// One step of kotlinc's optimizer, named after its transformer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    /// `CapturedVarsOptimizationMethodTransformer` (see `captured_vars`).
    CapturedVars,
    /// `RedundantNullCheckMethodTransformer` (see `redundant_null_checks`).
    RedundantNullCheck,
    /// `RedundantCheckCastEliminationMethodTransformer` (see `redundant_checkcasts`).
    RedundantCheckCast,
    /// `ConstantConditionEliminationMethodTransformer` (see `constant_conditions`).
    ConstantCondition,
    /// `RedundantBoxingMethodTransformer` (see `redundant_boxing`).
    RedundantBoxing,
    /// `TemporaryVariablesEliminationTransformer` (see `temporaries`).
    TemporaryVariables,
    /// `StackPeepholeOptimizationsTransformer` (see `stack_peephole`).
    StackPeephole,
    /// `PopBackwardPropagationTransformer` (see `pop_backward`).
    PopBackwardPropagation,
    /// The `DeadCodeEliminationMethodTransformer` in the middle of the list (see `dead_code`).
    DeadCode,
    /// `RedundantGotoMethodTransformer` (see `redundant_gotos`).
    RedundantGoto,
    /// `RedundantNopsCleanupMethodTransformer` (see `redundant_nops`).
    RedundantNops,
    /// `NegatedJumpsMethodTransformer` (see `negated_jumps`).
    NegatedJumps,
    /// `RedundantCheckcastsBeforeAastoreMethodTransformer` (see `checkcasts_before_aastore`).
    RedundantCheckcastsBeforeAastore,
    /// The `DeadCodeEliminationMethodTransformer` every method ends with (see `dead_code`).
    FinalDeadCode,
    /// `removeUnusedLocalVariables`: the slots left unused close up (see `local_slots`).
    UnusedLocalSlots,
}

impl Pass {
    /// Whether kotlinc runs the step over a method `canBeOptimized` turns away: only the final
    /// dead-code step, whose `removeUnusedLocalVariables` closes the slots.
    fn runs_on_every_method(self) -> bool {
        matches!(self, Pass::FinalDeadCode | Pass::UnusedLocalSlots)
    }
}

/// The steps in the order they run: kotlinc's.
pub(crate) const ORDER: &[Pass] = &[
    Pass::CapturedVars,
    Pass::RedundantNullCheck,
    Pass::RedundantCheckCast,
    Pass::ConstantCondition,
    Pass::RedundantBoxing,
    Pass::TemporaryVariables,
    Pass::StackPeephole,
    Pass::PopBackwardPropagation,
    Pass::DeadCode,
    Pass::RedundantGoto,
    Pass::RedundantNops,
    Pass::NegatedJumps,
    Pass::RedundantCheckcastsBeforeAastore,
    Pass::FinalDeadCode,
    Pass::UnusedLocalSlots,
];

/// The class every pass analyzes the method as a member of. kotlinc's `OptimizationMethodVisitor`
/// runs its transformers with the internal class name `"fake"`, so an instance method's `this`
/// enters each analysis as a reference of a class no other value has, never as exactly its owner:
/// a cast of a value read from `this` (`(this as Any) as C`, or `this` entering a generic inline
/// call such as `apply { }`) is not redundant, while a parameter's or a constructed value's is.
const ANALYZED_OWNER: &str = "fake";

/// What the passes need to know of the method beyond its body.
pub(crate) struct PassContext<'a> {
    /// The value classes whose boxes the boxing pass recognizes.
    pub value_classes: &'a dyn ValueClasses,
    /// The quirks of the kotlinc release whose optimizer the passes reproduce.
    pub quirks: crate::kotlin_version::ReferenceProfile,
    /// The slots `this` and the parameters take, which slot compaction leaves where they are.
    pub parameter_slots: u16,
    /// This body has passed through the coroutine transformer. Its conservative safe-call receiver
    /// temporary may cross the selector's debug-line label even though an ordinary kotlinc
    /// temporary never does.
    pub post_coroutine: bool,
    /// The body retains the suspension markers an inlining caller reads.
    pub kept_for_inlining: bool,
}

/// What the passes did to the method.
#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    /// No pass changed anything.
    Unchanged,
    /// A pass met a body outside what its analysis models; what the method holds is no longer a
    /// result to keep.
    Declined,
    /// Some pass changed the body.
    Changed {
        /// Per local variable, in the order the method had them, whether the final dead-code pass
        /// removed it because its range holds no instruction (`prepareForEmitting`).
        removed_locals: Vec<bool>,
    },
}

/// The state the steps hand on to the ones after them.
#[derive(Default)]
struct Run {
    /// The labels the temporaries pass pinned; the `goto` and jump passes leave jumps to them.
    pinned: BTreeSet<LabelId>,
    /// Labels the constant-condition pass retained while deleting unreachable instructions.
    constant_condition_labels: BTreeSet<LabelId>,
    /// The constant-condition pass analyzed the method and so deleted the dead `nop` after each
    /// return.
    dead_code_removed: bool,
    removed_locals: Vec<bool>,
    /// Where the method's original label nodes were before optimizations made positions coincide.
    arrival_labels: BTreeMap<LabelId, usize>,
    changed: bool,
}

impl Run {
    /// Run `pass`; `None` when its analysis does not model the body.
    fn step(
        &mut self,
        pass: Pass,
        method: &mut MethodNode,
        context: &PassContext<'_>,
    ) -> Option<()> {
        let changed = match pass {
            Pass::CapturedVars => captured_vars::eliminate(method, ANALYZED_OWNER).ok()?,
            Pass::RedundantNullCheck => {
                redundant_null_checks::eliminate(method, ANALYZED_OWNER, context.value_classes)
                    .ok()?
            }
            Pass::RedundantCheckCast => {
                redundant_checkcasts::eliminate(method, ANALYZED_OWNER).ok()?
            }
            Pass::ConstantCondition => {
                let done =
                    constant_conditions::eliminate(method, ANALYZED_OWNER, context.quirks).ok()?;
                self.constant_condition_labels = done.preserved_unreachable_labels;
                self.dead_code_removed = done.dead_code_removed;
                done.changed
            }
            Pass::RedundantBoxing => {
                redundant_boxing::eliminate(method, ANALYZED_OWNER, context.value_classes).ok()?
            }
            Pass::TemporaryVariables => {
                match temporaries::eliminate(
                    method,
                    &self.constant_condition_labels,
                    context.post_coroutine,
                    self.dead_code_removed,
                    context.kept_for_inlining,
                ) {
                    Some(done) => {
                        self.pinned = done.pinned;
                        true
                    }
                    None => false,
                }
            }
            Pass::StackPeephole => stack_peephole::optimize(method),
            Pass::PopBackwardPropagation => pop_backward::propagate(method, ANALYZED_OWNER).ok()?,
            Pass::DeadCode => dead_code::eliminate(method),
            Pass::RedundantGoto => redundant_gotos::remove(method, &self.pinned),
            Pass::RedundantNops => redundant_nops::remove(method),
            Pass::NegatedJumps => negated_jumps::negate(method, &self.pinned, &self.arrival_labels),
            Pass::RedundantCheckcastsBeforeAastore => checkcasts_before_aastore::remove(method),
            Pass::FinalDeadCode => dead_code::eliminate(method),
            Pass::UnusedLocalSlots => {
                // Lay out each splice after the transformations have removed its temporary
                // accesses, compact unused slots while dead named local entries still hold theirs,
                // then drop empty local variable entries (`prepareForEmitting`).
                let sorted = super::spliced_locals::sort_scoped_locals(method);
                let parameters: BTreeSet<u16> = (0..context.parameter_slots).collect();
                let compacted = local_slots::compact(method, &parameters);
                let emptied = match dead_code::remove_empty_locals(method) {
                    Some(dead) => {
                        self.removed_locals = dead.removed_locals;
                        true
                    }
                    None => false,
                };
                sorted || compacted || emptied
            }
        };
        self.changed |= changed;
        Some(())
    }
}

/// Write `method`'s instruction list, line numbers and labels as they stand, one node per line,
/// when the `bytecode` trace category is on. The cleanup passes decide on this order alone, so it
/// is the thing to read when a body keeps a `nop` kotlinc drops.
fn trace_nodes(method: &MethodNode, when: &str) {
    crate::trace_compiler!("bytecode", "{}{} {when}:", method.name, method.desc);
    for node in &method.nodes {
        crate::trace_compiler!("bytecode", "    {node:?}");
    }
}

/// Run [`ORDER`] over `method`: every step when kotlinc's `canBeOptimized` admits the method as
/// it arrives, and otherwise only the steps kotlinc runs over every method.
pub(crate) fn optimize(method: &mut MethodNode, context: &PassContext<'_>) -> Outcome {
    let mut run = Run {
        removed_locals: vec![false; method.local_variables.len()],
        arrival_labels: negated_jumps::arrival_label_positions(method),
        ..Run::default()
    };
    let mandatory_only = if context
        .quirks
        .has(crate::kotlin_version::Quirk::JvmMandatoryOptimizationUsesInlineCopyName)
    {
        method.name.ends_with(crate::jvm::names::FOR_INLINE_SUFFIX)
    } else {
        context.kept_for_inlining
    };
    let optimizable = !mandatory_only && fits_optimization(method);
    if optimizable && !method.inline_local_ranges.is_empty() {
        run.changed |= super::spliced_locals::sort_scoped_locals_before_optimization(method);
    }
    if !optimizable && !mandatory_only {
        crate::trace_compiler!(
            "bytecode",
            "{}{} is too large to optimize; only the final dead-code step runs",
            method.name,
            method.desc
        );
    }
    for &pass in ORDER {
        if !optimizable && !pass.runs_on_every_method() {
            continue;
        }
        trace_nodes(method, &format!("before {pass:?}"));
        if run.step(pass, method, context).is_none() {
            return Outcome::Declined;
        }
    }
    trace_nodes(method, "after the last pass");
    if !run.changed {
        return Outcome::Unchanged;
    }
    Outcome::Changed {
        removed_locals: run.removed_locals,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::bytecode_passes::redundant_boxing::ValueClassDescriptors;
    use crate::jvm::method_node::{Insn, LocalVariable, Node};

    #[test]
    fn the_order_is_kotlincs() {
        // kotlinc 2.4.20's `OptimizationMethodVisitor.performTransformations`.
        assert_eq!(
            ORDER,
            [
                Pass::CapturedVars,
                Pass::RedundantNullCheck,
                Pass::RedundantCheckCast,
                Pass::ConstantCondition,
                Pass::RedundantBoxing,
                Pass::TemporaryVariables,
                Pass::StackPeephole,
                Pass::PopBackwardPropagation,
                Pass::DeadCode,
                Pass::RedundantGoto,
                Pass::RedundantNops,
                Pass::NegatedJumps,
                Pass::RedundantCheckcastsBeforeAastore,
                Pass::FinalDeadCode,
                Pass::UnusedLocalSlots,
            ]
        );
    }

    fn context(value_classes: &ValueClassDescriptors) -> PassContext<'_> {
        PassContext {
            value_classes,
            quirks: crate::kotlin_version::ReferenceProfile::of_release(
                crate::kotlin_version::KotlinVersion::newest(),
            ),
            parameter_slots: 0,
            post_coroutine: false,
            kept_for_inlining: false,
        }
    }

    #[test]
    fn mandatory_only_optimization_follows_the_release_rule() {
        use crate::kotlin_version::{KotlinVersion, ReferenceProfile};

        let value_classes = ValueClassDescriptors::default();
        let mut context = context(&value_classes);
        for (release, name, kept_for_inlining, keeps_nop) in [
            (KotlinVersion::V2_4_21, "f", true, true),
            (KotlinVersion::V2_4_21, "f$$forInline", false, false),
            (KotlinVersion::V2_5_0, "f", true, false),
            (KotlinVersion::V2_5_0, "f$$forInline", false, true),
        ] {
            context.quirks = ReferenceProfile::of_release(release);
            context.kept_for_inlining = kept_for_inlining;
            let mut method = MethodNode::new(0x0009, name, "()V");
            method.nodes = vec![Node::Insn(Insn::Op(0x00)), Node::Insn(Insn::Op(0xb1))];
            assert_ne!(optimize(&mut method, &context), Outcome::Declined);
            assert_eq!(
                method
                    .instructions()
                    .any(|instruction| *instruction == Insn::Op(0x00)),
                keeps_nop
            );
        }
    }

    #[test]
    fn spliced_locals_are_laid_out_after_dead_accesses_are_removed() {
        use crate::jvm::method_node::InlineLocalRange;
        use crate::kotlin_version::{KotlinVersion, ReferenceProfile};

        let mut method = MethodNode::new(0x0009, "f$$forInline", "(II)V");
        let (start, live, end) = (method.new_label(), method.new_label(), method.new_label());
        let store = |slot| Insn::Var { op: 0x36, slot };
        let load = |slot| Insn::Var { op: 0x15, slot };
        method.max_locals = 6;
        method.inline_local_ranges.push(InlineLocalRange {
            start,
            end,
            first_local: 2,
        });
        method.nodes = vec![
            Node::Insn(Insn::Op(0x03)),
            Node::Insn(store(4)),
            Node::Label(start),
            Node::Insn(Insn::Jump {
                op: 0xa7,
                target: live,
            }),
            Node::Insn(Insn::Op(0x03)),
            Node::Insn(store(4)),
            Node::Label(live),
            Node::Insn(Insn::Op(0x03)),
            Node::Insn(store(5)),
            Node::Insn(load(5)),
            Node::Insn(store(2)),
            Node::Label(end),
            Node::Insn(Insn::Op(0xb1)),
        ];
        let value_classes = ValueClassDescriptors::default();
        let mut context = context(&value_classes);
        context.parameter_slots = 2;
        context.kept_for_inlining = true;
        context.quirks = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        assert!(matches!(
            optimize(&mut method, &context),
            Outcome::Changed { .. }
        ));
        assert_eq!(
            method
                .instructions()
                .filter(|insn| matches!(insn, Insn::Var { .. }))
                .cloned()
                .collect::<Vec<_>>(),
            [store(4), store(2), load(2), store(3)]
        );
    }

    #[test]
    fn the_goto_step_leaves_its_nop_to_the_nops_step() {
        // `iconst_0; goto L; L: ireturn`: the `goto` becomes a `nop`, which the next step removes.
        let mut method = MethodNode::new(0x0009, "f", "()I");
        let after = method.new_label();
        method.nodes = vec![
            Node::Insn(Insn::Op(0x03)),
            Node::Insn(Insn::Jump {
                op: 0xa7,
                target: after,
            }),
            Node::Label(after),
            Node::Insn(Insn::Op(0xac)),
        ];
        let mut gotos_only = method.clone();
        assert!(redundant_gotos::remove(&mut gotos_only, &BTreeSet::new()));
        assert_eq!(
            gotos_only.instructions().cloned().collect::<Vec<_>>(),
            [Insn::Op(0x03), Insn::Op(0x00), Insn::Op(0xac)]
        );
        let value_classes = ValueClassDescriptors::default();
        let outcome = optimize(&mut method, &context(&value_classes));
        assert_eq!(
            outcome,
            Outcome::Changed {
                removed_locals: Vec::new()
            }
        );
        assert_eq!(
            method.instructions().cloned().collect::<Vec<_>>(),
            [Insn::Op(0x03), Insn::Op(0xac)]
        );
    }

    #[test]
    fn a_discarded_select_collapses_before_the_goto_step() {
        // `if (c) a else b` as a statement: the pop step leaves `nop`s for the loads and the `pop`,
        // and the `goto` over the other branch then leads only past `nop`s.
        let mut method = MethodNode::new(0x0009, "f", "(ZII)V");
        method.max_locals = 3;
        let (otherwise, merge) = (method.new_label(), method.new_label());
        let iload = |slot| Node::Insn(Insn::Var { op: 0x15, slot });
        method.nodes = vec![
            iload(0),
            Node::Insn(Insn::Jump {
                op: 0x99,
                target: otherwise,
            }),
            iload(1),
            Node::Insn(Insn::Jump {
                op: 0xa7,
                target: merge,
            }),
            Node::Label(otherwise),
            iload(2),
            Node::Label(merge),
            Node::Insn(Insn::Op(0x57)),
            Node::Insn(Insn::Op(0xb1)),
        ];
        let value_classes = ValueClassDescriptors::default();
        assert_eq!(
            optimize(&mut method, &context(&value_classes)),
            Outcome::Changed {
                removed_locals: Vec::new()
            }
        );
        assert_eq!(
            method.instructions().cloned().collect::<Vec<_>>(),
            [
                Insn::Var { op: 0x15, slot: 0 },
                Insn::Jump {
                    op: 0x99,
                    target: otherwise
                },
                Insn::Op(0xb1)
            ]
        );
    }

    #[test]
    fn a_cast_of_a_ref_element_goes_once_the_ref_is_a_local() {
        // `var s: Any = "a"` captured by an inlined lambda, then `s as String`: the cast reads the
        // `ObjectRef`'s `Object` element, and only once `CapturedVars` has made the element a local
        // holding the `String` does the cast pass see that the cast is redundant.
        const OBJECT_REF: &str = "kotlin/jvm/internal/Ref$ObjectRef";
        let element = |op| {
            Node::Insn(Insn::Field {
                op,
                owner: OBJECT_REF.into(),
                name: "element".into(),
                desc: "Ljava/lang/Object;".into(),
            })
        };
        let mut method = MethodNode::new(0x0009, "f", "()Ljava/lang/Object;");
        method.max_locals = 1;
        method.nodes = vec![
            Node::Insn(Insn::Type {
                op: 0xbb,
                class: OBJECT_REF.into(),
            }),
            Node::Insn(Insn::Op(0x59)),
            Node::Insn(Insn::Method {
                op: 0xb7,
                owner: OBJECT_REF.into(),
                name: "<init>".into(),
                desc: "()V".into(),
                interface: false,
            }),
            Node::Insn(Insn::Var { op: 0x3a, slot: 0 }),
            Node::Insn(Insn::Var { op: 0x19, slot: 0 }),
            Node::Insn(Insn::Ldc(crate::jvm::method_node::Constant::String(
                "a".into(),
            ))),
            element(0xb5),
            Node::Insn(Insn::Var { op: 0x19, slot: 0 }),
            element(0xb4),
            Node::Insn(Insn::Type {
                op: 0xc0,
                class: "java/lang/String".into(),
            }),
            Node::Insn(Insn::Op(0xb0)),
        ];
        let value_classes = ValueClassDescriptors::default();
        assert!(matches!(
            optimize(&mut method, &context(&value_classes)),
            Outcome::Changed { .. }
        ));
        assert!(
            !method
                .instructions()
                .any(|insn| matches!(insn, Insn::Type { op: 0xc0, .. })),
            "{:?}",
            method.nodes
        );
    }

    /// A body of `pairs` `iconst_0; pop` pairs that no analysis accepts, and 65,535 locals and
    /// `max_stack` stack values wide: a first `pop` that finds an empty stack, a store to slot 3 and
    /// its load, the pairs, `lines` line numbers (each with its own label) that add nodes but no
    /// instruction, a `goto` to the next node, `return`, and a dead `iconst_0; return`. It has
    /// `10 + 2 * pairs + 2 * lines` nodes. Also what is left of it when only the final dead-code
    /// step runs: the tail goes, and the store and load move to slot 0.
    fn unanalyzable(pairs: usize, lines: usize, max_stack: u16) -> (MethodNode, Vec<Insn>) {
        let mut method = MethodNode::new(0x0009, "big", "()V");
        method.max_locals = 65_535;
        method.max_stack = max_stack;
        let var = |op, slot| Insn::Var { op, slot };
        let mut nodes = vec![
            Node::Insn(Insn::Op(0x57)),
            Node::Insn(Insn::Op(0x03)),
            Node::Insn(var(0x36, 3)),
            Node::Insn(var(0x15, 3)),
            Node::Insn(Insn::Op(0x57)),
        ];
        let mut kept = vec![
            Insn::Op(0x57),
            Insn::Op(0x03),
            var(0x36, 0),
            var(0x15, 0),
            Insn::Op(0x57),
        ];
        for _ in 0..pairs {
            nodes.extend([Node::Insn(Insn::Op(0x03)), Node::Insn(Insn::Op(0x57))]);
            kept.extend([Insn::Op(0x03), Insn::Op(0x57)]);
        }
        for line in 0..lines {
            let start = method.new_label();
            nodes.extend([
                Node::Label(start),
                Node::Line {
                    line: u16::try_from(line + 1).expect("a line number"),
                    start,
                },
            ]);
        }
        let next = method.new_label();
        let jump = Insn::Jump {
            op: 0xa7,
            target: next,
        };
        nodes.extend([
            Node::Insn(jump.clone()),
            Node::Label(next),
            Node::Insn(Insn::Op(0xb1)),
            Node::Insn(Insn::Op(0x03)),
            Node::Insn(Insn::Op(0xb1)),
        ]);
        kept.extend([jump, Insn::Op(0xb1)]);
        method.nodes = nodes;
        (method, kept)
    }

    /// `method` goes through only the final dead-code step: it is left as `kept`.
    fn only_dead_code_runs(mut method: MethodNode, kept: &[Insn]) {
        let value_classes = ValueClassDescriptors::default();
        assert_eq!(
            optimize(&mut method, &context(&value_classes)),
            Outcome::Changed {
                removed_locals: Vec::new()
            }
        );
        assert_eq!(method.instructions().cloned().collect::<Vec<_>>(), kept);
    }

    /// `method` reaches the analyses, which reject it.
    fn analyzed(mut method: MethodNode) {
        let value_classes = ValueClassDescriptors::default();
        assert_eq!(
            optimize(&mut method, &context(&value_classes)),
            Outcome::Declined
        );
    }

    #[test]
    fn a_method_too_large_to_optimize_gets_only_the_final_dead_code_step() {
        // 400 nodes and the entry frame, 65,535 + 65,211 values each: 50.0003 MiB. No analysis
        // meets the first `pop`; the `goto` to the next node stays, the dead tail goes, and the
        // slots close up.
        let (method, kept) = unanalyzable(195, 0, 65_211);
        only_dead_code_runs(method, &kept);
    }

    #[test]
    fn a_method_just_below_the_limit_is_analyzed() {
        // One value narrower, 49.99995 MiB: the analyses see the body.
        let (method, _) = unanalyzable(195, 0, 65_210);
        analyzed(method);
    }

    #[test]
    fn labels_and_line_numbers_weigh_as_much_as_instructions() {
        // The analyzer keeps a frame for every node. The method just below the limit crosses it
        // with one line number and its label, which add no instruction.
        let (method, kept) = unanalyzable(195, 1, 65_210);
        only_dead_code_runs(method, &kept);
        // With one instruction pair fewer it is below the limit again.
        let (method, _) = unanalyzable(194, 1, 65_210);
        analyzed(method);
    }

    #[test]
    fn a_body_no_pass_changes_is_unchanged() {
        let mut method = MethodNode::new(0x0009, "f", "()I");
        method.nodes = vec![Node::Insn(Insn::Op(0x03)), Node::Insn(Insn::Op(0xac))];
        let value_classes = ValueClassDescriptors::default();
        assert_eq!(
            optimize(&mut method, &context(&value_classes)),
            Outcome::Unchanged
        );
    }

    #[test]
    fn a_named_local_with_an_empty_range_keeps_its_store_and_goes_at_the_end() {
        // `if (x) { val unused = 5 }; return 1`: the local's range opens after its store and closes
        // at the block's end, so it holds no instruction. kotlinc keeps the entry through its
        // passes, which makes the store a named local's and not a temporary's, and drops the entry
        // only when the method is written (`prepareForEmitting`).
        let mut method = MethodNode::new(0x0019, "t4", "(Z)I");
        method.max_locals = 2;
        let (start, opened, closed, end) = (
            method.new_label(),
            method.new_label(),
            method.new_label(),
            method.new_label(),
        );
        method.nodes = vec![
            Node::Label(start),
            Node::Insn(Insn::Var { op: 0x15, slot: 0 }),
            Node::Insn(Insn::Jump {
                op: 0x99,
                target: closed,
            }),
            Node::Insn(Insn::Op(0x08)),
            Node::Insn(Insn::Var { op: 0x36, slot: 1 }),
            Node::Label(opened),
            Node::Label(closed),
            Node::Insn(Insn::Op(0x04)),
            Node::Insn(Insn::Op(0xac)),
            Node::Label(end),
        ];
        let local = |name: &str, desc: &str, start, end, slot| LocalVariable {
            name: name.into(),
            desc: desc.into(),
            start,
            end,
            slot,
        };
        method.local_variables = vec![
            local("x", "Z", start, end, 0),
            local("unused", "I", opened, closed, 1),
        ];
        let value_classes = ValueClassDescriptors::default();
        assert_eq!(
            optimize(&mut method, &context(&value_classes)),
            Outcome::Changed {
                removed_locals: vec![false, true]
            }
        );
        assert_eq!(
            method.instructions().cloned().collect::<Vec<_>>(),
            [
                Insn::Var { op: 0x15, slot: 0 },
                Insn::Jump {
                    op: 0x99,
                    target: closed
                },
                Insn::Op(0x08),
                Insn::Var { op: 0x36, slot: 1 },
                Insn::Op(0x04),
                Insn::Op(0xac),
            ]
        );
        assert_eq!(method.local_variables, [local("x", "Z", start, end, 0)]);
    }

    #[test]
    fn empty_long_local_reserves_its_slots_through_compaction_before_removal() {
        let mut method = MethodNode::new(0x0009, "deadLong", "(I)I");
        method.max_locals = 7;
        let (empty_start, empty_end, end) =
            (method.new_label(), method.new_label(), method.new_label());
        method.nodes = vec![
            Node::Label(empty_start),
            Node::Label(empty_end),
            Node::Insn(Insn::Var { op: 0x15, slot: 0 }),
            Node::Insn(Insn::Var { op: 0x36, slot: 6 }),
            Node::Insn(Insn::Iinc { slot: 6, delta: 1 }),
            Node::Insn(Insn::Var { op: 0x15, slot: 6 }),
            Node::Insn(Insn::Op(0xac)),
            Node::Label(end),
        ];
        method.local_variables = vec![LocalVariable {
            name: "i".into(),
            desc: "J".into(),
            start: empty_start,
            end: empty_end,
            slot: 4,
        }];
        let value_classes = ValueClassDescriptors::default();
        let mut pass_context = context(&value_classes);
        pass_context.parameter_slots = 1;
        pass_context.kept_for_inlining = true;
        assert_eq!(
            optimize(&mut method, &pass_context),
            Outcome::Changed {
                removed_locals: vec![true]
            }
        );
        // Slots 1..=3 are compacted out, while empty `i` (4..=5) reserves 2 slots so slot 6 -> 3.
        assert_eq!(
            method.instructions().cloned().collect::<Vec<_>>(),
            [
                Insn::Var { op: 0x15, slot: 0 },
                Insn::Var { op: 0x36, slot: 3 },
                Insn::Iinc { slot: 3, delta: 1 },
                Insn::Var { op: 0x15, slot: 3 },
                Insn::Op(0xac),
            ]
        );
        assert!(method.local_variables.is_empty());
    }

    #[test]
    fn optimizable_spliced_locals_keep_pre_optimization_order() {
        use crate::jvm::method_node::{InlineLocalRange, TryCatchBlock};
        use crate::kotlin_version::{KotlinVersion, ReferenceProfile};

        let mut method = MethodNode::new(0x0009, "f", "(Ljava/lang/Object;)V");
        let (splice_start, try_start, try_end, null_target, handler, after, ce_start, ce_end) = (
            method.new_label(),
            method.new_label(),
            method.new_label(),
            method.new_label(),
            method.new_label(),
            method.new_label(),
            method.new_label(),
            method.new_label(),
        );
        let a_load = |slot| Insn::Var { op: 0x19, slot };
        let a_store = |slot| Insn::Var { op: 0x3a, slot };
        let get_unit = Insn::Field {
            op: 0xb2,
            owner: "kotlin/Unit".into(),
            name: "INSTANCE".into(),
            desc: "Lkotlin/Unit;".into(),
        };
        method.max_locals = 8;
        method.inline_local_ranges.push(InlineLocalRange {
            start: splice_start,
            end: ce_end,
            first_local: 3,
        });
        method.try_catch_blocks.push(TryCatchBlock {
            start: try_start,
            end: try_end,
            handler,
            catch_type: Some("java/lang/Exception".into()),
        });
        method.local_variables = vec![
            LocalVariable {
                name: "inner".into(),
                desc: "Ljava/lang/Object;".into(),
                start: null_target,
                end: handler,
                slot: 5,
            },
            LocalVariable {
                name: "e".into(),
                desc: "Ljava/lang/Exception;".into(),
                start: handler,
                end: ce_end,
                slot: 3,
            },
            LocalVariable {
                name: "ce".into(),
                desc: "Ljava/lang/Exception;".into(),
                start: ce_start,
                end: ce_end,
                slot: 6,
            },
        ];
        method.nodes = vec![
            // Outer dead slot 1 compacted away at UnusedLocalSlots.
            Node::Insn(a_load(0)),
            Node::Insn(a_store(1)),
            Node::Insn(a_load(1)),
            Node::Insn(Insn::Op(0x57)),
            Node::Label(splice_start),
            Node::Label(try_start),
            // Two-load setup guard temp in slot 3 (shared with catch slot 3): survives
            // before-inlining temporaries until RedundantNullCheck removes the Unit check.
            Node::Insn(a_load(0)),
            Node::Insn(a_store(3)),
            Node::Insn(a_load(3)),
            Node::Insn(Insn::Jump {
                op: 0xc6,
                target: null_target,
            }),
            Node::Insn(a_load(3)),
            Node::Insn(Insn::Op(0x57)),
            Node::Insn(get_unit),
            Node::Insn(Insn::Jump {
                op: 0xc6,
                target: null_target,
            }),
            Node::Insn(Insn::Jump {
                op: 0xa7,
                target: after,
            }),
            Node::Label(null_target),
            // 1-load temporary in slot 4 removed before inlined `LocalVariablesSorter`.
            Node::Insn(a_load(0)),
            Node::Insn(a_store(4)),
            Node::Insn(a_load(4)),
            Node::Insn(a_store(5)),
            Node::Insn(a_load(5)),
            Node::Insn(Insn::Op(0x57)),
            Node::Label(try_end),
            Node::Insn(Insn::Jump {
                op: 0xa7,
                target: after,
            }),
            Node::Label(handler),
            Node::Insn(a_store(3)),
            Node::Insn(a_load(3)),
            Node::Label(ce_start),
            Node::Insn(a_store(6)),
            Node::Insn(a_load(6)),
            Node::Insn(Insn::Op(0x57)),
            Node::Label(ce_end),
            Node::Label(after),
            Node::Insn(Insn::Op(0xb1)),
        ];
        let value_classes = ValueClassDescriptors::default();
        let mut context = context(&value_classes);
        context.parameter_slots = 1;
        context.quirks = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        assert!(matches!(
            optimize(&mut method, &context),
            Outcome::Changed { .. }
        ));
        assert_eq!(method.local_variables[0].name, "inner");
        assert_eq!(method.local_variables[0].slot, 3);
        assert_eq!(method.local_variables[1].name, "e");
        assert_eq!(method.local_variables[1].slot, 2);
        assert_eq!(method.local_variables[2].name, "ce");
        assert_eq!(method.local_variables[2].slot, 4);
    }
}
