//! A body of a library that constructs a subclass of its own file-private sealed class.

use super::*;

#[test]
fn official_private_sealed_base_with_a_concrete_subclass_materializes() {
    let Some(root) = distribution_root() else {
        return;
    };
    let work = ProducerDirectory::new();
    let source = work.0.join("PrivateSealed.kt");
    std::fs::write(
        &source,
        "package fixture\n\nprivate sealed class Shape(val sides: Int)\n\nprivate class Square : Shape(4)\n\nfun makeShape(): Any = Square()\n",
    )
    .unwrap();
    let library = work.0.join("private-sealed");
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
    let (_, declaration) = selected(&libraries, "makeShape");
    let callable = declaration.klib_body_callable().unwrap();
    let externals = crate::fx_hash::HashMap::default();
    let mut unit = DependencyBodyUnit::default();
    unit.lower_function_with_declarations(
        callable,
        libraries.declaration_bodies(),
        &KlibCalleeFacts::new([callable]),
        crate::klib_libraries::KlibIntrinsicFacts::empty(),
        &externals,
        &libraries,
    )
    .unwrap_or_else(|decline| panic!("private sealed class body: {decline}"));
    validated(unit.ir());
    let sealed = unit
        .ir()
        .classes
        .iter()
        .filter(|class| class.is_sealed)
        .count();
    assert_eq!(sealed, 1);
}
