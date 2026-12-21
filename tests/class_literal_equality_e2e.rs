//! kotlinc's `Equals` intrinsic compares two class literals (`a::class == b::class`,
//! `x::class == String::class`) by their `java.lang.Class` tokens with `if_acmpeq`/`if_acmpne`
//! instead of wrapping both into `KClass` and calling `Intrinsics.areEqual`. A primitive operand
//! loads its wrapper class there. A bound primitive expression is evaluated for its effects, then
//! discarded before loading its static class. A bound literal is typed `KClass<out T>`, which an
//! inferred return type's signature shows.
use super::common;

const SOURCE: &str = include_str!("box_regressions/classLiteralEqualityRuns.kt");

#[test]
fn class_literal_equality_is_byte_identical_to_kotlinc() {
    // One compilation per checked class: the recorded reference keeps the classes it was asked for.
    for (name, class) in [
        ("ClassLiteralEqualityMember", "store/Pair"),
        ("ClassLiteralEquality", "store/ClassLiteralEqualityKt"),
    ] {
        common::byte_diff_against_kotlinc_cp(
            name,
            &common::portable_sources::program_file(SOURCE, "Lib.kt"),
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}

#[test]
fn aliases_compare_the_resolved_classifier_identity() {
    const LEFT: &str = "package left\nclass Token\n";
    const RIGHT: &str = "package right\nclass Token\n";
    const ALIASES: &str = "package identity\n\
        import left.Token as LeftToken\n\
        import right.Token as RightToken\n\
        typealias AliasToken = left.Token\n\
        fun box(): String = if (AliasToken::class == LeftToken::class &&\n\
        \x20   LeftToken::class != RightToken::class) \"OK\" else \"FAIL\"\n";
    common::expect_box_ok_files_with_stdlib(
        &[
            ("Left.kt", LEFT),
            ("Right.kt", RIGHT),
            ("Aliases.kt", ALIASES),
        ],
        "ClassLiteralEqualityResolvedIdentity",
    );
}
