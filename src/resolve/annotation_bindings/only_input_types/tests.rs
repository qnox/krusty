//! `@kotlin.internal.OnlyInputTypes` on a written type parameter is published by the annotation's
//! qualified identity.

use crate::diag::DiagSink;
use crate::features::Session;
use crate::libraries::EmptySymbolSource;
use crate::source::SourceInput;

#[test]
fn only_input_types_is_published_by_the_annotation_identity_not_its_spelling() {
    let annotation =
        SourceInput::kotlin("package kotlin.internal\nannotation class OnlyInputTypes\n")
            .with_file_stem("OnlyInputTypesAnnotation");
    let user = SourceInput::kotlin(
        r#"
        import kotlin.internal.OnlyInputTypes
        import kotlin.internal.OnlyInputTypes as Renamed

        fun <@OnlyInputTypes T, U> imported(first: T, second: T, other: U) {}
        fun <@Renamed T> renamed(value: T) {}
        fun <@kotlin.internal.OnlyInputTypes T> qualified(value: T) {}
        fun <@other.OnlyInputTypes T> lookalike(value: T) {}
        fun <T> plain(value: T) {}
        "#,
    )
    .with_file_stem("OnlyInputTypesUser");
    let lookalike = SourceInput::kotlin("package other\nannotation class OnlyInputTypes\n")
        .with_file_stem("OtherOnlyInputTypes");
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[annotation, lookalike, user],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    let index = analysis
        .streamed
        .as_ref()
        .expect("the declarations must finalize in Pass 1")
        .module
        .index();
    let flags = (0..index.declaration_count())
        .filter_map(|raw| {
            let declaration = crate::fir::DeclarationId::from_raw(raw as u32);
            let first = index
                .type_parameter_header(index.type_parameter(declaration, 0)?)?
                .flags;
            let second = index
                .type_parameter(declaration, 1)
                .and_then(|parameter| index.type_parameter_header(parameter))
                .map(|header| header.flags.is_only_input_types());
            Some((first.is_only_input_types(), second))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        flags,
        [
            (true, Some(false)),
            (true, None),
            (true, None),
            (false, None),
            (false, None)
        ]
    );
}
