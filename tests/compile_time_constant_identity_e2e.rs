//! A `const val` beside an inline anonymous object whose supertype does not resolve is an invalid
//! program. Its diagnostics are compared with kotlinc 2.4.21, including position and order.

use super::common;

const SOURCE: &str = r#"const val EMPTY_CTOR_SIGNATURE: String = "()V"
private inline fun visit(element: PsiElement, crossinline onCall: (PsiMethodCallExpression) -> Unit) {
    element.accept(object : JavaRecursiveElementVisitor() {
        override fun visitMethodCallExpression(expression: PsiMethodCallExpression) { onCall(expression) }
    })
}
"#;

#[test]
fn an_unresolved_inline_object_supertype_reports_kotlinc_diagnostics() {
    assert_eq!(
        krusty::kotlin_version::environment_release(),
        krusty::kotlin_version::KotlinVersion::V2_4_21
    );
    let result =
        common::compiler_diagnostics(&[("ConstIdentity.kt", SOURCE)], &[common::stdlib_jar()]);
    let reference = common::rendered_error_blocks(&result.reference_stderr, true);
    assert_eq!(result.reference_code, 1, "{}", result.reference_stderr);
    assert_eq!(result.krusty_code, 1, "{}", result.krusty_stderr);
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        reference,
        "krusty:\n{}\n\nkotlinc:\n{}",
        result.krusty_stderr,
        result.reference_stderr
    );
    assert_eq!(
        reference,
        [
            "ConstIdentity.kt:2:35: unresolved reference 'PsiElement'.",
            "ConstIdentity.kt:2:68: unresolved reference 'PsiMethodCallExpression'.",
            "ConstIdentity.kt:3:13: unresolved reference 'accept'.",
            "ConstIdentity.kt:3:29: unresolved reference 'JavaRecursiveElementVisitor'.",
            "ConstIdentity.kt:4:60: unresolved reference 'PsiMethodCallExpression'.",
        ]
    );
}
