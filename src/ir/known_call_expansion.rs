//! Expanding a call whose exact target is a small function of the same file.
//!
//! A `Callee::Local` call names its function exactly: no receiver, no dispatch, no type arguments.
//! When that function's body is small and calls no other expandable function, the call is replaced
//! by a copy of the body (the machinery an `inline` function's expansion uses): the arguments are
//! bound to fresh locals in argument order, the copy is renumbered into the caller's values, and
//! its returns leave a frame that replaces the call. Order of evaluation, effects and results are
//! those of the call. A backend that wants the call kept (the JVM) does not run this pass.

use super::{ExprId, IrExpr, IrFile};
use crate::fx_hash::{HashMap, HashSet};
use crate::inline_expansion::{
    fresh_value_base, splice_inline_body, InlineBodySplice, InlineOperand, SplicedResult,
};
use crate::ir::Callee;

/// The most expressions a function's body may have to be expanded at each of its calls.
const EXPANDED_BODY_NODES: usize = 24;

impl IrFile {
    /// Expand every call of a small same-file function in place. Returns how many it expanded.
    pub fn expand_known_calls(&mut self) -> usize {
        let candidates = self.expandable_functions();
        if candidates.is_empty() {
            return 0;
        }
        let suspend: HashSet<u32> = self.suspend_funs.iter().copied().collect();
        let mut next_temporary = fresh_value_base(self);
        let no_bindings = HashMap::default();
        let mut expanded = 0;
        for caller in 0..self.functions.len() {
            let Some(body) = self.functions[caller].body else {
                continue;
            };
            if suspend.contains(&(caller as u32)) || candidates.contains_key(&(caller as u32)) {
                continue;
            }
            for site in self.call_sites_in(body) {
                let IrExpr::Call {
                    callee,
                    dispatch_receiver: None,
                    args,
                } = self.expr(site).clone()
                else {
                    continue;
                };
                let Callee::Local {
                    function,
                    type_arguments,
                } = *callee
                else {
                    continue;
                };
                let Some(&inner) = candidates.get(&function) else {
                    continue;
                };
                if !type_arguments.is_empty()
                    || args.len() != self.functions[function as usize].params.len()
                {
                    continue;
                }
                let statement = self.functions[function as usize].ret == crate::types::Ty::Unit;
                let Ok(spliced) = splice_inline_body(
                    self,
                    InlineBodySplice {
                        function,
                        body: inner,
                        operands: args.into_iter().map(InlineOperand::Value).collect(),
                        bindings: &no_bindings,
                        reified_bindings: &no_bindings,
                        statement,
                        label_prefix: "$known_call$",
                    },
                    &mut next_temporary,
                ) else {
                    continue;
                };
                let mut statements = spliced.statements;
                let value = match spliced.produced {
                    SplicedResult::Value(value) => value,
                    SplicedResult::Statement(statement) => {
                        statements.push(statement);
                        self.add_expr(IrExpr::UnitInstance)
                    }
                };
                self.exprs[site as usize] = IrExpr::Block {
                    stmts: statements,
                    value: Some(value),
                };
                self.inline_regions.insert(site);
                self.mark_inline_result_boundary(site);
                expanded += 1;
            }
        }
        expanded
    }

    /// The functions a call may expand, with the body expression each is copied from: a body of at
    /// most [`EXPANDED_BODY_NODES`] expressions that calls no function of this file by
    /// `Callee::Local` (so one round of expansion is the whole expansion), is not suspend, and is
    /// no `tailrec` loop.
    fn expandable_functions(&self) -> HashMap<u32, ExprId> {
        let suspend: HashSet<u32> = self.suspend_funs.iter().copied().collect();
        let mut candidates = HashMap::default();
        for (index, function) in self.functions.iter().enumerate() {
            let Some(body) = function.body else {
                continue;
            };
            if suspend.contains(&(index as u32)) || function.dispatch_receiver.is_some() {
                continue;
            }
            let mut nodes = HashSet::default();
            crate::inline_expansion::mark_subtree(self, body, &mut nodes);
            if nodes.len() > EXPANDED_BODY_NODES {
                continue;
            }
            let calls_local = nodes.iter().any(|&node| {
                matches!(
                    self.expr(node),
                    IrExpr::Call {
                        callee,
                        ..
                    } if matches!(
                        **callee,
                        Callee::Local { .. }
                            | Callee::LocalDefault(_)
                            | Callee::LocalWithDefaults { .. }
                    )
                )
            });
            if !calls_local {
                candidates.insert(index as u32, body);
            }
        }
        candidates
    }

    fn call_sites_in(&self, body: ExprId) -> Vec<ExprId> {
        let mut nodes = HashSet::default();
        crate::inline_expansion::mark_subtree(self, body, &mut nodes);
        let mut sites: Vec<ExprId> = nodes
            .into_iter()
            .filter(|&node| matches!(self.expr(node), IrExpr::Call { .. }))
            .collect();
        sites.sort_unstable();
        sites
    }
}
