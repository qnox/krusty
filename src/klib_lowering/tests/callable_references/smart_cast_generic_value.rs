//! A smart cast of a generic value that kotlinc serializes bare lowers under its null test.

use super::*;

#[test]
fn official_generic_property_and_parameter_smart_casts_lower_under_their_null_tests() {
    let Some(root) = distribution_root() else {
        return;
    };
    let work = ProducerDirectory::new();
    let source = work.0.join("GenericSmartCast.kt");
    std::fs::write(
        &source,
        include_str!(
            "../../../../tests/box_regressions/multimodule/DependencyBodySmartCastsGenericValue.kt"
        )
        .split("// MODULE: main(lib)")
        .next()
        .unwrap()
        .replace("// MODULE: lib\n", "package fixture\n"),
    )
    .unwrap();
    let library = work.0.join("generic-smart-cast");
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
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), "Gen");
    let class = symbols.classifier.as_ref().unwrap();
    let getter = class.declared_callables["value"].properties()[0]
        .getter
        .external_identity
        .unwrap();
    let getter_declaration = libraries.external_callable(getter).unwrap();
    let selected_getter = getter_declaration.klib_body_callable().unwrap();
    for name in ["readProperty", "readParameter"] {
        let (_, declaration) = selected(&libraries, name);
        let callable = declaration.klib_body_callable().unwrap();
        let describe = selected(&libraries, "describe").1;
        let describe = describe.klib_body_callable().unwrap();
        let mut externals = crate::fx_hash::HashMap::default();
        externals.insert(
            selected_getter.identity().clone(),
            crate::klib_lowering::EmittedDependencyCallable::new(getter, None, None),
        );
        let mut unit = DependencyBodyUnit::default();
        unit.lower_function_with_declarations(
            callable,
            libraries.declaration_bodies(),
            &KlibCalleeFacts::new([selected_getter, describe]),
            crate::klib_libraries::KlibIntrinsicFacts::empty(),
            &externals,
            &libraries,
        )
        .unwrap_or_else(|decline| panic!("{name}: {decline}"));
        validated(unit.ir());
    }
}
