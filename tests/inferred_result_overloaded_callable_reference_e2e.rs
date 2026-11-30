//! A callable-reference argument to an overloaded generic call whose candidates disagree on the
//! reference's shape stays typed by itself, so an inferred result type that depends on the call
//! is finalized as kotlinc does.
use super::common;

#[test]
fn an_overloaded_call_with_a_constructor_reference_finalizes_an_inferred_result() {
    let source = include_str!("box_regressions/inferredResultLambdaOverloadedCallableReference.kt");
    common::expect_box_ok_with_stdlib(source, "InferredResultLambdaOverloadedCallableReference");
}

/// The koin shape: the inferred result of `perf()` selects between a vararg and a list overload.
#[test]
fn an_inferred_lambda_result_selects_the_list_overload_not_an_ambiguity() {
    let source = "class Module\n\
                  class Box<R>\n\
                  class LazyModule : Lazy<Module> by lazyOf(Module())\n\
                  class A1\n\
                  fun lazyModule(init: Module.() -> Unit): LazyModule = LazyModule()\n\
                  fun <R> Module.singleOf(constructor: () -> R): Box<R> = Box()\n\
                  fun <R, T> Module.singleOf(constructor: (T) -> R): Box<R> = Box()\n\
                  fun perf() = lazyModule { singleOf(::A1) }\n\
                  fun use(vararg modules: Lazy<Module>): String = \"vararg\"\n\
                  fun use(modules: List<Lazy<Module>>): String = \"list\"\n\
                  fun box(): String = if (use(perf()) == \"vararg\" && use(listOf(perf())) == \"list\") \"OK\" else \"fail\"\n";
    common::expect_box_ok_with_stdlib(source, "InferredLambdaResultSelectsOverload");
}
