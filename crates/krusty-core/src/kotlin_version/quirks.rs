//! Behavior of particular reference kotlinc releases that no `LanguageFeature` carries.
//!
//! kotlinc releases differ in more than their feature tables: a release fixes a bug, or changes an
//! output detail, without any `-XXLanguage:` switch or `-language-version` reproducing the old
//! behavior. krusty reproduces each supported release exactly, so it models every such difference
//! as one [`Quirk`]: a named behavior with the range of releases that have it.
//!
//! The releases a quirk spans are recorded once, in the `quirks!` table below, and nowhere else. A
//! release's whole profile is resolved once into a private bit set held by its
//! [`super::ReferenceProfile`]. Consumers ask the compilation's profile
//! ([`super::ReferenceProfile::has`]) and never hold the bit set or compare versions themselves.
//!
//! - **A new quirk** is one entry in that table and one `has` test at the place that implements
//!   the old behavior, read from the compilation's profile. Adding a release to the `kotlin-versions` manifest needs no edit here.
//! - **Every quirk has a [`QuirkKind`].** The JVM reproduces every quirk by default, because kotlinc
//!   is its specification, and a compilation fixes only the quirks its [`QuirkFixes`] name.
//!   Kotlin/Native and Kotlin/Wasm follow the language by default ([`QuirkFixes::contract`]):
//!   `-Xkotlinc-compatible` reproduces their kotlinc, and the keys then fix the quirks they name:
//!   - **An output detail** (metadata stamps, debug names, diagnostic positions and wording) stays
//!     as the release has it in every mode.
//!   - **A defect** makes kotlinc compile a program wrongly: it rejects valid code, computes a
//!     wrong value, or binds a call the language rules bind otherwise. `-Xfix-kotlinc-defects`
//!     fixes it, compiling as the release that fixed it does, or as the language rule says when no
//!     release has yet.
//!   - **A platform behavior** is where kotlinc-native or kotlinc-wasm behaves differently from
//!     kotlinc on the JVM: a class initializes in another order, or a library function answers
//!     another value. `-Xjvm-platform-behavior` gives the JVM's behavior instead.
//!
//!   One kind is the other way round. **A Native runtime detail** is something a kotlinc-native
//!   program can observe that Kotlin does not promise, such as the class behind a `List`, and that
//!   krusty's faster Native runtime does not reproduce. A compilation leaves these out by default
//!   and `-Xkotlinc-native-runtime` reproduces them.
//!
//!   Each flag fixes every quirk of its kind, or only the quirks it names
//!   (`-Xfix-kotlinc-defects=NameA,NameB`). Every defect and platform behavior has a program in
//!   `tests/kotlinc_defects_e2e.rs` that shows kotlinc still has it in the releases the table
//!   names and that its flag fixes it.
//! - **Dropping an old release** from the manifest leaves quirks that no modeled release has
//!   anymore. `every_quirk_affects_a_modeled_release` names them; deleting the entry makes the
//!   compiler point at every consumer, whose quirk branch is then dead and goes with it.

use super::KotlinVersion;

/// The releases that have a quirk: from `since` (`None`: every release krusty knows) up to, but
/// excluding, `fixed_in` (`None`: still present in the newest supported release). `fixed_in`
/// may name a release the manifest does not list yet.
#[derive(Clone, Copy, Debug)]
struct Affected {
    since: Option<KotlinVersion>,
    fixed_in: Option<KotlinVersion>,
}

impl Affected {
    const fn contains(self, release: KotlinVersion) -> bool {
        let after_since = match self.since {
            Some(since) => !precedes(release, since),
            None => true,
        };
        let before_fix = match self.fixed_in {
            Some(fixed_in) => precedes(release, fixed_in),
            None => true,
        };
        after_since && before_fix
    }
}

/// `left < right` in release order, usable in a `const` profile.
const fn precedes(left: KotlinVersion, right: KotlinVersion) -> bool {
    if left.major != right.major {
        return left.major < right.major;
    }
    if left.minor != right.minor {
        return left.minor < right.minor;
    }
    left.patch < right.patch
}

/// What a [`Quirk`] is, which decides the flag that fixes it. See the module documentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuirkKind {
    /// An output detail, which every compilation reproduces.
    Output,
    /// A kotlinc defect, which `-Xfix-kotlinc-defects` fixes.
    Defect,
    /// A platform kotlinc's difference from the JVM's, which `-Xjvm-platform-behavior` fixes.
    PlatformBehavior,
    /// A detail of kotlinc-native's runtime that Kotlin does not promise and krusty's Native
    /// runtime leaves out by default, which `-Xkotlinc-native-runtime` reproduces.
    NativeRuntime,
}

impl QuirkKind {
    /// The compiler argument that fixes the quirks of this kind; `None` for an output detail.
    pub const fn fix_argument(self) -> Option<&'static str> {
        match self {
            QuirkKind::Output | QuirkKind::NativeRuntime => None,
            QuirkKind::Defect => Some(FIX_KOTLINC_DEFECTS),
            QuirkKind::PlatformBehavior => Some(JVM_PLATFORM_BEHAVIOR),
        }
    }

    /// The compiler argument that reproduces the quirks of this kind, for the one kind a
    /// compilation leaves out by default.
    pub const fn reproduce_argument(self) -> Option<&'static str> {
        match self {
            QuirkKind::NativeRuntime => Some(KOTLINC_NATIVE_RUNTIME),
            QuirkKind::Output | QuirkKind::Defect | QuirkKind::PlatformBehavior => None,
        }
    }
}

/// A platform kotlinc compiles for, where a [`Quirk`] can change a program's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KotlincPlatform {
    /// kotlinc on the JVM.
    Jvm,
    /// kotlinc-native.
    Native,
    /// kotlinc for Kotlin/Wasm with the JavaScript host.
    WasmJs,
    /// kotlinc for Kotlin/Wasm with the WASI host.
    WasmWasi,
}

/// The argument that fixes kotlinc's defects ([`QuirkKind::Defect`]).
pub const FIX_KOTLINC_DEFECTS: &str = "-Xfix-kotlinc-defects";

/// The argument that gives the JVM's behavior where a platform's kotlinc differs from it
/// ([`QuirkKind::PlatformBehavior`]).
pub const JVM_PLATFORM_BEHAVIOR: &str = "-Xjvm-platform-behavior";

/// The argument that reproduces kotlinc-native's runtime where krusty's own differs from it
/// ([`QuirkKind::NativeRuntime`]).
pub const KOTLINC_NATIVE_RUNTIME: &str = "-Xkotlinc-native-runtime";

/// The argument that makes a Kotlin/Native compilation reproduce kotlinc's defects and platform
/// behaviors, which it fixes by default ([`QuirkFixes::contract`]). The JVM reproduces kotlinc by
/// default, so the argument changes nothing there.
pub const KOTLINC_COMPATIBLE: &str = "-Xkotlinc-compatible";

/// Declares every [`Quirk`] with the releases that have it and its [`QuirkKind`]. Each entry
/// documents the behavior the affected releases show, which is what a `has` test selects.
macro_rules! quirks {
    ($(
        $(#[$doc:meta])*
        $name:ident {
            since: $since:expr,
            fixed_in: $fixed_in:expr,
            kind: $kind:ident,
            platforms: [$($platform:ident),* $(,)?]
            $(, corpus_cases: [$($case:literal),* $(,)?])? $(,)?
        }
    )*) => {
        /// One release-specific kotlinc behavior. See the module documentation.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Quirk {
            $($(#[$doc])* $name,)*
        }

        impl Quirk {
            /// Every quirk, in declaration order.
            pub const ALL: &'static [Quirk] = &[$(Quirk::$name),*];

            const fn affected(self) -> Affected {
                match self {
                    $(Quirk::$name => Affected { since: $since, fixed_in: $fixed_in },)*
                }
            }

            /// What this quirk is.
            pub const fn kind(self) -> QuirkKind {
                match self {
                    $(Quirk::$name => QuirkKind::$kind,)*
                }
            }

            /// The platforms whose kotlinc gives a program another answer because of this quirk;
            /// none for an output detail, which changes no answer.
            pub const fn platforms(self) -> &'static [KotlincPlatform] {
                match self {
                    $(Quirk::$name => &[$(KotlincPlatform::$platform),*],)*
                }
            }

            /// The upstream corpus cases (paths relative to `compiler/testData/codegen/box`) that
            /// exist to exercise this quirk. kotlinc's own answer to such a case is the defect or
            /// platform behavior, so a lane compiles it with the quirk fixed; the quirk's fixture
            /// proves both the kotlinc behavior and krusty's fix.
            pub const fn corpus_cases(self) -> &'static [&'static str] {
                match self {
                    $(Quirk::$name => &[$($($case),*)?],)*
                }
            }

            /// The quirk that declares the corpus case at `path`, if any.
            pub fn covering_corpus_case(path: &str) -> Option<Quirk> {
                Self::ALL.iter().copied().find(|quirk| {
                    quirk
                        .corpus_cases()
                        .iter()
                        .any(|case| path.ends_with(&format!("/{case}")))
                })
            }

            /// The quirk's name, as a fix argument names it.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Quirk::$name => stringify!($name),)*
                }
            }
        }
    };
}

quirks! {
    /// An inlined lambda's parameter whose type is a type parameter bounded by a value class is
    /// cast from the `invoke` argument to the value class's carrier, not unboxed from the value
    /// class, so the program throws `ClassCastException`.
    JvmInlinedLambdaBoundValueClassNotUnboxed {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Jvm],
    }
    /// A lambda result that is a bare name only the call's expected type resolves is committed to
    /// that bound, so the body's value is cast to it, through Kotlin 2.4; 2.5 keeps the body's own
    /// result type. Every other bounded result keeps its own type on both.
    LambdaResultCommitsToExpectedBound {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
        corpus_cases: [],
    }
    /// A qualifier-only classifier hides an expected-type value of the same name (KT-80943).
    ContextSensitiveResolutionStopsAtClassifierWithoutValue {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm, Native, WasmJs, WasmWasi],
    }
    /// A hidden singleton or companion blocks expected-type name lookup (KT-86093).
    ContextSensitiveResolutionStopsAtHiddenQualifier {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm, Native, WasmJs, WasmWasi],
    }
    /// Context-sensitive resolution accepts an extension on an unrelated receiver (KT-82461).
    ContextSensitiveResolutionAcceptsUnrelatedExtensionReceiver {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm, Native, WasmJs, WasmWasi],
    }
    /// An open call type variable cannot contribute its upper bound to contextual name lookup
    /// (KT-75315).
    ContextSensitiveResolutionIgnoresUninferredTypeParameterBounds {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm, Native, WasmJs, WasmWasi],
    }
    /// Atomicfu accepts value parameters whose declared classifier is atomic through Kotlin 2.4.
    AtomicfuAllowsAtomicValueParameters {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// The JVM scripting compiler uses the experimental script template and supplies its jar.
    ScriptUsesExperimentalTemplate {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// A bound script property reference stores the script in a typed outer-instance field.
    ScriptPropertyReferenceUsesTypedReceiver {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// A bound property delegate reevaluates a cast of a stable receiver in each accessor.
    StableDelegateCastReceiversAreInlined {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// A deprecation warning ends with `See https://youtrack.jetbrains.com/issue/KT-1.`; from 2.5
    /// the link is labelled and ends the message: `See: https://youtrack.jetbrains.com/issue/KT-1`.
    DeprecationWarningLinkEndsTheSentence {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A read of a local variable in an annotation argument is `ANNOTATION_ARGUMENT_MUST_BE_CONST`;
    /// from 2.5 it is `NON_CONST_VAL_USED_IN_CONSTANT_EXPRESSION`, as a property's read is.
    LocalVariableAnnotationArgumentIsNotConstant {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A non-constant operand, template part or nested argument of an annotation argument is
    /// reported on the complete argument; from 2.5 on the offending part. Before 2.5 an `if` or
    /// `when` there is an ordinary non-constant value; from 2.5 it has its own diagnostic.
    AnnotationArgumentDiagnosedOnWholeExpression {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A class literal of an unresolved classifier in an annotation argument also earns
    /// `ANNOTATION_ARGUMENT_MUST_BE_CONST` after its `UNRESOLVED_REFERENCE`; from 2.5 the
    /// resolution error is its only diagnostic.
    UnresolvedClassLiteralArgumentMustBeConst {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// KLIB initializers use the old platform failure protocol before the libraries provide
    /// the authenticated `ExceptionInInitializerError` and `NoClassDefFoundError` classes.
    KlibInitializersUseLegacyFailureProtocol {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// A constructor a compiler plugin generates from a class's initializers, such as the
    /// serialization plugin's deserialization constructor, does not evaluate the receiver of a
    /// bound property reference delegate kept in `x$receiver` (`val x by make()::y`). The field
    /// stays null and reading the property throws a `NullPointerException`.
    CopiedBoundReferenceDelegateStoreIsDropped {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Jvm],
    }
    /// Kotlin/Native and Kotlin/Wasm leave the message of `AssertionError(null as Any?)`
    /// absent. The JVM's Java constructor renders that operand as the string `"null"`.
    NullAssertionErrorObjectMessageIsAbsent {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// Kotlin/Native throws its integer divide-by-zero exception without a message.
    NativeIntegerDivisionByZeroHasNoMessage {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native],
    }
    /// Kotlin/Native's `String.encodeToByteArray` writes a lone surrogate as U+FFFD (`EF BF BD`),
    /// where the JVM writes `?`. A library quirk, which only the Native backend tests.
    NativeEncodesALoneSurrogateAsTheReplacementCharacter {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native],
    }
    /// `cinterop -Xccall-mode direct` marks every function a header defines with a body as having
    /// no callable symbol ("defined in a header file"), `extern inline` ones included. Only
    /// internal linkage leaves a function without a symbol: an `extern inline` function (glibc's
    /// `stat`) is still defined by the C library the program links, and a program calls it by that
    /// symbol, as it does through the stock platform libraries.
    NativeCinteropDirectModeLeavesAnExternInlineFunctionUncallable {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Native],
    }
    /// Kotlin/Wasm throws its integer divide-by-zero exception with `Division by zero`.
    WasmIntegerDivisionByZeroHasPlatformMessage {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [WasmJs, WasmWasi],
    }
    /// Before Kotlin 2.5, Wasm WASI prints the simple class name in `Throwable.toString()`.
    WasmWasiThrowableUsesSimpleName {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: PlatformBehavior,
        platforms: [WasmWasi],
    }
    /// JVM, JS and WASI fold a string constant's `length` in an ordinary body before 2.5.
    /// A `const val` initializer folds it in every release.
    StringLengthIsFoldedInBodies {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm, WasmWasi],
    }
    /// Before Kotlin 2.5, Wasm leaves the text of a `Float` or `Double` constant in a body's
    /// string template, `String.plus` or `toString()` to its runtime. The runtime prints `1e-5`
    /// as `0.00001` where folded text is `1.0E-5`. Constant initializers fold on every platform.
    WasmFloatingPointTextIsNotConstantFolded {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: PlatformBehavior,
        platforms: [WasmJs, WasmWasi],
    }
    /// The FIR builder splices an indexed increment or decrement's lowered statements into its
    /// enclosing block. Kotlin 2.5 keeps the update in its own block with its own source range.
    IndexedUpdateSplicesIntoEnclosingBlock {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// Constant folding reaches through an operation over a constant `&&`, `||` or conditional
    /// (`!(NO && true)`), so a `when` branch behind it is dead to codegen and writes no class.
    /// From 2.5 kotlinc keeps such a branch.
    OperationOverConstantBranchIsFolded {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// The JVM optimizer's constant-condition elimination leaves a `goto` that carries a known
    /// `int` to an `if<cond>` jumping there, instead of sending it straight to the branch that
    /// constant takes: a materialized Boolean is tested again (`iconst_1; goto L; …; L: ifne`).
    ConstantGotoNotThreadedToComparison {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// Numeric operations with a NaN operand fold in an ordinary body through 2.4. From 2.5
    /// comparisons and numeric conversions read the NaN at run time, while text can still fold.
    NanOperandFoldedToConstant {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// Constant folding of a floating-point operation whose result is NaN (`0.0 / 0`,
    /// `Double.POSITIVE_INFINITY - Double.POSITIVE_INFINITY`) replaces it with the NaN constant.
    /// From 2.5 kotlinc leaves such an operation to run: `dconst_0; dconst_0; ddiv`. A `const val`
    /// initializer is still evaluated by the frontend and keeps the NaN.
    NanResultFoldedToConstant {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A mismatch in a written value is anchored at the outer expression's start or operator.
    /// From 2.5 a bare qualified access, call or reference points at the selected name.
    ValueMismatchUsesOuterExpressionSpan {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// Reordered calls can move an unbound callable reference with the argument.
    /// Kotlin 2.5 builds a rich reference and freezes it with the other ordered operands.
    NamedArgumentsMoveUnboundCallableReferences {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A callable reference to an `inline` function that is passed as an inline lambda argument
    /// is inlined as an adapter lambda. From 2.5 kotlinc opens a frame of its own for that adapter,
    /// `$i$f$<enclosing function>$<target>`, ahead of the lambda's `$i$a$` marker, which moves up one
    /// slot.
    InlineReferenceTargetOpensItsOwnFrame {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// A property reference an inline call takes always takes a number in the lambda sequence and
    /// leaves its property's name free. From 2.5 it is named like a function reference: it claims
    /// the property's name, and takes a number only when that name is already taken.
    InlinedPropertyReferenceTakesNoName {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// An invalid boxed value-class `operator equals` suggests a typed overload.
    /// From 2.5 only an inline value class receives the suggestion.
    BoxedValueClassEqualsSuggestsTypedOverload {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// Folding an inline operation to a literal drops its JVM debug-line boundary.
    /// Kotlin 2.5 preserves the boundary at the folded value.
    FoldedInlineCallDropsLineBoundary {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// A function reference converted to a fun interface whose converted slot is contravariantly
    /// projected (`Consumer<in T>`) is wrapped by a separate adapter class, not fused with the
    /// interface. Kotlin 2.5 fuses it like any other conversion.
    ProjectedFunInterfaceReferenceNotFused {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// Nullable type checks put the non-null instance test before the null arm.
    NullableInstanceOfTestsNonNullFirst {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// The `remove(Object)` bridge of a collection over `Int` tests its null-accepting boxed
    /// argument as `null || is Integer`: the null arm pushes `true` and both arms reach the one
    /// branch. From 2.5.0 a null argument branches straight past the type test.
    BoxedIntRemoveBridgeJoinsNullTest {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// `-jvm-target` accepts `1.8` and `9` through `26`; `27` and `28` are unknown targets. From
    /// 2.5 kotlinc also accepts `27` and `28`.
    JvmTargetsEndAt26 {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// Before 2.5 a contextual function reference with one capture stores it in the runtime
    /// carrier's receiver slot. Later carriers record bound contexts in an array.
    ContextualFunctionReferenceUsesReceiverSlot {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// A `fun interface` constructed through a generic `typealias` does not check an inferred
    /// alias argument against the interface parameter's bound, so `Alias { "text" }` compiles for
    /// `typealias Alias<E> = Numbered<E>` over `Numbered<T : Number>`. The JVM program fails to
    /// link at runtime; Native and Wasm construct the instance.
    AliasSamConstructorSkipsInferredBound {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Jvm, Native, WasmJs, WasmWasi],
    }
    /// The JVM backend of kotlinc 2.4 cannot lower a callable reference that binds more than one
    /// value into its carrier: two or more context arguments, or a bound receiver together with a
    /// context argument. `FunctionReferenceLowering` and `PropertyReferenceLowering` fail with an
    /// internal error, and a single context compiles. From 2.5 the carrier records bound contexts
    /// in an array.
    JvmContextualReferenceBindingSeveralValuesCrashes {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm],
    }
    /// The JVM backend of kotlinc 2.4 cannot lower a use of a dependency's written
    /// `companion fun/val/var C.name`: `SyntheticAccessorLowering` fails with an internal error
    /// (an `IndexOutOfBoundsException`) on any call, read or write of one from another module, while
    /// the same use in the declaring module compiles. From 2.5 it lowers.
    JvmCompanionExtensionUseFromDependencyFailsToLower {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm],
    }
    /// A JVM SAM lambda whose type parameter has several bounds instantiates the interface method at
    /// the parameter's erasure, its first bound, so the metafactory cannot convert the slot to a
    /// lambda parameter written as another bound, and the program dies at its first call. From 2.5
    /// kotlinc links the call.
    JvmSamLambdaBoundErasedSlotFailsToLink {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm],
    }
    /// A JVM function reference constructor calls its bound receiver `receiver0` through 2.4.
    /// From 2.5 kotlinc names that parameter `receiver`.
    BoundFunctionReferenceNumbersReceiver {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// A lambda class's bridge to a Java interface method leaves that method's unnamed parameter
    /// out of its local-variable table through 2.4. From 2.5 kotlinc lists it as `p<ordinal>`.
    LambdaBridgeOmitsUnnamedJavaParameter {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// A feature's `forcesPreReleaseBinariesBefore` bound includes the named language level.
    /// From 2.5 it excludes that level.
    FeaturePreReleaseBoundIsInclusive {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// Written companion extensions use the ordinary receiver fields plus the static flag.
    /// From 2.5 their associated classifier uses dedicated receiver fields.
    CompanionExtensionMetadataUsesStaticFlag {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// Keep a Kotlin 1.7 version requirement beside definitely non-null types in metadata.
    /// Kotlin 2.5 keeps the types' flags and omits the requirement record.
    DefinitelyNonNullTypeHasVersionRequirement {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// The first marker in bytecode order gets scope one when inlining a numbered method.
    /// From 2.5 it is the method's unnumbered marker (KT-88995).
    NumberedInlineRootFollowsBytecodeOrder {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// `-Xreturn-value-checker` takes only `disable`, `check` and `full`; from 2.5 it also takes
    /// `default`, which leaves the mode to the language version.
    ReturnValueCheckerHasNoDefaultMode {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A `null` function value suspend-converted to a nullable suspend function type converts to an
    /// adapter whose `invoke` yields `null`, instead of staying `null` (KT-89451).
    NullFunctionValueConvertsToAdapter {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm],
    }
    /// A `null` function value held by a type parameter with a nullable function bound, passed
    /// where a suspend function type is expected, converts to an adapter that invokes it without a
    /// null check: calling it throws `NullPointerException`.
    NullTypeParameterFunctionValueIsDereferenced {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm],
    }
    /// A callable reference to a `vararg` function takes an expected input that the enclosing call
    /// declares as one of its own type variables (`f: (T) -> Int`) as one collected element, even
    /// when the variable is an array of the vararg's own classifier: `arr.let(::count)` counts one
    /// element (KT-90169). A concrete or array-shaped input still takes the whole array.
    VarargReferenceTakesTypeVariableInputAsElement {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm],
    }
    /// An array supplied whole to a callable reference's vararg is spread into a fresh array.
    CallableReferenceSpreadsWholeVarargInput {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [],
    }
    /// Lambda literals implement contravariantly projected SAM methods directly.
    ProjectedSamUsesDirectLambda {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// An explicit context argument of a contextual extension call is evaluated before the
    /// extension receiver, in the order the parameters are passed, although it is written after it.
    /// From 2.5 kotlinc evaluates operands in the order they are written.
    ContextArgumentEvaluatedBeforeExtensionReceiver {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm],
    }
    /// When a Java dependency is missing from an intersection type, a subsequent unresolved
    /// member omits that receiver from the message. Kotlin 2.5 retains the intersection.
    MissingIntersectionMemberOmitsReceiver {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// Clashes on generated JVM facade methods point at the source package directive.
    JvmFacadeClashPointsToPackageDirective {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// Generated and inherited JVM signature clashes point to the owning classifier's name.
    JvmClashPointsToClassName {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// A JVM signature clash on a written declaration points to its start,
    /// including annotations and modifiers.
    JvmSourceClashPointsToDeclarationStart {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// kotlinc's Parcelize plugin appends the `CREATOR` field to the parcelized class, after its
    /// other declarations: it follows the class's own fields and initializes after the companion
    /// object. From 2.5 it inserts `CREATOR` before every declaration, so it leads the field table
    /// and initializes before the companion object.
    ParcelizeCreatorIsLastDeclaration {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// The anonymous-object transformer writes retained fields before its generated constructor.
    /// From 2.5 it writes them after the constructor, before it writes the other methods.
    InlineObjectDeclaredFieldsLeadConstructor {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// The body constant evaluator recognizes numeric `inc` and `dec` by builtin callable
    /// identity, independently of the language feature for constant initializers.
    NumericStepCallsAreFolded {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [],
    }
    /// The IR constant folder folds `Char.code` of a constant (`f('a'.code)` loads `97` with no
    /// inlined call). From 2.5 it leaves the inline getter to run, so the call ends an inlined
    /// call and the line table marks the caller's line again; a `const val` initializer is still
    /// evaluated by the frontend.
    CharCodeOfConstantIsFolded {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A copy of an inline function's anonymous object declares its fields before the objects its
    /// constructor and methods create are regenerated, so a field whose type is such an object
    /// keeps the original class's type while the code stores the regenerated copy: reading the
    /// object throws `NoSuchFieldError`.
    InlineObjectFieldKeepsOriginalNestedType {
        since: None,
        fixed_in: Some(KotlinVersion::new(2, 5, 0)),
        kind: Defect,
        platforms: [Jvm],
    }
    /// A class's `Companion` field leads its field table, before the instance fields, and the
    /// statics hoisted from its companion object follow the instance fields. From 2.5 kotlinc
    /// writes the field table in program order: the `Companion` field and the companion's hoisted
    /// statics stand where the `companion object` is declared among the class's properties.
    CompanionFieldLeadsFieldTable {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A class's static state initializes with its `companion object` first: the companion is
    /// constructed, then every `companion { }` block property of the class is stored, then the
    /// companion's initializer body runs. From 2.5 kotlinc initializes in program order: the block
    /// properties written before the `companion object`, the companion, then the ones after it.
    /// kotlinc-native has it too; kotlinc-wasm initializes in program order in every release. A
    /// defect: the program's side effects run in another order than it is written in.
    ClassStaticsInitializeBeforeCompanionBody {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm, Native],
    }
    /// Abstract and sealed value classes omit implicit `Any` member declarations in metadata.
    OpenValueClassMetadataOmitsImplicitAnyMembers {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// A not-null operator (`!!`, the left of `?:`, the receiver of `?.`) applied to a nullable
    /// intersection fixed below an upper type (`pick(a, b)!!` with `S : Base`) narrows it to a new
    /// intersection that publishes `Any`. From 2.5 kotlinc keeps the upper type, so the result still
    /// approximates to the bound; a smart cast (`if (x != null) x`) still publishes `Any`.
    NotNullOperatorDropsIntersectionApproximation {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A `tailrec` function's recursive infix call or operator expression is reported at the infix
    /// name or the operator token. From 2.5 the position is the start of the whole expression,
    /// as wide as the function's name.
    TailrecDotlessCallReportedAtOperator {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// In a `tailrec` function a recursive call followed by `return Unit` is not a tail call:
    /// reading the `Unit` object is an instruction after it. From 2.5 it is not.
    TailrecUnitObjectReturnFollowsCall {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// In a `tailrec` function with a non-null result, a recursive call that is the left operand of
    /// `?:` in tail position is itself a tail call. From 2.5 an elvis operand never is.
    TailrecElvisLeftOperandIsTail {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// Kotlin 2.5 writes the parameters of a callable reference's adapter into a KLIB with the
    /// `ADAPTER_PARAMETER_FOR_CALLABLE_REFERENCE` origin; through 2.4 they are ordinary `DEFINED`
    /// value parameters.
    KlibReferenceAdapterParametersHaveAdapterOrigin {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// Through 2.4 a JVM callable reference's adapter can restore its reference line at its
    /// return. Kotlin 2.5 gives the rich adapter's synthetic return undefined source offsets.
    JvmCallableReferenceAdapterReturnHasSourceLine {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// Kotlin/JVM runs only mandatory optimizer passes on methods named `…$$forInline`.
    /// Through 2.4 the exemption follows the inline suspend body origin instead.
    JvmMandatoryOptimizationUsesInlineCopyName {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// Through 2.4, generated lambda and reference classes are public in any inline scope.
    /// From 2.5 (KT-87821), a private inline scope keeps the class package-private.
    JvmPrivateInlineScopePublishesGeneratedClass {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// Through 2.4, a lifted anonymous function used by invokedynamic omits guards for its own
    /// non-null parameters. From 2.5 it is an invokedynamic implementation method, like a lambda.
    JvmAnonymousIndyFunctionSkipsParameterChecks {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// With `-Xseparate-kmp-compilation`, kotlinc-native crashes actualizing a platform fragment's
    /// class that redeclares a class of a library a common fragment names with
    /// `-Xfragment-dependency`: `NoSuchElementException: Key Module <platform> is missing in the
    /// map` (KT-89466). The fragments compiled together, as kotlinc's own Native box runner does,
    /// build the program, and so does a library only another library of the fragment reaches.
    /// From 2.5, separate compilation also builds this program.
    SeparateKmpCompilationCannotActualizeAFragmentLibraryClass {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Native],
    }
    /// A fragment's session silently ignores a `-Xfragment-dependency` it cannot load as a KLIB,
    /// such as a JVM class directory or a missing path. From 2.5 that path is the fragment's JVM
    /// classpath, kept out of the fragments that do not refine it.
    FragmentSessionIgnoresNonKlibDependency {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// With one session per fragment, a common fragment's session has a standard library only when
    /// a fragment dependency is the standard library's common KLIB, so `Int` is an unresolved
    /// reference in it. From 2.5 the session reads the standard library from the JVM classpath.
    FragmentSessionLacksJvmStandardLibrary {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A suspend lambda's state machine checks the resumption result (`throwOnFailure`) at the
    /// start of every state. From 2.5 kotlinc checks it once, before the `tableswitch`, unless a
    /// suspension point lies inside a protected range; a named suspend function still checks it
    /// in every state.
    SuspendLambdaChecksResultInEveryState {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// Lambda literals leave their anonymous context parameters out of the local-variable table.
    /// From 2.5 Kotlin uses the generated context label in both literal and inlined bodies.
    LambdaContextParametersOmittedFromLocals {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// The Kotlin/Native and Kotlin/Wasm standard library's `ArrayList.addAll` makes room for the
    /// new elements before it reads the argument, so a range of the list being appended to is
    /// invalidated first: `list.addAll(list.subList(0, 2))` raises
    /// `ConcurrentModificationException` and leaves the list grown by two nulls, and
    /// `list.addAll(index, list.subList(0, 2))` raises the same way after opening its gap. The
    /// JVM's reads the argument first and inserts the range. A library behavior, which only those
    /// platforms' backends test.
    ArrayListAddAllGrowsBeforeReadingItsArgument {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// On Kotlin/Native a read-only collection built by the standard library (`listOf(1, 2, 3)`,
    /// `emptyList()`) is no `MutableList`, so an `is` check against a mutable collection interface
    /// answers false for it, where the JVM's `Arrays.asList` is a `java.util.List` and the same
    /// check answers true. Only the Native backend tests it, which answers the check from the
    /// runtime's mutable marker; without the quirk it asks the read-only interface's marker, as
    /// the JVM's lists do.
    ReadOnlyCollectionIsNoMutableCollection {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native],
    }
    /// Kotlin/Native's `listOf(element)` is `arrayListOf(element)`: a one-element list is an
    /// `ArrayList`, so a cast to `MutableList` passes and `add` grows it, where `listOf(a, b)` on
    /// the same platform is no `MutableList`.
    /// krusty's Native runtime answers the read-only list it answers for every other `listOf`.
    SingleElementListIsArrayList {
        since: None,
        fixed_in: None,
        kind: NativeRuntime,
        platforms: [Native],
    }
    /// Kotlin/Native boxes a scalar that a declaration of a primitive type held again each time it
    /// is stored into a generic position, even when the scalar was just read out of a box. A
    /// generic result handed straight to a generic position keeps its box. Kotlin promises no identity for a boxed scalar, so krusty's
    /// Native runtime hands the box it read back instead of allocating a second one.
    NativeUnboxedScalarIsReboxed {
        since: None,
        fixed_in: None,
        kind: NativeRuntime,
        platforms: [Native],
    }
    /// Kotlin/Native's `Iterable<T>.toList()` runs the standard library's body: it asks a
    /// collection its `size`, answers an `ArrayList` copy for two elements or more, and copies a
    /// list that is already read-only. krusty's Native runtime answers its read-only list: the
    /// receiver itself when the runtime made it read-only, and otherwise one exact copy, so a cast
    /// of the result to `MutableList` fails and `toList()` of a `listOf` answers the same object.
    IterableToListRunsTheStandardLibraryBody {
        since: None,
        fixed_in: None,
        kind: NativeRuntime,
        platforms: [Native],
    }
    /// Kotlin/Native's `ArrayList.addAll(elements)` asks a collection of the program's own for its
    /// `size`, then for its `iterator()`, and reads that many elements without asking `hasNext`;
    /// `ArrayList(elements)` and `toMutableList()` ask the size once more, for the capacity.
    /// krusty's Native runtime walks the collection until its iterator ends, and the copying
    /// constructor asks the size once.
    ArrayListAddAllAsksItsArgumentsSize {
        since: None,
        fixed_in: None,
        kind: NativeRuntime,
        platforms: [Native],
    }
    /// Kotlin/Native keeps the box a boxed `Int` came in when it is added to a list, so reading it
    /// back answers the same box (`===`). krusty's Native runtime keeps the numbers of an
    /// `ArrayList<Int>` in a primitive array and boxes the one element a read answers, so a box
    /// that was added is not the box that comes back. Kotlin promises nothing about the identity
    /// of a boxed number. kotlinc-native 2.4.21 allocates a second box here.
    NativeListKeepsBoxedInts {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: NativeRuntime,
        platforms: [Native],
    }
    /// Kotlin/Native runs an expanded library loop such as `filter` over the boxes its receiver
    /// holds: the element it stores into the destination is the object it read (`===`). krusty's
    /// Native runtime reads the element as its number, hands the number to the loop's body, and
    /// boxes it where the destination wants a reference, so the destination holds a second box.
    /// Kotlin promises nothing about the identity of a boxed number.
    NativeLibraryLoopHandsOnTheBoxItRead {
        since: None,
        fixed_in: None,
        kind: NativeRuntime,
        platforms: [Native],
    }
    /// Kotlin/Native and Kotlin/Wasm check no receiver for `null`: a member call, property access
    /// or array access on a `null` that an unchecked cast or kotlinc's own code let through as a
    /// non-null type reads through it, so a Native program dies of a segmentation fault and a Wasm
    /// one traps, where the JVM throws a catchable `NullPointerException`. On Kotlin/Wasm every
    /// source cast rejects the `null` first, so only kotlinc's own code reaches such a receiver. A
    /// platform quirk, which krusty-native and krusty-wasm reproduce.
    NullReceiverIsNotChecked {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// Kotlin/Native initializes each class alone, on entry to its own constructor, after the
    /// constructor's arguments (KT-86521). A superclass's `companion { }` statics and companion
    /// object initialize only when the subclass's constructor reaches the superclass's, and a
    /// superinterface's statics only at their own first use; a static use of a class initializes
    /// only that class. The language rule, which the JVM follows, initializes the class before
    /// the arguments of its construction, with each superclass and its companion object first and
    /// each superinterface that has statics and a non-abstract member. A backend quirk, which
    /// only the Native backend tests.
    NativeClassInitializesAlone {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native],
    }
    /// Kotlin/Wasm initializes the hierarchy on entry to a constructor, after the arguments.
    /// Kotlin/Wasm 2.4 also defers superclass companions with no block statics on construction
    /// and skips them on static use. The language rule initializes a class before the arguments
    /// of its construction, with each superclass and its companion object first.
    WasmClassInitializesInItsConstructor {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Wasm 2.4 never initializes a value class's companion object when the class is
    /// constructed: the construction is the stored value and no constructor runs, so the
    /// companion's initializer first runs when something else uses the class. Kotlin/Wasm 2.5
    /// initializes it at the first use of the class, as the JVM and Kotlin/Native do.
    WasmValueClassConstructionSkipsItsCompanion {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Wasm 2.4 skips a default-member superinterface that has a companion object but
    /// no stored block properties when it initializes an implementing class.
    WasmSkipsSuperinterfaceCompanionsWithoutBlockStatics {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: PlatformBehavior,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Native and Kotlin/Wasm call hashCode on bound values and include the results in a
    /// callable reference's hash. JVM callable references hash the declaration alone.
    KlibBoundReferenceHashIncludesBoundValues {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// kotlinc-wasm compares a callable reference converted in place to a Kotlin fun interface
    /// without the context arguments the reference binds, so two such conversions of one
    /// declaration over different contexts are equal. The same reference held in a value first
    /// keeps its contexts in its identity, and the JVM compares them either way.
    WasmFusedFunInterfaceReferenceIgnoresContexts {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Wasm 2.4 can construct the same singleton twice when its superclass initializer
    /// reads the singleton before publication. From 2.5 the recursive read sees null.
    WasmReentersSingletonConstruction {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Wasm publishes an object's instance before its constructor runs and leaves it there
    /// when the constructor throws, so only the first read fails and the next ones answer the
    /// half-built object. From 2.5 a companion object's failure is its class's, but an `object`
    /// declaration still behaves this way. The language rule fails every read.
    WasmPublishesObjectWhoseInitializerFailed {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Wasm initializes a file when an ordinary lambda declared in it runs, as well as on
    /// the first access to a top-level property or function. The pinned 2.4.21 and 2.5.0 compilers
    /// keep the file uninitialized when entering a suspend lambda. The JVM and Native only
    /// initialize a file on top-level access.
    WasmLambdaRunInitializesItsFile {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Native and Kotlin/Wasm use a new identity closure for a conversion to a suspend
    /// function. The JVM retains a callable reference that compares its bound function.
    KlibSuspendConversionProducesIdentityClosure {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// A Kotlin subclass of a Kotlin collection base inherits a mutable-only JDK member
    /// (`MutableMap.remove(key, value)`) with the Kotlin slots of its type arguments
    /// (`remove(String, int)`) through Kotlin 2.4. From 2.5.0 the member is the Java declaration
    /// its mapped scope holds, whose positions are boxed, null-accepting platform types
    /// (`remove(String, Integer)`).
    MutableOnlyJdkMemberKeepsKotlinSlots {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [],
    }
    /// A Kotlin subclass of a Java class that realizes a builtin under another JVM name and also
    /// declares a method under the builtin's Kotlin name (`charAt(int)` beside its own
    /// `get(int)`) gets the builtin's entry under the Kotlin name, delegating to the renamed
    /// method. The entry overrides the unrelated Java method, so a call to it reaches `charAt`, and
    /// a class over a final one fails to load. The Java method is not the builtin's override, so a
    /// subclass inherits it unchanged.
    JavaRenamedBuiltinEntryOverridesJavaMember {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Jvm],
    }
    /// The inliner takes a class by its spelling, and a name containing `$sam$` is a SAM wrapper.
    /// The class a lambda in an inline function named `sam` gets (`FileKt$sam$1`) is therefore
    /// neither regenerated for a call site's reified type arguments nor copied: the call site
    /// reuses it unspecialized and its reified operation throws `UnsupportedOperationException` at
    /// run time. No KT issue tracks it yet.
    InlineLambdaClassNamedLikeSamWrapperIsNotRegenerated {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Jvm],
    }
    /// A regenerated class keeps the original `InnerClasses` name of its copied nested singleton.
    /// Kotlin 2.5 records the regenerated singleton's name.
    InlineObjectInnerClassKeepsOriginalSingletonName {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// A regenerated class keeps the original `InnerClasses` name of its copied SAM wrapper.
    /// Kotlin 2.5 records the wrapper the inlined code constructs.
    InlineObjectInnerClassKeepsOriginalSamWrapperName {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// A Kotlin/Native program keeps one declaration of each signature that several of its
    /// libraries serialize, the one of the last library in its library order (each `-library` in
    /// order, after those of its dependencies not already listed), and links every reference to
    /// the signature there. A library calling its dependency's `shared.answer()` reaches an
    /// unrelated library's `shared.answer()` instead, as does a call of a friend's internal
    /// function when another library declares an equal internal one. No KT issue tracks it yet.
    /// A link quirk, which only a Native program's link tests. Kotlin 2.5 replaces it with
    /// [`Quirk::NativeLinkBindsANonInlineSignatureToTheFirstLibraryDeclaringIt`].
    LinkBindsASignatureToTheLastLibraryDeclaringIt {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Native],
    }
    /// From Kotlin 2.5 a Kotlin/Native program keeps one declaration of each non-inline signature
    /// that several of its libraries serialize, the one of the first library in its library order
    /// (each `-library` in order, after those of its dependencies not already listed), and links
    /// every reference to the signature there. A call of an inline function still reaches the
    /// declaration it was bound to. A library calling its dependency's `shared.answer()` reaches an
    /// unrelated library's `shared.answer()` listed before it. A link quirk, which only a Native
    /// program's link tests.
    NativeLinkBindsANonInlineSignatureToTheFirstLibraryDeclaringIt {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Defect,
        platforms: [Native],
    }
    /// A Kotlin/Wasm program keeps one declaration of each signature that several of its
    /// libraries serialize, the one of the first library in its `-libraries` order, whatever the
    /// libraries depend on. A library calling its dependency's `shared.answer()` reaches an
    /// unrelated library's `shared.answer()` listed before it. Since Kotlin 2.5 calls of inline
    /// functions expand the declaration they were bound to, and ordinary calls still link to the
    /// first declaration even if it is inline. No KT issue tracks it yet.
    LinkBindsASignatureToTheFirstLibraryDeclaringIt {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// Native reflection throws when a KType uses a parameter with recursive bounds. The JVM
    /// exposes the parameter and its bounds, including the reference back to the same parameter.
    NativeReflectionRejectsRecursiveTypeParameterBounds {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Native],
    }
    /// kotlinc-native's atomicfu plugin lowers `addAndGet(delta)` as `getAndAdd(delta) + delta`
    /// with a copy of the argument, so the delta expression is evaluated a second time after the
    /// atomic update. The JVM and Wasm plugins evaluate it once.
    NativeAtomicAddAndGetEvaluatesDeltaTwice {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Native],
    }
    /// kotlinc-native builds a `fun interface` conversion written directly over a bound callable
    /// reference (`num(u::hashCode)`) as a different kind of object than a conversion of a
    /// function value read from a variable (`val stored = u::hashCode; num(stored)`), and the two
    /// are never equal. Two fused conversions are equal, as are two of stored values; the JVM
    /// treats all of them as wrapping the same reference, so they are equal there.
    NativeFusedFunInterfaceReferenceDiffersFromWrappedValue {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Native],
    }
    /// When an inlined lambda parameter receives a safe-call primitive smart cast and is then
    /// stored in a reference slot (`value?.let { val boxed: Any = it; boxed === original }`),
    /// kotlinc-native keeps the guarded receiver's object box (`true`). kotlinc on the JVM and
    /// kotlinc-wasm unbox the lambda parameter and box again (`false`). `-Xjvm-platform-behavior`
    /// gives the JVM's answer on Native.
    NativeSmartCastReusesGuardedPrimitiveBox {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native],
    }
    /// kotlinc-native 2.4 types a variable by the values stored in it, so `===` between two `Any`
    /// variables that each hold an `Int` (`val one: Any = f(); val other: Any = f(); one === other`)
    /// compares the numbers and answers true for two boxes. So it does for any other primitive and
    /// for a value class. kotlinc on the JVM, kotlinc-wasm and kotlinc-native from 2.5.0 compare
    /// the boxes.
    NativeIdentityComparesHeldScalarsByValue {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Native],
    }
    /// `val x: Int = f()!!` over `fun <T> f() = 1L as T` reads the erased result as the exact
    /// wrapper on kotlinc-native (debug mode) and kotlinc-wasm, so the `Long` throws
    /// `ClassCastException`. kotlinc on the JVM null-checks the object and reads it through
    /// `Number.intValue`, which answers `1`. `-Xfix-kotlinc-defects` gives the JVM's answer.
    GenericNumberAssertionChecksExactWrapper {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Native, WasmJs, WasmWasi],
        corpus_cases: ["casts/objectToPrimitiveWithAssertion.kt"],
    }
    /// When a nullable primitive safe call passes its smart-cast value through an inline scope
    /// function whose result returns the receiver (`value?.also {}`), kotlinc-wasm unboxes and
    /// re-boxes the returned integer (`returned === original` is `false`). kotlinc on the JVM
    /// and kotlinc-native preserve the original guarded box (`true`). `-Xjvm-platform-behavior`
    /// gives the JVM's answer on Wasm.
    WasmSafeCallAlsoReboxesPrimitive {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [WasmJs, WasmWasi],
    }
    /// kotlinc-wasm runs no atomicfu transform, so an atomic array stays the runtime's class and
    /// its `size` answers the array's length. kotlinc's JVM and Native atomicfu transforms lower
    /// no read of an atomic array but its elements', and reject `size` ("Function invocation is
    /// expected on the atomic property").
    WasmAtomicArrayAnswersItsSize {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Native and Kotlin/Wasm fill an array literal with its spreads after its last operand,
    /// so a later operand that writes to an earlier spread array changes the literal:
    /// `arrayOf(*a, change(a))` holds what `change` wrote. The JVM takes a spread's elements when
    /// it is reached. Only those platforms' backends test it.
    ArrayLiteralReadsSpreadsWhenFilled {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// The Kotlin/Native and Kotlin/Wasm-js `String.compareTo` answers only the sign of the order,
    /// `-1`, `0` or `1`, where the JVM and Kotlin/Wasm-wasi answer the difference of the first
    /// differing units or of the lengths. A library quirk, which only those platforms' backends
    /// test.
    StringCompareToAnswersOnlyTheSign {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native, WasmJs],
    }
    /// Kotlin/Wasm 2.4's `String.toDouble`, `toFloat`, `toDoubleOrNull` and `toFloatOrNull` parse
    /// a decimal grammar only, so a hexadecimal floating-point string (`"0x1.8p1"`) is a
    /// `NumberFormatException` or `null`, where the JVM and Kotlin/Native parse it. Kotlin/Wasm 2.5
    /// parses it. A library quirk, which only the Wasm backend tests.
    WasmStringToFloatingPointHasNoHexadecimalGrammar {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: PlatformBehavior,
        platforms: [WasmJs, WasmWasi],
    }
    /// The Kotlin/Native and Kotlin/Wasm `StringBuilder` checks a `subSequence` or `substring`
    /// range through `AbstractList.checkBoundsIndexes`: a start past the end is an
    /// `IllegalArgumentException`, where the JVM's builder raises `IndexOutOfBoundsException`. A
    /// library quirk, which only those platforms' backends test.
    StringBuilderReversedRangeIsIllegalArgument {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// Kotlin/Native answers `(x as? String)` after `while (x !is String) break` with the value
    /// (`"1"` for an `Int`) and does not check it. `x.length` stays unresolved. kotlinc on the JVM
    /// and Kotlin/Wasm leave the value as `Any` and answer `"kept"`.
    WhileBreakPublishesFalseEdge {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Native],
    }
    /// On Kotlin/Native and Kotlin/Wasm an explicit `as` to a suspend function type asks for the
    /// `SuspendFunctionN` interface, so an ordinary function value fails it with
    /// `ClassCastException`. The JVM erases `suspend () -> R` to `Function1` and lets a
    /// one-argument function value through. kotlinc-native also counts a function whose last
    /// parameter is a `Continuation`, such as a `(Continuation<R>) -> Any?` lambda, as that
    /// `SuspendFunctionN`. Only those platforms' backends test it.
    SuspendFunctionCastChecksSuspendInterface {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native, WasmJs, WasmWasi],
    }
    /// Kotlin/Wasm performs no check where a `null` is cast to a type parameter bounded by `Any`
    /// (`value as T` with `T : Any`): the cast accepts it and the `null` travels on as a `T`,
    /// where the JVM and Kotlin/Native throw `NullPointerException` at the cast. Only the Wasm
    /// backend tests it.
    NullCastToNonNullTypeParameterIsUnchecked {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Wasm rejects a `null` cast to a non-null type (`null as String`) with
    /// `ClassCastException`, as a value of the wrong type, where the JVM and Kotlin/Native throw
    /// `NullPointerException`. It casts a generic result to its non-null substitution too, the
    /// element an `Array<T>` read returns and a `fun get(): T` call's alike, so a `null` an
    /// unchecked cast let through is rejected where it is read, where the JVM and Kotlin/Native
    /// read it. Only the Wasm backend tests it.
    NullCastToNonNullTypeIsClassCast {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Wasm unboxes a null value whose type is already the nullable primitive
    /// (`arrayOfNulls<Int>(1)[0] as Int`) by reading through the null, so the program traps,
    /// where the JVM throws a catchable `NullPointerException`. A cast from a wider reference
    /// (`null as Int`) still checks the box. Only the Wasm backend tests it.
    NullablePrimitiveUnboxTraps {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// kotlinc on the JVM keeps no null check on a cast of a nullable boxed value class to a
    /// non-null supertype (`ic as Any` with `ic: ICInt?`): a `null` passes as the `Any` result,
    /// where Kotlin/Native throws `NullPointerException`, as the language rule for a cast to a
    /// non-null type says. The same goes for a cast back from a nullable supertype
    /// (`ic as Any? as ICInt`). Fixed, the cast keeps its null check.
    NullableBoxedValueClassCastToSupertypeKeepsNull {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Jvm],
    }
    /// A copy of an inline function's anonymous object that renames its own outer instance
    /// (`this$0$inline_fun`) numbers the new field after how many fields share the base name, so
    /// beside a declared field of the numbered name it declares one name twice and the JVM refuses
    /// the class (`ClassFormatError`). Fixed, the copy skips every name the class holds.
    InlineObjectRenamedFieldRepeatsADeclaredName {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Jvm],
    }
    /// Kotlin/Native compiles `a == b` for a non-nullable `a` as a call of `a.equals(b)` that
    /// tests nothing, so a `null` an unchecked cast let into that type (an unchecked generic
    /// result, a type variable inferred as an intersection of incompatible bounds) is read through
    /// address zero and the program dies of `SIGSEGV`. The JVM compares `null` safely.
    NativeEqualityReceiverIsNotChecked {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Native],
    }
    /// kotlinc-native fails to compile a call of a function with a type parameter whose first
    /// bound is an interface and whose later bound is a primitive class
    /// (`<X> where X : Comparable<Int>, X : Int`): it erases the parameter through the interface
    /// and reads the argument as the primitive, which its LLVM lowering rejects ("Types are
    /// different: 'ptr' and 'i32'", "Invalid record"). The JVM compiles it. Fixed, krusty
    /// compiles the call.
    PrimitiveBoundAfterInterfaceBoundCrashes {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Native],
    }
    /// kotlinc-wasm compiles the same call of a function with a primitive class bound after an
    /// interface bound to a module the host refuses ("Invalid types for ref.cast"). Fixed, krusty
    /// compiles the call.
    WasmPrimitiveBoundAfterInterfaceBoundIsInvalid {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// Kotlin/Native's function reference `equals` compares the referenced declaration and then
    /// asks the bound receiver, even for the reference itself: a receiver whose `equals` answers
    /// `false` makes `r == r` false. The JVM's answers identity first. A library quirk, which only
    /// the Native backend tests.
    FunctionReferenceEqualityAsksItsReceiver {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [Native],
    }
    /// An adapted constructor reference records when it packs individual inputs into a vararg.
    ConstructorReferenceReportsVarargConversion {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [Jvm],
    }
    /// An inlined ordinary callable reference captures its bound receiver as `$receiver`.
    /// From 2.5 it uses `receiver`, matching inlined suspend callable references.
    InlineCallableReferenceReceiverHasDollarPrefix {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm],
    }
    /// A call `name { ... }` or `receiver.name { ... }` whose callee is a property reached through
    /// the invoke convention does not report two equally specific extension properties of that
    /// name as ambiguous: it binds the first of them in import order and takes the lambda's
    /// parameter types from it. Reading the property alone, or calling `name.invoke { ... }`,
    /// reports the ambiguity. No KT issue tracks it yet.
    InvokeCallTakesFirstOfAmbiguousExtensionProperties {
        since: None,
        fixed_in: None,
        kind: Defect,
        platforms: [Jvm, Native, WasmJs, WasmWasi],
    }
    /// Before Kotlin 2.5, protected companion-block members are only accessible from the owning
    /// classifier's lexical scope. Later releases also admit subclasses.
    ProtectedCompanionBlockAccessIsOwnerOnly {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm, Native, WasmJs, WasmWasi],
    }
    /// Earlier implementations of companion blocks reject internal callables inside an interface's
    /// block. Kotlin 2.5 accepts them while still rejecting internal ordinary interface members.
    InternalInterfaceCompanionBlockMemberIsRejected {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Output,
        platforms: [Jvm, Native, WasmJs, WasmWasi],
    }
    /// A stored property of an interface's `companion { … }` block keeps its field in the
    /// interface itself, as a `private static` (`final` for a `val`) field, which the JVM refuses
    /// to load: `ClassFormatError: Illegal field modifiers`. From 2.5 the fields live in
    /// `<Interface>$$PrivateFieldsN` classes.
    InterfaceBlockPropertyFieldIsPrivateStatic {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [Jvm],
    }
    /// Kotlin/Wasm stores a class property's initializer even when it writes the zero its fresh
    /// field already holds, so a value a superclass constructor wrote through an override
    /// before the subclass's initializers ran is overwritten (KT-87742). kotlinc on the JVM and on
    /// Native omits that store, and Kotlin/Wasm does from 2.5.
    WasmKeepsDefaultFieldInitializers {
        since: None,
        fixed_in: Some(KotlinVersion::V2_5_0),
        kind: Defect,
        platforms: [WasmJs, WasmWasi],
    }
    /// Atomicfu checks a property's publication through the full chain of enclosing classifiers.
    AtomicfuChecksEffectivePropertyVisibility {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [],
    }
    /// The serialization plugin includes sealed classes in its published property order.
    SerializationMetadataIncludesSealedPropertyOrder {
        since: Some(KotlinVersion::V2_5_0),
        fixed_in: None,
        kind: Output,
        platforms: [],
    }
}

const WORD_BITS: usize = u64::BITS as usize;
const QUIRK_WORDS: usize = Quirk::ALL.len().div_ceil(WORD_BITS);

/// The quirks one release has: its whole profile, resolved once. Testing a member reads one word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Quirks([u64; QUIRK_WORDS]);

impl Quirks {
    const EMPTY: Self = Self([0; QUIRK_WORDS]);

    /// Every quirk `release` has.
    pub(super) const fn of_release(release: KotlinVersion) -> Self {
        let mut quirks = Self::EMPTY;
        let mut index = 0;
        while index < Quirk::ALL.len() {
            let quirk = Quirk::ALL[index];
            if quirk.affected().contains(release) {
                quirks = quirks.with(quirk, true);
            }
            index += 1;
        }
        quirks
    }

    /// This profile as a compilation that fixes `fixes` reproduces it.
    pub(super) const fn under(mut self, fixes: QuirkFixes) -> Self {
        let QuirkFixes {
            fixed: Quirks(fixed),
            reproduced: Quirks(reproduced),
        } = fixes;
        let Quirks(left_out) = Self::of_kind(QuirkKind::NativeRuntime);
        let mut word = 0;
        while word < QUIRK_WORDS {
            self.0[word] &= !(fixed[word] | (left_out[word] & !reproduced[word]));
            word += 1;
        }
        self
    }

    /// Every quirk of `kind` in the table.
    const fn of_kind(kind: QuirkKind) -> Self {
        let mut quirks = Self::EMPTY;
        let mut index = 0;
        while index < Quirk::ALL.len() {
            let quirk = Quirk::ALL[index];
            if quirk.kind() as u8 == kind as u8 {
                quirks = quirks.with(quirk, true);
            }
            index += 1;
        }
        quirks
    }

    /// Whether this profile has `quirk`.
    pub(super) const fn has(self, quirk: Quirk) -> bool {
        let (word, mask) = Self::position(quirk);
        self.0[word] & mask != 0
    }

    /// This profile with `quirk` on or off.
    pub(super) const fn with(mut self, quirk: Quirk, present: bool) -> Self {
        let (word, mask) = Self::position(quirk);
        if present {
            self.0[word] |= mask;
        } else {
            self.0[word] &= !mask;
        }
        self
    }

    const fn union(mut self, other: Self) -> Self {
        let mut word = 0;
        while word < QUIRK_WORDS {
            self.0[word] |= other.0[word];
            word += 1;
        }
        self
    }

    const fn position(quirk: Quirk) -> (usize, u64) {
        let index = quirk as usize;
        (index / WORD_BITS, 1 << (index % WORD_BITS))
    }
}

/// The quirks one compilation asks to change from the default: the defects and platform behaviors
/// it fixes instead of reproducing, and the Native runtime details it reproduces instead of
/// leaving out. None by default; an output detail is always the release's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct QuirkFixes {
    fixed: Quirks,
    reproduced: Quirks,
}

impl QuirkFixes {
    /// Ask for nothing: reproduce the release, without the Native runtime details krusty's own
    /// runtime leaves out.
    pub const NONE: Self = Self {
        fixed: Quirks::EMPTY,
        reproduced: Quirks::EMPTY,
    };

    /// Fix every quirk of `kind`, or reproduce every one when the kind is left out by default.
    pub const fn all(kind: QuirkKind) -> Self {
        match kind {
            QuirkKind::Output => Self::NONE,
            QuirkKind::Defect | QuirkKind::PlatformBehavior => Self {
                fixed: Quirks::of_kind(kind),
                reproduced: Quirks::EMPTY,
            },
            QuirkKind::NativeRuntime => Self {
                fixed: Quirks::EMPTY,
                reproduced: Quirks::of_kind(kind),
            },
        }
    }

    /// What a Kotlin/Native or Kotlin/Wasm compilation asks for unless it asks to be
    /// kotlinc-compatible ([`KOTLINC_COMPATIBLE`]): every defect and platform behavior fixed, so
    /// the program compiles as the language and the declared library contracts say. Only the JVM
    /// reproduces kotlinc by default.
    pub const fn contract() -> Self {
        Self {
            fixed: Quirks::of_kind(QuirkKind::Defect)
                .union(Quirks::of_kind(QuirkKind::PlatformBehavior)),
            reproduced: Quirks::EMPTY,
        }
    }

    /// Whether this compilation fixes `quirk`.
    pub const fn fixes(self, quirk: Quirk) -> bool {
        self.fixed.has(quirk)
    }

    /// Whether this compilation asks for `quirk`, one that is left out by default.
    pub const fn reproduces(self, quirk: Quirk) -> bool {
        self.reproduced.has(quirk)
    }

    /// What either asks for.
    pub const fn union(self, other: Self) -> Self {
        Self {
            fixed: self.fixed.union(other.fixed),
            reproduced: self.reproduced.union(other.reproduced),
        }
    }

    /// What `argument` asks for, when it is a quirk argument: `-Xfix-kotlinc-defects` or
    /// `-Xjvm-platform-behavior` alone fixes every quirk of its kind, `-Xkotlinc-native-runtime`
    /// alone reproduces every one of its kind, and `=NameA,NameB` only the quirks named, each of
    /// which must be one of that kind.
    pub fn from_argument(argument: &str) -> Option<Result<Self, String>> {
        let (flag, names) = match argument.split_once('=') {
            Some((flag, names)) => (flag, Some(names)),
            None => (argument, None),
        };
        let kind = [
            QuirkKind::Defect,
            QuirkKind::PlatformBehavior,
            QuirkKind::NativeRuntime,
        ]
        .into_iter()
        .find(|kind| kind.fix_argument().or(kind.reproduce_argument()) == Some(flag))?;
        let Some(names) = names else {
            return Some(Ok(Self::all(kind)));
        };
        let mut fixes = Self::NONE;
        for name in names.split(',') {
            let quirk = Quirk::ALL
                .iter()
                .copied()
                .find(|quirk| quirk.name() == name && quirk.kind() == kind);
            let Some(quirk) = quirk else {
                let known = Quirk::ALL
                    .iter()
                    .filter(|quirk| quirk.kind() == kind)
                    .map(|quirk| quirk.name())
                    .collect::<Vec<_>>()
                    .join(", ");
                let verb = if kind.reproduce_argument().is_some() {
                    "reproduces"
                } else {
                    "fixes"
                };
                return Some(Err(format!(
                    "{flag} does not know the quirk '{name}'; it {verb}: {known}"
                )));
            };
            let one = Quirks::EMPTY.with(quirk, true);
            fixes = fixes.union(match kind {
                QuirkKind::NativeRuntime => Self {
                    fixed: Quirks::EMPTY,
                    reproduced: one,
                },
                _ => Self {
                    fixed: one,
                    reproduced: Quirks::EMPTY,
                },
            });
        }
        Some(Ok(fixes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quirk_declares_the_corpus_cases_that_exercise_it() {
        assert_eq!(
            Quirk::covering_corpus_case(
                "/x/compiler/testData/codegen/box/casts/objectToPrimitiveWithAssertion.kt"
            ),
            Some(Quirk::GenericNumberAssertionChecksExactWrapper)
        );
        assert_eq!(
            Quirk::covering_corpus_case(
                "/x/codegen/box/casts/otherObjectToPrimitiveWithAssertion.kt"
            ),
            None
        );
    }

    #[test]
    fn each_registered_quirk_can_be_selected_and_removed_independently() {
        let all = Quirk::ALL
            .iter()
            .fold(Quirks::EMPTY, |set, &quirk| set.with(quirk, true));
        for &quirk in Quirk::ALL {
            let selected = Quirks::EMPTY.with(quirk, true);
            let remaining = all.under(QuirkFixes {
                fixed: selected,
                reproduced: Quirks::of_kind(QuirkKind::NativeRuntime),
            });
            for &candidate in Quirk::ALL {
                assert_eq!(selected.has(candidate), candidate == quirk);
                assert_eq!(remaining.has(candidate), candidate != quirk);
            }
            assert_eq!(remaining.union(selected), all);
            assert_eq!(remaining, all.with(quirk, false));
        }
    }

    #[test]
    fn every_quirk_affects_a_modeled_release() {
        let modeled = KotlinVersion::modeled();
        let stale: Vec<Quirk> = Quirk::ALL
            .iter()
            .copied()
            .filter(|&quirk| {
                !modeled
                    .iter()
                    .any(|&release| Quirks::of_release(release).has(quirk))
            })
            .collect();
        assert!(
            stale.is_empty(),
            "no modeled release has {stale:?} anymore: delete the quirk and the branches that \
             test it"
        );
    }

    #[test]
    fn an_ordinary_lambdas_run_initializes_its_file_on_wasm_through_2_5_0() {
        for release in [KotlinVersion::V2_4_21, KotlinVersion::V2_5_0] {
            assert!(
                Quirks::of_release(release).has(Quirk::WasmLambdaRunInitializesItsFile),
                "{release}"
            );
        }
    }

    #[test]
    fn a_quirk_spans_since_up_to_its_fix() {
        let affected = Affected {
            since: Some(KotlinVersion::new(2, 4, 10)),
            fixed_in: Some(KotlinVersion::V2_4_21),
        };
        assert!(!affected.contains(KotlinVersion::new(2, 4, 0)));
        assert!(affected.contains(KotlinVersion::new(2, 4, 10)));
        assert!(affected.contains(KotlinVersion::new(2, 4, 20)));
        assert!(!affected.contains(KotlinVersion::V2_4_21));
        assert!(!affected.contains(KotlinVersion::new(2, 10, 0)));
        let open = Affected {
            since: None,
            fixed_in: None,
        };
        assert!(open.contains(KotlinVersion::new(0, 0, 0)));
        assert!(open.contains(KotlinVersion::new(99, 0, 0)));
    }

    #[test]
    fn a_profile_holds_exactly_its_releases_quirks() {
        for release in KotlinVersion::supported() {
            let profile = Quirks::of_release(release);
            for &quirk in Quirk::ALL {
                assert_eq!(
                    profile.has(quirk),
                    quirk.affected().contains(release),
                    "{quirk:?} on {release}"
                );
            }
        }
    }

    #[test]
    fn a_native_runtime_detail_is_left_out_until_its_argument_asks_for_it() {
        let quirk = Quirk::SingleElementListIsArrayList;
        assert_eq!(quirk.kind(), QuirkKind::NativeRuntime);
        assert_eq!(QuirkKind::NativeRuntime.fix_argument(), None);
        for release in KotlinVersion::supported() {
            let released = Quirks::of_release(release);
            assert!(released.has(quirk), "{release}");
            assert!(!released.under(QuirkFixes::NONE).has(quirk), "{release}");
            // Fixing other kinds asks for no runtime detail.
            let fixed = QuirkFixes::all(QuirkKind::Defect)
                .union(QuirkFixes::all(QuirkKind::PlatformBehavior));
            assert!(!released.under(fixed).has(quirk), "{release}");
            for argument in [
                KOTLINC_NATIVE_RUNTIME.to_owned(),
                format!("{KOTLINC_NATIVE_RUNTIME}={}", quirk.name()),
            ] {
                let asked = QuirkFixes::from_argument(&argument).unwrap().unwrap();
                assert!(asked.reproduces(quirk) && !asked.fixes(quirk), "{argument}");
                assert!(released.under(asked).has(quirk), "{argument} on {release}");
                assert!(released.under(asked.union(fixed)).has(quirk), "{argument}");
            }
        }
        let known = Quirk::ALL
            .iter()
            .filter(|quirk| quirk.kind() == QuirkKind::NativeRuntime)
            .map(|quirk| quirk.name())
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(
            QuirkFixes::from_argument("-Xkotlinc-native-runtime=NullReceiverIsNotChecked")
                .unwrap()
                .unwrap_err(),
            format!(
                "-Xkotlinc-native-runtime does not know the quirk 'NullReceiverIsNotChecked'; it \
                 reproduces: {known}"
            )
        );
        assert!(
            QuirkFixes::from_argument(&format!("{FIX_KOTLINC_DEFECTS}={}", quirk.name()))
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn a_profile_toggles_one_quirk() {
        let quirk = Quirk::ALL[0];
        let on = Quirks::default().with(quirk, true);
        assert!(on.has(quirk));
        assert!(Quirk::ALL
            .iter()
            .all(|&other| on.has(other) == (other == quirk)));
        assert_eq!(on.with(quirk, false), Quirks::default());
    }

    #[test]
    fn each_flag_fixes_exactly_its_kind() {
        for kind in [QuirkKind::Defect, QuirkKind::PlatformBehavior] {
            let flag = kind.fix_argument().expect("a fixable kind has a flag");
            let fixes = QuirkFixes::from_argument(flag)
                .expect("a fix argument")
                .expect("valid");
            assert_eq!(fixes, QuirkFixes::all(kind));
            for release in KotlinVersion::supported() {
                let profile = Quirks::of_release(release);
                let default = profile.under(QuirkFixes::NONE);
                let fixed = profile.under(fixes);
                for &quirk in Quirk::ALL {
                    let left_out = quirk.kind() == QuirkKind::NativeRuntime;
                    assert_eq!(
                        default.has(quirk),
                        profile.has(quirk) && !left_out,
                        "{quirk:?} on {release}"
                    );
                    assert_eq!(
                        fixed.has(quirk),
                        profile.has(quirk) && quirk.kind() != kind && !left_out,
                        "{quirk:?} on {release} under {flag}"
                    );
                }
            }
        }
        assert_eq!(QuirkFixes::all(QuirkKind::Output), QuirkFixes::NONE);
        assert_eq!(QuirkFixes::from_argument("-Xfix-kotlinc-defectsx"), None);
    }

    #[test]
    fn a_flag_fixes_only_the_quirks_it_names() {
        for kind in [QuirkKind::Defect, QuirkKind::PlatformBehavior] {
            let flag = kind.fix_argument().expect("a fixable kind has a flag");
            let quirk = *Quirk::ALL
                .iter()
                .find(|quirk| quirk.kind() == kind)
                .expect("the table has a quirk of each fixable kind");
            let fixes = QuirkFixes::from_argument(&format!("{flag}={}", quirk.name()))
                .expect("a fix argument")
                .expect("valid");
            for &other in Quirk::ALL {
                assert_eq!(fixes.fixes(other), other == quirk, "{other:?} under {flag}");
            }
            let output = Quirk::ALL
                .iter()
                .find(|quirk| quirk.kind() == QuirkKind::Output)
                .expect("the table has an output quirk");
            let known = Quirk::ALL
                .iter()
                .filter(|quirk| quirk.kind() == kind)
                .map(|quirk| quirk.name())
                .collect::<Vec<_>>()
                .join(", ");
            assert_eq!(
                QuirkFixes::from_argument(&format!("{flag}={}", output.name())),
                Some(Err(format!(
                    "{flag} does not know the quirk '{}'; it fixes: {known}",
                    output.name()
                )))
            );
        }
        let both =
            QuirkFixes::all(QuirkKind::Defect).union(QuirkFixes::all(QuirkKind::PlatformBehavior));
        for &quirk in Quirk::ALL {
            assert_eq!(
                both.fixes(quirk),
                matches!(
                    quirk.kind(),
                    QuirkKind::Defect | QuirkKind::PlatformBehavior
                ),
                "{quirk:?}"
            );
            assert!(!QuirkFixes::NONE.fixes(quirk), "{quirk:?}");
        }
    }

    #[test]
    fn precedes_orders_numerically() {
        let releases = [
            KotlinVersion::new(1, 9, 25),
            KotlinVersion::new(2, 4, 0),
            KotlinVersion::new(2, 4, 9),
            KotlinVersion::new(2, 4, 10),
            KotlinVersion::new(2, 10, 0),
            KotlinVersion::new(3, 0, 0),
        ];
        for (i, &left) in releases.iter().enumerate() {
            for (j, &right) in releases.iter().enumerate() {
                assert_eq!(precedes(left, right), i < j, "{left} < {right}");
                assert_eq!(precedes(left, right), left < right);
            }
        }
    }
}
