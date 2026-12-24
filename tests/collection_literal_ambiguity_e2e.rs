//! Collection literals checked against callable parameter types.
//!
//! kotlinc builds such a literal from the classifier its variable's other bounds name. One
//! classifier builds it; several leave it ambiguous, and the error lists every candidate
//! declaration. Each fixture goes through both compilers and the complete reports are compared:
//! message, candidate listing, position and order.

use super::common;
use common::Reported;

const LANGUAGE: &str = "-XXLanguage:+CollectionLiterals";

/// The ledger of `report` with each message in full: the lines that follow an error up to the next
/// report line belong to it, minus the source echo and caret kotlinc prints under it.
fn complete(report: &str) -> Vec<Reported> {
    let mut ledger = common::reported(report);
    let lines: Vec<&str> = report.lines().collect();
    let starts = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains(": error: "))
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    assert_eq!(starts.len(), ledger.len());
    for (entry, start) in ledger.iter_mut().zip(&starts) {
        let mut block: Vec<&str> = lines[start + 1..]
            .iter()
            .take_while(|line| {
                !line.contains(": error: ")
                    && !line.contains(": warning: ")
                    && !line.starts_with("krusty:")
            })
            .copied()
            .collect();
        while block.last().is_some_and(|line| line.trim().is_empty()) {
            block.pop();
        }
        let is_caret =
            |line: &str| !line.trim().is_empty() && line.chars().all(|c| c == '^' || c == ' ');
        if block.last().is_some_and(|line| is_caret(line)) {
            block.truncate(block.len().saturating_sub(2));
        }
        while block.last().is_some_and(|line| line.trim().is_empty()) {
            block.pop();
        }
        for line in block {
            entry.rendered.push('\n');
            entry.rendered.push_str(line);
        }
    }
    ledger
}

fn assert_same(stem: &str, source: &str, expected_count: usize) {
    let dir = common::scratch_dir().expect("scratch dir");
    let file = dir.join("Main.kt");
    std::fs::write(&file, source).expect("write the fixture");
    let reference_out = dir.join(format!("{stem}-reference"));
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let (status, reference) = common::kotlinc_compile(&[
        LANGUAGE.to_string(),
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        file.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc available");
    let out = std::process::Command::new(common::krusty_binary())
        .args([LANGUAGE, "-no-stdlib", "-cp"])
        .arg(common::stdlib_jar())
        .arg("-d")
        .arg(dir.join(format!("{stem}-krusty")))
        .arg(&file)
        .output()
        .expect("run krusty");
    let mut krusty = String::from_utf8_lossy(&out.stdout).into_owned();
    krusty.push_str(&String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        status != 0,
        !out.status.success(),
        "the compilers disagree on whether this source is rejected\nreference:\n{reference}\nkrusty:\n{krusty}"
    );
    let (reference, krusty) = (complete(&reference), complete(&krusty));
    assert_eq!(
        reference.len(),
        expected_count,
        "reference ledger: {reference:#?}"
    );
    assert_eq!(reference, krusty);
}

#[test]
fn sequence_literals_use_the_factory_selected_by_companion_blocks() {
    let body = include_str!("box_regressions/collectionLiteralFactories.kt")
        .strip_prefix("// LANGUAGE: +CollectionLiterals -CompanionBlocks\n")
        .expect("shared regression begins with its language directive");
    let settings: &[&str] = if krusty::kotlin_version::environment_release()
        >= krusty::kotlin_version::KotlinVersion::V2_5_0
    {
        &["", "-CompanionBlocks", "+CompanionBlocks"]
    } else {
        &["-CompanionBlocksAndExtensions"]
    };
    for setting in settings {
        let source = format!("// LANGUAGE: +CollectionLiterals {setting}\n{body}");
        // PLATFORM-SPECIFIC: JVM class-byte identity against kotlinc verifies the selected
        // `Sequence` factory (`sequenceOf` vs `Sequence.Companion.of`); portable execution of the
        // same declarations runs through `tests/box_regressions/collectionLiteralFactories.kt`.
        let class = "CollectionLiteralFactoriesKt";
        let comparison =
            common::assert_class_code_matches_kotlinc("CollectionLiteralFactories", &source, class);
        assert!(
            comparison.reference_bytes == comparison.krusty_bytes,
            "{}",
            common::exact_class_difference(
                class,
                &comparison.reference_bytes,
                &comparison.krusty_bytes,
            )
        );
    }
}

#[test]
fn lower_and_upper_bound_classifiers_leave_a_standard_literal_ambiguous() {
    // `MutableSet<E>` from the first argument and the expected `Set<*>` both declare a factory.
    assert_same(
        "ambiguous_standard",
        "fun <T> select(vararg x: T): T = x[0]\n\
         fun f() {\n\
         \x20   val a: Set<*> = select(mutableSetOf<Int>(), [1])\n\
         }\n",
        1,
    );
}

#[test]
fn a_single_bound_classifier_builds_the_literal() {
    assert_same(
        "single_standard",
        "fun <T> select(vararg x: T): T = x[0]\n\
         fun f() {\n\
         \x20   val a = select(mutableSetOf<Int>(), [1])\n\
         \x20   val b: Set<*> = select(setOf<Int>(), [1])\n\
         \x20   val c = select(setOf<Int>(), [1])\n\
         }\n",
        0,
    );
}

#[test]
fn source_classifiers_are_listed_with_their_supertypes_and_data_modifier() {
    assert_same(
        "ambiguous_source",
        "fun <T> select(vararg x: T): T = x[0]\n\
         open class A<X> { companion object { operator fun <X> of(vararg x: X): A<X> = A() } }\n\
         open class B<X> : A<X>() { companion object { operator fun <X> of(vararg x: X): B<X> = B() } }\n\
         abstract class D { companion object { operator fun of(vararg x: Int): D = TODO() } }\n\
         data class E(val a: Int) : D() { companion object { operator fun of(vararg x: Int): E = TODO() } }\n\
         fun f(b: B<Int>, e: E) {\n\
         \x20   val r1: A<Int> = select(b, [1])\n\
         \x20   val r2: D = select(e, [1])\n\
         }\n",
        2,
    );
}

#[test]
fn an_ambiguous_literal_in_an_anonymous_object_body_is_reported() {
    // The object's member body is checked in a scratch pass whose diagnostics are discarded before
    // the authoritative check; the report must survive to that check.
    assert_same(
        "ambiguous_in_object",
        "fun <T> select(vararg x: T): T = x[0]\n\
         interface X { fun g() }\n\
         fun f(): X = object : X {\n\
         \x20   override fun g() {\n\
         \x20       val a: Set<*> = select(mutableSetOf<Int>(), [1])\n\
         \x20   }\n\
         }\n",
        1,
    );
}

#[test]
fn member_collection_literals_use_the_selected_element_type() {
    let source = r#"// LANGUAGE: +CollectionLiterals +ContextSensitiveResolutionUsingExpectedType

enum class Entry { FIRST, SECOND }

class Receiver {
    fun take(entries: List<Entry>) {}
}

fun first(receiver: Receiver) {
    receiver.take([FIRST, SECOND])
    receiver.take([FIRST, MISSING])
}

fun second(receiver: Receiver?) {
    receiver?.take([FIRST, SECOND])
}
"#;
    let mut reference_args = common::language_directives::kotlinc_args(source);
    reference_args.push("-Xrender-internal-diagnostic-names".into());
    common::assert_error_blocks_match_kotlinc(
        &[("MemberCollectionLiteral.kt", source)],
        &reference_args,
    );
}

#[test]
fn value_mismatches_cover_the_written_collection_literal() {
    let source = r#"// LANGUAGE: +CollectionLiterals

class P

class A<T> {
    companion object {
        operator fun of(vararg p: P): A<String> = A<String>()
        fun of(p: P): A<Char> = A<Char>()
    }
}

val top: A<Char> = [P()]
fun default(p: A<Char> = [P()]) {}

fun test() {
    val x: A<String> = []
    val y: A<String> = [P()]

    val z: A<Char> = []
    val t: A<Char> = [P()]
    var mutable: A<Char> = A<Char>()
    mutable = [P()]
    val wrapped: A<Char> = ([P()])
}
"#;
    use krusty::diag::{DiagSink, DiagnosticNames, Severity};
    use krusty::kotlin_version::KotlinVersion;

    let carets = |report: &str| {
        report
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && line.bytes().all(|byte| byte == b'^'))
            .map(str::len)
            .collect::<Vec<_>>()
    };
    let work = common::scratch_dir().expect("create collection literal initializer fixture");
    let file = work.join("Initializer.kt");
    std::fs::write(&file, source).expect("write collection literal initializer fixture");
    let args = [
        file.to_string_lossy().into_owned(),
        "-d".into(),
        work.join("classes").to_string_lossy().into_owned(),
        LANGUAGE.to_owned(),
        "-nowarn".into(),
    ];
    // Exercise both profiles even while CI's active Kotlin matrix contains only 2.4.21.
    for (release, expected_widths) in [
        (KotlinVersion::V2_4_21, [1; 6]),
        (KotlinVersion::V2_5_0, [5, 5, 2, 5, 5, 1]),
    ] {
        let version = release.to_string();
        let lib = common::kotlinc_server::kotlinc_lib_for_release(&version)
            .expect("pinned Kotlin compiler");
        let (reference_code, reference) = common::byte_dump::with_recorded_diagnostics(|| {
            common::kotlinc_server::kotlinc_compile_for_release(&version, &args)
                .expect("pinned Kotlin reference diagnostics")
        });
        assert_eq!(reference_code, 1, "{release}: {reference}");
        let mut features = krusty::features::LangFeatures::for_release_default(release);
        features.apply_directive("+CollectionLiterals");
        let mut diagnostics = DiagSink::new();
        diagnostics.diags = common::front_end_diagnostic_records_with_features_for(
            krusty::compilation_target::CompilationTarget::Jvm,
            source,
            &[lib.join("kotlin-stdlib.jar")],
            Some(common::jdk_modules().as_path()),
            &features,
        );
        diagnostics
            .diags
            .retain(|diagnostic| diagnostic.severity == Severity::Error);
        let actual = diagnostics.render_all(&[("Initializer.kt", source)], DiagnosticNames::Hidden);
        assert_eq!(
            common::compiler_errors(&actual),
            common::compiler_errors(&reference),
            "{release}: collection literal diagnostics"
        );
        assert_eq!(carets(&reference), expected_widths, "{release}");
        assert_eq!(carets(&actual), expected_widths, "{release}");
    }
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_selected_reified_factory_still_rejects_a_non_reified_type_argument() {
    assert_same(
        "reified-factory",
        "class Items<T> {\n\
         \x20   companion object {\n\
         \x20       inline operator fun <reified T> of(vararg xs: T): Items<T> = Items()\n\
         \x20   }\n\
         }\n\
         fun <T> wrap(x: T): Items<T> = [x]\n",
        1,
    );
}
