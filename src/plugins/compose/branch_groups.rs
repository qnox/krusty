//! The replace groups kotlinc's `visitWhen` puts around the results of an `if` statement whose
//! branches call composables: every run executes exactly one branch, so each branch is a group of
//! its own and a statement without an `else` gets an empty one.

use crate::ir::{ExprId, IrExpr, IrFile};

use super::restart_groups::composer_value;
use super::runtime::{self, ComposeRuntime};
use super::source_facts::{BranchGroup, RestartableFunction};

/// Wrap the branch results of each of the function's branched statements in their groups.
pub(super) fn place(ir: &mut IrFile, runtime: &ComposeRuntime, facts: &RestartableFunction) {
    let composer = composer_value(facts);
    for statement in &facts.branches {
        for (index, group) in statement.groups.iter().enumerate() {
            // The groups after the source branches are the `else` kotlinc adds to the chain's last
            // `if`: the empty block common lowering already made, or one it did not.
            let owner = statement
                .owners
                .get(index)
                .copied()
                .unwrap_or(statement.last);
            match group.result {
                Some(result) => {
                    let wrapped = in_group(ir, runtime, composer, group, result);
                    replace_result(ir, owner, result, wrapped);
                }
                None => {
                    let empty = ir.add_expr(IrExpr::Block {
                        stmts: Vec::new(),
                        value: None,
                    });
                    let wrapped = in_group(ir, runtime, composer, group, empty);
                    let IrExpr::When { branches, .. } = &mut ir.exprs[owner as usize] else {
                        unreachable!("a branch's owner is a `when`");
                    };
                    branches.push((None, wrapped));
                }
            }
        }
    }
}

/// Make `wrapped` the result of `owner`'s branch that was `result`.
fn replace_result(ir: &mut IrFile, owner: ExprId, result: ExprId, wrapped: ExprId) {
    let IrExpr::When { branches, .. } = &mut ir.exprs[owner as usize] else {
        unreachable!("a branch's owner is a `when`");
    };
    let branch = branches
        .iter_mut()
        .find(|(_, branch)| *branch == result)
        .expect("the owner has the branch");
    branch.1 = wrapped;
}

/// `result` between the start and end of `group`; a group without calls ends as it starts, ahead
/// of the result.
fn in_group(
    ir: &mut IrFile,
    runtime: &ComposeRuntime,
    composer: u32,
    group: &BranchGroup,
    result: ExprId,
) -> ExprId {
    let mut statements = Vec::new();
    let receiver = ir.add_expr(IrExpr::GetValue(composer));
    line(ir, receiver, group.start_line);
    let key = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(group.key)));
    let start = runtime::call(ir, &runtime.start_replace_group, Some(receiver), vec![key]);
    line(ir, start, group.start_line);
    statements.push(start);
    if let Some(information) = &group.source_information {
        let receiver = ir.add_expr(IrExpr::GetValue(composer));
        let text = ir.add_expr(IrExpr::Const(crate::ir::IrConst::String(
            information.as_str().into(),
        )));
        let call = runtime::call(ir, &runtime.source_information, None, vec![receiver, text]);
        line(ir, call, group.start_line);
        statements.push(call);
    }
    let receiver = ir.add_expr(IrExpr::GetValue(composer));
    line(ir, receiver, group.end_line);
    let end = runtime::call(ir, &runtime.end_replace_group, Some(receiver), Vec::new());
    line(ir, end, group.end_line);
    if group.calls {
        statements.extend([result, end]);
    } else {
        statements.extend([end, result]);
    }
    ir.add_expr(IrExpr::Block {
        stmts: statements,
        value: None,
    })
}

/// kotlinc positions a group's calls at the lines of the block they bracket.
fn line(ir: &mut IrFile, call: ExprId, line: u32) {
    super::restart_groups::mark_line(ir, call, line);
    ir.set_source_line(call, line);
}
