use super::*;

#[test]
fn a_common_fragment_sees_an_actual_class_through_its_own_expect_when_a_refining_fragment_redeclares_it(
) {
    let common = crate::source::SourceFragment::new(0, []);
    let intermediate = crate::source::SourceFragment::new(1, [0]);
    let platform = crate::source::SourceFragment::new(2, [0, 1]);
    let inputs = [
        SourceInput::kotlin(
            "// LANGUAGE: +MultiPlatformProjects +ExpectRefinement\n\
             expect class Foo {\n    fun foo(): String\n}\n\
             fun common(foo: Foo): String = foo.foo()\n",
        )
        .with_file_stem("Common")
        .common()
        .with_fragment(common),
        SourceInput::kotlin(
            "@OptIn(kotlin.ExperimentalMultiplatform::class)\n\
             @kotlin.experimental.ExpectRefinement\n\
             expect class Foo {\n    fun foo(): String\n    fun bar(): String\n}\n\
             fun intermediate(foo: Foo): String = foo.bar()\n",
        )
        .with_file_stem("Intermediate")
        .common()
        .with_fragment(intermediate),
        SourceInput::kotlin(
            "actual class Foo {\n    actual fun foo(): String = \"O\"\n    actual fun bar(): String = \"K\"\n}\n\
             fun box(): String = common(Foo()) + intermediate(Foo())\n",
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
