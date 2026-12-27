//! A transformed callback type that names a type parameter is proven only by the formal its
//! declaration or an enclosing class declares.

use super::{bind_type_parameters, DeclaredFormals};
use crate::metadata::id_signature::{KlibPublicIdSignature, MetadataClass, MetadataContainer};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrNullability, KlibIrType, KlibIrTypeArgument, KlibIrTypeId, KlibIrVariance,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::metadata::semantic::{
    KotlinFunctionTypeShape, KotlinType, KotlinTypeParameter, KotlinTypeParameterId,
};
use crate::types::type_name;

fn class(name: &str) -> KlibIrSymbol {
    KlibIrSymbol {
        kind: KlibIrSymbolKind::Class,
        signature: KlibIrSignature::Public(KlibPublicIdSignature::classifier(type_name(name))),
    }
}

fn type_parameter(owner: &str, index: u32) -> KlibIrSymbol {
    KlibIrSymbol {
        kind: KlibIrSymbolKind::TypeParameter,
        signature: KlibIrSignature::TypeParameter {
            owner: KlibPublicIdSignature::classifier(type_name(owner)),
            index,
        },
    }
}

fn simple(
    arena: &mut KlibIrArena,
    classifier: KlibIrSymbol,
    arguments: Vec<KlibIrTypeId>,
) -> KlibIrTypeId {
    arena.push_type(KlibIrType::Simple {
        classifier,
        nullability: KlibIrNullability::NotSpecified,
        arguments: arguments
            .into_iter()
            .map(|ty| KlibIrTypeArgument::Type {
                variance: KlibIrVariance::Invariant,
                ty,
            })
            .collect(),
        annotations: Vec::new(),
        abbreviation: None,
    })
}

fn formal(id: u64) -> KotlinTypeParameter {
    KotlinTypeParameter {
        id: KotlinTypeParameterId(id),
        name: "P".to_owned(),
        bounds: Vec::new(),
        variance: crate::types::TypeVariance::Invariant,
        only_input: false,
        reified: false,
    }
}

#[test]
fn a_class_formal_is_declared_only_by_its_own_class_at_its_own_index() {
    let package = ["fixture".to_owned()];
    let formals = [formal(7)];
    let classes = [MetadataClass {
        name: "MovableContent",
        type_params: &formals,
        expect: false,
    }];
    let container = MetadataContainer {
        package: &package,
        classes: &classes,
        native_interop_library: false,
    };
    let declared = DeclaredFormals::of_class_member(container);
    let own = type_parameter("fixture/MovableContent", 0);
    assert!(declared.declares(KotlinTypeParameterId(7), &own));
    assert!(!declared.declares(KotlinTypeParameterId(8), &own));
    assert!(!declared.declares(
        KotlinTypeParameterId(7),
        &type_parameter("fixture/MovableContent", 1)
    ));
    assert!(!declared.declares(
        KotlinTypeParameterId(7),
        &type_parameter("fixture/Other", 0)
    ));
}

#[test]
fn a_widened_callback_binds_the_formal_its_leading_argument_names() {
    let mut arena = KlibIrArena::default();
    let formal_type = simple(
        &mut arena,
        type_parameter("fixture/MovableContent", 0),
        Vec::new(),
    );
    let composer = simple(&mut arena, class("fixture/Composer"), Vec::new());
    let int = simple(&mut arena, class("kotlin/Int"), Vec::new());
    let unit = simple(&mut arena, class("kotlin/Unit"), Vec::new());
    let widened = simple(
        &mut arena,
        class("kotlin/Function3"),
        vec![formal_type, composer, int, unit],
    );
    let source = KotlinType::Class {
        internal: "kotlin/Function1".to_owned(),
        args: vec![
            KotlinType::Param {
                name: "P".to_owned(),
                id: KotlinTypeParameterId(7),
                nullable: false,
                type_annotations: Box::default(),
            },
            KotlinType::class("kotlin/Unit"),
        ],
        nullable: false,
        shape: KotlinFunctionTypeShape::default(),
    };
    let mut bindings = Vec::new();
    assert!(bind_type_parameters(
        &source,
        &arena,
        widened,
        &mut bindings
    ));
    assert_eq!(
        bindings,
        [(
            KotlinTypeParameterId(7),
            type_parameter("fixture/MovableContent", 0)
        )]
    );
}
