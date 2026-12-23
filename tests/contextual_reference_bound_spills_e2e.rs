//! Contextual callable references spill bound context arguments and bound extension receivers
//! into temporary locals ahead of the target call in `invoke` when multiple contexts or a bound
//! extension receiver are bound, and emit them directly when a single context has no bound
//! receiver or only a dispatch receiver is present.

use super::common;
use krusty::kotlin_version::KotlinVersion;

// PLATFORM-SPECIFIC: `kotlinc 2.4` crashes lowering contextual references binding multiple values
// (`JvmContextualReferenceBindingSeveralValuesCrashes`), so this pins Kotlin `2.5.0` bytecode.
const RELEASE: KotlinVersion = KotlinVersion::V2_5_0;

const SRC: &str = "// LANGUAGE: +ContextParameters +CallableReferencesToContextual\n\
    class Cls {\n\
    \x20   context(c: String)\n\
    \x20   fun member(): String = \"$c-member\"\n\
    }\n\
    \n\
    context(c: String)\n\
    fun String.ext(): String = \"$c-ext-$this\"\n\
    \n\
    context(c: String)\n\
    fun single(): String = \"$c-single\"\n\
    \n\
    context(a: String, b: Int)\n\
    fun twoCtx(): String = \"$a-$b\"\n\
    \n\
    fun box(): String {\n\
    \x20   context(\"ctx\", 1) {\n\
    \x20       val two: () -> String = ::twoCtx\n\
    \x20       if (two() != \"ctx-1\") return \"FAIL two\"\n\
    \n\
    \x20       val eBound: () -> String = \"R\"::ext\n\
    \x20       if (eBound() != \"ctx-ext-R\") return \"FAIL eBound\"\n\
    \n\
    \x20       val eUnbound: (String) -> String = String::ext\n\
    \x20       if (eUnbound(\"R\") != \"ctx-ext-R\") return \"FAIL eUnbound\"\n\
    \n\
    \x20       val mBound: () -> String = Cls()::member\n\
    \x20       if (mBound() != \"ctx-member\") return \"FAIL mBound\"\n\
    \n\
    \x20       val mUnbound: (Cls) -> String = Cls::member\n\
    \x20       if (mUnbound(Cls()) != \"ctx-member\") return \"FAIL mUnbound\"\n\
    \n\
    \x20       val s: () -> String = ::single\n\
    \x20       if (s() != \"ctx-single\") return \"FAIL s\"\n\
    \x20   }\n\
    \x20   return \"OK\"\n\
    }\n";

#[test]
fn contextual_reference_bound_argument_spills_match_kotlinc() {
    let stdlib = common::kotlinc_server::kotlinc_lib_for_release(&RELEASE.to_string())
        .expect("the Kotlin 2.5.0 distribution")
        .join("kotlin-stdlib.jar");
    let work = common::scratch_dir().expect("contextual reference fixture directory");
    let source = work.join("ContextualReferenceBoundSpills.kt");
    std::fs::write(&source, SRC).expect("write reference fixture");
    let output = work.join("out");
    let mut args = vec![
        source.to_string_lossy().into_owned(),
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-cp".to_string(),
        stdlib.to_string_lossy().into_owned(),
    ];
    args.extend(common::language_directives::kotlinc_args(SRC));
    let (code, diagnostics) =
        common::kotlinc_server::kotlinc_compile_for_release(&RELEASE.to_string(), &args)
            .expect("the Kotlin 2.5.0 compiler");
    assert_eq!(
        code, 0,
        "kotlinc {RELEASE} rejected the fixture: {diagnostics}"
    );

    let language = krusty::language_version::LanguageVersion::default_for(RELEASE);
    let settings =
        krusty::language_settings::LanguageSettings::for_release(RELEASE, language, None, &[])
            .expect("Kotlin 2.5.0 language settings");
    let krusty_classes = common::compile_in_process_files_language_settings(
        &[("ContextualReferenceBoundSpills.kt", SRC)],
        std::slice::from_ref(&stdlib),
        Some(common::jdk_modules().as_path()),
        &settings,
        Some(language.metadata_version()),
    )
    .expect("Krusty compiles ContextualReferenceBoundSpills under Kotlin 2.5.0");

    for class in [
        "Cls",
        "ContextualReferenceBoundSpillsKt",
        "ContextualReferenceBoundSpillsKt$box$1$two$1",
        "ContextualReferenceBoundSpillsKt$box$1$eBound$1",
        "ContextualReferenceBoundSpillsKt$box$1$eUnbound$1",
        "ContextualReferenceBoundSpillsKt$box$1$mBound$1",
        "ContextualReferenceBoundSpillsKt$box$1$mUnbound$1",
        "ContextualReferenceBoundSpillsKt$box$1$s$1",
    ] {
        let reference_bytes = std::fs::read(output.join(format!("{class}.class")))
            .unwrap_or_else(|err| panic!("missing kotlinc class {class}: {err}"));
        let (_, krusty_bytes) = krusty_classes
            .iter()
            .find(|(name, _)| name == class)
            .unwrap_or_else(|| panic!("missing Krusty class {class}"));
        assert_eq!(
            krusty_bytes, &reference_bytes,
            "ContextualReferenceBoundSpills/{class} bytecode differs from kotlinc {RELEASE} (krusty {} bytes, kotlinc {} bytes)",
            krusty_bytes.len(),
            reference_bytes.len(),
        );
    }

    let reference = common::run_box(
        &[],
        "ContextualReferenceBoundSpillsKt",
        &[output, stdlib.clone(), common::jdk_modules()],
    )
    .expect("run kotlinc-built box fixture");
    let _ = std::fs::remove_dir_all(work);
    assert_eq!(reference, "OK");

    let krusty = common::run_box(
        &krusty_classes,
        "ContextualReferenceBoundSpillsKt",
        &[stdlib],
    )
    .expect("run Krusty-built box fixture");
    assert_eq!(krusty, "OK");
}
