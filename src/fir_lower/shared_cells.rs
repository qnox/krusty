//! Shared mutable-cell planning for checked-FIR body lowering.
//!
//! `kotlinc`'s `DirectInvokeLowering` and `ArrayConstructorLowering` inline `{ ... }()` and
//! `Array(n) { ... }` lambdas before `SharedVariablesLowering` runs, so locals captured only by
//! directly-inlined lambdas stay ordinary stack variables rather than `kotlin.jvm.internal.Ref`
//! cells. We identify those lambdas up front so `BodyLowering` only boxes locals captured by a
//! surviving closure, a `LocalFunction`, or a local/anonymous classifier — recursing through
//! directly-inlined lambdas so nested surviving declarations still share cells with the declaring
//! body.

use crate::fx_hash::{HashMap, HashSet};

use crate::fir::{
    FirBody, FirCallArgument, FirCallTarget, FirClassifierCallable, FirExprId, FirExprKind,
    FirLocalClassCapture, FirLocalClassCaptureSource, FirStatementId, FirStatementKind,
    LocalValueId, ResolvedTy,
};

/// The single lambda expression directly spliced by `site`, if any:
/// - `{ ... }()` or `receiver.(...)()` (`FirExprKind::FunctionInvoke`),
/// - `Array(size) { ... }` (`FirExprKind::ArrayConstruction` or `ArrayConstructor` call).
pub(super) fn direct_inlined_lambda_of(body: &FirBody, site: FirExprId) -> Option<FirExprId> {
    let is_lambda = |expression: FirExprId| {
        matches!(
            body.expr(expression).map(|expr| &expr.kind),
            Some(FirExprKind::Lambda { .. })
        )
    };
    let expr = body.expr(site)?;
    match &expr.kind {
        FirExprKind::FunctionInvoke { callee, .. } => {
            let target = match body.expr(*callee).map(|callee| &callee.kind) {
                Some(FirExprKind::ExtensionFunctionBinding { callable, .. }) => *callable,
                _ => *callee,
            };
            is_lambda(target).then_some(target)
        }
        FirExprKind::ArrayConstruction {
            initializer: Some(initializer),
            ..
        } if is_lambda(*initializer) => Some(*initializer),
        FirExprKind::Call(call) => array_constructor_direct_lambda(body, call),
        _ => None,
    }
}

/// The direct initializer lambda of a checked `Array(size, init)` classifier call with no
/// outer receiver and no conversion on the initializer operand, if any.
pub(super) fn array_constructor_direct_lambda(
    body: &FirBody,
    call: &crate::fir::FirCall,
) -> Option<FirExprId> {
    if !matches!(
        call.target,
        FirCallTarget::Classifier {
            operation: FirClassifierCallable::ArrayConstructor { .. },
            ..
        }
    ) || call.dispatch_receiver.is_some()
        || call.extension_receiver.is_some()
    {
        return None;
    }
    let [FirCallArgument::Expression { parameter: 0, .. }, FirCallArgument::Expression {
        parameter: 1,
        value,
        conversion: None,
    }] = &*call.arguments
    else {
        return None;
    };
    matches!(
        body.expr(*value).map(|expr| &expr.kind),
        Some(FirExprKind::Lambda { .. })
    )
    .then_some(*value)
}

/// Lambdas in `body` that `BodyLowering` unconditionally splices in place (`{ ... }()`,
/// `receiver.(...)()`, and `Array(size) { ... }` constructors).
pub(super) fn direct_inlined_lambdas(body: &FirBody) -> HashSet<FirExprId> {
    (0..body.expression_count())
        .filter_map(|raw| {
            let expression =
                FirExprId::from_raw(u32::try_from(raw).expect("too many FIR expressions"));
            direct_inlined_lambda_of(body, expression)
        })
        .collect()
}

/// Locals declared directly in `body` that must live in `IrExpr::RefNew` shared cells.
pub(super) fn shared_locals_for_body(
    body: &FirBody,
    direct_lambdas: &HashSet<FirExprId>,
) -> HashMap<LocalValueId, ResolvedTy> {
    let mut shared = HashMap::default();
    collect_shared_locals(body, direct_lambdas, 0, &mut shared);
    shared
}

fn collect_shared_locals(
    body: &FirBody,
    direct_lambdas: &HashSet<FirExprId>,
    depth: u32,
    shared: &mut HashMap<LocalValueId, ResolvedTy>,
) {
    let add_body_captures = |shared: &mut HashMap<LocalValueId, ResolvedTy>, nested: &FirBody| {
        for capture in nested
            .captures()
            .iter()
            .filter(|capture| capture.enclosing_depth == depth && capture.shared_cell)
        {
            if let Some(source) = capture.source.value() {
                shared.insert(source, capture.ty);
            }
        }
    };

    let add_class_captures = |shared: &mut HashMap<LocalValueId, ResolvedTy>,
                              captures: &[FirLocalClassCapture]| {
        for capture in captures.iter().filter(|capture| capture.shared_cell) {
            match (&capture.source, depth.checked_sub(1)) {
                (FirLocalClassCaptureSource::Value(source), None) => {
                    shared.insert(*source, capture.ty);
                }
                (
                    FirLocalClassCaptureSource::Captured {
                        enclosing_depth,
                        source,
                    },
                    Some(expected),
                ) if *enclosing_depth == expected => {
                    shared.insert(*source, capture.ty);
                }
                _ => {}
            }
        }
    };

    let add_external_capture_args =
        |shared: &mut HashMap<LocalValueId, ResolvedTy>,
         arguments: Option<&[crate::fir::FirConstructorCaptureArgument]>| {
            let Some(arguments) = arguments else {
                return;
            };
            for argument in arguments.iter().filter(|arg| arg.shared_cell_holder) {
                let Some(expr) = body.expr(argument.value) else {
                    continue;
                };
                match (&expr.kind, depth.checked_sub(1)) {
                    (FirExprKind::ValueRead(source), None) => {
                        shared.insert(*source, expr.ty);
                    }
                    (
                        FirExprKind::CapturedValueRead {
                            enclosing_depth,
                            source,
                        },
                        Some(expected),
                    ) if *enclosing_depth == expected => {
                        shared.insert(*source, expr.ty);
                    }
                    _ => {}
                }
            }
        };

    for raw in 0..body.statement_count() {
        let statement =
            FirStatementId::from_raw(u32::try_from(raw).expect("too many FIR statements"));
        let Some(statement) = body.statement(statement) else {
            continue;
        };
        match &statement.kind {
            FirStatementKind::LocalFunction { body: nested, .. } => {
                add_body_captures(shared, nested);
            }
            FirStatementKind::LocalDeclaration { captures, .. } => {
                add_class_captures(shared, captures);
            }
            FirStatementKind::ConstructorDelegation(call) => {
                add_external_capture_args(shared, call.external_capture_arguments.as_deref());
            }
            _ => {}
        }
    }

    for raw in 0..body.expression_count() {
        let expression = FirExprId::from_raw(u32::try_from(raw).expect("too many FIR expressions"));
        let Some(expr) = body.expr(expression) else {
            continue;
        };
        match &expr.kind {
            FirExprKind::Lambda { body: nested, .. } => {
                if direct_lambdas.contains(&expression) {
                    let nested_direct = direct_inlined_lambdas(nested);
                    collect_shared_locals(
                        nested,
                        &nested_direct,
                        depth.checked_add(1).expect("capture depth overflow"),
                        shared,
                    );
                } else {
                    add_body_captures(shared, nested);
                }
            }
            FirExprKind::AnonymousObject(object) => {
                add_class_captures(shared, &object.captures);
            }
            FirExprKind::ConstructorCall(call) => {
                add_external_capture_args(shared, call.external_capture_arguments.as_deref());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::lower_single_source;
    use crate::ir::IrExpr;

    fn has_shared_cell_ops(source: &str, name: &str) -> (bool, bool, bool, usize) {
        let ir = lower_single_source(source, name);
        let ref_new = ir
            .exprs
            .iter()
            .any(|expr| matches!(expr, IrExpr::RefNew { .. }));
        let ref_get = ir
            .exprs
            .iter()
            .any(|expr| matches!(expr, IrExpr::RefGet { .. }));
        let ref_set = ir
            .exprs
            .iter()
            .any(|expr| matches!(expr, IrExpr::RefSet { .. }));
        (
            ref_new,
            ref_get,
            ref_set,
            ir.shared_capture_parameters.len(),
        )
    }

    #[test]
    fn directly_invoked_lambda_captures_stay_plain_locals() {
        let source = r#"
            fun directInvoke(): String {
                var s = "c"
                var n = 1L
                {
                    s = "a"
                    n = n + 2L
                }()
                return s + n
            }
        "#;
        assert_eq!(
            has_shared_cell_ops(source, "DirectInvokePlainLocals"),
            (false, false, false, 0)
        );
    }

    #[test]
    fn array_constructor_lambdas_keep_captures_out_of_shared_cells() {
        let source = r#"
            fun fill(): Array<String> {
                var s = "c"
                var n = 0
                val ints = IntArray(2) { i -> n += i; n }
                return Array(ints.size) { i -> s = "$i"; s }
            }
        "#;
        assert_eq!(
            has_shared_cell_ops(source, "ArrayCtorPlainLocals"),
            (false, false, false, 0)
        );
    }

    #[test]
    fn nested_directly_invoked_lambdas_keep_captures_out_of_shared_cells() {
        let source = r#"
            fun nestedDirect(): String {
                var x = "c"
                { { x = "a" }() }()
                return x
            }
        "#;
        assert_eq!(
            has_shared_cell_ops(source, "NestedDirectPlainLocals"),
            (false, false, false, 0)
        );
    }

    #[test]
    fn surviving_declarations_inside_directly_invoked_lambda_keep_shared_cells() {
        let escaping_lambda = r#"
            fun test(): String {
                var x = "c"
                val g = { { x = "a" } }()
                return g() + x
            }
        "#;
        assert!(has_shared_cell_ops(escaping_lambda, "EscapingInsideDirect").0);

        let local_class = r#"
            fun test(): String {
                var x = "c"
                {
                    class L { fun set() { x = "a" } }
                    L().set()
                }()
                return x
            }
        "#;
        assert!(has_shared_cell_ops(local_class, "LocalClassInsideDirect").0);

        let anon_object = r#"
            fun test(): String {
                var x = "c"
                {
                    object { fun set() { x = "a" } }.set()
                }()
                return x
            }
        "#;
        assert!(has_shared_cell_ops(anon_object, "AnonObjInsideDirect").0);

        let local_function = r#"
            fun test(): String {
                var x = "c"
                {
                    fun set() { x = "a" }
                    set()
                }()
                return x
            }
        "#;
        assert!(has_shared_cell_ops(local_function, "LocalFunInsideDirect").0);
    }

    #[test]
    fn sibling_escaping_lambda_only_boxes_its_own_captured_var() {
        let source = r#"
            fun test(): String {
                var x = "x"
                var y = "y"
                val escaping = { x = "X" }
                {
                    x = "1"
                    y = "Y"
                }()
                escaping()
                return x + y
            }
        "#;
        let ir = lower_single_source(source, "SiblingEscapingOnlyBoxesX");
        let ref_news: Vec<_> = ir
            .exprs
            .iter()
            .filter(|expr| matches!(expr, IrExpr::RefNew { .. }))
            .collect();
        assert_eq!(ref_news.len(), 1);
    }

    #[test]
    fn same_file_inline_function_lambda_still_boxes_captured_var() {
        let source = r#"
            inline fun runInline(f: () -> Unit) = f()
            fun test(): String {
                var x = "c"
                runInline { x = "a" }
                return x
            }
        "#;
        assert!(has_shared_cell_ops(source, "InlineFunBoxes").0);
    }

    #[test]
    fn receiver_bound_and_suspend_direct_invokes_keep_captures_out_of_shared_cells() {
        let receiver_source = r#"
            fun test(s: String): Int {
                var count = 0
                s.(fun String.(delta: Int) { count += length + delta })(3)
                return count
            }
        "#;
        assert_eq!(
            has_shared_cell_ops(receiver_source, "ReceiverBoundDirectPlainLocals"),
            (false, false, false, 0)
        );

        let suspend_source = r#"
            suspend fun test(): Int {
                var count = 0
                (suspend { count += 4 })()
                return count
            }
        "#;
        assert_eq!(
            has_shared_cell_ops(suspend_source, "SuspendDirectPlainLocals"),
            (false, false, false, 0)
        );
    }
}
