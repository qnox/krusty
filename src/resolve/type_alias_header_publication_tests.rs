use crate::libraries::{AliasExpansion, ClassifierDeclaration, EmptySymbolSource};
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{type_name, ClassifierDeclarationName, Ty};

#[test]
fn alias_declaration_names_survive_source_header_and_provider_projection() {
    let source = "package alias_source_names\nclass Real\n\
            typealias `Top$Alias` = Real\n\
            class Host { typealias `Nested$Alias` = Real }\n";
    let mut features = crate::features::LangFeatures::new();
    features.enable("NestedTypeAliases");
    let mut diagnostics = crate::diag::DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[crate::source::SourceInput::kotlin(source)],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &crate::features::Session::from(features.clone()),
        &mut diagnostics,
    );
    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    let index = analysis.streamed.as_ref().unwrap().module.index();
    let stable = crate::fir::StreamedModuleSymbols::for_file(index, 0);
    let legacy = crate::module_symbols::ModuleSymbols::new(&analysis.symbols);
    let package = type_name("alias_source_names");
    let owner = type_name("alias_source_names/Host");
    let target = type_name("alias_source_names/Real");
    for (namespace, name, identity, declaration_name) in [
        (
            SymbolNamespace::Package(package),
            "Top$Alias",
            type_name("alias_source_names/Top$Alias"),
            ClassifierDeclarationName::TopLevel {
                package,
                name: "Top$Alias".into(),
            },
        ),
        (
            SymbolNamespace::Classifier(owner),
            "Nested$Alias",
            type_name("alias_source_names/Host/Nested$Alias"),
            ClassifierDeclarationName::Nested {
                owner,
                name: "Nested$Alias".into(),
            },
        ),
    ] {
        let expected = AliasExpansion {
            identity,
            declaration_name: Some(std::sync::Arc::new(declaration_name.clone())),
            target,
            formals: Vec::new(),
            expansion: Ty::obj_name(target),
            expansion_spelling: Default::default(),
        };
        let header = index.type_alias_by_identity(identity).unwrap();
        assert_eq!(header.declaration_name, Some(declaration_name));
        assert_eq!(stable.type_alias_binding(identity), Some(expected.clone()));
        assert_eq!(legacy.type_alias_binding(identity), Some(expected.clone()));
        for provider in [&stable as &dyn SymbolSource, &legacy as &dyn SymbolSource] {
            assert_eq!(
                provider.symbols(namespace, name).classifier_declaration,
                Some(ClassifierDeclaration::TypeAlias(expected.clone()))
            );
        }
    }
}

#[test]
fn an_unknown_alias_declaration_name_does_not_borrow_its_known_target_name() {
    let identity = type_name("alias_unknown_name/Alias");
    let target = type_name("alias_unknown_target/Real");
    let mut symbols = crate::frontend::FrontendSymbols::default();
    symbols.source_alias_fqns.insert(identity, target);
    symbols.source_alias_expansions.insert(
        identity,
        crate::libraries::TypeAliasTemplate {
            declaration_name: None,
            formals: Vec::new(),
            expansion: Ty::obj_name(target),
        },
    );
    let source = crate::module_symbols::ModuleSymbols::new(&symbols);
    assert_eq!(
        source.type_alias_binding(identity),
        Some(AliasExpansion {
            identity,
            declaration_name: None,
            target,
            formals: Vec::new(),
            expansion: Ty::obj_name(target),
            expansion_spelling: Default::default(),
        })
    );
}
