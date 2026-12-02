//! kotlinc's predefined JDK enhancement. Each diagnostic is the row's nullability: a nullable
//! type argument stays nullable, a not-null parameter rejects null, and a not-null result is not
//! the platform type. `Iterator.forEachRemaining` takes a rigid `Consumer<in T>`.

use super::common;
use super::diagnostics_parity_support::errors;

const SOURCE: &str = include_str!("predefined_enhancement_rows.kt");

const EXPECTED: &[(&str, usize, usize, &str)] = &[
    (
        "predefined_enhancement_rows.kt",
        18,
        37,
        "return type mismatch: expected 'Optional<String?>', actual 'Optional<String>'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        19,
        63,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        20,
        54,
        "null cannot be a value of a non-null type 'String'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        22,
        47,
        "null cannot be a value of a non-null type 'Consumer<in String>'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        23,
        64,
        "argument type mismatch: actual type is 'Consumer<Int>', but 'Consumer<in String>' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        25,
        44,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        26,
        57,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        27,
        66,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        28,
        58,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        29,
        67,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        30,
        52,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        31,
        50,
        "return type mismatch: expected 'Int', actual 'String'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        32,
        60,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        33,
        59,
        "return type mismatch: expected 'Int', actual 'String'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        34,
        41,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        35,
        66,
        "return type mismatch: expected 'Spliterator<String>', actual 'Spliterator<String?>'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        36,
        57,
        "return type mismatch: expected 'Stream<String>', actual 'Stream<String?>'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        37,
        58,
        "return type mismatch: expected 'Stream<String>', actual 'Stream<String?>'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        38,
        61,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        38,
        76,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        39,
        46,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        40,
        47,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        41,
        65,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        41,
        80,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        42,
        50,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        43,
        51,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        44,
        50,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        45,
        51,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        46,
        92,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        46,
        95,
        "argument type mismatch: actual type is 'String?', but 'String' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        47,
        56,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        48,
        42,
        "return type mismatch: expected 'String', actual 'String?'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        49,
        56,
        "null cannot be a value of a non-null type 'Consumer<in String>'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        50,
        73,
        "argument type mismatch: actual type is 'Consumer<Int>', but 'Consumer<in String>' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        51,
        70,
        "null cannot be a value of a non-null type 'Consumer<in String>'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        52,
        84,
        "argument type mismatch: actual type is 'Consumer<Int>', but 'Consumer<in String>' was expected.",
    ),
    (
        "predefined_enhancement_rows.kt",
        53,
        62,
        "null cannot be a value of a non-null type 'Consumer<in String>'.",
    ),
    (
        "predefined_enhancement_rows.kt",
        54,
        79,
        "argument type mismatch: actual type is 'Consumer<Int>', but 'Consumer<in String>' was expected.",
    ),
];

#[test]
fn predefined_jdk_enhancements_match_kotlinc() {
    let result = common::compiler_diagnostics(
        &[("predefined_enhancement_rows.kt", SOURCE)],
        &[common::stdlib_jar()],
    );
    assert_ne!(
        result.reference_code, 0,
        "kotlinc rejects the enhanced rows"
    );
    assert_ne!(result.krusty_code, 0, "krusty rejects the enhanced rows");
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    let observed: Vec<_> = krusty
        .iter()
        .map(|error| {
            (
                error.file.as_str(),
                error.line,
                error.column,
                error.message.as_str(),
            )
        })
        .collect();
    assert_eq!(observed.len(), EXPECTED.len(), "got {krusty:?}");
    assert_eq!(reference.len(), EXPECTED.len(), "kotlinc: {reference:?}");
    assert_eq!(krusty, reference);
    assert_eq!(observed, EXPECTED);
}
