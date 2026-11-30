//! A lambda written for a dependency's functional interface whose abstract method is a member
//! extension sees that method's receiver as `this`. The dependency is compiled separately, so the
//! method's receiver reaches krusty through Kotlin metadata, as it does from a library jar.

use super::common;

const LIBRARY: &str = "package lib\n\
    class Scope { fun hello(): String = \"hi\" }\n\
    fun interface Block { fun Scope.run(): String }\n\
    class Host { var result: String = \"\" }\n\
    fun apply(block: Block): String = with(block) { Scope().run() }\n\
    fun Host.input(key: String, block: Block): Host {\n\
    \x20   with(block) { result = key + Scope().run() }\n\
    \x20   return this\n\
    }\n";

#[test]
fn a_lambda_for_a_dependency_fun_interface_sees_the_method_receiver() {
    let main = "import lib.Host\n\
        import lib.apply\n\
        import lib.input\n\
        fun box(): String {\n\
        \x20   val direct = apply { hello() + \"!\" }\n\
        \x20   if (direct != \"hi!\") return \"direct: $direct\"\n\
        \x20   val viaExtension = Host().input(\"k\") { hello() }.result\n\
        \x20   if (viaExtension != \"khi\") return \"extension: $viaExtension\"\n\
        \x20   return \"OK\"\n\
        }\n";
    let Some(result) =
        common::expect_box_run_against("fun_interface_member_extension", LIBRARY, main)
    else {
        return;
    };
    assert_eq!(result, "OK");
}
