//! kotlinc folds `a ?: b?.f()?.let { } ?: c` into one `when` whose conditions each declare a
//! temporary before evaluating the link, in the chain's condition. A local the later link declares
//! (an inline lambda's parameter) therefore sits above the earlier links' temporaries, and an
//! inlined safe call that supplies the link's value resumes its line after the lambda's closing
//! `nop` as a condition does.

use super::common;

const RUNTIMES: &str =
    "enum class Runtime { JVM, UNKNOWN }\nval COMMANDS = mapOf(\"java\" to Runtime.JVM)\n";

#[test]
fn a_later_link_declaring_a_lambda_parameter_sits_above_the_earlier_temporaries() {
    let source = format!(
        "{RUNTIMES}fun detect(env: Map<String, String>, commands: List<String>): Runtime = env.entries.firstOrNull {{ it.key == \"k\" }}?.value?.let {{ Runtime.JVM }} ?: commands.firstOrNull()?.substringAfterLast('/')?.let {{ cmd -> COMMANDS[cmd] ?: if (cmd.endsWith(\".jar\")) Runtime.JVM else null }} ?: Runtime.UNKNOWN\n"
    );
    let classes = common::classes_against_kotlinc_module(&[("Detect.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn an_inlined_safe_call_after_a_plain_first_link_keeps_the_closing_nop() {
    let source = format!(
        "{RUNTIMES}fun pick(first: Runtime?, cmd: String?): Runtime = first ?: cmd?.let {{ COMMANDS[it] }} ?: Runtime.UNKNOWN\n"
    );
    let classes = common::classes_against_kotlinc_module(&[("Pick.kt", &source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
