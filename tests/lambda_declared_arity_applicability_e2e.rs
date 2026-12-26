//! A lambda's declared parameter count decides which function shape it can be an argument for,
//! before its body is looked at. Overloads that differ only in the arity of their function-typed
//! parameter must therefore each take the lambda written for them, whichever order they are
//! declared in and whatever the body returns.
use super::common;

#[test]
fn a_lambda_is_an_argument_only_for_the_function_shape_of_its_arity() {
    const MAIN: &str = "package repro\n\
        fun pick(action: (Int) -> Unit): String = \"one\"\n\
        fun pick(action: (Int, Int) -> Unit): String = \"two\"\n\
        fun pickReversed(action: (Int, Int) -> Any): String = \"two\"\n\
        fun pickReversed(action: (Int) -> Any): String = \"one\"\n\
        fun box(): String {\n\
        \x20   if (pick { a -> } != \"one\") return \"fail: one-parameter lambda\"\n\
        \x20   if (pick { a, b -> } != \"two\") return \"fail: two-parameter lambda\"\n\
        \x20   if (pickReversed { a -> a } != \"one\") return \"fail: reversed one-parameter lambda\"\n\
        \x20   if (pickReversed { a, b -> a + b } != \"two\") return \"fail: reversed two-parameter lambda\"\n\
        \x20   return \"OK\"\n\
        }\n";
    common::expect_box_ok_files_with_stdlib(
        &[("Main.kt", MAIN)],
        "lambda declared arity selects the function shape",
    );
}

#[test]
fn a_lambda_of_another_arity_is_not_an_argument_of_the_only_function_shape() {
    let diagnostics = common::front_end_diagnostics_files_with_stdlib(&[
        "fun use(action: (Int, Int) -> Unit) {}\n\
         fun f() {\n\
         \x20   use { a -> }\n\
         }\n",
    ]);
    assert_eq!(
        diagnostics,
        vec![
            "argument type mismatch: actual type is '(Int) -> Unit', but '(Int, Int) -> Unit' was expected."
                .to_string()
        ]
    );
}
