//! Stable post-solver classification of top-level callable conflicts, and the selection of each
//! source unit's Kotlin `main` entry point, which is part of that classification.

use super::super::*;
use crate::fir::DeclarationId;
use crate::program_entry::MainEntryParameters;
use std::collections::BTreeMap;

/// Classify top-level overload conflicts after the compact signature graph has finalized every
/// inferred result, and record each source unit's selected entry point in `index`. This is part of
/// Pass 1: it consumes stable declaration headers and semantic signatures only, emits diagnostics,
/// and leaves no diagnostic origin or temporary graph state for Pass 2.
pub(crate) fn finalize_streamed_top_level_conflicts(
    headers: &crate::fir::StreamedHeaderModule,
    index: &mut crate::fir::ResolvedModuleIndex,
    table: &mut SymbolTable,
    diags: &mut DiagSink,
) {
    #[derive(Clone)]
    struct Entry {
        declaration: DeclarationId,
        source: u32,
        name: String,
        signature: Signature,
        entry_point: Option<MainEntryParameters>,
        box_entry: bool,
    }

    let mut entries = Vec::new();
    for stub in headers.stubs.iter().filter(|stub| {
        stub.kind == crate::fir::DeclarationKind::Function
            // An `expect` and the `actual` replacing it are one declaration, not two overloads.
            && !table.source_fragments.is_replaced_expect(stub.id)
            && headers
                .declarations
                .anchor(stub.id)
                .is_some_and(|anchor| anchor.owner.is_none())
    }) {
        let Some(name) = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name))
        else {
            continue;
        };
        let signature = table
            .funs
            .get(name)
            .into_iter()
            .flatten()
            .chain(
                table
                    .ext_funs
                    .get(name)
                    .into_iter()
                    .flat_map(HashMap::values)
                    .flatten(),
            )
            .find(|signature| signature.stable_declaration == Some(stub.id))
            .cloned();
        let Some(signature) = signature else {
            continue;
        };
        let header = streamed_callable_header_by_declaration(headers, stub.id)
            .expect("a top-level function must retain its compact callable header");
        let shape = crate::fir::MainEntryShape {
            name,
            has_extension_receiver: header.receiver.is_some(),
            type_parameter_count: header.type_parameters.len(),
            context_parameter_count: header.context_count,
            parameters: &signature.params,
            result: signature.ret,
        };
        let entry_point = shape.entry_parameters();
        let box_entry = shape.is_box_entry(|result| {
            crate::fir::result_is_string_in_source(index, &*table.libraries, stub.source, result)
        });
        entries.push(Entry {
            declaration: stub.id,
            source: stub.source.raw(),
            name: name.to_string(),
            signature,
            entry_point,
            box_entry,
        });
    }

    // A member function's signature origin travels to common IR as a top-level one's does, for
    // the plugins that locate a member declaration in its source.
    for stub in headers.stubs.iter().filter(|stub| {
        stub.kind == crate::fir::DeclarationKind::Function
            && headers
                .declarations
                .anchor(stub.id)
                .is_some_and(|anchor| anchor.owner.is_some())
    }) {
        if let Some(span) = streamed_callable_signature_span(headers, stub.id) {
            index.publish_callable_signature_span(stub.id, span);
        }
        if let Some(spans) = headers.callable_parameter_spans(stub.id) {
            index.publish_callable_parameter_spans(stub.id, spans);
        }
    }
    let mut functions = Vec::with_capacity(entries.len());
    for entry in &entries {
        let span = streamed_callable_signature_span(headers, entry.declaration)
            .expect("a top-level callable must retain its signature origin");
        index.publish_callable_signature_span(entry.declaration, span);
        let spans = headers
            .callable_parameter_spans(entry.declaration)
            .expect("a top-level callable must retain its parameters' source ranges");
        index.publish_callable_parameter_spans(entry.declaration, spans);
        let header = streamed_callable_header_by_declaration(headers, entry.declaration)
            .expect("a top-level function must retain its compact callable header");
        let Some(key) = TopLevelFunctionConflictKey::from_signature(
            &entry.signature,
            entry.name.clone(),
            header.type_parameters.len(),
        ) else {
            continue;
        };
        functions.push(TopLevelFunctionConflictRegistration {
            key,
            declaration: TopLevelFunctionConflictDecl {
                file: entry.source,
                declaration: TopLevelFunctionConflictDeclaration::Stable(entry.declaration),
                diagnostic_span: span,
            },
            private: entry.signature.visibility.is_private(),
            entry_point: entry.entry_point.is_some(),
        });
    }
    commit_package_overload_conflicts(headers, index, table, functions, diags);
    publish_entry_points(
        index,
        entries.iter().filter_map(|entry| {
            let parameters = entry.entry_point?;
            Some((entry.source, entry.declaration, parameters))
        }),
    );
    publish_box_entries(
        index,
        entries
            .iter()
            .filter(|entry| entry.box_entry)
            .map(|entry| (entry.source, entry.declaration)),
    );
    table.conflicting_top_level_key_by_source.clear();
    for entry in entries {
        let Some(source_declaration) = entry.signature.source_decl else {
            continue;
        };
        let header = streamed_callable_header_by_declaration(headers, entry.declaration)
            .expect("a top-level function must retain its compact callable header");
        let Some(key) = TopLevelFunctionConflictKey::from_signature(
            &entry.signature,
            entry.name,
            header.type_parameters.len(),
        ) else {
            continue;
        };
        let local = entry.signature.visibility.is_private() || entry.entry_point.is_some();
        let retained_for_recovery = table
            .conflicting_top_level_candidates
            .get(&key)
            .is_some_and(|candidates| !local || candidates.by_file.contains_key(&entry.source));
        if retained_for_recovery {
            table
                .conflicting_top_level_key_by_source
                .insert((entry.source, source_declaration.0), key);
        }
    }
}

/// Select each source unit's entry point among its `main` candidates: `main(args)` when the unit
/// declares it, otherwise `main()`. Two candidates of one form are conflicting overloads the
/// classification above has just reported, so such a unit records no entry.
fn publish_entry_points(
    index: &mut crate::fir::ResolvedModuleIndex,
    candidates: impl Iterator<Item = (u32, DeclarationId, MainEntryParameters)>,
) {
    let mut by_source = BTreeMap::<u32, (Vec<DeclarationId>, Vec<DeclarationId>)>::new();
    for (source, declaration, parameters) in candidates {
        let (arguments, parameterless) = by_source.entry(source).or_default();
        match parameters {
            MainEntryParameters::Arguments => arguments.push(declaration),
            MainEntryParameters::None => parameterless.push(declaration),
        }
    }
    for (source, (arguments, parameterless)) in by_source {
        let (declarations, parameters) = if arguments.is_empty() {
            (parameterless, MainEntryParameters::None)
        } else {
            (arguments, MainEntryParameters::Arguments)
        };
        let [declaration] = declarations[..] else {
            continue;
        };
        let callable = index
            .callable_for_declaration(declaration)
            .expect("a finalized top-level function has a callable header")
            .id;
        index.publish_source_entry_point(
            crate::fir::SourceFileId::from_raw(source),
            crate::fir::ResolvedEntryPoint {
                callable,
                parameters,
            },
        );
    }
}

/// Select each source unit's `fun box(): String`. Two in one unit are conflicting overloads the
/// classification above has just reported, so such a unit records none.
fn publish_box_entries(
    index: &mut crate::fir::ResolvedModuleIndex,
    candidates: impl Iterator<Item = (u32, DeclarationId)>,
) {
    let mut by_source = BTreeMap::<u32, Vec<DeclarationId>>::new();
    for (source, declaration) in candidates {
        by_source.entry(source).or_default().push(declaration);
    }
    for (source, declarations) in by_source {
        let [declaration] = declarations[..] else {
            continue;
        };
        let callable = index
            .callable_for_declaration(declaration)
            .expect("a finalized top-level function has a callable header")
            .id;
        index.publish_source_box_entry(crate::fir::SourceFileId::from_raw(source), callable);
    }
}
