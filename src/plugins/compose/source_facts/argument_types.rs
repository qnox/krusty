//! The expressions a composable call passes, in the order its [`ComposableCallSite`] tracks them,
//! and the stability each tells its callee, so a call's `$changed` bits can take an argument's
//! stability from the argument's own type.

use super::*;
use crate::ir::{IrBindingStability, IrTypeOp};

/// The expression behind each of `site`'s tracked arguments, or `None` for one the call omits: a
/// library receiver, the declared arguments, then a member's dispatch receiver.
pub(super) fn argument_expressions(ir: &IrFile, site: &ComposableCallSite) -> Vec<Option<ExprId>> {
    match &ir.exprs[site.call as usize] {
        IrExpr::MethodCall { receiver, args, .. } => args
            .iter()
            .copied()
            .chain(std::iter::once(Some(*receiver)))
            .collect(),
        IrExpr::Call {
            callee,
            args,
            dispatch_receiver,
            ..
        } => {
            let library = matches!(&**callee, Callee::External { .. });
            let omitted = omitted_parameters(callee);
            let mut supplied = supplied_arguments(callee, args);
            let mut tracked = Vec::new();
            if site.receiver && library {
                tracked.push(*dispatch_receiver);
            }
            let declared = args.len() + omitted.len();
            for parameter in 0..declared as u32 {
                tracked.push(if omitted.contains(&parameter) {
                    None
                } else {
                    supplied.next().map(|(_, argument)| argument)
                });
            }
            // A member's dispatch receiver is the last value the call tracks.
            if !(site.receiver && library) {
                tracked.extend(dispatch_receiver.map(Some));
            }
            tracked
        }
        _ => Vec::new(),
    }
}

/// What each argument of `site` tells its callee of its stability: the classes whose `$stable` the
/// call reads, or why the call cannot say yet.
pub(super) fn argument_stability(
    ir: &IrFile,
    runtime: &dyn PluginRuntime,
    site: &ComposableCallSite,
    caller: FunId,
) -> Result<Vec<Vec<TypeName>>, &'static str> {
    let none = vec![Vec::new(); site.arguments.len()];
    let (params, library) = match &ir.exprs[site.call as usize] {
        IrExpr::MethodCall { class, index, .. } => {
            let function = ir.classes[*class as usize].methods[*index as usize];
            (ir.functions[function as usize].params.clone(), false)
        }
        IrExpr::Call { callee, .. } => match &**callee {
            Callee::External { params, .. } => (params.to_vec(), true),
            Callee::Local { function, .. } => {
                (ir.functions[*function as usize].params.clone(), false)
            }
            _ => return Ok(none),
        },
        _ => return Ok(none),
    };
    // A library extension's receiver is its dispatch receiver, which the callee's parameters do
    // not include; its type is not known here, so only the caller's own parameter or a
    // constant says what it is.
    let receivers = usize::from(site.receiver && library);
    let (receiver, declared) = site.arguments.split_at(receivers);
    // A member's dispatch receiver follows the declared arguments, as its last tracked value.
    let (declared, dispatch) = declared.split_at(declared.len().min(params.len()));
    let expressions = argument_expressions(ir, site);
    // An argument the caller computes has the stability of its own type, which kotlinc reads from
    // the argument's `$stable` when only the running code decides it.
    let uncertain = |index: usize| -> Result<Vec<TypeName>, &'static str> {
        let ty = expressions
            .get(index)
            .copied()
            .flatten()
            .and_then(|argument| stability_type(ir, caller, argument))
            .ok_or("a call argument whose type's stability is decided when it runs")?;
        crate::plugins::compose::class_stability::parameter_stability_reads(ir, runtime, ty)
    };
    let known = |(index, argument): (usize, &ArgumentState)| match argument {
        ArgumentState::Static | ArgumentState::Omitted => Ok(Vec::new()),
        ArgumentState::Forwarded(parameter) => forwarded_stability(ir, runtime, caller, *parameter),
        ArgumentState::Uncertain => uncertain(index),
    };
    let declared_start = receivers;
    let declared = declared
        .iter()
        .zip(&params)
        .enumerate()
        .map(|(offset, (argument, &ty))| match argument {
            ArgumentState::Uncertain => {
                // The argument's own type may be narrower than the formal one, so only a formal
                // type whose stability is certain says what the argument's is.
                match crate::plugins::compose::class_stability::parameter_stability(
                    ir, runtime, ty,
                )? {
                    ParameterStability::Undecided => uncertain(declared_start + offset),
                    ParameterStability::Stable | ParameterStability::Unstable => Ok(Vec::new()),
                }
            }
            argument => known((declared_start + offset, argument)),
        });
    // Tracked order: library extension receiver, declared arguments, member dispatch receiver.
    let dispatch_start = receivers + declared.len();
    receiver
        .iter()
        .enumerate()
        .map(known)
        .chain(declared)
        .chain(
            dispatch
                .iter()
                .enumerate()
                .map(|(offset, argument)| known((dispatch_start + offset, argument))),
        )
        .collect()
}

/// The classes whose `$stable` a call reads for an argument that forwards `parameter` of `caller`:
/// the stability of what is passed is that of the caller's own parameter, which may be a subtype of
/// the callee's formal type.
fn forwarded_stability(
    ir: &IrFile,
    runtime: &dyn PluginRuntime,
    caller: FunId,
    parameter: u32,
) -> Result<Vec<TypeName>, &'static str> {
    let declared = &ir.functions[caller as usize];
    let ty = match declared.params.get(parameter as usize) {
        Some(&ty) => ty,
        // The value past the declared ones is a member's dispatch receiver.
        None => Ty::obj_name(
            declared
                .dispatch_receiver
                .expect("a tracked value past the parameters is the dispatch receiver"),
        ),
    };
    crate::plugins::compose::class_stability::parameter_stability_reads(ir, runtime, ty)
}

/// The type kotlinc's `stabilityOf` reads for `argument`: its own type, or for a read of an
/// immutable local its initializer's, however far that local is captured from. A `val` declared as
/// an interface and initialized with a class is as stable as the class.
fn stability_type(ir: &IrFile, caller: FunId, argument: ExprId) -> Option<Ty> {
    let mut function = caller;
    let mut value = argument;
    // Whether the read `value` is already known to read an immutable binding: a lambda's capture
    // of one was published stable where the lambda was lowered.
    let mut immutable = false;
    loop {
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = ir.exprs[value as usize]
        {
            value = arg;
        }
        let IrExpr::GetValue(index) = ir.exprs[value as usize] else {
            return ir.logical_type(value);
        };
        // Only a binding source wrote as immutable is as stable as its initializer.
        if !immutable && ir.binding_read_stability.get(&value) != Some(&IrBindingStability::Stable)
        {
            return ir.logical_type(value);
        }
        if let Some((owner, captures)) = lambda_owner(ir, function) {
            if let Some(&captured) = captures.get(index as usize) {
                function = owner;
                value = captured;
                immutable = true;
                continue;
            }
        }
        match super::call_values::local_initializer(ir, function, index) {
            Some(initializer) => {
                value = initializer;
                immutable = false;
            }
            None => return ir.logical_type(value),
        }
    }
}

/// The function whose body creates the lambda `implementation` is, and the values it captures.
fn lambda_owner(ir: &IrFile, implementation: FunId) -> Option<(FunId, &[ExprId])> {
    ir.functions
        .iter()
        .enumerate()
        .find_map(|(owner, function)| {
            let mut pending = function.body.into_iter().collect::<Vec<_>>();
            while let Some(expression) = pending.pop() {
                if let IrExpr::Lambda {
                    impl_fn, captures, ..
                } = &ir.exprs[expression as usize]
                {
                    if *impl_fn == implementation {
                        return Some((owner as FunId, captures.as_slice()));
                    }
                }
                // The lambda's inlined copy is not its owner's own body: a lambda met there
                // belongs to the lambda's implementation, scanned through its own function.
                let inlined = match &ir.exprs[expression as usize] {
                    IrExpr::Lambda { inline_body, .. } => *inline_body,
                    _ => None,
                };
                crate::ir::for_each_child(&ir.exprs, expression, &mut |child| {
                    if Some(child) != inlined {
                        pending.push(child);
                    }
                });
            }
            None
        })
}
