//! Diagnostics whose wording or position differs between supported kotlinc releases. Each case's
//! complete error ledger is replayed from that version's binary kotlinc invocation cache, and
//! krusty must report exactly the ledger for the reference version under test
//! (`KRUSTY_LANGUAGE_VERSION`), so
//! `just test-all` checks every release's spelling.
//!
//! The spellings krusty emits live in `krusty::diagnostic_wording`; these tests read kotlinc's
//! output rather than that table, so a wrong table row fails here.

use super::common;

/// `+MultiPlatformProjects` for krusty, as a source directive; kotlinc gets `-Xmulti-platform`. It
/// takes line 1, so a multiplatform fixture's declarations start on line 2.
const MULTIPLATFORM: &str = "// LANGUAGE: +MultiPlatformProjects\n";

/// Assert krusty reports exactly the ledger kotlinc reports for `source` under the reference
/// version, as recorded for the running test.
fn assert_matches_kotlinc(file: &str, source: &str) {
    let reference_args = if source.starts_with(MULTIPLATFORM) {
        vec!["-Xmulti-platform".to_string()]
    } else {
        Vec::new()
    };
    common::assert_errors_match_kotlinc(&[(file, source)], &reference_args);
}

/// UNRESOLVED_REFERENCE on an explicit receiver: 2.4.20 names the receiver's type.
#[test]
fn unresolved_member() {
    assert_matches_kotlinc("Member.kt", "fun f(x: String): Int = x.missing\n");
}

/// A classifier qualifier has no receiver type in the report. Kotlin 2.5 displays the upper
/// bound of a type-parameter receiver.
#[test]
fn unresolved_member_of_a_qualifier_or_type_parameter() {
    assert_matches_kotlinc(
        "Qualifier.kt",
        "class Limits { companion object { const val MAX: Int = 1 } }\n\
         object Obj\n\
         fun a(): Int = Limits.MISSING\n\
         fun b(): Int = Obj.MISSING\n\
         fun <T> c(t: T) { t.missing }\n",
    );
}

#[test]
fn an_unresolved_type_parameter_receiver_uses_its_declared_bounds() {
    assert_matches_kotlinc(
        "Bounds.kt",
        r#"interface Bound<X>
interface Other
class Host<S : Bound<String>, T : S> {
    fun inferred(value: T) = value.missing
    fun <U : Bound<S>> nested(value: U) = value.missing
}
fun <T> inferredPlain(value: T) = value.missing
fun <U, T : U> inferredIndirect(value: T) = value.missing
fun <T> inferredIntersection(value: T) where T : Bound<Int>, T : Other = value.missing
fun <T : Bound<Int>?> nullableBound(value: T) { value?.missing }
fun <T> definite(value: T & Any) { value.missing() }
fun <T : Bound<Int>> written(value: T) { value.missing = 1 }
fun <T : Bound<Int>> writeNullable(value: T?) { value?.missing = 1 }
fun <T : Bound<Int>, U : T> local(x: U) {
    fun <V : U> inner(value: V) { value.missing }
    x.missing
}
fun localIndirect() {
    fun <U : CharSequence, T : U> block(value: T) { value.missing }
    fun <U : CharSequence, T : U> inferred(value: T) = value.missing
}
"#,
    );
}

/// NO_VALUE_FOR_PARAMETER: same words, but 2.4.20 reports it at the callee's name instead of the
/// argument list.
#[test]
fn missing_argument() {
    assert_matches_kotlinc("Missing.kt", "fun h(x: Int): Int = x\nfun g(): Int = h()\n");
}

/// NO_ACTUAL_FOR_EXPECT: 2.4.20 quotes the modifiers, the name and the module.
#[test]
fn unactualized_expect() {
    assert_matches_kotlinc(
        "NoActual.kt",
        &format!("{MULTIPLATFORM}expect fun helper(): Int\n"),
    );
}

/// ACTUAL_WITHOUT_EXPECT: 2.4.20 says `'expect' declaration` for `expected declaration`.
#[test]
fn stray_actual() {
    assert_matches_kotlinc(
        "Stray.kt",
        &format!("{MULTIPLATFORM}actual fun stray(): Int = 1\n"),
    );
}

/// EXPECTED_DECLARATION_WITH_BODY, EXPECTED_PROPERTY_INITIALIZER, EXPECTED_DELEGATED_PROPERTY:
/// 2.4.20 says `'expect'` for `expected`. Any of them suppresses the unmatched-expect report.
#[test]
fn implemented_expect() {
    assert_matches_kotlinc(
        "Body.kt",
        &format!(
            "{MULTIPLATFORM}expect fun f(): Int = 1\nexpect val p: Int = 2\n\
             expect val d: Int by lazy {{ 1 }}\n"
        ),
    );
}

/// The flag selects the release before the environment is read, so an environment naming a release
/// krusty does not support does not fail a compilation the flag configures.
#[test]
fn the_cli_version_flag_overrides_the_environment_before_compilation() {
    let work = common::scratch_dir().expect("scratch dir");
    let source = work.join("Flag.kt");
    std::fs::write(&source, "fun f(x: String): Int = x.missing\n").expect("write source");
    let output = std::process::Command::new(common::krusty_binary())
        .arg(common::lane_reference_version_flag())
        .args(["-no-stdlib", "-no-reflect", "-no-jdk", "-d"])
        .arg(work.join("out"))
        .arg(&source)
        .env("KRUSTY_LANGUAGE_VERSION", "2.4.20")
        .output()
        .expect("run krusty");
    assert!(!output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        common::ledger(&stderr),
        ["Flag.kt:1:27: unresolved reference 'missing' on receiver of type 'String'."]
    );
}

/// The flag's profile positions a body-check diagnostic, whatever the environment names.
#[test]
fn the_cli_version_flag_positions_a_missing_argument_before_compilation() {
    let work = common::scratch_dir().expect("scratch dir");
    let source = work.join("Missing.kt");
    std::fs::write(&source, "fun h(x: Int): Int = x\nfun g(): Int = h()\n").expect("write source");
    let output = std::process::Command::new(common::krusty_binary())
        .arg(common::lane_reference_version_flag())
        .args(["-no-stdlib", "-no-reflect", "-no-jdk", "-d"])
        .arg(work.join("out"))
        .arg(&source)
        .env("KRUSTY_LANGUAGE_VERSION", "2.4.20")
        .output()
        .expect("run krusty");
    assert!(!output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        common::ledger(&stderr),
        ["Missing.kt:2:16: no value passed for parameter 'x'."]
    );
}

#[test]
fn an_invalid_environment_version_is_a_clean_configuration_error() {
    let work = common::scratch_dir().expect("scratch dir");
    let source = work.join("Valid.kt");
    std::fs::write(&source, "fun value(): Int = 1\n").expect("write source");
    let output = std::process::Command::new(common::krusty_binary())
        .args(["-no-stdlib", "-no-reflect", "-no-jdk", "-d"])
        .arg(work.join("out"))
        .arg(&source)
        .env("KRUSTY_LANGUAGE_VERSION", "not-a-version")
        .output()
        .expect("run krusty");
    assert!(!output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "krusty: invalid Kotlin reference version \"not-a-version\"; expected major.minor.patch, major.minor.patch-BetaN, major.minor.patch-RC, or major.minor.patch-RCN\n"
    );
}
