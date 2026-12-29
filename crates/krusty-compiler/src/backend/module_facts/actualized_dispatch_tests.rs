//! The dispatch plan consumes physical classifier identities from the checked fragment graph.

use super::BackendModuleFacts;
use crate::diag::DiagSink;
use crate::features::{LangFeatures, Session};
use crate::frontend::{analyze_source_set_in, PlatformProvider, SourceInput};
use crate::libraries::EmptySymbolSource;
use crate::source::SourceFragment;
use crate::types::type_name;

#[test]
fn common_dispatch_plan_uses_actualized_supers_and_override_owners() {
    let common = r#"
        expect open class Parent() { open fun inherited(): Int }
        expect interface Face { fun answer(): Int }

        interface DerivedFace : Face { override fun answer(): Int = 1 }
        class Derived : Parent() { override fun inherited(): Int = 2 }
    "#;
    let platform = r#"
        open class PlatformParent { open fun inherited(): Int = 3 }
        interface PlatformFace { fun answer(): Int }
        actual typealias Parent = PlatformParent
        actual typealias Face = PlatformFace
    "#;
    let inputs = [
        SourceInput::kotlin(common)
            .with_file_stem("Common")
            .common()
            .with_fragment(SourceFragment::new(0, [])),
        SourceInput::kotlin(platform)
            .with_file_stem("Platform")
            .with_fragment(SourceFragment::new(1, [0])),
    ];
    let mut features = LangFeatures::default();
    features.enable("MultiPlatformProjects");
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in(
        &inputs,
        PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::from(features),
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("streamed module")
        .module
        .index();
    let facts = BackendModuleFacts::from_resolved_index(index)
        .expect("checked module facts")
        .with_classes(index, &|_| true);
    let plan = facts.classes();
    let class = plan.class(type_name("Derived")).expect("derived class");
    let (_, interface) = plan
        .interfaces()
        .find(|(name, _)| *name == type_name("DerivedFace"))
        .expect("derived interface");
    let override_owners =
        |edges: &[crate::backend::class_tables::module_classes::ModuleFunctionOverride]| {
            edges
                .iter()
                .map(|edge| edge.overridden_owner)
                .collect::<Vec<_>>()
        };
    let expected_parent = type_name("PlatformParent");
    let expected_face = type_name("PlatformFace");
    assert_eq!(class.superclass, Some(expected_parent));
    assert_eq!(&*interface.interfaces, &[expected_face]);
    assert_eq!(
        override_owners(&class.function_overrides),
        [expected_parent]
    );
    assert_eq!(
        override_owners(&interface.function_overrides),
        [expected_face]
    );
    assert!(!plan
        .classifier_names()
        .any(|name| name == type_name("Parent") || name == type_name("Face")));
}
