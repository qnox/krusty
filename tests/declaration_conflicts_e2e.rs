//! Declarations of one scope that share a name: kotlinc reports `REDECLARATION` on every member of
//! the group, at the identifier that names it, and lists the whole group in each message.

use super::common;
use super::diagnostics_parity_support::{complete_errors, ObservedError};

fn run_both(source: &str) -> common::CompilerDiagnosticResult {
    let stdlib = common::stdlib_jar();
    common::compiler_diagnostics_with_shared_args(
        &[("Conflicts.kt", source)],
        &[stdlib],
        &["-Xrender-internal-diagnostic-names".to_string()],
    )
}

fn complete_errors_of_both(
    result: &common::CompilerDiagnosticResult,
) -> (Vec<ObservedError>, Vec<ObservedError>) {
    (
        complete_errors(&result.krusty_stderr, true),
        complete_errors(&result.reference_stderr, true),
    )
}

/// The complete errors of `source` under both compilers, krusty's first, for a source whose
/// outcome depends on the release: both compilers must exit alike. Both name their diagnostics,
/// so the comparison covers each diagnostic's kotlinc name as well.
fn both_compilers(source: &str) -> (Vec<ObservedError>, Vec<ObservedError>) {
    let result = run_both(source);
    assert_eq!(
        result.krusty_code, result.reference_code,
        "krusty exited {} while kotlinc exited {} for {source:?}:\nkrusty: {}\nkotlinc: {}",
        result.krusty_code, result.reference_code, result.krusty_stderr, result.reference_stderr
    );
    complete_errors_of_both(&result)
}

/// Like [`both_compilers`] for a source that exists to pin kotlinc's rejection: kotlinc must
/// reject it, so a source both compilers accept never passes.
fn both_compilers_rejecting(source: &str) -> (Vec<ObservedError>, Vec<ObservedError>) {
    let result = run_both(source);
    assert_eq!(
        result.reference_code, 1,
        "kotlinc exited {} rather than rejecting {source:?}: {}",
        result.reference_code, result.reference_stderr
    );
    complete_errors_of_both(&result)
}

/// Both compilers report exactly `expected`, as `line:column message` records in report order.
fn assert_conflicts(source: &str, expected: &[(usize, usize, &str)]) {
    let (krusty, reference) = both_compilers_rejecting(source);
    let expected = expected
        .iter()
        .map(|(line, column, message)| ObservedError {
            file: "Conflicts.kt".to_string(),
            line: *line,
            column: *column,
            message: (*message).to_string(),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        reference, expected,
        "kotlinc differs from the pinned ledger"
    );
    assert_eq!(krusty, expected, "krusty differs from kotlinc");
}

fn assert_accepted(source: &str) {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Accepted.kt", source)],
        &[stdlib],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(result.krusty_code, 0, "{}", result.krusty_stderr);
}

#[test]
fn local_variables_of_one_scope_conflict_on_every_member() {
    assert_conflicts(
        "fun f() {\n    val a: Int = 1\n    val a: Int = 2\n}\n",
        &[
            (
                2,
                9,
                "[REDECLARATION] Conflicting declarations:\nlocal val a: Int\nlocal val a: Int",
            ),
            (
                3,
                9,
                "[REDECLARATION] Conflicting declarations:\nlocal val a: Int\nlocal val a: Int",
            ),
        ],
    );
}

#[test]
fn three_locals_list_all_three_and_each_declaration_reports() {
    assert_conflicts(
        "fun f() {\n    var a = 1\n    val a = \"\"\n    var a = 2L\n}\n",
        &[
            (2, 9, "[REDECLARATION] Conflicting declarations:\nlocal var a: Int\nlocal val a: String\nlocal var a: Long"),
            (3, 9, "[REDECLARATION] Conflicting declarations:\nlocal var a: Int\nlocal val a: String\nlocal var a: Long"),
            (4, 9, "[REDECLARATION] Conflicting declarations:\nlocal var a: Int\nlocal val a: String\nlocal var a: Long"),
        ],
    );
}

#[test]
fn lateinit_and_delegated_locals_conflict_like_ordinary_ones() {
    assert_conflicts(
        "fun f() {\n    lateinit var b: String\n    val b: String? = null\n    val c by lazy { 1 }\n    val c = 2L\n}\n",
        &[
            (2, 18, "[REDECLARATION] Conflicting declarations:\nlocal var b: String\nlocal val b: String?"),
            (3, 9, "[REDECLARATION] Conflicting declarations:\nlocal var b: String\nlocal val b: String?"),
            (4, 9, "[REDECLARATION] Conflicting declarations:\nlocal val c: Int\nlocal val c: Long"),
            (5, 9, "[REDECLARATION] Conflicting declarations:\nlocal val c: Int\nlocal val c: Long"),
        ],
    );
}

#[test]
fn destructured_entries_conflict_with_each_other_and_with_locals() {
    assert_conflicts(
        "fun f() {\n    val (d, d) = 1 to \"x\"\n    val e = 1\n    val (e, g) = 2 to 3\n}\n",
        &[
            (
                2,
                10,
                "[REDECLARATION] Conflicting declarations:\nlocal val d: Int\nlocal val d: String",
            ),
            (
                2,
                13,
                "[REDECLARATION] Conflicting declarations:\nlocal val d: Int\nlocal val d: String",
            ),
            (
                3,
                9,
                "[REDECLARATION] Conflicting declarations:\nlocal val e: Int\nlocal val e: Int",
            ),
            (
                4,
                10,
                "[REDECLARATION] Conflicting declarations:\nlocal val e: Int\nlocal val e: Int",
            ),
        ],
    );
}

#[test]
fn value_parameters_of_one_list_conflict_on_every_member() {
    assert_conflicts(
        "fun f(a: Int, vararg a: String, b: Int = 0, b: Int = 1) {}\n",
        &[
            (
                1,
                7,
                "[REDECLARATION] Conflicting declarations:\na: Int\nvararg a: String",
            ),
            (
                1,
                22,
                "[REDECLARATION] Conflicting declarations:\na: Int\nvararg a: String",
            ),
            (
                1,
                33,
                "[REDECLARATION] Conflicting declarations:\nb: Int = ...\nb: Int = ...",
            ),
            (
                1,
                45,
                "[REDECLARATION] Conflicting declarations:\nb: Int = ...\nb: Int = ...",
            ),
        ],
    );
}

#[test]
fn a_member_function_reports_its_conflicting_parameters() {
    assert_conflicts(
        "class C {\n    fun m(x: Int, x: Int) {}\n}\n",
        &[
            (
                2,
                11,
                "[REDECLARATION] Conflicting declarations:\nx: Int\nx: Int",
            ),
            (
                2,
                19,
                "[REDECLARATION] Conflicting declarations:\nx: Int\nx: Int",
            ),
        ],
    );
}

/// Unnamed locals bind nothing, so two of them never conflict. kotlinc is the oracle on every
/// release: compare krusty's exit code and complete error report against it.
#[test]
fn unnamed_locals_do_not_conflict() {
    let source = "fun f() {\n    val _ = 1\n    val _ = 2\n}\n";
    let (krusty, reference) = both_compilers(source);
    assert_eq!(krusty, reference, "krusty differs from kotlinc");
}

#[test]
fn shadowing_an_outer_name_is_not_a_conflict() {
    assert_accepted(
        "fun f(a: Int) {\n    val b = 1\n    run {\n        val b = 2\n        val a = 3\n    }\n    try {\n        val a = 1\n    } catch (e: Exception) {\n        val e = 1\n    }\n    for (i in 1..2) {\n        val i = 0\n    }\n}\n",
    );
}

#[test]
fn backtick_escaped_dollar_names_are_source_declarations() {
    assert_conflicts(
        "fun f() {\n    val `$x` = 1\n    val `$x` = 2\n}\n",
        &[
            (
                2,
                9,
                "[REDECLARATION] Conflicting declarations:\nlocal val $x: Int\nlocal val $x: Int",
            ),
            (
                3,
                9,
                "[REDECLARATION] Conflicting declarations:\nlocal val $x: Int\nlocal val $x: Int",
            ),
        ],
    );
}

#[test]
fn locals_the_compiler_generates_do_not_conflict() {
    assert_accepted(
        "class C { var n = 0 }\nfun f(c: C) {\n    c.n++\n    c.n++\n    for ((a, b) in listOf(1 to 2)) {}\n    for ((a, b) in listOf(3 to 4)) {}\n}\n",
    );
}

#[test]
fn type_parameters_of_one_declaration_conflict_on_every_member() {
    assert_conflicts(
        "class D<T, T>\nfun <A, B, A> f() {}\n",
        &[
            (1, 9, "[REDECLARATION] Conflicting declarations:\nT\nT"),
            (1, 12, "[REDECLARATION] Conflicting declarations:\nT\nT"),
            (2, 6, "[REDECLARATION] Conflicting declarations:\nA\nA"),
            (2, 12, "[REDECLARATION] Conflicting declarations:\nA\nA"),
        ],
    );
}

#[test]
fn enum_entries_list_the_other_entries_of_their_group() {
    assert_conflicts(
        "enum class E { A, B, A, A }\nclass O<X> { enum class N { C, C } }\n",
        &[
            (
                1,
                16,
                "[REDECLARATION] Conflicting declarations:\nenum entry A: E\nenum entry A: E",
            ),
            (
                1,
                22,
                "[REDECLARATION] Conflicting declarations:\nenum entry A: E\nenum entry A: E",
            ),
            (
                1,
                25,
                "[REDECLARATION] Conflicting declarations:\nenum entry A: E\nenum entry A: E",
            ),
            (
                2,
                29,
                "[REDECLARATION] Conflicting declarations:\nenum entry C: O.N",
            ),
            (
                2,
                32,
                "[REDECLARATION] Conflicting declarations:\nenum entry C: O.N",
            ),
        ],
    );
}

#[test]
fn primary_constructor_parameters_conflict_in_one_parameter_list() {
    assert_conflicts(
        "class C2(a: Int, a: String)\nclass C3(vararg b: Int, b: String = \"\", c: Int)\n",
        &[
            (
                1,
                10,
                "[REDECLARATION] Conflicting declarations:\na: Int\na: String",
            ),
            (
                1,
                18,
                "[REDECLARATION] Conflicting declarations:\na: Int\na: String",
            ),
            (
                2,
                17,
                "[REDECLARATION] Conflicting declarations:\nvararg b: Int\nb: String = ...",
            ),
            (
                2,
                25,
                "[REDECLARATION] Conflicting declarations:\nvararg b: Int\nb: String = ...",
            ),
        ],
    );
}

#[test]
fn member_properties_conflict_in_one_class() {
    assert_conflicts(
        "class C(val a: Int) {\n    val a: String = \"\"\n    var b = 1\n    var b = 2\n    private val c: Int? = 1\n    val c: Int? = 2\n    val d: Int get() = 1\n    val d: Int get() = 2\n}\n",
        &[
            (1, 13, "[REDECLARATION] Conflicting declarations:\nval a: String"),
            (2, 9, "[REDECLARATION] Conflicting declarations:\nval a: Int"),
            (3, 9, "[REDECLARATION] Conflicting declarations:\nvar b: Int"),
            (4, 9, "[REDECLARATION] Conflicting declarations:\nvar b: Int"),
            (5, 17, "[REDECLARATION] Conflicting declarations:\nval c: Int?"),
            (6, 9, "[REDECLARATION] Conflicting declarations:\nval c: Int?"),
            (7, 9, "[REDECLARATION] Conflicting declarations:\nval d: Int"),
            (8, 9, "[REDECLARATION] Conflicting declarations:\nval d: Int"),
        ],
    );
}

#[test]
fn constructor_properties_conflict_with_their_own_parameters() {
    assert_conflicts(
        "class C(val a: Int, val b: Int, val a: String)\n",
        &[
            (
                1,
                13,
                "[REDECLARATION] Conflicting declarations:\na: Int\na: String",
            ),
            (
                1,
                13,
                "[REDECLARATION] Conflicting declarations:\nval a: String",
            ),
            (
                1,
                37,
                "[REDECLARATION] Conflicting declarations:\na: Int\na: String",
            ),
            (
                1,
                37,
                "[REDECLARATION] Conflicting declarations:\nval a: Int",
            ),
        ],
    );
}

#[test]
fn a_property_parameter_conflicts_with_a_plain_one_only_as_parameters() {
    assert_conflicts(
        "class C(val x: Int, x: Int)\n",
        &[
            (
                1,
                13,
                "[REDECLARATION] Conflicting declarations:\nx: Int\nx: Int",
            ),
            (
                1,
                21,
                "[REDECLARATION] Conflicting declarations:\nx: Int\nx: Int",
            ),
        ],
    );
}

#[test]
fn properties_of_local_classes_and_objects_conflict_like_those_of_a_class() {
    assert_conflicts(
        "fun top() {\n  class L { val a = 1; val a = 2 }\n  val o = object { val b = 1; var b = 2 }\n  class M(val c: Int) { val c = 2 }\n  class N { val d = 1; val d = \"\" }\n}\n",
        &[
            (2, 17, "[REDECLARATION] Conflicting declarations:\nval a: Int"),
            (2, 28, "[REDECLARATION] Conflicting declarations:\nval a: Int"),
            (3, 24, "[REDECLARATION] Conflicting declarations:\nvar b: Int"),
            (3, 35, "[REDECLARATION] Conflicting declarations:\nval b: Int"),
            (4, 15, "[REDECLARATION] Conflicting declarations:\nval c: Int"),
            (4, 29, "[REDECLARATION] Conflicting declarations:\nval c: Int"),
            (5, 17, "[REDECLARATION] Conflicting declarations:\nval d: String"),
            (5, 28, "[REDECLARATION] Conflicting declarations:\nval d: Int"),
        ],
    );
}

#[test]
fn a_property_of_an_error_type_still_conflicts() {
    assert_conflicts(
        "class G { val n = unresolved(); val n = 2 }\n",
        &[
            (1, 15, "[REDECLARATION] Conflicting declarations:\nval n: Int"),
            (1, 19, "[UNRESOLVED_REFERENCE] Unresolved reference 'unresolved'."),
            (
                1,
                37,
                "[REDECLARATION] Conflicting declarations:\nval n: ??? (Unresolved name: unresolved)",
            ),
        ],
    );
}
