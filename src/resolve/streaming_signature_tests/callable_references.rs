use crate::diag::DiagSink;
use crate::features::Session;
use crate::source::SourceInput;

#[test]
fn f_bounded_enum_property_reference_in_inferred_signature_has_no_diagnostics_on_2_5() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let source = r#"
inline fun <reified T : Enum<T>, V> ((T) -> V).find(value: V): T? {
    return enumValues<T>().firstOrNull { this(it) == value }
}

enum class Animal(val string: String) {
    Cat("cat"),
    Dog("dog");

    companion object {
        fun fromString(string: String) = Animal::string.find(string)
            ?: throw IllegalArgumentException("Bad animal: '$string'")
    }
}

fun <T : Enum<T>> g(f: (T) -> String): T? = null
fun <T : Enum<T>> gNotNull(f: (T) -> String): T = null!!
fun <K> sel(x: K, y: K): K = x

fun f1() = g(Animal::string) ?: throw Exception()
fun f2() = sel(gNotNull(Animal::string), throw Exception())
"#;
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let inputs = [SourceInput::kotlin(source).with_file_stem("FBoundedEnumRef")];
    let settings = crate::language_settings::LanguageSettings::for_release(
        crate::kotlin_version::KotlinVersion::V2_5_0,
        crate::language_version::LanguageVersion::V2_5,
        None,
        &[],
    )
    .expect("Kotlin 2.5.0 settings");
    let session = Session::new(settings.features, Session::DEFAULT_MODULE_NAME);
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath)
                .expect("JVM provider initialization"),
        )),
        &session,
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    assert!(analysis.streamed.is_some());
}

#[test]
fn member_property_reference_mismatch_propagates_signature_diagnostic() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let source = r#"
class Boxed(val label: String)
fun take(f: (Int) -> String): Int = 0
fun inferred() = take(Boxed::label)
"#;
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let inputs = [SourceInput::kotlin(source).with_file_stem("PropRefMismatch")];
    let settings = crate::language_settings::LanguageSettings::for_release(
        crate::kotlin_version::KotlinVersion::V2_5_0,
        crate::language_version::LanguageVersion::V2_5,
        None,
        &[],
    )
    .expect("Kotlin 2.5.0 settings");
    let session = Session::new(settings.features, Session::DEFAULT_MODULE_NAME);
    let mut diagnostics = DiagSink::new();
    let _analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath)
                .expect("JVM provider initialization"),
        )),
        &session,
        &mut diagnostics,
    );
    assert_eq!(diagnostics.diags.len(), 1);
    let diagnostic = &diagnostics.diags[0];
    let expected = crate::diagnostic_wording::unresolved_reference("label");
    assert_eq!(
        (
            diagnostic.file,
            diagnostic.span,
            diagnostic.editor_span,
            diagnostic.severity,
            diagnostic.kind,
            diagnostic.name,
            diagnostic.msg.as_str(),
            diagnostic.identity,
        ),
        (
            0,
            crate::diag::Span::new(99, 104),
            None,
            crate::diag::Severity::Error,
            crate::diag::DiagnosticKind::Compiler,
            Some(expected.name),
            expected.message.as_str(),
            None,
        ),
    );
}

#[test]
fn member_property_reference_with_error_property_type_propagates_contextual_failure() {
    let (Some(stdlib), Some(jdk)) = (
        crate::toolchain::stdlib_jar(),
        crate::toolchain::jdk_modules(),
    ) else {
        return;
    };
    let source = r#"
class Boxed(val label: Missing)
fun take(f: (Boxed) -> String): Int = 0
fun inferred() = take(Boxed::label)
"#;
    let classpath = std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
    let inputs = [SourceInput::kotlin(source).with_file_stem("PropRefMissingType")];
    let settings = crate::language_settings::LanguageSettings::for_release(
        crate::kotlin_version::KotlinVersion::V2_5_0,
        crate::language_version::LanguageVersion::V2_5,
        None,
        &[],
    )
    .expect("Kotlin 2.5.0 settings");
    let session = Session::new(settings.features, Session::DEFAULT_MODULE_NAME);
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(
            crate::jvm::jvm_libraries::JvmLibraries::new(classpath)
                .expect("JVM provider initialization"),
        )),
        &session,
        &mut diagnostics,
    );
    assert_eq!(diagnostics.diags.len(), 1);
    let diagnostic = &diagnostics.diags[0];
    let expected = crate::diagnostic_wording::unresolved_reference("Missing");
    assert_eq!(
        (
            diagnostic.file,
            diagnostic.span,
            diagnostic.editor_span,
            diagnostic.severity,
            diagnostic.kind,
            diagnostic.name,
            diagnostic.msg.as_str(),
            diagnostic.identity,
        ),
        (
            0,
            crate::diag::Span::new(24, 31),
            None,
            crate::diag::Severity::Error,
            crate::diag::DiagnosticKind::Compiler,
            Some(expected.name),
            expected.message.as_str(),
            None,
        ),
    );
    let index = analysis
        .streamed
        .as_ref()
        .expect("streamed analysis")
        .module
        .index();
    let inferred = (0..index.declaration_count())
        .map(|raw| crate::fir::DeclarationId::from_raw(raw as u32))
        .find(|declaration| index.declaration_name(*declaration) == Some("inferred"))
        .expect("inferred declaration");
    assert!(index.signature(inferred).is_none());
}
