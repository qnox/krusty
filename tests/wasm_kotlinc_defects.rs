//! krusty's Kotlin/Wasm programs reproduce kotlinc-wasm's defects and platform behaviors by default.
//!
//! PLATFORM-SPECIFIC: each program shows a behaviour of kotlinc-wasm that the JVM does not have:
//! `ArrayListAddAllGrowsBeforeReadingItsArgument` (the standard library's `ArrayList.addAll` grows
//! the list before it reads the argument), `ArrayLiteralReadsSpreadsWhenFilled`,
//! `StringCompareToAnswersOnlyTheSign` (`wasm-js` only),
//! `InvokeCallTakesFirstOfAmbiguousExtensionProperties`,
//! `KlibSuspendConversionProducesIdentityClosure`,
//! `StringBuilderReversedRangeIsIllegalArgument`, `SuspendFunctionCastChecksSuspendInterface`,
//! `NullCastToNonNullTypeIsClassCast`, `NullCastToNonNullTypeParameterIsUnchecked`,
//! `NullablePrimitiveUnboxTraps` (unboxing a null `Array<Int?>` element traps),
//! `NullReceiverIsNotChecked` (a call on a `null` receiver
//! traps), classes initializing after their constructor arguments,
//! `KlibBoundReferenceHashIncludesBoundValues`,
//! the messages of an integer division or remainder by zero,
//! `WasmFloatingPointTextIsNotConstantFolded` (a body template prints `1e-5` as `0.00001`),
//! `LinkBindsASignatureToTheFirstLibraryDeclaringIt` (a program links each signature several of its
//! libraries serialize to the first of them), and `WasmAtomicArrayAnswersItsSize` (an atomic
//! array's `size`, which kotlinc's JVM and Native atomicfu transforms reject).
//! `WasmFusedFunInterfaceReferenceIgnoresContexts` (a reference converted in place to a fun
//! interface leaves the contexts it binds out of its equality and hash), and
//! `WasmSafeCallAlsoReboxesPrimitive` (a nullable primitive safe call through `also` re-boxes its
//! returned integer), and `GenericNumberAssertionChecksExactWrapper` (`f<T>()!!` of a `Long` read
//! as `Int` throws).
//! `WasmPublishesObjectWhoseInitializerFailed` (an object whose initializer threw answers its
//! half-built instance to the next read).
//! `wasmThrowableCapturesJavaScriptHostFrames` observes JavaScript host frames on `wasm-js`.
//! `tests/kotlinc_defects_e2e.rs` pins kotlinc's answer on every platform and krusty's on the JVM
//! and Native, through krusty's CLI. krusty compiles Kotlin/Wasm in process only, so this owning
//! test runs the same programs under each target's exact kotlinc-wasm and requires the product
//! program to observe what it observes.

use super::{focused_wasm_lane_available, WasmLane};
use crate::box_lane::{Lane, Outcome};
use krusty::compilation_target::CompilationTarget;
use krusty_wasm::WasmTarget;

/// What a defect's program observes under kotlinc-wasm.
#[derive(Clone, Copy, Debug)]
enum Observed {
    /// `box()` answers this text.
    Answer(&'static str),
    /// The program traps before `box()` answers.
    Trap,
    /// The program ends with this uncaught exception class before `box()` answers.
    Throws(&'static str),
}

/// One defect's program, what kotlinc-wasm's program observes, and the targets that have it.
struct WasmDefect {
    stem: &'static str,
    source: &'static str,
    observed: Observed,
    targets: &'static [WasmTarget],
}

const BOTH: &[WasmTarget] = &[WasmTarget::Js, WasmTarget::Wasi];

const DEFECTS: &[WasmDefect] = &[
    WasmDefect {
        stem: "wasmThrowableCapturesJavaScriptHostFrames",
        source: include_str!("wasm_regressions/throwableCapturesJavaScriptHostFrames.kt"),
        observed: Observed::Answer("OK"),
        targets: &[WasmTarget::Js],
    },
    WasmDefect {
        stem: "wasmInvokeCallOnEqualExtensionProperties",
        source: include_str!("box_regressions/invokeCallOnEqualExtensionProperties.kt"),
        observed: Observed::Answer("OK"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmListAddAllOfItsRange",
        source: include_str!("kotlinc_defects/listAddAllOfItsRange.kt"),
        observed: Observed::Answer("raised [1, 2, 3, null, null]; raised [1, 2, 3, 2, 3]"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmArrayLiteralSpreadReadWhenFilled",
        source: include_str!("kotlinc_defects/arrayLiteralSpreadReadWhenFilled.kt"),
        observed: Observed::Answer("after, tail"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmStringCompareToSign",
        source: include_str!("kotlinc_defects/stringCompareToSign.kt"),
        observed: Observed::Answer("-1 1"),
        targets: &[WasmTarget::Js],
    },
    WasmDefect {
        stem: "wasmBoundReferenceHash",
        source: include_str!("kotlinc_defects/boundReferenceHash.kt"),
        observed: Observed::Answer("OK"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmStringBuilderReversedRange",
        source: include_str!("kotlinc_defects/stringBuilderReversedRange.kt"),
        observed: Observed::Answer("illegal argument"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmSuspendFunctionCast",
        source: include_str!("kotlinc_defects/suspendFunctionCast.kt"),
        observed: Observed::Answer("rejected"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmNullCastToNonNullType",
        source: include_str!("kotlinc_defects/nullCastToNonNullType.kt"),
        observed: Observed::Answer("class cast, class cast, class cast"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmNullCastToNonNullTypeParameter",
        source: include_str!("kotlinc_defects/nullCastToNonNullTypeParameter.kt"),
        observed: Observed::Answer("accepted"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmNullArrayElementUnbox",
        source: include_str!("kotlinc_defects/nullArrayElementUnbox.kt"),
        observed: Observed::Trap,
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmLambdaRunInitializesItsFile",
        source: include_str!("kotlinc_defects/lambdaRunInitializesItsFile.kt"),
        observed: Observed::Answer("S;built;initialized;lambda;called;"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmSuspendConversionIdentity",
        source: include_str!("kotlinc_defects/suspendConversionIdentity.kt"),
        observed: Observed::Answer("false/null/false/value"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmAtomicArraySize",
        source: include_str!("kotlinc_defects/wasmAtomicArraySize.kt"),
        observed: Observed::Answer("3 4 2 6 4"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmClassInitializationOrder",
        source: include_str!("kotlinc_defects/classInitializationOrder.kt"),
        observed: Observed::Answer("aBD"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmSafeCallAlsoReboxesPrimitive",
        source: include_str!("kotlinc_defects/wasmSafeCallAlsoReboxesPrimitive.kt"),
        observed: Observed::Answer("[false, true, false, true]"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmGenericNumberAssertionExactWrapper",
        source: include_str!("kotlinc_defects/genericNumberAssertion.kt"),
        observed: Observed::Throws("kotlin.ClassCastException"),
        targets: BOTH,
    },
    WasmDefect {
        stem: "wasmObjectWhoseInitializerFailed",
        source: OBJECT_WHOSE_INITIALIZER_FAILED,
        observed: Observed::Answer("failed, 0, 5, failed, 0"),
        targets: BOTH,
    },
];

const OBJECT_WHOSE_INITIALIZER_FAILED: &str =
    include_str!("kotlinc_defects/objectWhoseInitializerFailed.kt");
const COMPANION_WHOSE_INITIALIZER_FAILED: &str =
    include_str!("kotlinc_defects/companionWhoseInitializerFailed.kt");

fn compilation_target(target: WasmTarget) -> CompilationTarget {
    match target {
        WasmTarget::Js => CompilationTarget::WasmJs,
        WasmTarget::Wasi => CompilationTarget::WasmWasi,
    }
}

#[test]
fn each_program_observes_what_kotlinc_wasm_observes() {
    for defect in DEFECTS {
        for &target in defect.targets {
            reproduces(defect, target);
        }
    }
}

/// A nullable function held by a type parameter stays null when suspend-converted in Kotlin 2.5.
#[test]
fn suspend_conversion_of_a_null_type_parameter_function_follows_the_release() {
    use krusty::kotlin_version::{environment_release, KotlinVersion, ReleaseRecords};

    let observed = *ReleaseRecords::new(&[
        (KotlinVersion::V2_4_21, Observed::Trap),
        (KotlinVersion::V2_5_0, Observed::Answer("null")),
    ])
    .get(environment_release())
    .expect("the selected Kotlin release has a recorded Wasm adapter outcome");
    let defect = WasmDefect {
        stem: "wasmNullReceiverThroughAdapter",
        source: include_str!("kotlinc_defects/nullReceiverThroughAdapter.kt"),
        observed,
        targets: BOTH,
    };
    for &target in defect.targets {
        reproduces(&defect, target);
    }
}

/// A companion object whose initializer threw fails its class for good from Kotlin 2.5. Before,
/// the next read answered the half-built companion, as an object declaration's still does.
#[test]
fn a_failed_companion_initializer_follows_the_release() {
    use krusty::kotlin_version::{environment_release, KotlinVersion, ReleaseRecords};

    let observed = *ReleaseRecords::new(&[
        (
            KotlinVersion::V2_4_21,
            Observed::Answer(
                "IllegalStateException:class companion|0|built\
                 |IllegalStateException:interface companion|0\
                 |IllegalStateException:superclass companion|built",
            ),
        ),
        (
            KotlinVersion::V2_5_0,
            Observed::Answer(
                "ExceptionInInitializerError:null:class companion\
                 |NoClassDefFoundError:Could not initialize class Holder\
                 |NoClassDefFoundError:Could not initialize class Holder\
                 |ExceptionInInitializerError:null:interface companion\
                 |NoClassDefFoundError:Could not initialize class Contract\
                 |ExceptionInInitializerError:null:superclass companion\
                 |NoClassDefFoundError:Could not initialize class Base",
            ),
        ),
    ])
    .get(environment_release())
    .expect("the selected Kotlin release has a recorded Wasm companion failure outcome");
    let defect = WasmDefect {
        stem: "wasmCompanionWhoseInitializerFailed",
        source: COMPANION_WHOSE_INITIALIZER_FAILED,
        observed,
        targets: BOTH,
    };
    for &target in defect.targets {
        reproduces(&defect, target);
    }
}

/// With the defect fixed, every read of an object whose initializer threw fails: in a release
/// that remembers the failure and in one whose next read builds the object again.
#[test]
fn an_object_whose_initializer_failed_fails_every_read_with_the_fix() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::{Quirk, QuirkFixes};

    let stem = "wasmObjectWhoseInitializerFailedFixed";
    let named = format!(
        "-Xfix-kotlinc-defects={}",
        Quirk::WasmPublishesObjectWhoseInitializerFailed.name()
    );
    let fixes = QuirkFixes::from_argument(&named).unwrap().unwrap();
    let program = OBJECT_WHOSE_INITIALIZER_FAILED.replacen("fun box()", "fun observed()", 1);
    let source = format!(
        "{program}\nfun box(): String {{\n    val seen = observed()\n    \
         return if (seen == \"failed, failed, failed, failed, failed\") \"OK\" else seen\n}}\n"
    );
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    for target in [WasmTarget::Js, WasmTarget::Wasi] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let backend = lane.backend("").unwrap();
        let features = LangFeatures::from_environment().with_fixes(fixes);
        let inputs = [(stem.to_owned(), source.clone())];
        let compiled = super::box_lane::compile_with_features(
            &inputs,
            &source,
            lane.test_target(),
            &backend,
            "box",
            super::DECLINE_PREFIX,
            &features,
        )
        .unwrap_or_else(|error| panic!("{stem} on {} did not compile: {error:?}", target.name()));
        assert_eq!(
            lane.run_artifacts(&work, stem, "fixed", &source, compiled),
            Outcome::Pass,
            "{} failed object initializer",
            target.name()
        );
    }
    std::fs::remove_dir_all(work).unwrap();
}

/// A callable reference converted in place to a fun interface compares its bound contexts from Kotlin 2.5.
#[test]
fn fused_fun_interface_conversion_equality_follows_the_release() {
    use krusty::kotlin_version::{environment_release, KotlinVersion, ReleaseRecords};

    let observed = *ReleaseRecords::new(&[
        (
            KotlinVersion::V2_4_21,
            Observed::Answer("equal=true different=true"),
        ),
        (
            KotlinVersion::V2_5_0,
            Observed::Answer("equal=true different=false"),
        ),
    ])
    .get(environment_release())
    .expect("the selected Kotlin release has a recorded Wasm fun-interface equality outcome");
    let defect = WasmDefect {
        stem: "wasmFunInterfaceContextConversionEquality",
        source: include_str!("kotlinc_defects/funInterfaceContextConversionEquality.kt"),
        observed,
        targets: BOTH,
    };
    for &target in defect.targets {
        reproduces(&defect, target);
    }
}

#[test]
fn wasi_throwable_names_follow_the_release() {
    use krusty::kotlin_version::{environment_release, KotlinVersion, ReleaseRecords};

    let observed = *ReleaseRecords::new(&[
        (
            KotlinVersion::V2_4_21,
            Observed::Answer("RuntimeException: builtin;CustomException: custom;OverrideException: override"),
        ),
        (
            KotlinVersion::V2_5_0,
            Observed::Answer(
                "kotlin.RuntimeException: builtin;traces.CustomException: custom;traces.OverrideException: override",
            ),
        ),
    ])
    .get(environment_release())
    .expect("the selected Kotlin release has recorded WASI exception names");
    reproduces(
        &WasmDefect {
            stem: "wasmWasiThrowableNames",
            source: include_str!("wasm_regressions/wasiThrowableNames.kt"),
            observed,
            targets: &[WasmTarget::Wasi],
        },
        WasmTarget::Wasi,
    );
}

/// Kotlin/Wasm 2.4's string conversions to `Double` and `Float` have no hexadecimal grammar.
#[test]
fn hexadecimal_floating_point_text_parses_on_wasm_from_2_5() {
    use krusty::kotlin_version::{environment_release, Quirk, ReferenceProfile};

    let has = ReferenceProfile::of_release(environment_release())
        .has(Quirk::WasmStringToFloatingPointHasNoHexadecimalGrammar);
    let defect = WasmDefect {
        stem: "wasmHexadecimalFloatingPointText",
        source: include_str!("kotlinc_defects/hexadecimalFloatingPointText.kt"),
        observed: Observed::Answer(if has {
            "none null none null"
        } else {
            "3.0 3.0 3.0 3.0"
        }),
        targets: BOTH,
    };
    for &target in defect.targets {
        reproduces(&defect, target);
    }
}

#[test]
fn a_value_class_construction_runs_its_companion_from_2_5() {
    use krusty::kotlin_version::{environment_release, Quirk, ReferenceProfile};

    let has = ReferenceProfile::of_release(environment_release())
        .has(Quirk::WasmValueClassConstructionSkipsItsCompanion);
    let defect = WasmDefect {
        stem: "wasmValueClassConstructionCompanion",
        source: include_str!("kotlinc_defects/wasmValueClassConstructionCompanion.kt"),
        observed: Observed::Answer(if has { "order ab" } else { "OK" }),
        targets: BOTH,
    };
    for &target in defect.targets {
        reproduces(&defect, target);
    }
}

/// Several constructions of one value class, a secondary constructor, a companion factory and an
/// ordinary class: from 2.5 each construction initializes the companion, and 2.4 starts it at its
/// first use.
#[test]
fn value_class_constructions_initialize_their_companions_from_2_5() {
    use krusty::kotlin_version::{environment_release, KotlinVersion, ReleaseRecords};

    let observed = *ReleaseRecords::new(&[
        (KotlinVersion::V2_4_21, Observed::Answer("abcde4f5g6h")),
        (KotlinVersion::V2_5_0, Observed::Answer("a1b2c3d4ef5g6h")),
    ])
    .get(environment_release())
    .expect("the selected Kotlin release has a recorded value class companion outcome");
    let defect = WasmDefect {
        stem: "wasmValueClassCompanion",
        source: Box::leak(
            include_str!("kotlinc_defects/wasmValueClassCompanion.kt")
                .replace("OPTIONAL_JVM_INLINE_ANNOTATION\n", "")
                .into_boxed_str(),
        ),
        observed,
        targets: BOTH,
    };
    for &target in defect.targets {
        reproduces(&defect, target);
    }
}

/// Kotlin/Wasm follows the language by default, where a construction initializes the class's
/// companion; kotlinc-wasm 2.4 reproduced by the pin above does not.
#[test]
fn a_value_class_construction_runs_its_companion_when_the_defect_is_fixed() {
    let stem = "wasmValueClassConstructionCompanionFixed";
    let fix = format!(
        "// FIX_KOTLINC_DEFECTS: {}\n",
        krusty::kotlin_version::Quirk::WasmValueClassConstructionSkipsItsCompanion.name()
    );
    let program = include_str!("kotlinc_defects/wasmValueClassConstructionCompanion.kt");
    for target in BOTH {
        let lane = WasmLane { target: *target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let work = std::env::temp_dir().join(format!("{stem}-{}", target.name()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        let source = format!("{fix}// FILE: {stem}.kt\n{program}");
        let (units, _) =
            krusty::conformance::split_files(&source).expect("the defect program splits");
        assert_eq!(
            lane.compile_and_run(&work, stem, &units, &source),
            Outcome::Pass,
            "{stem} on {}",
            target.name()
        );
        std::fs::remove_dir_all(work).unwrap();
    }
}

#[test]
fn legacy_contextual_extension_receiver_runs_on_wasm() {
    use krusty::kotlin_version::{environment_release, Quirk, ReferenceProfile};

    let quirk = Quirk::ContextSensitiveResolutionAcceptsUnrelatedExtensionReceiver;
    if ReferenceProfile::of_release(environment_release()).has(quirk) {
        let defect = WasmDefect {
            stem: "contextSensitiveCompanionExtensionReceiver",
            source: include_str!("kotlinc_defects/contextSensitiveCompanionExtensionReceiver.kt"),
            observed: Observed::Answer("OK"),
            targets: BOTH,
        };
        for &target in defect.targets {
            reproduces(&defect, target);
        }
    }
}

fn reproduces(defect: &WasmDefect, target: WasmTarget) {
    let stem = defect.stem;
    let lane = WasmLane { target };
    assert!(
        focused_wasm_lane_available(&lane, stem),
        "{stem} requires its {} lane",
        target.name()
    );
    let work = std::env::temp_dir().join(format!("{stem}-{}", target.name()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    // A program of several files (`// FILE:`) gives kotlinc-wasm one source file each.
    let reference_sources = if defect.source.contains("// FILE:") {
        let (units, _) = krusty::conformance::split_files(defect.source)
            .expect("the defect program names its files");
        let mut paths = Vec::new();
        for (name, text) in &units {
            let path = work.join(format!("{name}.kt"));
            std::fs::write(&path, text).unwrap();
            paths.push(path);
        }
        let entry = work.join("entry.kt");
        std::fs::write(&entry, "fun main() {\n    println(box())\n}\n").unwrap();
        paths.push(entry);
        paths
    } else {
        let path = work.join(format!("{stem}.kt"));
        std::fs::write(
            &path,
            format!("{}\nfun main() {{\n    println(box())\n}}\n", defect.source),
        )
        .unwrap();
        vec![path]
    };
    let arguments = crate::common::language_directives::kotlinc_args(defect.source);
    let reference = crate::reference_wasm_program::run_wasm_reference_program_with(
        compilation_target(target),
        &work,
        &reference_sources,
        &arguments,
    )
    .expect("the exact Kotlin/Wasm reference compiler is provisioned");
    let expected = match (defect.observed, reference) {
        (Observed::Answer(answer), Ok(reference)) => {
            assert_eq!(
                reference.trim_end(),
                answer,
                "kotlinc-wasm {} no longer has the behaviour {stem} shows",
                target.name()
            );
            answer
        }
        (Observed::Trap, Err(error)) => {
            assert!(
                error.contains("RuntimeError"),
                "kotlinc-wasm {} no longer traps in {stem}: {error}",
                target.name()
            );
            "a trap"
        }
        (Observed::Throws(class), Err(error)) => {
            assert!(
                error.contains(class) || error.contains("WebAssembly.Exception"),
                "kotlinc-wasm {} no longer ends with an uncaught {class} in {stem}: {error}",
                target.name()
            );
            "an exception"
        }
        (observed, reference) => panic!(
            "kotlinc-wasm {} no longer has the behaviour {stem} shows: expected {observed:?}, \
             got {reference:?}",
            target.name()
        ),
    };
    let program = defect.source.replacen("fun box()", "fun observed()", 1);
    let wrapper = format!(
        "fun box(): String {{\n    val seen = observed()\n    \
         return if (seen == \"{expected}\") \"OK\" else \"FAIL \" + seen\n}}\n"
    );
    // A program of several files takes its wrapper in its last file.
    let source = if program.contains("// FILE:") {
        format!("{program}\n{wrapper}")
    } else {
        format!("// FILE: {stem}.kt\n{program}\n{wrapper}")
    };
    let (units, _) = krusty::conformance::split_files(&source).expect("the defect program splits");
    let outcome = lane.compile_and_run(&work, stem, &units, &source);
    match defect.observed {
        Observed::Answer(_) => assert_eq!(
            outcome,
            Outcome::Pass,
            "{stem} on {} against the reference's `{expected}`",
            target.name()
        ),
        Observed::Trap => assert!(
            matches!(&outcome, Outcome::Failed(reason)
                if reason.contains("RuntimeError") && !reason.contains("box() answered")),
            "{stem} on {} must trap as the reference does, got {outcome:?}",
            target.name()
        ),
        Observed::Throws(class) => assert!(
            matches!(&outcome, Outcome::Failed(reason)
                if reason.contains("WebAssembly.Exception")
                    && !reason.contains("box() answered")),
            "{stem} on {} must end with an uncaught {class} as the reference does, got {outcome:?}",
            target.name()
        ),
    }
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn bound_reference_hash_uses_only_the_declaration_with_the_fix() {
    assert_fixed_reference_hash(
        include_str!("kotlinc_defects/boundReferenceHash.kt"),
        "wasmBoundReferenceHashFix",
        "first hash count: 0",
    );
}

#[test]
fn contextual_reference_hash_reads_the_contexts_before_the_receiver() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    // CallableReferencesToContextual first runs with the Kotlin 2.5 reference compiler.
    if environment_release() < KotlinVersion::V2_5_0 {
        return;
    }
    let source = include_str!("kotlinc_defects/contextualReferenceHashCodeSeesContexts.kt");
    let defect = WasmDefect {
        stem: "wasmContextualReferenceHash",
        source,
        observed: Observed::Answer("OK"),
        targets: BOTH,
    };
    for &target in defect.targets {
        reproduces(&defect, target);
    }
    assert_fixed_reference_hash(source, "wasmContextualReferenceHashFix", "hash order: []");
}

fn assert_fixed_reference_hash(source: &str, stem: &str, expected: &str) {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::{Quirk, QuirkFixes};

    let source = source.replacen("fun box()", "fun observed()", 1);
    let program = format!(
        "{source}\nfun box(): String {{ val seen = observed(); \
         return if (seen == {expected:?}) \"OK\" else seen }}\n"
    );
    let named = format!(
        "-Xfix-kotlinc-defects={}",
        Quirk::KlibBoundReferenceHashIncludesBoundValues.name()
    );
    let fixes = QuirkFixes::from_argument(&named).unwrap().unwrap();
    let features = LangFeatures::from_source_in_environment(&source).with_fixes(fixes);
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    for &target in BOTH {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        let backend = lane.backend("").unwrap();
        let inputs = [(stem.to_owned(), program.clone())];
        let compiled = super::box_lane::compile_with_features(
            &inputs,
            &program,
            lane.test_target(),
            &backend,
            "box",
            super::DECLINE_PREFIX,
            &features,
        )
        .unwrap();
        assert_eq!(
            lane.run_artifacts(&work, stem, target.name(), &program, compiled),
            Outcome::Pass,
            "{} with the JVM-compatible reference hash",
            target.name()
        );
    }
    std::fs::remove_dir_all(work).unwrap();
}

/// `WasmFusedFunInterfaceReferenceIgnoresContexts`: with the fix a conversion compares and hashes
/// the contexts its reference binds, as the JVM and Kotlin/Native do.
#[test]
fn a_fused_conversion_compares_its_contexts_with_the_fix() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::{Quirk, QuirkFixes};

    let stem = "wasmFunInterfaceContextConversionEqualityFix";
    let source = include_str!("kotlinc_defects/funInterfaceContextConversionEquality.kt").replacen(
        "fun box()",
        "fun observed()",
        1,
    );
    let program = format!(
        "{source}\nfun box(): String {{ val seen = observed(); \
         return if (seen == \"equal=true different=false\") \"OK\" else seen }}\n"
    );
    let named = format!(
        "-Xfix-kotlinc-defects={}",
        Quirk::WasmFusedFunInterfaceReferenceIgnoresContexts.name()
    );
    let fixes = QuirkFixes::from_argument(&named).unwrap().unwrap();
    let features = LangFeatures::from_source_in_environment(&source).with_fixes(fixes);
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    for &target in BOTH {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        let backend = lane.backend("").unwrap();
        let inputs = [(stem.to_owned(), program.clone())];
        let compiled = super::box_lane::compile_with_features(
            &inputs,
            &program,
            lane.test_target(),
            &backend,
            "box",
            super::DECLINE_PREFIX,
            &features,
        )
        .unwrap();
        assert_eq!(
            lane.run_artifacts(&work, stem, target.name(), &program, compiled),
            Outcome::Pass,
            "{} with the contexts compared",
            target.name()
        );
    }
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn a_null_array_element_unbox_throws_when_the_defect_is_fixed() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::{Quirk, QuirkFixes};

    let source = include_str!("kotlinc_defects/nullArrayElementUnbox.kt");
    let stem = "wasmNullArrayElementUnboxFixed";
    let named = format!(
        "-Xfix-kotlinc-defects={}",
        Quirk::NullablePrimitiveUnboxTraps.name()
    );
    let fixes = QuirkFixes::from_argument(&named).unwrap().unwrap();
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    for target in [WasmTarget::Js, WasmTarget::Wasi] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let backend = lane.backend("").unwrap();
        let features = LangFeatures::from_environment().with_fixes(fixes);
        let inputs = [(stem.to_owned(), source.to_owned())];
        let compiled = super::box_lane::compile_with_features(
            &inputs,
            source,
            lane.test_target(),
            &backend,
            "box",
            super::DECLINE_PREFIX,
            &features,
        )
        .unwrap_or_else(|error| panic!("{stem} on {} did not compile: {error:?}", target.name()));
        assert_eq!(
            lane.run_artifacts(&work, stem, "fixed", source, compiled),
            Outcome::Pass,
            "{} fixed null array-element unbox",
            target.name()
        );
    }
    std::fs::remove_dir_all(work).unwrap();
}

/// Under `-Xjvm-platform-behavior`, atomicfu rejects an atomic array's `size` on Wasm as kotlinc's
/// JVM and Native transforms do.
#[test]
fn an_atomic_array_size_is_rejected_with_the_jvm_platform_behavior() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::{Quirk, QuirkFixes};

    let source = include_str!("kotlinc_defects/wasmAtomicArraySize.kt");
    let stem = "wasmAtomicArraySizeJvmBehavior";
    let named = format!(
        "-Xjvm-platform-behavior={}",
        Quirk::WasmAtomicArrayAnswersItsSize.name()
    );
    let fixes = QuirkFixes::from_argument(&named).unwrap().unwrap();
    let features = LangFeatures::from_source_in_environment(source).with_fixes(fixes);
    for target in [WasmTarget::Js, WasmTarget::Wasi] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let backend = lane.backend("").unwrap();
        let inputs = [(stem.to_owned(), source.to_owned())];
        let compiled = super::box_lane::compile_with_features(
            &inputs,
            source,
            lane.test_target(),
            &backend,
            "box",
            super::DECLINE_PREFIX,
            &features,
        );
        assert_eq!(
            compiled.err(),
            Some(Outcome::Frontend(
                "krusty's atomicfu compiler plugin does not support the atomic array member \
                 `size` yet; compile this module with kotlinc"
                    .to_owned()
            )),
            "{} with the JVM platform behavior",
            target.name()
        );
    }
}

#[test]
fn integer_division_by_zero_obeys_the_wasm_message_profile() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::{Quirk, QuirkFixes};

    let source = include_str!("kotlinc_defects/integerDivisionByZeroMessage.kt").replacen(
        "fun box()",
        "fun observed()",
        1,
    );
    let stem = "wasmIntegerDivisionByZeroMessage";
    let quirk = Quirk::WasmIntegerDivisionByZeroHasPlatformMessage;
    let named = format!("-Xjvm-platform-behavior={}", quirk.name());
    let fixes = QuirkFixes::from_argument(&named).unwrap().unwrap();
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    for target in [WasmTarget::Js, WasmTarget::Wasi] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let backend = lane.backend("").unwrap();
        let default_features = LangFeatures::from_environment();
        let default_message = if default_features.reference().has(quirk) {
            "Division by zero"
        } else {
            "/ by zero"
        };
        for (suffix, features, expected) in [
            ("default", default_features.clone(), default_message),
            ("jvm", default_features.with_fixes(fixes), "/ by zero"),
        ] {
            let program = format!(
                "{source}\nfun box(): String {{ val seen = observed(); \
                 return if (seen == {expected:?}) \"OK\" else \"message: \" + seen }}\n"
            );
            let inputs = [(stem.to_owned(), program.clone())];
            let compiled = super::box_lane::compile_with_features(
                &inputs,
                &program,
                lane.test_target(),
                &backend,
                "box",
                super::DECLINE_PREFIX,
                &features,
            )
            .unwrap();
            assert_eq!(
                lane.run_artifacts(&work, stem, suffix, &program, compiled),
                Outcome::Pass,
                "{} {suffix} divide-by-zero message",
                target.name()
            );
        }
    }
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn floating_point_template_text_obeys_the_wasm_profile() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::{Quirk, QuirkFixes};

    let source = include_str!("kotlinc_defects/floatingPointTemplateText.kt").replacen(
        "fun box()",
        "fun observed()",
        1,
    );
    let stem = "wasmFloatingPointTemplateText";
    let quirk = Quirk::WasmFloatingPointTextIsNotConstantFolded;
    let named = format!("-Xjvm-platform-behavior={}", quirk.name());
    let fixes = QuirkFixes::from_argument(&named).unwrap().unwrap();
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    for target in [WasmTarget::Js, WasmTarget::Wasi] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let backend = lane.backend("").unwrap();
        let default_features = LangFeatures::from_environment();
        let default_text = if default_features.reference().has(quirk) {
            "0.00001"
        } else {
            "1.0E-5"
        };
        for (suffix, features, expected) in [
            ("default", default_features.clone(), default_text),
            ("jvm", default_features.with_fixes(fixes), "1.0E-5"),
        ] {
            let program = format!(
                "{source}\nfun box(): String {{ val seen = observed(); \
                 return if (seen == {expected:?}) \"OK\" else \"text: \" + seen }}\n"
            );
            let inputs = [(stem.to_owned(), program.clone())];
            let compiled = super::box_lane::compile_with_features(
                &inputs,
                &program,
                lane.test_target(),
                &backend,
                "box",
                super::DECLINE_PREFIX,
                &features,
            )
            .unwrap();
            assert_eq!(
                lane.run_artifacts(&work, stem, suffix, &program, compiled),
                Outcome::Pass,
                "{} {suffix} floating-point template text",
                target.name()
            );
        }
    }
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn signed_long_remainder_messages_follow_the_wasm_oracle() {
    let source = include_str!("kotlinc_defects/longRemainderByZeroMessage.kt");
    let stem = "wasmLongRemainderByZeroMessage";
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let reference_source = work.join(format!("{stem}.kt"));
    // A Kotlin/Wasm JS host may implement print with console.log. Frame the value inside one
    // print so a host line ending is outside the answer, including when the value ends in one.
    let frame = krusty::backend::BOX_RESULT_FRAME;
    let kotlin_frame = frame.replace('\0', "\\u0000");
    std::fs::write(
        &reference_source,
        format!(
            "{source}\nfun main() {{ print(\"{kotlin_frame}\" + box() + \"{kotlin_frame}\") }}\n"
        ),
    )
    .unwrap();
    let observed = source.replacen("fun box()", "fun observed()", 1);
    for (target, target_kind) in [
        (WasmTarget::Js, CompilationTarget::WasmJs),
        (WasmTarget::Wasi, CompilationTarget::WasmWasi),
    ] {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        let stdout = crate::reference_wasm_program::run_wasm_reference_program(
            target_kind,
            &work,
            std::slice::from_ref(&reference_source),
        )
        .expect("the exact Kotlin/Wasm compiler is provisioned")
        .unwrap_or_else(|error| panic!("{} reference: {error}", target.name()));
        let framed = stdout
            .strip_prefix(frame)
            .unwrap_or_else(|| panic!("{} unframed reference output: {stdout:?}", target.name()));
        let (expected, transport) = framed
            .rsplit_once(frame)
            .unwrap_or_else(|| panic!("{} incomplete reference frame: {stdout:?}", target.name()));
        assert!(
            matches!(transport, "" | "\n" | "\r\n") && !expected.contains(frame),
            "{} unexpected reference output: {stdout:?}",
            target.name()
        );
        let program = format!(
            "{observed}\nfun box(): String {{ val seen = observed(); \
             return if (seen == {expected:?}) \"OK\" else \"message: \" + seen }}\n"
        );
        let inputs = [(stem.to_owned(), program.clone())];
        assert_eq!(
            lane.compile_and_run(&work, stem, &inputs, &program),
            Outcome::Pass,
            "{} signed Long remainder against the reference message {expected:?}",
            target.name()
        );
    }
    std::fs::remove_dir_all(work).unwrap();
}

/// `LinkBindsASignatureToTheFirstLibraryDeclaringIt`: both calls of `shared.answer` reach the first
/// library. Kotlin 2.5 expands `shared.inlined` from the declaration each library compiled against.
/// The fix makes every call reach its own library.
#[test]
fn equal_signatures_of_two_libraries_link_to_the_first_library() {
    use krusty::kotlin_version::{environment_release, KotlinVersion, Quirk, ReleaseRecords};

    let file = std::path::Path::new(krusty::toolchain::checkout_root())
        .join("tests/kotlinc_defects/equalSignaturesOfTwoLibraries.kt");
    let source = include_str!("kotlinc_defects/equalSignaturesOfTwoLibraries.kt");
    let stem = "wasmEqualSignaturesOfTwoLibraries";
    let linked = *ReleaseRecords::new(&[
        (KotlinVersion::V2_4_21, "first/first first/first"),
        (KotlinVersion::V2_5_0, "first/first first/second"),
    ])
    .get(environment_release())
    .expect("the selected Kotlin release has a recorded Wasm link outcome");
    let fix = format!(
        "// FIX_KOTLINC_DEFECTS: {}\n",
        Quirk::LinkBindsASignatureToTheFirstLibraryDeclaringIt.name()
    );
    for target in BOTH.iter().copied() {
        let lane = WasmLane { target };
        assert!(
            focused_wasm_lane_available(&lane, stem),
            "{stem} requires its {} lane",
            target.name()
        );
        assert_eq!(
            crate::box_klib_bytes::reference_answer(lane.test_target(), &file, source),
            Ok(crate::box_klib_bytes::ReferenceAnswer::Returned(
                linked.to_string()
            )),
            "kotlinc-wasm {} duplicate-signature linking",
            target.name()
        );
        for (directives, expected) in [("", linked), (fix.as_str(), "first/first second/second")] {
            let work = std::env::temp_dir().join(format!(
                "{stem}-{}-{}-{}",
                target.name(),
                directives.len(),
                std::process::id()
            ));
            std::fs::create_dir_all(&work).unwrap();
            let program = format!(
                "{directives}{}\nfun box(): String {{\n    val seen = observed()\n    \
                 return if (seen == \"{expected}\") \"OK\" else \"FAIL \" + seen\n}}\n",
                source.replacen("fun box()", "fun observed()", 1)
            );
            let prepared = krusty::conformance::prepare_test_source(&program, lane.test_target());
            let modules =
                krusty::conformance::split_modules(&prepared).expect("the program names modules");
            let units = krusty::conformance::module_units(&modules);
            assert_eq!(
                lane.compile_klib_modules_and_run(&work, stem, &units, &program),
                Outcome::Pass,
                "{stem} on {} expecting `{expected}`",
                target.name()
            );
            std::fs::remove_dir_all(work).unwrap();
        }
    }
}

#[test]
fn erased_scalar_result_reads_obey_the_null_cast_profile() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::{Quirk, QuirkFixes};

    let source = include_str!("kotlinc_defects/nullErasedPrimitiveResult.kt");
    let default = WasmDefect {
        stem: "wasmNullErasedPrimitiveResult",
        source,
        observed: Observed::Answer("CCE/CCE/CCE"),
        targets: BOTH,
    };
    // The pinned JVM oracle for this outcome lives in kotlinc_defects_e2e.
    let expected = "NPE/NPE/CCE";

    let source = source.replacen("fun box()", "fun observed()", 1);
    let stem = default.stem;
    let quirk = Quirk::NullCastToNonNullTypeIsClassCast;
    let switch = format!("-Xjvm-platform-behavior={}", quirk.name());
    let fixes = QuirkFixes::from_argument(&switch).unwrap().unwrap();
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();

    let program = format!(
        "{source}\nfun box(): String {{ val seen = observed(); \
         return if (seen == {expected:?}) \"OK\" else seen }}\n"
    );
    let inputs = [(stem.to_owned(), program.clone())];
    let features = LangFeatures::from_environment().with_fixes(fixes);
    for &target in default.targets {
        reproduces(&default, target);
        let lane = WasmLane { target };
        let backend = lane.backend("").unwrap();
        let compiled = super::box_lane::compile_with_features(
            &inputs,
            &program,
            lane.test_target(),
            &backend,
            "box",
            super::DECLINE_PREFIX,
            &features,
        )
        .unwrap();
        assert_eq!(
            lane.run_artifacts(&work, stem, "jvm", &program, compiled),
            Outcome::Pass,
            "{} JVM-profile cast exceptions",
            target.name()
        );
    }
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn safe_call_also_preserves_boxed_identity_under_jvm_platform_behavior() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::QuirkFixes;

    let fixes = QuirkFixes::from_argument("-Xjvm-platform-behavior")
        .unwrap()
        .unwrap();
    let features = LangFeatures::from_environment().with_fixes(fixes);
    for (stem, source) in [
        (
            "wasmSafeCallAlsoIdentityJvmBehavior",
            include_str!("kotlinc_defects/wasmSafeCallAlsoReboxesPrimitive.kt"),
        ),
        (
            "wasmSafeCallLetReboxesJvmBehavior",
            include_str!("kotlinc_defects/nativeSmartCastReusesGuardedPrimitiveBox.kt"),
        ),
        (
            "wasmSafeCallWideningConversionJvmBehavior",
            "inline fun <T> T.myAlso(): T {\n\
                 if (false) return this\n\
                 return this\n\
             }\n\
             fun widen(x: Int?): Any? = if (x != null) x.toLong() else null\n\
             fun widenInline(x: Int?): Any? = if (x != null) x.myAlso().toLong() else null\n\
             fun box(): String {\n\
                 val v = widen(1)\n\
                 if (v !is Long || v != 1L) return \"bad: $v\"\n\
                 val vi = widenInline(1)\n\
                 if (vi !is Long || vi != 1L) return \"bad inline: $vi\"\n\
                 if (widen(null) != null || widenInline(null) != null) return \"non-null\"\n\
                 return \"OK\"\n\
             }\n",
        ),
    ] {
        let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        let inputs = [(stem.to_owned(), source.to_owned())];
        for &target in BOTH {
            let lane = WasmLane { target };
            assert!(focused_wasm_lane_available(&lane, stem));
            let backend = lane.backend("").unwrap();
            let compiled = super::box_lane::compile_with_features(
                &inputs,
                source,
                lane.test_target(),
                &backend,
                "box",
                super::DECLINE_PREFIX,
                &features,
            )
            .unwrap();
            assert_eq!(
                lane.run_artifacts(&work, stem, "jvm", source, compiled),
                Outcome::Pass,
                "{} JVM-profile safe-call box identity ({stem})",
                target.name()
            );
        }
        std::fs::remove_dir_all(work).unwrap();
    }
}

#[test]
fn an_asserted_generic_number_reads_through_number_with_the_defect_fixed() {
    use krusty::features::LangFeatures;
    use krusty::kotlin_version::QuirkFixes;

    let fixes = QuirkFixes::from_argument("-Xfix-kotlinc-defects")
        .unwrap()
        .unwrap();
    let features = LangFeatures::from_environment().with_fixes(fixes);
    let stem = "wasmGenericNumberAssertionFixed";
    let source = include_str!("kotlinc_defects/genericNumberAssertion.kt");
    let work = std::env::temp_dir().join(format!("{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let inputs = [(stem.to_owned(), source.to_owned())];
    for &target in BOTH {
        let lane = WasmLane { target };
        assert!(focused_wasm_lane_available(&lane, stem));
        let backend = lane.backend("").unwrap();
        let compiled = super::box_lane::compile_with_features(
            &inputs,
            source,
            lane.test_target(),
            &backend,
            "box",
            super::DECLINE_PREFIX,
            &features,
        )
        .unwrap();
        assert_eq!(
            lane.run_artifacts(&work, stem, "jvm", source, compiled),
            Outcome::Pass,
            "{} reads the asserted generic number through Number ({stem})",
            target.name()
        );
    }
    std::fs::remove_dir_all(work).unwrap();
}
