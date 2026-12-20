//! How a same-module callee's body uses the suspend function parameters it inlines.
//!
//! The backend places such a parameter's literal wherever the callee's compiled body uses it: at
//! each invoke, or (once it regenerates them) inside the object a suspend lambda of the callee's
//! body is regenerated as. It places a parameter used in one of those ways, not in both and not in
//! any other (stored, passed on, returned), so a call whose callee uses a parameter otherwise stays
//! expanded in IR.

use crate::fx_hash::HashSet;
use crate::ir::{for_each_child, ExprId, FunId, IrExpr, IrFile};

#[derive(Default)]
struct ParameterUses {
    /// The body invokes the parameter in its own frame.
    invoked: bool,
    /// A suspend lambda the body builds captures the parameter.
    retained: bool,
    /// A use the backend does not place.
    other: bool,
}

impl ParameterUses {
    fn merge(&mut self, other: Self) {
        self.invoked |= other.invoked;
        self.retained |= other.retained;
        self.other |= other.other;
    }

    /// The backend places a parameter that is invoked in the callee's own frame, or captured by a
    /// suspend lambda it regenerates, but not both: one placement per parameter.
    fn is_placeable(&self) -> bool {
        !self.other && !(self.invoked && self.retained)
    }
}

/// Whether the body of `function` uses each of its parameters at `positions` (among its declared
/// parameters, the extension receiver counted when `extension_receiver`) in a way the backend
/// places (see [`ParameterUses::is_placeable`]).
pub(super) fn places_each_in_compiled_body(
    ir: &IrFile,
    function: FunId,
    extension_receiver: bool,
    positions: &[usize],
) -> bool {
    let function = &ir.functions[function as usize];
    let Some(body) = function.body else {
        return false;
    };
    let first = u32::from(function.dispatch_receiver.is_some() && !function.is_static)
        + u32::from(extension_receiver);
    positions.iter().all(|&position| {
        let tainted = HashSet::from_iter([first + position as u32]);
        uses(ir, body, &tainted, &mut HashSet::default()).is_placeable()
    })
}

/// How `body`, which numbers its own values, uses the values `tainted`.
fn uses(
    ir: &IrFile,
    body: ExprId,
    tainted: &HashSet<u32>,
    seen: &mut HashSet<(ExprId, Vec<u32>)>,
) -> ParameterUses {
    let mut found = ParameterUses::default();
    let mut key: Vec<u32> = tainted.iter().copied().collect();
    key.sort_unstable();
    if !seen.insert((body, key)) {
        return found;
    }
    let holds = |expression: ExprId| matches!(ir.expr(expression), IrExpr::GetValue(value) if tainted.contains(value));
    let mut pending = vec![body];
    while let Some(expression) = pending.pop() {
        match ir.expr(expression) {
            IrExpr::GetValue(value) if tainted.contains(value) => found.other = true,
            IrExpr::InvokeFunction { func, args, .. } if holds(*func) => {
                found.invoked = true;
                pending.extend(args.iter().copied());
            }
            IrExpr::Lambda {
                impl_fn,
                captures,
                inline_body,
                ..
            } => {
                let inner: HashSet<u32> = captures
                    .iter()
                    .enumerate()
                    .filter(|&(_, &capture)| holds(capture))
                    .map(|(position, _)| position as u32)
                    .collect();
                pending.extend(captures.iter().copied().filter(|&capture| !holds(capture)));
                if inner.is_empty() {
                    continue;
                }
                if ir.suspend_funs.contains(impl_fn) {
                    found.retained = true;
                } else if let Some(lambda_body) =
                    inline_body.or(ir.functions[*impl_fn as usize].body)
                {
                    found.merge(uses(ir, lambda_body, &inner, seen));
                } else {
                    found.other = true;
                }
            }
            _ => for_each_child(&ir.exprs, expression, &mut |child| pending.push(child)),
        }
    }
    found
}
