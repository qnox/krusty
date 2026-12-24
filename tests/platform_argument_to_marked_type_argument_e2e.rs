//! A value passed to a parameter declared as the receiver's class type parameter is not checked
//! when the receiver's type argument was inferred from a Java result enhanced to not-null: the
//! expected type carries `EnhancedNullability`, which accepts `null` (kotlinc writes no
//! `checkNotNullExpressionValue` for `every { request.remoteAddress } returns createUnresolved()`).

use super::common;

const PROGRAM: &str = include_str!("box_regressions/PlatformArgumentToMarkedTypeArgument.kt");

#[test]
fn a_platform_argument_for_a_marked_type_argument_is_unchecked() {
    let (kotlin, java) = krusty::conformance::split_files(PROGRAM).expect("box file splits");
    let java = java
        .iter()
        .map(|(name, source)| (name.clone(), source.clone()))
        .collect::<Vec<_>>();
    let (classes, _) = common::javac_compile(&java, &[]).expect("javac compiles the Java sources");
    let [(stem, source)] = kotlin.as_slice() else {
        panic!("one Kotlin file")
    };
    common::assert_class_code_matches_kotlinc_jdk_cp(stem, source, "StubsKt", &[classes]);
}
