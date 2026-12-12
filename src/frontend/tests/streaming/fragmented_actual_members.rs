use super::*;

#[test]
fn a_fragmented_common_source_sees_the_members_an_actual_class_inherits() {
    let common = crate::source::SourceFragment::new(0, []);
    let platform = crate::source::SourceFragment::new(1, [0]);
    let inputs = [
        SourceInput::kotlin(
            "// LANGUAGE: +MultiPlatformProjects\n\
             expect class A() {\n    fun foo(s: String): String\n    val bar: String\n}\n\
             fun test(s: String): String {\n    val a = A()\n    return a.foo(s) + a.bar\n}\n",
        )
        .with_file_stem("Common")
        .common()
        .with_fragment(common),
        SourceInput::kotlin(
            "open class B {\n    fun foo(s: String) = s\n    val bar: String = \"K\"\n}\n\
             actual class A : B()\n\
             fun box() = test(\"O\")\n",
        )
        .with_file_stem("Platform")
        .with_fragment(platform),
    ];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::from(LangFeatures::from_source(inputs[0].text)),
        |_, _| {},
        &mut diagnostics,
    );

    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let census = crate::compiler::check_frontend_only(analysis, &mut diagnostics);
    assert!(census.failures.is_empty(), "{:?}", census.failures);
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
}
