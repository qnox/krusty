//! The composable calls an `if` statement's branches make, which kotlinc's
//! `ComposableFunctionBodyTransformer.visitWhen` gives a replace group each: the statement, its
//! branches' results, and the calls that stay directly in them.

use crate::fx_hash::HashMap;
use crate::ir::{ExprId, IrExpr, IrFile, IrWhenOrigin};

use super::ComposableCall;
use crate::diag::Span;
use crate::plugins::PluginRejection;

/// An `if` statement of a composable body whose branches call composables, and nothing else
/// composable: every branch result is a block of statements, and the conditions call no
/// composable.
pub(super) struct BranchedStatement {
    /// The last `if` of the chain, which holds the statement's last branch.
    pub(super) last: ExprId,
    /// The result of each source branch, in order, with the composable calls directly in it.
    pub(super) results: Vec<BranchResult>,
    /// Whether the source has an `else`; kotlinc adds an empty one to a statement without, so each
    /// run executes exactly one group.
    pub(super) has_else: bool,
    /// The empty `else` common lowering already gave a statement without one.
    pub(super) lowered_else: Option<ExprId>,
}

pub(super) struct BranchResult {
    /// The `if` whose branch this is: the statement, or an `else if` of its chain.
    pub(super) owner: ExprId,
    pub(super) result: ExprId,
    /// The source block the result wraps, which kotlinc's group is the group of.
    pub(super) block: ExprId,
    /// Whether the result is written in braces: a bare expression is not an `IrBlock` for kotlinc.
    pub(super) braced: bool,
    pub(super) calls: Vec<ExprId>,
}

/// The branched statements among a body's `statements`, as the pass can place their groups.
fn branched_statements(
    ir: &IrFile,
    calls: &HashMap<ExprId, ComposableCall>,
    statements: &[ExprId],
) -> Vec<BranchedStatement> {
    statements
        .iter()
        .filter_map(|&statement| branched_statement(ir, calls, statement))
        .collect()
}

fn branched_statement(
    ir: &IrFile,
    calls: &HashMap<ExprId, ComposableCall>,
    statement: ExprId,
) -> Option<BranchedStatement> {
    let mut results = Vec::new();
    let mut has_else = false;
    let mut lowered_else = None;
    // An `else if` is the `if` that is its enclosing one's `else`; kotlinc's `when` holds both
    // branches, so the chain's branches are one statement's.
    let mut owner = statement;
    loop {
        let IrExpr::When {
            branches,
            origin: IrWhenOrigin::If,
        } = &ir.exprs[owner as usize]
        else {
            return None;
        };
        let mut chained = None;
        for &(condition, result) in branches {
            match condition {
                Some(condition) if contains_call(ir, calls, condition) => return None,
                Some(_) => {}
                None if matches!(
                    &ir.exprs[result as usize],
                    IrExpr::When {
                        origin: IrWhenOrigin::If,
                        ..
                    }
                ) =>
                {
                    chained = Some(result);
                    continue;
                }
                // An `else` the source does not write is an empty block that wraps no source block.
                None if matches!(
                    &ir.exprs[result as usize],
                    IrExpr::Block { stmts, value: None } if stmts.is_empty()
                ) =>
                {
                    lowered_else = Some(result);
                    continue;
                }
                None => has_else = true,
            }
            let mut direct = Vec::new();
            let (block, braced) = source_block(ir, result);
            for statement in result_statements(ir, block) {
                let call = super::initializing_call(ir, statement, calls);
                if calls.contains_key(&call) {
                    super::value_calls(ir, call, calls, &mut direct);
                }
            }
            results.push(BranchResult {
                owner,
                result,
                block,
                braced,
                calls: direct,
            });
        }
        match chained {
            Some(next) => owner = next,
            None => break,
        }
    }
    if results.iter().all(|branch| branch.calls.is_empty()) {
        return None;
    }
    // A call anywhere but directly in a branch (a nested branch, a loop) needs groups of its own,
    // which stay unsupported.
    let mut inside = Vec::new();
    for branch in &results {
        collect_calls(ir, calls, branch.result, &mut inside);
    }
    let direct = results
        .iter()
        .flat_map(|branch| branch.calls.iter().copied())
        .collect::<crate::fx_hash::HashSet<_>>();
    if inside.iter().any(|call| !direct.contains(call)) {
        return None;
    }
    Some(BranchedStatement {
        last: owner,
        results,
        has_else,
        lowered_else,
    })
}

/// The expression a branch is written as: common lowering wraps it in a block of its own that
/// yields `Unit`. Whether it is a block in braces, which kotlinc's key tells apart.
fn source_block(ir: &IrFile, result: ExprId) -> (ExprId, bool) {
    if let IrExpr::Block {
        stmts,
        value: Some(unit),
    } = &ir.exprs[result as usize]
    {
        if let ([inner], IrExpr::UnitInstance) = (stmts.as_slice(), &ir.exprs[*unit as usize]) {
            return (
                *inner,
                matches!(ir.exprs[*inner as usize], IrExpr::Block { .. }),
            );
        }
    }
    // A braced branch whose last statement has a value is coerced to `Any` instead of wrapped.
    if let IrExpr::TypeOp {
        op: crate::ir::IrTypeOp::ImplicitCoercion,
        arg,
        ..
    } = &ir.exprs[result as usize]
    {
        return (
            *arg,
            matches!(ir.exprs[*arg as usize], IrExpr::Block { .. }),
        );
    }
    (result, false)
}

/// The statements of a branch result: a block's, or the result itself.
fn result_statements(ir: &IrFile, result: ExprId) -> Vec<ExprId> {
    match &ir.exprs[result as usize] {
        IrExpr::Block { stmts, value } => stmts.iter().copied().chain(*value).collect(),
        _ => vec![result],
    }
}

fn contains_call(ir: &IrFile, calls: &HashMap<ExprId, ComposableCall>, expression: ExprId) -> bool {
    let mut inside = Vec::new();
    collect_calls(ir, calls, expression, &mut inside);
    !inside.is_empty()
}

fn collect_calls(
    ir: &IrFile,
    calls: &HashMap<ExprId, ComposableCall>,
    expression: ExprId,
    out: &mut Vec<ExprId>,
) {
    if calls.contains_key(&expression) {
        out.push(expression);
    }
    crate::ir::for_each_child(&ir.exprs, expression, &mut |child| {
        collect_calls(ir, calls, child, out);
    });
}

/// The groups of a branched statement's branches, `buckets` holding the source-information
/// locations of each branch's calls in order. `None` when a branch has no source position.
pub(super) struct GroupPlacement<'a> {
    pub(super) source: &'a crate::plugins::PluginSourceView<'a>,
    pub(super) positions: &'a crate::diag::kotlinc_offsets::Utf16Offsets,
    pub(super) function_key: i32,
    pub(super) function_start: i32,
    pub(super) source_information: bool,
}

impl GroupPlacement<'_> {
    pub(super) fn place(
        &self,
        ir: &IrFile,
        statement: &BranchedStatement,
        locations: &[Vec<String>],
    ) -> Option<super::BranchGroups> {
        let mut groups = Vec::with_capacity(statement.results.len() + 1);
        let mut last = None;
        for (branch, locations) in statement.results.iter().zip(locations) {
            let span = self.source.expression_span(ir, branch.block)?;
            last = Some(span);
            let calls = !branch.calls.is_empty();
            let start_line = self.positions.line(span.lo) + 1;
            groups.push(super::BranchGroup {
                result: Some(branch.result),
                key: self.key(
                    self.positions.unit(span.lo) as i32,
                    self.positions.unit(span.hi) as i32,
                    branch.braced,
                ),
                source_information: (calls && self.source_information).then(|| locations.join(",")),
                calls,
                start_line,
                // A group around calls ends where it starts; an empty one ends at the result's end.
                end_line: if calls {
                    start_line
                } else {
                    self.positions.line(span.hi) + 1
                },
            });
        }
        if !statement.has_else {
            let last = last?;
            // Without an `else` the statement ends where its last branch does.
            let end = self.positions.unit(last.hi) as i32;
            let line = self.positions.line(last.hi) + 1;
            groups.push(super::BranchGroup {
                result: statement.lowered_else,
                key: self.key(end, end, true),
                source_information: None,
                calls: false,
                start_line: line,
                end_line: line,
            });
        }
        Some(super::BranchGroups {
            last: statement.last,
            owners: statement
                .results
                .iter()
                .map(|branch| branch.owner)
                .collect(),
            groups,
        })
    }

    /// `IrElement.sourceKey()`: the function's key folded with the element's offsets from the
    /// function's start, and a block's constant.
    fn key(&self, start: i32, end: i32, block: bool) -> i32 {
        let mut hash = self.function_key;
        hash = hash
            .wrapping_mul(31)
            .wrapping_add(start - self.function_start);
        hash = hash
            .wrapping_mul(31)
            .wrapping_add(end - self.function_start);
        if block {
            hash = hash.wrapping_mul(31).wrapping_add(2);
        }
        hash
    }
}

/// The groups of one `if` statement's branches: each source branch's, then the empty `else` kotlinc
/// adds to a statement that has none.
pub(in crate::plugins::compose) struct BranchGroups {
    /// The last `if` of the chain, to which the added `else` belongs.
    pub(in crate::plugins::compose) last: ExprId,
    /// The `if` each source branch belongs to.
    pub(in crate::plugins::compose) owners: Vec<ExprId>,
    pub(in crate::plugins::compose) groups: Vec<BranchGroup>,
}

/// One branch's replace group.
pub(in crate::plugins::compose) struct BranchGroup {
    /// The branch's result, which the group wraps; the `else` common lowering added is the empty
    /// block it already made, and one it did not make is absent.
    pub(in crate::plugins::compose) result: Option<ExprId>,
    /// The group's key: `sourceKey` of the result expression.
    pub(in crate::plugins::compose) key: i32,
    /// The `sourceInformation` string, for a branch that calls composables and when the option asks
    /// for it.
    pub(in crate::plugins::compose) source_information: Option<String>,
    /// Whether the branch calls composables, which decides where the group ends.
    pub(in crate::plugins::compose) calls: bool,
    /// The 1-based lines of the group's start and end.
    pub(in crate::plugins::compose) start_line: u32,
    pub(in crate::plugins::compose) end_line: u32,
}

/// A body's branched statements and where each branch's calls are listed: the function's own
/// source information is bucket 0, and each branch result has the next bucket, in order.
pub(super) struct Branched {
    statements: Vec<BranchedStatement>,
    /// The calls in the branches, in source order.
    pub(super) calls: Vec<ExprId>,
    bucket_of: HashMap<ExprId, usize>,
    pub(super) buckets: usize,
}

impl Branched {
    /// The branched statements of a restartable body; a function with a result has none.
    pub(super) fn of(
        ir: &IrFile,
        calls: &HashMap<ExprId, ComposableCall>,
        statements: &[ExprId],
        plain: bool,
    ) -> Self {
        let statements = if plain {
            Vec::new()
        } else {
            branched_statements(ir, calls, statements)
        };
        let mut bucket_of = HashMap::default();
        let mut in_branches = Vec::new();
        let mut buckets = 1;
        for result in statements.iter().flat_map(|statement| &statement.results) {
            for &call in &result.calls {
                bucket_of.insert(call, buckets);
                in_branches.push(call);
            }
            buckets += 1;
        }
        Self {
            statements,
            calls: in_branches,
            bucket_of,
            buckets,
        }
    }

    pub(super) fn bucket_of(&self, call: ExprId) -> usize {
        self.bucket_of.get(&call).copied().unwrap_or(0)
    }

    /// The groups of every statement, once the calls' locations are gathered by bucket.
    pub(super) fn groups(
        &self,
        ir: &IrFile,
        placement: &GroupPlacement<'_>,
        locations: &[Vec<String>],
        function: Span,
        rejections: &mut Vec<PluginRejection>,
    ) -> Vec<BranchGroups> {
        let mut groups = Vec::with_capacity(self.statements.len());
        let mut next = 1;
        for statement in &self.statements {
            let count = statement.results.len();
            match placement.place(ir, statement, &locations[next..next + count]) {
                Some(placed) => groups.push(placed),
                None => rejections.push(PluginRejection {
                    refusal: true,
                    span: function,
                    message: super::unsupported("a composable branch without a source position"),
                }),
            }
            next += count;
        }
        groups
    }
}
