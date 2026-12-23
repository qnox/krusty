//! Finding the suspensions that the IR coroutine machine cannot see.
//!
//! A lambda passed to a classpath `inline` function is not a closure: once the call is spliced, its
//! body runs in the enclosing method's own frame. The IR machine nevertheless stops at every
//! `Lambda` (`expr_calls_suspend` does so deliberately), so a suspension in such a body is invisible
//! to it — the enclosing function is classified as having no suspension point at all, and the
//! spliced call is then emitted with no continuation to pass. That is the
//! `call arity mismatch` bail.
//!
//! These are the suspensions whose machine moves to emission, where the spliced body's own locals
//! exist.
//!
//! Carrying an `inline_body` is NOT by itself proof that the body will run in this frame: the
//! emitter may decline the splice, in which case the lambda is realized as an ordinary `invoke` and
//! the suspension belongs to that method instead. So this answer alone must never take a function
//! away from the IR machine. The routing gate is the conjunction — a function the IR machine finds
//! no suspension point in, which nevertheless has one here — because that is exactly the function
//! that would otherwise be emitted with no continuation to pass.

use super::super::is_suspension_point;
use super::super::lambda_placement::recorded_placement;
use crate::inline_parameters::is_inline_parameter;
use crate::placed_lambda_captures::is_placed_capture;
use krusty::fx_hash::HashSet;
use krusty::ir::{for_each_child, Callee, ExprId, InlineLambdaPlacement, IrExpr, IrFile};
use krusty::libraries::InlineKind;

/// Whether `expression` is a call whose callee the JVM backend may splice here: a classpath
/// inline callee, or a same-module one inlined from its compiled body
/// ([`IrFile::compiled_inline_call`]), whose lambdas the backend places exactly as a library's.
///
/// Carrying an `inline_body` does NOT make a lambda's body part of this frame: lowering attaches
/// one wherever it can, including to the lambda of an ordinary function (`launch { … }`). Only the
/// argument of an INLINE call can be spliced, so only there does the body belong to this frame.
pub(crate) fn calls_an_inline_function(ir: &IrFile, expression: ExprId) -> bool {
    if ir.compiled_inline_call(expression).is_some() {
        return true;
    }
    let IrExpr::Call {
        callee: call_callee,
        ..
    } = &ir.exprs[expression as usize]
    else {
        return false;
    };
    let Callee::Static { inline, .. } = &**call_callee else {
        return false;
    };
    // The emitter splices an inline function's `$default` bridge like the function itself, its
    // masks resolving the bridge's header, so a defaulted call's lambda runs in this frame too.
    !matches!(inline, InlineKind::None)
}

/// Suspension points inside the `inline_body` of a lambda reached from `body`, in encounter order.
///
/// A nested lambda that is *not* inlined is a real closure boundary and stops the walk, exactly as
/// it does for the IR machine: its body belongs to a generated `invoke`, not to this frame.
pub(crate) fn spliced_inline_suspensions(
    ir: &IrFile,
    body: ExprId,
    suspend_set: &HashSet<u32>,
) -> Vec<ExprId> {
    SuspensionSearch::new(ir, suspend_set, false).run(body, false)
}

/// EVERY suspension this frame runs, in encounter order: its own, and those inside the spliced
/// bodies it will contain.
///
/// A function with both kinds cannot be split between two machines — one method has one dispatch —
/// so when the emit-time machine takes such a function it takes all of them.
pub(crate) fn frame_suspensions(
    ir: &IrFile,
    body: ExprId,
    suspend_set: &HashSet<u32>,
) -> Vec<ExprId> {
    SuspensionSearch::new(ir, suspend_set, true).run(body, true)
}

/// Whether a non-local return in a body that will be spliced crosses a `finally` boundary.
///
/// Return boxing is sufficient for a direct non-local return, but the emit-time machine cannot yet
/// route a return through a `finally`: `linearize_finally_returns` stops at a lambda boundary, and
/// the machine deliberately rejects an unnormalized returning `try/finally`.
/// Keep that unsupported shape on the old fail-closed path while admitting the direct returns this
/// pass can represent.
pub(crate) fn spliced_return_crosses_finally(ir: &IrFile, body: ExprId) -> bool {
    let mut stack = vec![(body, false, false, false)];
    let mut seen = HashSet::default();
    while let Some((at, inlined, spliceable, crosses_finally)) = stack.pop() {
        if !seen.insert((at, inlined, spliceable, crosses_finally)) {
            continue;
        }
        match &ir.exprs[at as usize] {
            IrExpr::Return(_) if inlined && crosses_finally => return true,
            IrExpr::Lambda {
                captures,
                inline_body,
                ..
            } => {
                for (position, &capture) in captures.iter().enumerate() {
                    // A placed capture runs wherever the spliced body invokes it, which may be
                    // inside a `try` of that body: count every finalizer the body holds.
                    let placed = spliceable && is_placed_capture(ir, at, position);
                    let crosses = crosses_finally
                        || (placed && inline_body.is_some_and(|inner| holds_a_finally(ir, inner)));
                    stack.push((capture, inlined, placed, crosses));
                }
                if let (true, Some(&inner)) = (spliceable, inline_body.as_ref()) {
                    stack.push((inner, true, false, crosses_finally));
                }
                continue;
            }
            IrExpr::Try {
                body,
                catches,
                finally,
                ..
            } => {
                let protected_crosses = crosses_finally || finally.is_some();
                stack.push((*body, inlined, spliceable, protected_crosses));
                for catch in catches {
                    stack.push((catch.body, inlined, spliceable, protected_crosses));
                }
                if let Some(finally) = finally {
                    // A return FROM this finalizer does not cross the same finalizer, but it still
                    // crosses any one surrounding this `try`.
                    stack.push((*finally, inlined, spliceable, crosses_finally));
                }
                continue;
            }
            _ => {}
        }
        for_each_child(&ir.exprs, at, &mut |child| {
            let spliceable = operand_spliceable(ir, at, child, spliceable);
            stack.push((child, inlined, spliceable, crosses_finally))
        });
    }
    false
}

/// Whether a SPLICED body still suspends inside a `try` that produces a value, after normalization.
///
/// Such an arm keeps the call's raw `Object` result and stores it straight into the arm's local,
/// which the emitted frame then describes as a scalar. The value-`try` desugar the spliced body
/// gets (`desugar_spliced_value_try`) binds the arms of a `try` that is the body's own value or a
/// statement's operand; one nested deeper in an expression (`1 + try { … }`) is not reached, and a
/// machine must not claim it.
pub(crate) fn suspends_in_a_value_try(
    ir: &IrFile,
    body: ExprId,
    suspend_set: &HashSet<u32>,
) -> bool {
    let mut stack = vec![(body, false)];
    let mut seen = HashSet::default();
    while let Some((at, spliced)) = stack.pop() {
        if !seen.insert((at, spliced)) {
            continue;
        }
        match &ir.exprs[at as usize] {
            IrExpr::Lambda {
                captures,
                inline_body,
                ..
            } => {
                for &capture in captures {
                    stack.push((capture, spliced));
                }
                if let Some(&inner) = inline_body.as_ref() {
                    stack.push((inner, true));
                }
                continue;
            }
            IrExpr::Try { body, result, .. }
                if spliced
                    && *result != krusty::types::Ty::Unit
                    && tail_value(ir, *body)
                        .is_some_and(|value| holds_a_suspension(ir, value, suspend_set)) =>
            {
                // Only when the VALUE is the suspension. A body that binds it first
                // (`try { val v = one(x); v }`) hands the arm an ordinary local, which is stored
                // with the adaptation the arm expects.
                return true;
            }
            _ => {}
        }
        for_each_child(&ir.exprs, at, &mut |child| stack.push((child, spliced)));
    }
    false
}

/// Whether `body` holds a `try` with a `finally`, closure boundaries included.
fn holds_a_finally(ir: &IrFile, body: ExprId) -> bool {
    let mut stack = vec![body];
    let mut seen = HashSet::default();
    while let Some(at) = stack.pop() {
        if !seen.insert(at) {
            continue;
        }
        if matches!(
            &ir.exprs[at as usize],
            IrExpr::Try {
                finally: Some(_),
                ..
            }
        ) {
            return true;
        }
        for_each_child(&ir.exprs, at, &mut |child| stack.push(child));
    }
    false
}

/// The expression a block yields, or the expression itself when it is not a block.
fn tail_value(ir: &IrFile, body: ExprId) -> Option<ExprId> {
    match &ir.exprs[body as usize] {
        IrExpr::Block { value, .. } => *value,
        _ => Some(body),
    }
}

/// Any suspension reachable in `body`, closure boundaries included — a conservative "this region
/// suspends" for deciding whether a shape is safe to claim.
fn holds_a_suspension(ir: &IrFile, body: ExprId, suspend_set: &HashSet<u32>) -> bool {
    let mut stack = vec![body];
    let mut seen = HashSet::default();
    while let Some(at) = stack.pop() {
        if !seen.insert(at) {
            continue;
        }
        if is_suspension_point(ir, at, suspend_set) {
            return true;
        }
        for_each_child(&ir.exprs, at, &mut |child| stack.push(child));
    }
    false
}

/// The implementation methods of the lambdas whose spliced bodies carry a suspension.
///
/// Such a lambda has two bodies: the template the splice consumes, and the standalone `invoke` the
/// emitter would otherwise write. Only the spliced one is given a continuation to pass — the
/// standalone copy cannot be, because it has no continuation of its own — so it must not be emitted.
/// It is dead in any case: every call to the lambda is spliced.
pub(crate) fn spliced_suspension_lambda_impls(
    ir: &IrFile,
    body: ExprId,
    suspend_set: &HashSet<u32>,
) -> Vec<u32> {
    let mut impls = Vec::new();
    let mut seen = HashSet::default();
    collect_impls(ir, body, suspend_set, &mut seen, &mut impls);
    impls
}

fn collect_impls(
    ir: &IrFile,
    expression: ExprId,
    suspend_set: &HashSet<u32>,
    seen: &mut HashSet<ExprId>,
    out: &mut Vec<u32>,
) {
    collect(ir, expression, suspend_set, false, seen, out);
}

fn collect(
    ir: &IrFile,
    expression: ExprId,
    suspend_set: &HashSet<u32>,
    spliceable: bool,
    seen: &mut HashSet<ExprId>,
    out: &mut Vec<u32>,
) {
    if !seen.insert(expression) {
        return;
    }
    if let IrExpr::Lambda {
        impl_fn,
        captures,
        inline_body: Some(inline_body),
        ..
    } = &ir.exprs[expression as usize]
    {
        // Only a lambda whose body is actually spliced loses its standalone `invoke`; one passed to
        // an ordinary function is a real closure and needs it.
        if !spliceable {
            for &capture in captures {
                collect(ir, capture, suspend_set, false, seen, out);
            }
            return;
        }
        let found = SuspensionSearch::new(ir, suspend_set, false).run(*inline_body, true);
        if !found.is_empty() && !out.contains(impl_fn) {
            out.push(*impl_fn);
        }
        for (position, &capture) in captures.iter().enumerate() {
            let placed = is_placed_capture(ir, expression, position);
            collect(ir, capture, suspend_set, placed, seen, out);
        }
        collect(ir, *inline_body, suspend_set, false, seen, out);
        return;
    }
    let mut children = Vec::new();
    for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
    for child in children {
        let spliceable = operand_spliceable(ir, expression, child, spliceable);
        collect(ir, child, suspend_set, spliceable, seen, out);
    }
}

/// Whether `child`, an operand of `expression`, can be spliced into this frame. A call decides for
/// its own operands: only an argument of an inline call that its declaration publishes as an inline
/// parameter can. A `noinline` or non-function parameter, and any argument whose parameter facts are
/// missing or misaligned, is materialized by the emitter as an ordinary function object. Anything
/// else (a coercion, a block, an argument wrapper) passes its parent's answer on.
fn operand_spliceable(ir: &IrFile, expression: ExprId, child: ExprId, spliceable: bool) -> bool {
    match &ir.exprs[expression as usize] {
        IrExpr::Call { .. } | IrExpr::MethodCall { .. } => {
            calls_an_inline_function(ir, expression)
                && inline_parameter_arguments(ir, expression).contains(&child)
        }
        _ => spliceable,
    }
}

/// The operands `call` passes its callee's parameters, a dispatch receiver excluded: a static or
/// top-level call's arguments, and a member call's.
pub(crate) fn call_arguments(ir: &IrFile, call: ExprId) -> Option<Vec<ExprId>> {
    match &ir.exprs[call as usize] {
        IrExpr::Call { args, .. } => Some(args.clone()),
        IrExpr::MethodCall { args, .. } => args.iter().copied().collect(),
        _ => None,
    }
}

/// The arguments of `call` bound to an inline parameter, the only literals the method inliner
/// expands in place; a `noinline` literal or any other operand stays an ordinary value. Neither
/// is a suspend literal the callee's body never uses, which no frame runs, nor one it hands to an
/// object it constructs, whose method runs the literal in its own frame: the only thing a function
/// that is not itself suspend can do with one.
fn inline_parameter_arguments(ir: &IrFile, call: ExprId) -> Vec<ExprId> {
    let Some(args) = call_arguments(ir, call) else {
        return Vec::new();
    };
    let suspending_callee = ir.suspend_calls.contains_key(&call);
    args.iter()
        .enumerate()
        .filter(|&(parameter, _)| is_inline_parameter(ir, call, parameter) == Some(true))
        .filter(|&(_, &argument)| {
            !is_suspend_literal(ir, argument)
                || suspending_callee
                    && recorded_placement(ir, argument)
                        .is_some_and(InlineLambdaPlacement::runs_in_frame)
        })
        .map(|(_, &argument)| argument)
        .collect()
}

/// Whether `expression` is a suspend lambda literal.
fn is_suspend_literal(ir: &IrFile, expression: ExprId) -> bool {
    matches!(&ir.exprs[expression as usize], IrExpr::Lambda { impl_fn, .. }
        if ir.suspend_funs.contains(impl_fn))
}

/// The suspensions of `body` that sit in the literal lambda of a call whose callee the method
/// inliner places in this frame, in encounter order: a classpath inline function that does not
/// suspend, or a classpath inline suspend function spliced from its `$$forInline` copy. kotlinc's
/// coroutine transformer takes them once the method inliner has placed the lambda, including
/// nested placed lambdas. A suspend callee's copy carries its own suspension markers, so the
/// transformer takes the suspensions of the copy and of the lambda in one machine. `None` when a
/// non-placed spliced body suspends anywhere else, since those keep the emit-time machine.
pub(crate) fn placed_lambda_suspensions(
    ir: &IrFile,
    body: ExprId,
    suspend_set: &HashSet<u32>,
) -> Option<Vec<ExprId>> {
    let mut search = HostedSearch {
        ir,
        suspend_set,
        seen: HashSet::default(),
        found: Vec::new(),
    };
    search.walk(body, Frame::Own, Host::None)?;
    Some(search.found)
}

/// Where an expression's code runs, for [`placed_lambda_suspensions`].
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Frame {
    /// The function's own body.
    Own,
    /// The body of a literal lambda the method inliner places in this frame.
    Placed,
    /// Any other spliced body.
    Spliced,
}

/// What a lambda operand of the enclosing call becomes.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Host {
    /// A real closure: its body runs in its own method.
    None,
    /// Placed by the method inliner in this frame (see [`places_literal_lambdas`]).
    Placed,
    /// Spliced by any other route.
    Other,
}

struct HostedSearch<'a> {
    ir: &'a IrFile,
    suspend_set: &'a HashSet<u32>,
    seen: HashSet<(ExprId, Frame, Host)>,
    found: Vec<ExprId>,
}

impl HostedSearch<'_> {
    fn walk(&mut self, expression: ExprId, frame: Frame, host: Host) -> Option<()> {
        let ir = self.ir;
        if !self.seen.insert((expression, frame, host)) {
            return Some(());
        }
        if frame != Frame::Own && is_suspension_point(ir, expression, self.suspend_set) {
            if frame == Frame::Spliced {
                return None;
            }
            if !self.found.contains(&expression) {
                self.found.push(expression);
            }
        }
        if let IrExpr::Lambda {
            captures,
            inline_body,
            ..
        } = &ir.exprs[expression as usize]
        {
            for (position, &capture) in captures.iter().enumerate() {
                let placed = host != Host::None && is_placed_capture(ir, expression, position);
                self.walk(capture, frame, if placed { host } else { Host::None })?;
            }
            if let (true, Some(&body)) = (host != Host::None, inline_body.as_ref()) {
                let placed = host == Host::Placed && frame != Frame::Spliced;
                self.walk(
                    body,
                    if placed {
                        Frame::Placed
                    } else {
                        Frame::Spliced
                    },
                    Host::None,
                )?;
            }
            return Some(());
        }
        let operands = match &ir.exprs[expression as usize] {
            IrExpr::Call { .. } | IrExpr::MethodCall { .. }
                if !calls_an_inline_function(ir, expression) =>
            {
                Host::None
            }
            IrExpr::Call { .. } | IrExpr::MethodCall { .. }
                if places_literal_lambdas(ir, expression, self.suspend_set) =>
            {
                Host::Placed
            }
            IrExpr::Call { .. } | IrExpr::MethodCall { .. } => Host::Other,
            _ => host,
        };
        // Only an argument bound to an inline parameter is placed; a `noinline` literal is a
        // function object with its own `invoke`, and so is any receiver.
        let placed = (operands == Host::Placed).then(|| inline_parameter_arguments(ir, expression));
        let mut children = Vec::new();
        for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
        for child in children {
            let host = match &placed {
                Some(placed) if !placed.contains(&child) => Host::None,
                _ => operands,
            };
            self.walk(child, frame, host)?;
        }
        Some(())
    }
}

/// Whether the method inliner places the literal lambdas of `call`, a call to an inline function,
/// in this frame, where kotlinc's coroutine transformer then takes their suspensions.
///
/// Every callee that does not suspend is one: kotlinc's method inliner places the lambda, reified
/// or not (`repeat`, `forEach`, `run`), and its transformer then builds the caller's one machine
/// over the inlined bytecode, the lambda's suspensions included. So is a callable inline suspend
/// callee, whose `$$forInline` copy is what the emitter splices (the same rule as
/// `try_splice_static_inline`): the copy is the untransformed body, its call to another
/// suspend function marked as kotlinc's codegen marks one, so the transformer builds a single
/// machine over the copy, the placed lambda and the caller, and the call is no state of its own.
/// A reified suspend callee is neither: it splices no `$$forInline` copy. A same-module callee
/// inlined from its compiled body ([`IrFile::compiled_inline_call`]) is one too: kotlinc's
/// `IrSourceCompilerForInline` hands the method inliner that body, and the transformer then runs
/// over the caller's inlined bytecode, so the machine takes the lambda's suspensions as the
/// caller's own. That holds of a suspend callee inlined from its compiled body too, whose
/// own suspensions the transformer takes with the lambda's: the call is no state of its own.
fn places_literal_lambdas(ir: &IrFile, call: ExprId, suspend_set: &HashSet<u32>) -> bool {
    if ir.compiled_inline_call(call).is_some() {
        return true;
    }
    let reified = ir.reified_call_subst.contains_key(&call);
    if is_suspension_point(ir, call, suspend_set) {
        let can_inline = matches!(
            &ir.exprs[call as usize],
            IrExpr::Call {
                callee: call_callee,
                ..
            } if matches!(&**call_callee, Callee::Static {
                    inline: InlineKind::CanInline,
                    ..
                })
        );
        return !reified && can_inline && ir.suspend_calls.contains_key(&call);
    }
    true
}

/// One search for the suspensions a frame runs: what it counts, and what it has found so far.
struct SuspensionSearch<'a> {
    ir: &'a IrFile,
    suspend_set: &'a HashSet<u32>,
    /// Record the suspensions this frame runs directly as well, not only the ones the IR machine
    /// cannot see.
    every: bool,
    seen: HashSet<ExprId>,
    found: Vec<ExprId>,
}

impl<'a> SuspensionSearch<'a> {
    fn new(ir: &'a IrFile, suspend_set: &'a HashSet<u32>, every: bool) -> Self {
        Self {
            ir,
            suspend_set,
            every,
            seen: HashSet::default(),
            found: Vec::new(),
        }
    }

    /// The suspensions found from `body`, which is itself spliced when `inlined`.
    fn run(mut self, body: ExprId, inlined: bool) -> Vec<ExprId> {
        self.walk(body, inlined, false);
        self.found
    }

    /// `inlined`: this expression already sits inside a body that runs in this frame; only then
    /// does a suspension count, unless `every` holds, because only then is it invisible to the IR
    /// machine. `spliceable`: it is an operand of an inline call, so a lambda here has its body
    /// spliced rather than realized as a closure.
    fn walk(&mut self, expression: ExprId, inlined: bool, spliceable: bool) {
        let ir = self.ir;
        if !self.seen.insert(expression) {
            return;
        }
        if (inlined || self.every) && is_suspension_point(ir, expression, self.suspend_set) {
            self.found.push(expression);
        }
        if let IrExpr::Lambda {
            captures,
            inline_body,
            ..
        } = &ir.exprs[expression as usize]
        {
            // The captures are evaluated by THIS frame, whatever the lambda is. A literal lambda the
            // spliced body only invokes is placed at each invocation, so its body runs here too.
            for (position, &capture) in captures.iter().enumerate() {
                let placed = spliceable && is_placed_capture(ir, expression, position);
                self.walk(capture, inlined, placed);
            }
            // A spliced body runs in this frame; a real closure's does not — and only the operand of
            // an inline call is spliced, however the lowering filled `inline_body` in.
            if let (true, Some(&body)) = (spliceable, inline_body.as_ref()) {
                self.walk(body, true, false);
            }
            return;
        }
        // A lambda held by anything but a call is still the operand of whatever call encloses it.
        let mut children = Vec::new();
        for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
        for child in children {
            let spliceable = operand_spliceable(ir, expression, child, spliceable);
            self.walk(child, inlined, spliceable);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::IrIntrinsicSuspensionPoint;
    use krusty::types::{InlineParameterModifier, Ty};

    /// Mark `point` as a suspension the way an intrinsic one is recorded, so these tests need no
    /// function table.
    fn suspension(ir: &mut IrFile) -> ExprId {
        let point = ir.add_expr(IrExpr::UnitInstance);
        ir.intrinsic_suspension_points.insert(
            point,
            IrIntrinsicSuspensionPoint {
                result: Ty::Unit,
                kept_call: None,
            },
        );
        point
    }

    fn lambda(ir: &mut IrFile, captures: Vec<ExprId>, inline_body: Option<ExprId>) -> ExprId {
        ir.add_expr(IrExpr::Lambda {
            impl_fn: 0,
            arity: 0,
            captures,
            sam: None,
            inline_body,
        })
    }

    /// A call to an `inline` function taking `argument` — the only position whose lambda is spliced.
    fn inline_call(ir: &mut IrFile, argument: ExprId) -> ExprId {
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(krusty::ir::Callee::Static {
                owner: krusty::types::TypeName::from("LibKt"),
                name: "with".to_string(),
                descriptor: "(Lkotlin/jvm/functions/Function0;)Ljava/lang/Object;".to_string(),
                inline: InlineKind::CanInline,
            }),
            dispatch_receiver: None,
            args: vec![argument],
        });
        publish_inline_parameter(ir, call);
        call
    }

    /// Publish the one parameter of `call` as an inline function-typed parameter, as the call
    /// realization does for a dependency's inline function.
    fn publish_inline_parameter(ir: &mut IrFile, call: ExprId) {
        ir.call_inline_modifiers
            .insert(call, Box::new([InlineParameterModifier::None]));
        ir.call_declared_params
            .insert(call, Box::new([Ty::fun(Vec::new(), Ty::Unit)]));
    }

    #[test]
    fn a_suspension_in_this_frame_is_not_one_the_ir_machine_misses() {
        let mut ir = IrFile::default();
        let point = suspension(&mut ir);
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![point],
            value: None,
        });
        assert!(spliced_inline_suspensions(&ir, body, &HashSet::default()).is_empty());
    }

    #[test]
    fn a_suspension_in_a_spliced_inline_body_is_found() {
        let mut ir = IrFile::default();
        let point = suspension(&mut ir);
        let lam = lambda(&mut ir, Vec::new(), Some(point));
        let call = inline_call(&mut ir, lam);
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![call],
            value: None,
        });
        assert_eq!(
            spliced_inline_suspensions(&ir, body, &HashSet::default()),
            [point]
        );
    }

    /// A lambda with no `inline_body` is a real closure: its body belongs to a generated `invoke`
    /// and is not an expression child at all, so nothing about it reaches this frame. Its captures
    /// still do — and those the IR machine already sees.
    #[test]
    fn the_captures_of_a_lambda_belong_to_the_enclosing_frame() {
        for spliced in [false, true] {
            let mut ir = IrFile::default();
            let capture = suspension(&mut ir);
            let inner = suspension(&mut ir);
            let lam = lambda(&mut ir, vec![capture], spliced.then_some(inner));
            let call = inline_call(&mut ir, lam);
            let body = ir.add_expr(IrExpr::Block {
                stmts: vec![call],
                value: None,
            });
            let found = spliced_inline_suspensions(&ir, body, &HashSet::default());
            assert!(
                !found.contains(&capture),
                "a capture is evaluated by this frame and is already visible to the IR machine"
            );
            assert_eq!(found.contains(&inner), spliced);
        }
    }

    #[test]
    fn nested_spliced_bodies_are_all_in_this_frame() {
        let mut ir = IrFile::default();
        let inner_point = suspension(&mut ir);
        let inner_call = {
            let inner = lambda(&mut ir, Vec::new(), Some(inner_point));
            inline_call(&mut ir, inner)
        };
        let outer = lambda(&mut ir, Vec::new(), Some(inner_call));
        let call = inline_call(&mut ir, outer);
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![call],
            value: None,
        });
        assert_eq!(
            spliced_inline_suspensions(&ir, body, &HashSet::default()),
            [inner_point]
        );
    }

    /// A call to a callable inline suspend function, spliced from its `$$forInline` copy.
    fn inline_suspend_call(ir: &mut IrFile, argument: ExprId, inline: InlineKind) -> ExprId {
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(krusty::ir::Callee::Static {
                owner: krusty::types::TypeName::from("lib/LibKt"),
                name: "get".to_string(),
                descriptor: "(Lkotlin/jvm/functions/Function0;)Ljava/lang/Object;".to_string(),
                inline,
            }),
            dispatch_receiver: None,
            args: vec![argument],
        });
        ir.suspend_calls.insert(call, Ty::String);
        publish_inline_parameter(ir, call);
        call
    }

    /// The lambda of a callable inline suspend call is placed by the method inliner, so its
    /// suspension is a point of this frame; the call itself is one of the frame's own.
    #[test]
    fn a_suspension_in_the_lambda_of_an_inline_suspend_call_is_placed() {
        let mut ir = IrFile::default();
        let point = suspension(&mut ir);
        let lam = lambda(&mut ir, Vec::new(), Some(point));
        let call = inline_suspend_call(&mut ir, lam, InlineKind::CanInline);
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![call],
            value: None,
        });
        let suspend_set = HashSet::default();
        assert_eq!(
            placed_lambda_suspensions(&ir, body, &suspend_set),
            Some(vec![point])
        );
        assert_eq!(frame_suspensions(&ir, body, &suspend_set), [call, point]);
    }

    /// A `noinline` literal is an ordinary function object: its suspension is its own `invoke`'s.
    #[test]
    fn a_suspension_in_a_noinline_lambda_of_an_inline_suspend_call_is_not_placed() {
        let mut ir = IrFile::default();
        let point = suspension(&mut ir);
        let lam = lambda(&mut ir, Vec::new(), Some(point));
        let call = inline_suspend_call(&mut ir, lam, InlineKind::CanInline);
        ir.call_inline_modifiers
            .insert(call, Box::new([InlineParameterModifier::Noinline]));
        assert_eq!(
            placed_lambda_suspensions(&ir, call, &HashSet::default()),
            Some(Vec::new())
        );
    }

    /// A literal of an inline call whose parameter facts are missing or misaligned is emitted as
    /// an ordinary function object, so nothing claims its `invoke`.
    #[test]
    fn a_literal_without_aligned_parameter_facts_keeps_its_invoke() {
        for facts in [None, Some((0, 1)), Some((1, 0))] {
            let mut ir = IrFile::default();
            let point = suspension(&mut ir);
            let lam = lambda(&mut ir, Vec::new(), Some(point));
            let call = inline_suspend_call(&mut ir, lam, InlineKind::CanInline);
            ir.call_inline_modifiers.remove(&call);
            ir.call_declared_params.remove(&call);
            if let Some((modifiers, declared)) = facts {
                ir.call_inline_modifiers
                    .insert(call, vec![InlineParameterModifier::None; modifiers].into());
                ir.call_declared_params
                    .insert(call, vec![Ty::fun(Vec::new(), Ty::String); declared].into());
            }
            let body = ir.add_expr(IrExpr::Block {
                stmts: vec![call],
                value: None,
            });
            let suspend_set = HashSet::default();
            assert_eq!(
                placed_lambda_suspensions(&ir, body, &suspend_set),
                Some(Vec::new()),
                "{facts:?}"
            );
            assert!(
                spliced_suspension_lambda_impls(&ir, body, &suspend_set).is_empty(),
                "{facts:?}"
            );
            assert_eq!(
                frame_suspensions(&ir, body, &suspend_set),
                [call],
                "{facts:?}"
            );
        }
    }

    /// A must-inline suspend callee splices its only body, not a `$$forInline` copy, and a reified
    /// one is specialized: neither places a suspending lambda for the transformer.
    #[test]
    fn a_suspension_in_the_lambda_of_another_inline_suspend_call_is_not_placed() {
        for reified in [false, true] {
            let mut ir = IrFile::default();
            let point = suspension(&mut ir);
            let lam = lambda(&mut ir, Vec::new(), Some(point));
            let inline = if reified {
                InlineKind::CanInline
            } else {
                InlineKind::MustInline
            };
            let call = inline_suspend_call(&mut ir, lam, inline);
            if reified {
                ir.reified_call_subst.insert(call, Vec::new());
            }
            assert_eq!(
                placed_lambda_suspensions(&ir, call, &HashSet::default()),
                None
            );
        }
    }

    #[test]
    fn nested_placed_inline_lambdas_place_their_suspensions() {
        let mut ir = IrFile::default();
        let inner_point = suspension(&mut ir);
        let inner = lambda(&mut ir, Vec::new(), Some(inner_point));
        let inner_call = inline_call(&mut ir, inner);
        let outer = lambda(&mut ir, Vec::new(), Some(inner_call));
        let call = inline_call(&mut ir, outer);
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![call],
            value: None,
        });
        assert_eq!(
            placed_lambda_suspensions(&ir, body, &HashSet::default()),
            Some(vec![inner_point])
        );
    }

    #[test]
    fn a_direct_return_from_a_spliced_body_crosses_no_finally() {
        let mut ir = IrFile::default();
        let value = ir.add_expr(IrExpr::UnitInstance);
        let returned = ir.add_expr(IrExpr::Return(Some(value)));
        let lam = lambda(&mut ir, Vec::new(), Some(returned));
        let body = inline_call(&mut ir, lam);
        assert!(!spliced_return_crosses_finally(&ir, body));
    }

    #[test]
    fn a_return_from_a_spliced_try_body_crosses_its_finally() {
        let mut ir = IrFile::default();
        let value = ir.add_expr(IrExpr::UnitInstance);
        let returned = ir.add_expr(IrExpr::Return(Some(value)));
        let finalizer = ir.add_expr(IrExpr::UnitInstance);
        let protected = ir.add_expr(IrExpr::Try {
            body: returned,
            catches: Vec::new(),
            finally: Some(finalizer),
            result: Ty::Unit,
        });
        let lam = lambda(&mut ir, Vec::new(), Some(protected));
        let body = inline_call(&mut ir, lam);
        assert!(spliced_return_crosses_finally(&ir, body));
    }
}
