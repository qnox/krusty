use super::*;

#[test]
fn one_source_view_builds_each_module_symbol_record_once() {
    use crate::symbol_source::{SymbolNamespace, SymbolSource};

    let inputs = [SourceInput::kotlin(
        "class Box\nfun make(): Box = Box()\nfun make(size: Int): Box = Box()\n",
    )
    .with_file_stem("Records")];
    let mut diagnostics = DiagSink::default();
    let analysis = analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("the module must be retained in Pass 1")
        .module
        .index();
    let cache = crate::fir::StreamedModuleProjectionCache::default();
    let package = SymbolNamespace::Package(crate::types::TypeName::ROOT);
    let first = crate::fir::StreamedModuleSymbols::for_file_with_cache(index, 0, &cache);
    let classifier_before = first.classifier_symbols(package, "Box");
    let record = first.symbols(package, "make");
    assert_eq!(record.callables.functions().len(), 2);

    let again = crate::fir::StreamedModuleSymbols::for_file_with_cache(index, 0, &cache);
    assert!(std::sync::Arc::ptr_eq(
        &record,
        &again.symbols(package, "make")
    ));
    let classifier_record = again.symbols(package, "Box");
    let classifier_after = again.classifier_symbols(package, "Box");
    for facet in [classifier_before, classifier_after] {
        assert_eq!(facet.classifier_name, classifier_record.classifier_name);
        assert!(std::sync::Arc::ptr_eq(
            facet.classifier.as_ref().expect("the class is declared"),
            classifier_record
                .classifier
                .as_ref()
                .expect("the class is declared"),
        ));
    }
}
