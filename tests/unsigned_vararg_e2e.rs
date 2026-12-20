//! Unsigned varargs on the JVM.
//!
//! `vararg us: UInt` is the carrier `int[]`. A sole spread of `UIntArray` is `Arrays.copyOf` of
//! that carrier. A spread mixed with other elements goes to `IntSpreadBuilder.addSpread`. Boxing
//! the array first makes `addSpread` cast a `kotlin.UIntArray` to `int[]`.
//! `vararg us: UInt?` is `kotlin.UInt[]`: each non-null element is boxed once, and `null` is stored
//! as `null`. A second `box-impl` rejects the reference the first one produced.

use super::common;

const SRC: &str = include_str!("box_regressions/unsignedVarargsMatchKotlincAtRuntime.kt");

#[test]
fn nullable_unsigned_vararg_boxes_each_present_element_once() {
    let pair = common::ModuleClassPair::compile_with_classpath(
        &[("Main.kt", SRC)],
        &[common::stdlib_jar()],
        "MainKt",
    );
    let (reference, krusty) = pair.method_code("MainKt", "callNullable");
    assert_eq!(
        krusty, reference,
        "nullable UInt vararg must box 1u and 2u once and store null directly"
    );
}

#[test]
fn an_unsigned_array_spread_keeps_the_carrier() {
    let pair = common::ModuleClassPair::compile_with_classpath(
        &[("Main.kt", SRC)],
        &[common::stdlib_jar()],
        "MainKt",
    );
    for method in ["callSpread--ajY-9A", "callMixed--ajY-9A"] {
        let (reference, krusty) = pair.method_code("MainKt", method);
        assert_eq!(
            krusty, reference,
            "{method} instructions differ\n--- kotlinc ---\n{reference}--- krusty ---\n{krusty}"
        );
    }
}
