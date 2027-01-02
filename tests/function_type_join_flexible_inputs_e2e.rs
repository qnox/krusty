//! Function types whose inputs differ only by flexibility, joined by `?:`.
//!
//! PLATFORM-SPECIFIC: `java.util.logging.Logger::info` is a bound reference to a Java method, so
//! its parameter is the platform type `String!`; the other operand is the Kotlin `(String) -> Unit`.

use super::common;

const SOURCE: &str = "\
import java.util.logging.Logger

class Handlers {
    private val log = Logger.getLogger(\"handlers\")
    var last: ((String) -> Unit)? = null
    var lastNullable: ((String?) -> Unit)? = null

    fun fallbackOnTheRight() = last ?: log::info
    fun fallbackOnTheLeft() = log::info ?: last
    fun nullableParameter() = lastNullable ?: log::info
    fun inBlockBody(): (String) -> Unit {
        val handler = last ?: log::info
        return handler
    }
}

fun box(): String {
    val handlers = Handlers()
    handlers.fallbackOnTheRight()(\"right\")
    handlers.fallbackOnTheLeft()?.invoke(\"left\")
    handlers.nullableParameter()(\"nullable\")
    handlers.inBlockBody()(\"block\")
    var seen = \"\"
    handlers.last = { seen = it }
    handlers.fallbackOnTheRight()(\"kept\")
    handlers.inBlockBody()(\"again\")
    return if (seen == \"again\") \"OK\" else seen
}
";

/// The join keeps the declared input type and joins the results, as kotlinc does.
#[test]
fn a_function_type_with_a_platform_input_joins_with_its_declared_form() {
    common::expect_box_same_as_kotlinc(SOURCE, "function_type_join_flexible_inputs");
}

/// The inferred declaration publishes the declared `(String) -> Unit` input in `@Metadata`,
/// matching kotlinc rather than leaking `(String!) -> Unit`.
#[test]
fn published_metadata_keeps_declared_function_input_type() {
    let classpath = [common::stdlib_jar()];
    let result = common::metadata_diff_against_kotlinc_cp(
        "function_type_join_flexible_inputs_metadata",
        SOURCE,
        "Handlers",
        &classpath,
    )
    .expect("reference kotlinc is provisioned");
    result.unwrap_or_else(|diff| panic!("{diff}"));
}
