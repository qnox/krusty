//! A module's classes as the KLIB backend writes them, read back through the ordinary KLIB reader.
//!
//! The source is analyzed exactly as every Native test analyzes it ([`common::native_analysis`]),
//! compiled with `KlibBackend`, written as a library, and opened with `KlibArchive`. Each fragment
//! is decoded with `parse_package_fragment_checked`, and the test compares the whole decoded class
//! surface, in fragment order, as text. A compiler plugin's declarations are compared byte for
//! byte with the fragment kotlinc-native writes.

use std::fmt::Write as _;

use krusty::diag::DiagSink;
use krusty::klib_writer::backend::KlibBackend;
use krusty::klib::write::KlibPlatform;
use krusty::klib::KlibArchive;
use krusty::metadata::semantic::{parse_package_fragment_checked, KotlinPackage, KotlinType};

use crate::common;
use krusty::features::Session;

#[test]
fn literal_dollar_headers_preserve_the_complete_klib_class_inventory() {
    let source = r#"package header_names
class `Owner$Literal` { class `Child$Name` }
class `Lone$Name`
"#;
    let (messages, packages) = written_packages(&[("Names", source)])
        .expect("KLIB class metadata requires the provisioned Native toolchain");
    assert_eq!(messages, Vec::<String>::new());
    assert_eq!(packages.len(), 1);
    assert_eq!(
        packages[0].class_order,
        [
            "header_names/Owner$Literal",
            "header_names/Owner$Literal.Child$Name",
            "header_names/Lone$Name",
        ]
    );
}

#[test]
fn nested_alias_parameters_follow_the_enclosing_class_in_klib_metadata() {
    let source = r#"// LANGUAGE: +NestedTypeAliases
package aliases

class Outer<OuterFirst, OuterSecond> {
    inner class Inner<Value>(val value: Value)
    typealias Nested<Local> = Outer<Int, String>.Inner<Local>
}

typealias TopLevel<Local> = Outer<Int, String>.Inner<Local>
"#;
    let (messages, packages) = written_packages(&[("Aliases", source)])
        .expect("KLIB class metadata requires the provisioned Native toolchain");
    assert!(messages.is_empty(), "{messages:?}");
    let [package] = packages.as_slice() else {
        panic!("expected one fragment for the alias declarations");
    };
    let [nested] = package.classes["aliases/Outer"].type_aliases.as_slice() else {
        panic!("expected the nested alias in its declaring class");
    };
    let [top_level] = package.type_aliases.as_slice() else {
        panic!("expected the top-level alias in its package");
    };
    assert_eq!(nested.name, "Nested");
    assert_eq!(top_level.name, "TopLevel");
    assert_eq!(nested.expansion.render(), top_level.expansion.render());
    for (alias, expected_id) in [(nested, 2), (top_level, 0)] {
        let [formal] = alias.formals.as_slice() else {
            panic!("expected one type parameter on {}", alias.name);
        };
        assert_eq!(formal.name, "Local");
        assert_eq!(formal.id.0, expected_id);
        let KotlinType::Class { args, .. } = &alias.expansion else {
            panic!("expected {} to expand to its target class", alias.name);
        };
        assert!(args.iter().any(|arg| matches!(
            arg,
            KotlinType::Param { id, .. } if *id == formal.id
        )));
    }
}

const CLASSES: &str = r#"package shapes

annotation class Marker

@Marker
open class Shape(val name: String, var sides: Int = 0) {
    constructor(name: String, a: Int, b: Int) : this(name, a + b)

    open fun area(): Double = 0.0

    fun describe(prefix: String): String = prefix + name

    class Nested(val depth: Int)

    inner class Inner {
        fun owner(): String = name
    }

    companion object {
        const val UNIT: Int = 1
        fun origin(): Shape = Shape("origin")
    }
}

interface Measured {
    val size: Long
    fun measure(scale: Int): Long
}

abstract class Polygon<T : Comparable<T>>(val corners: List<T>) : Shape("polygon"), Measured {
    abstract fun largest(): T
}

enum class Color(val rgb: Int) {
    RED(0xff0000),
    GREEN(0x00ff00);

    fun hex(): String = rgb.toString(16)
}

sealed class Outcome {
    data class Done(val value: Int, @Marker val label: String) : Outcome()
    object Pending : Outcome()
}

object Registry {
    const val LIMIT: Long = 10L
    @Marker var count: Int = 0
}
"#;

/// The library the KLIB backend writes for `sources`, opened through the ordinary reader, with each
/// fragment decoded in the archive's order. `None` when this build has no stdlib to analyze against.
fn written_packages(sources: &[(&str, &str)]) -> Option<(Vec<String>, Vec<KotlinPackage>)> {
    let mut diags = DiagSink::new();
    let (analysis, stems) = common::native_analysis(sources, None, "lib", &mut diags)?;
    let (messages, fragments) = written_fragments(analysis, &stems, diags);
    let packages = fragments
        .iter()
        .map(|bytes| parse_package_fragment_checked(bytes).expect("decode a fragment"))
        .collect();
    Some((messages, packages))
}

/// Write sources analyzed against the actual Native stdlib KLIB, including its selected bodies.
fn written_packages_with_native_stdlib(
    sources: &[(&str, &str)],
    features: &krusty::features::LangFeatures,
) -> Option<(Vec<String>, Vec<KotlinPackage>)> {
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    )?;
    let libraries = krusty::klib_libraries::KlibLibraries::open(&[
        krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
            stdlib,
            krusty::klib_libraries::KlibStdlibSemantics::Native,
        ),
    ])
    .expect("open the Native stdlib KLIB");
    let stems = sources
        .iter()
        .map(|(stem, _)| (*stem).to_string())
        .collect::<Vec<_>>();
    let inputs = sources
        .iter()
        .map(|(stem, source)| krusty::source::SourceInput::kotlin(source).with_file_stem(stem))
        .collect::<Vec<_>>();
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &Session::new(features.clone(), "lib"),
        &mut diags,
    );
    let (messages, fragments) = written_fragments(analysis, &stems, diags);
    let packages = fragments
        .iter()
        .map(|bytes| parse_package_fragment_checked(bytes).expect("decode a fragment"))
        .collect();
    Some((messages, packages))
}

/// The diagnostics of writing `analysis` as a library and, when there are none, the bytes of each
/// package fragment the ordinary reader finds in it, in the archive's order.
fn written_fragments(
    analysis: krusty::frontend::StreamingSourceSetAnalysis,
    stems: &[String],
    mut diags: DiagSink,
) -> (Vec<String>, Vec<Vec<u8>>) {
    let backend = KlibBackend::new(
        KlibPlatform::Native,
        common::lane_klib_stamp(krusty::language_version::LanguageVersion::V2_4),
    );
    let entries = krusty::compiler::emit_analyzed(analysis, stems, &backend, &mut diags);
    let messages = diags
        .diags
        .iter()
        .map(|diagnostic| diagnostic.msg.clone())
        .collect::<Vec<_>>();
    if !messages.is_empty() {
        return (messages, Vec::new());
    }
    let root = common::scratch_dir().expect("allocate an independent written KLIB directory");
    for (entry, bytes) in &entries {
        let path = root.join(entry);
        std::fs::create_dir_all(path.parent().expect("an entry has a directory"))
            .expect("create the entry's directory");
        std::fs::write(&path, bytes).expect("write the entry");
    }
    let archive = KlibArchive::open(&root).expect("open the written library");
    let fragments = archive
        .package_fragments()
        .iter()
        .map(|fragment| {
            archive
                .read(&fragment.entry)
                .expect("read a fragment")
                .to_vec()
        })
        .collect();
    std::fs::remove_dir_all(&root).expect("remove the library");
    (Vec::new(), fragments)
}

/// The pinned official Native compiler must be able to consume Krusty's prepared-inline IR, not
/// merely Krusty's own decoder. This crosses the producer boundary in the direction that catches
/// nonstandard table layouts, missing file provenance, incomplete type-parameter records, and the
/// private annotated IR copy an `@InlineOnly` public metadata declaration requires.
#[test]
fn kotlinc_native_consumes_a_krusty_reified_inline_body() {
    if kotlin_native_root().is_none() {
        return;
    }
    let library_source = "package fixture\n@Suppress(\"INVISIBLE_REFERENCE\", \"INVISIBLE_MEMBER\")\n@kotlin.internal.InlineOnly\ninline fun <reified T> probe(value: Any? = null): Boolean = value is T\n";
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    )
    .expect("the Native KLIB producer test has a stdlib");
    let libraries = krusty::klib_libraries::KlibLibraries::open(&[
        krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
            stdlib,
            krusty::klib_libraries::KlibStdlibSemantics::Native,
        ),
    ])
    .expect("open the Native stdlib KLIB");
    let inputs = [krusty::source::SourceInput::kotlin(library_source).with_file_stem("Probe")];
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &Session::new(
            krusty::features::LangFeatures::from_source_in_environment(library_source),
            "probe",
        ),
        &mut diags,
    );
    let stems = ["Probe".to_owned()];
    let backend = KlibBackend::new(
        KlibPlatform::Native,
        common::lane_klib_stamp(krusty::language_version::LanguageVersion::V2_4),
    )
    .with_native_target(krusty_native::NativeTarget::new(
        krusty_native::Arch::X86_64,
        krusty_native::Os::Linux,
    ))
    .expect("the official consumer fixture targets Kotlin/Native linux_x64");
    let entries = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    for component in [
        "default/ir/files.knf",
        "default/ir_inlinable_functions/files.knf",
    ] {
        assert!(
            entries.iter().any(|(path, _)| path == component),
            "the supported reified inline body emits {component}"
        );
    }

    let work = common::scratch_dir()
        .expect("allocate the official KLIB consumer directory")
        .join("krusty-inline-ir-official-consumer");
    let _ = std::fs::remove_dir_all(&work);
    let library = work.join("probe");
    for (entry, bytes) in entries {
        let path = library.join(entry);
        std::fs::create_dir_all(path.parent().expect("KLIB entry has a parent"))
            .expect("create KLIB entry directory");
        std::fs::write(path, bytes).expect("write KLIB entry");
    }
    let stdout = common::kotlinc_native_program_against(
        &[&library],
        "import fixture.probe\nfun box() = if (probe<String>(\"OK\") && !probe<String>()) \"OK\" else \"fail\"\nfun main() { print(box()) }\n",
    );
    assert_eq!(stdout, "OK");
    std::fs::remove_dir_all(work).expect("remove the official consumer directory");
}

/// The reverse boundary uses a real kotlinc-produced prepared component and proves common
/// lowering consumes its declaration-owned body. Merely resolving the metadata declaration would
/// leave the external call in place and would not set `external_inline_expansions`.
#[test]
fn krusty_consumes_a_kotlinc_native_reified_inline_body() {
    let Some((diagnostics, expanded)) = official_inline_expansions(
        "official-inline-ir-krusty-consumer",
        "package fixture\ninline fun <reified T> probe(value: Any? = null): Boolean = value is T\n",
        "import fixture.probe\nfun box() = probe<String>(\"OK\") && !probe<String>()\n",
    ) else {
        return;
    };
    assert_eq!(diagnostics, Vec::<String>::new());
    assert_eq!(
        expanded, 2,
        "both official prepared IR calls must retain external-inline provenance"
    );
}

/// An inline member of a generic class, called through subclasses that apply the class's type
/// parameter at different depths, binds the declaring class's parameter from the checked call:
/// each call expands from the prepared copy instead of failing the file.
#[test]
fn inherited_generic_class_inline_members_expand_through_subclass_receivers() {
    let modules = krusty::conformance::split_modules(include_str!(
        "box_regressions/multimodule/multimoduleInheritedGenericInlineMembers.kt"
    ))
    .expect("the shared regression is a two-module graph");
    let [producer, consumer] = modules.as_slice() else {
        panic!("the shared regression has exactly a library and a consumer module");
    };
    assert_eq!(consumer.deps, std::slice::from_ref(&producer.name));
    let [(_, producer_source)] = producer.files.as_slice() else {
        panic!("the library module is one Kotlin file");
    };
    let [(_, consumer_source)] = consumer.files.as_slice() else {
        panic!("the consumer module is one Kotlin file");
    };
    let Some((diagnostics, expanded)) = official_inline_expansions(
        "official-inherited-generic-inline-member",
        producer_source,
        consumer_source,
    ) else {
        return;
    };
    assert_eq!(diagnostics, Vec::<String>::new());
    assert_eq!(
        expanded, 4,
        "every inherited member call expands from its prepared copy"
    );
}

/// Compile `producer` with the pinned kotlinc-native as a library, lower `consumer` against it
/// and the Native stdlib, and answer the emitted diagnostics and the number of external inline
/// expansions. `None` without a provisioned Native toolchain.
fn official_inline_expansions(
    work_name: &str,
    producer: &str,
    consumer: &str,
) -> Option<(Vec<String>, usize)> {
    let native_root = kotlin_native_root()?;
    let work = common::scratch_dir()
        .expect("allocate the official KLIB producer directory")
        .join(work_name);
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create official KLIB producer directory");
    let producer_file = work.join("Producer.kt");
    std::fs::write(&producer_file, producer).expect("write official producer source");
    let library = work.join("producer");
    let output = std::process::Command::new(native_root.join("bin/kotlinc-native"))
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&library)
        .arg(&producer_file)
        .output()
        .expect("launch the pinned kotlinc-native producer");
    assert!(
        output.status.success(),
        "kotlinc-native rejected the prepared-inline fixture (status {}):\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    )
    .expect("the Native KLIB consumer test has a stdlib");
    let libraries = krusty::klib_libraries::KlibLibraries::open(&[
        krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
            stdlib,
            krusty::klib_libraries::KlibStdlibSemantics::Native,
        ),
        krusty::klib_libraries::KlibLibraryInput::dependency(library),
    ])
    .expect("open the official producer and Native stdlib");
    let source = krusty::source::SourceInput::kotlin(consumer).with_file_stem("Consumer");
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &[source],
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &Session::from(krusty::features::LangFeatures::from_environment()),
        &mut diags,
    );

    struct ExpansionProbe(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl krusty::compiler::Backend for ExpansionProbe {
        type State = ();

        fn compilation_target(&self) -> krusty::compilation_target::CompilationTarget {
            krusty::compilation_target::CompilationTarget::Native
        }

        fn lower_ir_file(
            &self,
            file: krusty::compiler::CheckedIrFile<'_>,
            _state: &mut Self::State,
            _diags: &mut DiagSink,
        ) -> Vec<krusty::compiler::Artifact> {
            for expansion in &file.ir.external_inline_expansions {
                assert!(file.ir.inline_regions.contains(expansion));
            }
            self.0.fetch_add(
                file.ir.external_inline_expansions.len(),
                std::sync::atomic::Ordering::Relaxed,
            );
            Vec::new()
        }

        fn finalize(
            &self,
            _state: Self::State,
            _module_name: &str,
        ) -> Vec<krusty::compiler::Artifact> {
            Vec::new()
        }
    }

    let expanded = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stems = ["Consumer".to_owned()];
    let artifacts = krusty::compiler::emit_analyzed(
        analysis,
        &stems,
        &ExpansionProbe(expanded.clone()),
        &mut diags,
    );
    assert!(artifacts.is_empty());
    let diagnostics = diags
        .diags
        .iter()
        .map(|diagnostic| diagnostic.msg.clone())
        .collect();
    std::fs::remove_dir_all(work).expect("remove the official producer directory");
    Some((
        diagnostics,
        expanded.load(std::sync::atomic::Ordering::Relaxed),
    ))
}

/// A decoded type as Kotlin spells it, with the internal (`/`-separated) class name.
fn render(ty: &KotlinType) -> String {
    match ty {
        KotlinType::Class {
            internal,
            args,
            nullable,
            ..
        } => {
            let mut out = internal.clone();
            if !args.is_empty() {
                out.push('<');
                out.push_str(&types(args));
                out.push('>');
            }
            if *nullable {
                out.push('?');
            }
            out
        }
        // A reference names the declaration it binds to by identity, not only by spelling.
        KotlinType::Param {
            name, id, nullable, ..
        } => {
            format!("{name}#{}{}", id.0, if *nullable { "?" } else { "" })
        }
        KotlinType::Dynamic => ty.render(),
        KotlinType::InProjection(inner) => format!("in {}", render(inner)),
        KotlinType::OutProjection(inner) => format!("out {}", render(inner)),
        KotlinType::Star => "*".to_string(),
    }
}

fn types(tys: &[KotlinType]) -> String {
    tys.iter().map(render).collect::<Vec<_>>().join(", ")
}

/// Every class of `package` in fragment order, one declaration per line.
fn surface(package: &KotlinPackage) -> String {
    let mut out = String::new();
    for name in &package.class_order {
        let class = &package.classes[name];
        writeln!(
            out,
            "class {name} {:?} {:?} {:?} nested={} : {}",
            class.kind,
            class.modality,
            class.visibility,
            class.is_nested,
            types(&class.supertype_tys)
        )
        .unwrap();
        for parameter in &class.type_params {
            writeln!(
                out,
                "  type {}#{} : {}",
                parameter.name,
                parameter.id.0,
                types(&parameter.bounds)
            )
            .unwrap();
        }
        for annotation in &class.annotations {
            writeln!(out, "  @{}", annotation.identity.render()).unwrap();
        }
        for constructor in &class.constructors {
            writeln!(
                out,
                "  constructor {:?} ({}) defaults={:?} {:?}",
                constructor.param_names,
                types(&constructor.params),
                constructor.param_defaults,
                constructor.visibility
            )
            .unwrap();
        }
        for member in &class.members {
            let kind = if member.is_property { "val" } else { "fun" };
            writeln!(
                out,
                "  {kind} {}({}): {} abstract={} const={:?} annotations={:?}",
                member.name,
                types(&member.params),
                render(&member.ret),
                member.is_abstract,
                member.constant,
                member
                    .annotations
                    .iter()
                    .map(|annotation| annotation.render())
                    .collect::<Vec<_>>()
            )
            .unwrap();
        }
        if let Some(companion) = &class.companion_name {
            writeln!(out, "  companion {companion}").unwrap();
        }
        if !class.enum_entries.is_empty() {
            writeln!(out, "  entries {:?}", class.enum_entries).unwrap();
        }
        if !class.sealed_subclasses.is_empty() {
            writeln!(out, "  sealed {:?}", class.sealed_subclasses).unwrap();
        }
    }
    out
}

#[test]
fn every_supported_class_shape_reads_back_in_declaration_order() {
    let Some((messages, packages)) = written_packages(&[("shapes", CLASSES)]) else {
        return;
    };
    assert_eq!(messages, Vec::<String>::new());
    assert_eq!(packages.len(), 1);
    assert_eq!(surface(&packages[0]), EXPECTED_SURFACE);
}

// PLATFORM: Native KLIB metadata records the checked property site. The JVM's physical annotation
// attributes for these language modes are covered by property_accessor_annotation_e2e.
#[test]
fn constructor_property_annotation_sites_match_native_in_both_language_modes() {
    use krusty::language_version::LanguageVersion;
    use krusty::types::type_name;

    let Some(native) = kotlin_native_root() else {
        return;
    };
    for language in [LanguageVersion::V2_3, LanguageVersion::V2_4] {
        let expected = [
            if language == LanguageVersion::V2_4 {
                vec![type_name("shapes/Marker")]
            } else {
                Vec::new()
            },
            Vec::new(),
            vec![type_name("shapes/Marker")],
        ];
        let reference = native_property_annotation_sites(&native, language);
        assert_eq!(reference, expected, "official Native language {language}");
        let features = common::lane_features(language, language);
        let (messages, packages) =
            written_packages_with_native_stdlib(&[("shapes", CLASSES)], &features)
                .expect("the selected Native stdlib is provisioned");
        assert_eq!(messages, Vec::<String>::new());
        assert_eq!(packages.len(), 1);
        assert_eq!(
            property_annotation_sites(&packages[0]),
            reference,
            "KLIB declaration sites in language {language}"
        );
    }
}

fn property_annotation_sites(package: &KotlinPackage) -> [Vec<krusty::types::TypeName>; 3] {
    [
        ("shapes/Outcome.Done", "label"),
        ("shapes/Outcome.Done", "value"),
        ("shapes/Registry", "count"),
    ]
    .map(|(classifier, name)| {
        package.classes[classifier]
            .members
            .iter()
            .find(|member| member.is_property && member.name == name)
            .expect("the unchanged class fixture declares this property")
            .annotations
            .clone()
    })
}

fn native_property_annotation_sites(
    native: &std::path::Path,
    language: krusty::language_version::LanguageVersion,
) -> [Vec<krusty::types::TypeName>; 3] {
    let work = common::scratch_dir().expect("allocate Native annotation oracle directory");
    let source = work.join("shapes.kt");
    std::fs::write(&source, CLASSES).expect("write the unchanged class surface fixture");
    let output = work.join("annotations");
    let result = std::process::Command::new(native.join("bin/kotlinc-native"))
        .args(["-p", "library", "-nopack", "-language-version"])
        .arg(language.to_string())
        .arg("-o")
        .arg(&output)
        .arg(&source)
        .output()
        .expect("run the selected official Native compiler");
    assert!(
        result.status.success(),
        "Native annotation oracle language {language}:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let archive = KlibArchive::open(&output).expect("open the official Native KLIB");
    let fragments = archive
        .package_fragments()
        .into_iter()
        .filter(|fragment| fragment.package_fqname == "shapes")
        .collect::<Vec<_>>();
    let [fragment] = fragments.as_slice() else {
        panic!("the unchanged fixture produces one shapes fragment");
    };
    let bytes = archive.read(&fragment.entry).expect("read shapes metadata");
    let package = parse_package_fragment_checked(&bytes).expect("decode official annotation sites");
    let sites = property_annotation_sites(&package);
    std::fs::remove_dir_all(work).expect("remove the Native annotation oracle directory");
    sites
}

#[test]
fn a_written_member_extension_is_visible_through_both_receivers() {
    let Some((messages, mut packages)) = written_packages(&[(
        "Host",
        "class Host { fun String.decorate(suffix: String): String = this + suffix }\n",
    )]) else {
        return;
    };
    assert_eq!(messages, Vec::<String>::new());
    assert_eq!(packages.len(), 1, "the source emits one package fragment");
    let package = packages.pop().expect("one package fragment");
    let host = &package.classes["Host"];
    let [decorate] = host.functions.as_slice() else {
        panic!("Host publishes one function");
    };
    assert_eq!(decorate.receiver, Some(KotlinType::class("kotlin/String")));
    assert_eq!(decorate.params, [KotlinType::class("kotlin/String")]);

    let libraries =
        krusty::klib_libraries::KlibLibraries::from_packages(vec![(Vec::new(), package)])
            .expect("the emitted declarations are signable");
    let mut diags = DiagSink::new();
    let _ = krusty::frontend::analyze_source(
        "fun Host.decorateOk(): String = \"K\".decorate(\"!\")\n",
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries),
        ),
        &mut diags,
    );
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
}

#[test]
fn executable_dependency_support_does_not_become_a_klib_fragment() {
    let Some((messages, packages)) = written_packages_with_native_stdlib(
        &[(
            "Bits",
            "package bits\nfun bits(value: Float): Int = value.toBits()\n",
        )],
        &krusty::features::LangFeatures::from_environment(),
    ) else {
        return;
    };
    assert_eq!(messages, Vec::<String>::new());
    assert_eq!(
        packages.len(),
        1,
        "the KLIB contains only the source module's package fragment"
    );
}

#[test]
fn annotation_fields_match_kotlinc_native_and_round_trip() {
    if kotlin_native_root().is_none() {
        return;
    }
    const SOURCE: &str = include_str!("box_regressions/KlibAnnotationFields.kt");
    let work = common::scratch_dir().expect("allocate an annotation oracle directory");
    let source = work.join("KlibAnnotationFields.kt");
    std::fs::write(&source, SOURCE).expect("write the shared annotation fixture");
    let library = common::kotlinc_native_library(&[&source], &[], &work.join("lib"));
    let archive = KlibArchive::open(&library).expect("open the kotlinc-native library");
    let reference = archive
        .package_fragments()
        .iter()
        .map(|fragment| {
            archive
                .read(&fragment.entry)
                .expect("read the reference metadata")
                .to_vec()
        })
        .collect::<Vec<_>>();

    let mut diags = DiagSink::new();
    let (analysis, stems) =
        common::native_analysis(&[("KlibAnnotationFields", SOURCE)], None, "lib", &mut diags)
            .expect("analyze the annotation fixture with the selected Native toolchain");
    let (messages, fragments) = written_fragments(analysis, &stems, diags);
    assert_eq!(messages, Vec::<String>::new());
    assert_eq!(fragments.len(), 1);
    assert_eq!(fragments, reference);

    let package = parse_package_fragment_checked(&fragments[0]).expect("read the written metadata");
    let mark = krusty::types::type_name("annotationwire/Mark");
    let result = &package.classes["annotationwire/Result"];
    assert_eq!(
        result.annotations,
        [krusty::metadata::semantic::AnnotationApplication {
            identity: mark,
            arguments: Vec::new(),
        }]
    );
    let [property] = result.properties.as_slice() else {
        panic!("one annotated property was expected");
    };
    assert_eq!(property.name, "value");
    assert_eq!(property.annotations, [mark]);
    assert_eq!(property.getter_modifiers.annotations, [mark]);
    assert_eq!(property.setter_modifiers.annotations, [mark]);
    let [function, entry] = package.functions.as_slice() else {
        panic!("the annotated function and box entry were expected");
    };
    assert_eq!(function.name, "result");
    assert_eq!(function.annotations, [mark]);
    assert_eq!(entry.name, "box");
    assert!(entry.annotations.is_empty());
    std::fs::remove_dir_all(&work).expect("remove the annotation oracle directory");
}

/// A `@Serializable` class's library declarations are what kotlinx.serialization's frontend
/// generates, exactly as kotlinc-native writes them: the serializer object and the companion with
/// their members and no source file, and the class's deserialization constructor. `write$Self`
/// is generated in IR only, so a library does not declare it.
///
/// The binary recording cache holds the `demo` fragment kotlinc-native 2.4.20 writes for `Foo.kt`,
/// against kotlinx-serialization-core 1.9.0. CI compiles a cache miss live; a local miss reports the
/// normal recording guidance rather than blessing a checked-in fragment:
///
/// ```text
/// kotlinc-native -p library -nopack -o out -l core.klib \
///     -Xplugin=kotlinx-serialization-compiler-plugin.jar Foo.kt
/// ```
///
/// The reference is a full library, as `KlibBackend` writes one. A metadata-only KLIB
/// (`-Xmetadata-klib`) leaves out the internal deserialization constructor.
#[test]
fn klib_serialization_plugin_declarations_match_kotlinc_native() {
    let Some(native_root) = kotlin_native_root() else {
        return;
    };
    let fixtures = std::path::Path::new(krusty::toolchain::checkout_root())
        .join("tests/fixtures/klib_serialization");
    let source = std::fs::read_to_string(fixtures.join("Foo.kt")).expect("read the fixture source");
    let plugin = common::kotlinc_lib_dir()
        .expect("the selected reference compiler has a lib directory")
        .join("kotlinx-serialization-compiler-plugin.jar");
    assert!(
        plugin.is_file(),
        "the selected reference compiler has no serialization plugin at {}",
        plugin.display()
    );
    let Some(target) = native_serialization_target() else {
        if std::env::var_os("KRUSTY_REQUIRE_KLIB").is_some() {
            panic!("the required KLIB oracle has no kotlinx.serialization artifact for this host");
        }
        eprintln!("skipping KLIB serialization oracle on an unsupported host");
        return;
    };
    let runtime = krusty::toolchain::ensure_maven_artifact(
        "org.jetbrains.kotlinx",
        &format!("kotlinx-serialization-core-{target}"),
        "1.9.0",
        "klib",
    )
    .expect("provision the pinned Native serialization runtime KLIB");
    let plugin_bytes = std::fs::read(&plugin).expect("read the pinned serialization plugin");
    let runtime_bytes = std::fs::read(&runtime).expect("read the pinned serialization runtime");
    let fingerprint = common::byte_dump::fingerprint_parts(&[
        b"kotlinc-native:2.4.20",
        b"-p library -nopack -l <runtime> -Xplugin=<plugin> Foo.kt -o <out>",
        source.as_bytes(),
        &plugin_bytes,
        &runtime_bytes,
    ]);
    let reference =
        common::byte_dump::reference_files("klib-serialization-declarations", fingerprint, || {
            compile_native_fragment(&native_root, &plugin, &runtime, &source)
        })
        .expect("the KLIB serialization reference is available");
    let expected = reference
        .get("demo.knm")
        .expect("the native reference contains the demo fragment");

    let mut diags = DiagSink::new();
    let (analysis, stems) = common::native_analysis_with_plugins(
        &[("Foo", &source)],
        std::slice::from_ref(&runtime),
        "lib",
        &mut diags,
    )
    .expect("the directed KLIB regression has its required analysis toolchain");
    let (messages, fragments) = written_fragments(analysis, &stems, diags);
    assert_eq!(messages, Vec::<String>::new());
    assert_eq!(fragments, std::slice::from_ref(expected));
}

fn kotlin_native_root() -> Option<std::path::PathBuf> {
    let root = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from);
    match root {
        Some(root) if root.join("bin/kotlinc-native").is_file() => Some(root),
        Some(root) => panic!(
            "KRUSTY_KOTLIN_NATIVE={} has no bin/kotlinc-native",
            root.display()
        ),
        None if std::env::var_os("KRUSTY_REQUIRE_KLIB").is_some() => {
            panic!("KRUSTY_REQUIRE_KLIB needs KRUSTY_KOTLIN_NATIVE")
        }
        None => {
            eprintln!("skipping KLIB serialization oracle: KRUSTY_KOTLIN_NATIVE is not set");
            None
        }
    }
}

fn native_serialization_target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("linuxx64"),
        ("linux", "aarch64") => Some("linuxarm64"),
        ("macos", "x86_64") => Some("macosx64"),
        ("macos", "aarch64") => Some("macosarm64"),
        _ => None,
    }
}

fn compile_native_fragment(
    native_root: &std::path::Path,
    plugin: &std::path::Path,
    runtime: &std::path::Path,
    source: &str,
) -> Option<std::collections::BTreeMap<String, Vec<u8>>> {
    let work = common::scratch_dir()
        .expect("allocate the kotlinc-native oracle directory")
        .join("klib-serialization-reference");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create the kotlinc-native oracle directory");
    let source_path = work.join("Foo.kt");
    std::fs::write(&source_path, source).expect("write the kotlinc-native fixture");
    let output = work.join("out");
    let result = std::process::Command::new(native_root.join("bin/kotlinc-native"))
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&output)
        .arg("-l")
        .arg(runtime)
        .arg(format!("-Xplugin={}", plugin.display()))
        .arg(&source_path)
        .output()
        .expect("launch the pinned kotlinc-native oracle");
    assert!(
        result.status.success(),
        "kotlinc-native rejected the serialization fixture (status {}):\nstdout:\n{}\nstderr:\n{}",
        result.status,
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
    );
    let archive = KlibArchive::open(&output).expect("open kotlinc-native's unpacked KLIB");
    let fragments = archive
        .package_fragments()
        .into_iter()
        .filter(|fragment| fragment.package_fqname == "demo")
        .collect::<Vec<_>>();
    let [fragment] = fragments.as_slice() else {
        panic!(
            "kotlinc-native wrote {} demo fragments instead of one",
            fragments.len()
        );
    };
    let bytes = archive
        .read(&fragment.entry)
        .expect("read kotlinc-native's demo fragment")
        .to_vec();
    std::fs::remove_dir_all(work).expect("remove the kotlinc-native oracle directory");
    Some(std::collections::BTreeMap::from([(
        "demo.knm".to_string(),
        bytes,
    )]))
}

#[test]
fn a_value_class_writes_its_exact_underlying_property() {
    let Some((messages, packages)) = written_packages(&[(
        "boxed",
        "package boxed\ninternal value class Meters(val value: Int)\n",
    )]) else {
        return;
    };
    assert_eq!(messages, Vec::<String>::new());
    let [package] = packages.as_slice() else {
        panic!(
            "the writer produced {} packages instead of one",
            packages.len()
        );
    };
    assert_eq!(package.class_order, ["boxed/Meters"]);
    let class = &package.classes["boxed/Meters"];
    assert_eq!(class.visibility, krusty::types::Visibility::Internal);
    assert_eq!(class.inline_class_property.as_deref(), Some("value"));
    assert_eq!(class.constructors.len(), 1);
    assert_eq!(class.constructors[0].param_names, ["value"]);
    assert_eq!(types(&class.constructors[0].params), "kotlin/Int");
}

/// The class surface of [`CLASSES`]: classes in pre-order (each nested class after its owner, siblings
/// in source order), each with its declared members.
const EXPECTED_SURFACE: &str = r#"class shapes/Marker Annotation Final Public nested=false : kotlin/Annotation
  constructor [] () defaults=[] Public
class shapes/Shape Class Open Public nested=false : kotlin/Any
  @shapes/Marker
  constructor ["name", "sides"] (kotlin/String, kotlin/Int) defaults=[false, true] Public
  constructor ["name", "a", "b"] (kotlin/String, kotlin/Int, kotlin/Int) defaults=[false, false, false] Public
  fun area(): kotlin/Double abstract=false const=None annotations=[]
  fun describe(kotlin/String): kotlin/String abstract=false const=None annotations=[]
  val name(): kotlin/String abstract=false const=None annotations=[]
  val sides(): kotlin/Int abstract=false const=None annotations=[]
  companion Companion
class shapes/Shape.Nested Class Final Public nested=true : kotlin/Any
  constructor ["depth"] (kotlin/Int) defaults=[false] Public
  val depth(): kotlin/Int abstract=false const=None annotations=[]
class shapes/Shape.Inner Class Final Public nested=true : kotlin/Any
  constructor [] () defaults=[] Public
  fun owner(): kotlin/String abstract=false const=None annotations=[]
class shapes/Shape.Companion Object Final Public nested=true : kotlin/Any
  constructor [] () defaults=[] Private
  fun origin(): shapes/Shape abstract=false const=None annotations=[]
  val UNIT(): kotlin/Int abstract=false const=Some(Int(1)) annotations=[]
class shapes/Measured Interface Abstract Public nested=false : kotlin/Any
  fun measure(kotlin/Int): kotlin/Long abstract=true const=None annotations=[]
  val size(): kotlin/Long abstract=true const=None annotations=[]
class shapes/Polygon Class Abstract Public nested=false : shapes/Shape, shapes/Measured
  type T#0 : kotlin/Comparable<T#0>
  constructor ["corners"] (kotlin/collections/List<T#0>) defaults=[false] Public
  fun largest(): T#0 abstract=true const=None annotations=[]
  val corners(): kotlin/collections/List<T#0> abstract=false const=None annotations=[]
class shapes/Color Enum Final Public nested=false : kotlin/Enum<shapes/Color>
  constructor ["rgb"] (kotlin/Int) defaults=[false] Private
  fun hex(): kotlin/String abstract=false const=None annotations=[]
  val rgb(): kotlin/Int abstract=false const=None annotations=[]
  entries ["RED", "GREEN"]
class shapes/Outcome Class Sealed Public nested=false : kotlin/Any
  constructor [] () defaults=[] Protected
  sealed ["shapes/Outcome.Done", "shapes/Outcome.Pending"]
class shapes/Outcome.Done Class Final Public nested=true : shapes/Outcome
  constructor ["value", "label"] (kotlin/Int, kotlin/String) defaults=[false, false] Public
  fun component1(): kotlin/Int abstract=false const=None annotations=[]
  fun component2(): kotlin/String abstract=false const=None annotations=[]
  fun copy(kotlin/Int, kotlin/String): shapes/Outcome.Done abstract=false const=None annotations=[]
  fun equals(kotlin/Any?): kotlin/Boolean abstract=false const=None annotations=[]
  fun hashCode(): kotlin/Int abstract=false const=None annotations=[]
  fun toString(): kotlin/String abstract=false const=None annotations=[]
  val value(): kotlin/Int abstract=false const=None annotations=[]
  val label(): kotlin/String abstract=false const=None annotations=["shapes/Marker"]
class shapes/Outcome.Pending Object Final Public nested=true : shapes/Outcome
  constructor [] () defaults=[] Private
class shapes/Registry Object Final Public nested=false : kotlin/Any
  constructor [] () defaults=[] Private
  val LIMIT(): kotlin/Long abstract=false const=Some(Long(10)) annotations=[]
  val count(): kotlin/Int abstract=false const=None annotations=["shapes/Marker"]
"#;

/// What a module of plain functions that return a literal or their own parameter writes as its
/// ordinary IR, read back through the KLIB IR decoder.
fn written_ordinary_ir_constants() -> Option<Vec<String>> {
    use krusty::metadata::klib_ir::tree::{
        KlibIrBody, KlibIrExprKind, KlibIrMember, KlibIrStatement,
    };
    use krusty::metadata::klib_ir::{read_declaration_trees, KlibIrConstant};

    let source = "package bodies\nfun answer(): Int { return 42 }\nfun keep(value: String): String { return value }\n";
    let mut diags = DiagSink::new();
    let (analysis, stems) =
        common::native_analysis(&[("Bodies", source)], None, "lib", &mut diags)?;
    let backend = KlibBackend::new(
        KlibPlatform::Native,
        common::lane_klib_stamp(krusty::language_version::LanguageVersion::V2_4),
    );
    let entries = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let root = common::scratch_dir().expect("allocate an independent written KLIB directory");
    for (entry, bytes) in &entries {
        let path = root.join(entry);
        std::fs::create_dir_all(path.parent().expect("an entry has a directory"))
            .expect("create the entry's directory");
        std::fs::write(&path, bytes).expect("write the entry");
    }
    let archive = KlibArchive::open(&root).expect("open the written library");
    let mut returned = Vec::new();
    if entries
        .iter()
        .any(|(entry, _)| entry.starts_with("default/ir/"))
    {
        let trees = read_declaration_trees(&archive).expect("decode the ordinary IR");
        for tree in trees.trees() {
            let arena = &tree.arena;
            let KlibIrMember::Function(id) = tree.declaration else {
                continue;
            };
            let function = arena.function(id);
            let Some(KlibIrBody::Block(statements)) = function.body.as_ref() else {
                continue;
            };
            let [KlibIrStatement::Expression(statement)] = statements.as_slice() else {
                continue;
            };
            let KlibIrExprKind::Return { value, .. } = &arena.expr(*statement).kind else {
                continue;
            };
            returned.push(match &arena.expr(*value).kind {
                KlibIrExprKind::Const(KlibIrConstant::Int(value)) => format!("int {value}"),
                KlibIrExprKind::GetValue { .. } => "parameter".to_owned(),
                other => format!("{other:?}"),
            });
        }
    }
    returned.sort();
    std::fs::remove_dir_all(&root).expect("remove the library");
    Some(returned)
}

#[test]
fn ordinary_function_bodies_are_written_into_the_library() {
    let Some(returned) = written_ordinary_ir_constants() else {
        return;
    };
    assert_eq!(returned, ["int 42", "parameter"]);
}

/// The members of each class `source` writes as ordinary IR, read back through the KLIB IR
/// decoder, as `Class: kind name(parameters)` lines in declaration order. `None` when this build
/// has no stdlib to analyze against.
fn written_class_ir(source: &str) -> Option<Vec<String>> {
    use krusty::metadata::klib_ir::read_declaration_trees;
    use krusty::metadata::klib_ir::tree::KlibIrMember;

    let mut diags = DiagSink::new();
    let (analysis, stems) =
        common::native_analysis(&[("Classes", source)], None, "lib", &mut diags)?;
    let backend = KlibBackend::new(
        KlibPlatform::Native,
        common::lane_klib_stamp(krusty::language_version::LanguageVersion::V2_4),
    );
    let entries = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let root = common::scratch_dir().expect("allocate an independent written KLIB directory");
    for (entry, bytes) in &entries {
        let path = root.join(entry);
        std::fs::create_dir_all(path.parent().expect("an entry has a directory"))
            .expect("create the entry's directory");
        std::fs::write(&path, bytes).expect("write the entry");
    }
    let archive = KlibArchive::open(&root).expect("open the written library");
    let mut lines = Vec::new();
    if entries
        .iter()
        .any(|(entry, _)| entry.starts_with("default/ir/"))
    {
        let trees = read_declaration_trees(&archive).expect("decode the ordinary IR");
        for tree in trees.trees() {
            let arena = &tree.arena;
            let KlibIrMember::Class(id) = tree.declaration else {
                continue;
            };
            let class = arena.class(id);
            for member in &class.members {
                lines.push(match member {
                    KlibIrMember::Function(function) => {
                        let function = arena.function(*function);
                        format!(
                            "{}: {} {}({})",
                            class.name,
                            if function.constructor {
                                "constructor"
                            } else {
                                "fun"
                            },
                            function.name,
                            function
                                .regular_parameters
                                .iter()
                                .map(|parameter| parameter.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }
                    KlibIrMember::Property(property) => {
                        format!("{}: property {}", class.name, property.name)
                    }
                    KlibIrMember::AnonymousInitializer { .. } => {
                        format!("{}: init", class.name)
                    }
                    _ => format!("{}: other", class.name),
                });
            }
        }
    }
    std::fs::remove_dir_all(&root).expect("remove the library");
    Some(lines)
}

#[test]
fn constructor_parameters_that_are_not_properties_are_written_with_their_class() {
    let Some(lines) = written_class_ir(
        r#"package plain
class Counter(start: Int, label: String, val step: Int) {
    private var count = start
    val shown: String = label + step
    init { count += step }
    fun next(): Int { count += step; return count }
}
"#,
    ) else {
        return;
    };
    assert_eq!(
        lines,
        [
            "Counter: constructor <init>(start, label, step)",
            "Counter: property step",
            "Counter: property count",
            "Counter: property shown",
            "Counter: init",
            "Counter: fun next()",
        ]
    );
}

/// A property of a generic class read after a null check is smart cast to `E & Any`, which
/// kotlinc writes as a definitely-not-null type over the type parameter. A member that does so is
/// written with its class.
#[test]
fn a_generic_class_property_smart_cast_to_definitely_not_null_is_written() {
    let Some(lines) = written_class_ir(
        r#"package plain
class Slot<E>(val value: E) {
    fun orElse(other: E): E = if (value == null) other else value
}
"#,
    ) else {
        return;
    };
    assert_eq!(
        lines,
        [
            "Slot: constructor <init>(value)",
            "Slot: property value",
            "Slot: fun orElse(other)",
        ]
    );
}

/// An inline member of a generic class is written with its class, as kotlinc writes it: the
/// class's type parameter has no prepared copy to be remapped into, but the body is still
/// serialized, so a library that declares one stays executable.
#[test]
fn an_inline_member_of_a_generic_class_is_written_with_its_class() {
    let Some(lines) = written_class_ir(
        r#"package plain
class Slot<E>(val value: E) {
    inline fun read(): E = value
    inline fun <R> transform(block: (E) -> R): R = block(value)
}
"#,
    ) else {
        return;
    };
    assert_eq!(
        lines,
        [
            "Slot: constructor <init>(value)",
            "Slot: property value",
            "Slot: fun read()",
            "Slot: fun transform(block)",
        ]
    );
}

#[test]
fn a_value_class_is_written_with_the_members_kotlinc_generates() {
    let Some(written) = written_class_ir(
        "package p\nvalue class Meters(val amount: Int) {\n    fun doubled(): Meters = Meters(amount * 2)\n}\n",
    ) else {
        return;
    };
    assert_eq!(
        written,
        [
            "Meters: constructor <init>(amount)",
            "Meters: property amount",
            "Meters: fun doubled()",
            "Meters: fun toString()",
            "Meters: fun hashCode()",
            "Meters: fun equals(other)",
        ]
    );
}
