//! `@kotlin.NumericClass` classes (KT-87284), from Kotlin 2.5: an `expect` class whose annotation
//! names the builtin integer types it actualizes converts to and from them where a value meets an
//! expected type. The common fragment types the class as its own, so what it accepts and rejects is
//! kotlinc's, diagnostic for diagnostic.

use std::path::PathBuf;

use krusty::kotlin_version::KotlinVersion;

use super::common;

const ANNOTATIONS: &str = "package kotlin\n\
    import kotlin.reflect.KClass\n\
    @Target(AnnotationTarget.CLASS)\n\
    @Retention(AnnotationRetention.SOURCE)\n\
    annotation class NumericClass(vararg val actualizations: KClass<*>)\n";

const PLATFORM: &str = "actual typealias NSInteger = Long\n\
    actual fun getNSInteger(): NSInteger = 10L\n\
    actual typealias SizeT = Int\n\
    actual fun getSize(): SizeT = 20\n";

/// The common declarations every program shares: a `Long`-backed and an `Int`-backed class.
const DECLARATIONS: &str = "@kotlin.NumericClass(Long::class)\n\
    expect class NSInteger {\n\
        fun toLong(): Long\n\
    }\n\
    expect fun getNSInteger(): NSInteger\n\
    @kotlin.NumericClass(Int::class)\n\
    expect class SizeT {\n\
        fun toInt(): Int\n\
        fun toLong(): Long\n\
    }\n\
    expect fun getSize(): SizeT\n";

/// What one compiler says about the three-fragment program: its exit code and diagnostics.
fn compile(common_body: &str, krusty: bool) -> (i32, String) {
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let path = |name: &str| -> PathBuf { work.join(name) };
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let common_source = format!("{DECLARATIONS}{common_body}");
    for (name, source) in [
        ("Annotations.kt", ANNOTATIONS),
        ("Common.kt", common_source.as_str()),
        ("Platform.kt", PLATFORM),
    ] {
        std::fs::write(path(name), source).expect("write a source");
    }
    let arguments = vec![
        "-Xmulti-platform".to_string(),
        "-Xexpect-actual-classes".to_string(),
        "-Xallow-kotlin-package".to_string(),
        "-Xfragments=common,jvm".to_string(),
        format!("-Xfragment-sources=common:{}", text(path("Annotations.kt"))),
        format!("-Xfragment-sources=common:{}", text(path("Common.kt"))),
        format!("-Xfragment-sources=jvm:{}", text(path("Platform.kt"))),
        "-Xfragment-refines=jvm:common".to_string(),
        "-d".to_string(),
        text(path("out")),
        text(path("Annotations.kt")),
        text(path("Common.kt")),
        text(path("Platform.kt")),
    ];
    let result = if krusty {
        let output = std::process::Command::new(common::krusty_binary())
            .args(&arguments)
            .output()
            .expect("run krusty");
        (
            output.status.code().expect("krusty exited"),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    } else {
        common::kotlinc_compile(&arguments).expect("the reference kotlinc is available")
    };
    let _ = std::fs::remove_dir_all(work);
    // The scratch directory differs between the two runs; the diagnostics' positions do not.
    (result.0, without_scratch_directory(&result.1))
}

/// `text` with each `target/scratch/<process>/<run>/` prefix removed.
fn without_scratch_directory(text: &str) -> String {
    let marker = "target/scratch/";
    let absolute = format!(
        "{}/",
        std::env::current_dir()
            .expect("the working directory")
            .display()
    );
    let text = text.replace(&absolute, "");
    let mut rest = text.as_str();
    let mut out = String::new();
    while let Some(start) = rest.find(marker) {
        out.push_str(&rest[..start]);
        let mut tail = &rest[start + marker.len()..];
        for _ in 0..2 {
            let digits = tail
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(tail.len());
            tail = tail[digits..].strip_prefix('/').unwrap_or(&tail[digits..]);
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// Both compilers over `common_body`, which must be accepted (`code == 0`) or rejected alike.
fn assert_as_kotlinc(common_body: &str) -> (i32, String) {
    let kotlinc = compile(common_body, false);
    let krusty = compile(common_body, true);
    assert_eq!(
        krusty, kotlinc,
        "krusty against kotlinc for:\n{common_body}"
    );
    kotlinc
}

/// A class converts to the builtin integer it actualizes, as an argument, an initializer, an
/// assigned value and a result. It picks the overload whose receiver its actualization fits.
#[test]
fn a_numeric_class_converts_to_the_integers_its_actualization_fits_into() {
    let body = "fun acceptLong(value: Long) {}\n\
         fun acceptInt(value: Int) {}\n\
         fun Long.over() = 1\n\
         fun Int.over() = 2\n\
         fun Long.widen() = this + 1L\n\
         fun f(x: NSInteger): Int = 1\n\
         fun f(x: String): Int = 2\n\
         fun g(x: NSInteger): Int = 1\n\
         fun g(x: Double): Int = 2\n\
         fun h(x: NSInteger): Int = 1\n\
         fun h(x: Int): Int = 2\n\
         fun s(x: SizeT): Int = 1\n\
         fun s(x: Long): Int = 2\n\
         fun specificity(n: Nothing): Int = f(n) + g(n) + h(n) + s(n)\n\
         class Holder(var longProp: Long)\n\
         var topLevelLong: Long = 0L\n\
         fun sameBranch(flag: Boolean): Long = if (flag) getSize() else getSize()\n\
         fun use(): Long {\n\
             acceptLong(getNSInteger())\n\
             acceptInt(getSize())\n\
             var long: Long = getNSInteger()\n\
             long = getNSInteger()\n\
             val holder = Holder(0L)\n\
             holder.longProp = getSize()\n\
             topLevelLong = getSize()\n\
             val widened: Long = getSize()\n\
             val size: Int = getSize()\n\
             if (size != 20 || widened != 20L || holder.longProp != 20L || topLevelLong != 20L || sameBranch(true) != 20L || getNSInteger().over() != 1 || getSize().widen() != 21L) return 0L\n\
             return getNSInteger()\n\
         }\n\
         object Box { var longProp: Long = 0L }\n\
         fun box(): String {\n\
             Box.longProp = getSize()\n\
             if (Box.longProp != 20L) return \"unexpected object: ${Box.longProp}\"\n\
             val answer = use()\n\
             return if (answer == 10L) \"OK\" else \"unexpected use: $answer\"\n\
         }\n";
    let (code, _) = assert_as_kotlinc(body);
    let release = krusty::kotlin_version::environment_release();
    let expected = if release < KotlinVersion::V2_5_0 {
        1
    } else {
        0
    };
    assert_eq!(code, expected);

    // Check the stable conversion through the compiler even when the CI matrix has only 2.4.21.
    let classes: Vec<(String, Vec<u8>)> = compile_2_5_0(body)
        .expect("Kotlin 2.5.0 accepts the checked conversions and overload selection")
        .into_iter()
        .filter_map(|(name, bytes)| {
            name.strip_suffix(".class")
                .map(|internal| (internal.to_owned(), bytes))
        })
        .collect();
    let libs = common::kotlinc_server::kotlinc_lib_for_release("2.5.0")
        .expect("pinned Kotlin 2.5.0 compiler");
    let answer = common::run_box(&classes, "CommonKt", &[libs.join("kotlin-stdlib.jar")])
        .expect("run compiled 2.5.0 NumericClass box");
    assert_eq!(answer, "OK");
}

fn compile_2_5_0(common_body: &str) -> Result<Vec<(String, Vec<u8>)>, Vec<String>> {
    use krusty::language_settings::LanguageSettings;
    use krusty::language_version::LanguageVersion;
    use krusty::source::{SourceFragment, SourceInput};

    let common_fragment = SourceFragment::new(0, []);
    let jvm_fragment = SourceFragment::new(1, [0]);
    let common_source = format!("{DECLARATIONS}{common_body}");
    let names = ["Annotations.kt", "Common.kt", "Platform.kt"];
    let contents = [ANNOTATIONS, common_source.as_str(), PLATFORM];
    let sources = [
        SourceInput::kotlin(contents[0])
            .with_file_stem("Annotations")
            .common()
            .with_fragment(common_fragment),
        SourceInput::kotlin(contents[1])
            .with_file_stem("Common")
            .common()
            .with_fragment(common_fragment),
        SourceInput::kotlin(contents[2])
            .with_file_stem("Platform")
            .with_fragment(jvm_fragment),
    ];
    let stems = ["Annotations", "Common", "Platform"].map(str::to_owned);
    let mut settings =
        LanguageSettings::for_release(KotlinVersion::V2_5_0, LanguageVersion::V2_5, None, &[])
            .expect("stable Kotlin 2.5.0 settings");
    settings.features.enable("MultiPlatformProjects");
    let libs = common::kotlinc_server::kotlinc_lib_for_release("2.5.0")
        .expect("pinned Kotlin 2.5.0 compiler");
    let mut diags = krusty::diag::DiagSink::new();
    let jdk = common::jdk_modules();
    let mut classes = Vec::new();
    common::on_compiler_thread(|| {
        let cp = common::cached_classpath(&[libs.join("kotlin-stdlib.jar")], Some(jdk.as_path()));
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(cp.clone())
                .expect("JVM provider initialization")
                .with_api_version(settings.api_version),
        );
        let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
            &sources,
            common::with_native_plugins(
                krusty::compilation_target::CompilationTarget::Jvm,
                platform,
            ),
            &krusty::features::Session::from(settings.features.clone()),
            |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
            &mut diags,
        );
        let backend = krusty_jvm::JvmBackend::new(cp)
            .with_annotations_in_metadata(settings.features.has("AnnotationsInMetadata"))
            .with_pre_release_metadata(settings.features.is_pre_release());
        classes = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    });
    if diags.has_errors() {
        let rendered = diags
            .diags
            .iter()
            .map(|diagnostic| {
                let name = names[diagnostic.file as usize];
                let source = contents[diagnostic.file as usize];
                let (line, column) = krusty::diag::line_col(source, diagnostic.span.lo);
                let severity = match diagnostic.severity {
                    krusty::diag::Severity::Error => "error",
                    krusty::diag::Severity::Warning => "warning",
                };
                format!(
                    "{name}:{line}:{column}: {severity}: {}",
                    diagnostic.message(krusty::diag::DiagnosticNames::Hidden)
                )
            })
            .collect();
        Err(rendered)
    } else {
        Ok(classes)
    }
}

/// The conversion never narrows: each of these is kotlinc's mismatch.
#[test]
fn a_numeric_class_does_not_convert_to_a_narrower_integer() {
    let (code, stderr) = assert_as_kotlinc(
        "fun acceptInt(value: Int) {}\n\
         fun acceptShort(value: Short) {}\n\
         fun use() {\n\
             acceptInt(getNSInteger())\n\
             acceptShort(getSize())\n\
         }\n",
    );
    assert_eq!(code, 1, "{stderr}");
}

/// Mixed `if` branches do not individually convert to `@NumericClass` or its target type.
#[test]
fn mixed_if_branches_are_rejected_without_individual_conversion() {
    let body = "fun branchToLong(flag: Boolean): Long = if (flag) getSize() else 1L\n\
         fun intPlusToClass(flag: Boolean): NSInteger = if (flag) 1 + 2 else getNSInteger()\n\
         fun literalToClass(flag: Boolean): NSInteger = if (flag) 7 else getNSInteger()\n";
    let (code, stderr) = assert_as_kotlinc(body);
    assert_eq!(code, 1, "{stderr}");

    let errors = compile_2_5_0(body)
        .expect_err("Kotlin 2.5.0 rejects mixed-branch NumericClass conversions");
    assert_eq!(
        errors,
        vec![
            "Common.kt:12:41: error: return type mismatch: expected 'Long', actual 'Any'.",
            "Common.kt:13:48: error: return type mismatch: expected 'NSInteger', actual 'Any'.",
            "Common.kt:14:48: error: return type mismatch: expected 'NSInteger', actual 'Any'.",
        ]
    );
}

/// Reverse conversion needs the Native cinterop conversion intrinsics after checking.
#[test]
fn native_numeric_class_conversions_and_overload_ranking_match_kotlinc() {
    let Some(root) = crate::reference_recording_support::kotlin_native_root() else {
        return;
    };
    let work = common::scratch_dir().expect("allocate Native conversion fixture");
    let source = format!(
        "{DECLARATIONS}\n\
         fun fromInt(value: Int): NSInteger = value\n\
         fun fromLong(value: Long): NSInteger = value\n\
         fun fromLiteral(): NSInteger = 7\n\
         fun fromSum(): NSInteger = 1 + 2\n\
         fun fromNeg(): NSInteger = -7\n\
         class BuiltinChoice\n\
         class NumericChoice\n\
         fun exact(value: Int): BuiltinChoice = BuiltinChoice()\n\
         fun exact(value: NSInteger): NumericChoice = NumericChoice()\n\
         fun exactInt(value: Int): BuiltinChoice = exact(value)\n\
         fun specific(value: Long): BuiltinChoice = BuiltinChoice()\n\
         fun specific(value: SizeT): NumericChoice = NumericChoice()\n\
         fun preferLiteral(): BuiltinChoice = specific(42)\n\
         fun preferClass(value: SizeT): NumericChoice = specific(value)\n\
         fun equalFit(value: Nothing): NumericChoice = specific(value)\n"
    );
    let platform_source = format!(
        "{PLATFORM}\n\
         fun main() {{\n\
             check(fromInt(7) == 7L)\n\
             check(fromLong(8L) == 8L)\n\
             check(fromLiteral() == 7L)\n\
             check(fromSum() == 3L)\n\
             check(fromNeg() == -7L)\n\
             println(\"OK\")\n\
         }}\n"
    );
    let [annotations, common, platform] = common::write_fixture_sources(
        &work,
        &[
            ("Annotations.kt", ANNOTATIONS),
            ("Common.kt", &source),
            ("Platform.kt", &platform_source),
        ],
    )
    .try_into()
    .expect("three fragment files");
    let arguments = [
        "-Xmulti-platform".into(),
        "-Xexpect-actual-classes".into(),
        "-Xallow-kotlin-package".into(),
        "-Xfragments=common,native".into(),
        format!("-Xfragment-sources=common:{}", annotations.display()).into(),
        format!("-Xfragment-sources=common:{}", common.display()).into(),
        format!("-Xfragment-sources=native:{}", platform.display()).into(),
        "-Xfragment-refines=native:common".into(),
        annotations.into_os_string(),
        common.into_os_string(),
        platform.into_os_string(),
    ];
    let mut reference_args =
        crate::reference_recording_support::kotlin_native_program_arguments(&root);
    reference_args.extend(arguments.iter().cloned());
    reference_args.extend(["-o".into(), work.join("reference").into_os_string()]);
    let reference = common::kotlin_native_server::kotlinc_native(&root, &reference_args);
    let expected = if krusty::kotlin_version::environment_release() < KotlinVersion::V2_5_0 {
        1
    } else {
        0
    };
    assert_eq!(reference.status, expected, "{}", reference.stderr);
    let output = std::process::Command::new(common::krusty_binary())
        .arg("kotlinc-native")
        .args(&arguments)
        .arg("-o")
        .arg(work.join("compiler"))
        .output()
        .expect("run krusty kotlinc-native");
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(reference.status),
        "{diagnostics}"
    );
    assert_eq!(
        common::reference_error_blocks_from(&diagnostics),
        common::reference_error_blocks_from(&reference.stderr)
    );
    if expected == 0 {
        let run = |program: &str| {
            let path = work.join(format!("{program}.kexe"));
            let output = common::run_freshly_written(&mut std::process::Command::new(path))
                .expect("run independently linked conversion program");
            assert!(output.status.success(), "{output:?}");
            output.stdout
        };
        let reference_answer = run("reference");
        assert_eq!(reference_answer, b"OK\n");
        assert_eq!(run("compiler"), reference_answer);
    }
    std::fs::remove_dir_all(&work).expect("remove the Native conversion fixture");
}
