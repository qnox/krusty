//! Whole source sets analyzed against the Kotlin/Native stdlib KLIB as their platform.

use super::super::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use crate::diag::DiagSink;

pub(super) fn target_stdlib(
    target: crate::compilation_target::CompilationTarget,
) -> Option<KlibLibraries> {
    let stdlib = crate::toolchain::kotlin_stdlib_klib(target)?;
    Some(
        KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
            stdlib,
            match target {
                crate::compilation_target::CompilationTarget::Native => KlibStdlibSemantics::Native,
                crate::compilation_target::CompilationTarget::WasmJs
                | crate::compilation_target::CompilationTarget::WasmWasi => {
                    KlibStdlibSemantics::Wasm
                }
                crate::compilation_target::CompilationTarget::Js => KlibStdlibSemantics::Plain,
                crate::compilation_target::CompilationTarget::Jvm => return None,
            },
        )])
        .unwrap_or_else(|error| panic!("{error}")),
    )
}

pub(crate) fn native_stdlib() -> Option<KlibLibraries> {
    let libraries = target_stdlib(crate::compilation_target::CompilationTarget::Native);
    assert!(
        libraries.is_some() || std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
        "KRUSTY_REQUIRE_KLIB is set but no Kotlin/Native stdlib KLIB is provisioned"
    );
    libraries
}

fn diagnostics(libraries: &KlibLibraries, source: &str) -> Vec<String> {
    let mut diags = DiagSink::new();
    // The provider names no target; this analysis is Native's because these are its libraries.
    let platform = crate::frontend::PlatformProvider::new(
        crate::compilation_target::CompilationTarget::Native,
        Box::new(libraries.for_compilation()),
    );
    let _ = crate::frontend::analyze_source(source, platform, &mut diags);
    diags
        .diags
        .iter()
        .map(|diagnostic| diagnostic.msg.clone())
        .collect()
}

#[test]
fn stdlib_declarations_resolve_from_the_klib() {
    let Some(libraries) = native_stdlib() else {
        return;
    };
    let source = r#"
fun box(): String {
    val clamped = 5.coerceIn(0, 3)
    if (clamped != 3) return "FAIL"
    val builder = StringBuilder()
    builder.append(listOf("O", "K").size)
    println(builder.toString())
    try {
        throw IllegalStateException("thrown")
    } catch (e: Exception) {
        return "OK"
    }
}
"#;
    assert_eq!(diagnostics(&libraries, source), Vec::<String>::new());
}

#[test]
fn function_types_are_the_language_classifiers() {
    let Some(libraries) = native_stdlib() else {
        return;
    };
    let source = r#"
fun box(): String {
    val ok: Function0<String> = { "OK" }
    return ok()
}
"#;
    assert_eq!(diagnostics(&libraries, source), Vec::<String>::new());
}

#[test]
fn a_contract_block_selects_the_klib_dsl_members() {
    let Some(libraries) = native_stdlib() else {
        return;
    };
    let source = r#"
import kotlin.contracts.*

@OptIn(ExperimentalContracts::class)
fun isString(value: Any?): Boolean {
    contract { returns(true) implies (value is String) }
    return value is String
}

@OptIn(ExperimentalContracts::class)
fun once(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    block()
}

fun box(): String {
    val value: Any? = "OK"
    val result: String
    once { result = "" }
    if (isString(value)) return value + result
    return "FAIL"
}
"#;
    assert_eq!(diagnostics(&libraries, source), Vec::<String>::new());
}

#[test]
fn a_vararg_annotation_applies_with_its_elements() {
    let Some(libraries) = native_stdlib() else {
        return;
    };
    let source = r#"
@Suppress("UNUSED_VARIABLE", "UNUSED_PARAMETER")
fun box(): String = "OK"
"#;
    assert_eq!(diagnostics(&libraries, source), Vec::<String>::new());
}

#[test]
fn an_omitted_constant_default_is_the_klib_parameter_default() {
    let Some(libraries) = native_stdlib() else {
        return;
    };
    let source = r#"
import kotlin.test.assertEquals

fun box(): String {
    assertEquals(3, 1 + 2)
    val joined = listOf("O", "K").joinToString("")
    return joined
}
"#;
    assert_eq!(diagnostics(&libraries, source), Vec::<String>::new());
}

#[test]
fn an_omitted_constant_constructor_default_is_the_klib_parameter_default() {
    let Some(libraries) = native_stdlib() else {
        return;
    };
    let source = r#"
fun box(): String {
    try {
        throw NotImplementedError()
    } catch (e: NotImplementedError) {
        return "OK"
    }
}
"#;
    assert_eq!(diagnostics(&libraries, source), Vec::<String>::new());
}

#[test]
fn an_enum_inherits_the_enum_compare_to_that_implements_comparable() {
    let Some(libraries) = native_stdlib() else {
        return;
    };
    let mut diags = DiagSink::new();
    let platform = crate::frontend::PlatformProvider::new(
        crate::compilation_target::CompilationTarget::Native,
        Box::new(libraries.for_compilation()),
    );
    let analysis = crate::frontend::analyze_source_set(
        &["enum class Letter { A, B }\nclass Plain\nenum class Own { A; override fun toString() = \"own\" }\n"],
        platform,
        &mut diags,
    );
    assert!(diags.diags.is_empty(), "{:?}", diags.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    let inherited = |name: &str| {
        let classifier = (0..index.declaration_count())
            .map(|raw| crate::fir::DeclarationId::from_raw(raw as u32))
            .find(|declaration| index.declaration_name(*declaration) == Some(name))
            .expect("named classifier");
        index
            .inherited_superclass_members(classifier)
            .iter()
            .map(|member| {
                (
                    member.superclass.render(),
                    member.forwarder.name.to_string(),
                    member
                        .forwarder
                        .call
                        .parameters
                        .iter()
                        .map(|ty| ty.get())
                        .collect::<Vec<_>>(),
                    member.forwarder.call.result.get(),
                    member
                        .forwarder
                        .overridden
                        .iter()
                        .map(|declaration| declaration.owner.render())
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>()
    };
    let compare_to = |class: &str| {
        (
            "kotlin/Enum".to_owned(),
            "compareTo".to_owned(),
            vec![crate::types::Ty::obj(class)],
            crate::types::Ty::Int,
            vec!["kotlin/Comparable".to_owned()],
        )
    };
    assert_eq!(inherited("Letter"), [compare_to("Letter")]);
    assert_eq!(inherited("Own"), [compare_to("Own")]);
    assert!(inherited("Plain").is_empty());
}
