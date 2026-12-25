//! An `actual` declaration with no `expect` to actualize.
//!
//! `actual` promises that some `expect` header exists to be filled; with nothing to fill it, the
//! modifier is meaningless and the reference compiler rejects the declaration. krusty accepted it
//! and emitted.
//!
//! The message names the declaration the way the reference compiler's own declaration renderer
//! does, which is the whole substance of the feature — so these tests are DIFFERENTIAL. They put
//! the same source through kotlinc and through krusty and compare the two reports, rather than
//! against a transcription of one: a transcription is exactly what a rendering this detailed gets
//! wrong (measuring one shape by hand already produced `vararged(vararg xs: Int): Int` for a
//! function returning `Unit`).

use super::common;
use common::Reported;

/// The sentence this check emits. It is never used to SELECT report lines — the ledgers below are
/// complete — only to state that a fixture the check must stay silent about produced none.
/// The files one differential compiles, and the extra reference-compiler arguments a split source
/// set needs.
struct Args<'a> {
    sources: &'a [std::path::PathBuf],
    reference: &'a [&'a str],
    /// Whether both compilers are told this is a multiplatform project. `false` is a differential
    /// of its own: `expect`/`actual` outside one is rejected at the modifier by both compilers,
    /// and this check must not pile a second sentence on top of that.
    multiplatform: bool,
    /// Whether both compilers render each diagnostic's factory name (`[NAME] message`).
    render_names: bool,
    /// Extra arguments for krusty alone, where it spells a setting differently from kotlinc.
    krusty: &'a [&'a str],
}

/// Run both compilers over the files already written into `dir` and return both complete ledgers.
fn both_reports(
    dir: &std::path::Path,
    stem: &str,
    args: Args<'_>,
) -> (Vec<Reported>, Vec<Reported>) {
    let reference_out = dir.join(format!("{stem}-reference"));
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let mut reference_args: Vec<String> = args
        .multiplatform
        .then(|| "-Xmulti-platform".to_string())
        .into_iter()
        .collect();
    reference_args.extend(
        args.reference
            .iter()
            .map(|argument| (*argument).to_string()),
    );
    if args.render_names {
        reference_args.push("-Xrender-internal-diagnostic-names".to_string());
    }
    reference_args.extend([
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
    ]);
    reference_args.extend(
        args.sources
            .iter()
            .map(|source| source.to_string_lossy().into_owned()),
    );
    let (status, reference) =
        common::kotlinc_compile(&reference_args).expect("reference kotlinc available");

    let out = std::process::Command::new(common::krusty_binary())
        .args(
            args.multiplatform
                .then_some("-XXLanguage:+MultiPlatformProjects")
                .into_iter()
                .chain(
                    args.render_names
                        .then_some("-Xrender-internal-diagnostic-names"),
                )
                .chain(args.krusty.iter().copied())
                .chain(["-no-stdlib", "-cp"]),
        )
        .arg(common::stdlib_jar())
        .arg("-d")
        .arg(dir.join(format!("{stem}-krusty")))
        .args(args.sources)
        .output()
        .expect("run krusty");
    let mut krusty = String::from_utf8_lossy(&out.stdout).into_owned();
    krusty.push_str(&String::from_utf8_lossy(&out.stderr));
    // The two compilers must agree on whether the source is REJECTED, not only on what they
    // printed. A krusty run that died before reaching the check, or a fixture that stopped
    // provoking anything, otherwise compares two empty ledgers and passes.
    assert_eq!(
        status != 0,
        !out.status.success(),
        "the compilers disagree on whether this source is rejected\nreference:\n{reference}\nkrusty:\n{krusty}"
    );

    (complete(&reference), complete(&krusty))
}

/// The ledger of `report` with each message in full. `common::reported` keeps only an error's
/// first line; this diagnostic's substance is the listing under it, so the lines that follow an
/// error up to the next report line are part of its message. The reference compiler's echo of the
/// source line and its caret marker are rendering, not message, and are dropped.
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

/// Compile one single-file `source` with both compilers and return both complete ledgers.
fn both(source: &str, stem: &str) -> (Vec<Reported>, Vec<Reported>) {
    let dir = common::scratch_dir().expect("scratch dir");
    let file = dir.join(format!("{stem}.kt"));
    std::fs::write(&file, source).expect("write the fixture");
    both_reports(
        &dir,
        stem,
        Args {
            sources: std::slice::from_ref(&file),
            reference: &[],
            multiplatform: true,
            render_names: false,
            krusty: &[],
        },
    )
}

/// Compile a SPLIT source set — a common fragment and a platform one — with both compilers.
///
/// The reference compiler rejects an `expect` and its `actual` in the same module before it reaches
/// any of the questions here, so a single-file fixture can only ever measure the unmatched half.
/// `-Xcommon-sources` is how kotlinc is told which of the files it is compiling are the common
/// fragment; `-Xexpect-actual-classes` silences its beta warning for classifiers.
fn both_split(
    stem: &str,
    common: &[(&str, &str)],
    platform: &[(&str, &str)],
) -> (Vec<Reported>, Vec<Reported>) {
    split_reports(stem, common, platform)
}

fn split_reports(
    stem: &str,
    common: &[(&str, &str)],
    platform: &[(&str, &str)],
) -> (Vec<Reported>, Vec<Reported>) {
    let dir = common::scratch_dir().expect("scratch dir");
    let write = |files: &[(&str, &str)]| {
        files
            .iter()
            .map(|(name, source)| {
                let path = dir.join(name);
                std::fs::write(&path, source).expect("write a fragment");
                path
            })
            .collect::<Vec<_>>()
    };
    let common_paths = write(common);
    let mut sources = common_paths.clone();
    sources.extend(write(platform));
    let common_sources = format!(
        "-Xcommon-sources={}",
        common_paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(",")
    );
    both_reports(
        &dir,
        stem,
        Args {
            sources: &sources,
            reference: &["-Xexpect-actual-classes", &common_sources],
            multiplatform: true,
            render_names: false,
            krusty: &[],
        },
    )
}

/// Assert the selected reference compiler reports exactly `count` entries.
fn assert_recorded_reference(reference: Vec<String>, count: usize, what: &str) {
    assert_eq!(reference.len(), count, "{what}: {reference:#?}");
}

/// Assert that krusty's report is exactly the reference compiler's.
fn assert_identical(source: &str, stem: &str) {
    let (reference, krusty) = both(source, stem);
    assert!(
        !reference.is_empty(),
        "the fixture must make the reference compiler report something"
    );
    assert_eq!(
        krusty, reference,
        "krusty's report must be the reference compiler's, line, column and rendering"
    );
}

/// Callables: the visibility and modality slots, `suspend`/`inline`, type parameters with and
/// without a declared bound, an extension receiver, `vararg`, a default (rendered as the literal
/// `...`), a nullable type, a function type, and an INFERRED return — the one a rendering from
/// syntax alone cannot produce.
#[test]
fn a_callable_is_rendered_as_the_reference_compiler_renders_it() {
    assert_identical(
        "package plib\n\
         \n\
         class Parcel<T>\n\
         \n\
         actual fun simple(): Int = 1\n\
         actual fun inferred() = 1\n\
         actual fun unitRet() { }\n\
         actual fun nullableRet(): String? = null\n\
         actual fun vararged(vararg xs: Int) { }\n\
         actual fun defaulted(a: Int = 1) { }\n\
         actual fun <T> generic(t: T): T = t\n\
         actual fun <T : Parcel<T>> bounded(t: T): T = t\n\
         actual fun Parcel<Int>.receiver(): Int = 1\n\
         actual fun functionParam(f: (Int) -> String): Int = 1\n\
         actual suspend fun susp(): Int = 1\n\
         actual inline fun inl(): Int = 1\n\
         internal actual fun internalFun(): Int = 1\n\
         private actual fun privateFun(): Int = 1\n\
         actual fun manyParams(a: Int, b: String?, c: Parcel<Int>, vararg rest: Long): Int = 1\n",
        "Callables",
    );
}

/// The same renderings over STDLIB classifiers, as a named integration case.
///
/// The mechanism cases above deliberately use a fixture-owned `Parcel<T>`: a stdlib classifier can
/// agree through builtin type handling rather than through the declaration renderer under test, so
/// it proves parity for those declarations and not that the renderer is general. This is where
/// that parity is measured, and it is not where a rendering rule is established.
#[test]
fn stdlib_shaped_declarations_render_the_same_way() {
    assert_identical(
        "package plib\n\
         \n\
         actual fun <T : Comparable<T>> bounded(t: T): T = t\n\
         actual fun Int.receiver(): Int = this\n\
         actual fun listParam(c: List<Int>): Int = 1\n\
         actual val <T> List<T>.ext: Int get() = 1\n\
         actual typealias GenericAlias<T> = Array<T>\n",
        "Stdlib",
    );
}

/// The modifier words between `actual` and `fun`, and their measured ORDER — `external` before
/// `override`, `inline` before `operator`, `infix` and `suspend`. Each was rendered wrong first:
/// the modifiers were simply missing, and a source with `actual operator fun` read as though it
/// had not been written.
#[test]
fn a_callable_renders_every_modifier_it_wrote_in_order() {
    assert_identical(
        "package plib\n\
         \n\
         actual external fun ext(): Int\n\
         actual operator fun Int.unaryMinus(): Int = 1\n\
         actual infix fun Int.to2(other: Int): Int = other\n\
         actual tailrec fun loop(n: Int): Int = if (n == 0) 0 else loop(n - 1)\n\
         actual inline infix fun Int.both(other: Int): Int = other\n\
         actual inline suspend fun sus(f: () -> Int): Int = f()\n\
         actual inline operator fun Int.times(other: Int): Int = other\n",
        "Modifiers",
    );
}

/// Properties: `val` and `var`, a function type, and an extension property whose type parameters
/// precede its receiver.
#[test]
fn a_property_is_rendered_as_the_reference_compiler_renders_it() {
    assert_identical(
        "package plib\n\
         \n\
         class Parcel<T>\n\
         \n\
         actual val prop: Int = 2\n\
         actual var mutable: String = \"\"\n\
         actual val lambdaProp: (Int) -> Unit = {}\n\
         actual val <T> Parcel<T>.ext: Int get() = 1\n\
         internal actual val internalProp: Int = 3\n\
         actual const val constant: Int = 4\n\
         actual lateinit var late: String\n",
        "Properties",
    );
}

/// Classifiers: every kind and modality, the modifier words between `actual` and the kind keyword,
/// and the supertype the reference compiler always prints — including the one Kotlin supplies
/// (`Any`, `Enum<…>`, `Annotation`) and a supertype reached through a typealias.
#[test]
fn a_classifier_is_rendered_as_the_reference_compiler_renders_it() {
    assert_identical(
        "package plib\n\
         \n\
         interface I\n\
         interface J\n\
         interface Consumer<T>\n\
         open class Base\n\
         open class GBase<T>\n\
         typealias AliasBase = Base\n\
         \n\
         actual class Cls\n\
         actual class Generic<T>\n\
         actual class BoundedParams<T : Base, U>\n\
         actual object Obj\n\
         actual interface Iface\n\
         actual sealed interface SealedIface\n\
         actual fun interface FunIface { fun call(): Int }\n\
         actual open class Op\n\
         actual abstract class Ab\n\
         actual sealed class Se\n\
         actual data class Data(val x: Int)\n\
         @JvmInline actual value class Wrapped(val x: Int)\n\
         actual enum class Colors { A }\n\
         actual annotation class Anno\n\
         actual class OnlyIface : I\n\
         actual class TwoIfaces : I, J\n\
         actual class BaseAndIface : Base(), I\n\
         actual class GenericBase : GBase<String>()\n\
         actual class ViaAlias : AliasBase()\n\
         actual object ObjWithSuper : Base(), I\n",
        "Classifiers",
    );
}

/// A `typealias` is how an `expect class` is actualized, so it carries `actual` and renders its
/// own way — with the alias's own type parameters and its resolved target, including a function
/// type.
#[test]
fn a_type_alias_is_rendered_as_the_reference_compiler_renders_it() {
    assert_identical(
        "package plib\n\
         \n\
         class Parcel<T>\n\
         \n\
         actual typealias Alias = String\n\
         actual typealias GenericAlias<T> = Parcel<T>\n\
         actual typealias ConcreteAlias = Parcel<String>\n\
         actual typealias ReorderedAlias<A, B> = Pair<B, A>\n\
         actual typealias FunAlias = (Int) -> String\n",
        "Aliases",
    );
}

/// A MATCHED `actual` is silent, and so is every ordinary declaration beside it — the check must
/// not cost a correct multiplatform module a diagnostic.
///
/// This is the one case that cannot be differential, and the reason is a deliberate model
/// difference rather than a defect: the reference compiler rejects an `expect` and its `actual` in
/// the SAME module (`expect and corresponding actual are declared in the same module`), so it
/// reports all four of these as unmatched. krusty compiles a platform module and its `dependsOn`
/// chain as ONE source set where a pair in one
/// file is exactly how a matched pair looks. Only krusty's side is asserted here.
#[test]
fn a_matched_actual_is_silent() {
    let (reference, krusty) = both_split(
        "Matched",
        &[(
            "MatchedCommon.kt",
            "package plib\n\
             \n\
             expect fun helper(): Int\n\
             expect class Holder\n\
             expect val prop: Int\n\
             expect class Aliased\n",
        )],
        &[(
            "MatchedPlatform.kt",
            "package plib\n\
             \n\
             actual fun helper(): Int = 1\n\
             actual class Holder\n\
             actual val prop: Int = 2\n\
             actual typealias Aliased = String\n\
             \n\
             fun ordinary(): Int = helper()\n",
        )],
    );
    assert!(
        reference.is_empty(),
        "the fixture must be a source the reference compiler ACCEPTS: {reference:?}"
    );
    assert!(
        krusty.is_empty(),
        "a fun, a class, a val and a typealias all actualize something: {krusty:?}"
    );
}

/// An `actual` whose types reach its `expect` only THROUGH an `actual typealias` is matched.
///
/// This is why the name/arity key cannot be the authority: `expect val S.tag: S` and
/// `actual val String.tag: String` key differently on their receiver, and only actualization's own
/// shape matcher — which follows the `actual typealias S = String` — pairs them. Reporting these
/// was a real regression caught by the harness, not a hypothetical.
#[test]
fn an_actual_matched_through_an_alias_is_silent() {
    // `stray` actualizes nothing, so the ledger this compares is NOT empty: the alias-matched
    // declarations are shown to be silent by their ABSENCE from a complete report that names
    // something else, rather than by a report that could be empty because nothing ran.
    let (reference, krusty) = both_split(
        "AliasMatched",
        &[(
            "AliasMatchedCommon.kt",
            "package plib\n\
             \n\
             expect class S\n\
             expect fun f(value: S): S\n\
             expect val S.tag: S\n",
        )],
        &[(
            "AliasMatchedPlatform.kt",
            "package plib\n\
             \n\
             actual fun f(value: String): String = value\n\
             actual val String.tag: String get() = this\n\
             actual typealias S = String\n\
             actual fun stray(): Int = 1\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        1,
        "only the unmatched declaration is reported",
    );
}

/// An `actual` in a file whose `expect` lives in ANOTHER file of the same source set is matched:
/// the question is about the source set, not about one file.
///
/// `stray` actualizes nothing, so the complete ledger this compares is not empty and `helper`'s
/// silence is its absence from a report that names something else.
#[test]
fn the_expect_may_live_in_another_file() {
    let (reference, krusty) = both_split(
        "CrossFileMatch",
        &[(
            "CrossFileMatchCommon.kt",
            "package plib\n\nexpect fun helper(): Int\n",
        )],
        &[(
            "CrossFileMatchPlatform.kt",
            "package plib\n\nactual fun helper(): Int = 1\n\nactual fun stray(): Int = 2\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        1,
        "only the unmatched declaration is reported",
    );
}

/// Without the multiplatform feature the modifier is rejected outright, and this check does not
/// pile a second sentence on top of that one.
///
/// A differential like every other case here: the reference compiler is run without
/// `-Xmulti-platform` too, so what it reports for the same source is the expectation, and the
/// comparison is each compiler's COMPLETE ledger rather than a probe for one sentence's absence.
#[test]
fn the_check_needs_the_multiplatform_feature() {
    let dir = common::scratch_dir().expect("scratch dir");
    let file = dir.join("UngatedActual.kt");
    std::fs::write(&file, "package plib\n\nactual fun helper(): Int = 1\n")
        .expect("write the fixture");
    let (reference, krusty) = both_reports(
        &dir,
        "UngatedActual",
        Args {
            sources: std::slice::from_ref(&file),
            reference: &[],
            multiplatform: false,
            render_names: false,
            krusty: &[],
        },
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_eq!(
        reference
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        vec![
            "UngatedActual.kt:3:1: 'expect' and 'actual' declarations can be used only in multiplatform projects. Learn more about Kotlin Multiplatform: https://kotl.in/multiplatform-setup"
                .to_string(),
        ],
        "the feature gate is the whole report: nothing is added on top of it"
    );
}

/// The MEMBERS of an unmatched `actual` classifier are reported too, each at its own name — a
/// member of a classifier that actualized nothing cannot itself have actualized anything.
///
/// A member's modality is the part that is not `final`: an `override` of an `open` member renders
/// `open`, an interface member renders `abstract` without a body and `open` with one. All measured.
#[test]
fn the_members_of_an_unmatched_actual_classifier_are_reported() {
    assert_identical(
        "package plib\n\
         \n\
         open class Base {\n\
         \x20   open fun inherited(): Int = 0\n\
         \x20   open suspend fun both(): Int = 0\n\
         }\n\
         \n\
         actual class Derived : Base() {\n\
         \x20   fun plain(): Int = 1\n\
         \x20   actual fun marked(): Int = 2\n\
         \x20   actual val markedProp: Int = 3\n\
         \x20   actual var settable: Int = 4\n\
         \x20   actual override fun inherited(): Int = 5\n\
         \x20   actual override suspend fun both(): Int = 6\n\
         \x20   actual operator fun plus(other: Int): Int = 7\n\
         \x20   actual lateinit var late: String\n\
         \x20   internal actual fun internalMember(): Int = 8\n\
         \x20   protected actual fun prot(): Int = 9\n\
         \x20   actual fun <T> generic(t: T): T = t\n\
         }\n\
         \n\
         actual abstract class Abs {\n\
         \x20   actual abstract fun abstractFun(): Int\n\
         }\n\
         \n\
         actual interface Iface {\n\
         \x20   actual val absProp: Int\n\
         \x20   actual fun withDefault(): Int = 1\n\
         }\n\
         \n\
         actual object Singleton {\n\
         \x20   actual fun objFun(): Int = 2\n\
         }\n",
        "MemberShapes",
    );
}

/// Every member shape that is a place the member walk has to GO rather than a rendering it gets
/// wrong: a member extension property, a nested `companion object` (anonymous and named), a member
/// of that companion, a nested class and object, and a CONSTRUCTOR property.
///
/// The receivers and names are fixture-owned (`Tally`, `Holder`, `memberExt`, `companionFun`): a
/// stdlib-shaped receiver such as `Int` risks the rendering passing through a builtin path rather
/// than through the declaration renderer under test, and a stdlib-shaped callable name risks
/// agreeing for a reason that has nothing to do with this check.
#[test]
fn every_nested_and_extension_member_shape_is_reported() {
    assert_identical(
        "package plib\n\
         \n\
         class Tally\n\
         \n\
         actual class Holder {\n\
         \x20   actual val Tally.memberExt: Int get() = 1\n\
         \x20   actual var Tally.settableExt: Int\n\
         \x20       get() = 2\n\
         \x20       set(value) {}\n\
         \x20   actual class Nested\n\
         \x20   actual object Solo\n\
         \x20   actual companion object {\n\
         \x20       actual fun companionFun(): Int = 3\n\
         \x20       actual val companionSlot: Int = 4\n\
         \x20   }\n\
         }\n\
         \n\
         actual class Named {\n\
         \x20   actual companion object Registry {\n\
         \x20       actual fun registered(): Int = 5\n\
         \x20   }\n\
         }\n\
         \n\
         actual class Carried(actual val kept: Int, actual var tally: Tally, plain: Int) {\n\
         \x20   val derived: Int = plain\n\
         }\n\
         \n\
         actual annotation class Anno(actual val x: Int)\n",
        "NestedShapes",
    );
}

/// A SECONDARY constructor and an enum-entry owner's member.
///
/// A constructor writes no name, so the reference compiler underlines the whole declaration — from
/// its first modifier through its delegation — and renders no modality slot, with the declaring
/// classifier standing in for the result type. Its `private` case is measured beside the default
/// one because the visibility slot is the only one it has, and a `vararg` and a default parameter
/// beside them because those are the two facts the resolved shape alone cannot tell.
#[test]
fn a_secondary_constructor_is_reported_at_its_whole_declaration() {
    assert_identical(
        "package plib\n\
         \n\
         class Tally\n\
         \n\
         actual class Owner {\n\
         \x20   actual constructor(one: Tally)\n\
         \x20   actual constructor(one: Tally, two: Int) : this(one)\n\
         \x20   private actual constructor(vararg tallies: Tally, spare: Int = 1) : this(Tally())\n\
         \x20   constructor(unmarked: Int) : this(Tally())\n\
         }\n\
         \n\
         actual enum class Palette {\n\
         \x20   RUBY;\n\
         \x20   actual fun shade(): Int = 1\n\
         }\n",
        "Constructors",
    );
}

/// Two member overloads that TIE on name and arity, differing only in their parameter types.
///
/// This is the shape a name/arity lookup cannot answer: it finds two candidates for one source
/// declaration and can only guess or drop both. Each member is selected by its own stable
/// declaration identity, so both render — with their own parameter types — and the comparison is
/// the complete ordered sequence rather than a count.
#[test]
fn overloads_that_tie_on_name_and_arity_each_render_their_own_types() {
    assert_identical(
        "package plib\n\
         \n\
         class Tally\n\
         class Ledger\n\
         \n\
         actual class Holder {\n\
         \x20   actual fun absorb(one: Tally): Int = 1\n\
         \x20   actual fun absorb(one: Ledger): Int = 2\n\
         \x20   actual fun absorb(one: Tally, two: Ledger): Int = 3\n\
         \x20   actual fun absorb(one: Ledger, two: Tally): Int = 4\n\
         }\n",
        "TiedOverloads",
    );
}

/// An unmarked member of an unmatched `actual` classifier stays silent: the diagnostic is about the
/// modifier, not about the classifier's contents.
#[test]
fn an_unmarked_member_is_silent_among_marked_ones() {
    let (reference, krusty) = both(
        "package plib\n\
         \n\
         actual class Owner(val plainParam: Int, actual val markedParam: Int) {\n\
         \x20   fun plain(): Int = 1\n\
         \x20   val plainProp: Int = 2\n\
         \x20   class PlainNested\n\
         \x20   companion object {\n\
         \x20       fun plainCompanionFun(): Int = 3\n\
         \x20   }\n\
         }\n",
        "UnmarkedAmong",
    );
    assert_eq!(
        reference
            .iter()
            .map(|entry| format!("{}:{}", entry.line, entry.column))
            .collect::<Vec<_>>(),
        ["3:14", "3:52"],
        "only the classifier and the one marked constructor property: {reference:?}"
    );
    assert_eq!(krusty, reference, "and krusty agrees, in order");
}

/// The file a member diagnostic belongs to is the file that DECLARES it.
///
/// A single-file fixture cannot catch a member inheriting whichever file the previous phase left
/// current, because there is only one file to inherit. Here the unmatched `actual` classifier is
/// the FIRST of three compiled files, with another file's declarations reported after it, so a
/// member that took the active file rather than its own would name the wrong source — and the
/// comparison is each report's complete ordered sequence of file, line, column and message.
#[test]
fn a_member_names_its_own_file_when_several_are_compiled() {
    let dir = common::scratch_dir().expect("scratch dir");
    let first = dir.join("First.kt");
    let middle = dir.join("Middle.kt");
    let last = dir.join("Last.kt");
    std::fs::write(
        &first,
        "package plib\n\
         \n\
         class Tally\n\
         \n\
         actual class Holder {\n\
         \x20   actual fun held(): Int = 1\n\
         \x20   actual val Tally.tallied: Int get() = 2\n\
         }\n",
    )
    .expect("write the first file");
    std::fs::write(&middle, "package plib\n\nfun ordinary(): Int = 3\n")
        .expect("write the middle file");
    std::fs::write(
        &last,
        "package plib\n\
         \n\
         actual class Trailing {\n\
         \x20   actual fun trailed(): Int = 4\n\
         }\n",
    )
    .expect("write the last file");

    let reference_out = dir.join("multi-reference");
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let (_, reference) = common::kotlinc_compile(&[
        "-Xmulti-platform".to_string(),
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        first.to_string_lossy().into_owned(),
        middle.to_string_lossy().into_owned(),
        last.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc available");

    let out = std::process::Command::new(common::krusty_binary())
        .args(["-XXLanguage:+MultiPlatformProjects", "-no-stdlib", "-cp"])
        .arg(common::stdlib_jar())
        .arg("-d")
        .arg(dir.join("multi-krusty"))
        .arg(&first)
        .arg(&middle)
        .arg(&last)
        .output()
        .expect("run krusty");
    let mut krusty = String::from_utf8_lossy(&out.stdout).into_owned();
    krusty.push_str(&String::from_utf8_lossy(&out.stderr));

    // Each report's own complete sequence, file included — the coordinate a single-file fixture
    // cannot state.
    let ledger = common::ledger;
    let reference = ledger(&reference);
    assert_recorded_reference(
        reference.clone(),
        5,
        "the reference compiler's whole ledger across the three files",
    );
    assert_eq!(ledger(&krusty), reference, "and krusty's is the same one");
}

/// A member that actualizes nothing under an owner that DID actualize.
///
/// The owner's outcome is not the member's: `kept` fills the `expect` member and is silent, while
/// `extra` beside it fills nothing and is reported. This needs a real `expect`/`actual` split,
/// because the reference compiler rejects an `expect` and its `actual` in the same module outright
/// and never reaches the question — so the header goes through `-Xcommon-sources`, which is how
/// kotlinc is told that one of the files it is compiling is the common fragment.
#[test]
fn a_member_that_actualizes_nothing_under_a_matched_owner_is_reported() {
    let dir = common::scratch_dir().expect("scratch dir");
    let header = dir.join("CommonHeader.kt");
    let platform = dir.join("PlatformBody.kt");
    std::fs::write(
        &header,
        "package plib\n\
         \n\
         expect class Holder {\n\
         \x20   fun kept(): Int\n\
         }\n",
    )
    .expect("write the common header");
    std::fs::write(
        &platform,
        "package plib\n\
         \n\
         actual class Holder {\n\
         \x20   actual fun kept(): Int = 1\n\
         \x20   actual fun extra(): Int = 2\n\
         \x20   actual val spare: Int = 3\n\
         }\n",
    )
    .expect("write the platform body");

    let reference_out = dir.join("split-reference");
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let (_, reference) = common::kotlinc_compile(&[
        "-Xmulti-platform".to_string(),
        "-Xexpect-actual-classes".to_string(),
        format!("-Xcommon-sources={}", header.to_string_lossy()),
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        header.to_string_lossy().into_owned(),
        platform.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc available");

    let out = std::process::Command::new(common::krusty_binary())
        .args(["-XXLanguage:+MultiPlatformProjects", "-no-stdlib", "-cp"])
        .arg(common::stdlib_jar())
        .arg("-d")
        .arg(dir.join("split-krusty"))
        .arg(&header)
        .arg(&platform)
        .output()
        .expect("run krusty");
    let mut krusty = String::from_utf8_lossy(&out.stdout).into_owned();
    krusty.push_str(&String::from_utf8_lossy(&out.stderr));

    let reference = common::reported(&reference);
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        2,
        "the owner and the member it does actualize are both silent; the other two are not",
    );
    assert_eq!(
        common::reported(&krusty),
        reference,
        "and krusty's whole report is the same one"
    );
}

/// A declaration with CONTEXT PARAMETERS renders them, ahead of everything else it says.
///
/// The names are the declaration's own and the types are the resolved ones, so this is the same
/// hybrid every other rendering here is — and the group is printed before the visibility slot,
/// which is the one position no other modifier occupies. A property with context parameters used
/// to be passed over entirely rather than rendered.
#[test]
fn context_parameters_are_rendered_before_the_visibility() {
    assert_identical(
        "package plib\n\
         \n\
         class Tally\n\
         class Ledger\n\
         \n\
         context(tally: Tally)\n\
         actual val slotted: Int get() = 1\n\
         \n\
         context(tally: Tally, ledger: Ledger)\n\
         actual var counted: Int\n\
         \x20   get() = 2\n\
         \x20   set(value) {}\n\
         \n\
         context(tally: Tally)\n\
         actual fun folded(): Int = 3\n\
         \n\
         context(tally: Tally, ledger: Ledger)\n\
         actual fun weighed(spare: Int): Int = spare\n",
        "ContextParameters",
    );
}

/// Members that TIE on actualization's coarse child key still pair, so neither is reported.
///
/// Actualization keys a matched classifier's children by kind, name, receiver and arity, which two
/// overloads differing only in a parameter's TYPE share. Giving up on that tie left BOTH unpaired,
/// and reporting a member by its own outcome then named two members that had actualized perfectly
/// well — `extensionMember`, `extensionFunctionInDelegatedSam`,
/// `delegationToExpectInterface_withNewMembersSameName` and `overloadAlias3-3` in the box corpus.
/// The same parameter-shape comparison the top-level matcher already makes breaks the tie.
///
/// A member EXTENSION function is here for a second reason: it lives in its own receiver-keyed
/// table, so looking for it among the ordinary methods found no resolved signature at all.
#[test]
fn members_that_tie_on_the_child_key_still_actualize() {
    let dir = common::scratch_dir().expect("scratch dir");
    let header = dir.join("TiedHeader.kt");
    let platform = dir.join("TiedBody.kt");
    std::fs::write(
        &header,
        "package plib\n\
         \n\
         class Tally\n\
         class Ledger\n\
         \n\
         expect class Holder {\n\
         \x20   fun absorb(one: Tally): Int\n\
         \x20   fun absorb(one: Ledger): Int\n\
         \x20   fun Tally.counted(): Int\n\
         \x20   val Tally.tallied: Int\n\
         }\n",
    )
    .expect("write the common header");
    std::fs::write(
        &platform,
        "package plib\n\
         \n\
         actual class Holder {\n\
         \x20   actual fun absorb(one: Tally): Int = 1\n\
         \x20   actual fun absorb(one: Ledger): Int = 2\n\
         \x20   actual fun Tally.counted(): Int = 3\n\
         \x20   actual val Tally.tallied: Int get() = 4\n\
         }\n",
    )
    .expect("write the platform body");

    let reference_out = dir.join("tied-reference");
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let (_, reference) = common::kotlinc_compile(&[
        "-Xmulti-platform".to_string(),
        "-Xexpect-actual-classes".to_string(),
        format!("-Xcommon-sources={}", header.to_string_lossy()),
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        header.to_string_lossy().into_owned(),
        platform.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc available");

    let out = std::process::Command::new(common::krusty_binary())
        .args(["-XXLanguage:+MultiPlatformProjects", "-no-stdlib", "-cp"])
        .arg(common::stdlib_jar())
        .arg("-d")
        .arg(dir.join("tied-krusty"))
        .arg(&header)
        .arg(&platform)
        .output()
        .expect("run krusty");
    let mut krusty = String::from_utf8_lossy(&out.stdout).into_owned();
    krusty.push_str(&String::from_utf8_lossy(&out.stderr));

    assert_eq!(
        common::reported(&reference),
        vec![],
        "every member actualizes one of the expect members"
    );
    assert_eq!(
        common::reported(&krusty),
        vec![],
        "and krusty agrees — a tie on the child key is broken, not abandoned"
    );
    // A dropped diagnostic would also produce an empty report, so the fixture's own health is
    // stated: krusty compiled it, rather than failing before the check could run.
    assert!(
        !krusty.contains("internal error"),
        "no member is left without a resolved record:\n{krusty}"
    );
}

/// A plain declaration of the same shape does NOT actualize an `expect`.
///
/// Actualization used to accept every non-`expect` declaration as a candidate implementation,
/// because compact headers carried no record of the modifier. A declaration that happens to have
/// the `expect`'s package, kind, name, receiver and arity then filled it — which silences the
/// unmatched-`expect` error, excludes the `expect` subtree from the module and hands the
/// declaration the `expect`'s defaults, all from a coincidence.
#[test]
fn an_ordinary_declaration_of_the_same_shape_does_not_actualize() {
    let (reference, krusty) = both_split(
        "PlainShape",
        &[(
            "PlainShapeCommon.kt",
            "package plib\n\
             \n\
             expect fun paired(value: Int): Int\n\
             expect class Held\n",
        )],
        &[(
            "PlainShapePlatform.kt",
            "package plib\n\
             \n\
             fun paired(value: Int): Int = value\n\
             class Held\n",
        )],
    );
    assert!(
        !reference.is_empty(),
        "the reference compiler must reject an `expect` nothing actualizes"
    );
    assert_eq!(
        krusty, reference,
        "krusty's complete ledger must be the reference compiler's"
    );
}

/// The same classifier written two ways — imported in one fragment, fully qualified in the other —
/// is ONE classifier, and the pair matches.
///
/// A comparison of the two declarations' unresolved type PATHS sees `Tally` against
/// `plib.model.Tally` and refuses them.
#[test]
fn an_imported_and_a_qualified_spelling_of_one_classifier_match() {
    let (reference, krusty) = both_split(
        "SpellingMatch",
        &[
            (
                "SpellingMatchModel.kt",
                "package plib.model\n\nclass Tally\n",
            ),
            (
                "SpellingMatchCommon.kt",
                "package plib\n\
                 \n\
                 expect fun takes(value: plib.model.Tally): Int\n",
            ),
        ],
        &[(
            "SpellingMatchPlatform.kt",
            "package plib\n\
             \n\
             import plib.model.Tally\n\
             \n\
             actual fun takes(value: Tally): Int = 1\n",
        )],
    );
    assert!(
        reference.is_empty(),
        "the reference compiler accepts the pair: {reference:?}"
    );
    assert!(
        krusty.is_empty(),
        "and so must krusty, rather than reporting the `actual`: {krusty:?}"
    );
}

/// Two classifiers with the same SIMPLE name in different packages are two classifiers, and the
/// pair does not match.
///
/// This is the other half of the spelling question: a comparison that resolves nothing sees
/// `Tally` against `Tally` and pairs declarations that have nothing to do with each other.
#[test]
fn identical_simple_names_from_different_packages_do_not_match() {
    let (reference, krusty) = both_split(
        "SpellingClash",
        &[
            ("SpellingClashLeft.kt", "package plib.left\n\nclass Tally\n"),
            (
                "SpellingClashRight.kt",
                "package plib.right\n\nclass Tally\n",
            ),
            (
                "SpellingClashCommon.kt",
                "package plib\n\
                 \n\
                 import plib.left.Tally\n\
                 \n\
                 expect fun takes(value: Tally): Int\n",
            ),
        ],
        &[(
            "SpellingClashPlatform.kt",
            "package plib\n\
             \n\
             import plib.right.Tally\n\
             \n\
             actual fun takes(value: Tally): Int = 1\n",
        )],
    );
    assert!(
        !reference.is_empty(),
        "the reference compiler must refuse the pair"
    );
    assert_eq!(
        krusty, reference,
        "krusty's complete ledger must be the reference compiler's"
    );
}

/// An import ALIAS renames a classifier; it does not rename the classifier's identity.
///
/// The scope this matcher resolves in is the one the parser published, aliases included, so
/// `import plib.model.Tally as Ledger` puts `plib.model.Tally` under the name `Ledger` and the two
/// sides pair. Reading the last segment of the import path as the name it brings into scope — a
/// second scope rebuilt from the types a file mentions could do nothing else — left `Ledger`
/// unresolved and paired it with nothing.
#[test]
fn an_import_alias_names_the_classifier_it_renames() {
    let (reference, krusty) = both_split(
        "ImportAlias",
        &[
            ("ImportAliasModel.kt", "package plib.model\n\nclass Tally\n"),
            (
                "ImportAliasCommon.kt",
                "package plib\n\
                 \n\
                 import plib.model.Tally\n\
                 \n\
                 expect fun takes(value: Tally): Int\n",
            ),
        ],
        &[(
            "ImportAliasPlatform.kt",
            "package plib\n\
             \n\
             import plib.model.Tally as Ledger\n\
             \n\
             actual fun takes(value: Ledger): Int = 1\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_eq!(
        reference
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        Vec::<String>::new(),
        "one classifier under two names is one classifier, so the pair matches in silence"
    );
}

/// A WILDCARD import supplies a classifier the file names without qualifying it.
#[test]
fn a_star_import_supplies_the_classifier_it_brings_into_scope() {
    let (reference, krusty) = both_split(
        "StarImport",
        &[
            ("StarImportModel.kt", "package plib.model\n\nclass Tally\n"),
            (
                "StarImportCommon.kt",
                "package plib\n\
                 \n\
                 import plib.model.Tally\n\
                 \n\
                 expect fun takes(value: Tally): Int\n",
            ),
        ],
        &[(
            "StarImportPlatform.kt",
            "package plib\n\
             \n\
             import plib.model.*\n\
             \n\
             actual fun takes(value: Tally): Int = 1\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_eq!(
        reference
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        Vec::<String>::new(),
        "the wildcard says which classifier `Tally` is, so the pair matches"
    );
}

/// A wildcard import brings in ANOTHER package's classifier of the same simple name, and the pair
/// must not match.
///
/// This is the wildcard half of the spelling question. A matcher that resolves nothing sees
/// `Tally` against `Tally` and pairs two declarations that name different classifiers; one that
/// reads only explicit imports sees the common file's `plib.left.Tally` against a bare `Tally` on
/// the platform side and pairs them just as wrongly. Only reading the WILDCARD says the platform
/// declaration means `plib.right.Tally`.
#[test]
fn a_star_imported_classifier_of_another_package_does_not_pair() {
    let (reference, krusty) = both_split(
        "StarImportClash",
        &[
            (
                "StarImportClashLeft.kt",
                "package plib.left\n\nclass Tally\n",
            ),
            (
                "StarImportClashRight.kt",
                "package plib.right\n\nclass Tally\n",
            ),
            (
                "StarImportClashCommon.kt",
                "package plib\n\
                 \n\
                 import plib.left.Tally\n\
                 \n\
                 expect fun takes(value: Tally): Int\n",
            ),
        ],
        &[(
            "StarImportClashPlatform.kt",
            "package plib\n\
             \n\
             import plib.right.*\n\
             \n\
             actual fun takes(value: Tally): Int = 1\n",
        )],
    );
    assert!(
        !reference.is_empty(),
        "the reference compiler must refuse the pair"
    );
    assert_eq!(
        krusty, reference,
        "krusty's complete ledger must be the reference compiler's"
    );
}

/// A member EXTENSION whose receiver is the member's OWN type parameter still pairs.
///
/// `val <S> S.kept: S` declares an `S` that shadows its owner's, so the receiver names no
/// classifier at all — its identity is positional within the declaration. Refusing to key such a
/// member left the `expect` and an `actual` written exactly like it pairing with nothing, and the
/// implementation reported as actualizing nothing; box
/// `multiplatform/k2/basic/expectActualFakeOverridesWithTypeParameters.kt` caught it.
///
/// `stray` actualizes nothing, so the complete ledger this compares is not empty and `kept`'s
/// silence is its absence from a report that names something else.
#[test]
fn a_member_extension_on_its_own_type_parameter_matches() {
    let (reference, krusty) = both_split(
        "OwnTypeParameterReceiver",
        &[(
            "OwnTypeParameterReceiverCommon.kt",
            "package plib\n\
             \n\
             expect class Holder<S> {\n\
             \x20   val <S> S.kept: S\n\
             }\n",
        )],
        &[(
            "OwnTypeParameterReceiverPlatform.kt",
            "package plib\n\
             \n\
             actual class Holder<S> {\n\
             \x20   actual val <S> S.kept: S get() = this\n\
             \x20   actual val <S> S.stray: S get() = this\n\
             }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        !reference.is_empty(),
        "the fixture must make the reference compiler report something"
    );
}

/// A member extension on the OWNER's type parameter is the same category as one on its own.
///
/// `val O.kept: Int` names a type parameter the classifier declares. No scope binds it to a
/// classifier either, so it keys the same way — but through the enclosing half of the positional
/// map rather than the declaration's own.
#[test]
fn a_member_extension_on_its_owners_type_parameter_matches() {
    let (reference, krusty) = both_split(
        "OwnerTypeParameterReceiver",
        &[(
            "OwnerTypeParameterReceiverCommon.kt",
            "package plib\n\
             \n\
             expect class Owned<O> {\n\
             \x20   val O.kept: Int\n\
             }\n",
        )],
        &[(
            "OwnerTypeParameterReceiverPlatform.kt",
            "package plib\n\
             \n\
             actual class Owned<O> {\n\
             \x20   actual val O.kept: Int get() = 1\n\
             \x20   actual val O.stray: Int get() = 2\n\
             }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        !reference.is_empty(),
        "the fixture must make the reference compiler report something"
    );
}

/// A member extension FUNCTION on a type-parameter receiver keys like the property does.
///
/// It reaches the other input-shape comparison — the one that also counts value parameters — so it
/// is a distinct source form and is asserted separately.
#[test]
fn a_member_extension_function_on_a_type_parameter_matches() {
    let (reference, krusty) = both_split(
        "TypeParameterReceiverFunction",
        &[(
            "TypeParameterReceiverFunctionCommon.kt",
            "package plib\n\
             \n\
             expect class Calls<O> {\n\
             \x20   fun <S> S.kept(): S\n\
             }\n",
        )],
        &[(
            "TypeParameterReceiverFunctionPlatform.kt",
            "package plib\n\
             \n\
             actual class Calls<O> {\n\
             \x20   actual fun <S> S.kept(): S = this\n\
             \x20   actual fun <S> S.stray(): S = this\n\
             }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        !reference.is_empty(),
        "the fixture must make the reference compiler report something"
    );
}

/// Two type-parameter receivers that differ only by their UPPER BOUND are different declarations.
///
/// A receiver written as a type parameter binds to no classifier, so the key says only that. The
/// bound is the whole of what such a receiver says about the values it admits, and without
/// comparing it an implementation with an unrelated bound paired with the `expect` and the check
/// went silent where the reference compiler does not. Asserted on a TOP-LEVEL pair, which reaches
/// the same input-shape comparison without also asking what a classifier reports for a member it
/// never had actualized.
#[test]
fn a_type_parameter_receiver_compares_its_bound() {
    let (reference, krusty) = both_split(
        "TypeParameterReceiverBound",
        &[(
            "TypeParameterReceiverBoundCommon.kt",
            "package plib\n\
             \n\
             expect fun <S : Number> S.kept(): Int\n",
        )],
        &[(
            "TypeParameterReceiverBoundPlatform.kt",
            "package plib\n\
             \n\
             actual fun <S : CharSequence> S.kept(): Int = 1\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        !reference.is_empty(),
        "an unrelated upper bound is not an implementation of the expectation"
    );
}

/// A member extension property renders EVERY own formal, with its bound.
///
/// The `<S>` case is reached through a receiver no scope binds. This one is on a bound receiver
/// and declares two formals, one of them bounded, so the rendering is exercised where the keying
/// is not in question — and a renderer that dropped a formal or mis-indexed a bound would differ
/// from the reference compiler here.
#[test]
fn a_member_extension_property_renders_its_own_formals() {
    let (reference, krusty) = both_split(
        "MemberExtensionFormals",
        &[(
            "MemberExtensionFormalsCommon.kt",
            "package plib\n\
             \n\
             expect class Rendered\n",
        )],
        &[(
            "MemberExtensionFormalsPlatform.kt",
            "package plib\n\
             \n\
             actual class Rendered {\n\
             \x20   actual val <S : Comparable<S>, T> Map<S, T>.stray: Int get() = 1\n\
             }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        !reference.is_empty(),
        "the fixture must make the reference compiler report something"
    );
}

/// A classifier that implements NONE of its expectation's members is reported on the classifier.
///
/// A member actualizes by its own identity, so a matched owner says nothing about them, and an
/// owner that implements none of them was otherwise accepted in silence — the module compiled. The
/// reference compiler names the implementation once, at its own name, rather than reporting each
/// `expect` member as unfilled from the side that did not get it wrong.
///
/// The fixture declares every member shape the listing under that line has to render — a nullable
/// type, a generic argument, a star projection, a function type, a default, a `vararg`, a bounded
/// own formal, an extension receiver and a `suspend` modifier. Only the first line reaches this
/// comparison: the listing follows a newline inside the same diagnostic and the reference
/// compiler's own output interleaves source echoes, so the two cannot be compared as text. The
/// shapes are asserted here so that a renderer which panics or drops one is still caught.
#[test]
fn a_classifier_owing_expected_members_is_reported() {
    let (reference, krusty) = both_split(
        "OwedMembers",
        &[(
            "OwedMembersCommon.kt",
            "package plib\n\
             \n\
             expect class Owed<T> {\n\
             \x20   val simple: Int\n\
             \x20   var mutable: String?\n\
             \x20   fun unitFun()\n\
             \x20   fun takes(a: Int, b: List<String>): Int\n\
             \x20   fun defaulted(a: Int = 1): Int\n\
             \x20   fun <S : Number> generic(s: S): S\n\
             \x20   val T.onReceiver: Int\n\
             \x20   val <S> S.own: S\n\
             \x20   fun higher(f: (Int) -> String): Int\n\
             \x20   val starred: List<*>\n\
             \x20   fun varargs(vararg xs: Int): Int\n\
             \x20   suspend fun suspends(): Int\n\
             }\n",
        )],
        &[(
            "OwedMembersPlatform.kt",
            "package plib\n\
             \n\
             actual class Owed<T> {\n\
             }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        !reference.is_empty(),
        "a classifier that implements none of its expectation's members is an error"
    );
}

/// A RENAMED type parameter is an incompatibility between counterparts, not a refusal to pair.
///
/// The reference compiler requires an `expect`/`actual` pair to spell its type parameters alike,
/// and reports a rename between two declarations it already considers each other's — saying the
/// implementation answered for nothing names the wrong fault, and says nothing about the owner
/// owing the member either.
#[test]
fn a_renamed_type_parameter_is_an_incompatibility() {
    let (reference, krusty) = both_split(
        "RenamedTypeParameter",
        &[(
            "RenamedTypeParameterCommon.kt",
            "package plib\n\
             \n\
             expect class Renamed<S> {\n\
             \x20   val <S> S.kept: S\n\
             }\n",
        )],
        &[(
            "RenamedTypeParameterPlatform.kt",
            "package plib\n\
             \n\
             actual class Renamed<S> {\n\
             \x20   actual val <T> T.kept: T get() = this\n\
             }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        !reference.is_empty(),
        "a renamed type parameter is an error, not an accepted pair"
    );
}

/// A MEMBER whose upper bound differs is not its expectation's counterpart at all.
///
/// The distinction is the reference compiler's: a rename is an incompatibility BETWEEN
/// counterparts, while an unrelated upper bound means no counterpart was found — so the owner is
/// left owing the member and the implementation answers for nothing. Both are asserted, because a
/// rule that reported one of them as the other is right on one case and wrong on the other.
#[test]
fn a_member_whose_bound_differs_is_not_a_counterpart() {
    let (reference, krusty) = both_split(
        "MemberBoundDiffers",
        &[(
            "MemberBoundDiffersCommon.kt",
            "package plib\n\
             \n\
             expect class Bounded {\n\
             \x20   val <S : Number> S.kept: Int\n\
             }\n",
        )],
        &[(
            "MemberBoundDiffersPlatform.kt",
            "package plib\n\
             \n\
             actual class Bounded {\n\
             \x20   actual val <S : CharSequence> S.kept: Int get() = 1\n\
             }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        !reference.is_empty(),
        "an unrelated upper bound is not an implementation of the expectation"
    );
}

/// A `typealias` that actualizes an `expect class` also answers for the members keyed on it.
///
/// A member EXTENSION on the expect classifier is keyed by its receiver, and the platform fragment
/// writes that receiver as the alias's TARGET — so the child key only agrees once the alias has
/// been followed.
#[test]
fn a_member_extension_on_an_actualized_alias_matches() {
    let (reference, krusty) = both_split(
        "AliasReceiver",
        &[(
            "AliasReceiverCommon.kt",
            "package plib\n\
             \n\
             expect class Carried\n\
             \n\
             expect fun Carried.carried(): Int\n",
        )],
        &[(
            "AliasReceiverPlatform.kt",
            "package plib\n\
             \n\
             actual typealias Carried = String\n\
             \n\
             actual fun String.carried(): Int = length\n",
        )],
    );
    assert!(
        reference.is_empty(),
        "the reference compiler accepts the pair: {reference:?}"
    );
    assert!(krusty.is_empty(), "and so must krusty: {krusty:?}");
}

/// A file's `actual typealias`es are reported where the SOURCE writes them, not after everything
/// else it declares.
///
/// The aliases live in their own parser list, and a report that emptied one list after the other
/// put every alias last however the source interleaved them. Two aliases with a callable between
/// them, and a third after it, is the smallest source that can tell the two orders apart.
#[test]
fn an_alias_is_reported_where_the_source_writes_it() {
    assert_identical(
        "package plib\n\
         \n\
         actual typealias First = String\n\
         actual fun between(): Int = 1\n\
         actual typealias Second = Int\n\
         actual val trailing: Int get() = 2\n\
         actual typealias Third = Long\n",
        "Interleaved",
    );
}

/// A stdlib classifier written as its SIMPLE name against its fully qualified one — `String`
/// against `kotlin.String` — is one classifier, and the pair matches.
///
/// This is the spelling question on the one import form no source writes: `kotlin.*` is a DEFAULT
/// import, in scope without an `import` line, so the file's own import list cannot supply it. A
/// resolver that reaches the simple name only through a written import answers nothing for
/// `String` here and pairs the two declarations with nothing, where
/// `an_imported_and_a_qualified_spelling_of_one_classifier_match` — whose classifier IS reached
/// through a written import — passes either way.
///
/// Both directions are asserted, because a rule that canonicalizes only the qualified side is
/// right on one of them and wrong on the other.
#[test]
fn a_default_imported_classifier_matches_its_qualified_spelling() {
    let (reference, krusty) = both_split(
        "DefaultImportSpelling",
        &[(
            "DefaultImportSpellingCommon.kt",
            "package plib\n\
             \n\
             expect fun takes(value: String): Int\n\
             expect fun gives(value: kotlin.String): Int\n",
        )],
        &[(
            "DefaultImportSpellingPlatform.kt",
            "package plib\n\
             \n\
             actual fun takes(value: kotlin.String): Int = 1\n\
             actual fun gives(value: String): Int = 2\n\
             actual fun stray(value: String): Int = 3\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        !reference.is_empty(),
        "`stray` actualizes nothing, so `takes` and `gives` are silent in a report that names \
         something else rather than in an empty one"
    );
}

/// kotlinc's `valueParametersCountCompatible`: an `expect` constructor pairs with an actual one of
/// a different parameter count only when both belong to annotation classes, the `expect` one
/// declares no parameter and every actual parameter has a default
/// (multiplatform/k2/defaultArguments/kt67488.kt).
#[test]
fn a_parameterless_expect_annotation_constructor_pairs_with_an_all_default_one() {
    let (reference, krusty) = both_split(
        "AnnotationDefaults",
        &[(
            "AnnotationDefaultsCommon.kt",
            "package plib\n\
             \n\
             expect annotation class A()\n",
        )],
        &[(
            "AnnotationDefaultsPlatform.kt",
            "package plib\n\
             \n\
             enum class Mark { Ok }\n\
             actual annotation class A(val value: Mark = Mark.Ok, val other: Mark = Mark.Ok)\n",
        )],
    );
    assert!(
        reference.is_empty(),
        "the reference compiler accepts the split source set: {reference:?}"
    );
    assert!(krusty.is_empty(), "krusty accepts it too: {krusty:?}");
}

/// Outside that one shape the counts must agree: a plain class, and an annotation constructor with
/// a parameter lacking a default, actualize no `expect` constructor of another count.
#[test]
fn an_expect_constructor_pairs_only_with_its_own_parameter_count_otherwise() {
    let (reference, krusty) = both_split(
        "ConstructorCounts",
        &[(
            "ConstructorCountsCommon.kt",
            "package plib\n\
             \n\
             expect class B()\n\
             expect annotation class C()\n",
        )],
        &[(
            "ConstructorCountsPlatform.kt",
            "package plib\n\
             \n\
             actual class B(val v: B? = null)\n\
             actual annotation class C(val value: Mark)\n\
             enum class Mark { Value }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        2,
        "each actual class is reported once",
    );
}

/// A class that declares secondary constructors lists each of them beneath the `expect`
/// constructor it owes, in source order, the `actual` one keeping its keyword; and the `actual`
/// secondary constructor lists the `expect` constructor it was rejected against.
#[test]
fn secondary_constructors_are_listed_as_candidates_in_source_order() {
    let (reference, krusty) = both_split(
        "ConstructorCandidates",
        &[(
            "ConstructorCandidatesCommon.kt",
            "package plib\n\
             \n\
             expect class D()\n",
        )],
        &[(
            "ConstructorCandidatesPlatform.kt",
            "package plib\n\
             \n\
             actual class D {\n\
             \x20   actual constructor(x: Int)\n\
             \x20   constructor(y: String, z: Int) {}\n\
             }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        2,
        "the class and its actual constructor are each reported once",
    );
}

/// An explicit classifier import is a higher-priority root than a classifier nested in the
/// enclosing class. Both common and platform member headers therefore bind `E.Missing` to the
/// imported `other.E`, without consulting their respective nested `Holder.E` declarations.
#[test]
fn an_explicit_import_wins_an_enclosing_nested_header_classifier() {
    let (reference, krusty) = both_split(
        "ExplicitHeaderRoot",
        &[
            (
                "ExplicitHeaderRootOther.kt",
                "package other\n\
                 \n\
                 class E {\n\
                 \x20   class Missing\n\
                 }\n",
            ),
            (
                "ExplicitHeaderRootCommon.kt",
                "package sample\n\
                 \n\
                 import other.E\n\
                 \n\
                 expect class Holder {\n\
                 \x20   class E\n\
                 \x20   fun consume(value: E.Missing)\n\
                 }\n",
            ),
        ],
        &[(
            "ExplicitHeaderRootPlatform.kt",
            "package sample\n\
             \n\
             import other.E\n\
             \n\
             actual class Holder {\n\
             \x20   actual class E\n\
             \x20   actual fun consume(value: E.Missing) = Unit\n\
             }\n",
        )],
    );
    assert!(
        reference.is_empty(),
        "the reference compiler accepts the imported header root: {reference:?}"
    );
    assert!(krusty.is_empty(), "krusty accepts it too: {krusty:?}");
}

/// A member header's same-package classifier root is selected before classifiers nested in the
/// enclosing class, just like an explicit import. `E.Missing` therefore denotes the complete
/// top-level path on both sides instead of committing to either nested `Holder.E`.
#[test]
fn a_same_package_classifier_wins_an_enclosing_nested_header_classifier() {
    let (reference, krusty) = both_split(
        "NestedHeaderRoot",
        &[
            (
                "NestedHeaderRootTopLevel.kt",
                "package sample\n\
                 \n\
                 class E {\n\
                 \x20   class Missing\n\
                 }\n",
            ),
            (
                "NestedHeaderRootCommon.kt",
                "package sample\n\
                 \n\
                 expect class Holder {\n\
                 \x20   class E\n\
                 \x20   fun consume(value: E.Missing)\n\
                 }\n",
            ),
        ],
        &[(
            "NestedHeaderRootPlatform.kt",
            "package sample\n\
             \n\
             actual class Holder {\n\
             \x20   actual class E\n\
             \x20   actual fun consume(value: E.Missing) = Unit\n\
             }\n",
        )],
    );
    assert!(
        reference.is_empty(),
        "the reference compiler accepts the same-package header root: {reference:?}"
    );
    assert!(krusty.is_empty(), "krusty accepts it too: {krusty:?}");
}

/// A nested classifier whose complete path exists is the winning candidate. The parameter type is
/// `Holder.E.Missing`, so returning the explicitly imported `other.E.Missing` is a mismatch.
#[test]
fn a_complete_nested_header_path_outranks_the_imported_type() {
    let (reference, krusty) = both_split(
        "CompleteNestedHeaderRoot",
        &[
            (
                "CompleteNestedHeaderRootOther.kt",
                "package other\n\
                 \n\
                 class E {\n\
                 \x20   class Missing\n\
                 }\n",
            ),
            (
                "CompleteNestedHeaderRootCommon.kt",
                "package sample\n\
                 \n\
                 import other.E\n\
                 \n\
                 expect class Holder {\n\
                 \x20   class E {\n\
                 \x20       class Missing\n\
                 \x20   }\n\
                 \x20   fun consume(value: E.Missing): other.E.Missing\n\
                 }\n",
            ),
        ],
        &[(
            "CompleteNestedHeaderRootPlatform.kt",
            "package sample\n\
             \n\
             import other.E\n\
             \n\
             actual class Holder {\n\
             \x20   actual class E {\n\
             \x20       actual class Missing\n\
             \x20   }\n\
             \x20   actual fun consume(value: E.Missing): other.E.Missing = value\n\
             }\n",
        )],
    );
    assert!(
        !reference.is_empty(),
        "the reference compiler rejects the nested type as the imported one: {reference:?}"
    );
    assert_eq!(krusty, reference, "file, line, column, and message agree");
}

/// An `expect class` actualized by a `typealias` owes its members to the alias's TARGET, whichever
/// side of the module boundary that class is on: a Java class, or a class in the same module.
/// The reference compiler names the alias once and lists what the target does not implement.
#[test]
fn an_actual_typealias_owes_the_members_its_target_class_lacks() {
    let common_source = "\
expect class FromJava {
    fun present(): Int
    fun missing(): Int
}
expect class FromKotlin {
    fun present(): Int
    fun missing(): Int
}
";
    let java = "\
public class JavaTarget {
    public int present() {
        return 1;
    }
}
";
    let platform = "\
class KotlinTarget {
    fun present(): Int = 1
}
actual typealias FromJava = JavaTarget
actual typealias FromKotlin = KotlinTarget
";
    let (reference, krusty) = both_split(
        "alias_owes_members",
        &[("Common.kt", common_source)],
        &[("JavaTarget.java", java), ("Platform.kt", platform)],
    );
    assert_eq!(
        reference.len(),
        2,
        "the reference compiler names each alias once: {reference:#?}"
    );
    assert_eq!(krusty, reference);
}

/// An alias whose target implements every `expect` member is silent, for either kind of target.
#[test]
fn an_actual_typealias_whose_target_implements_every_member_is_silent() {
    let common_source = "\
expect class FromJava() {
    fun present(): Int
}
expect class FromKotlin() {
    fun present(): Int
}
";
    let java = "\
public class JavaTarget {
    public int present() {
        return 1;
    }
}
";
    let platform = "\
class KotlinTarget {
    fun present(): Int = 1
}
actual typealias FromJava = JavaTarget
actual typealias FromKotlin = KotlinTarget
";
    let (reference, krusty) = both_split(
        "alias_implements_members",
        &[("Common.kt", common_source)],
        &[("JavaTarget.java", java), ("Platform.kt", platform)],
    );
    assert_eq!(reference, Vec::new(), "the reference compiler is silent");
    assert_eq!(krusty, reference);
}

/// An alias to a builtin class answers for the members it declares and the ones it overrides: the
/// hierarchy lists `String.length` beside the `CharSequence.length` it overrides, and the pair is
/// one implementation of the `expect` member, not two competing ones.
#[test]
fn an_actual_typealias_to_a_class_that_overrides_its_supertypes_members_is_silent() {
    let common_source = "\
expect class Text {
    val length: Int
    fun subSequence(startIndex: Int, endIndex: Int): CharSequence
}
";
    let (reference, krusty) = both_split(
        "alias_overridden_members",
        &[("Common.kt", common_source)],
        &[("Platform.kt", "actual typealias Text = String\n")],
    );
    assert_eq!(reference, Vec::new(), "the reference compiler is silent");
    assert_eq!(krusty, reference);
}

/// An `expect value class` actualized by an alias to a dependency class owes nothing for what the
/// compiler generates (`equals`, `hashCode`, `toString`) or for the `internal` members the
/// dependency does not publish, and its constructor parameter, an `expect` class actualized by
/// another alias, is that alias's target.
#[test]
fn an_actual_typealias_to_a_dependency_value_class_is_silent() {
    let common_source = "\
expect class Signed
expect value class Unsigned internal constructor(internal val data: Signed)
";
    let platform = "\
actual typealias Signed = Int
actual typealias Unsigned = UInt
";
    let (reference, krusty) = both_split(
        "alias_dependency_value_class",
        &[("Common.kt", common_source)],
        &[("Platform.kt", platform)],
    );
    assert_eq!(reference, Vec::new(), "the reference compiler is silent");
    assert_eq!(krusty, reference);
}

/// kotlinc requires an implementation to state the `operator`, `infix` and `inline` its `expect`
/// member states, and lets it state more: `Int.plus` is `operator` and `Int.shl` is `infix`, and
/// each implements an `expect` member that is neither.
#[test]
fn an_actual_typealias_target_may_state_more_function_modifiers_than_the_expect_member() {
    let common_source = "\
expect class Number {
    fun plus(other: Number): Number
    fun shl(bitCount: Int): Number
}
";
    let (reference, krusty) = both_split(
        "alias_target_states_more_modifiers",
        &[("Common.kt", common_source)],
        &[("Platform.kt", "actual typealias Number = Int\n")],
    );
    assert_eq!(reference, Vec::new(), "the reference compiler is silent");
    assert_eq!(krusty, reference);
}

/// `UInt.compareTo` is an `inline operator`: an inline dependency member implements an `expect`
/// operator that does not state `inline`.
#[test]
fn an_inline_dependency_member_implements_an_expect_operator() {
    let common_source = "\
expect class Signed
expect value class Unsigned internal constructor(internal val data: Signed) {
    operator fun compareTo(other: Unsigned): Int
}
";
    let platform = "\
actual typealias Signed = Int
actual typealias Unsigned = UInt
";
    let (reference, krusty) = both_split(
        "alias_inline_operator",
        &[("Common.kt", common_source)],
        &[("Platform.kt", platform)],
    );
    assert_eq!(reference, Vec::new(), "the reference compiler is silent");
    assert_eq!(krusty, reference);
}

/// An `expect` member that states `inline` is implemented by an inline dependency member
/// (`UInt.plus`).
#[test]
fn an_inline_dependency_member_implements_an_expect_inline_member() {
    let common_source = "\
expect class Signed
expect value class Unsigned internal constructor(internal val data: Signed) {
    inline operator fun plus(other: Unsigned): Unsigned
}
";
    let platform = "\
actual typealias Signed = Int
actual typealias Unsigned = UInt
";
    let (reference, krusty) = both_split(
        "alias_inline_member",
        &[("Common.kt", common_source)],
        &[("Platform.kt", platform)],
    );
    assert_eq!(reference, Vec::new(), "the reference compiler is silent");
    assert_eq!(krusty, reference);
}

/// A Java target's member scope is the one Kotlin sees: members it inherits from this module's
/// Kotlin supertypes, a Java getter overriding a Kotlin property, a `void` method for `: Unit`,
/// generic and platform-typed members, a Java enum (whose constructors are not matched) and a Java
/// annotation's elements as its properties and constructor. None of these is a missing member.
#[test]
fn an_actual_typealias_to_a_java_class_sees_the_scope_kotlin_sees() {
    let common_source = "\
expect class Members {
    val foo: Int
    fun bar(): Int
    fun run(i: Int): Unit
    fun names(list: List<String>?): MutableMap<Boolean?, Members>
    fun <T : Set<Number>> pick(t: T): T?
}
expect enum class Mode {
    FAST, SLOW
}
expect annotation class Mark(val value: Int, val label: String = \"\")
expect annotation class Empty()
";
    let platform = "\
interface WithFoo {
    val foo: Int
}
interface WithBar {
    fun bar(): Int = 1
}
actual typealias Members = JavaMembers
actual typealias Mode = JavaMode
actual typealias Mark = JavaMark
actual typealias Empty = JavaEmpty
";
    let members = "\
import java.util.*;
public class JavaMembers implements WithFoo, WithBar {
    @Override
    public int getFoo() {
        return 0;
    }
    public void setFoo(int value) {}
    public void run(int i) {}
    public Map<Boolean, JavaMembers> names(List<String> list) {
        return null;
    }
    public <T extends Set<Number>> T pick(T t) {
        return t;
    }
}
";
    let (reference, krusty) = both_split(
        "alias_java_scope",
        &[("Common.kt", common_source)],
        &[
            ("JavaMembers.java", members),
            (
                "JavaMode.java",
                "public enum JavaMode { FAST, SLOW; JavaMode() {} }\n",
            ),
            (
                "JavaMark.java",
                "public @interface JavaMark { int value(); String label() default \"\"; }\n",
            ),
            ("JavaEmpty.java", "public @interface JavaEmpty {}\n"),
            ("Platform.kt", platform),
        ],
    );
    assert_eq!(reference, Vec::new(), "the reference compiler is silent");
    assert_eq!(krusty, reference);
}

/// What a Java target does lack is still owed: a method it does not declare, a `var` only a Java
/// field could answer for (kotlinc does not match fields), and an annotation constructor whose
/// element has no default.
#[test]
fn an_actual_typealias_to_a_java_class_owes_what_kotlin_does_not_see() {
    let common_source = "\
expect class Lacking {
    fun missing(): Int
    var count: Int
}
expect annotation class Required()
";
    let platform = "\
actual typealias Lacking = JavaLacking
actual typealias Required = JavaRequired
";
    let (reference, krusty) = both_split(
        "alias_java_owes",
        &[("Common.kt", common_source)],
        &[
            (
                "JavaLacking.java",
                "public class JavaLacking { public int count = 0; }\n",
            ),
            (
                "JavaRequired.java",
                "public @interface JavaRequired { String path(); }\n",
            ),
            ("Platform.kt", platform),
        ],
    );
    assert_eq!(
        reference.len(),
        2,
        "the reference compiler names each alias once: {reference:#?}"
    );
    assert_eq!(krusty, reference);
}

/// The same listing when the alias target's candidates differ in the number of value parameters.
#[test]
fn an_actual_typealias_lists_candidates_with_another_parameter_count() {
    let java = "\
public class Target {
    public int count(int a, int b) {
        return 1;
    }
}
";
    let (reference, krusty) = both_split(
        "alias_dependency_candidate_count",
        &[(
            "Common.kt",
            "expect class Counter {\n    fun count(a: Int): Int\n}\n",
        )],
        &[
            ("Target.java", java),
            ("Platform.kt", "actual typealias Counter = Target\n"),
        ],
    );
    assert_eq!(reference.len(), 1, "{reference:#?}");
    assert_eq!(krusty, reference);
}

/// An `expect` function answered by a property of the target.
#[test]
fn an_actual_typealias_lists_a_property_that_answers_an_expect_function() {
    let (reference, krusty) = both_split(
        "alias_dependency_candidate_property",
        &[(
            "Common.kt",
            "expect class Pattern {\n    fun pattern(): String\n}\n",
        )],
        &[("Platform.kt", "actual typealias Pattern = Regex\n")],
    );
    assert_eq!(reference.len(), 1, "{reference:#?}");
    assert_eq!(krusty, reference);
}

/// An alias to a dependency class lists, beneath each `expect` member it owes, the target's
/// same-named members that cannot implement it, grouped by why. The reference compiler names the
/// declarations whose parameter types differ (a Java platform type keeps its `!`), the singular
/// or plural header following their number, and an `expect` member with none lists nothing.
#[test]
fn an_actual_typealias_lists_the_dependency_members_that_are_incompatible() {
    let common_source = "\
import kotlin.concurrent.atomics.AtomicInt
import kotlin.concurrent.atomics.ExperimentalAtomicApi

@OptIn(ExperimentalAtomicApi::class)
expect class Counter {
    fun test(a: AtomicInt): AtomicInt
    fun pair(a: Int): Int
    fun none(a: Int): Int
}
";
    let java = "\
import java.util.concurrent.atomic.AtomicInteger;

public class Target {
    public AtomicInteger test(AtomicInteger i) {
        return i;
    }
    public int pair(String s) {
        return 1;
    }
    public int pair(Long l) {
        return 1;
    }
}
";
    let (reference, krusty) = both_split(
        "alias_dependency_candidates",
        &[("Common.kt", common_source)],
        &[
            ("Target.java", java),
            ("Platform.kt", "actual typealias Counter = Target\n"),
        ],
    );
    assert_eq!(
        reference.len(),
        1,
        "the reference compiler names the alias once: {reference:#?}"
    );
    assert_eq!(krusty, reference);
}

/// An implementation whose return type is inferred is listed with the type it inferred.
#[test]
fn an_incompatible_actual_with_an_inferred_return_type_lists_that_type() {
    let (reference, krusty) = both_split(
        "inferred_actual_return",
        &[(
            "Common.kt",
            "expect class Holder {\n    fun f(x: Int): String\n}\n",
        )],
        &[(
            "Platform.kt",
            "actual class Holder {\n    actual fun f(x: String) = \"OK\"\n}\n",
        )],
    );
    assert!(!reference.is_empty(), "{reference:#?}");
    assert_eq!(krusty, reference);
}

/// A member an actual class inherits from an ordinary class is a candidate for the expectation it
/// does not satisfy, though it never wrote `actual`.
#[test]
fn an_incompatible_member_inherited_from_a_source_class_is_listed() {
    let (reference, krusty) = both_split(
        "inherited_actual_candidate",
        &[("Common.kt", "expect class Holder {\n    fun f(x: Int)\n}\n")],
        &[(
            "Platform.kt",
            "open class Base {\n    fun f(x: String) {}\n}\n\nactual class Holder : Base()\n",
        )],
    );
    assert!(!reference.is_empty(), "{reference:#?}");
    assert_eq!(krusty, reference);
}

/// Java primitives discharge the `expect` members they implement: an alias to a JDK class or to a
/// Java source class whose methods take and return `int` answers `Int` members, and the reference
/// compiler reports nothing.
#[test]
fn an_actual_typealias_to_java_primitive_members_is_silent() {
    let java = "\
public class Target {
    public int twice(int value) {
        return value * 2;
    }
}
";
    let (reference, krusty) = both_split(
        "alias_java_primitive_members",
        &[(
            "Common.kt",
            "expect class Doubler {\n    fun twice(value: Int): Int\n}\n\
             expect class Counter {\n    fun addAndGet(delta: Int): Int\n    fun get(): Int\n}\n",
        )],
        &[
            ("Target.java", java),
            (
                "Platform.kt",
                "actual typealias Doubler = Target\n\
                 actual typealias Counter = java.util.concurrent.atomic.AtomicInteger\n",
            ),
        ],
    );
    assert_eq!(reference, Vec::new(), "the reference compiler is silent");
    assert_eq!(krusty, reference);
}

/// kotlinc lets a Java annotation whose elements all have defaults implement an `expect`
/// annotation constructor that declares no parameters, as it does a source annotation's (the
/// `expect annotation class Test()` that `kotlin-test` aliases to JUnit's `@Test`). Any other count
/// still has to agree: one parameter against two defaulted elements is owed.
#[test]
fn an_actual_typealias_to_a_java_annotation_with_defaulted_elements_answers_no_parameters() {
    let common_source = "\
expect annotation class Defaults()
expect annotation class Partial(val value: Int)
";
    let platform = "\
actual typealias Defaults = JavaDefaults
actual typealias Partial = JavaDefaults
";
    let (reference, krusty) = both_split(
        "alias_java_annotation_defaults",
        &[("Common.kt", common_source)],
        &[
            (
                "JavaDefaults.java",
                "public @interface JavaDefaults { int value() default 0; String label() default \"\"; }\n",
            ),
            ("Platform.kt", platform),
        ],
    );
    assert_eq!(
        reference.len(),
        1,
        "the reference compiler names only the alias whose count differs: {reference:#?}"
    );
    assert_eq!(krusty, reference);
}

/// A rejected member of a class nested inside an actual class is listed as it was written, not as
/// an internal error.
#[test]
fn a_rejected_member_of_a_nested_actual_class_is_listed() {
    let (reference, krusty) = both_split(
        "nested_actual_member",
        &[(
            "Common.kt",
            "expect class Outer {\n    class Inner {\n        fun f(x: Int)\n    }\n}\n",
        )],
        &[(
            "Platform.kt",
            "actual class Outer {\n    actual class Inner {\n        actual fun f(x: String) {}\n    }\n}\n",
        )],
    );
    assert!(!reference.is_empty(), "{reference:#?}");
    assert_eq!(krusty, reference);
}

/// An `actual` classifier that declares a different number of type parameters than its `expect`
/// is not that header's implementation: the reference compiler reports the incompatibility on the
/// `actual`, whether it is a class or an `actual typealias` whose target has another arity.
#[test]
fn a_classifier_with_another_type_parameter_count_is_incompatible() {
    let (reference, krusty) = both_split(
        "TypeParameterCounts",
        &[(
            "TypeParameterCountsCommon.kt",
            "package plib\n\
             \n\
             expect class Fewer<T>()\n\
             expect class More()\n\
             expect class Generic<T>()\n",
        )],
        &[(
            "TypeParameterCountsPlatform.kt",
            "package plib\n\
             \n\
             actual class Fewer()\n\
             actual class More<T>()\n\
             class Plain\n\
             actual typealias Generic<T> = Plain\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        4,
        "each actual classifier is reported once, beside the alias's own error",
    );
}

/// A nested classifier, an interface, and an alias to a dependency class are compared the same way;
/// the members of the incompatible owner are not, but its nested classifiers are.
#[test]
fn nested_interface_and_dependency_alias_type_parameter_counts_are_incompatible() {
    let (reference, krusty) = both_split(
        "NestedTypeParameterCounts",
        &[(
            "NestedTypeParameterCountsCommon.kt",
            "package plib\n\
             \n\
             expect class Owner<T>() {\n\
                 fun member()\n\
                 class Nested<U>()\n\
             }\n\
             expect interface Contract<A, B>\n\
             expect class Bag()\n",
        )],
        &[(
            "NestedTypeParameterCountsPlatform.kt",
            "package plib\n\
             \n\
             actual class Owner() {\n\
                 actual fun member() {}\n\
                 actual class Nested()\n\
             }\n\
             actual interface Contract<A>\n\
             actual typealias Bag = java.util.ArrayList<String>\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        5,
        "each incompatible classifier is reported once, beside the alias's own error",
    );
}

/// The `expect` side is rendered from what it declares: bounds (including several, a function
/// type, a platform class and a nullable one), variance on either side, and supertypes.
#[test]
fn an_expect_classifier_renders_its_bounds_variance_and_supertypes() {
    let (reference, krusty) = both_split(
        "ExpectHeaderRendering",
        &[(
            "ExpectHeaderRenderingCommon.kt",
            "package plib\n\
             \n\
             interface Marker\n\
             open class Base\n\
             expect class Bounded<T : Comparable<T>, U : Marker>()\n\
             expect class Variant<out T, in U>()\n\
             expect class Derived<T> : Base, Marker\n\
             expect class Multi<T> where T : Marker, T : Comparable<T>\n\
             expect class Fun<T : (Int) -> T?, R : java.util.List<*>>\n\
             expect class Nullable<T : Marker?>\n",
        )],
        &[(
            "ExpectHeaderRenderingPlatform.kt",
            "package plib\n\
             \n\
             actual class Bounded<T : Comparable<T>>()\n\
             actual class Variant<out T>()\n\
             actual class Derived : Base(), Marker\n\
             actual class Multi\n\
             actual class Fun\n\
             actual class Nullable\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        6,
        "each incompatible classifier is reported once",
    );
}

/// A top-level implementation without `actual` whose type-parameter count differs from its `expect`
/// is still reported as missing `actual`, rather than being dropped when the incompatible
/// classifier pair is removed.
#[test]
fn an_unmarked_classifier_with_another_type_parameter_count_reports_missing_actual() {
    let (reference, krusty) = both_split(
        "UnmarkedTypeParameterCount",
        &[(
            "UnmarkedTypeParameterCountCommon.kt",
            "package plib\n\
             \n\
             expect class Unmarked<T>\n\
             expect class Same<T>\n",
        )],
        &[(
            "UnmarkedTypeParameterCountPlatform.kt",
            "package plib\n\
             \n\
             class Unmarked\n\
             class Same<T>\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        2,
        "both unmarked implementations report missing actual",
    );
}

/// Two classifiers of the same arity whose type parameters differ in declaration-site variance
/// are incompatible, whether the actual is a class, an interface, a nested class or an alias; a
/// pair that differs in count and variance is named for its count, which kotlinc checks first.
#[test]
fn a_classifier_with_other_type_parameter_variances_is_incompatible() {
    let (reference, krusty) = both_split(
        "TypeParameterVariances",
        &[(
            "TypeParameterVariancesCommon.kt",
            "package plib\n\
             \n\
             expect interface Sub<in A>\n\
             expect class Out<out T>\n\
             expect class Mixed<in A, out B>\n\
             expect class Aliased<out T>\n\
             expect class Both<out T>\n\
             expect class Owner {\n\
                 class Nested<in U>\n\
             }\n",
        )],
        &[(
            "TypeParameterVariancesPlatform.kt",
            "package plib\n\
             \n\
             actual interface Sub<out A>\n\
             actual class Out<T>\n\
             actual class Mixed<in A, in B>\n\
             class Plain<T>\n\
             actual typealias Aliased<T> = Plain<T>\n\
             actual class Both<T, U>\n\
             actual class Owner {\n\
                 actual class Nested<U>\n\
             }\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        6,
        "each incompatible classifier is reported once",
    );
}

/// An `actual typealias` to a dependency class is compared with the variances that class declares.
#[test]
fn an_alias_to_a_dependency_class_with_other_variances_is_incompatible() {
    let (reference, krusty) = both_split(
        "DependencyVariances",
        &[(
            "DependencyVariancesCommon.kt",
            "package plib\n\
             \n\
             expect interface Seq<E>\n\
             expect interface Sink<T>\n\
             expect interface Same<T>\n",
        )],
        &[(
            "DependencyVariancesPlatform.kt",
            "package plib\n\
             \n\
             actual typealias Seq<E> = kotlin.collections.List<E>\n\
             actual typealias Sink<T> = kotlin.Comparable<T>\n\
             actual typealias Same<T> = kotlin.collections.MutableList<T>\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        4,
        "each covariant or contravariant target is reported twice, and the invariant one is silent",
    );
}

/// An `actual typealias` to a Java class is compared with that class: Java declares no variance,
/// so its type parameters are invariant, and an `expect` that declares one differs.
#[test]
fn an_alias_to_a_java_class_with_other_variances_is_incompatible() {
    let (reference, krusty) = both_split(
        "JavaDependencyVariances",
        &[(
            "JavaDependencyVariancesCommon.kt",
            "package plib\n\
             \n\
             expect class Producer<out T>\n\
             expect class Consumer<in T>\n\
             expect class Exact<T>\n",
        )],
        &[(
            "JavaDependencyVariancesPlatform.kt",
            "package plib\n\
             \n\
             actual typealias Producer<T> = java.util.ArrayList<T>\n\
             actual typealias Consumer<T> = java.util.ArrayList<T>\n\
             actual typealias Exact<T> = java.util.ArrayList<T>\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        2,
        "each expect that declares a variance is reported once, and the invariant one is silent",
    );
}

/// An `actual typealias` is compared with the class at the end of its chain of aliases, and with
/// that class's own type-parameter count, however many arguments the alias itself is written with.
#[test]
fn an_alias_chain_to_a_dependency_class_is_compared_with_that_class() {
    let (reference, krusty) = both_split(
        "DependencyAliasChain",
        &[(
            "DependencyAliasChainCommon.kt",
            "package plib\n\
             \n\
             expect interface Seq<E>\n\
             expect interface Keyed<T>\n\
             expect interface Plain<T>\n",
        )],
        &[(
            "DependencyAliasChainPlatform.kt",
            "package plib\n\
             \n\
             typealias Inner<A> = kotlin.collections.List<A>\n\
             actual typealias Seq<E> = Inner<E>\n\
             actual typealias Keyed<T> = kotlin.collections.Map<String, T>\n\
             actual typealias Plain<T> = kotlin.collections.MutableList<T>\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert_recorded_reference(
        reference.iter().map(ToString::to_string).collect(),
        5,
        "the alias chain, the partial application and the mutable list are each judged by their class",
    );
}

/// The factory name of each diagnostic in the complete ledger, with its position and message, for a
/// split source set both compilers are asked to render names for.
fn named_split_reports(
    stem: &str,
    common_sources: &[(&str, &str)],
    platform: &[(&str, &str)],
) -> (Vec<Reported>, Vec<Reported>) {
    let dir = common::scratch_dir().expect("scratch dir");
    let write = |files: &[(&str, &str)]| {
        files
            .iter()
            .map(|(name, source)| {
                let path = dir.join(name);
                std::fs::write(&path, source).expect("write a fragment");
                path
            })
            .collect::<Vec<_>>()
    };
    let common_paths = write(common_sources);
    let mut sources = common_paths.clone();
    sources.extend(write(platform));
    let common_flag = format!(
        "-Xcommon-sources={}",
        common_paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(",")
    );
    both_reports(
        &dir,
        stem,
        Args {
            sources: &sources,
            reference: &["-Xexpect-actual-classes", &common_flag],
            multiplatform: true,
            render_names: true,
            krusty: &[],
        },
    )
}

/// Assert both compilers report the same complete ledger, that it names `names` in order, and that
/// every entry carries a factory name.
fn assert_named_identical((reference, krusty): (Vec<Reported>, Vec<Reported>), names: &[&str]) {
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    let rendered = reference
        .iter()
        .map(|entry| {
            let message = entry.rendered.as_str();
            let end = message.find("] ").unwrap_or(0);
            message.get(..end + 1).unwrap_or(message).to_string()
        })
        .collect::<Vec<_>>();
    let expected = names
        .iter()
        .map(|name| format!("[{name}]"))
        .collect::<Vec<_>>();
    assert_eq!(rendered, expected);
}

#[test]
fn an_expect_without_actual_is_named_no_actual_for_expect() {
    assert_named_identical(
        named_fragment_reports(
            "NamedNoActual",
            "expect fun answer(): Int\n",
            "fun unrelated() {}\n",
            &[],
        ),
        &["NO_ACTUAL_FOR_EXPECT"],
    );
}

#[test]
fn an_actual_without_expect_is_named_actual_without_expect() {
    assert_named_identical(
        named_split_reports(
            "NamedActualWithoutExpect",
            &[("common.kt", "expect fun answer(): Int\n")],
            &[(
                "platform.kt",
                "actual fun answer(): Int = 1\nactual fun extra(): Int = 2\n",
            )],
        ),
        &["ACTUAL_WITHOUT_EXPECT"],
    );
}

#[test]
fn an_actual_member_without_expect_is_named_actual_without_expect() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMemberWithoutExpect",
            &[("common.kt", "expect class Box {\n    fun get(): Int\n}\n")],
            &[(
                "platform.kt",
                "actual class Box {\n    actual fun get(): Int = 1\n    actual fun extra(): Int = 2\n}\n",
            )],
        ),
        &["ACTUAL_WITHOUT_EXPECT"],
    );
}

#[test]
fn an_actual_class_missing_members_is_named_no_actual_class_member_for_expected_class() {
    assert_named_identical(
        named_split_reports(
            "NamedMissingClassMember",
            &[("common.kt", "expect class Box {\n    fun get(): Int\n}\n")],
            &[("platform.kt", "actual class Box\n")],
        ),
        &["NO_ACTUAL_CLASS_MEMBER_FOR_EXPECTED_CLASS"],
    );
}

#[test]
fn an_implementation_without_actual_is_named_actual_missing() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissing",
            &[("common.kt", "expect fun answer(): Int\n")],
            &[("platform.kt", "fun answer(): Int = 1\n")],
        ),
        &["ACTUAL_MISSING"],
    );
}

/// A common and a platform fragment named to both compilers with the fragment arguments they share,
/// so the module a diagnostic spells is the fragment's own name on both sides.
fn named_fragment_reports(
    stem: &str,
    common_source: &str,
    platform_source: &str,
    java: &[(&str, &str)],
) -> (Vec<Reported>, Vec<Reported>) {
    let dir = common::scratch_dir().expect("scratch dir");
    let write = |name: &str, source: &str| {
        let path = dir.join(name);
        std::fs::write(&path, source).expect("write a fragment");
        path
    };
    let common_path = write("common.kt", common_source);
    let platform_path = write("platform.kt", platform_source);
    let arguments = [
        "-Xfragments=common,main".to_string(),
        format!("-Xfragment-sources=common:{}", common_path.display()),
        format!("-Xfragment-sources=main:{}", platform_path.display()),
        "-Xfragment-refines=main:common".to_string(),
    ];
    let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
    let mut sources = vec![common_path, platform_path];
    sources.extend(java.iter().map(|(name, source)| write(name, source)));
    let mut reference = vec!["-Xexpect-actual-classes"];
    reference.extend(&arguments);
    both_reports(
        &dir,
        stem,
        Args {
            sources: &sources,
            reference: &reference,
            multiplatform: true,
            render_names: true,
            krusty: &arguments,
        },
    )
}

#[test]
fn a_constructor_that_answers_an_expect_without_actual_is_named_actual_missing() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissingConstructor",
            &[(
                "common.kt",
                "expect class Foo()\nexpect class Foo2()\nexpect class Bar\nexpect class Bar2\n",
            )],
            &[(
                "platform.kt",
                "actual class Foo()\nactual class Foo2 {\n    constructor()\n}\nactual class Bar()\nactual class Bar2 {\n    constructor()\n}\n",
            )],
        ),
        &["ACTUAL_MISSING", "ACTUAL_MISSING"],
    );
}

/// Two Java overloads that both fit the one `expect` member: the reference compiler cannot choose
/// and names the member, at its name, once actualization has run.
#[test]
fn an_expect_member_with_several_compatible_actuals_is_named_ambiguous_actuals() {
    assert_named_identical(
        named_fragment_reports(
            "NamedAmbiguousActuals",
            "expect class Foo {\n    fun push(value: Int)\n}\n",
            "actual typealias Foo = FooImpl\n",
            &[(
                "FooImpl.java",
                "public class FooImpl {\n    public void push(int value) {}\n    public void push(Integer value) {}\n}\n",
            )],
        ),
        &["AMBIGUOUS_ACTUALS"],
    );
}

/// A constructor has no name: the reference compiler points at the primary constructor's signature
/// and spells the declaration `<init>`.
#[test]
fn an_expect_constructor_with_several_compatible_actuals_is_named_ambiguous_actuals() {
    assert_named_identical(
        named_fragment_reports(
            "NamedAmbiguousActualConstructors",
            "expect class Foo(value: Int)\n",
            "actual typealias Foo = FooImpl\n",
            &[(
                "FooImpl.java",
                "public class FooImpl {\n    public FooImpl(int value) {}\n    public FooImpl(Integer value) {}\n}\n",
            )],
        ),
        &["AMBIGUOUS_ACTUALS"],
    );
}

#[test]
fn an_actual_function_with_another_result_is_named_expect_actual_incompatible_return_type() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleFunctionResult",
            &[("common.kt", "expect fun answer(): Int\n")],
            &[("platform.kt", "actual fun answer(): String = \"\"\n")],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE"],
    );
}

#[test]
fn an_actual_property_with_another_type_is_named_expect_actual_incompatible_return_type() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatiblePropertyResult",
            &[("common.kt", "expect val answer: Int\n")],
            &[("platform.kt", "actual val answer: String = \"\"\n")],
        ),
        &["EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE"],
    );
}

#[test]
fn an_actual_member_with_another_result_is_named_expect_actual_incompatible_return_type() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleMemberResult",
            &[(
                "common.kt",
                "expect class Box {\n    fun get(): Int\n    val size: Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual class Box {\n    actual fun get(): String = \"\"\n    actual val size: String = \"\"\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
        ],
    );
}

/// A result that is only a subtype, only nullable, or only differently parameterized is not the
/// expect's result either: the reference compiler compares the two types for equality.
#[test]
fn a_narrower_nullable_or_reparameterized_result_is_incompatible() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleResultShapes",
            &[(
                "common.kt",
                "expect fun narrower(): Any\nexpect fun nullable(): Int?\nexpect fun arguments(): List<Any>\n",
            )],
            &[(
                "platform.kt",
                "actual fun narrower(): String = \"\"\nactual fun nullable(): Int = 1\nactual fun arguments(): List<String> = emptyList()\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
        ],
    );
}

#[test]
fn an_actual_that_writes_its_expects_result_type_is_accepted() {
    let (reference, krusty) = named_split_reports(
        "NamedCompatibleResults",
        &[(
            "common.kt",
            "expect fun <T> same(t: T): T\nexpect val size: Int\nexpect class Box {\n    fun get(): List<String>?\n}\n",
        )],
        &[(
            "platform.kt",
            "actual fun <T> same(t: T): T = t\nactual val size: Int = 1\nactual class Box {\n    actual fun get(): List<String>? = null\n}\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        reference.is_empty(),
        "an equal result is no incompatibility"
    );
}

#[test]
fn an_actual_function_with_other_parameter_names_is_named_expect_actual_incompatible_parameter_names(
) {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleParameterNames",
            &[(
                "common.kt",
                "expect fun answer(x: Int)\nexpect class Box {\n    fun get(x: Int)\n}\n",
            )],
            &[(
                "platform.kt",
                "actual fun answer(y: Int) {}\nactual class Box {\n    actual fun get(y: Int) {}\n}\n",
            )],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES",
            "EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES",
        ],
    );
}

/// Every difference of a pair is reported, the parameter names before the result type.
#[test]
fn a_pair_that_differs_in_names_and_result_reports_both() {
    assert_named_identical(
        named_split_reports(
            "NamedIncompatibleNamesAndResult",
            &[("common.kt", "expect fun answer(x: Int): Int\n")],
            &[("platform.kt", "actual fun answer(y: Int): String = \"\"\n")],
        ),
        &[
            "EXPECT_ACTUAL_INCOMPATIBLE_PARAMETER_NAMES",
            "EXPECT_ACTUAL_INCOMPATIBLE_RETURN_TYPE",
        ],
    );
}

#[test]
fn an_actual_that_keeps_its_expects_parameter_names_is_accepted() {
    let (reference, krusty) = named_split_reports(
        "NamedSameParameterNames",
        &[(
            "common.kt",
            "expect fun answer(x: Int, vararg rest: String)\nexpect fun Int.scale(by: Int): Int\n",
        )],
        &[(
            "platform.kt",
            "actual fun answer(x: Int, vararg rest: String) {}\nactual fun Int.scale(by: Int): Int = this * by\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(reference.is_empty(), "equal names are no incompatibility");
}

/// A function or property of an `actual` class that answers an `expect` member without writing
/// `actual` is named at its own name; the member that does write it stays silent.
#[test]
fn a_member_that_answers_an_expect_member_without_actual_is_named_actual_missing() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissingMember",
            &[(
                "common.kt",
                "expect class Foo {\n    fun bar(): String\n    val baz: Int\n    fun qux(): Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual class Foo {\n    fun bar(): String = \"bar\"\n    val baz: Int = 1\n    actual fun qux(): Int = 2\n}\n",
            )],
        ),
        &["ACTUAL_MISSING", "ACTUAL_MISSING"],
    );
}

/// A constructor property that writes `actual` answers its expect member, and a body property that
/// answers none is the class's own: neither is named, and an unmarked constructor property is named
/// at its own name rather than at the first body property.
#[test]
fn a_constructor_property_is_marked_and_named_by_its_own_declaration() {
    let (reference, krusty) = named_split_reports(
        "NamedActualConstructorProperty",
        &[(
            "common.kt",
            "interface Base { val capacity: Int }\nexpect abstract class Derived(capacity: Int) : Base {\n    final override val capacity: Int\n}\n",
        )],
        &[(
            "platform.kt",
            "actual abstract class Derived\nactual constructor(actual final override val capacity: Int) : Base {\n    private val instances = arrayOfNulls<Any?>(capacity)\n}\n",
        )],
    );
    assert_eq!(krusty, reference, "the complete ledgers must agree");
    assert!(
        reference.is_empty(),
        "a marked constructor property is accepted"
    );
}

#[test]
fn an_unmarked_constructor_property_is_named_actual_missing_at_its_name() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissingConstructorProperty",
            &[(
                "common.kt",
                "interface Base { val capacity: Int }\nexpect abstract class Derived(capacity: Int) : Base {\n    final override val capacity: Int\n}\n",
            )],
            &[(
                "platform.kt",
                "actual abstract class Derived\nactual constructor(final override val capacity: Int) : Base {\n    private val instances = arrayOfNulls<Any?>(capacity)\n}\n",
            )],
        ),
        &["ACTUAL_MISSING"],
    );
}

/// A value class's parameter property answers the expect's without `actual`, while another
/// unmarked member of the same class still is named.
#[test]
fn a_value_class_parameter_property_needs_no_actual_but_its_other_members_do() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissingValueClass",
            &[(
                "common.kt",
                "@kotlin.jvm.JvmInline\nexpect value class V(val s: String) { fun foo(): Int }\n",
            )],
            &[(
                "platform.kt",
                "@kotlin.jvm.JvmInline\nactual value class V(val s: String) { fun foo(): Int = 1 }\n",
            )],
        ),
        &["ACTUAL_MISSING"],
    );
}

#[test]
fn an_inline_class_parameter_property_needs_no_actual_but_its_other_members_do() {
    assert_named_identical(
        named_split_reports(
            "NamedActualMissingInlineClass",
            &[(
                "common.kt",
                "expect inline class I(val x: Int) { fun foo(): Int }\n",
            )],
            &[(
                "platform.kt",
                "actual inline class I(val x: Int) { fun foo(): Int = x }\n",
            )],
        ),
        &["ACTUAL_MISSING"],
    );
}
