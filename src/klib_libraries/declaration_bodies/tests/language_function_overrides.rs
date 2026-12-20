use super::*;

fn rendered(line: &str) -> KlibPublicIdSignature {
    KlibPublicIdSignature::from_rendered(line).expect("a rendered signature")
}

/// A module serializing `fixture/Lambda`, an interface whose only supertype is `supertype`, and
/// whose `invoke` is a fake override: no tree declares the function a supertype classifier states.
fn lambda_module(supertype: KlibIrSymbol) -> KlibIrDeclarationTree {
    let mut arena = KlibIrArena::default();
    let supertype = arena.push_type(KlibIrType::Simple {
        classifier: supertype,
        nullability: KlibIrNullability::NotSpecified,
        arguments: Vec::new(),
        annotations: Vec::new(),
        abbreviation: None,
    });
    let class = arena.push_class(KlibIrClass {
        base: KlibIrDeclarationBase {
            symbol: class_symbol("fixture", "Lambda"),
            origin: "DEFINED".to_owned(),
            flags: 0,
            annotations: Vec::new(),
        },
        name: "Lambda".into(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes: vec![supertype],
        members: Vec::new(),
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Class(class),
    }
}

fn bodies(supertype: KlibIrSymbol) -> KlibDeclarationBodies {
    KlibDeclarationBodies::from_body_libraries(vec![KlibBodyLibrary::new(
        "library".to_owned(),
        Vec::<String>::new(),
        KlibIrModuleTrees::from_trees(vec![lambda_module(supertype)]).unwrap(),
    )])
    .expect("the fixture has unique modules")
}

fn invoke() -> KlibDeclarationSignature {
    KlibDeclarationSignature::Public(rendered("fixture/Lambda.invoke|7179665485603104315[0]"))
}

#[test]
fn an_override_of_a_member_a_language_function_classifier_declares_names_no_serialized_declaration()
{
    let bodies = bodies(class_symbol("kotlin", "Function2"));
    assert_eq!(
        bodies.overridden_declarations("library", &invoke()),
        Ok(Vec::new())
    );
}

#[test]
fn an_override_of_a_member_no_supertype_declares_reaches_no_serialized_declaration() {
    let bodies = bodies(class_symbol("kotlin", "Comparable"));
    assert_eq!(
        bodies.overridden_declarations("library", &invoke()),
        Err("an overridden declaration reaches no serialized declaration")
    );
}
