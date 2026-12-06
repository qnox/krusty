//! `-api-version` hides a dependency callable whose `@SinceKotlin` is newer than that level.
//! Kotlinc leaves the name unresolved rather than reporting a separate availability diagnostic.

use super::common;

const SORTED: &str = "fun box(): Boolean = intArrayOf(1, 2).isSorted()\n";

fn version_args(api: &str) -> Vec<String> {
    vec![
        "-language-version".to_string(),
        "2.4".to_string(),
        "-api-version".to_string(),
        api.to_string(),
    ]
}

#[test]
fn an_older_api_hides_a_newer_since_kotlin_extension() {
    common::assert_errors_match_kotlinc(&[("main.kt", SORTED)], &version_args("2.2"));
}

#[test]
fn the_current_api_keeps_a_since_kotlin_extension() {
    let sources = [("main.kt", SORTED)];
    let args = version_args("2.4");
    let expected = common::reference_error_ledger(&sources, &args);
    assert_eq!(
        common::krusty_error_ledger_with_args(&sources, &args),
        expected
    );
    assert!(expected.is_empty(), "kotlinc accepts isSorted at API 2.4");
}

/// `StackTraceRecoverable` (`@SinceKotlin("2.4")`) and the `ExperimentalStdlibCoroutineSupportApi` marker
/// (`@SinceKotlin("2.4")`) are classifiers newer than API 2.2. Kotlinc reports every reference to
/// one: a written type, a type argument, a declared property type, a class literal and an `@OptIn` argument.
const NEWER_CLASSIFIERS: &str = "import kotlin.coroutines.ExperimentalStdlibCoroutineSupportApi
import kotlin.coroutines.debug.StackTraceRecoverable

@OptIn(ExperimentalStdlibCoroutineSupportApi::class)
fun marked() {}

fun parameter(value: StackTraceRecoverable<*>) {}
fun result(): StackTraceRecoverable<*>? = null
fun argument(values: List<StackTraceRecoverable<*>>) {}
fun literal() = StackTraceRecoverable::class
val property: StackTraceRecoverable<*>? = null
";

#[test]
fn an_older_api_rejects_a_newer_since_kotlin_classifier_at_every_reference() {
    common::assert_errors_match_kotlinc(&[("main.kt", NEWER_CLASSIFIERS)], &version_args("2.2"));
}

/// The newer classifiers are fine once the API reaches them.
#[test]
fn the_api_that_reaches_a_since_kotlin_classifier_keeps_it() {
    let sources = [("main.kt", NEWER_CLASSIFIERS)];
    let args = version_args("2.4");
    let expected = common::reference_error_ledger(&sources, &args);
    assert_eq!(
        common::krusty_error_ledger_with_args(&sources, &args),
        expected
    );
}

/// `Clock` is `@SinceKotlin("2.3") @WasExperimental(ExperimentalTime::class)`: under an older API
/// kotlinc reaches it through its former opt-in marker, not an unavailable-API error.
#[test]
fn a_was_experimental_classifier_under_an_older_api_needs_its_former_marker() {
    let src = "import kotlin.time.Clock

fun use(clock: Clock) {}
";
    common::assert_errors_match_kotlinc(&[("main.kt", src)], &version_args("2.2"));
}
