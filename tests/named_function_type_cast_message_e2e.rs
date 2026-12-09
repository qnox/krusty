//! `null cannot be cast to non-null type …` keeps the parameter names a written function type
//! carries.
//!
//! PLATFORM-SPECIFIC: the message is kotlinc's JVM IR rendering of the cast target
//! (`IrType.render()`), which prints each parameter name as `@[ParameterName(name = "x")]` and an
//! extension function type as `@[ExtensionFunctionType]`; the shared box regression
//! `CastToNamedFunctionTypeMessage` pins the cast behavior every backend shares. The class bytes
//! are compared against kotlinc, which holds the exact text.
use super::common;

const SOURCE: &str = "typealias Handler = (code: Int, text: String) -> Unit\n\
                      typealias Mapper<T> = (item: T) -> List<T>\n\
                      typealias Boxed<T> = List<Mapper<T>>\n\
                      \n\
                      class Holder(val a: Any?) {\n\
                          fun direct(): Any = a as (id: Int, name: String) -> Unit\n\
                          fun viaAlias(): Any = a as Handler\n\
                          fun nested(): Any = a as List<(x: Int) -> Unit>\n\
                          fun chained(): Any = a as (value: Int) -> (flag: Boolean) -> Unit\n\
                          fun genericAlias(): Any = a as Mapper<String>\n\
                          fun genericAliasNamedArgument(): Any = a as Mapper<(deep: Int) -> Unit>\n\
                          fun aliasInList(): Any = a as List<Handler>\n\
                          fun aliasChain(): Any = a as Boxed<Int>\n\
                          fun suspending(): Any = a as suspend (n: Int) -> Unit\n\
                          fun extension(): Any = a as String.(n: Int) -> Unit\n\
                          fun suspendingExtension(): Any = a as suspend String.(n: Int) -> Unit\n\
                          fun nestedExtension(): Any = a as List<String.(n: Int) -> Unit>\n\
                          fun nullableTarget(): Any? = a as ((count: Int) -> Unit)?\n\
                      }\n\
                      fun entry(): Int = 0\n\
                      ";

#[test]
fn named_function_type_cast_targets_render_their_parameter_names_like_kotlinc() {
    for class in ["NamedFunctionTypeCastMessageKt", "Holder"] {
        common::byte_diff_against_kotlinc_cp(
            "NamedFunctionTypeCastMessage",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
