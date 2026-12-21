use crate::diag::{DiagSink, Severity};
use crate::fir::{
    FirBody, FirCapturedReceiver, FirExprId, FirExprKind, FirLocalClassCaptureSource, SourceFileId,
};
use crate::types::{CapturedContextKind, Ty};

fn retained_inline_body(source: &str) -> FirBody {
    let inputs = [crate::source::SourceInput::kotlin(source).with_file_stem("PublishedCapture")];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &crate::features::Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    assert!(analysis.files.is_empty());
    assert!(analysis.types.is_empty());
    let streamed = analysis
        .streamed
        .expect("Pass 1 retains the inline declaration");
    let bodies = streamed
        .module
        .inline_bodies()
        .bodies_for_source(streamed.module.index(), SourceFileId::from_raw(0));
    let [(_, body)] = bodies.as_slice() else {
        panic!("one retained inline body expected: {bodies:?}")
    };
    body.clone()
}

fn anonymous_object(body: &FirBody) -> &crate::fir::FirAnonymousObject {
    let objects = (0..body.expression_count())
        .filter_map(
            |raw| match &body.expr(FirExprId::from_raw(raw as u32))?.kind {
                FirExprKind::AnonymousObject(object) => Some(object),
                _ => None,
            },
        )
        .collect::<Vec<_>>();
    let [object] = objects.as_slice() else {
        panic!("one anonymous construction expected: {objects:?}")
    };
    object
}

#[test]
fn published_inline_capture_keeps_its_selected_value_and_member_storage() {
    let body = retained_inline_body(
        "interface Value { fun read(): Int }\n\
         inline fun make(crossinline value: () -> Int): Value = object : Value {\n\
             override fun read(): Int = value()\n\
         }\n",
    );
    let object = anonymous_object(&body);
    let [capture] = object.captures.as_ref() else {
        panic!("one selected capture expected: {:?}", object.captures)
    };
    assert_eq!(capture.ty.get(), Ty::fun(vec![], Ty::Int));
    assert_eq!(
        capture.source,
        FirLocalClassCaptureSource::Value(body.parameters()[0].value)
    );
    assert!(capture.stored);
    assert!(!capture.shared_cell);
    let reads = body
        .inline_nested_declaration_bodies()
        .iter()
        .flat_map(|member| {
            (0..member.expression_count()).filter_map(move |raw| {
                match &member.expr(FirExprId::from_raw(raw as u32))?.kind {
                    FirExprKind::ClassStorageRead { owner, field } => Some((*owner, *field)),
                    _ => None,
                }
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(reads, [(object.declaration, 0)]);
}

#[test]
fn published_inline_empty_selection_does_not_capture_an_unused_enclosing_value() {
    let body = retained_inline_body(
        "interface Value { fun read(): Int }\n\
         inline fun make(value: Int): Value = object : Value {\n\
             override fun read(): Int = 1\n\
         }\n",
    );
    assert_eq!(body.parameters().len(), 1);
    let object = anonymous_object(&body);
    assert!(object.captures.is_empty(), "{object:?}");
    let reads = body
        .inline_nested_declaration_bodies()
        .iter()
        .flat_map(|member| {
            (0..member.expression_count()).filter_map(move |raw| {
                match &member.expr(FirExprId::from_raw(raw as u32))?.kind {
                    FirExprKind::ClassStorageRead { owner, field } => Some((*owner, *field)),
                    _ => None,
                }
            })
        })
        .collect::<Vec<_>>();
    assert!(reads.is_empty(), "{reads:?}");
}

#[test]
fn published_replay_refreshes_parameter_and_local_bindings_after_unrelated_declarations() {
    let source = include_str!("../../../tests/box_regressions/PublishedInlineCaptureBindings.kt");
    let body = retained_inline_body(source);
    let object = anonymous_object(&body);
    assert_eq!(object.captures.len(), 2);
    assert_eq!(
        object
            .captures
            .iter()
            .filter(|capture| capture.source
                == FirLocalClassCaptureSource::Value(body.parameters()[0].value))
            .count(),
        1
    );
    assert!(object
        .captures
        .iter()
        .all(|capture| capture.stored && !capture.shared_cell));
    let fields = body
        .inline_nested_declaration_bodies()
        .iter()
        .flat_map(|member| {
            (0..member.expression_count()).filter_map(move |raw| {
                match &member.expr(FirExprId::from_raw(raw as u32))?.kind {
                    FirExprKind::ClassStorageRead { owner, field } => Some((*owner, *field)),
                    _ => None,
                }
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(fields, [(object.declaration, 0), (object.declaration, 1)]);
}

#[test]
fn an_unresolved_context_receiver_is_not_published_as_a_lambda() {
    let failed = super::published_context_receiver(CapturedContextKind::Anonymous, [Ty::Error], 0);
    assert!(
        !matches!(failed, Some(FirCapturedReceiver::Lambda(_))),
        "a failed context type is not a lambda receiver: {failed:?}"
    );
    assert!(
        failed.is_none(),
        "an unpublishable context receiver is omitted"
    );
    let published =
        super::published_context_receiver(CapturedContextKind::Anonymous, [Ty::String], 0);
    assert!(
        matches!(published, Some(FirCapturedReceiver::Context { .. })),
        "a resolved context receiver keeps its context kind: {published:?}"
    );

    let source = "context(_: Missing)\nfun f() = object {}\n";
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set(
        &[source],
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &mut diagnostics,
    );
    assert!(
        diagnostics
            .diags
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error),
        "the unresolved context type keeps its frontend diagnostic"
    );
    let info = analysis
        .types
        .first()
        .and_then(Option::as_ref)
        .expect("the unresolved type still publishes the checked captures");
    let captures = info
        .anonymous_object_captures_by_construction
        .values()
        .chain(info.anonymous_object_captures_by_class.values())
        .chain(info.local_class_captures_by_class.values());
    for captures in captures {
        assert!(
            captures.iter().all(|capture| {
                !matches!(capture.receiver, Some(FirCapturedReceiver::Lambda(_)))
            }),
            "a failed context receiver was published as a lambda"
        );
    }
}

#[test]
fn inline_capture_discovery_handles_compacted_siblings_with_sam_conversion() {
    let body = retained_inline_body(
        "fun interface IntSupplier { fun get(): Int }\n\
         interface Value { fun read(): Int }\n\
         fun ordinary(x: Int): Int = x + 1\n\
         fun callSupplier(s: IntSupplier): Int = s.get()\n\
         inline fun make(seed: Int, noinline provider: () -> Int): Value {\n\
             val converted = callSupplier(provider)\n\
             return object : Value {\n\
                 override fun read(): Int = seed + converted\n\
             }\n\
         }\n",
    );
    let object = anonymous_object(&body);
    assert_eq!(object.captures.len(), 2, "{:?}", object.captures);
    assert!(
        object.captures.iter().all(|capture| capture.stored),
        "expected both captured values stored: {:?}",
        object.captures
    );
    let captured_sources = object
        .captures
        .iter()
        .map(|capture| capture.source.clone())
        .collect::<Vec<_>>();
    assert!(
        captured_sources.contains(&FirLocalClassCaptureSource::Value(
            body.parameters()[0].value
        )),
        "expected `seed` parameter capture in {captured_sources:?}"
    );
}

struct ContractIntrinsicPlatform;

impl crate::libraries::SemanticPlatform for ContractIntrinsicPlatform {
    fn is_erased_contract_callable(&self, callable: &crate::libraries::LibraryCallable) -> bool {
        callable.owner == crate::types::type_name("contracts/ContractKt")
            && callable.name == "contract"
    }
}

impl crate::symbol_source::SymbolSource for ContractIntrinsicPlatform {
    fn package_exists(&self, parent: crate::types::TypeName, name: &str) -> bool {
        parent == crate::types::TypeName::ROOT && name == "contracts"
    }

    fn symbols(
        &self,
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
        if namespace
            == crate::symbol_source::SymbolNamespace::Package(crate::types::type_name("contracts"))
            && name == "contract"
        {
            let owner = crate::types::type_name("contracts/ContractKt");
            let callable = crate::libraries::LibraryCallable::library(
                owner,
                "contract",
                vec![Ty::fun(vec![], Ty::Unit)],
                Ty::Unit,
                Ty::Unit,
                "(Lkotlin/jvm/functions/Function0;)V",
            );
            return std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                callables: crate::libraries::Callables::Functions(crate::libraries::FunctionSet {
                    overloads: vec![crate::libraries::FunctionInfo::plain(
                        crate::libraries::FnKind::TopLevel,
                        None,
                        callable,
                    )],
                }),
                importable_declaration: true,
                ..crate::libraries::ResolvedSymbols::default()
            });
        }
        std::sync::Arc::new(crate::libraries::ResolvedSymbols::default())
    }
}

#[test]
fn inline_capture_discovery_settles_anonymous_ordinal_past_contract() {
    let source = "import contracts.contract\n\
         interface Value { fun read(): Int }\n\
         fun ordinarySibling(x: Int): Int = x + 1\n\
         inline fun buildWithContract(seed: Int, block: () -> Int): Value {\n\
             contract { }\n\
             val computed = block()\n\
             return object : Value {\n\
                 override fun read(): Int = seed + computed\n\
             }\n\
         }\n";
    let inputs = [crate::source::SourceInput::kotlin(source).with_file_stem("ContractOrdinal")];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(ContractIntrinsicPlatform)),
        &crate::features::Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let streamed = analysis
        .streamed
        .expect("Pass 1 retains the inline declaration");
    let bodies = streamed
        .module
        .inline_bodies()
        .bodies_for_source(streamed.module.index(), SourceFileId::from_raw(0));
    let [(_, body)] = bodies.as_slice() else {
        panic!("one retained inline body expected: {bodies:?}")
    };
    let object = anonymous_object(body);
    let settled = body
        .settled_class_name(object.declaration)
        .expect("inline anonymous object publishes settled class name");
    assert_eq!(settled.segments.as_ref(), ["buildWithContract"]);
    assert_eq!(settled.ordinal, Some(1));
}
