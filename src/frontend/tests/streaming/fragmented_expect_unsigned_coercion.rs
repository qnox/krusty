use super::*;

/// A platform fragment sees `expect class Unsigned` as the `UInt` its `actual typealias`
/// names, so an `@ImplicitIntegerCoercion` parameter the common source declares with the expect
/// type takes a signed integer literal there.
#[test]
fn a_platform_fragment_coerces_a_signed_literal_to_an_actualized_expect_unsigned() {
    let common = crate::source::SourceFragment::new(0, []);
    let platform = crate::source::SourceFragment::new(1, [0]);
    let inputs = [
        SourceInput::kotlin(
            "// LANGUAGE: +MultiPlatformProjects +ImplicitSignedToUnsignedIntegerConversion\n\
             // ALLOW_KOTLIN_PACKAGE\n\
             package kotlin.internal\n\
             annotation class ImplicitIntegerCoercion\n\
             expect class Signed\n\
             expect class Unsigned\n\
             class FooUnsigned(@ImplicitIntegerCoercion x: Unsigned)\n",
        )
        .with_file_stem("Common")
        .common()
        .with_fragment(common),
        SourceInput::kotlin(
            "package kotlin.internal\n\
             actual typealias Signed = Int\n\
             actual typealias Unsigned = UInt\n\
             fun box() { FooUnsigned(42) }\n",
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
