//! A null test that a passing test of the same value dominates tests nothing.
//!
//! Every member access on a reference tests it for `null` first, so a function that reads an
//! array in a loop or calls three members of one object tests the same value each time. A
//! value in SSA form never changes: once control has left a test of it by the edge that passes,
//! every block that edge dominates is reached with the value known not to be `null`, and a test
//! of it there always passes. Those tests become jumps to where they pass.
//!
//! The decision is made on the finished function, from its control-flow graph alone. It does not
//! depend on which construct each test was lowered for, so it holds for every one of them.

use cranelift_codegen::dominator_tree::DominatorTree;
use cranelift_codegen::flowgraph::ControlFlowGraph;
use cranelift_codegen::ir::Function;

use super::*;

/// One null test: the branch that ends its block, the value it tests, and the block it goes to
/// when the value is not `null`. That block has the test as its only predecessor.
struct NullCheck {
    branch: Inst,
    value: Value,
    passed: Block,
}

/// The null tests of one function, in the order they were emitted.
#[derive(Default)]
pub(super) struct NullChecks {
    checks: Vec<NullCheck>,
}

impl NullChecks {
    /// Remember that `branch` goes to `passed`, and only it does, when `value` is not `null`.
    pub(super) fn record(&mut self, branch: Inst, value: Value, passed: Block) {
        self.checks.push(NullCheck {
            branch,
            value,
            passed,
        });
    }

    /// Replace every test that another test's passing edge dominates by a jump to where it
    /// passes, in the finished `function`. Answers how many it replaced.
    pub(super) fn drop_dominated(self, function: &mut Function) -> usize {
        // A value read through a local the builder has since resolved is an alias of its
        // definition; two tests are of one value when they resolve to the same definition.
        let mut by_value: HashMap<Value, Vec<&NullCheck>> = HashMap::default();
        for check in &self.checks {
            by_value
                .entry(function.dfg.resolve_aliases(check.value))
                .or_default()
                .push(check);
        }
        by_value.retain(|_, checks| checks.len() > 1);
        if by_value.is_empty() {
            return 0;
        }

        let cfg = ControlFlowGraph::with_function(function);
        let dominators = DominatorTree::with_function(function, &cfg);
        let mut dominated = Vec::new();
        for checks in by_value.values() {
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
    use cranelift_codegen::ir::{types, AbiParam, Block, Function, InstBuilder, Opcode, Value};
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};

    use super::NullChecks;

    /// Test `value` for null at the builder's position and carry on where it passes.
    fn check(
        builder: &mut FunctionBuilder<'_>,
        checks: &mut NullChecks,
        value: Value,
        failure: Block,
    ) -> Block {
        let zero = builder.ins().iconst(types::I64, 0);
        let is_null = builder.ins().icmp(IntCC::Equal, value, zero);
        let passed = builder.create_block();
        let branch = builder.ins().brif(is_null, failure, &[], passed, &[]);
        checks.record(branch, value, passed);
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

    /// A test is dropped where a passing test of the same value is on every path to it: later in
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
        let mut checks = NullChecks::default();
        let mut tested = Vec::new();
        let mut expected = Vec::new();
        let mut expect = |builder: &mut FunctionBuilder<'_>,
                          checks: &mut NullChecks,
                          value: Value,
                          stays: bool| {
            tested.push(builder.current_block().expect("a position"));
            expected.push(stays);
            check(builder, checks, value, failure);
        };

        builder.switch_to_block(entry);
        expect(&mut builder, &mut checks, first, true);
        expect(&mut builder, &mut checks, first, false);
        expect(&mut builder, &mut checks, second, true);

        // An `if` whose arms both test `first` and `third`, and only one of which tested
        // `third` before the code after it.
        let then = builder.create_block();
        let otherwise = builder.create_block();
        let merge = builder.create_block();
        builder.ins().brif(flag, then, &[], otherwise, &[]);
        builder.switch_to_block(then);
        expect(&mut builder, &mut checks, first, false);
        expect(&mut builder, &mut checks, third, true);
        builder.ins().jump(merge, &[]);
        builder.switch_to_block(otherwise);
        expect(&mut builder, &mut checks, second, false);
        builder.ins().jump(merge, &[]);
        builder.switch_to_block(merge);
        expect(&mut builder, &mut checks, third, true);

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
        expect(&mut builder, &mut checks, third, false);
        expect(&mut builder, &mut checks, fourth, true);
        expect(&mut builder, &mut checks, fourth, false);
        builder.ins().jump(header, &[]);
        builder.switch_to_block(exit);
        expect(&mut builder, &mut checks, fourth, true);
        expect(&mut builder, &mut checks, first, false);
        builder.ins().return_(&[]);

        builder.switch_to_block(failure);
        builder.ins().return_(&[]);
        builder.seal_all_blocks();

        let dropped = checks.drop_dominated(&mut function);
        assert_eq!(still_tested(&function, &tested), expected);
        assert_eq!(dropped, expected.iter().filter(|stays| !**stays).count());
    }
}
