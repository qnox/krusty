use super::*;

#[test]
fn a_fragmented_expect_and_its_actual_extension_property_are_one_declaration() {
    let common = crate::source::SourceFragment::new(0, []);
    let platform = crate::source::SourceFragment::new(1, [0]);
    let inputs = [
        SourceInput::kotlin(
            "// LANGUAGE: +MultiPlatformProjects\n\
             expect val Char.tag: String\n\
             fun common(): String = 'O'.tag\n",
        )
        .with_file_stem("Common")
        .common()
        .with_fragment(common),
        SourceInput::kotlin(
            "actual val Char.tag: String get() = toString()\n\
             fun box(): String = common() + 'K'.tag\n",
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

#[test]
fn actualization_selects_overloads_through_an_actual_typealias() {
    let inputs = [
        SourceInput::kotlin(
            "// LANGUAGE: +MultiPlatformProjects\n\
             expect class S\n\
             expect fun f(value: S): S\n\
             expect fun f(value: Int): Int\n\
             expect val S.tag: S\n\
             expect val Int.tag: Int\n\
             fun common(value: S): S = f(value).tag\n",
        )
        .with_file_stem("Common")
        .common(),
        SourceInput::kotlin(
            "actual fun f(value: String): String = value\n\
             actual fun f(value: Int): Int = value\n\
             actual val String.tag: String get() = this\n\
             actual val Int.tag: Int get() = this\n\
             actual typealias S = String\n\
             fun box(): String = common(\"OK\")\n",
        )
        .with_file_stem("Platform"),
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

#[test]
fn two_fragmented_expect_extension_properties_still_conflict_with_each_other() {
    let common = crate::source::SourceFragment::new(0, []);
    let platform = crate::source::SourceFragment::new(1, [0]);
    let inputs = [
        SourceInput::kotlin(
            "// LANGUAGE: +MultiPlatformProjects\n\
             expect val Char.tag: String\n\
             expect val Char.tag: String\n",
        )
        .with_file_stem("Common")
        .common()
        .with_fragment(common),
        SourceInput::kotlin("actual val Char.tag: String get() = toString()\n")
            .with_file_stem("Platform")
            .with_fragment(platform),
    ];
    let mut diagnostics = DiagSink::new();
    let _analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::from(LangFeatures::from_source(inputs[0].text)),
        |_, _| {},
        &mut diagnostics,
    );

    let messages = diagnostics
        .diags
        .iter()
        .map(|diagnostic| diagnostic.msg.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        messages,
        ["krusty: conflicting extension property 'tag' (same erased receiver)"]
    );
}
