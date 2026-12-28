//! A constructor reference inside a library body lowers to a constructor reference value.

use super::*;
use crate::ir::{IrCallableReferenceTarget, IrConstructorReferenceDeclaration};

#[test]
fn official_constructor_reference_lowers_to_a_constructor_target() {
    let Some(root) = distribution_root() else {
        return;
    };
    let work = ProducerDirectory::new();
    let source = work.0.join("ConstructorReference.kt");
    std::fs::write(
        &source,
        "package fixture\n\nclass Holder(val value: Int)\n\nfun makeConstructorReference(): (Int) -> Holder = ::Holder\n",
    )
    .unwrap();
    let library = work.0.join("constructor-reference");
    let output = std::process::Command::new(root.join("bin/kotlinc-native"))
        .args(["-p", "library", "-nopack", "-o"])
        .arg(&library)
        .arg(source)
        .output()
        .expect("run exact Native producer");
    assert!(
        output.status.success(),
        "producer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .unwrap();
    let declarations = reference_declarations(&libraries, &["makeConstructorReference"]);
    let mut externals = reference_externals(&libraries, &declarations);
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), "Holder");
    let [constructor] = symbols.classifier.as_ref().unwrap().constructors.as_slice() else {
        panic!("one Holder constructor")
    };
    let target = constructor.external_identity.unwrap();
    let constructor = libraries.external_callable(target).unwrap();
    externals.insert(
        constructor.dependency_callable.clone().unwrap(),
        crate::klib_lowering::EmittedDependencyCallable::constructor(target),
    );
    let (_, declaration) = selected(&libraries, "makeConstructorReference");
    let callable = declaration.klib_body_callable().unwrap();
    let facts = KlibCalleeFacts::with_reference_declarations(
        [callable],
        declarations.iter().filter_map(|(target, declaration)| {
            declaration
                .klib_body_callable()
                .map(|callable| (*target, callable))
        }),
    );
    let mut unit = DependencyBodyUnit::default();
    unit.lower_function_with_intrinsics_and_externals(
        callable,
        libraries.declaration_bodies(),
        &facts,
        libraries.intrinsic_facts(),
        &externals,
    )
    .unwrap();
    let ir = unit.ir();
    validated(ir);
    let references = ir
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::CallableReference(reference) => Some(reference),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [reference] = references.as_slice() else {
        panic!("one constructor reference: {references:?}")
    };
    assert!(matches!(
        reference.target,
        IrCallableReferenceTarget::Constructor {
            declaration: IrConstructorReferenceDeclaration::External(_),
            ..
        }
    ));
    assert_eq!(reference.captures, Vec::<ExprId>::new());
    assert_eq!(reference.bound_receiver, None);
    assert_eq!(reference.declaration_parameters.as_ref(), &[Ty::Int]);
}
