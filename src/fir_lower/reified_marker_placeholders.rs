//! The code a plugin planned for a call of an inline dependency function replaces the marker calls
//! the function's library body makes.
//!
//! A target that expands a dependency's inline function from KLIB IR lowers its body once as a
//! template, where a call of a function the plugin defines as a marker stands as a placeholder over
//! the library's own expansion of that call. The call that expands the template knows what the
//! plugin planned per reified type argument, as the bytecode inliner does for the stubs of a
//! compiled body: the placeholder for a planned argument takes that code, and a placeholder the
//! plugin planned nothing for keeps the library's expansion when the plugin specializes what is
//! left.

use crate::ir::{ExprId, IrExpr, IrFile};

/// Replace the marker placeholders `expansion` holds with the operands its call's markers plan.
/// `expansion` is a call that expanded a dependency's template; any other call keeps its markers
/// for the backend that inlines a compiled body.
pub(super) fn replace(ir: &mut IrFile, expansion: ExprId) {
    if !ir.external_inline_expansions.contains(&expansion) {
        return;
    }
    let Some(markers) = ir.reified_plugin_markers.remove(&expansion) else {
        return;
    };
    let mut placeholders = Vec::new();
    let mut pending = vec![expansion];
    let mut seen = crate::fx_hash::HashSet::default();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::PluginPlaceholder { kind, types, .. } = ir.expr(expression) {
            let planned = markers.iter().find(|marker| {
                marker.stubs.iter().any(|stub| stub.marker == *kind)
                    && types.first() == Some(&marker.argument)
            });
            if let Some(planned) = planned {
                placeholders.push((expression, planned.operand));
            }
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    for (placeholder, operand) in placeholders {
        let IrExpr::PluginPlaceholder { exprs, .. } = ir.expr(placeholder).clone() else {
            continue;
        };
        let (planned, _) = crate::ir::clone::clone_expression_dag(ir, operand);
        ir.exprs[placeholder as usize] = IrExpr::Block {
            stmts: exprs[1..].to_vec(),
            value: Some(planned),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::IrReifiedPluginMarker;
    use crate::plugins::PluginMarkerStub;
    use crate::types::Ty;

    static STUBS: &[PluginMarkerStub] = &[PluginMarkerStub {
        marker: "demo.marker",
        consumed: 1,
        reads_loaded_operand: false,
    }];

    /// An expansion block holding one marker placeholder for `argument` over a library expansion
    /// that reads local 1, after a statement that reads local 0; the call plans local 2 for
    /// `planned`.
    fn expansion(argument: Ty, planned: Ty) -> (IrFile, ExprId, ExprId) {
        let mut ir = IrFile::default();
        let evaluated = ir.add_expr(IrExpr::GetValue(0));
        let library = ir.add_expr(IrExpr::GetValue(1));
        let placeholder = ir.add_expr(IrExpr::PluginPlaceholder {
            plugin: "demo",
            kind: "demo.marker",
            exprs: vec![library, evaluated],
            data: Vec::new(),
            types: vec![argument],
        });
        let call = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(placeholder),
        });
        let operand = ir.add_expr(IrExpr::GetValue(2));
        ir.external_inline_expansions.insert(call);
        ir.reified_plugin_markers.insert(
            call,
            vec![IrReifiedPluginMarker {
                type_parameter: 0,
                argument: planned,
                parameter: "T".to_owned(),
                stubs: STUBS,
                operand,
            }],
        );
        (ir, call, placeholder)
    }

    #[test]
    fn the_marker_placeholder_of_a_planned_argument_takes_the_planned_code_after_its_statements() {
        let (mut ir, call, placeholder) = expansion(Ty::obj("demo/Foo"), Ty::obj("demo/Foo"));
        replace(&mut ir, call);
        let IrExpr::Block { stmts, value } = ir.expr(placeholder).clone() else {
            panic!("the placeholder is replaced: {:?}", ir.expr(placeholder));
        };
        assert_eq!(stmts.len(), 1);
        assert!(matches!(ir.expr(stmts[0]), IrExpr::GetValue(0)));
        assert!(matches!(
            ir.expr(value.expect("value")),
            IrExpr::GetValue(2)
        ));
        assert!(
            !ir.reified_plugin_markers.contains_key(&call),
            "the markers are consumed with the expansion"
        );
    }

    #[test]
    fn a_marker_placeholder_of_an_unplanned_argument_is_left_for_the_plugin() {
        let (mut ir, call, placeholder) = expansion(Ty::obj("demo/Foo"), Ty::obj("demo/Bar"));
        replace(&mut ir, call);
        assert!(matches!(
            ir.expr(placeholder),
            IrExpr::PluginPlaceholder { .. }
        ));
    }

    #[test]
    fn a_call_that_expanded_no_template_keeps_its_markers_for_the_backend() {
        let (mut ir, call, placeholder) = expansion(Ty::obj("demo/Foo"), Ty::obj("demo/Foo"));
        ir.external_inline_expansions.remove(&call);
        replace(&mut ir, call);
        assert!(ir.reified_plugin_markers.contains_key(&call));
        assert!(matches!(
            ir.expr(placeholder),
            IrExpr::PluginPlaceholder { .. }
        ));
    }
}
