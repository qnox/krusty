//! `null cannot be cast to non-null type …` keeps the parameter names a written function type
//! carries.
//!
//! PLATFORM-SPECIFIC: the message is kotlinc's JVM IR rendering of the cast target
//! (`IrType.render()`), which prints each parameter name as `@[ParameterName(name = "x")]` and an
//! extension function type as `@[ExtensionFunctionType]`; the shared box regression
//! `CastToNamedFunctionTypeMessage` pins the cast behavior every backend shares. The class bytes
//! are compared against kotlinc, which holds the exact text.
use super::common;

const SOURCE: &str = include_str!("box_regressions/CastToNamedFunctionTypeMessage.kt");

#[test]
fn named_function_type_cast_targets_render_their_parameter_names_like_kotlinc() {
    for class in ["CastToNamedFunctionTypeMessageKt", "Holder"] {
        common::byte_diff_against_kotlinc_cp(
            "CastToNamedFunctionTypeMessage",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
