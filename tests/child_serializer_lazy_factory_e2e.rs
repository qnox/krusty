//! A cached element serializer is built on FIRST USE, behind its own factory.
//!
//! The point of the `$childSerializers` cache is deferral: a slot holds a `Lazy` over a factory,
//! not an already-built serializer. Building each serializer eagerly and wrapping it with
//! `LazyKt.lazyOf` produces the same values while defeating the deferral the cache exists for, and
//! emits neither the factory nor the `LazyThreadSafetyMode.PUBLICATION` argument kotlinc does:
//!
//! ```text
//! kotlinc: getstatic PUBLICATION; invokedynamic invoke()Function0; invokestatic LazyKt.lazy(…)
//! krusty : <serializer built here>;                                invokestatic LazyKt.lazyOf(…)
//! ```
//!
//! The factory is a private static synthetic bound as a `Function0` through `LambdaMetafactory`,
//! which is what an `IrExpr::Lambda` over that function already compiles to — so this needs no new
//! emitter machinery.

use super::common;
use super::common::compare_with_kotlinc_plugin;
use super::serialization_companion_byte_parity_e2e::{gradle_module_jar, plugin_and_runtime};

const SRC: &str = "import kotlinx.serialization.Serializable\n\
                   @Serializable\n\
                   data class Item(val id: Int)\n\
                   @Serializable\n\
                   data class Holder(val count: Int, val items: List<Item>)\n";

#[test]
fn a_cached_serializer_is_built_behind_a_factory() {
    let (plugin, cp) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let extra = vec![format!("-Xplugin={}", plugin.display())];
    let built =
        compare_with_kotlinc_plugin("ChildSerializerFactory", SRC, "Holder", &cp, "25", &extra)
            .expect("the reference compiler and javap must be available to this regression");
    for (who, text) in [("kotlinc", &built.reference), ("krusty", &built.krusty)] {
        assert!(
            text.contains("_childSerializers$_anonymous_"),
            "{who} must emit the factory:\n{text}"
        );
        assert!(
            text.contains("LazyThreadSafetyMode.PUBLICATION"),
            "{who} must bind the slot with PUBLICATION:\n{text}"
        );
        assert!(
            !text.contains("lazyOf"),
            "{who} must not build the serializer eagerly:\n{text}"
        );
    }
}

/// The cache must still hand back the RIGHT serializer for each slot — a deferral that resolved to
/// the wrong element would compile and then round-trip incorrectly.
#[test]
fn a_lazily_cached_serializer_still_round_trips() {
    const BOX: &str = "import kotlinx.serialization.Serializable\n\
        import kotlinx.serialization.json.Json\n\
        @Serializable\n\
        data class Item(val id: Int)\n\
        @Serializable\n\
        data class Holder(val count: Int, val items: List<Item>)\n\
        fun box(): String {\n\
        \x20   val text = Json.encodeToString(Holder.serializer(), Holder(2, listOf(Item(7))))\n\
        \x20   val back = Json.decodeFromString(Holder.serializer(), text)\n\
        \x20   return if (back == Holder(2, listOf(Item(7)))) \"OK\" else \"FAIL: \" + text\n\
        }\n";
    let Some(json) = gradle_module_jar("org.jetbrains.kotlinx", "kotlinx-serialization-json-jvm")
    else {
        eprintln!("skipping: kotlinx-serialization-json is not in the gradle cache");
        return;
    };
    let (_, mut cp) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    cp.push(json);
    let jdk = common::jdk_modules();
    cp.push(jdk.clone());
    assert_eq!(
        common::compile_and_run_box(BOX, "Main", &cp, Some(jdk.as_path()))
            .expect("the lazily cached serializer must compile and run"),
        "OK"
    );
}

fn compile_with_class_lambdas(
    src: &str,
    stem: &str,
    cp_jars: &[std::path::PathBuf],
) -> Vec<(String, Vec<u8>)> {
    use krusty::diag::DiagSink;
    use krusty::features::{LangFeatures, Session};
    use krusty::source::SourceInput;
    use krusty_jvm::ir_emit::{LambdaMode, LambdaModes};

    let jdk = common::jdk_modules();
    let mut diagnostics = DiagSink::new();
    let stems = vec![stem.to_string()];
    let inputs = vec![SourceInput::kotlin(src).with_file_stem(stem)];
    let outputs = common::on_compiler_thread(|| {
        let classpath = common::cached_classpath(cp_jars, Some(jdk.as_path()));
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(classpath.clone())
                .expect("JVM provider initialization"),
        );
        let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
            &inputs,
            common::with_native_plugins(
                krusty::compilation_target::CompilationTarget::Jvm,
                platform,
            ),
            &Session::new(LangFeatures::from_environment(), "main"),
            |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
            &mut diagnostics,
        );
        let backend = krusty_jvm::JvmBackend::new(classpath).with_lambda_modes(LambdaModes {
            lambdas: LambdaMode::Class,
            ..LambdaModes::default()
        });
        krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diagnostics)
    });
    assert!(
        !diagnostics.has_errors(),
        "krusty rejected -Xlambdas=class serialization fixture:\n{}",
        diagnostics.render(&format!("{stem}.kt"), src)
    );
    outputs
        .into_iter()
        .map(|(path, bytes)| {
            (
                path.strip_suffix(".class").unwrap_or(&path).to_string(),
                bytes,
            )
        })
        .collect()
}

#[test]
fn class_lambdas_realize_serialization_lazy_factories() {
    const CLASS_SRC: &str = "import kotlinx.serialization.Serializable\n\
        @Serializable\n\
        data class Item(val id: Int)\n\
        @Serializable\n\
        data class Holder(val count: Int, val items: List<Item>, val tags: Set<String>)\n\
        @Serializable\n\
        data class NamedHolder(val items: List<Item>) {\n\
        \x20   companion object Custom\n\
        }\n\
        @Serializable\n\
        object Solo\n\
        @Serializable\n\
        enum class Color { RED, BLUE }\n\
        @Serializable\n\
        sealed class Base {\n\
        \x20   @Serializable\n\
        \x20   data class Sub(val xs: List<Int>) : Base()\n\
        }\n";

    let (plugin, cp) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let classes = compile_with_class_lambdas(CLASS_SRC, "ClassSerialization", &cp);
    let class_names: std::collections::BTreeSet<&str> =
        classes.iter().map(|(name, _)| name.as_str()).collect();
    let expected_lambda_classes = [
        "Holder$Companion$$childSerializers$1",
        "Holder$Companion$$childSerializers$2",
        "NamedHolder$Custom$$childSerializers$1",
        "Solo$1",
        "Color$Companion$1",
        "Base$Companion$1",
        "Base$Sub$Companion$$childSerializers$1",
    ];
    for expected in expected_lambda_classes {
        assert!(
            class_names.contains(expected),
            "missing realized serialization lambda class {expected} in {class_names:?}"
        );
    }

    let work = common::scratch_dir().expect("allocate serialization class-lambda fixture");
    let source = work.join("ClassSerialization.kt");
    let ref_dir = work.join("ref");
    let krusty_dir = work.join("out");
    std::fs::create_dir_all(&ref_dir).expect("create ref dir");
    std::fs::create_dir_all(&krusty_dir).expect("create krusty dir");
    std::fs::write(&source, CLASS_SRC).expect("write source");
    for (name, bytes) in &classes {
        let path = krusty_dir.join(format!("{name}.class"));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create krusty parent dir");
        }
        std::fs::write(path, bytes).expect("write krusty class");
    }

    let cp_joined = cp
        .iter()
        .map(|jar| jar.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(":");
    let ref_args = vec![
        "-d".to_string(),
        ref_dir.to_string_lossy().into_owned(),
        "-Xlambdas=class".to_string(),
        format!("-Xplugin={}", plugin.display()),
        "-classpath".to_string(),
        cp_joined,
        source.to_string_lossy().into_owned(),
    ];
    let (code, stderr) = common::kotlinc_compile(&ref_args).expect("kotlinc must be available");
    assert_eq!(code, 0, "kotlinc failed: {stderr}");

    for lambda_class in expected_lambda_classes {
        assert!(
            ref_dir.join(format!("{lambda_class}.class")).is_file(),
            "kotlinc did not emit expected class {lambda_class}"
        );
        let extract_attr = |text: &str, prefix: &str| {
            text.lines()
                .find(|line| line.starts_with(prefix))
                .and_then(|line| line.split_once("// "))
                .map(|(_, value)| value.trim().to_string())
        };
        let mut attrs = Vec::new();
        for (who, dir) in [("kotlinc", &ref_dir), ("krusty", &krusty_dir)] {
            let text = common::javap(&["-p", "-v", "-cp", &dir.to_string_lossy(), lambda_class])
                .expect("javap must succeed");
            assert!(
                text.contains("extends kotlin.jvm.internal.Lambda"),
                "{who} {lambda_class} must extend kotlin.jvm.internal.Lambda:\n{text}"
            );
            assert!(
                text.contains("implements kotlin.jvm.functions.Function0"),
                "{who} {lambda_class} must implement Function0:\n{text}"
            );
            assert!(
                text.contains("INSTANCE"),
                "{who} {lambda_class} must define singleton INSTANCE:\n{text}"
            );
            let enclosing = extract_attr(&text, "EnclosingMethod:")
                .unwrap_or_else(|| panic!("{who} {lambda_class} missing EnclosingMethod:\n{text}"));
            let signature = extract_attr(&text, "Signature:")
                .unwrap_or_else(|| panic!("{who} {lambda_class} missing class Signature:\n{text}"));
            attrs.push((enclosing, signature));
        }
        assert_eq!(
            attrs[1], attrs[0],
            "{lambda_class} (EnclosingMethod, Signature) mismatch: krusty vs kotlinc"
        );
    }

    for owner in ["Holder", "NamedHolder", "Solo", "Color", "Base", "Base$Sub"] {
        for (who, dir) in [("kotlinc", &ref_dir), ("krusty", &krusty_dir)] {
            let text = common::javap(&["-p", "-c", "-cp", &dir.to_string_lossy(), owner])
                .expect("javap must succeed");
            assert!(
                !text.contains("_childSerializers$_anonymous_")
                    && !text.contains("_init_$_anonymous_"),
                "{who} {owner} must not keep indy factory methods under -Xlambdas=class:\n{text}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn class_lambdas_cached_serializers_round_trip_at_runtime() {
    const BOX: &str = "import kotlinx.serialization.Serializable\n\
        import kotlinx.serialization.json.Json\n\
        @Serializable\n\
        data class Item(val id: Int)\n\
        @Serializable\n\
        data class Holder(val count: Int, val items: List<Item>, val tags: Set<String>)\n\
        @Serializable\n\
        object Solo\n\
        @Serializable\n\
        enum class Color { RED, BLUE }\n\
        @Serializable\n\
        sealed class Base {\n\
        \x20   @Serializable\n\
        \x20   data class Sub(val xs: List<Int>) : Base()\n\
        }\n\
        fun box(): String {\n\
        \x20   val h = Holder(2, listOf(Item(7)), setOf(\"a\"))\n\
        \x20   val b: Base = Base.Sub(listOf(3, 4))\n\
        \x20   val hBack = Json.decodeFromString(Holder.serializer(), Json.encodeToString(Holder.serializer(), h))\n\
        \x20   val sBack = Json.decodeFromString(Solo.serializer(), Json.encodeToString(Solo.serializer(), Solo))\n\
        \x20   val cBack = Json.decodeFromString(Color.serializer(), Json.encodeToString(Color.serializer(), Color.BLUE))\n\
        \x20   val bBack = Json.decodeFromString(Base.serializer(), Json.encodeToString(Base.serializer(), b))\n\
        \x20   return if (hBack == h && sBack === Solo && cBack == Color.BLUE && bBack == b) \"OK\" else \"FAIL\"\n\
        }\n";
    let Some(json) = gradle_module_jar("org.jetbrains.kotlinx", "kotlinx-serialization-json-jvm")
    else {
        eprintln!("skipping: kotlinx-serialization-json is not in the gradle cache");
        return;
    };
    let (_, mut cp) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    cp.push(json);
    let classes = compile_with_class_lambdas(BOX, "Main", &cp);
    let box_class = common::find_box_class(&classes).expect("box class must be emitted");
    assert_eq!(
        common::run_box(&classes, &box_class, &cp)
            .expect("the class-lambda cached serializer must execute on the JVM"),
        "OK"
    );
}
