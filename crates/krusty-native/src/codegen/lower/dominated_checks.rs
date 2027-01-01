//! A check that a passing check of the same fact dominates checks nothing.
//!
//! Every member access on a reference tests it for `null` first, and every array element access
//! also tests its index against the array's length, so a function that reads an array in a loop,
//! calls three members of one object or reads `a[i]` twice checks the same thing each time. A
//! value in SSA form never changes, and neither does the length of an array: once control has
//! left a check by the edge that passes, every block that edge dominates is reached with the
//! fact known, and a check of it there always passes. Those checks become jumps to where they
//! pass.
//!
//! The decision is made on the finished function, from its control-flow graph alone. It does not
//! depend on which construct each check was lowered for, so it holds for every one of them.

use cranelift_codegen::dominator_tree::DominatorTree;
use cranelift_codegen::flowgraph::ControlFlowGraph;
use cranelift_codegen::ir::Function;

use super::*;

/// What a check establishes about the values it reads, for as long as they exist.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Fact {
    /// The reference is not `null`.
    NotNull(Value),
    /// The index is inside the array. An array never changes its length.
    InBounds { array: Value, index: Value },
}

impl Fact {
    /// The same fact about the definitions its values stand for. A value read through a local
    /// the builder has since resolved is an alias of its definition; two checks are of one fact
    /// when their values resolve to the same definitions.
    fn resolved(self, function: &Function) -> Self {
        let resolve = |value| function.dfg.resolve_aliases(value);
        match self {
            Self::NotNull(value) => Self::NotNull(resolve(value)),
            Self::InBounds { array, index } => Self::InBounds {
                array: resolve(array),
                index: resolve(index),
            },
        }
    }
}

/// One check: the branch that ends its block, the fact it establishes, and the block it goes to
/// when the fact holds. That block has the check as its only predecessor.
struct Check {
    branch: Inst,
    fact: Fact,
    passed: Block,
}

/// The checks of one function, in the order they were emitted.
#[derive(Default)]
pub(super) struct Checks {
    checks: Vec<Check>,
}

impl Checks {
    /// Remember that `branch` goes to `passed`, and only it does, when `fact` holds.
    pub(super) fn record(&mut self, branch: Inst, fact: Fact, passed: Block) {
        self.checks.push(Check {
            branch,
            fact,
            passed,
        });
    }

    /// Replace every check that another check's passing edge dominates by a jump to where it
    /// passes, in the finished `function`. Answers how many it replaced.
    pub(super) fn drop_dominated(self, function: &mut Function) -> usize {
        let mut by_fact: HashMap<Fact, Vec<&Check>> = HashMap::default();
        for check in &self.checks {
            by_fact
                .entry(check.fact.resolved(function))
                .or_default()
                .push(check);
        }
        by_fact.retain(|_, checks| checks.len() > 1);
        if by_fact.is_empty() {
            return 0;
        }

        let cfg = ControlFlowGraph::with_function(function);
        let dominators = DominatorTree::with_function(function, &cfg);
        let mut dominated = Vec::new();
        for checks in by_fact.values() {
            for check in checks {
                let Some(block) = function.layout.inst_block(check.branch) else {
                    continue;
                };
                if !dominators.is_reachable(block) {
                    continue;
                }
                let proven = checks.iter().any(|other| {
                    other.branch != check.branch
                        && dominators.is_reachable(other.passed)
                        && dominators.block_dominates(other.passed, block)
                });
                if proven {
                    dominated.push((check.branch, check.passed));
                }
            }
        }
        for &(branch, passed) in &dominated {
            function.replace(branch).jump(passed, &[]);
        }
        dominated.len()
    }
}

#[cfg(test)]
mod tests {
    use cranelift_codegen::ir::condcodes::IntCC;
    use cranelift_codegen::ir::{types, AbiParam, Block, Function, InstBuilder, Opcode};
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};

    use super::{Checks, Fact};

    /// Check `fact` at the builder's position and carry on where it passes.
    fn check(
        builder: &mut FunctionBuilder<'_>,
        checks: &mut Checks,
        fact: Fact,
        failure: Block,
    ) -> Block {
        let failed = match fact {
            Fact::NotNull(value) => builder.ins().icmp_imm_u(IntCC::Equal, value, 0),
            Fact::InBounds { array, index } => {
                builder
                    .ins()
                    .icmp(IntCC::UnsignedGreaterThanOrEqual, index, array)
            }
        };
        let passed = builder.create_block();
        let branch = builder.ins().brif(failed, failure, &[], passed, &[]);
        checks.record(branch, fact, passed);
        builder.switch_to_block(passed);
        passed
    }

    /// Which of `blocks` still end in a test, in order.
    fn still_tested(function: &Function, blocks: &[Block]) -> Vec<bool> {
        blocks
            .iter()
            .map(|block| {
                let last = function.layout.last_inst(*block).expect("a filled block");
                function.dfg.insts[last].opcode() == Opcode::Brif
            })
            .collect()
    }

    /// A check is dropped where a passing check of the same fact is on every path to it: later in
    /// straight-line code, inside both arms of a branch, inside a loop and after it. A test of
    /// another value, and one that only an arm or a loop body that may not run tested before,
    /// stay.
    #[test]
    fn only_tests_a_passing_test_dominates_are_dropped() {
        let mut function = Function::new();
        for _ in 0..3 {
            function.signature.params.push(AbiParam::new(types::I64));
        }
        function.signature.params.push(AbiParam::new(types::I8));
        let mut context = FunctionBuilderContext::new();
        let mut builder = FunctionBuilder::new(&mut function, &mut context);
        let entry = builder.create_block();
        builder.append_block_params_for_function_params(entry);
        let failure = builder.create_block();
        let [first, second, third, flag] = builder.block_params(entry)[..] else {
            panic!("four parameters");
        };
        let mut checks = Checks::default();
        let mut tested = Vec::new();
        let mut expected = Vec::new();
        let mut expect =
            |builder: &mut FunctionBuilder<'_>, checks: &mut Checks, fact: Fact, stays: bool| {
                tested.push(builder.current_block().expect("a position"));
                expected.push(stays);
                check(builder, checks, fact, failure);
            };
        let not_null = Fact::NotNull;
        let in_bounds = |array, index| Fact::InBounds { array, index };

        builder.switch_to_block(entry);
        expect(&mut builder, &mut checks, not_null(first), true);
        expect(&mut builder, &mut checks, not_null(first), false);
        expect(&mut builder, &mut checks, not_null(second), true);

        // An `if` whose arms both test `first` and `third`, and only one of which tested
        // `third` before the code after it.
        let then = builder.create_block();
        let otherwise = builder.create_block();
        let merge = builder.create_block();
        builder.ins().brif(flag, then, &[], otherwise, &[]);
        builder.switch_to_block(then);
        expect(&mut builder, &mut checks, not_null(first), false);
        expect(&mut builder, &mut checks, not_null(third), true);
        builder.ins().jump(merge, &[]);
        builder.switch_to_block(otherwise);
        expect(&mut builder, &mut checks, not_null(second), false);
        builder.ins().jump(merge, &[]);
        builder.switch_to_block(merge);
        expect(&mut builder, &mut checks, not_null(third), true);

        // A loop that may not run: its body's test of `third` is dominated by the one before
        // the loop, and a value only the body tests is tested again after it.
        let fourth = builder.ins().iadd(first, second);
        let header = builder.create_block();
        let body = builder.create_block();
        let exit = builder.create_block();
        builder.ins().jump(header, &[]);
        builder.switch_to_block(header);
        builder.ins().brif(flag, body, &[], exit, &[]);
        builder.switch_to_block(body);
        expect(&mut builder, &mut checks, not_null(third), false);
        expect(&mut builder, &mut checks, not_null(fourth), true);
        expect(&mut builder, &mut checks, not_null(fourth), false);
        builder.ins().jump(header, &[]);
        builder.switch_to_block(exit);
        expect(&mut builder, &mut checks, not_null(fourth), true);
        expect(&mut builder, &mut checks, not_null(first), false);

        // An index is checked once for one array, again for another array or another index,
        // and being checked says nothing about the array being a reference.
        expect(&mut builder, &mut checks, in_bounds(second, third), true);
        expect(&mut builder, &mut checks, in_bounds(second, third), false);
        expect(&mut builder, &mut checks, in_bounds(third, second), true);
        expect(&mut builder, &mut checks, in_bounds(second, first), true);
        expect(&mut builder, &mut checks, in_bounds(first, third), true);
        expect(&mut builder, &mut checks, not_null(third), false);
        expect(&mut builder, &mut checks, in_bounds(first, third), false);
        builder.ins().return_(&[]);

        builder.switch_to_block(failure);
        builder.ins().return_(&[]);
        builder.seal_all_blocks();

        let dropped = checks.drop_dominated(&mut function);
        assert_eq!(still_tested(&function, &tested), expected);
        assert_eq!(dropped, expected.iter().filter(|stays| !**stays).count());
    }
}
