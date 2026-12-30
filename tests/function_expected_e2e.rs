//! Invoking something that is not a function. A selected member property is a resolved callee
//! expression, so kotlinc reports FUNCTION_EXPECTED with its type. Bare `name()` syntax instead
//! searches callable candidates: a non-callable local/parameter contributes none, a same-named
//! constructor may win, and an otherwise missing callable is an unresolved reference.

use std::path::Path;

use super::common;

#[derive(Debug, PartialEq, Eq)]
struct ObservedError {
    file: String,
    line: usize,
    column: usize,
    message: String,
}

fn errors(output: &str) -> Vec<ObservedError> {
    output
        .lines()
        .filter_map(|rendered| {
            let (location, message) = rendered.split_once("error:")?;
            let location = location.trim().trim_end_matches(':');
            let mut fields = location.rsplitn(3, ':');
            let column = fields.next()?.trim().parse().ok()?;
            let line = fields.next()?.trim().parse().ok()?;
            let path = fields.next()?.trim();
            Some(ObservedError {
                file: Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(path)
                    .to_string(),
                line,
                column,
                message: message.trim().to_string(),
            })
        })
        .collect()
}

#[test]
fn function_expected_diagnostics_match_kotlinc() {
    let source = "class Registry\n\
                  class Holder(val count: Int)\n\
                  val propertyCount = 1\n\
                  fun local() { val count = 1; count() }\n\
                  fun parameter(label: String) { label() }\n\
                  fun shadow() { val Registry = 1; Registry() }\n\
                  fun property() { propertyCount() }\n\
                  fun errored() { val bad = missing; bad() }\n\
                  fun member(holder: Holder) { holder.count() }";
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(
        &[("FunctionExpected.kt", source)],
        std::slice::from_ref(&stdlib),
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );

    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let mut kotlinc_errors = errors(&result.reference_stderr);
    krusty_errors.sort_by_key(|error| (error.line, error.column));
    kotlinc_errors.sort_by_key(|error| (error.line, error.column));
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| error.message.as_str())
            .collect::<Vec<_>>(),
        [
            "unresolved reference 'count'.",
            "unresolved reference 'label'.",
            "unresolved reference 'propertyCount'.",
            "unresolved reference 'missing'.",
            "unresolved reference 'bad'.",
            "expression 'count' of type 'Int' cannot be invoked as a function. Function 'invoke()' is not found.",
        ]
    );
}

/// A zero-argument member function used as a value is `FUNCTION_CALL_EXPECTED`, not
/// `FUNCTION_EXPECTED`, which is the invocation of a value that is not a function.
#[test]
fn a_member_function_used_as_a_value_is_function_call_expected() {
    const SOURCE: &str = "class Holder {\n    fun size(): Int = 1\n}\n\
                          fun use(holder: Holder) {\n    holder.size\n    (holder as Any as java.lang.CharSequence).length\n}\n";
    common::assert_named_error_blocks_match_kotlinc(&[("FunctionCallExpected.kt", SOURCE)]);
}

/// A Kotlin property realized by a JVM method is not also callable as that method: `length()` on
/// a `CharSequence` or `String` invokes the `Int`. The explicit Java class keeps its method.
#[test]
fn a_mapped_property_is_not_invoked_through_its_realizing_method() {
    const SOURCE: &str = "fun use(s: String, c: CharSequence, j: java.lang.String, k: java.lang.CharSequence) {\n    s.length()\n    c.length()\n    j.length()\n    k.length()\n}\n";
    common::assert_named_error_blocks_match_kotlinc(&[("MappedPropertyInvocation.kt", SOURCE)]);
}

/// A subscript on a type without an applicable `get` is `NO_GET_METHOD`, reported at the brackets.
#[test]
fn a_subscript_without_get_is_no_get_method_at_the_brackets() {
    const SOURCE: &str = "class Plain\nfun use(plain: Plain) {\n    plain[0]\n    plain[0, 1]\n    plain [\n        2\n    ]\n}\n";
    common::assert_named_error_blocks_match_kotlinc(&[("NoGetMethod.kt", SOURCE)]);
}
