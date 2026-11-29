//! kotlinc's defects and platform behaviors (every [`Quirk`] that is not a [`QuirkKind::Output`]),
//! each shown by one program. For every one the reference release has, kotlinc still compiles the
//! program that way and krusty reproduces that by default. Under the flag of the quirk's kind
//! (`-Xfix-kotlinc-defects` for a defect, `-Xjvm-platform-behavior` for a platform behavior),
//! alone or naming the quirk, krusty compiles it as the fixed releases do, or as kotlinc on the
//! JVM does; the other kind's flag leaves it alone. Where the reference release no longer has the
//! quirk, kotlinc and krusty agree on the fixed outcome in every mode, so the table's release range
//! is checked against kotlinc too.
//!
//! A library quirk belongs to the platforms whose standard library has it; on another platform
//! the program already gives the fixed outcome, which is what the fix gives on the quirk's.
//!
//! The fixes are process-wide, so krusty compiles each program in a CLI process of its own.
//! kotlinc-native answers from its recording when its distribution is not provisioned, and a Native
//! check runs where the host links Native programs, as every Native test does. A Kotlin/Wasm
//! program runs under the exact kotlinc-wasm and Node.js.
//!
//! krusty compiles Kotlin/Wasm programs in process only, reproducing every quirk, so its Wasm
//! programs are checked by the Wasm lane's own test (`tests/wasm_kotlinc_defects.rs`), which
//! requires them to give what kotlinc-wasm gives. No krusty entry point compiles Kotlin/Wasm under
//! a fix flag yet.

use std::path::Path;

use krusty::compilation_target::CompilationTarget;
use krusty::kotlin_version::{Quirk, QuirkKind, ReferenceProfile};

use super::common;

/// What compiling a program and running its `box()` gives.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    /// The compiler reports an error.
    Rejected,
    /// `box()`'s answer.
    Answer(String),
    /// The program dies of a signal instead of answering.
    Signal(i32),
}

/// The platform a program is compiled for.
#[derive(Clone, Copy, Debug)]
enum Platform {
    Jvm,
    Native,
    WasmJs,
    WasmWasi,
}

/// A program that a defect makes kotlinc compile wrongly, or that a platform behavior makes a
/// platform's kotlinc compile otherwise than kotlinc on the JVM.
struct Defect {
    /// The platforms whose kotlinc has the defect.
    platforms: &'static [Platform],
    /// Platforms whose own kotlinc and library already give the fixed outcome.
    fixed_on: &'static [Platform],
    /// One `Main.kt`, its `// LANGUAGE:` directives included.
    source: &'static str,
    /// Java sources `Main.kt` compiles against (JVM only), compiled by javac first.
    java: &'static [(&'static str, &'static str)],
    /// Compile a Native `// MODULE:` graph's final unit one session per fragment
    /// (`-Xseparate-kmp-compilation`), where kotlinc-native's own box runner compiles its
    /// fragments together.
    separate_fragments: bool,
    /// What a release with the defect gives.
    with_defect: Outcome,
    /// What a release without it gives, and what the fix mode gives.
    fixed: Outcome,
}

/// KT-90169: `arr.let(::countG)` passes `arr` itself, an `Array<String>`, to the vararg.
const VARARG_REFERENCE: &str = "fun <E> countG(vararg xs: E): Int = xs.size\n\
    fun box(): String { val arr = arrayOf(\"a\", \"b\"); return \"\" + arr.let(::countG) }\n";

/// KT-89451: a `null` function value converted to a nullable suspend function type becomes an
/// adapter, so the callee sees a non-null value.
const NULL_FUNCTION_VALUE_CONVERSION: &str = "import kotlin.coroutines.*\n\
    suspend fun observe(f: (suspend () -> String?)?): String = if (f == null) \"null\" else \"adapter:\" + f()\n\
    suspend fun pass(f: (() -> String?)?) = observe(f)\n\
    fun box(): String {\n\
    \x20   var answer = \"unset\"\n\
    \x20   suspend { pass(null) }.startCoroutine(Continuation(EmptyCoroutineContext) { answer = it.getOrThrow() })\n\
    \x20   return answer\n\
    }\n";

/// A `null` function value held by a type parameter with a nullable function bound, converted to a
/// nullable suspend function type: the adapter invokes it, so completing the coroutine throws.
const NULL_TYPE_PARAMETER_FUNCTION_VALUE_CONVERSION: &str = "import kotlin.coroutines.*\n\
    suspend fun observe(f: (suspend () -> String?)?): String = if (f == null) \"null\" else \"adapter:\" + f()\n\
    suspend fun <F : (() -> String?)?> pass(f: F) = observe(f)\n\
    fun box(): String {\n\
    \x20   var answer = \"unset\"\n\
    \x20   suspend { pass(null) }.startCoroutine(Continuation(EmptyCoroutineContext) {\n\
    \x20       answer = it.fold({ r -> r }, { e -> if (e is NullPointerException) \"NPE\" else \"other\" })\n\
    \x20   })\n\
    \x20   return answer\n\
    }\n";

/// `ContextArgumentEvaluatedBeforeExtensionReceiver`: a context argument written after the
/// receiver; `box()` reports the order the operands were evaluated in.
const CONTEXT_ARGUMENT_ORDER: &str = r#"// LANGUAGE: +ContextParameters +ExplicitContextArguments
var log = ""

fun logged(label: String): Int {
    log += label
    return label.length
}

fun receiver(): Double {
    log += "r"
    return 1.0
}

context(c: Int)
fun Double.contextual(value: Int): Int = c + value + toInt()

fun box(): String {
    receiver().contextual(c = logged("c"), value = logged("v"))
    return log
}
"#;

/// `NativeClassInitializesAlone` and `WasmClassInitializesInItsConstructor`: a subclass is
/// constructed from an argument; `box()` reports the order its superclass's statics, its own and
/// the argument ran in.
const CLASS_INITIALIZATION_ORDER: &str =
    include_str!("kotlinc_defects/classInitializationOrder.kt");

/// `ArrayListAddAllGrowsBeforeReadingItsArgument`: a list appends a range of itself.
const LIST_ADD_ALL_OF_ITS_RANGE: &str = include_str!("kotlinc_defects/listAddAllOfItsRange.kt");

/// `NativeAtomicAddAndGetEvaluatesDeltaTwice`: `addAndGet` on an `Int` and a `Long` atomic, each
/// delta recording its evaluation.
const ATOMIC_ADD_AND_GET: &str = include_str!("kotlinc_defects/nativeAtomicAddAndGet.kt");

/// `JavaRenamedBuiltinEntryOverridesJavaMember`: a Java `CharSequence` whose `charAt` realizes
/// `get`, beside a `get(int)` of its own.
const BOTH_GET_AND_CHAR_AT: &str = "public class Both implements CharSequence {\n\
    \x20   public int length() { return 1; }\n\
    \x20   public char charAt(int index) { return 'c'; }\n\
    \x20   public char get(int index) { return 'g'; }\n\
    \x20   public CharSequence subSequence(int start, int end) { return \"\"; }\n\
    \x20   public String toString() { return \"Both\"; }\n\
    }\n";

/// A Kotlin subclass of [`BOTH_GET_AND_CHAR_AT`] reads the Java `get` through itself and through
/// `Both`, then the builtin `get` through `CharSequence`.
const RENAMED_BUILTIN_OVER_JAVA_MEMBER: &str = "class Inherits : Both()\n\
    fun box(): String {\n\
    \x20   val inherits = Inherits()\n\
    \x20   val both: Both = inherits\n\
    \x20   val sequence: CharSequence = inherits\n\
    \x20   return \"\" + inherits.get(0) + both.get(0) + sequence[0]\n\
    }\n";

/// A platform module's class over the class of a library its common module depends on. Compiled
/// with `-Xseparate-kmp-compilation`, kotlinc-native crashes actualizing the application's
/// fragments (KT-89466); compiled the way kotlinc's own Native box runner compiles a unit, with its
/// fragments together, it builds the program.
const PLATFORM_CLASS_OVER_LIBRARY_CLASS: &str = r#"// LANGUAGE: +MultiPlatformProjects

// MODULE: lib-common
class Some(val origin: String = "common")

object Single {
    fun origin(): String = "common"
}

// MODULE: lib-platform()()(lib-common)

// MODULE: app-common(lib-common)
fun accept(s: Some) {}

// MODULE: app-platform(lib-platform)()(app-common)
class Some(val origin: String = "platform")

object Single {
    fun origin(): String = "platform"
}

fun box(): String {
    val some: Any = Some()
    if (some !is Some) return "type test"
    if (Single.origin() != "platform") return "object"
    return if (Some().origin == "platform") "OK" else "constructor"
}
"#;

const INTEGER_DIVISION_BY_ZERO_MESSAGE: &str =
    include_str!("kotlinc_defects/integerDivisionByZeroMessage.kt");

/// `LinkBindsASignatureToTheLastLibraryDeclaringIt`: two libraries each declare `shared.answer`,
/// under different parameter names, and each of two others calls its own dependency's by name.
/// kotlinc-native orders the final module's libraries `first, viaFirst, second, viaSecond`, so
/// both calls reach `second`'s.
const EQUAL_SIGNATURES_OF_TWO_LIBRARIES: &str =
    include_str!("kotlinc_defects/equalSignaturesOfTwoLibraries.kt");

/// The program that shows `quirk`, for a defect or a platform behavior. Every quirk is named, so a
/// new one has to say here which program shows it, unless it is an output detail.
fn defect(quirk: Quirk) -> Option<Defect> {
    match quirk {
        Quirk::NativeIntegerDivisionByZeroHasNoMessage => Some(Defect {
            platforms: &[Platform::Native],
            fixed_on: &[Platform::Jvm],
            source: INTEGER_DIVISION_BY_ZERO_MESSAGE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("<null>".to_string()),
            fixed: Outcome::Answer("/ by zero".to_string()),
        }),
        Quirk::WasmIntegerDivisionByZeroHasPlatformMessage => Some(Defect {
            platforms: &[Platform::WasmJs, Platform::WasmWasi],
            fixed_on: &[Platform::Jvm],
            source: INTEGER_DIVISION_BY_ZERO_MESSAGE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("Division by zero".to_string()),
            fixed: Outcome::Answer("/ by zero".to_string()),
        }),
        Quirk::VarargReferenceTakesTypeVariableInputAsElement => Some(Defect {
            platforms: &[Platform::Jvm],
            fixed_on: &[],
            source: VARARG_REFERENCE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("1".to_string()),
            fixed: Outcome::Answer("2".to_string()),
        }),
        Quirk::NullFunctionValueConvertsToAdapter => Some(Defect {
            platforms: &[Platform::Jvm],
            fixed_on: &[],
            source: NULL_FUNCTION_VALUE_CONVERSION,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("adapter:null".to_string()),
            fixed: Outcome::Answer("null".to_string()),
        }),
        Quirk::NullTypeParameterFunctionValueIsDereferenced => Some(Defect {
            platforms: &[Platform::Jvm],
            fixed_on: &[],
            source: NULL_TYPE_PARAMETER_FUNCTION_VALUE_CONVERSION,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("NPE".to_string()),
            fixed: Outcome::Answer("null".to_string()),
        }),
        Quirk::ContextArgumentEvaluatedBeforeExtensionReceiver => Some(Defect {
            platforms: &[Platform::Jvm],
            fixed_on: &[],
            source: CONTEXT_ARGUMENT_ORDER,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("crv".to_string()),
            fixed: Outcome::Answer("rcv".to_string()),
        }),
        Quirk::ArrayListAddAllGrowsBeforeReadingItsArgument => Some(Defect {
            platforms: &[Platform::Native, Platform::WasmJs, Platform::WasmWasi],
            fixed_on: &[Platform::Jvm],
            source: LIST_ADD_ALL_OF_ITS_RANGE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("raised [1, 2, 3, null, null]".to_string()),
            fixed: Outcome::Answer("appended [1, 2, 3, 1, 2]".to_string()),
        }),
        Quirk::NullReceiverIsNotChecked => Some(Defect {
            platforms: &[Platform::Native],
            fixed_on: &[Platform::Jvm],
            source: include_str!("kotlinc_defects/nullReceiverMemberCall.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Signal(libc::SIGSEGV),
            fixed: Outcome::Answer("NullPointerException".to_string()),
        }),
        Quirk::NativeClassInitializesAlone => Some(Defect {
            platforms: &[Platform::Native],
            fixed_on: &[Platform::Jvm],
            source: CLASS_INITIALIZATION_ORDER,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("aDB".to_string()),
            fixed: Outcome::Answer("BDa".to_string()),
        }),
        Quirk::WasmClassInitializesInItsConstructor => Some(Defect {
            platforms: &[Platform::WasmJs, Platform::WasmWasi],
            fixed_on: &[Platform::Jvm],
            source: CLASS_INITIALIZATION_ORDER,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("aBD".to_string()),
            fixed: Outcome::Answer("BDa".to_string()),
        }),
        Quirk::JavaRenamedBuiltinEntryOverridesJavaMember => Some(Defect {
            platforms: &[Platform::Jvm],
            fixed_on: &[],
            source: RENAMED_BUILTIN_OVER_JAVA_MEMBER,
            java: &[("Both.java", BOTH_GET_AND_CHAR_AT)],
            separate_fragments: false,
            with_defect: Outcome::Answer("ccc".to_string()),
            fixed: Outcome::Answer("ggc".to_string()),
        }),
        Quirk::LinkBindsASignatureToTheLastLibraryDeclaringIt => Some(Defect {
            platforms: &[Platform::Native],
            fixed_on: &[],
            source: EQUAL_SIGNATURES_OF_TWO_LIBRARIES,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("second/second second/second".to_string()),
            fixed: Outcome::Answer("first/first second/second".to_string()),
        }),
        Quirk::SeparateKmpCompilationCannotActualizeAFragmentLibraryClass => Some(Defect {
            platforms: &[Platform::Native],
            fixed_on: &[],
            source: PLATFORM_CLASS_OVER_LIBRARY_CLASS,
            java: &[],
            separate_fragments: true,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
        }),
        Quirk::NativeAtomicAddAndGetEvaluatesDeltaTwice => Some(Defect {
            platforms: &[Platform::Native],
            fixed_on: &[],
            source: ATOMIC_ADD_AND_GET,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("aabb 3 3 3 3".to_string()),
            fixed: Outcome::Answer("ab 3 3 3 3".to_string()),
        }),
        Quirk::NotNullOperatorDropsIntersectionApproximation
        | Quirk::TailrecDotlessCallReportedAtOperator
        | Quirk::TailrecUnitObjectReturnFollowsCall
        | Quirk::TailrecElvisLeftOperandIsTail
        | Quirk::FragmentSessionIgnoresNonKlibDependency
        | Quirk::FragmentSessionLacksJvmStandardLibrary
        | Quirk::ReturnValueCheckerHasNoDefaultMode => None,
    }
}

/// Every defect, with what the reference release gives for its program.
fn defects() -> Vec<(Quirk, Defect, Outcome)> {
    let release = ReferenceProfile::of_release(krusty::kotlin_version::environment_release());
    Quirk::ALL
        .iter()
        .filter_map(|&quirk| {
            let defect = defect(quirk)?;
            let reference = if release.has(quirk) {
                defect.with_defect.clone()
            } else {
                defect.fixed.clone()
            };
            Some((quirk, defect, reference))
        })
        .collect()
}

#[test]
fn every_fixable_quirk_and_only_one_has_a_program() {
    for &quirk in Quirk::ALL {
        assert_eq!(
            defect(quirk).is_some(),
            quirk.kind() != QuirkKind::Output,
            "{quirk:?}"
        );
    }
}

/// kotlinc gives the defect's outcome where the table says the release has it, and the fixed one
/// elsewhere.
#[test]
fn kotlinc_has_each_defect_in_the_releases_the_table_names() {
    for (quirk, defect, reference) in defects() {
        for &platform in defect.platforms {
            if let Some(outcome) = kotlinc_outcome(platform, &defect) {
                assert_eq!(
                    outcome,
                    reference,
                    "{quirk:?} on {platform:?} kotlinc {}",
                    krusty::kotlin_version::environment_release()
                );
            }
        }
    }
}

#[test]
fn krusty_reproduces_each_defect_by_default() {
    for (quirk, defect, reference) in defects() {
        for &platform in defect.platforms {
            if let Some(outcome) = krusty_outcome(platform, &defect, &[]) {
                assert_eq!(outcome, reference, "{quirk:?} on {platform:?}");
            }
        }
    }
}

/// The flag of the quirk's kind fixes it, alone or naming it; the other kind's flag does not.
#[test]
fn the_flag_of_each_quirks_kind_fixes_it() {
    for (quirk, defect, reference) in defects() {
        let flag = quirk
            .kind()
            .fix_argument()
            .expect("a fixable quirk has a flag");
        let other = [QuirkKind::Defect, QuirkKind::PlatformBehavior]
            .into_iter()
            .find(|&kind| kind != quirk.kind())
            .and_then(QuirkKind::fix_argument)
            .expect("the other fixable kind has a flag");
        let named = format!("{flag}={}", quirk.name());
        for &platform in defect.platforms {
            for arguments in [flag, named.as_str()] {
                if let Some(outcome) = krusty_outcome(platform, &defect, &[arguments]) {
                    assert_eq!(
                        outcome, defect.fixed,
                        "{quirk:?} on {platform:?} {arguments}"
                    );
                }
            }
            if let Some(outcome) = krusty_outcome(platform, &defect, &[other]) {
                assert_eq!(outcome, reference, "{quirk:?} on {platform:?} {other}");
            }
        }
    }
}

/// On a platform without the quirk, such as the JVM for a platform behavior, kotlinc and krusty
/// already give the fixed outcome.
#[test]
fn the_fix_is_what_the_platforms_without_the_defect_give() {
    for (quirk, defect, _) in defects() {
        for &platform in defect.fixed_on {
            for outcome in [
                kotlinc_outcome(platform, &defect),
                krusty_outcome(platform, &defect, &[]),
            ]
            .into_iter()
            .flatten()
            {
                assert_eq!(outcome, defect.fixed, "{quirk:?} on {platform:?}");
            }
        }
    }
}

#[test]
fn a_null_unsigned_array_carrier_follows_the_platform_oracle() {
    let defect = Defect {
        platforms: &[Platform::Native],
        fixed_on: &[Platform::Jvm],
        source: include_str!("kotlinc_defects/nullUnsignedArrayCarrier.kt"),
        java: &[],
        separate_fragments: false,
        with_defect: Outcome::Answer("null carrier".to_string()),
        fixed: Outcome::Answer("NullPointerException".to_string()),
    };
    assert_eq!(
        kotlinc_outcome(Platform::Jvm, &defect),
        Some(defect.fixed.clone())
    );
    if let Some(reference) = kotlinc_outcome(Platform::Native, &defect) {
        assert_eq!(reference, defect.with_defect);
    }
    if let Some(default) = krusty_outcome(Platform::Native, &defect, &[]) {
        assert_eq!(default, defect.with_defect);
        let key = "-Xjvm-platform-behavior=NullReceiverIsNotChecked";
        assert_eq!(
            krusty_outcome(Platform::Native, &defect, &[key]),
            Some(defect.fixed)
        );
    }
}

/// kotlinc's outcome for `source` on `platform`; `None` where kotlinc-native is neither provisioned
/// nor recorded, or the kotlinc distribution has no Kotlin/Wasm compiler.
fn kotlinc_outcome(platform: Platform, defect: &Defect) -> Option<Outcome> {
    let source = defect.source;
    match platform {
        Platform::Jvm => {
            let java = java_classes(defect);
            let mut arguments = common::language_directives::kotlinc_args(source);
            if let Some(java) = &java {
                arguments.extend(["-cp".to_string(), path_text(java)]);
            }
            let (code, _) = common::reference_compiler_run(&[("Main.kt", source)], &arguments);
            Some(if code != 0 {
                Outcome::Rejected
            } else {
                Outcome::Answer(common::kotlinc_box_result_with_classpath(
                    source,
                    java.as_slice(),
                ))
            })
        }
        Platform::Native if source.contains("// MODULE:") => {
            let compilation = fragment_compilation(defect);
            common::kotlin_native_multimodule_outcome_with(source, compilation).map(|outcome| {
                match outcome {
                    common::NativeModulesOutcome::Answer(answer) => Outcome::Answer(answer),
                    common::NativeModulesOutcome::Rejected(_) => Outcome::Rejected,
                }
            })
        }
        Platform::Native => common::kotlin_native_box_run_with(source, &language_arguments(source))
            .map(|run| match run {
                common::NativeBoxRun::Answer(answer) => Outcome::Answer(answer),
                common::NativeBoxRun::Signal(signal) => Outcome::Signal(signal),
            }),
        Platform::WasmJs => kotlinc_wasm_outcome(CompilationTarget::WasmJs, source),
        Platform::WasmWasi => kotlinc_wasm_outcome(CompilationTarget::WasmWasi, source),
    }
}

fn kotlinc_wasm_outcome(target: CompilationTarget, source: &str) -> Option<Outcome> {
    let work = common::scratch_dir().expect("allocate the Kotlin/Wasm fixture");
    let path = work.join("box.kt");
    std::fs::write(&path, format!("{source}\nfun main() {{ print(box()) }}\n"))
        .expect("write the Kotlin/Wasm fixture");
    let arguments = language_arguments(source);
    let run = if arguments.is_empty() {
        crate::reference_wasm_program::run_wasm_reference_program(target, &work, &[path])
    } else {
        crate::reference_wasm_program::run_wasm_reference_program_with(
            target,
            &work,
            &[path],
            &arguments,
        )
    };
    let _ = std::fs::remove_dir_all(&work);
    Some(match run? {
        Ok(answer) => Outcome::Answer(answer.trim_end_matches('\n').to_string()),
        Err(error) if error.starts_with("reference KLIB:") => Outcome::Rejected,
        Err(error) => panic!("kotlinc {target:?}: {error}"),
    })
}

/// Compile `source` for `platform` with the krusty CLI under `arguments` and run its `box()`;
/// `None` for Native where this host links no Native program, and for Kotlin/Wasm, which the Wasm
/// lane checks (see the module documentation).
fn krusty_outcome(platform: Platform, defect: &Defect, arguments: &[&str]) -> Option<Outcome> {
    match platform {
        Platform::Jvm => Some(krusty_jvm_outcome(defect, arguments)),
        Platform::Native => {
            krusty_native_outcome(defect.source, fragment_compilation(defect), arguments)
        }
        Platform::WasmJs | Platform::WasmWasi => None,
    }
}

/// The directory javac compiles `defect`'s Java sources into, when it has any.
fn java_classes(defect: &Defect) -> Option<std::path::PathBuf> {
    if defect.java.is_empty() {
        return None;
    }
    let sources = defect
        .java
        .iter()
        .map(|(name, text)| (name.to_string(), text.to_string()))
        .collect::<Vec<_>>();
    let (classes, _) = common::javac_compile(&sources, &[]).expect("javac compiles the Java");
    Some(classes)
}

/// The `-XXLanguage` arguments of `source`'s `// LANGUAGE:` directives, which every compiler of
/// the program is given.
fn language_arguments(source: &str) -> Vec<String> {
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("// LANGUAGE:"))
        .flat_map(str::split_whitespace)
        .map(|token| format!("-XXLanguage:{}", token.trim_end_matches(',')))
        .collect()
}

fn path_text(path: &Path) -> String {
    path.to_str().expect("UTF-8 path").to_string()
}

fn krusty_jvm_outcome(defect: &Defect, arguments: &[&str]) -> Outcome {
    let source = defect.source;
    let java = java_classes(defect);
    let work = common::scratch_dir().expect("allocate the CLI fixture");
    let path = work.join("Main.kt");
    let output = work.join("out");
    std::fs::write(&path, source).expect("write the CLI fixture");
    let result = std::process::Command::new(common::krusty_binary())
        .args(["-d", output.to_str().expect("UTF-8 output"), "-no-reflect"])
        .args(
            java.iter()
                .flat_map(|java| ["-cp".to_string(), path_text(java)]),
        )
        .args(language_arguments(source))
        .args(arguments)
        .arg(&path)
        .output()
        .expect("run the krusty CLI");
    if !result.status.success() {
        let _ = std::fs::remove_dir_all(work);
        return Outcome::Rejected;
    }
    let mut classes = Vec::new();
    collect_classes(&output, &output, &mut classes);
    let _ = std::fs::remove_dir_all(work);
    let box_class = common::find_box_class(&classes).expect("a box() class");
    let mut classpath = vec![common::stdlib_jar()];
    classpath.extend(java);
    Outcome::Answer(common::run_box(&classes, &box_class, &classpath).expect("box() answers"))
}

#[test]
fn native_signed_long_remainder_messages_follow_the_platform_and_jvm_oracles() {
    let source = include_str!("kotlinc_defects/longRemainderByZeroMessage.kt");
    let Some(native) = common::kotlin_native_box(source) else {
        return;
    };
    let Some(product) = krusty_native_outcome(source, common::FragmentCompilation::Together, &[])
    else {
        return;
    };
    assert_eq!(product, Outcome::Answer(native));
    let jvm = common::kotlinc_box_result(source);
    let named = format!(
        "-Xjvm-platform-behavior={}",
        Quirk::NativeIntegerDivisionByZeroHasNoMessage.name()
    );
    assert_eq!(
        krusty_native_outcome(source, common::FragmentCompilation::Together, &[&named]),
        Some(Outcome::Answer(jvm))
    );
}

/// How a program's fragments are compiled: together, unless the defect shows only one session per
/// fragment.
fn fragment_compilation(defect: &Defect) -> common::FragmentCompilation {
    if defect.separate_fragments {
        common::FragmentCompilation::Separate
    } else {
        common::FragmentCompilation::Together
    }
}

fn krusty_native_outcome(
    source: &str,
    compilation: common::FragmentCompilation,
    arguments: &[&str],
) -> Option<Outcome> {
    krusty_native_outcome_and_diagnostics(source, compilation, arguments)
        .map(|(outcome, _)| outcome)
}

/// [`krusty_native_outcome`], with the compiler's complete stderr.
fn krusty_native_outcome_and_diagnostics(
    source: &str,
    compilation: common::FragmentCompilation,
    arguments: &[&str],
) -> Option<(Outcome, String)> {
    let target = krusty_native::NativeTarget::host()?;
    if !krusty_native::can_link(target) {
        return None;
    }
    let work = common::scratch_dir().expect("allocate the Native fixture");
    let program = krusty_native_program(&work, source, compilation);
    let outcome = program.map(|program| {
        let result = std::process::Command::new(common::krusty_binary())
            .arg("kotlinc-native")
            .args(language_arguments(source))
            .args(common::kotlin_native_directive_arguments(source))
            .args(arguments)
            .args(&program.arguments)
            .args(&program.sources)
            .args(&program.standard_library)
            .args(
                program
                    .libraries
                    .iter()
                    .flat_map(|library| [std::ffi::OsStr::new("-l"), library.as_os_str()]),
            )
            .arg("-o")
            .arg(work.join("program"))
            .output()
            .expect("run krusty kotlinc-native");
        let diagnostics = String::from_utf8_lossy(&result.stderr)
            .replace(work.to_string_lossy().as_ref(), "<work>");
        if !result.status.success() {
            return (Outcome::Rejected, diagnostics);
        }
        let run = std::process::Command::new(work.join("program.kexe"))
            .output()
            .expect("run the krusty Native program");
        if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&run.status) {
            return (Outcome::Signal(signal), diagnostics);
        }
        assert!(
            run.status.success(),
            "the krusty Native program exited with {}:\n{}",
            run.status,
            String::from_utf8_lossy(&run.stderr)
        );
        let stdout = String::from_utf8(run.stdout).expect("box() answers text");
        let answer = match stdout.split_once(krusty::backend::BOX_RESULT_FRAME) {
            Some((_, answer)) => answer.to_string(),
            None => stdout,
        };
        (Outcome::Answer(answer), diagnostics)
    });
    let _ = std::fs::remove_dir_all(&work);
    outcome
}

/// What krusty compiles for a Native program: its sources and the KLIBs it links, with the fragment
/// structure and standard library arguments its fragments are compiled under.
struct KrustyNativeProgram {
    sources: Vec<std::path::PathBuf>,
    libraries: Vec<std::path::PathBuf>,
    arguments: Vec<std::ffi::OsString>,
    standard_library: Vec<std::ffi::OsString>,
}

/// The program krusty compiles `source` as, under `work`. A `// MODULE:` graph's other modules are
/// KLIBs kotlinc-native builds, as a program's libraries are: `None` when kotlin-native is not
/// provisioned. Their order is the oracle's.
fn krusty_native_program(
    work: &Path,
    source: &str,
    compilation: common::FragmentCompilation,
) -> Option<KrustyNativeProgram> {
    if source.contains("// MODULE:") {
        let program = common::kotlin_native_module_klibs(&work.join("modules"), source)?;
        return Some(KrustyNativeProgram {
            arguments: program.fragment_arguments(compilation).to_vec(),
            standard_library: program.standard_library_arguments(compilation),
            sources: program.sources,
            libraries: program.libraries,
        });
    }
    let path = work.join("box.kt");
    std::fs::write(&path, format!("{source}\nfun main() {{ print(box()) }}\n"))
        .expect("write the Native fixture");
    Some(KrustyNativeProgram {
        sources: vec![path],
        libraries: Vec::new(),
        arguments: Vec::new(),
        standard_library: Vec::new(),
    })
}

fn collect_classes(root: &Path, dir: &Path, classes: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(dir).expect("read the output").flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_classes(root, &path, classes);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "class")
        {
            let name = path
                .strip_prefix(root)
                .expect("under the output")
                .with_extension("")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            classes.push((name, std::fs::read(&path).expect("read a class")));
        }
    }
}

/// kotlinc-native runs [`PLATFORM_CLASS_OVER_LIBRARY_CLASS`] when the oracle compiles each unit's
/// fragments together, as kotlinc's own Native box runner does: the KT-89466 crash belongs to
/// separate KMP compilation, which that runner never uses.
#[test]
fn kotlinc_native_actualizes_a_platform_class_over_a_library_class_like_its_own_runner() {
    if let Some(outcome) =
        common::kotlin_native_multimodule_outcome(PLATFORM_CLASS_OVER_LIBRARY_CLASS)
    {
        assert_eq!(
            outcome,
            common::NativeModulesOutcome::Answer("OK".to_string())
        );
    }
}

/// With one session per fragment, kotlinc-native crashes actualizing the application's fragments
/// (KT-89466) in every release the table says has the defect.
#[test]
fn kotlinc_native_cannot_actualize_a_platform_class_over_a_fragment_library_class() {
    let Some(outcome) = common::kotlin_native_multimodule_outcome_with(
        PLATFORM_CLASS_OVER_LIBRARY_CLASS,
        common::FragmentCompilation::Separate,
    ) else {
        return;
    };
    let has_defect = ReferenceProfile::of_release(krusty::kotlin_version::environment_release())
        .has(Quirk::SeparateKmpCompilationCannotActualizeAFragmentLibraryClass);
    assert_eq!(
        outcome,
        if has_defect {
            common::NativeModulesOutcome::Rejected(
                "exception: java.util.NoSuchElementException: Key Module <app-platform> is \
                 missing in the map."
                    .to_string(),
            )
        } else {
            common::NativeModulesOutcome::Answer("OK".to_string())
        }
    );
}

/// krusty declines the class by default, naming what kotlinc-native fails on, and links it, as a
/// release without the defect does, under `-Xfix-kotlinc-defects`.
#[test]
fn krusty_declines_a_platform_class_over_a_fragment_library_class_unless_the_defect_is_fixed() {
    let compilation = common::FragmentCompilation::Separate;
    let Some((default, diagnostics)) =
        krusty_native_outcome_and_diagnostics(PLATFORM_CLASS_OVER_LIBRARY_CLASS, compilation, &[])
    else {
        return;
    };
    assert_eq!(default, Outcome::Rejected);
    assert_eq!(
        diagnostics,
        "<work>/modules/module-0001/source-0001/app-platform.kt:18:1: error: the platform \
         fragment's class `Single` redeclares one of the library `lib-platform`, which a common \
         fragment depends on: kotlinc-native cannot actualize it with -Xseparate-kmp-compilation \
         and fails with `Key Module <program> is missing in the map` (KT-89466)\nobject Single {\n^\n"
    );
    assert_eq!(
        krusty_native_outcome(
            PLATFORM_CLASS_OVER_LIBRARY_CLASS,
            compilation,
            &[QuirkKind::Defect.fix_argument().expect("a defect flag")]
        ),
        Some(Outcome::Answer("OK".to_string()))
    );
}
