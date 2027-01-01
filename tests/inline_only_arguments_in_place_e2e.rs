//! kotlinc's `InplaceArgumentsMethodTransformer` evaluates an `@InlineOnly` call's arguments where
//! the body loads them instead of storing them in temporaries, with two edges: the argument may be
//! a constructor call that takes its parameter defaults, and one inline call in the method that is
//! not placed in place and reads a caller local (`println(v)`) leaves a stray argument-end marker,
//! which makes the marker stream unparseable so every call of the method keeps its stores.

use super::common;

const DEFAULT_CONSTRUCTOR_ARGUMENT: &str = "\
class Vault(val a: String, val b: String? = null, val d: Int = 0)\n\
\n\
class Registry {\n\
    val vaults = mutableMapOf<String, Vault>()\n\
\n\
    fun add() {\n\
        vaults[\"V1\"] = Vault(\"x\")\n\
    }\n\
}\n\
";

const STRAY_ARGUMENT_END: &str = "\
class Vault(val a: String, val b: String? = null, val d: Int = 0)\n\
\n\
class Registry {\n\
    val vaults = mutableMapOf<String, Vault>()\n\
\n\
    fun add(v: Vault) {\n\
        vaults[\"V1\"] = v\n\
        println(v)\n\
    }\n\
\n\
    fun addDefaulted() {\n\
        vaults[\"V2\"] = Vault(\"x\")\n\
        println(this)\n\
    }\n\
}\n\
";

const STRAY_END_IN_ANOTHER_METHOD: &str = "\
class Vault(val a: String, val b: String? = null, val d: Int = 0)\n\
\n\
fun later(action: (Vault) -> Unit): Unit = action(Vault(\"y\"))\n\
\n\
class Registry {\n\
    val vaults = mutableMapOf<String, Vault>()\n\
\n\
    fun add(w: Vault) {\n\
        vaults[\"V1\"] = w\n\
        later { v -> println(v) }\n\
    }\n\
}\n\
";

#[test]
fn a_constructor_with_defaults_is_evaluated_where_the_body_loads_it() {
    common::assert_class_code_matches_kotlinc(
        "InPlaceDefaultConstructor",
        DEFAULT_CONSTRUCTOR_ARGUMENT,
        "Registry",
    );
}

#[test]
fn a_stray_argument_end_keeps_every_argument_of_the_method_stored() {
    common::assert_class_code_matches_kotlinc("InPlaceStrayEnd", STRAY_ARGUMENT_END, "Registry");
}

#[test]
fn a_stray_argument_end_in_a_separately_emitted_lambda_leaves_the_method_alone() {
    common::assert_class_code_matches_kotlinc(
        "InPlaceStrayEndElsewhere",
        STRAY_END_IN_ANOTHER_METHOD,
        "Registry",
    );
}

const STRAY_END_PER_EXPANDED_BODY: &str = "\
class R {\n\
    val m = mutableMapOf<String, Any>()\n\
\n\
    fun a(v: Any) {\n\
        run { println(v) }\n\
        m[\"r\"] = v\n\
    }\n\
\n\
    fun f(v: Any) {\n\
        m[\"r\"] = v\n\
        run { run { println(v) } }\n\
    }\n\
\n\
    fun g(v: Any) {\n\
        run { m[\"r\"] = v }\n\
        println(v)\n\
    }\n\
}\n\
";

#[test]
fn each_expanded_lambda_body_has_its_own_marker_stream() {
    common::assert_class_code_matches_kotlinc(
        "InPlaceStrayEndPerExpandedBody",
        STRAY_END_PER_EXPANDED_BODY,
        "R",
    );
}
