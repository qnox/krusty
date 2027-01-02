//! The values a composable call's arguments read, and kotlinc's `argumentMetaOf` verdict on each:
//! a function's parameters, or the captures of a lambda, classified against the caller's frame.
use crate::ir::{ExprId, FunId, IrExpr, IrFile, IrTypeOp};

use super::static_values::StaticValues;
use super::ArgumentState;

/// The values a body's composable calls read: a function's parameters, or a lambda's captures.
#[derive(Clone, Copy)]
pub(super) enum CallValues<'a> {
    /// A function with this many value parameters.
    Parameters(u32),
    /// A member function whose tracked values are this many: its parameters, then its dispatch
    /// receiver, which is the first value of its frame.
    Member(u32),
    /// A lambda's captures, each flagged when it captures a local variable, not a parameter, and
    /// the number of values it is itself called with, which follow them.
    Captures(&'a [CaptureKind], u32),
}

/// What a lambda's capture is to the arguments that read it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CaptureKind {
    /// A parameter of the function that writes the lambda, which the callee compares itself.
    Parameter,
    /// A local whose declaration's state a lambda's body cannot see.
    Opaque,
    /// A local `val` initialized with a constant.
    Static,
}

impl CallValues<'_> {
    fn count(self) -> u32 {
        match self {
            CallValues::Parameters(count) | CallValues::Member(count) => count,
            CallValues::Captures(locals, parameters) => locals.len() as u32 + parameters,
        }
    }

    /// The ordinal of the parameter value `index` is, whose state the body's `$dirty` bits hold: a
    /// function's parameter, or a value its lambda is called with, which follows the captures.
    fn tracked(self, index: u32) -> Option<u32> {
        match self {
            CallValues::Parameters(count) => (index < count).then_some(index),
            CallValues::Member(count) => match index {
                0 => count.checked_sub(1),
                _ => (index < count).then(|| index - 1),
            },
            CallValues::Captures(locals, parameters) => {
                let captures = locals.len() as u32;
                (captures..captures + parameters)
                    .contains(&index)
                    .then(|| index - captures)
            }
        }
    }

    /// Whether `expression` reads a captured local, whose static-ness kotlinc takes from the
    /// local's declaration (a `val` with a static initializer is static).
    pub(super) fn reads_captured_local(self, ir: &IrFile, expression: ExprId) -> bool {
        let CallValues::Captures(locals, _) = self else {
            return false;
        };
        let mut pending = vec![expression];
        while let Some(expression) = pending.pop() {
            if let IrExpr::GetValue(index) = ir.exprs[expression as usize] {
                if locals.get(index as usize) == Some(&CaptureKind::Opaque) {
                    return true;
                }
            }
            crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        }
        false
    }
}

/// How the local `index` of a function is declared: the initializer of each declaration, and
/// whether anything assigns it again.
struct LocalDeclarations {
    initializers: Vec<Option<ExprId>>,
    reassigned: bool,
}

fn local_declarations(ir: &IrFile, function: FunId, index: u32) -> LocalDeclarations {
    let mut declarations = LocalDeclarations {
        initializers: Vec::new(),
        reassigned: false,
    };
    let mut pending = ir.functions[function as usize]
        .body
        .into_iter()
        .collect::<Vec<_>>();
    while let Some(expression) = pending.pop() {
        match ir.exprs[expression as usize] {
            IrExpr::Variable {
                index: declared,
                init,
                ..
            } if declared == index => declarations.initializers.push(init),
            IrExpr::SetValue { var, .. } if var == index => declarations.reassigned = true,
            _ => {}
        }
        // A lambda's inlined copy is the lambda's own frame, whose locals number from its own
        // parameters: a declaration there is not one of `function`'s.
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
    declarations
}

/// What the value that the lambda captures by reading `capture` is: a parameter of `caller`, or a
/// local declared once, which kotlinc takes as static when its initializer is.
pub(super) fn capture_kind(
    values: &StaticValues<'_>,
    caller: FunId,
    capture: ExprId,
    index: u32,
) -> CaptureKind {
    let ir = values.ir;
    let function = &ir.functions[caller as usize];
    let frame = function.params.len() + usize::from(function.dispatch_receiver.is_some());
    if (index as usize) < frame {
        return CaptureKind::Parameter;
    }
    if values.is_static(caller, capture) {
        return CaptureKind::Static;
    }
    match local_initializer(ir, caller, index) {
        Some(initializer) if reads_any_parameter(ir, initializer, frame as u32) => {
            CaptureKind::Parameter
        }
        _ => CaptureKind::Opaque,
    }
}

/// The initializer of the local `index` of `function` when it is declared once.
pub(super) fn local_initializer(ir: &IrFile, function: FunId, index: u32) -> Option<ExprId> {
    match local_declarations(ir, function, index)
        .initializers
        .as_slice()
    {
        [Some(initializer)] => Some(*initializer),
        _ => None,
    }
}

/// Whether any expression under `expression` reads one of the first `parameters` values.
fn reads_any_parameter(ir: &IrFile, expression: ExprId, parameters: u32) -> bool {
    let mut pending = vec![expression];
    while let Some(expression) = pending.pop() {
        if matches!(ir.exprs[expression as usize], IrExpr::GetValue(index) if index < parameters) {
            return true;
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    false
}

/// kotlinc's `argumentMetaOf` for an argument of a call in a function with `parameters` value
/// parameters, or `None` when its answer depends on more than krusty classifies yet.
pub(super) fn argument_state(
    ir: &IrFile,
    argument: ExprId,
    values: CallValues<'_>,
) -> Option<ArgumentState> {
    if is_static_under(ir, argument, values) {
        return Some(ArgumentState::Static);
    }
    // An implicit coercion changes the value's static type, not whether it is static.
    let mut argument = argument;
    while let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        ..
    } = ir.exprs[argument as usize]
    {
        argument = arg;
    }
    match ir.exprs[argument as usize] {
        // The array a call packs its trailing arguments into is a new value every time.
        IrExpr::Vararg { .. } => Some(ArgumentState::Uncertain),
        IrExpr::GetValue(index) if index < values.count() => Some(
            values
                .tracked(index)
                .map_or(ArgumentState::Uncertain, ArgumentState::Forwarded),
        ),
        _ => Some(ArgumentState::Uncertain),
    }
}

fn is_static_under(ir: &IrFile, expression: ExprId, values: CallValues<'_>) -> bool {
    let mut expression = expression;
    while let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        ..
    } = ir.exprs[expression as usize]
    {
        expression = arg;
    }
    match &ir.exprs[expression as usize] {
        _ if is_static_value(ir, expression) => true,
        // A captured value is not a parameter: its callee compares it itself.
        IrExpr::GetValue(index) => matches!(
            values,
            CallValues::Captures(kinds, _)
                if kinds.get(*index as usize) == Some(&CaptureKind::Static)
        ),
        IrExpr::StringConcat(parts, ..) => {
            parts.iter().all(|&part| is_static_under(ir, part, values))
        }
        _ => false,
    }
}

/// kotlinc's `isStatic` for a value that is not an operation: a constant, or an object, which is
/// one value for the whole run and which no recomposition changes.
pub(super) fn is_static_value(ir: &IrFile, expression: ExprId) -> bool {
    matches!(
        ir.exprs[expression as usize],
        IrExpr::Const(_) | IrExpr::SingletonValue { .. }
    )
}

/// Whether `expression` is an operation over a value parameter. `isStatic` asks every operand of
/// a call, an operator or a conversion to be static, and a parameter never is, so such an
/// expression is never static whatever the operation.
pub(super) fn reads_parameter(ir: &IrFile, expression: ExprId, parameters: u32) -> bool {
    match &ir.exprs[expression as usize] {
        IrExpr::GetValue(index) => *index < parameters,
        IrExpr::Call { .. }
        | IrExpr::MethodCall { .. }
        | IrExpr::PropertyRead { .. }
        | IrExpr::Checked(..)
        | IrExpr::PrimitiveBinOp { .. }
        | IrExpr::PrimitiveNeg { .. }
        | IrExpr::Equality { .. }
        | IrExpr::StringConcat(..)
        | IrExpr::TypeOp { .. } => {
            let mut reads = false;
            crate::ir::for_each_child(&ir.exprs, expression, &mut |child| {
                reads |= reads_parameter(ir, child, parameters);
            });
            reads
        }
        _ => false,
    }
}
