use super::*;

/// An `expect` property with context parameters has no backing field, so it is not rejected for
/// lacking an accessor body; its `actual` supplies the getter.
#[test]
fn an_expect_context_property_in_a_fragmented_common_source_has_no_backing_field() {
    let common = crate::source::SourceFragment::new(0, []);
    let platform = crate::source::SourceFragment::new(1, [0]);
    let inputs = [
        SourceInput::kotlin(
            "// LANGUAGE: +MultiPlatformProjects, +ContextParameters\n\
             context(a: String)\nexpect fun foo(): String\n\
             context(a: String)\nexpect val bar: String\n",
        )
        .with_file_stem("Common")
        .common()
        .with_fragment(common),
        SourceInput::kotlin(
            "context(a: String)\nactual fun foo(): String { return a }\n\
             context(a: String)\nactual val bar: String\n    get() = a\n",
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
