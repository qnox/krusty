//! A generic supertype's erased BRIDGE carries debug tables in kotlinc and carried none in krusty.
//!
//! The bridge itself was already byte-for-byte correct — `aload_0`, the arguments, a `checkcast`,
//! `invokevirtual` the concrete override — so nothing a program does could show the difference.
//! What it changes is the class file: kotlinc maps the whole bridge to the CLASS declaration line
//! and names its receiver and parameters in a `LocalVariableTable`, and a debugger stepping into
//! `Sink<String>.accept` reads those.
//!
//! The parameter NAMES come from the overridden declaration whose signature the bridge carries;
//! their descriptors are the ERASED ones the bridge actually receives (`item Ljava/lang/Object;`,
//! not `String`).
//!
//! Every Kotlin class that implements a generic supertype emits at least one, so the gap was in
//! every such class — and in every `@Serializable` class twice over, since a generated `$serializer`
//! bridges both `serialize` and `deserialize`.
use super::common;
use super::common::compare_with_kotlinc_plugin;
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;

fn assert_code_and_debug_identical_with_classpath(
    name: &str,
    src: &str,
    class: &str,
    classpath: &[std::path::PathBuf],
) {
    let Some(dir) = common::scratch_dir() else {
        eprintln!("skipping: scratch directory unavailable");
        return;
    };
    let reference = dir.join("reference");
    let actual = dir.join("actual");
    std::fs::create_dir_all(&reference).expect("create reference directory");
    std::fs::create_dir_all(&actual).expect("create actual directory");
    let source = dir.join(format!("{name}.kt"));
    std::fs::write(&source, src).expect("write bridge fixture");
    let args = vec![
        "-d".to_string(),
        reference.to_string_lossy().into_owned(),
        source.to_string_lossy().into_owned(),
    ];
    let (status, stderr) =
        common::kotlinc_compile(&args).expect("reference kotlinc is provisioned");
    assert_eq!(status, 0, "{name}: kotlinc failed: {stderr}");
    let classes = common::compile_in_process_metadata_cp(src, name, classpath)
        .unwrap_or_else(|| panic!("{name}: krusty failed to compile"));
    let (_, bytes) = classes
        .iter()
        .find(|(candidate, _)| candidate == class)
        .unwrap_or_else(|| panic!("{name}: krusty did not emit {class}"));
    let actual_class = actual.join(format!("{class}.class"));
    std::fs::write(&actual_class, bytes).expect("write actual class");
    let reference_class = reference.join(format!("{class}.class"));
    let disassemble = |path: &std::path::Path| {
        common::javap(&["-c", "-l", "-p", &path.to_string_lossy()])
            .expect("pooled javap unavailable")
            .lines()
            .filter(|line| !line.starts_with("Compiled from"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let actual = disassemble(&actual_class);
    let expected = disassemble(&reference_class);
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(actual, expected, "{name}: code and debug tables differ");
}

fn assert_code_and_debug_identical(name: &str, src: &str, class: &str) {
    assert_code_and_debug_identical_with_classpath(name, src, class, &[]);
}

/// The narrowest shape that produces one: a class implementing a generic interface at a concrete
/// argument. `accept(Object)` bridges to `accept(String)`.
#[test]
fn an_erased_bridge_is_byte_identical_to_kotlinc() {
    let src = "interface Sink<T> {\n\
               \x20   fun accept(item: T)\n\
               }\n\
               \n\
               class StringSink : Sink<String> {\n\
               \x20   override fun accept(item: String) {}\n\
               }\n";
    let Some(result) = common::byte_diff_against_kotlinc("ErasedBridge", src, "StringSink") else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    result.expect("StringSink byte-identical to kotlinc");
}

/// Two parameters, so the names cannot come out right by accident: a bridge that took them from
/// its own position, or reused one spelling, would order them `key`, `value` only by luck.
#[test]
fn a_bridge_names_both_of_its_parameters() {
    let src = "interface Store<K, V> {\n\
               \x20   fun put(key: K, value: V)\n\
               }\n\
               \n\
               class Note\n\
               \n\
               class NoteStore : Store<String, Note> {\n\
               \x20   override fun put(key: String, value: Note) {}\n\
               }\n";
    let Some(result) = common::byte_diff_against_kotlinc("BridgeParamNames", src, "NoteStore")
    else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    result.expect("NoteStore byte-identical to kotlinc");
}

/// A member-extension receiver is a real physical bridge parameter, between any context prefix and
/// the ordinary value parameters. The stable override edge must retain it explicitly; otherwise the
/// bridge either loses `$this$foo` or pairs the value name with the receiver slot.
#[test]
fn a_member_extension_bridge_keeps_the_receiver_identity() {
    let src = "interface Transformer<T> {\n\
               \x20   fun T.transform(value: T): T\n\
               }\n\
               \n\
               class StringTransformer : Transformer<String> {\n\
               \x20   override fun String.transform(value: String): String = this + value\n\
               }\n";
    // The source has unrelated metadata-shape differences, so compare the complete executable and
    // debug projection. This still covers every instruction, line, and local-table row of both the
    // declaration and its erased bridge.
    assert_code_and_debug_identical("MemberExtensionBridge", src, "StringTransformer");
}

/// An anonymous context parameter is labelled from the bridge's own Kotlin type, the overridden
/// declaration's `T` erased to `Any`: `$context-Any`. The implementation renames it `id` and its type
/// is a value class whose carrier is `Int`, so a label taken from the implementation's parameter, or
/// from its carrier after value-class lowering, comes out wrong.
#[test]
fn a_renamed_anonymous_context_parameter_bridge_keeps_the_overridden_label() {
    let src = "@JvmInline\n\
               value class Id(val v: Int)\n\
               \n\
               interface Reader<T> {\n\
               \x20   context(_: T)\n\
               \x20   fun read(): Int\n\
               }\n\
               \n\
               class IdReader : Reader<Id> {\n\
               \x20   context(id: Id)\n\
               \x20   override fun read(): Int = id.v\n\
               }\n";
    assert_code_and_debug_identical_with_classpath(
        "AnonymousContextBridge",
        src,
        "IdReader",
        &[common::stdlib_jar()],
    );
}

/// Property bridges do not delegate through an `IrFunction`, so their setter parameter cannot get
/// a source name from the function's `FunctionFacts::params`. It still has kotlinc's generated accessor spelling rather than a
/// positional fallback.
#[test]
fn a_property_setter_bridge_uses_its_generated_parameter_name() {
    let src = "interface Box<T> {\n\
               \x20   var item: T\n\
               }\n\
               \n\
               class StringBox : Box<String> {\n\
               \x20   override var item: String = \"\"\n\
               }\n";
    // This source has a known unrelated metadata-flag delta, so compare the complete javap code +
    // line/local-table projection rather than weakening the bridge assertion to substrings.
    assert_code_and_debug_identical("PropertyBridge", src, "StringBox");
}

/// An explicit setter parameter is source identity, not the implicit setter's generated role.
/// Preserve it on the declaration's guard and local table instead of rewriting every setter to
/// `<set-?>`.
#[test]
fn a_custom_property_setter_keeps_its_source_parameter_name() {
    let src = "class Holder {\n\
               \x20   var item: String = \"\"\n\
               \x20       set(replacement) { field = replacement }\n\
               }\n";
    assert_code_and_debug_identical("CustomSetterParameter", src, "Holder");
}

/// An extension accessor's physical method name is a JVM projection. Its receiver local is derived
/// from the semantic property declaration, so getter and setter both use `$this$payload` while the
/// explicit setter value retains its own source identity.
#[test]
fn extension_property_accessors_use_the_property_source_identity() {
    let src = "var String.payload: String\n\
               \x20   get() = this\n\
               \x20   set(replacement) { require(replacement.length == this.length) }\n";
    let classpath = std::sync::Arc::new(krusty::jvm::classpath::Classpath::new(vec![
        common::stdlib_jar(),
        common::jdk_modules(),
    ]));
    let (files, diagnostics) = common::capture_common_ir(
        src,
        "ExtensionPropertyReceiver",
        Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(classpath)
                .expect("JVM provider initialization"),
        ),
    );
    assert_eq!(diagnostics, Vec::<String>::new());
    let [ir] = files.as_slice() else {
        panic!("expected one common-IR file, got {}", files.len());
    };
    let named = ir.source_named_functions().collect::<Vec<_>>();
    assert_eq!(named.len(), 2);
    assert!(named.iter().all(|(_, name)| *name == "payload"));
    assert_code_and_debug_identical(
        "ExtensionPropertyReceiver",
        src,
        "ExtensionPropertyReceiverKt",
    );
}

/// An ANNOTATED class: kotlinc roots the bridge at where the DECLARATION starts, annotations
/// included, not at the class header. The two coincide for an unannotated class, which is why the
/// fixtures above could not tell them apart — and `@Serializable`, `@Entity` and friends put the
/// difference on the hot path for real code.
#[test]
fn an_annotated_class_bridge_is_rooted_at_its_declaration() {
    let src = "annotation class Mark\n\
               \n\
               interface Sink<T> {\n\
               \x20   fun accept(item: T)\n\
               }\n\
               \n\
               @Mark\n\
               class StringSink : Sink<String> {\n\
               \x20   override fun accept(item: String) {}\n\
               }\n";
    let Some(result) = common::byte_diff_against_kotlinc("AnnotatedBridge", src, "StringSink")
    else {
        eprintln!("skipping: reference kotlinc unavailable");
        return;
    };
    result.expect("StringSink byte-identical to kotlinc");
}

/// Plugin-generated targets publish their parameter identities through the same common-IR
/// contract as source functions. Their erased bridges must therefore retain those exact names;
/// inventing positional names such as `p0` would make this complete table differ.
#[test]
fn bridges_to_generated_members_use_their_published_parameter_identities() {
    let (plugin, classpath) = plugin_and_runtime()
        .expect("serialization plugin and pinned runtime are required for bridge debug parity");
    let source = "import kotlinx.serialization.Serializable\n\
                  @Serializable\n\
                  data class LedgerEntry(val amount: Int)\n";
    let comparison = compare_with_kotlinc_plugin(
        "GeneratedBridgeParameterIdentities",
        source,
        "LedgerEntry$$serializer",
        &classpath,
        "25",
        &[format!("-Xplugin={}", plugin.display())],
    )
    .expect("reference kotlinc and javap are required for bridge debug parity");

    for (method, descriptor, expected_names) in [
        (
            "serialize",
            "(Lkotlinx/serialization/encoding/Encoder;Ljava/lang/Object;)V",
            &["this", "encoder", "value"][..],
        ),
        (
            "deserialize",
            "(Lkotlinx/serialization/encoding/Decoder;)Ljava/lang/Object;",
            &["this", "decoder"][..],
        ),
    ] {
        let reference = krusty::jvm::classreader::read_method_code(
            &comparison.reference_bytes,
            method,
            descriptor,
        )
        .unwrap_or_else(|| panic!("kotlinc must emit {method}{descriptor}"));
        let actual = krusty::jvm::classreader::read_method_code(
            &comparison.krusty_bytes,
            method,
            descriptor,
        )
        .unwrap_or_else(|| panic!("krusty must emit {method}{descriptor}"));
        assert_eq!(
            reference
                .locals
                .iter()
                .map(|local| local.name.as_str())
                .collect::<Vec<_>>(),
            expected_names,
            "kotlinc's exact {method} local identities"
        );
        assert_eq!(
            actual.locals, reference.locals,
            "complete {method} LocalVariableTable"
        );
    }
}

/// The override renames the parameter; the bridge keeps the overridden declaration's `item`.
#[test]
fn a_bridge_names_its_parameters_after_the_overridden_declaration() {
    let src = "class Token(val raw: Int)\n\
               \n\
               interface Sink<T> {\n\
               \x20   fun accept(item: T): T\n\
               }\n\
               \n\
               class Renamed : Sink<Token> {\n\
               \x20   override fun accept(text: Token): Token = text\n\
               }\n";
    common::byte_diff_against_kotlinc("RenamedBridgeParameter", src, "Renamed")
        .expect("reference kotlinc is provisioned")
        .expect("Renamed byte-identical to kotlinc");
}

/// The overridden declaration two rungs up names the bridge's parameter, not the nearer abstract
/// class that only inherits it.
#[test]
fn an_inherited_bridge_names_its_parameters_after_the_declaring_supertype() {
    let src = "class Token(val raw: Int)\n\
               \n\
               abstract class Base<T> {\n\
               \x20   abstract fun take(first: T): T\n\
               }\n\
               \n\
               abstract class Middle : Base<Token>()\n\
               \n\
               class Leaf : Middle() {\n\
               \x20   override fun take(other: Token): Token = other\n\
               }\n";
    common::byte_diff_against_kotlinc("InheritedBridgeParameter", src, "Leaf")
        .expect("reference kotlinc is provisioned")
        .expect("Leaf byte-identical to kotlinc");
}

/// A context parameter is named after the overridden declaration too: the bridge takes `scope`,
/// the override `outer`.
#[test]
fn a_bridge_names_its_context_parameter_after_the_overridden_declaration() {
    let src = "class Scope(val marker: Int)\n\
               class Token(val raw: Int)\n\
               \n\
               interface Renderer<T> {\n\
               \x20   context(scope: Scope)\n\
               \x20   fun render(item: T): T\n\
               }\n\
               \n\
               class Upper : Renderer<Token> {\n\
               \x20   context(outer: Scope)\n\
               \x20   override fun render(text: Token): Token { outer.marker; return text }\n\
               }\n";
    assert_code_and_debug_identical("RenamedContextBridgeParameter", src, "Upper");
}

/// A bridge's anonymous context parameter is labelled after the OVERRIDDEN declaration's type, not
/// the override's. Here the override's context is a value class over `Int`, realized as an `int`
/// carrier, while the bridge carries `Base<T>`'s `T` and kotlinc labels it `$context-Any`.
#[test]
fn a_bridge_labels_an_anonymous_context_parameter_after_the_overridden_declaration() {
    const SRC: &str = "@JvmInline value class Id(val raw: Int)\n\
interface Base<T> {\n\
    context(_: T) fun label(x: Int): Int\n\
}\n\
class Impl : Base<Id> {\n\
    context(_: Id) override fun label(x: Int): Int = x\n\
}\n";
    common::assert_class_code_matches_kotlinc("ValueClassContextBridge", SRC, "Impl");
}

/// An anonymous context parameter of a type-parameter type is labelled after the parameter's upper
/// bound: `$context-Any` unbounded, `$context-Textual` under `T : Textual`.
#[test]
fn an_anonymous_context_parameter_of_a_type_parameter_is_labelled_after_its_bound() {
    const SRC: &str = "interface Textual\n\
class Holder<T> {\n\
    context(_: T) fun held(): Int = 1\n\
}\n\
context(_: T) fun <T> free(): Int = 2\n\
context(_: T?) fun <T : Textual> bounded(): Int = 3\n";
    for class in ["Holder", "TypeParameterContextLabelKt"] {
        common::assert_class_code_matches_kotlinc("TypeParameterContextLabel", SRC, class);
    }
}
