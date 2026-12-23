//! An inline `==` keeps the equality mode the checker selected from the static operand types.
//!
//! `T : Comparable<Double>` is structural, so substituting `Double` must not turn it into IEEE
//! (`-0.0 == 0.0` stays false). A static `Double` parameter stays IEEE (`-0.0 == 0.0` is true).
//! Ordering on `Comparable` stays the total order (`-0.0 < 0.0` is true).
use super::common;

const LIB: &str =
    include_str!("box_regressions/inlineComparableEqualityStaysStructuralAtRuntime.kt");

/// The mode on the checked equality is still the one in the expanded call, after `T` is `Double`.
#[test]
fn inlined_equality_keeps_the_checked_mode() {
    let source = format!(
        "{LIB}\n\
         fun structuralUse(a: Double): Boolean = equalsGeneric(a, 0.0)\n\
         fun ieeeUse(a: Double): Boolean = equals754(a, 0.0)\n\
         fun whenStructuralUse(a: Double): Boolean = whenGeneric(a, 0.0)\n\
         fun whenIeeeUse(a: Double): Boolean = when754(a, 0.0)\n"
    );
    let classpath = std::sync::Arc::new(krusty::jvm::classpath::Classpath::new(vec![
        common::stdlib_jar(),
        common::jdk_modules(),
    ]));
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(classpath)
            .expect("JVM provider initialization"),
    );
    let (files, diagnostics) = common::capture_common_ir(&source, "InlineEqualityMode", platform);
    assert!(diagnostics.is_empty(), "frontend rejected: {diagnostics:?}");
    let file = files.into_iter().next().expect("one lowered file");
    let equality_mode = |function_name: &str| {
        let body = file
            .functions
            .iter()
            .find(|function| function.name == function_name)
            .and_then(|function| function.body)
            .unwrap_or_else(|| panic!("{function_name} has a body"));
        let mut equalities = Vec::new();
        let mut stack = vec![body];
        while let Some(expression) = stack.pop() {
            if let krusty::ir::IrExpr::Equality { mode, op, .. } = file.expr(expression) {
                equalities.push((*op, *mode));
            }
            krusty::ir::for_each_child(&file.exprs, expression, &mut |child| stack.push(child));
        }
        let [(op, mode)] = equalities.as_slice() else {
            panic!("expected exactly one equality in {function_name}, found {equalities:?}")
        };
        assert_eq!(*op, krusty::ir::IrBinOp::Eq);
        *mode
    };
    assert_eq!(
        [
            ("structuralUse", equality_mode("structuralUse")),
            ("ieeeUse", equality_mode("ieeeUse")),
            ("whenStructuralUse", equality_mode("whenStructuralUse")),
            ("whenIeeeUse", equality_mode("whenIeeeUse")),
        ],
        [
            ("structuralUse", krusty::ir::EqualityMode::Structural),
            ("ieeeUse", krusty::ir::EqualityMode::Ieee754),
            ("whenStructuralUse", krusty::ir::EqualityMode::Structural),
            ("whenIeeeUse", krusty::ir::EqualityMode::Ieee754),
        ],
        "each inline call must keep its own checked equality mode"
    );
}
