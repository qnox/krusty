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
//! requires them to give what kotlinc-wasm gives. It also pins kotlinc-wasm's answer for a
//! `// MODULE:` graph, whose program it links from kotlinc-wasm's own KLIBs. No krusty entry
//! point compiles Kotlin/Wasm under a fix flag yet.
//!
//! A Native runtime detail ([`QuirkKind::NativeRuntime`]) is the other way round: kotlinc-native
//! has it, krusty's runtime leaves it out by default, and `-Xkotlinc-native-runtime` reproduces
//! it. Each has a program in `tests/kotlinc_native_runtime/`.

use std::path::Path;

use krusty::compilation_target::CompilationTarget;
use krusty::conformance::{prepare_test_source, TestTarget};
use krusty::kotlin_version::{
    environment_release, KotlinVersion, KotlincPlatform, Quirk, QuirkFixes, QuirkKind,
    ReferenceProfile,
};

use super::common;

/// What compiling a program and running its `box()` gives.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    /// The compiler reports an error.
    Rejected,
    /// `box()`'s answer.
    Answer(String),
    /// `box()`'s answer on the JVM, and its answer on every other platform.
    JvmOrElse(&'static str, &'static str),
    /// The program dies of a signal instead of answering.
    Signal(i32),
    /// The Kotlin/Wasm program traps instead of answering.
    Trap,
    /// The Kotlin/Wasm program ends with an uncaught Kotlin exception instead of answering.
    Uncaught,
}

impl Outcome {
    /// The outcome on `platform`.
    fn on(&self, platform: KotlincPlatform) -> Outcome {
        match (self, platform) {
            (Outcome::JvmOrElse(jvm, _), KotlincPlatform::Jvm) => Outcome::Answer((*jvm).into()),
            (Outcome::JvmOrElse(_, other), _) => Outcome::Answer((*other).into()),
            _ => self.clone(),
        }
    }
}

/// A program that a defect makes kotlinc compile wrongly, or that a platform behavior makes a
/// platform's kotlinc compile otherwise than kotlinc on the JVM.
struct Defect {
    /// Platforms whose own kotlinc and library already give the fixed outcome.
    fixed_on: &'static [KotlincPlatform],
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
    /// The program that shows the quirk on Kotlin/Wasm, where `source` does not.
    wasm: Option<WasmShowing>,
    /// Outcomes of remaining quirks, in order, when this fixture's main quirk is absent.
    /// A missing answer means that quirk rejects the program.
    otherwise: &'static [(Quirk, Option<&'static str>)],
}

impl Defect {
    fn outcome_after_fix(&self, has: impl Fn(Quirk) -> bool) -> Outcome {
        for &(quirk, answer) in self.otherwise {
            if has(quirk) {
                return answer.map_or(Outcome::Rejected, |answer| {
                    Outcome::Answer(answer.to_owned())
                });
            }
        }
        self.fixed.clone()
    }
}

/// A program that shows a quirk on Kotlin/Wasm only while the release also has another quirk,
/// which is what lets the program reach the behavior there.
struct WasmShowing {
    source: &'static str,
    /// What kotlinc-wasm gives while the release has the quirk.
    with_defect: Outcome,
    /// The quirk the program reaches the behavior through.
    through: Quirk,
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

/// A class's `companion { … }` block properties and its `companion object` initialize in program
/// order from 2.5; before, every block property is stored before the companion's initializer body.
const CLASS_STATICS_AROUND_COMPANION: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
    var log = \"\"\n\
    fun l(s: String): String { log += s; return s }\n\
    class A {\n\
    \x20   companion { val b1 = l(\"b1\") }\n\
    \x20   companion object { val o1 = l(\"o1\") }\n\
    \x20   companion { val b2 = l(\"b2\") }\n\
    }\n\
    fun box(): String { A.b1; return log }\n";

/// `NativeClassInitializesAlone` and `WasmClassInitializesInItsConstructor`: a subclass is
/// constructed from an argument; `box()` reports the order its superclass's statics, its own and
/// the argument ran in.
const CLASS_INITIALIZATION_ORDER: &str =
    include_str!("kotlinc_defects/classInitializationOrder.kt");

/// `WasmKeepsDefaultFieldInitializers`: a superclass constructor writes a subclass's fields through
/// an override before the subclass's own zero and `null` initializers would run.
const DEFAULT_FIELD_INITIALIZERS: &str =
    include_str!("kotlinc_defects/wasmDefaultFieldInitializer.kt");

/// `ArrayListAddAllGrowsBeforeReadingItsArgument`: a list appends, and inserts at an index, a
/// range of itself.
const LIST_ADD_ALL_OF_ITS_RANGE: &str = include_str!("kotlinc_defects/listAddAllOfItsRange.kt");

/// `InlineObjectFieldKeepsOriginalNestedType`: the object the call regenerates stores a nested
/// object of its own type, which its field does not name.
const INLINE_OBJECT_NESTED_FIELD: &str = r#"inline fun <reified T> untyped(): Any = object {
    val type = T::class
    val nested = object {}
}

fun box(): String = if (untyped<Int>() is Any) "OK" else "untyped"
"#;

/// `NativeAtomicAddAndGetEvaluatesDeltaTwice`: `addAndGet` on an `Int` and a `Long` atomic, each
/// delta recording its evaluation.
const ATOMIC_ADD_AND_GET: &str = include_str!("kotlinc_defects/nativeAtomicAddAndGet.kt");

/// `WasmAtomicArrayAnswersItsSize`: the `size` of each kind of atomic array, and an element
/// indexed by one.
const ATOMIC_ARRAY_SIZE: &str = include_str!("kotlinc_defects/wasmAtomicArraySize.kt");

/// `WasmLambdaRunInitializesItsFile`: a lambda of a class declared in a file with a top-level
/// property runs, and the file's initializers run with it.
const LAMBDA_RUN_IN_A_FILE: &str = include_str!("kotlinc_defects/lambdaRunInitializesItsFile.kt");

/// `ArrayLiteralReadsSpreadsWhenFilled`: a later operand of an array literal writes to the array an
/// earlier operand spreads.
const SPREAD_CHANGED_BY_A_LATER_OPERAND: &str =
    include_str!("kotlinc_defects/arrayLiteralSpreadReadWhenFilled.kt");

/// `StringCompareToAnswersOnlyTheSign`: two orders whose differences are not one.
const STRING_ORDER_MAGNITUDE: &str = include_str!("kotlinc_defects/stringCompareToSign.kt");

/// `StringBuilderReversedRangeIsIllegalArgument`: a builder sliced from past the end of the range.
const BUILDER_REVERSED_RANGE: &str = include_str!("kotlinc_defects/stringBuilderReversedRange.kt");

/// `SuspendFunctionCastChecksSuspendInterface`: an ordinary one-argument function value cast to a
/// suspend function type of no arguments.
const ORDINARY_FUNCTION_AS_SUSPEND: &str = include_str!("kotlinc_defects/suspendFunctionCast.kt");

/// `NullCastToNonNullTypeIsClassCast`: `null` cast to an interface type.
const NULL_CAST_TO_NON_NULL_TYPE: &str = include_str!("kotlinc_defects/nullCastToNonNullType.kt");

/// `NullCastToNonNullTypeParameterIsUnchecked`: `null` cast to a type parameter bounded by `Any`.
const NULL_CAST_TO_NON_NULL_TYPE_PARAMETER: &str =
    include_str!("kotlinc_defects/nullCastToNonNullTypeParameter.kt");

/// `NullablePrimitiveUnboxTraps`: a null `Array<Int?>` element unboxed to `Int`.
const NULL_ARRAY_ELEMENT_UNBOX: &str = include_str!("kotlinc_defects/nullArrayElementUnbox.kt");

/// `ReadOnlyCollectionIsNoMutableCollection`: a read-only `listOf` asked whether it is a
/// `MutableList`.
const READ_ONLY_LIST_IS_MUTABLE_LIST: &str =
    include_str!("kotlinc_defects/readOnlyListIsMutableList.kt");

/// Every write a `MutableList` has, tried on read-only lists that pass `is MutableList`.
const READ_ONLY_LIST_REFUSES_WRITES: &str =
    include_str!("kotlinc_defects/readOnlyListRefusesWrites.kt");

/// `FunctionReferenceEqualityAsksItsReceiver`: a bound reference compared with itself, over a
/// receiver that is equal to nothing.
const REFERENCE_SELF_EQUALITY: &str =
    include_str!("kotlinc_defects/functionReferenceSelfEquality.kt");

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

/// `WasmFloatingPointTextIsNotConstantFolded`: a body template over `1e-5`.
const FLOATING_POINT_TEMPLATE_TEXT: &str =
    include_str!("kotlinc_defects/floatingPointTemplateText.kt");

const INTEGER_DIVISION_BY_ZERO_MESSAGE: &str =
    include_str!("kotlinc_defects/integerDivisionByZeroMessage.kt");

/// `WhileBreakPublishesFalseEdge`: `while (x !is String) break` then `(x as? String)`, and the
/// `do`/`while` form `afterDoBreak`, which kotlinc-native answers the same way before 2.5.
const WHILE_BREAK_FALSE_EDGE: &str = "fun afterDoBreak(x: Any): String {\n\
    do { break } while (x !is String)\n\
    return (x as? String) ?: \"kept\"\n\
}\n\
fun afterBreak(x: Any): String {\n\
    while (x !is String) break\n\
    return (x as? String) ?: \"kept\"\n\
}\n\
fun afterReassign(x: Any): String {\n\
    var y = x\n\
    while (y !is String) break\n\
    y = 2\n\
    return (y as? String) ?: \"kept\"\n\
}\n\
fun afterJoin(x: Any): String {\n\
    var y = x\n\
    if (y == x) {\n\
        while (y !is String) break\n\
    }\n\
    return (y as? String) ?: \"kept\"\n\
}\n\
fun afterInner(x: Any): String {\n\
    while (x !is String) break\n\
    fun inner(): String = (x as? String) ?: \"kept\"\n\
    return inner()\n\
}\n\
fun afterClosure(x: Any): String {\n\
    var y: Any = x\n\
    while (y !is String) break\n\
    val g = { y = 2 }\n\
    g()\n\
    return (y as? String) ?: \"kept\"\n\
}\n\
fun box(): String {\n\
    if (afterReassign(1) != \"kept\") return \"reassign\"\n\
    if (afterJoin(1) != \"kept\") return \"join\"\n\
    if (afterInner(1) != \"kept\") return \"inner\"\n\
    if (afterClosure(1) != \"kept\") return \"closure\"\n\
    return afterBreak(1) + \"/\" + afterDoBreak(1)\n\
}\n";

/// `LinkBindsASignatureToTheLastLibraryDeclaringIt`: two libraries each declare `shared.answer`,
/// under different parameter names, and each of two others calls its own dependency's by name.
/// kotlinc-native orders the final module's libraries `first, viaFirst, second, viaSecond`, so
/// both calls reach `second`'s. From 2.5 it keeps the first library's non-inline declaration
/// (`NativeLinkBindsANonInlineSignatureToTheFirstLibraryDeclaringIt`) and expands an inline one
/// from its own library. `LinkBindsASignatureToTheFirstLibraryDeclaringIt`: kotlinc-wasm's
/// program lists `first` first. From 2.5 each inline call expands its bound declaration.
const EQUAL_SIGNATURES_OF_TWO_LIBRARIES: &str =
    include_str!("kotlinc_defects/equalSignaturesOfTwoLibraries.kt");

/// `InterfaceBlockPropertyFieldIsPrivateStatic`: a stored property of an interface's
/// `companion { … }` block, which the JVM only admits in a class of its own.
const INTERFACE_BLOCK_STORED_PROPERTY: &str = "// LANGUAGE: +CompanionBlocksAndExtensions\n\
    interface Source {\n\
    \x20   companion {\n\
    \x20       var current: String = \"O\"\n\
    \x20       val fixed: String = \"K\"\n\
    \x20   }\n\
    }\n\
    fun box(): String {\n\
    \x20   Source.current += \"\"\n\
    \x20   return Source.current + Source.fixed\n\
    }\n";

/// The program that shows `quirk`, for a defect or a platform behavior. Every quirk is named, so a
/// new one has to say here which program shows it, unless it is an output detail.
fn defect(quirk: Quirk) -> Option<Defect> {
    match quirk {
        Quirk::CopiedBoundReferenceDelegateStoreIsDropped => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/copiedBoundReferenceDelegateStore.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("NPE".to_string()),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::AliasSamConstructorSkipsInferredBound => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/aliasSamConstructorSkipsInferredBound.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::JvmOrElse("failed to link", "accepted"),
            fixed: Outcome::Rejected,
            wasm: None,
            otherwise: &[],
        }),
        Quirk::JvmContextualReferenceBindingSeveralValuesCrashes => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/contextualReferenceBindsSeveralValues.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::JvmCompanionExtensionUseFromDependencyFailsToLower => Some(Defect {
            fixed_on: &[],
            source: include_str!("box_regressions/multimodule/companionExtensionsFromDependency.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::JvmSamLambdaBoundErasedSlotFailsToLink => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/samLambdaBoundErasedSlot.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(
                "ERROR:BootstrapMethodError:bootstrap method initialization exception <- \
                 LambdaConversionException:Type mismatch for lambda argument 0: interface Left is \
                 not convertible to interface Right"
                    .to_string(),
            ),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::ContextSensitiveResolutionStopsAtClassifierWithoutValue => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/contextSensitiveClassifierWithoutValue.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::ContextSensitiveResolutionStopsAtHiddenQualifier => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/contextSensitiveHiddenQualifier.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[(
                Quirk::ContextSensitiveResolutionIgnoresUninferredTypeParameterBounds,
                None,
            )],
        }),
        Quirk::ContextSensitiveResolutionAcceptsUnrelatedExtensionReceiver => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/contextSensitiveCompanionExtensionReceiver.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("OK".to_string()),
            fixed: Outcome::Rejected,
            wasm: None,
            otherwise: &[],
        }),
        Quirk::ContextSensitiveResolutionIgnoresUninferredTypeParameterBounds => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/contextSensitiveUninferredTypeBound.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmWasiThrowableUsesSimpleName => Some(Defect {
            fixed_on: &[],
            source: include_str!("wasm_regressions/wasiThrowableNames.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(
                "RuntimeException: builtin;CustomException: custom;OverrideException: override".to_string(),
            ),
            fixed: Outcome::Answer(
                "kotlin.RuntimeException: builtin;traces.CustomException: custom;traces.OverrideException: override".to_string(),
            ),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::InlineObjectInnerClassKeepsOriginalSingletonName
        | Quirk::InlineObjectInnerClassKeepsOriginalSamWrapperName => None,
        Quirk::NullAssertionErrorObjectMessageIsAbsent => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: r#"fun box(): String = AssertionError(null as Any?).message ?: "<absent>""#,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("<absent>".to_string()),
            fixed: Outcome::Answer("null".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeReflectionRejectsRecursiveTypeParameterBounds => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/recursiveCallableReturnType.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(
                "Type parameters with recursive bounds are not yet supported in reflection"
                    .to_string(),
            ),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeIntegerDivisionByZeroHasNoMessage => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: INTEGER_DIVISION_BY_ZERO_MESSAGE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("<null>".to_string()),
            fixed: Outcome::Answer("/ by zero".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeEncodesALoneSurrogateAsTheReplacementCharacter => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/stringEncodeLoneSurrogate.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("97,-17,-65,-67,98".to_string()),
            fixed: Outcome::Answer("97,63,98".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeCinteropDirectModeLeavesAnExternInlineFunctionUncallable => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/externInlineCall.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmIntegerDivisionByZeroHasPlatformMessage => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: INTEGER_DIVISION_BY_ZERO_MESSAGE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("Division by zero".to_string()),
            fixed: Outcome::Answer("/ by zero".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmFloatingPointTextIsNotConstantFolded => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm, KotlincPlatform::Native],
            source: FLOATING_POINT_TEMPLATE_TEXT,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("0.00001".to_string()),
            fixed: Outcome::Answer("1.0E-5".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::InvokeCallTakesFirstOfAmbiguousExtensionProperties => Some(Defect {
            fixed_on: &[],
            source: include_str!("box_regressions/invokeCallOnEqualExtensionProperties.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("OK".to_string()),
            fixed: Outcome::Rejected,
            wasm: None,
            otherwise: &[],
        }),
        Quirk::VarargReferenceTakesTypeVariableInputAsElement => Some(Defect {
            fixed_on: &[],
            source: VARARG_REFERENCE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("1".to_string()),
            fixed: Outcome::Answer("2".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NullFunctionValueConvertsToAdapter => Some(Defect {
            fixed_on: &[],
            source: NULL_FUNCTION_VALUE_CONVERSION,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("adapter:null".to_string()),
            fixed: Outcome::Answer("null".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NullTypeParameterFunctionValueIsDereferenced => Some(Defect {
            fixed_on: &[],
            source: NULL_TYPE_PARAMETER_FUNCTION_VALUE_CONVERSION,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("NPE".to_string()),
            fixed: Outcome::Answer("null".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        // The JVM classfile comparison in char_code_inline_line_e2e checks this debug attribute.
        Quirk::FoldedInlineCallDropsLineBoundary => None,
        Quirk::ProjectedFunInterfaceReferenceNotFused => None,
        Quirk::ContextArgumentEvaluatedBeforeExtensionReceiver => Some(Defect {
            fixed_on: &[],
            source: CONTEXT_ARGUMENT_ORDER,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("crv".to_string()),
            fixed: Outcome::Answer("rcv".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::InlineObjectFieldKeepsOriginalNestedType => Some(Defect {
            fixed_on: &[],
            source: INLINE_OBJECT_NESTED_FIELD,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(
                "ERROR:NoSuchFieldError:Class MainKt$box$$inlined$untyped$1 does not have member \
                 field 'MainKt$box$$inlined$untyped$1$1 nested'"
                    .to_string(),
            ),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::ArrayListAddAllGrowsBeforeReadingItsArgument => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: LIST_ADD_ALL_OF_ITS_RANGE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(
                "raised [1, 2, 3, null, null]; raised [1, 2, 3, 2, 3]".to_string(),
            ),
            fixed: Outcome::Answer(
                "inserted [1, 2, 3, 1, 2]; inserted [1, 1, 2, 2, 3]".to_string(),
            ),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NullReceiverIsNotChecked => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/nullReceiverMemberCall.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Signal(libc::SIGSEGV),
            fixed: Outcome::Answer("NullPointerException".to_string()),
            // On Kotlin/Wasm the cast in `get` rejects the `null` before the call: only kotlinc's
            // own adapter reaches a `null` receiver there.
            wasm: Some(WasmShowing {
                source: include_str!("kotlinc_defects/nullReceiverThroughAdapter.kt"),
                with_defect: Outcome::Trap,
                through: Quirk::NullTypeParameterFunctionValueIsDereferenced,
            }),
            otherwise: &[],
        }),
        Quirk::ClassStaticsInitializeBeforeCompanionBody => Some(Defect {
            fixed_on: &[KotlincPlatform::WasmJs, KotlincPlatform::WasmWasi],
            source: CLASS_STATICS_AROUND_COMPANION,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("b1b2o1".to_string()),
            fixed: Outcome::Answer("b1o1b2".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeClassInitializesAlone => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: CLASS_INITIALIZATION_ORDER,
            java: &[],
            separate_fragments: false,
            // With Kotlin 2.5's CompanionBlocks, Native still evaluates constructor arguments
            // first, then activates supertypes before the class itself.
            with_defect: Outcome::Answer(
                if environment_release() >= KotlinVersion::V2_5_0 {
                    "aBD"
                } else {
                    "aDB"
                }
                .to_string(),
            ),
            fixed: Outcome::Answer("BDa".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmKeepsDefaultFieldInitializers => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm, KotlincPlatform::Native],
            source: DEFAULT_FIELD_INITIALIZERS,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("0 null".to_string()),
            fixed: Outcome::Answer("4 set".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmClassInitializesInItsConstructor => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: CLASS_INITIALIZATION_ORDER,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("aBD".to_string()),
            fixed: Outcome::Answer("BDa".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmValueClassConstructionSkipsItsCompanion => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm, KotlincPlatform::Native],
            source: include_str!("kotlinc_defects/wasmValueClassConstructionCompanion.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("order ab".to_string()),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmSkipsSuperinterfaceCompanionsWithoutBlockStatics => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/wasmSuperinterfaceCompanionInitialization.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("C".to_string()),
            fixed: Outcome::Answer("IC".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmReentersSingletonConstruction => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/wasmSingletonReentry.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("IC1C:false".to_string()),
            fixed: Outcome::Answer("I0C:false".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::JavaRenamedBuiltinEntryOverridesJavaMember => Some(Defect {
            fixed_on: &[],
            source: RENAMED_BUILTIN_OVER_JAVA_MEMBER,
            java: &[("Both.java", BOTH_GET_AND_CHAR_AT)],
            separate_fragments: false,
            with_defect: Outcome::Answer("ccc".to_string()),
            fixed: Outcome::Answer("ggc".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::InlineLambdaClassNamedLikeSamWrapperIsNotRegenerated => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/inlineLambdaClassNamedLikeSamWrapper.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("unspecialized aString".to_string()),
            fixed: Outcome::Answer("aString aString".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::LinkBindsASignatureToTheLastLibraryDeclaringIt => Some(Defect {
            fixed_on: &[],
            source: EQUAL_SIGNATURES_OF_TWO_LIBRARIES,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("second/second second/second".to_string()),
            fixed: Outcome::Answer("first/first second/second".to_string()),
            wasm: None,
            otherwise: &[(
                Quirk::NativeLinkBindsANonInlineSignatureToTheFirstLibraryDeclaringIt,
                Some("first/first first/second"),
            )],
        }),
        Quirk::NativeLinkBindsANonInlineSignatureToTheFirstLibraryDeclaringIt => Some(Defect {
            fixed_on: &[],
            source: EQUAL_SIGNATURES_OF_TWO_LIBRARIES,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("first/first first/second".to_string()),
            fixed: Outcome::Answer("first/first second/second".to_string()),
            wasm: None,
            otherwise: &[(
                Quirk::LinkBindsASignatureToTheLastLibraryDeclaringIt,
                Some("second/second second/second"),
            )],
        }),
        Quirk::SeparateKmpCompilationCannotActualizeAFragmentLibraryClass => Some(Defect {
            fixed_on: &[],
            source: PLATFORM_CLASS_OVER_LIBRARY_CLASS,
            java: &[],
            separate_fragments: true,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::LinkBindsASignatureToTheFirstLibraryDeclaringIt => Some(Defect {
            fixed_on: &[],
            source: EQUAL_SIGNATURES_OF_TWO_LIBRARIES,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(
                if environment_release() >= KotlinVersion::V2_5_0 {
                    "first/first first/second"
                } else {
                    "first/first first/first"
                }
                .to_string(),
            ),
            fixed: Outcome::Answer("first/first second/second".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::KlibBoundReferenceHashIncludesBoundValues => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/boundReferenceHash.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("OK".to_string()),
            fixed: Outcome::Answer("first hash count: 0".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmFusedFunInterfaceReferenceIgnoresContexts => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/funInterfaceContextConversionEquality.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("equal=true different=true".to_string()),
            fixed: Outcome::Answer("equal=true different=false".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeAtomicAddAndGetEvaluatesDeltaTwice => Some(Defect {
            fixed_on: &[],
            source: ATOMIC_ADD_AND_GET,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("aabb 3 3 3 3".to_string()),
            fixed: Outcome::Answer("ab 3 3 3 3".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeFusedFunInterfaceReferenceDiffersFromWrappedValue => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/nativeFusedFunInterfaceReference.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(
                "fused/stored false, fused/fused true, stored/stored true".to_string(),
            ),
            fixed: Outcome::Answer(
                "fused/stored true, fused/fused true, stored/stored true".to_string(),
            ),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeSmartCastReusesGuardedPrimitiveBox => Some(Defect {
            fixed_on: &[
                KotlincPlatform::Jvm,
                KotlincPlatform::WasmJs,
                KotlincPlatform::WasmWasi,
            ],
            source: include_str!("kotlinc_defects/nativeSmartCastReusesGuardedPrimitiveBox.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("unexpected identity: true".to_string()),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeIdentityComparesHeldScalarsByValue => Some(Defect {
            fixed_on: &[
                KotlincPlatform::Jvm,
                KotlincPlatform::WasmJs,
                KotlincPlatform::WasmWasi,
            ],
            source: include_str!("kotlinc_defects/nativeIdentityComparesHeldScalarsByValue.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(format!("numbers: {:?}", [true; 11])),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::GenericNumberAssertionChecksExactWrapper => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/genericNumberAssertion.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Signal(libc::SIGABRT),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: Some(WasmShowing {
                source: include_str!("kotlinc_defects/genericNumberAssertion.kt"),
                with_defect: Outcome::Uncaught,
                through: Quirk::GenericNumberAssertionChecksExactWrapper,
            }),
            otherwise: &[],
        }),
        Quirk::WasmSafeCallAlsoReboxesPrimitive => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm, KotlincPlatform::Native],
            source: include_str!("kotlinc_defects/wasmSafeCallAlsoReboxesPrimitive.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("[false, true, false, true]".to_string()),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        // kotlinc-native's atomicfu transform fails on `size` as the JVM's does, but with the
        // plugin's internal error and no diagnostic, which a Native reference outcome does not
        // record as a rejection; the JVM pins the fixed outcome.
        Quirk::WasmAtomicArrayAnswersItsSize => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: ATOMIC_ARRAY_SIZE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("3 4 2 6 4".to_string()),
            fixed: Outcome::Rejected,
            wasm: None,
            otherwise: &[],
        }),
        Quirk::KlibSuspendConversionProducesIdentityClosure => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/suspendConversionIdentity.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("false/null/false/value".to_string()),
            fixed: Outcome::Answer("true/suspendConversion0/true/value".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmLambdaRunInitializesItsFile => Some(Defect {
            fixed_on: &[],
            source: LAMBDA_RUN_IN_A_FILE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("S;built;initialized;lambda;called;".to_string()),
            fixed: Outcome::Answer("S;built;lambda;called;".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::ArrayLiteralReadsSpreadsWhenFilled => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: SPREAD_CHANGED_BY_A_LATER_OPERAND,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("after, tail".to_string()),
            fixed: Outcome::Answer("before, tail".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::ProtectedCompanionBlockAccessIsOwnerOnly
        | Quirk::InternalInterfaceCompanionBlockMemberIsRejected => None,
        Quirk::StringCompareToAnswersOnlyTheSign => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm, KotlincPlatform::WasmWasi],
            source: STRING_ORDER_MAGNITUDE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("-1 1".to_string()),
            fixed: Outcome::Answer("-2 3".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmStringToFloatingPointHasNoHexadecimalGrammar => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm, KotlincPlatform::Native],
            source: include_str!("kotlinc_defects/hexadecimalFloatingPointText.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("none null none null".to_string()),
            fixed: Outcome::Answer("3.0 3.0 3.0 3.0".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::StringBuilderReversedRangeIsIllegalArgument => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: BUILDER_REVERSED_RANGE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("illegal argument".to_string()),
            fixed: Outcome::Answer("out of bounds".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::SuspendFunctionCastChecksSuspendInterface => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: ORDINARY_FUNCTION_AS_SUSPEND,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("rejected".to_string()),
            fixed: Outcome::Answer("cast".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NullCastToNonNullTypeIsClassCast => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm, KotlincPlatform::Native],
            source: NULL_CAST_TO_NON_NULL_TYPE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("class cast, class cast, class cast".to_string()),
            fixed: Outcome::Answer("null pointer, read null, accepted".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NullCastToNonNullTypeParameterIsUnchecked => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm, KotlincPlatform::Native],
            source: NULL_CAST_TO_NON_NULL_TYPE_PARAMETER,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("accepted".to_string()),
            fixed: Outcome::Answer("null pointer".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::InlineObjectRenamedFieldRepeatsADeclaredName => Some(Defect {
            fixed_on: &[],
            source: include_str!("box_regressions/aRenamedOuterInstanceSkipsEveryFieldNameTheObjectDeclares.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(
                "ERROR:ClassFormatError:Duplicate field name \"this$0$inline_fun$1\" with \
                 signature \"LA;\" in class file A$go$$inlined$wrap$1"
                    .to_string(),
            ),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NullableBoxedValueClassCastToSupertypeKeepsNull => Some(Defect {
            fixed_on: &[],
            source: include_str!("kotlinc_defects/nullableBoxedValueClassCastToSupertype.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("accepted, accepted".to_string()),
            fixed: Outcome::Answer("null pointer, null pointer".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NativeEqualityReceiverIsNotChecked => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/nonNullEqualityOfNull.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Signal(libc::SIGSEGV),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::PrimitiveBoundAfterInterfaceBoundCrashes => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/primitiveBoundAfterInterfaceBound.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WasmPrimitiveBoundAfterInterfaceBoundIsInvalid => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: include_str!("kotlinc_defects/primitiveBoundAfterInterfaceBound.kt"),
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Rejected,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::NullablePrimitiveUnboxTraps => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: NULL_ARRAY_ELEMENT_UNBOX,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Trap,
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::ReadOnlyCollectionIsNoMutableCollection => Some(Defect {
            fixed_on: &[KotlincPlatform::Jvm],
            source: READ_ONLY_LIST_IS_MUTABLE_LIST,
            separate_fragments: false,
            java: &[],
            with_defect: Outcome::Answer("read-only".to_string()),
            fixed: Outcome::Answer("mutable".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::WhileBreakPublishesFalseEdge => Some(Defect {
            fixed_on: &[
                KotlincPlatform::Jvm,
                KotlincPlatform::WasmJs,
                KotlincPlatform::WasmWasi,
            ],
            source: WHILE_BREAK_FALSE_EDGE,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("1/1".to_string()),
            fixed: Outcome::Answer("kept/kept".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::FunctionReferenceEqualityAsksItsReceiver => Some(Defect {
            fixed_on: &[
                KotlincPlatform::Jvm,
                KotlincPlatform::WasmJs,
                KotlincPlatform::WasmWasi,
            ],
            source: REFERENCE_SELF_EQUALITY,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer("unequal".to_string()),
            fixed: Outcome::Answer("equal".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::InterfaceBlockPropertyFieldIsPrivateStatic => Some(Defect {
            fixed_on: &[],
            source: INTERFACE_BLOCK_STORED_PROPERTY,
            java: &[],
            separate_fragments: false,
            with_defect: Outcome::Answer(
                "ERROR:ClassFormatError:Illegal field modifiers in class Source: 0xA".to_string(),
            ),
            fixed: Outcome::Answer("OK".to_string()),
            wasm: None,
            otherwise: &[],
        }),
        Quirk::ParcelizeCreatorIsLastDeclaration
        | Quirk::ScriptUsesExperimentalTemplate
        | Quirk::AtomicfuAllowsAtomicValueParameters
        | Quirk::LambdaResultCommitsToExpectedBound
        | Quirk::MutableOnlyJdkMemberKeepsKotlinSlots
        | Quirk::JvmMandatoryOptimizationUsesInlineCopyName
        | Quirk::JvmCallableReferenceAdapterReturnHasSourceLine
        | Quirk::JvmPrivateInlineScopePublishesGeneratedClass
        | Quirk::JvmAnonymousIndyFunctionSkipsParameterChecks
        | Quirk::ScriptPropertyReferenceUsesTypedReceiver
        | Quirk::DeprecationWarningLinkEndsTheSentence
        | Quirk::ProjectedSamUsesDirectLambda
        | Quirk::CompanionFieldLeadsFieldTable
        | Quirk::InlineObjectDeclaredFieldsLeadConstructor
        | Quirk::NotNullOperatorDropsIntersectionApproximation
        | Quirk::OpenValueClassMetadataOmitsImplicitAnyMembers
        | Quirk::NullableInstanceOfTestsNonNullFirst
        | Quirk::BoxedIntRemoveBridgeJoinsNullTest
        | Quirk::JvmTargetsEndAt26
        | Quirk::MissingIntersectionMemberOmitsReceiver
        | Quirk::JvmFacadeClashPointsToPackageDirective
        | Quirk::JvmClashPointsToClassName
        | Quirk::JvmSourceClashPointsToDeclarationStart
        | Quirk::CompanionExtensionMetadataUsesStaticFlag
        | Quirk::TailrecDotlessCallReportedAtOperator
        | Quirk::BoundFunctionReferenceNumbersReceiver
        | Quirk::ContextualFunctionReferenceUsesReceiverSlot
        | Quirk::TailrecUnitObjectReturnFollowsCall
        | Quirk::NamedArgumentsMoveUnboundCallableReferences
        | Quirk::ValueMismatchUsesOuterExpressionSpan
        | Quirk::BoxedValueClassEqualsSuggestsTypedOverload
        | Quirk::SuspendLambdaChecksResultInEveryState
        | Quirk::ConstructorReferenceReportsVarargConversion
        | Quirk::TailrecElvisLeftOperandIsTail
        | Quirk::CallableReferenceSpreadsWholeVarargInput
        | Quirk::IndexedUpdateSplicesIntoEnclosingBlock
        | Quirk::FragmentSessionIgnoresNonKlibDependency
        | Quirk::SerializationMetadataIncludesSealedPropertyOrder
        | Quirk::AtomicfuChecksEffectivePropertyVisibility
        | Quirk::FragmentSessionLacksJvmStandardLibrary
        | Quirk::DefinitelyNonNullTypeHasVersionRequirement
        | Quirk::NumberedInlineRootFollowsBytecodeOrder
        | Quirk::InlineCallableReferenceReceiverHasDollarPrefix
        | Quirk::UnresolvedClassLiteralArgumentMustBeConst
        | Quirk::KlibInitializersUseLegacyFailureProtocol
        | Quirk::AnnotationArgumentDiagnosedOnWholeExpression
        | Quirk::LocalVariableAnnotationArgumentIsNotConstant
        | Quirk::ReturnValueCheckerHasNoDefaultMode
        | Quirk::LambdaContextParametersOmittedFromLocals
        | Quirk::StringLengthIsFoldedInBodies
        | Quirk::CharCodeOfConstantIsFolded
        | Quirk::NumericStepCallsAreFolded
        | Quirk::FeaturePreReleaseBoundIsInclusive
        | Quirk::ConstantGotoNotThreadedToComparison
        | Quirk::NanResultFoldedToConstant
        | Quirk::OperationOverConstantBranchIsFolded
        | Quirk::StableDelegateCastReceiversAreInlined
        | Quirk::KlibReferenceAdapterParametersHaveAdapterOrigin
        | Quirk::InlineReferenceTargetOpensItsOwnFrame
        | Quirk::InlinedPropertyReferenceTakesNoName
        | Quirk::NanOperandFoldedToConstant
        // A Native runtime detail has its program in `runtime_detail`.
        | Quirk::IterableToListRunsTheStandardLibraryBody
        | Quirk::SingleElementListIsArrayList
        | Quirk::NativeUnboxedScalarIsReboxed
        | Quirk::ArrayListAddAllAsksItsArgumentsSize
        | Quirk::NativeListKeepsBoxedInts
        | Quirk::NativeLibraryLoopHandsOnTheBoxItRead => None,
    }
}

/// A program that observes a detail of kotlinc-native's runtime which krusty's Native runtime
/// leaves out by default ([`QuirkKind::NativeRuntime`]).
struct RuntimeDetail {
    source: &'static str,
    /// `box()`'s answer from kotlinc-native, and from krusty under `-Xkotlinc-native-runtime`.
    kotlinc_native: &'static str,
    /// `box()`'s answer from krusty by default.
    krusty: &'static str,
}

fn runtime_detail(quirk: Quirk) -> Option<RuntimeDetail> {
    match quirk {
        Quirk::SingleElementListIsArrayList => Some(RuntimeDetail {
            source: include_str!("kotlinc_native_runtime/singleElementListIsArrayList.kt"),
            kotlinc_native: "grew to 2",
            krusty: "read-only",
        }),
        Quirk::IterableToListRunsTheStandardLibraryBody => Some(RuntimeDetail {
            source: include_str!(
                "kotlinc_native_runtime/iterableToListRunsTheStandardLibraryBody.kt"
            ),
            kotlinc_native: "listOf mutable same=false; mutableListOf mutable [1, 2, 3]; \
                             sublist mutable [2, 3]; set mutable [3, 1, 2]; \
                             range mutable [1, 2, 3]; iterable mutable [1, 2, 3, 4]; \
                             empty read-only",
            krusty: "listOf read-only same=true; mutableListOf read-only [1, 2, 3]; \
                     sublist read-only [2, 3]; set read-only [3, 1, 2]; \
                     range read-only [1, 2, 3]; iterable read-only [1, 2, 3, 4]; \
                     empty read-only",
        }),
        Quirk::NativeUnboxedScalarIsReboxed => Some(RuntimeDetail {
            source: include_str!("kotlinc_native_runtime/unboxedScalarIsReboxed.kt"),
            kotlinc_native: "new box; new box; same box; same box; new box",
            krusty: "same box; same box; same box; same box; same box",
        }),
        Quirk::NativeLibraryLoopHandsOnTheBoxItRead => Some(RuntimeDetail {
            source: include_str!("kotlinc_native_runtime/libraryLoopHandsOnTheBoxItRead.kt"),
            kotlinc_native: "same box",
            krusty: "new box",
        }),
        Quirk::ArrayListAddAllAsksItsArgumentsSize => Some(RuntimeDetail {
            source: include_str!("kotlinc_native_runtime/arrayListAddAllAsksItsArgumentsSize.kt"),
            kotlinc_native: "ArrayList(c) size size iterator next next [5, 6]; \
                             toMutableList size size iterator next next [5, 6]; \
                             addAll size iterator next next ; \
                             addAll at size iterator next next [5, 6, 1, 5, 6]; \
                             failing iterator: no iterator, size 3",
            krusty: "ArrayList(c) size iterator hasNext next hasNext next hasNext [5, 6]; \
                     toMutableList size iterator hasNext next hasNext next hasNext [5, 6]; \
                     addAll iterator hasNext next hasNext next hasNext ; \
                     addAll at size iterator next next [5, 6, 1, 5, 6]; \
                     failing iterator: no iterator, size 1",
        }),
        Quirk::NativeListKeepsBoxedInts => Some(RuntimeDetail {
            source: include_str!("kotlinc_native_runtime/nativeListKeepsBoxedInts.kt"),
            kotlinc_native: "same box",
            krusty: "new box",
        }),
        _ => None,
    }
}

#[test]
fn every_native_runtime_detail_and_only_one_has_a_program() {
    for &quirk in Quirk::ALL {
        assert_eq!(
            runtime_detail(quirk).is_some(),
            quirk.kind() == QuirkKind::NativeRuntime,
            "{quirk:?}"
        );
        if quirk.kind() == QuirkKind::NativeRuntime {
            assert_eq!(quirk.platforms(), [KotlincPlatform::Native], "{quirk:?}");
        }
    }
}

/// kotlinc-native has each runtime detail, krusty leaves it out by default and under the defect
/// flag, and `-Xkotlinc-native-runtime`, alone or naming the quirk, reproduces it.
#[test]
fn krusty_reproduces_a_native_runtime_detail_only_when_asked() {
    let release = environment_release();
    for &quirk in Quirk::ALL {
        let Some(detail) = runtime_detail(quirk) else {
            continue;
        };
        let asked = ReferenceProfile::new(
            release,
            krusty::kotlin_version::QuirkFixes::all(QuirkKind::NativeRuntime),
        );
        let (kotlinc_native, krusty) = if asked.has(quirk) {
            (detail.kotlinc_native, detail.krusty)
        } else {
            // A release without the detail agrees with krusty in every mode.
            (detail.krusty, detail.krusty)
        };
        if let Some(answer) = common::kotlin_native_box(detail.source) {
            assert_eq!(answer, kotlinc_native, "{quirk:?} kotlinc-native {release}");
        }
        let together = common::FragmentCompilation::Together;
        let reproduce = QuirkKind::NativeRuntime
            .reproduce_argument()
            .expect("the kind has a flag");
        let named = format!("{reproduce}={}", quirk.name());
        for (arguments, expected) in [
            (&[][..], krusty),
            (&[reproduce][..], kotlinc_native),
            (&[named.as_str()][..], kotlinc_native),
            (&["-Xfix-kotlinc-defects"][..], krusty),
        ] {
            if let Some(outcome) = krusty_native_outcome(detail.source, together, arguments) {
                assert_eq!(
                    outcome,
                    Outcome::Answer(expected.to_owned()),
                    "{quirk:?} {arguments:?}"
                );
            }
        }
    }
}

/// The `toList()` of a one-element collection grows on kotlinc-native, whose library's body
/// answers `listOf(element)` there. It takes both details of that runtime
/// (`IterableToListRunsTheStandardLibraryBody` for the body, `SingleElementListIsArrayList` for
/// the list it builds), so the whole switch reproduces it and either quirk alone does not.
#[test]
fn a_one_element_to_list_grows_only_under_the_whole_native_runtime_switch() {
    let source = include_str!("kotlinc_native_runtime/singleElementToListIsArrayList.kt");
    let grows = "grew to 2; grew to 2; grew to 2";
    let read_only = "read-only; read-only; read-only";
    if let Some(answer) = common::kotlin_native_box(source) {
        assert_eq!(answer, grows, "kotlinc-native");
    }
    let reproduce = QuirkKind::NativeRuntime
        .reproduce_argument()
        .expect("the kind has a flag");
    let body = format!(
        "{reproduce}={}",
        Quirk::IterableToListRunsTheStandardLibraryBody.name()
    );
    let single = format!("{reproduce}={}", Quirk::SingleElementListIsArrayList.name());
    let both = format!(
        "{reproduce}={},{}",
        Quirk::IterableToListRunsTheStandardLibraryBody.name(),
        Quirk::SingleElementListIsArrayList.name()
    );
    for (arguments, expected) in [
        (&[][..], read_only),
        (&[reproduce][..], grows),
        (&[both.as_str()][..], grows),
        (&[body.as_str()][..], read_only),
        (&[single.as_str()][..], read_only),
    ] {
        if let Some(outcome) =
            krusty_native_outcome(source, common::FragmentCompilation::Together, arguments)
        {
            assert_eq!(
                outcome,
                Outcome::Answer(expected.to_owned()),
                "{arguments:?}"
            );
        }
    }
}

/// Every defect, with what the reference release gives for its program.
fn defects() -> Vec<(Quirk, Defect, Outcome)> {
    let release = ReferenceProfile::of_release(environment_release());
    Quirk::ALL
        .iter()
        .filter_map(|&quirk| {
            let defect = defect(quirk)?;
            let reference = if release.has(quirk) {
                defect.with_defect.clone()
            } else {
                defect.outcome_after_fix(|other| release.has(other))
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
            matches!(
                quirk.kind(),
                QuirkKind::Defect | QuirkKind::PlatformBehavior
            ),
            "{quirk:?}"
        );
    }
}

/// JVM kotlinc reads a null erased scalar result through the null-cast profile the Wasm defect
/// program pins separately.
#[test]
fn jvm_oracle_for_null_erased_scalar_results() {
    let source = include_str!("kotlinc_defects/nullErasedPrimitiveResult.kt");
    assert_eq!(common::kotlinc_box_result(source), "NPE/NPE/CCE");
}

/// kotlinc gives the defect's outcome where the table says the release has it, and the fixed one
/// elsewhere.
#[test]
fn kotlinc_has_each_defect_in_the_releases_the_table_names() {
    let release = ReferenceProfile::of_release(environment_release());
    for (quirk, defect, reference) in defects() {
        for &platform in quirk.platforms() {
            let wasm = matches!(
                platform,
                KotlincPlatform::WasmJs | KotlincPlatform::WasmWasi
            );
            if let (true, Some(showing)) = (wasm, &defect.wasm) {
                // Without the quirk it reaches the behavior through, the program shows nothing.
                if release.has(quirk) && release.has(showing.through) {
                    let outcome =
                        kotlinc_wasm_outcome(compilation_target(platform), showing.source);
                    if let Some(outcome) = outcome {
                        assert_eq!(outcome, showing.with_defect, "{quirk:?} on {platform:?}");
                    }
                }
                continue;
            }
            if let Some(outcome) = kotlinc_outcome(platform, &defect) {
                assert_eq!(
                    outcome,
                    reference.on(platform),
                    "{quirk:?} on {platform:?} kotlinc {}",
                    environment_release()
                );
            }
        }
    }
}

#[test]
fn krusty_reproduces_each_defect_by_default() {
    for (quirk, defect, reference) in defects() {
        for &platform in quirk.platforms() {
            if let Some(outcome) = krusty_outcome(platform, &defect, &[]) {
                assert_eq!(outcome, reference.on(platform), "{quirk:?} on {platform:?}");
            }
        }
    }
}

/// On Kotlin/Native a compilation follows the language by default: every defect and platform
/// behavior is fixed, and only `-Xkotlinc-compatible` reproduces kotlinc-native's program.
#[test]
fn krusty_native_fixes_each_defect_by_default() {
    let release = ReferenceProfile::of_release(environment_release());
    for (quirk, defect, _) in defects() {
        if !quirk.platforms().contains(&KotlincPlatform::Native) {
            continue;
        }
        let expected = defect.outcome_after_fix(|remaining| {
            release.has(remaining)
                && !matches!(
                    remaining.kind(),
                    QuirkKind::Defect | QuirkKind::PlatformBehavior
                )
        });
        let source = platform_source(KotlincPlatform::Native, defect.source);
        if let Some((outcome, _)) =
            native_outcome_and_diagnostics(&source, fragment_compilation(&defect), &[], false)
        {
            assert_eq!(outcome, expected, "{quirk:?} on Native by default");
        }
    }
}

/// A class of the program that implements only a read-only collection interface is no mutable
/// collection, with or without the Native default's JVM answer for the collections the library
/// builds: no kotlinc target answers true for it.
#[test]
fn a_program_class_is_no_mutable_collection_by_default_on_native() {
    let source = include_str!("box_regressions/userCollectionsAreNotMutable.kt");
    for compatible in [false, true] {
        if let Some((outcome, diagnostics)) = native_outcome_and_diagnostics(
            source,
            common::FragmentCompilation::Together,
            &[],
            compatible,
        ) {
            assert_eq!(
                (outcome, diagnostics),
                (Outcome::Answer("OK".to_string()), String::new()),
                "compatible: {compatible}"
            );
        }
    }
}

/// The Native default's JVM answer for the collections the runtime builds, kind by kind, and
/// `-Xkotlinc-compatible` giving kotlinc-native's. Each answer is the one its target's kotlinc gives
/// for the same value; a value where the default still differs from the JVM's (`Map.values`,
/// `emptyList()`) is not in the list.
#[test]
fn the_runtime_collections_follow_the_jvm_by_default_on_native_only() {
    let source = "@file:OptIn(kotlin.ExperimentalUnsignedTypes::class)\n\
        fun tag(value: Any): String = when {\n\
            value is MutableList<*> -> \"L\"\n\
            value is MutableMap<*, *> -> \"M\"\n\
            value is MutableSet<*> -> \"S\"\n\
            value is MutableCollection<*> -> \"C\"\n\
            value is MutableIterator<*> -> \"I\"\n\
            value is MutableIterable<*> -> \"T\"\n\
            value is MutableMap.MutableEntry<*, *> -> \"E\"\n\
            else -> \"-\"\n\
        }\n\
        fun box(): String {\n\
            val values: List<Any> = listOf(\n\
                listOf(1, 2), listOf(1, 2).iterator(), arrayOf(1).iterator(), (1..3).iterator(),\n\
                mapOf(1 to 2).entries.iterator(), setOf(1, 2).iterator(), mapOf(1 to 2),\n\
                mapOf(1 to 2).entries.first(), uintArrayOf(1u), mapOf(1 to 2).keys,\n\
                mapOf(1 to 2).entries, setOf(1, 2), listOf(1, 2).listIterator(),\n\
                listOf(1, 2, 3).subList(0, 1), emptyMap<Int, Int>(), arrayOf(1).asList(),\n\
                object : Iterator<Int> { override fun hasNext() = false; override fun next() = 0 },\n\
            )\n\
            return values.joinToString(\",\") { tag(it) }\n\
        }\n";
    for (compatible, expected) in [
        (false, "L,I,-,-,I,I,M,E,-,S,S,S,I,L,-,L,-"),
        (true, "-,-,-,-,I,I,M,E,-,S,S,S,-,-,-,-,-"),
    ] {
        if let Some((outcome, _)) = native_outcome_and_diagnostics(
            source,
            common::FragmentCompilation::Together,
            &[],
            compatible,
        ) {
            assert_eq!(
                outcome,
                Outcome::Answer(expected.to_string()),
                "compatible: {compatible}"
            );
        }
    }
}

/// The flag of the quirk's kind fixes it, alone or naming it; the other kind's flag does not.
#[test]
fn the_flag_of_each_quirks_kind_fixes_it() {
    let release = ReferenceProfile::of_release(environment_release());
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
        for &platform in quirk.platforms() {
            for arguments in [flag, named.as_str()] {
                // A named fix leaves the other quirks in the release active for this program.
                let named_only = arguments == named;
                let expected = defect.outcome_after_fix(|remaining| {
                    release.has(remaining) && (named_only || remaining.kind() != quirk.kind())
                });
                if let Some(outcome) = krusty_outcome(platform, &defect, &[arguments]) {
                    assert_eq!(outcome, expected, "{quirk:?} on {platform:?} {arguments}");
                }
            }
            if let Some(outcome) = krusty_outcome(platform, &defect, &[other]) {
                assert_eq!(
                    outcome,
                    reference.on(platform),
                    "{quirk:?} on {platform:?} {other}"
                );
            }
        }
    }
}

/// A null `Array<Int?>` element unboxed to `Int` throws a catchable `NullPointerException` on the
/// JVM, including when `-Xfix-kotlinc-defects` names the Wasm trap.
#[test]
fn a_null_array_element_unbox_throws_a_catchable_npe_on_the_jvm() {
    let defect = defect(Quirk::NullablePrimitiveUnboxTraps).expect("the defect has a program");
    let fixed = defect.fixed.clone();
    assert_eq!(
        kotlinc_outcome(KotlincPlatform::Jvm, &defect),
        Some(fixed.clone())
    );
    assert_eq!(
        krusty_outcome(KotlincPlatform::Jvm, &defect, &[]),
        Some(fixed.clone())
    );
    for flag in [
        "-Xfix-kotlinc-defects",
        "-Xfix-kotlinc-defects=NullablePrimitiveUnboxTraps",
    ] {
        assert_eq!(
            krusty_outcome(KotlincPlatform::Jvm, &defect, &[flag]),
            Some(fixed.clone()),
            "{flag}"
        );
    }
}

/// Where a program asks for the JVM's `is MutableList` answer, a read-only list of the Native
/// runtime passes the check, and every write it then receives throws
/// `UnsupportedOperationException` and leaves the list as it was, as the JVM's read-only lists do.
/// Without the flag the list is no `MutableList` and no write reaches it.
#[test]
fn a_read_only_list_that_passes_the_jvms_check_refuses_every_write() {
    let writes = Defect {
        fixed_on: &[KotlincPlatform::Jvm],
        source: READ_ONLY_LIST_REFUSES_WRITES,
        separate_fragments: false,
        java: &[],
        with_defect: Outcome::Answer("read-only".to_string()),
        fixed: Outcome::Answer("refused".to_string()),
        wasm: None,
        otherwise: &[],
    };
    if let Some(outcome) = kotlinc_outcome(KotlincPlatform::Jvm, &writes) {
        assert_eq!(outcome, writes.fixed, "kotlinc on the JVM");
    }
    assert_eq!(
        krusty_outcome(KotlincPlatform::Jvm, &writes, &[]),
        Some(writes.fixed.clone())
    );
    let behavior = QuirkKind::PlatformBehavior
        .fix_argument()
        .expect("the kind has a flag");
    let named = format!(
        "{behavior}={}",
        Quirk::ReadOnlyCollectionIsNoMutableCollection.name()
    );
    for (arguments, expected) in [
        (&[][..], &writes.with_defect),
        (&[behavior][..], &writes.fixed),
        (&[named.as_str()][..], &writes.fixed),
    ] {
        if let Some(outcome) = krusty_outcome(KotlincPlatform::Native, &writes, arguments) {
            assert_eq!(&outcome, expected, "{arguments:?}");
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
fn initializer_failure_uses_the_release_runtime() {
    let source = include_str!("kotlinc_defects/initializerFailureRuntime.kt");
    let fixed = Outcome::Answer("ExceptionInInitializerError;NoClassDefFoundError".to_owned());
    let release = ReferenceProfile::of_release(environment_release());
    let quirk = Quirk::KlibInitializersUseLegacyFailureProtocol;
    for platform in [
        KotlincPlatform::Jvm,
        KotlincPlatform::Native,
        KotlincPlatform::WasmJs,
        KotlincPlatform::WasmWasi,
    ] {
        let expected = if release.has_on(quirk, platform) {
            let legacy = match platform {
                KotlincPlatform::Native => {
                    "FileFailedToInitializeException;FileFailedToInitializeException"
                }
                KotlincPlatform::WasmJs | KotlincPlatform::WasmWasi => {
                    "IllegalStateException;returned"
                }
                KotlincPlatform::Jvm => unreachable!("the legacy protocol is KLIB-only"),
            };
            Outcome::Answer(legacy.to_owned())
        } else {
            fixed.clone()
        };
        let program = Defect {
            fixed_on: &[],
            source,
            java: &[],
            separate_fragments: false,
            with_defect: expected.clone(),
            fixed: fixed.clone(),
            wasm: None,
            otherwise: &[],
        };
        if let Some(outcome) = kotlinc_outcome(platform, &program) {
            assert_eq!(outcome, expected, "{platform:?} kotlinc");
        }
        if let Some(outcome) = krusty_outcome(platform, &program, &[]) {
            assert_eq!(outcome, expected, "{platform:?} Krusty");
        }
    }
}

#[test]
fn a_null_unsigned_array_carrier_follows_the_platform_oracle() {
    let defect = Defect {
        fixed_on: &[KotlincPlatform::Jvm],
        source: include_str!("kotlinc_defects/nullUnsignedArrayCarrier.kt"),
        java: &[],
        separate_fragments: false,
        with_defect: Outcome::Answer("null carrier".to_string()),
        fixed: Outcome::Answer("NullPointerException".to_string()),
        wasm: None,
        otherwise: &[],
    };
    assert_eq!(
        kotlinc_outcome(KotlincPlatform::Jvm, &defect),
        Some(defect.fixed.clone())
    );
    if let Some(reference) = kotlinc_outcome(KotlincPlatform::Native, &defect) {
        assert_eq!(reference, defect.with_defect);
    }
    if let Some(default) = krusty_outcome(KotlincPlatform::Native, &defect, &[]) {
        assert_eq!(default, defect.with_defect);
        let key = "-Xjvm-platform-behavior=NullReceiverIsNotChecked";
        assert_eq!(
            krusty_outcome(KotlincPlatform::Native, &defect, &[key]),
            Some(defect.fixed)
        );
    }
}

/// `source` as `platform` compiles it, with the placeholders of a portable program expanded.
fn platform_source(platform: KotlincPlatform, source: &str) -> String {
    let target = match platform {
        KotlincPlatform::Jvm => TestTarget::Jvm,
        KotlincPlatform::Native => TestTarget::Native,
        KotlincPlatform::WasmJs => TestTarget::WasmJs,
        KotlincPlatform::WasmWasi => TestTarget::WasmWasi,
    };
    prepare_test_source(source, target)
}

/// kotlinc's outcome for `source` on `platform`; `None` where kotlinc-native is neither provisioned
/// nor recorded, or the kotlinc distribution has no Kotlin/Wasm compiler.
fn kotlinc_outcome(platform: KotlincPlatform, defect: &Defect) -> Option<Outcome> {
    let source = &platform_source(platform, defect.source);
    match platform {
        KotlincPlatform::Jvm => {
            let source = jvm_main_source(defect);
            let source = source.as_str();
            let classpath = jvm_dependencies(defect);
            let mut arguments = common::language_directives::kotlinc_args(source);
            arguments.extend(plugin_arguments(source));
            arguments.extend(classpath_flag(&classpath).into_iter().flatten());
            let (code, _) = common::reference_compiler_run(&[("Main.kt", source)], &arguments);
            Some(if code != 0 {
                Outcome::Rejected
            } else {
                Outcome::Answer(common::kotlinc_box_result_with_arguments(
                    source,
                    &classpath,
                    &plugin_arguments(source),
                ))
            })
        }
        KotlincPlatform::Native if source.contains("// MODULE:") => {
            let compilation = fragment_compilation(defect);
            common::kotlin_native_multimodule_outcome_with(source, compilation).map(|outcome| {
                match outcome {
                    common::NativeModulesOutcome::Answer(answer) => Outcome::Answer(answer),
                    common::NativeModulesOutcome::Rejected(_) => Outcome::Rejected,
                }
            })
        }
        KotlincPlatform::Native if cinterop_fixture(source).is_some() => {
            let fixture = cinterop_fixture(source)?;
            kotlinc_native_with_library(source, fixture).map(|(outcome, _)| outcome)
        }
        KotlincPlatform::Native => {
            let arguments = common::language_directives::kotlinc_args(source);
            if defect.fixed == Outcome::Rejected || defect.with_defect == Outcome::Rejected {
                let mut compiler_arguments = common::kotlin_native_directive_arguments(source);
                compiler_arguments.extend(arguments.iter().cloned());
                let compilation = common::reference_outcome(
                    CompilationTarget::Native,
                    &[("box.kt", source)],
                    &compiler_arguments,
                )?;
                if !compilation.accepted {
                    return Some(Outcome::Rejected);
                }
            }
            common::kotlin_native_box_run_with(source, &arguments).map(|run| match run {
                common::NativeBoxRun::Answer(answer) => Outcome::Answer(answer),
                common::NativeBoxRun::Signal(signal) => Outcome::Signal(signal),
                common::NativeBoxRun::Rejected => Outcome::Rejected,
            })
        }
        // The Wasm lane's own test links a module graph's program from kotlinc-wasm's KLIBs.
        KotlincPlatform::WasmJs | KotlincPlatform::WasmWasi if source.contains("// MODULE:") => {
            None
        }
        KotlincPlatform::WasmJs | KotlincPlatform::WasmWasi => {
            kotlinc_wasm_outcome(compilation_target(platform), source)
        }
    }
}

/// The C library a defect program calls, as a `.def` file and its header: a program whose first
/// line is `// CINTEROP: <name>` links the library `cinterop` makes from them.
struct CinteropFixture {
    def: &'static str,
    header_name: &'static str,
    header: &'static str,
}

fn cinterop_fixture(source: &str) -> Option<CinteropFixture> {
    source
        .lines()
        .any(|line| line == "// CINTEROP: externInline")
        .then_some(CinteropFixture {
            def: include_str!("kotlinc_defects/cinterop/externInline.def"),
            header_name: "externInline.h",
            header: include_str!("kotlinc_defects/cinterop/externInline.h"),
        })
}

/// Write the fixture's `.def` file and header below `work`, and return their paths.
fn write_cinterop_fixture(
    work: &Path,
    fixture: &CinteropFixture,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let include = work.join("include");
    std::fs::create_dir_all(&include).expect("create the include directory");
    std::fs::write(include.join(fixture.header_name), fixture.header).expect("write the header");
    let def = work.join("library.def");
    std::fs::write(&def, fixture.def).expect("write the definition");
    (def, include)
}

/// What kotlinc-native gives a program that links the library its own `cinterop` makes from
/// `fixture` in direct mode, the only mode krusty's libraries are made in. `None` when the
/// distribution is not provisioned.
fn kotlinc_native_with_library(
    source: &str,
    fixture: CinteropFixture,
) -> Option<(Outcome, String)> {
    crate::reference_recording_support::kotlin_native_root()?;
    let work = common::scratch_dir().expect("allocate the Native fixture");
    let (def, include) = write_cinterop_fixture(&work, &fixture);
    let library = common::kotlin_native_cinterop(
        &def,
        &include,
        &[
            "-Xccall-mode",
            "direct",
            "-compiler-option",
            &format!("-I{}", include.display()),
        ],
        &work.join("library-klib"),
    );
    let main = work.join("box.kt");
    std::fs::write(&main, format!("{source}\nfun main() {{ print(box()) }}\n"))
        .expect("write the program");
    let outcome = crate::reference_invocation_support::run_reference(
        CompilationTarget::Native,
        &work,
        std::slice::from_ref(&main),
        &["-l".to_owned(), library.display().to_string()],
        true,
    )
    .map(|(built, _)| {
        let diagnostics = built
            .stderr
            .replace(work.to_string_lossy().as_ref(), "<work>");
        if built.status != 0 {
            return (Outcome::Rejected, diagnostics);
        }
        let run = std::process::Command::new(work.join("program.kexe"))
            .output()
            .expect("run the kotlinc-native program");
        (
            Outcome::Answer(String::from_utf8(run.stdout).expect("box() answers text")),
            diagnostics,
        )
    });
    let _ = std::fs::remove_dir_all(&work);
    outcome
}

/// The diagnostics a program that calls an `extern inline` function gets from kotlinc-native, and
/// from krusty when it reproduces kotlinc-native's library: the same, in full.
#[test]
fn an_extern_inline_call_is_rejected_with_kotlinc_natives_diagnostics_when_reproduced() {
    let source = include_str!("kotlinc_defects/externInlineCall.kt");
    let Some(fixture) = cinterop_fixture(source) else {
        panic!("the program names its fixture");
    };
    let Some((Outcome::Rejected, reference)) = kotlinc_native_with_library(source, fixture) else {
        return;
    };
    // kotlinc-native fails when it links: the one linker error names the symbol the library has
    // none of.
    let linker_errors: Vec<&str> = reference
        .lines()
        .filter(|line| line.starts_with("ld.lld: error:"))
        .collect();
    assert_eq!(
        linker_errors,
        ["ld.lld: error: undefined symbol: getpid unsupported: function is defined in a header file"]
    );
    let Some((Outcome::Rejected, krusty)) =
        native_outcome_and_diagnostics(source, common::FragmentCompilation::Together, &[], true)
    else {
        panic!("krusty reproducing kotlinc-native rejects the call");
    };
    assert_eq!(
        krusty,
        "<work>/box.kt:6:25: error: krusty: the native backend does not support a call of a C \
         function with no callable symbol (`getpid unsupported: function is defined in a header \
         file`) yet\nfun box(): String = if (getpid() > 0) \"OK\" else \"fail\"\n                        ^^^^^^^^\n"
    );
}

fn compilation_target(platform: KotlincPlatform) -> CompilationTarget {
    match platform {
        KotlincPlatform::Jvm => CompilationTarget::Jvm,
        KotlincPlatform::Native => CompilationTarget::Native,
        KotlincPlatform::WasmJs => CompilationTarget::WasmJs,
        KotlincPlatform::WasmWasi => CompilationTarget::WasmWasi,
    }
}

/// Whether `line` opens with a Kotlin exception's name and a colon: `kotlin.IllegalStateException:`,
/// or the bare `ClassCastException:` Node prints when the runtime throws while it builds the
/// JavaScript error of a cast failure (kotlinc-wasm 2.4 on wasm-js).
fn names_an_uncaught_kotlin_exception(line: &str) -> bool {
    let Some((name, _)) = line.split_once(':') else {
        return false;
    };
    name.ends_with("Exception") && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
}

fn kotlinc_wasm_outcome(target: CompilationTarget, source: &str) -> Option<Outcome> {
    let work = common::scratch_dir().expect("allocate the Kotlin/Wasm fixture");
    let paths = if source.contains("// FILE:") {
        // A program of several files: each is its own source file, and the entry joins them.
        let (units, _) = krusty::conformance::split_files(source).expect("split the fixture");
        let mut paths = Vec::new();
        for (name, text) in &units {
            let path = work.join(format!("{name}.kt"));
            std::fs::write(&path, text).expect("write the Kotlin/Wasm fixture");
            paths.push(path);
        }
        let entry = work.join("entry.kt");
        std::fs::write(&entry, "fun main() { print(box()) }\n")
            .expect("write the Kotlin/Wasm entry");
        paths.push(entry);
        paths
    } else {
        let path = work.join("box.kt");
        std::fs::write(&path, format!("{source}\nfun main() {{ print(box()) }}\n"))
            .expect("write the Kotlin/Wasm fixture");
        vec![path]
    };
    let arguments = common::language_directives::kotlinc_args(source);
    let run = if arguments.is_empty() {
        crate::reference_wasm_program::run_wasm_reference_program(target, &work, &paths)
    } else {
        crate::reference_wasm_program::run_wasm_reference_program_with(
            target, &work, &paths, &arguments,
        )
    };
    let _ = std::fs::remove_dir_all(&work);
    Some(match run? {
        Ok(answer) => Outcome::Answer(answer.trim_end_matches('\n').to_string()),
        Err(error) if error.starts_with("reference KLIB:") => Outcome::Rejected,
        // kotlinc-wasm emitted a module the host refuses to compile: no program was built.
        Err(error) if error.contains("CompileError: WebAssembly.Module()") => Outcome::Rejected,
        Err(error) if error.contains("RuntimeError: ") => Outcome::Trap,
        // An uncaught Kotlin exception reaches Node as a `WebAssembly.Exception`, or on wasm-js
        // as the JavaScript error the runtime made of it.
        Err(error)
            if error.contains("WebAssembly.Exception")
                || error.lines().any(names_an_uncaught_kotlin_exception) =>
        {
            Outcome::Uncaught
        }
        Err(error) => panic!("kotlinc {target:?}: {error}"),
    })
}

/// Compile `source` for `platform` with the krusty CLI under `arguments` and run its `box()`;
/// `None` for Native where this host links no Native program, and for Kotlin/Wasm, which the Wasm
/// lane checks (see the module documentation).
fn krusty_outcome(
    platform: KotlincPlatform,
    defect: &Defect,
    arguments: &[&str],
) -> Option<Outcome> {
    match platform {
        KotlincPlatform::Jvm => Some(krusty_jvm_outcome(defect, arguments)),
        KotlincPlatform::Native => {
            let source = platform_source(platform, defect.source);
            krusty_native_outcome(&source, fragment_compilation(defect), arguments)
        }
        KotlincPlatform::WasmJs | KotlincPlatform::WasmWasi => None,
    }
}

/// A JVM program written as a `// MODULE:` graph of a library and the program that uses it: the
/// library's files, which kotlinc builds into a dependency, and the program's one `Main.kt`. Each
/// carries the `// LANGUAGE:` directives of the whole program.
struct JvmModuleGraph {
    library: Vec<(String, String)>,
    main: String,
}

fn jvm_module_graph(source: &str) -> Option<JvmModuleGraph> {
    let modules = krusty::conformance::split_modules(source)?;
    let [library, main] = modules.as_slice() else {
        panic!("a JVM defect program is a library module and the module that uses it");
    };
    let header = source
        .lines()
        .filter(|line| line.starts_with("// LANGUAGE:"))
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    let [(_, main)] = main.files.as_slice() else {
        panic!("the module that uses the library is one file");
    };
    Some(JvmModuleGraph {
        library: library
            .files
            .iter()
            .map(|(name, text)| (format!("{name}.kt"), format!("{header}{text}")))
            .collect(),
        main: format!("{header}{main}"),
    })
}

/// The `Main.kt` a JVM compilation of `defect` compiles.
fn jvm_main_source(defect: &Defect) -> String {
    let source = platform_source(KotlincPlatform::Jvm, defect.source);
    match jvm_module_graph(&source) {
        Some(graph) => graph.main,
        None => source,
    }
}

/// Dependencies the fixture requires for both JVM compilation and execution.
fn jvm_dependencies(defect: &Defect) -> Vec<std::path::PathBuf> {
    let mut dependencies = Vec::new();
    if let Some(graph) = jvm_module_graph(&platform_source(KotlincPlatform::Jvm, defect.source)) {
        let library: Vec<(&str, &str)> = graph
            .library
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
            .collect();
        dependencies
            .push(common::kotlinc_lib_out(&library).expect("kotlinc builds the library module"));
    }
    if krusty::conformance::extra_libs(defect.source).reflect {
        dependencies.push(
            krusty::toolchain::dist_jar("kotlin-reflect.jar")
                .expect("the fixture requests the pinned kotlin-reflect.jar"),
        );
    }
    for corpus in krusty::conformance::plugin_corpus::enabled_by(defect.source) {
        dependencies.extend(
            corpus
                .runtime_jars()
                .expect("the fixture's plugin runtime is provisioned"),
        );
    }
    if !defect.java.is_empty() {
        let sources = defect
            .java
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect::<Vec<_>>();
        let (classes, _) = common::javac_compile(&sources, &[]).expect("javac compiles the Java");
        dependencies.push(classes);
    }
    dependencies
}

/// The compiler plugin arguments the fixture's plugin directives select (`// WITH_ATOMICFU`), as
/// kotlinc's own box runner passes them; krusty substitutes its own implementation of the plugin.
fn plugin_arguments(source: &str) -> Vec<String> {
    krusty::conformance::plugin_corpus::enabled_by(source)
        .flat_map(|corpus| {
            corpus
                .compiler_arguments(
                    source,
                    environment_release(),
                    krusty::compilation_target::CompilationTarget::Jvm,
                )
                .unwrap_or_else(|reason| panic!("{reason}"))
        })
        .collect()
}

fn classpath_flag(classpath: &[std::path::PathBuf]) -> Option<[String; 2]> {
    (!classpath.is_empty()).then(|| {
        let paths = std::env::join_paths(classpath).expect("join the JVM fixture classpath");
        ["-cp".to_owned(), path_text(Path::new(&paths))]
    })
}

/// The source directive spellings that the Krusty CLI accepts for either release.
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

/// Whether `source` enables a language feature the environment's release marks test-only, which
/// kotlinc accepts only under its test property and the krusty CLI never accepts.
fn enables_test_only_feature(source: &str) -> bool {
    let table = krusty::features::FeatureTable::for_version(environment_release())
        .expect("the environment release has a feature table");
    language_arguments(source).iter().any(|argument| {
        argument
            .strip_prefix("-XXLanguage:+")
            .and_then(|name| table.get(name))
            .is_some_and(|feature| feature.test_only)
    })
}

/// The `// FIX_KOTLINC_DEFECTS:` or `// JVM_PLATFORM_BEHAVIOR:` directive that gives an in-process
/// compilation the fixes a CLI fix argument gives.
fn fix_directive(argument: &str) -> String {
    let (flag, names) = argument
        .split_once('=')
        .map_or((argument, None), |(flag, names)| (flag, Some(names)));
    let kind = [QuirkKind::Defect, QuirkKind::PlatformBehavior]
        .into_iter()
        .find(|kind| kind.fix_argument() == Some(flag))
        .unwrap_or_else(|| panic!("`{argument}` is not a fix argument"));
    let directive = match kind {
        QuirkKind::Defect => "FIX_KOTLINC_DEFECTS",
        _ => "JVM_PLATFORM_BEHAVIOR",
    };
    let names = names.map_or_else(
        || {
            Quirk::ALL
                .iter()
                .filter(|quirk| quirk.kind() == kind)
                .map(|quirk| quirk.name())
                .collect::<Vec<_>>()
                .join(",")
        },
        str::to_owned,
    );
    format!("// {directive}: {names}\n")
}

/// [`krusty_jvm_outcome`] for a program the CLI cannot compile because it enables a test-only
/// feature: the same compilation in process, under the fixes the arguments name. Its rejection is
/// the compiler's own diagnostics, so the answer carries them.
fn krusty_jvm_in_process_outcome(defect: &Defect, arguments: &[&str]) -> (Outcome, Vec<String>) {
    let source = arguments
        .iter()
        .map(|argument| fix_directive(argument))
        .chain([jvm_main_source(defect)])
        .collect::<String>();
    let mut classpath = vec![common::stdlib_jar()];
    classpath.extend(jvm_dependencies(defect));
    let report = common::compile_in_process_report(
        &source,
        "Main",
        &classpath,
        Some(common::jdk_modules().as_path()),
    );
    if report.has_errors || report.classes.is_empty() {
        return (Outcome::Rejected, report.diagnostics);
    }
    let box_class = common::find_box_class(&report.classes).expect("a box() class");
    let answer = common::run_box(&report.classes, &box_class, &classpath).expect("box() answers");
    (Outcome::Answer(answer), report.diagnostics)
}

fn krusty_jvm_outcome(defect: &Defect, arguments: &[&str]) -> Outcome {
    let source = jvm_main_source(defect);
    let source = source.as_str();
    // The CLI takes the language features by the names of its release, where a program's directive
    // is read for the release it is compiled under, which a module graph's feature needs.
    if enables_test_only_feature(source) || jvm_module_graph(defect.source).is_some() {
        return krusty_jvm_in_process_outcome(defect, arguments).0;
    }
    let dependencies = jvm_dependencies(defect);
    let work = common::scratch_dir().expect("allocate the CLI fixture");
    let path = work.join("Main.kt");
    let output = work.join("out");
    std::fs::write(&path, source).expect("write the CLI fixture");
    let result = std::process::Command::new(common::krusty_binary())
        .args(["-d", output.to_str().expect("UTF-8 output"), "-no-reflect"])
        .args(classpath_flag(&dependencies).into_iter().flatten())
        .args(language_arguments(source))
        .args(plugin_arguments(source))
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
    classpath.extend(dependencies);
    Outcome::Answer(common::run_box(&classes, &box_class, &classpath).expect("box() answers"))
}

#[test]
fn contextual_extension_receiver_reports_the_reference_diagnostics_on_each_target() {
    use krusty::features::LangFeatures;
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
    use krusty::kotlin_version::QuirkFixes;

    const SOURCE: &str =
        include_str!("kotlinc_defects/contextSensitiveCompanionExtensionReceiver.kt");
    const FILE: &str = "ContextualReceiver.kt";
    const ERROR: &str = "unresolved reference 'unrelatedColor'.";

    let release = ReferenceProfile::of_release(environment_release());
    let quirk = Quirk::ContextSensitiveResolutionAcceptsUnrelatedExtensionReceiver;
    let has_defect = release.has(quirk);
    let flag = format!("-Xfix-kotlinc-defects={}", quirk.name());
    let fixes = QuirkFixes::from_argument(&flag).unwrap().unwrap();
    let default = LangFeatures::from_source_in_environment(SOURCE);
    let fixed = default.clone().with_fixes(fixes);

    for (target, semantics) in [
        (CompilationTarget::Jvm, None),
        (CompilationTarget::Native, Some(KlibStdlibSemantics::Native)),
        (CompilationTarget::WasmJs, Some(KlibStdlibSemantics::Wasm)),
        (CompilationTarget::WasmWasi, Some(KlibStdlibSemantics::Wasm)),
    ] {
        let mut arguments = common::language_directives::kotlinc_args(SOURCE);
        if target == CompilationTarget::Native {
            arguments.extend(common::kotlin_native_directive_arguments(SOURCE));
        }
        let reference = common::reference_outcome(target, &[(FILE, SOURCE)], &arguments)
            .unwrap_or_else(|| panic!("{target:?} reference is required"));
        assert_eq!(reference.accepted, has_defect, "{target:?} reference");
        let reference_errors = if has_defect {
            Vec::new()
        } else {
            vec![format!("{FILE}:12:28: {ERROR}")]
        };
        assert_eq!(reference.errors, reference_errors, "{target:?} reference");

        let klib = semantics.map(|semantics| {
            let stdlib = krusty::toolchain::kotlin_stdlib_klib(target)
                .unwrap_or_else(|| panic!("{target:?} stdlib is required"));
            KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(stdlib, semantics)])
                .unwrap_or_else(|error| panic!("{target:?} stdlib: {error}"))
        });
        let diagnostics = |features: &LangFeatures| {
            let records = if let Some(libraries) = &klib {
                common::front_end_diagnostic_records_with_provider(
                    SOURCE,
                    krusty::frontend::PlatformProvider::new(
                        target,
                        Box::new(libraries.for_compilation()),
                    ),
                    features,
                )
            } else {
                common::front_end_diagnostic_records_with_features_for(
                    target,
                    SOURCE,
                    &[common::stdlib_jar()],
                    Some(&common::jdk_modules()),
                    features,
                )
            };
            common::diagnostic_locations(SOURCE, &records)
        };

        let expected = [format!("12:28: error: {ERROR}")];
        let expected_default: &[String] = if has_defect { &[] } else { &expected };
        assert_eq!(
            diagnostics(&default),
            expected_default,
            "{target:?} default"
        );
        assert_eq!(diagnostics(&fixed), expected, "{target:?} with {flag}");
    }
}

#[test]
fn contextual_associated_properties_require_a_unique_applicable_declaration() {
    const SOURCE: &str = include_str!("kotlinc_defects/contextualAssociatedPropertySelection.kt");
    const FILE: &str = "ContextualAssociated.kt";
    let args = common::language_directives::kotlinc_args(SOURCE);
    let diagnostics =
        common::compiler_diagnostics_with_reference_args(&[(FILE, SOURCE)], &[], &args);
    common::expect_identical_rejection(&diagnostics, "contextual associated properties");
    assert_eq!(
        common::compiler_errors(&diagnostics.reference_stderr),
        [
            (10, 26, "unresolved reference 'required'."),
            (11, 13, "unresolved reference 'required'."),
            (12, 10, "no context argument for 'label: String' found."),
        ]
        .map(|(line, column, message)| common::CompilerError {
            file: FILE.to_owned(),
            line,
            column,
            message: message.to_owned(),
        })
    );
}

/// Under `-Xfix-kotlinc-defects`, the two reads of the equal extension properties are ambiguous,
/// and so is each invoke call the defect lets kotlinc bind (with and without a lambda): the complete
/// diagnostics, in order.
#[test]
fn invoke_call_on_equal_extension_properties_reports_every_ambiguity_under_the_fix() {
    let source = include_str!("box_regressions/invokeCallOnEqualExtensionProperties.kt");
    let work = common::scratch_dir().expect("allocate the CLI fixture");
    let path = work.join("Main.kt");
    std::fs::write(&path, source).expect("write the CLI fixture");
    let result = std::process::Command::new(common::krusty_binary())
        .args(["-d", &path_text(&work.join("out")), "-no-reflect"])
        .arg("-Xfix-kotlinc-defects")
        .arg(&path)
        .output()
        .expect("run the krusty CLI");
    let _ = std::fs::remove_dir_all(&work);
    assert!(!result.status.success());
    let diagnostics = String::from_utf8(result.stderr).expect("UTF-8 diagnostics");
    let headers = diagnostics
        .lines()
        .filter_map(|line| line.find("Main.kt:").map(|at| &line[at..]))
        .collect::<Vec<_>>();
    assert_eq!(
        headers,
        [
            "Main.kt:13:16: error: cannot infer type for type parameter 'R'. Specify it explicitly.",
            "Main.kt:13:26: error: overload resolution ambiguity between candidates:",
            "Main.kt:13:33: error: unresolved reference 'it'.",
            "Main.kt:14:23: error: overload resolution ambiguity for member 'edge'",
            "Main.kt:15:17: error: cannot infer type for type parameter 'R'. Specify it explicitly.",
            "Main.kt:15:27: error: overload resolution ambiguity between candidates:",
        ],
        "{diagnostics}"
    );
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
    native_outcome_and_diagnostics(source, compilation, arguments, true)
}

/// A Native compilation of `source` under `arguments`, which reproduces kotlinc-native when
/// `compatible`, and otherwise follows the language by default.
fn native_outcome_and_diagnostics(
    source: &str,
    compilation: common::FragmentCompilation,
    arguments: &[&str],
    compatible: bool,
) -> Option<(Outcome, String)> {
    let compatibility = compatible.then_some(krusty::kotlin_version::KOTLINC_COMPATIBLE);
    let target = krusty_native::NativeTarget::host()?;
    if !krusty_native::can_link(target) {
        return None;
    }
    let work = common::scratch_dir().expect("allocate the Native fixture");
    let quirk_arguments: Vec<&str> = compatibility
        .into_iter()
        .chain(
            arguments
                .iter()
                .copied()
                .filter(|argument| QuirkFixes::from_argument(argument).is_some()),
        )
        .collect();
    let program = krusty_native_program(&work, source, compilation, &quirk_arguments);
    let outcome = program.map(|program| {
        let result = std::process::Command::new(common::krusty_binary())
            .arg("kotlinc-native")
            .args(compatibility)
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
        // krusty's Native runtime ends an uncaught exception with the exit status a shell
        // reports for a process that died of `abort()`, `128 + SIGABRT`.
        if run.status.code() == Some(128 + libc::SIGABRT) {
            return (Outcome::Signal(libc::SIGABRT), diagnostics);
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
    quirk_arguments: &[&str],
) -> Option<KrustyNativeProgram> {
    if let Some(fixture) = cinterop_fixture(source) {
        // The library krusty's own `cinterop` makes from the fixture, under the quirk arguments
        // the program is compiled with.
        let (def, include) = write_cinterop_fixture(work, &fixture);
        let library = work.join("library.klib");
        let built = std::process::Command::new(common::krusty_binary())
            .arg("cinterop")
            .args(quirk_arguments)
            .arg("-def")
            .arg(&def)
            .args(["-Xccall-mode", "direct", "-compiler-option"])
            .arg(format!("-I{}", include.display()))
            .arg("-o")
            .arg(&library)
            .output()
            .expect("run krusty cinterop");
        assert!(
            built.status.success(),
            "krusty cinterop builds the fixture library:\n{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let path = work.join("box.kt");
        std::fs::write(&path, format!("{source}\nfun main() {{ print(box()) }}\n"))
            .expect("write the Native fixture");
        return Some(KrustyNativeProgram {
            sources: vec![path],
            libraries: vec![library],
            arguments: Vec::new(),
            standard_library: Vec::new(),
        });
    }
    if source.contains("// MODULE:") {
        let program = common::kotlin_native_module_klibs(&work.join("modules"), source)?;
        return Some(KrustyNativeProgram {
            arguments: program
                .module_name_arguments()
                .into_iter()
                .chain(program.fragment_arguments(compilation).iter().cloned())
                .collect(),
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
    let has_defect = ReferenceProfile::of_release(environment_release())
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

/// Match kotlinc-native's default behavior and keep the fix flag working on both releases.
#[test]
fn krusty_matches_native_platform_class_actualization_with_and_without_the_fix() {
    let compilation = common::FragmentCompilation::Separate;
    let Some((default, diagnostics)) =
        krusty_native_outcome_and_diagnostics(PLATFORM_CLASS_OVER_LIBRARY_CLASS, compilation, &[])
    else {
        return;
    };
    let reference = ReferenceProfile::of_release(krusty::kotlin_version::environment_release());
    if reference.has(Quirk::SeparateKmpCompilationCannotActualizeAFragmentLibraryClass) {
        assert_eq!(default, Outcome::Rejected);
        assert_eq!(
            diagnostics,
            "<work>/modules/module-0001/source-0001/app-platform.kt:18:1: error: the platform \
             fragment's class `Single` redeclares one of the library `lib-platform`, which a common \
             fragment depends on: kotlinc-native cannot actualize it with -Xseparate-kmp-compilation \
             and fails with `Key Module <app-platform> is missing in the map` (KT-89466)\nobject Single {\n^\n"
        );
    } else {
        assert_eq!(default, Outcome::Answer("OK".to_string()));
        assert!(diagnostics.is_empty(), "{diagnostics}");
    }
    assert_eq!(
        krusty_native_outcome(
            PLATFORM_CLASS_OVER_LIBRARY_CLASS,
            compilation,
            &[QuirkKind::Defect.fix_argument().expect("a defect flag")]
        ),
        Some(Outcome::Answer("OK".to_string()))
    );
}

/// Every shape of reference that binds more than one value fails in kotlinc 2.4's JVM lowering:
/// several contexts of a function, a receiver with a context, and several contexts of a property.
/// A single context still compiles (`contextualFunctionReferences.kt`). The fix gives the answer
/// kotlinc 2.5 gives.
/// What krusty reports where kotlinc 2.4's JVM lowering fails.
const KOTLINC_REFERENCE_LOWERING_FAILURE: &str =
    "backend Internal error: Exception during IR lowering of a callable reference that binds several values";

#[test]
fn a_reference_binding_several_values_fails_in_the_jvm_lowering_until_fixed() {
    let quirk = Quirk::JvmContextualReferenceBindingSeveralValuesCrashes;
    let fix = format!("-Xfix-kotlinc-defects={}", quirk.name());
    for source in [
        include_str!("kotlinc_defects/contextualReferenceBindsSeveralValues.kt"),
        include_str!("kotlinc_defects/contextualReferenceBindsReceiverAndContext.kt"),
        include_str!("kotlinc_defects/contextualPropertyReferenceBindsSeveralValues.kt"),
    ] {
        let case = Defect {
            source,
            ..defect(quirk).expect("the several-value reference defect")
        };
        let has_defect = environment_release() < KotlinVersion::V2_5_0;
        let expected = if has_defect {
            &case.with_defect
        } else {
            &case.fixed
        };
        if let Some(outcome) = kotlinc_outcome(KotlincPlatform::Jvm, &case) {
            assert_eq!(&outcome, expected, "kotlinc: {source}");
        }
        let (outcome, diagnostics) = krusty_jvm_in_process_outcome(&case, &[]);
        assert_eq!(&outcome, expected, "krusty: {source}");
        let reported = if has_defect {
            vec![KOTLINC_REFERENCE_LOWERING_FAILURE.to_owned()]
        } else {
            Vec::new()
        };
        assert_eq!(diagnostics, reported, "krusty diagnostics: {source}");
        let (outcome, diagnostics) = krusty_jvm_in_process_outcome(&case, &[&fix]);
        assert_eq!(outcome, case.fixed, "krusty fix: {source}");
        assert_eq!(diagnostics, Vec::<String>::new(), "krusty fix: {source}");
    }
}

/// What krusty reports where kotlinc 2.4's JVM lowering fails on a dependency's companion extension.
const KOTLINC_COMPANION_EXTENSION_FAILURE: &str = "backend Internal error: Exception during IR lowering of a use of a dependency's companion extension";

/// A call, a read and a write of a dependency's written `companion fun/val/var C.name`, and a call
/// with version overloads, each fail in kotlinc 2.4's JVM lowering (`SyntheticAccessorLowering`,
/// an `IndexOutOfBoundsException`), while the same uses in the declaring module compile
/// (`companionExtensionsFromAnotherPackage.kt`). The fix gives the answer kotlinc 2.5 gives.
#[test]
fn a_dependencys_companion_extension_fails_in_the_jvm_lowering_until_fixed() {
    let quirk = Quirk::JvmCompanionExtensionUseFromDependencyFailsToLower;
    let fix = format!("-Xfix-kotlinc-defects={}", quirk.name());
    for source in [
        include_str!("box_regressions/multimodule/companionExtensionsFromDependency.kt"),
        include_str!(
            "box_regressions/multimodule/CompanionExtensionVersionOverloadsAcrossModules.kt"
        ),
    ] {
        let case = Defect {
            source,
            ..defect(quirk).expect("the dependency companion extension defect")
        };
        let has_defect = environment_release() < KotlinVersion::V2_5_0;
        let expected = if has_defect {
            &case.with_defect
        } else {
            &case.fixed
        };
        if let Some(outcome) = kotlinc_outcome(KotlincPlatform::Jvm, &case) {
            assert_eq!(&outcome, expected, "kotlinc: {source}");
        }
        let (outcome, diagnostics) = krusty_jvm_in_process_outcome(&case, &[]);
        assert_eq!(&outcome, expected, "krusty: {source}");
        let reported = if has_defect {
            vec![KOTLINC_COMPANION_EXTENSION_FAILURE.to_owned()]
        } else {
            Vec::new()
        };
        assert_eq!(diagnostics, reported, "krusty diagnostics: {source}");
        let (outcome, diagnostics) = krusty_jvm_in_process_outcome(&case, &[&fix]);
        assert_eq!(outcome, case.fixed, "krusty fix: {source}");
        assert_eq!(diagnostics, Vec::<String>::new(), "krusty fix: {source}");
    }
}

#[test]
fn contextual_reference_hash_follows_the_native_and_jvm_profiles() {
    if environment_release() < KotlinVersion::V2_5_0 {
        return;
    }

    let quirk = Quirk::KlibBoundReferenceHashIncludesBoundValues;
    let case = Defect {
        source: include_str!("kotlinc_defects/contextualReferenceHashCodeSeesContexts.kt"),
        with_defect: Outcome::Answer("OK".into()),
        fixed: Outcome::Answer("hash order: []".into()),
        ..defect(quirk).expect("the bound callable reference hash defect")
    };
    let fix = format!("-Xfix-kotlinc-defects={}", quirk.name());
    for (platform, expected) in [
        (KotlincPlatform::Jvm, &case.fixed),
        (KotlincPlatform::Native, &case.with_defect),
    ] {
        if let Some(outcome) = kotlinc_outcome(platform, &case) {
            assert_eq!(&outcome, expected, "kotlinc on {platform:?}");
        }
        if let Some(outcome) = krusty_outcome(platform, &case, &[]) {
            assert_eq!(&outcome, expected, "krusty on {platform:?}");
        }
        if let Some(outcome) = krusty_outcome(platform, &case, &[&fix]) {
            assert_eq!(outcome, case.fixed, "krusty fix on {platform:?}");
        }
    }
}

/// kotlinc on Kotlin/Native compares the contexts a reference converted in place to a fun interface
/// binds, so conversions over different contexts differ. krusty's own Native backend does not
/// convert such a reference yet, so only kotlinc is asked.
#[test]
fn kotlinc_native_compares_the_contexts_of_a_fused_conversion() {
    let case = defect(Quirk::WasmFusedFunInterfaceReferenceIgnoresContexts)
        .expect("the fused conversion defect has a program");
    if let Some(outcome) = kotlinc_outcome(KotlincPlatform::Native, &case) {
        assert_eq!(outcome, case.fixed, "kotlinc on Native");
    }
}

/// A type parameter with a non-nullable bound is as unchecked an `==` operand as a class type; one
/// that `Any?` bounds keeps the test.
#[test]
fn a_bounded_type_parameter_operand_of_equality_is_unchecked_on_native() {
    let case = Defect {
        source: include_str!("kotlinc_defects/nonNullBoundEqualityOfNull.kt"),
        ..defect(Quirk::NativeEqualityReceiverIsNotChecked)
            .expect("the unchecked equality defect has a program")
    };
    if let Some(outcome) = kotlinc_outcome(KotlincPlatform::Native, &case) {
        assert_eq!(outcome, case.with_defect, "kotlinc on Native");
    }
    if let Some(outcome) = krusty_outcome(KotlincPlatform::Native, &case, &[]) {
        assert_eq!(outcome, case.with_defect, "krusty on Native");
    }
    let fix = QuirkKind::Defect.fix_argument().expect("a defect flag");
    if let Some(outcome) = krusty_outcome(KotlincPlatform::Native, &case, &[fix]) {
        assert_eq!(outcome, case.fixed, "krusty on Native with the fix");
    }
}

/// krusty reports kotlinc-native's failure on a primitive bound after an interface bound as one
/// error, and compiles the program once the defect is fixed.
#[test]
fn krusty_reports_native_primitive_bound_failure_with_and_without_the_fix() {
    let source = include_str!("kotlinc_defects/primitiveBoundAfterInterfaceBound.kt");
    let compilation = common::FragmentCompilation::Together;
    let Some((default, diagnostics)) =
        krusty_native_outcome_and_diagnostics(source, compilation, &[])
    else {
        return;
    };
    assert_eq!(default, Outcome::Rejected);
    assert_eq!(
        diagnostics,
        "<work>/box.kt:1:1: error: backend Internal error: kotlinc-native fails lowering a call \
         of a function whose type parameter has a primitive class bound after an interface \
         bound\n// A type parameter bounded by an interface first and by a primitive class \
         second. kotlinc-native\n^\n"
    );
    assert_eq!(
        krusty_native_outcome(
            source,
            compilation,
            &[QuirkKind::Defect.fix_argument().expect("a defect flag")]
        ),
        Some(Outcome::Answer("OK".to_string()))
    );
}
