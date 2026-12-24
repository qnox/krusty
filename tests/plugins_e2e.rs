//! End-to-end proof that the plugin SURFACE composes with krusty's real front end: a Kotlin source
//! is run through the actual checked-FIR pipeline to the backend handoff, where the serialization
//! extension has declared what it generates, then the extension completes those declarations via
//! `PluginHost`. This closes the gap between the self-contained unit tests (hand-built IR) and the
//! production pipeline — the plugin operates on IR krusty itself produced, not a fixture.
//!
//! Serialization fixtures provision the pinned runtime rather than depending on incidental caches.

use std::sync::Arc;

use krusty::jvm::jvm_libraries::JvmLibraries;
use krusty::plugins::serialization::{SerializationPlugin, SERIALIZABLE_FQ};
use krusty::plugins::{PluginContext, PluginHost};

use super::common;

/// Lower a source through krusty's production streaming frontend to common IR, or `None` if it
/// cannot compile (or no stdlib is available).
fn lower(src: &str) -> Option<krusty::ir::IrFile> {
    lower_with_classpath(src, &[])
}

fn lower_with_classpath(
    src: &str,
    extra_classpath: &[std::path::PathBuf],
) -> Option<krusty::ir::IrFile> {
    let mut jars = vec![common::stdlib_jar()];
    jars.extend_from_slice(extra_classpath);
    let cp = Arc::new(krusty::jvm::classpath::Classpath::new(jars));

    let (mut captured, diagnostics) = common::capture_common_ir(
        src,
        "PluginInput",
        Box::new(JvmLibraries::new(cp).expect("JVM provider initialization")),
    );
    if !diagnostics.is_empty() {
        return None;
    }
    captured.pop()
}

/// Lower `src`, which uses `@Serializable` from kotlinx.serialization, to the IR the backend
/// receives, provisioning the pinned runtime. `None` means the source could not compile.
fn lower_serializable(src: &str) -> Option<krusty::ir::IrFile> {
    let serialization = krusty::toolchain::serialization_core_jar()
        .expect("the pinned kotlinx-serialization core runtime must be available");
    lower_with_classpath(
        &format!("import kotlinx.serialization.Serializable\n{src}"),
        &[serialization],
    )
}

/// Run the plugin's target phase over the IR the handoff produced.
fn complete(ir: &mut krusty::ir::IrFile) {
    let ctx = PluginContext::from_ir(ir);
    let mut host = PluginHost::new();
    host.register(Box::new(SerializationPlugin::default()));
    host.complete(ir, &ctx);
}

#[test]
fn serialization_plugin_runs_on_real_lowered_ir() {
    // A plain class krusty's IR subset lowers (primary-constructor val properties).
    let Some(mut ir) = lower_serializable("@Serializable class Foo(val a: Int, val b: String)")
    else {
        eprintln!("skipping: class outside IR subset");
        return;
    };

    let foo_id = ir
        .classes
        .iter()
        .position(|c| c.fq_name().ends_with("Foo"))
        .expect("lowered Foo class present") as u32;
    let foo_fq = ir.classes[foo_id as usize].fq_name();
    let fields_before = ir.classes[foo_id as usize].fields.len();
    // The handoff already declared the serializer; the target phase only completes it.
    assert!(
        ir.classes
            .iter()
            .any(|c| c.fq_name_matches(&format!("{foo_fq}$$serializer"))),
        "$serializer declared at the handoff"
    );

    complete(&mut ir);

    // The $serializer object was synthesized onto krusty's own lowered IR.
    let ser_fq = format!("{foo_fq}$$serializer");
    let ser = ir
        .classes
        .iter()
        .find(|c| c.fq_name_matches(&ser_fq))
        .expect("$serializer synthesized on real IR");
    assert!(ser.is_object);

    // childSerializers' element count matches the real lowered field count (2).
    let child = ser
        .methods
        .iter()
        .map(|&f| &ir.functions[f as usize])
        .find(|f| f.name == "childSerializers")
        .unwrap();
    assert_eq!(fields_before, 2, "Foo lowered with 2 fields");
    let body = child.body.expect("childSerializers has a body");
    // The body is `{ return <array> }` — a block whose single statement returns the element-serializer
    // array (a non-Unit method needs an explicit `Return`; a block tail-value would never `areturn`).
    let krusty::ir::IrExpr::Block { stmts, .. } = ir.expr(body) else {
        panic!("childSerializers body not a block");
    };
    let krusty::ir::IrExpr::Return(Some(v)) = ir.expr(stmts[stmts.len() - 1]) else {
        panic!("childSerializers does not return");
    };
    let krusty::ir::IrExpr::Vararg { elements, .. } = ir.expr(*v) else {
        panic!("childSerializers does not return an array");
    };
    assert_eq!(
        elements.len(),
        fields_before,
        "one element serializer per real field"
    );

    // The serializer() accessor is on Foo's generated Companion (kotlinc's placement); Foo itself
    // carries a `companion_class` pointing at it.
    let comp_fq = ir.classes[foo_id as usize]
        .companion_class
        .expect("Foo has a companion_class for the serializer()");
    let comp = ir
        .classes
        .iter()
        .find(|c| c.fq_name == comp_fq)
        .expect("Foo$Companion synthesized");
    assert!(
        comp.is_companion
            && comp
                .methods
                .iter()
                .any(|&f| ir.functions[f as usize].name == "serializer"),
        "serializer() accessor added to Foo's Companion"
    );
}

#[test]
fn serialization_activates_from_source_annotation() {
    // The keystone: the surface activates from a REAL `@Serializable` in source. The frontend binds
    // it to its qualified identity and lowering retains it in IR; the plugin needs no source lookup.
    let serialization = krusty::toolchain::serialization_core_jar()
        .expect("the pinned kotlinx-serialization core runtime must be available");
    let mut ir = lower_with_classpath(
        "import kotlinx.serialization.Serializable as Wire\n@Wire class Foo(val a: Int, val b: String)",
        &[serialization],
    )
    .expect("the aliased serialization annotation fixture must lower");

    let ctx = PluginContext::from_ir(&ir);
    assert!(
        !ctx.classes_with(krusty::types::type_name(
            "kotlinx/serialization/Serializable"
        ))
        .is_empty(),
        "resolved @Serializable retained in checked IR"
    );

    complete(&mut ir);

    assert!(
        ir.classes
            .iter()
            .any(|c| c.fq_name().ends_with("Foo$$serializer")),
        "$serializer synthesized purely from the source annotation"
    );
}

#[test]
fn an_unrelated_serializable_simple_name_does_not_activate_the_plugin() {
    let Some(mut ir) = lower(
        "package sample\n\
         annotation class Serializable\n\
         @Serializable class Foo(val value: String)\n",
    ) else {
        panic!("the same-package annotation fixture must lower");
    };
    let ctx = PluginContext::from_ir(&ir);
    assert_eq!(
        ctx.classes_with(krusty::types::type_name("sample/Serializable"))
            .len(),
        1,
        "the source annotation keeps its own qualified identity"
    );
    assert!(
        ctx.classes_with(krusty::types::type_name(SERIALIZABLE_FQ))
            .is_empty(),
        "same simple spelling must not impersonate kotlinx.serialization.Serializable"
    );

    complete(&mut ir);
    assert!(
        ir.classes
            .iter()
            .all(|class| !class.fq_name().ends_with("Foo$$serializer")),
        "an unrelated @sample.Serializable must not synthesize a serializer"
    );
}

#[test]
fn serializable_enum_relocates_serializer_to_companion() {
    // A `@Serializable enum` (kotlinx ≥ 1.5) gets `serializer()` on a nested `Companion` backed by a
    // cached `Lazy` delegate — NOT a static `serializer()` on the enum itself. Matches kotlinc's member
    // set (Companion class + `access$get$cachedSerializer$delegate$cp` accessor).
    let Some(mut ir) = lower_serializable("@Serializable enum class E { A, B }") else {
        eprintln!("skipping: class outside IR subset");
        return;
    };

    let e_id = ir
        .classes
        .iter()
        .position(|c| c.fq_name().ends_with("E"))
        .expect("lowered E enum present") as u32;

    complete(&mut ir);

    // serializer() lives on E$Companion, not statically on E.
    let comp_fq = ir.classes[e_id as usize]
        .companion_class
        .expect("enum gets a companion_class for serializer()");
    let comp = ir
        .classes
        .iter()
        .find(|c| c.fq_name == comp_fq)
        .expect("E$Companion declared");
    assert!(
        comp.methods
            .iter()
            .any(|&f| ir.functions[f as usize].name == "serializer"),
        "serializer() on the Companion"
    );
    let enum_methods: Vec<&str> = ir.classes[e_id as usize]
        .methods
        .iter()
        .map(|&f| ir.functions[f as usize].name.as_str())
        .collect();
    assert!(
        !enum_methods.contains(&"serializer"),
        "enum keeps NO static serializer()"
    );
    assert!(
        enum_methods.contains(&"access$get$cachedSerializer$delegate$cp"),
        "enum exposes the cached-serializer accessor"
    );
}

#[test]
fn deser_ctor_retains_the_value_class_parameter_and_serialization_marker() {
    // The plugin declares reference elements nullable, including a non-null value-class property.
    // The JVM value-class pass emits the separate public `DefaultConstructorMarker` accessor;
    // that marker is not part of this constructor.
    let mut ir = lower_serializable(DESERIALIZATION_VALUE_CLASS)
        .expect("the serializable value-class constructor fixture must lower");
    let d_id = ir
        .classes
        .iter()
        .position(|c| c.fq_name().ends_with("D"))
        .expect("lowered D class present") as u32;

    complete(&mut ir);

    let deser = ir.classes[d_id as usize]
        .secondary_ctors
        .iter()
        .find(|sc| sc.synthetic)
        .expect("synthetic deserialization ctor synthesized");
    assert_eq!(
        deser.params,
        vec![
            krusty::types::Ty::Int,
            krusty::types::Ty::nullable(krusty::types::Ty::obj("V")),
            krusty::types::Ty::Int,
            krusty::types::Ty::obj("kotlinx/serialization/internal/SerializationConstructorMarker",),
        ],
        "deserialization ctor has the exact mask, fields, and serialization marker shape"
    );
    assert_eq!(
        deser.named_params,
        vec![
            ("seen0".to_string(), krusty::types::Ty::Int),
            (
                "v".to_string(),
                krusty::types::Ty::nullable(krusty::types::Ty::obj("V")),
            ),
            ("n".to_string(), krusty::types::Ty::Int),
            (
                "serializationConstructorMarker".to_string(),
                krusty::types::Ty::nullable(krusty::types::Ty::obj(
                    "kotlinx/serialization/internal/SerializationConstructorMarker",
                )),
            ),
        ],
        "metadata keeps the exact parameter names, order and nullable reference types"
    );
    assert!(
        deser.vc_params,
        "the backend must emit the separate value-class constructor accessor"
    );
}

const DESERIALIZATION_VALUE_CLASS: &str = "@Serializable @JvmInline value class V(val s: String)\n\
    @Serializable class D(val v: V, val n: Int)\n";

// PLATFORM: JVM classfile, constructor accessor and Kotlin metadata representation.
#[test]
fn deser_value_class_constructor_matches_complete_kotlinc_classfile() {
    let (plugin, cp) = super::serialization_companion_byte_parity_e2e::plugin_and_runtime()
        .expect("the matching serialization plugin and pinned runtime are required");
    let source =
        format!("import kotlinx.serialization.Serializable\n{DESERIALIZATION_VALUE_CLASS}");
    let built = common::compare_with_kotlinc_plugin(
        "DeserValueClassConstructor",
        &source,
        "D",
        &cp,
        "25",
        &[format!("-Xplugin={}", plugin.display())],
    )
    .expect("the reference compiler and disassembler are required");
    assert_eq!(
        built.krusty_bytes, built.reference_bytes,
        "D differs from kotlinc\n--- kotlinc ---\n{}\n--- krusty ---\n{}",
        built.reference, built.krusty
    );
}

#[test]
fn deser_value_class_constructor_round_trips_and_rejects_missing_fields() {
    let source = format!(
        "import kotlinx.serialization.Serializable\n\
         import kotlinx.serialization.json.Json\n\
         {DESERIALIZATION_VALUE_CLASS}\
         fun box(): String {{\n\
             val text = Json.encodeToString(D.serializer(), D(V(\"OK\"), 7))\n\
             if (text != \"{{\\\"v\\\":\\\"OK\\\",\\\"n\\\":7}}\") return text\n\
             val decoded = Json.decodeFromString(D.serializer(), text)\n\
             if (decoded.v.s != \"OK\" || decoded.n != 7) return \"decoded\"\n\
             try {{\n\
                 Json.decodeFromString(D.serializer(), \"{{\\\"n\\\":7}}\")\n\
                 return \"missing field accepted\"\n\
             }} catch (error: kotlinx.serialization.MissingFieldException) {{\n\
                 return \"OK\"\n\
             }}\n\
         }}\n"
    );
    assert_eq!(
        super::serialization_test_support::both_compilers_box(
            &source,
            "deser_value_class_constructor",
        ),
        "OK"
    );
}

#[test]
fn value_class_serializer_omits_write_self() {
    // A `@JvmInline value class` serializes its sole underlying value inline — kotlinc emits NO
    // `write$Self` helper for it (unlike a plain data class). krusty must match: emitting one is a
    // spurious extra member the downstream ABI gate flags.
    let Some(mut ir) = lower_serializable("@Serializable @JvmInline value class V(val s: String)")
    else {
        eprintln!("skipping: class outside IR subset");
        return;
    };

    let v_id = ir
        .classes
        .iter()
        .position(|c| c.fq_name().ends_with("V"))
        .expect("lowered V class present") as u32;
    assert!(ir.classes[v_id as usize].is_value, "V is a value class");

    complete(&mut ir);

    let has_write_self = ir.classes[v_id as usize]
        .methods
        .iter()
        .any(|&f| ir.functions[f as usize].name.starts_with("write$Self"));
    assert!(
        !has_write_self,
        "value class must not get a write$Self helper"
    );
}

#[test]
fn top_level_function_registers_parameter_defaults_for_plugins() {
    let Some(ir) = lower("fun bar(a: Int, b: String = \"hello\", c: Boolean = true) = \"\"") else {
        eprintln!("skipping: no stdlib jar / outside IR subset");
        return;
    };
    let fid = ir
        .functions
        .iter()
        .position(|f| f.name == "bar")
        .expect("bar lowered") as u32;
    let defaults = ir
        .param_defaults(fid)
        .expect("top-level fn with defaults must register parameter defaults");
    assert_eq!(
        defaults.len(),
        3,
        "one entry per parameter; got {defaults:?}"
    );
    assert!(
        defaults[0].is_none() && defaults[1].is_some() && defaults[2].is_some(),
        "required param has no default, the two defaulted params do; got {defaults:?}"
    );
}
