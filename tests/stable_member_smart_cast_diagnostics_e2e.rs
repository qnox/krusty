//! A condition narrows a later member property read in an inferred body only when kotlinc treats
//! the property as stable; every other property keeps the exact diagnostics against kotlinc.

use super::common;
use super::diagnostics_parity_support::complete_errors;

#[test]
fn unstable_member_reads_in_inferred_bodies_report_kotlincs_complete_diagnostics() {
    let cases = [
        "class C(var items: List<String>?) {\n    fun f() = items != null && items.size > 0\n}",
        "class C {\n    val items: List<String>? get() = null\n    fun f() = items != null && items.size > 0\n}",
        "class C {\n    val items: List<String>? by lazy { null }\n    fun f() = items != null && items.size > 0\n}",
        "open class C(open val items: List<String>?) {\n    fun f() = items != null && items.size > 0\n}",
        "class C(var items: List<String>?) {\n    fun f() = items?.isEmpty() == false && items.size > 0\n}",
        "class C(var items: List<String>?) {\n    fun f() = null != items && items.size > 0\n}",
        "class C(var items: List<String>?) {\n    fun f(): Boolean = items != null && items.isEmpty()\n}",
        "class C(var items: List<String>?) {\n    fun f() = items != null && items.isEmpty()\n}",
        // An unstable read keeps its declared type as a value: the inferred results stay nullable.
        "class C(var items: List<String>?) {\n    fun g() = if (items != null) items else emptyList()\n    fun h() = if (items is ArrayList<*>) items else null\n}\nfun t1(c: C): List<String> = c.g()\nfun t2(c: C): ArrayList<*>? = c.h()",
    ];
    let stdlib = common::stdlib_jar();
    for (index, source) in cases.iter().enumerate() {
        let file = format!("unstable_member_{index}.kt");
        let result = common::compiler_diagnostics(
            &[(file.as_str(), *source)],
            std::slice::from_ref(&stdlib),
        );
        assert_ne!(result.reference_code, 0, "reference accepted {source:?}");
        assert_ne!(result.krusty_code, 0, "krusty accepted {source:?}");
        let mut observed = complete_errors(&result.krusty_stderr, true);
        observed.extend(complete_errors(&result.krusty_stdout, false));
        let expected = complete_errors(&result.reference_stderr, true);
        assert!(
            !expected.is_empty(),
            "reference emitted no errors for {source:?}"
        );
        assert_eq!(
            observed, expected,
            "complete diagnostic mismatch for {source:?}"
        );
    }
}

#[test]
fn stable_member_narrowing_programs_return_ok() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/StableMemberSmartCastInferredBody.kt"),
        "stable_member_smart_cast_inferred_body",
    );
}
