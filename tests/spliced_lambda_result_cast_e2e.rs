//! PLATFORM: JVM kotlinc inlines a lambda body as a method of its own, casting a concrete
//! reference result to the lambda's declared return type (`Function0`, `KFunction`, `KProperty0`,
//! `CharSequence`, etc.) before `areturn` — which after inlining sits inside the lambda frame's
//! closing `nop` and LVT range. Value-class carriers, `null`, and `Any` targets do not cast
//! inside that frame.

use super::common;
use krusty::kotlin_version::KotlinVersion;
use std::path::{Path, PathBuf};

const NON_CONTEXTUAL_SOURCE: &str = r#"
fun plain(): String = "ok"

fun testSbExplicit(s: String): CharSequence = s.let<String, CharSequence> { StringBuilder() }

fun testRefExplicit(s: String): () -> String = s.let<String, () -> String> { ::plain }

fun testRefInferred(s: String): () -> String {
    val f = s.let { ::plain }
    return f
}

fun testRefToAny(s: String): Any = s.let<String, Any> { ::plain }

fun testNull(s: String): CharSequence? = s.let<String, CharSequence?> { null }

fun testCondNull(s: String, b: Boolean): CharSequence? =
    s.let<String, CharSequence?> { if (b) StringBuilder() else null }

fun testDiscarded(s: String) {
    s.let<String, CharSequence> { StringBuilder() }
}

fun box(): String {
    val sb = testSbExplicit("a").toString()
    val r1 = testRefExplicit("a")()
    val r2 = testRefInferred("a")()
    val r3 = (testRefToAny("a") as Function0<*>).invoke()
    val n = testNull("a")
    val c1 = testCondNull("a", true)
    val c2 = testCondNull("a", false)
    testDiscarded("a")
    if (sb != "" || r1 != "ok" || r2 != "ok" || r3 != "ok" || n != null || c1 == null || c2 != null) {
        return "FAIL"
    }
    return "OK"
}
"#;

#[test]
fn non_contextual_spliced_lambda_reference_casts_match_every_class_artifact() {
    let classes = common::classes_against_kotlinc_module(&[(
        "SplicedLambdaResultCast.kt",
        NON_CONTEXTUAL_SOURCE,
    )]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn non_contextual_spliced_lambda_reference_casts_keep_their_behavior() {
    common::expect_box_same_as_kotlinc(NON_CONTEXTUAL_SOURCE, "SplicedLambdaResultCast");
}

// PLATFORM-SPECIFIC: `+CallableReferencesToContextual` and Kotlin 2.5's `boundContextArguments`
// reference carrier require the Kotlin 2.5.0 compiler and runtime stdlib.
const CONTEXTUAL_RELEASE: KotlinVersion = KotlinVersion::V2_5_0;

const CONTEXTUAL_SOURCE: &str = r#"// LANGUAGE: +ContextParameters +CallableReferencesToContextual
context(c: String?)
fun orDefault(): String = c ?: "default"

context(c: String)
fun ctxFun(): String = c

context(c: String)
val ctxProp: String get() = c

fun box(): String {
    val n1 = context<String?, () -> String>(null) { ::orDefault }
    val r = context("A") { ::ctxFun }
    val p = context("B") { ::ctxProp }
    context<String, () -> String>("C") { ::ctxFun }
    if (n1() != "default") return "FAIL 1: ${n1()}"
    if (r() != "A") return "FAIL 2: ${r()}"
    if (p.get() != "B") return "FAIL 3: ${p.get()}"
    return "OK"
}
"#;

#[test]
fn contextual_spliced_lambda_reference_casts_match_every_class_artifact_and_behavior() {
    let source = krusty::conformance::prepare_test_source(
        CONTEXTUAL_SOURCE,
        krusty::conformance::TestTarget::Jvm,
    );
    let stdlib: PathBuf =
        common::kotlinc_server::kotlinc_lib_for_release(&CONTEXTUAL_RELEASE.to_string())
            .expect("the Kotlin 2.5.0 distribution")
            .join("kotlin-stdlib.jar");
    let work = common::scratch_dir().expect("scratch directory");
    let kt_path = work.join("ContextualSplicedLambdaCast.kt");
    std::fs::write(&kt_path, &source).expect("write fixture");
    let kotlinc_out = work.join("out");
    let mut args = vec![kt_path.to_string_lossy().into_owned()];
    args.extend(["-d".to_string(), kotlinc_out.to_string_lossy().into_owned()]);
    args.extend(common::language_directives::kotlinc_args(&source));
    args.extend(["-cp".to_string(), stdlib.to_string_lossy().into_owned()]);
    let (code, diagnostics) =
        common::kotlinc_server::kotlinc_compile_for_release(&CONTEXTUAL_RELEASE.to_string(), &args)
            .expect("Kotlin 2.5.0 compiler");
    assert_eq!(
        code, 0,
        "kotlinc {CONTEXTUAL_RELEASE} rejected fixture: {diagnostics}"
    );

    let kotlinc_classes = collect_class_files(&kotlinc_out, &kotlinc_out);
    let language = krusty::language_version::LanguageVersion::default_for(CONTEXTUAL_RELEASE);
    let settings = krusty::language_settings::LanguageSettings::for_release(
        CONTEXTUAL_RELEASE,
        language,
        None,
        &[],
    )
    .expect("Kotlin 2.5.0 language settings");
    let krusty_classes = common::compile_in_process_files_language_settings(
        &[("ContextualSplicedLambdaCast.kt", &source)],
        std::slice::from_ref(&stdlib),
        Some(common::jdk_modules().as_path()),
        &settings,
        Some(language.metadata_version()),
    )
    .expect("Krusty compiles under Kotlin 2.5.0");

    let mut krusty_class_entries: Vec<(String, Vec<u8>)> = krusty_classes
        .iter()
        .filter(|(name, _)| !name.starts_with("META-INF/"))
        .cloned()
        .collect();
    krusty_class_entries.sort_by(|a, b| a.0.cmp(&b.0));

    let kotlinc_names: Vec<&str> = kotlinc_classes.iter().map(|(n, _)| n.as_str()).collect();
    let krusty_names: Vec<&str> = krusty_class_entries
        .iter()
        .map(|(n, _)| n.as_str())
        .collect();
    assert_eq!(krusty_names, kotlinc_names, "emitted class inventory");

    for ((name, expected), (_, actual)) in kotlinc_classes.iter().zip(krusty_class_entries.iter()) {
        assert_eq!(
            actual,
            expected,
            "class `{name}` bytecode diverged (kotlinc {} vs krusty {})",
            expected.len(),
            actual.len()
        );
    }

    let kotlinc_result = common::run_box(
        &[],
        "ContextualSplicedLambdaCastKt",
        &[kotlinc_out, stdlib.clone(), common::jdk_modules()],
    )
    .expect("run kotlinc box");
    let krusty_result =
        common::run_box(&krusty_classes, "ContextualSplicedLambdaCastKt", &[stdlib])
            .expect("run krusty box");
    let _ = std::fs::remove_dir_all(work);

    assert_eq!(kotlinc_result, "OK");
    assert_eq!(krusty_result, "OK");
}

#[test]
fn run_catching_failure_is_not_cast_to_lambda_return_type() {
    let source = r#"
fun alwaysTrue(): Boolean = true

fun box(): String {
    val r1 = runCatching {
        if (alwaysTrue()) error("boom1")
    }
    val r2 = runCatching {
        if (alwaysTrue()) error("boom2")
        "ok"
    }
    if (r1.exceptionOrNull()?.message != "boom1") return "FAIL 1: $r1"
    if (r2.exceptionOrNull()?.message != "boom2") return "FAIL 2: $r2"
    return "OK"
}
"#;
    common::expect_box_same_as_kotlinc(source, "RunCatchingFailureCast");
}

fn collect_class_files(root: &Path, dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("read class output directory") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            out.extend(collect_class_files(root, &path));
        } else if path.extension().and_then(|e| e.to_str()) == Some("class") {
            let rel = path
                .strip_prefix(root)
                .expect("relative class path")
                .with_extension("")
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = std::fs::read(&path).expect("read class bytes");
            out.push((rel, bytes));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
