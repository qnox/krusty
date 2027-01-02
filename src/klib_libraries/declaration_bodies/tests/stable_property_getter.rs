use super::*;
use crate::metadata::id_signature::KlibAccessorIdSignature;
use crate::metadata::klib_ir::tree::{KlibIrField, KlibIrParameter, KlibIrProperty};

const OPEN: u64 = 1 << 4;

/// How a class of the fixture declares its property `x`.
#[derive(Clone, Copy)]
struct Declared {
    getter_origin: &'static str,
    mutable: bool,
}

const DEFAULT_VAL: Declared = Declared {
    getter_origin: DEFAULT_PROPERTY_ACCESSOR,
    mutable: false,
};

fn base(symbol: KlibIrSymbol, flags: u64) -> KlibIrDeclarationBase {
    KlibIrDeclarationBase {
        symbol,
        origin: "DEFINED".to_owned(),
        flags,
        annotations: Vec::new(),
    }
}

fn property_signature(owner: &str) -> KlibPublicIdSignature {
    let package = ["fixture".to_owned()];
    let classes = [ClassScope::<KotlinType> {
        name: owner,
        type_parameters: Vec::new(),
        expect: false,
    }];
    callable_signature(
        DeclarationContainer {
            package: &package,
            classes: &classes,
            native_interop_library: false,
        },
        &CallableShape {
            name: "x",
            contexts: Vec::new(),
            receiver: None,
            params: Vec::new(),
            vararg: None,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .expect("a property is signable")
}

fn getter_signature(owner: &str) -> KlibAccessorIdSignature {
    KlibAccessorIdSignature::new(property_signature(owner), "<get-x>".to_owned(), 1, 0)
}

/// A tree serializing class `name`, which declares property `x` as `declared` when given, and
/// extends `supertype` when given.
fn class_tree(
    name: &str,
    flags: u64,
    supertype: Option<&str>,
    declared: Option<Declared>,
) -> KlibIrDeclarationTree {
    let mut arena = KlibIrArena::default();
    let ty = arena.push_type(KlibIrType::Error {
        annotations: Vec::new(),
    });
    let mut members = Vec::new();
    if let Some(declared) = declared {
        let mut getter = empty_constructor(
            &mut arena,
            class_symbol("fixture", name),
            constructor_symbol("kotlin", "Any"),
        );
        getter.base = base(
            KlibIrSymbol {
                kind: KlibIrSymbolKind::Function,
                signature: KlibIrSignature::Accessor(getter_signature(name)),
            },
            0,
        );
        getter.base.origin = declared.getter_origin.to_owned();
        getter.name = "<get-x>".to_owned();
        getter.constructor = false;
        getter.dispatch_receiver = Some(KlibIrParameter {
            base: base(
                KlibIrSymbol {
                    kind: KlibIrSymbolKind::ValueParameter,
                    signature: KlibIrSignature::FileLocal { file: 0, slot: 0 },
                },
                0,
            ),
            name: "<this>".to_owned(),
            ty,
            vararg_element_type: None,
            default_value: None,
        });
        getter.body = Some(KlibIrBody::Block(Vec::new()));
        let getter = arena.push_function(getter);
        let property_symbol = KlibIrSymbol {
            kind: KlibIrSymbolKind::Property,
            signature: KlibIrSignature::Public(property_signature(name)),
        };
        members.push(KlibIrMember::Property(KlibIrProperty {
            base: base(property_symbol.clone(), 0),
            name: "x".to_owned(),
            backing_field: Some(KlibIrField {
                base: base(property_symbol, 0),
                name: "x".to_owned(),
                ty,
                initializer: None,
            }),
            getter: Some(getter),
            setter: declared.mutable.then_some(getter),
        }));
    }
    let supertypes = supertype
        .map(|supertype| {
            arena.push_type(KlibIrType::Simple {
                classifier: class_symbol("fixture", supertype),
                nullability: KlibIrNullability::NotSpecified,
                arguments: Vec::new(),
                annotations: Vec::new(),
                abbreviation: None,
            })
        })
        .into_iter()
        .collect();
    let class = arena.push_class(KlibIrClass {
        base: base(class_symbol("fixture", name), flags),
        name: name.into(),
        this_receiver: None,
        type_parameters: Vec::new(),
        supertypes,
        members,
        value_class_representation: None,
        sealed_subclasses: Vec::new(),
    });
    KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Class(class),
    }
}

/// Whether the read of `Leaf.x` is stable in a module where `Base` declares `x` as `base_x`,
/// `Mid` (when given) declares it as its own `mid_x`, and `Leaf` declares nothing.
fn leaf_read_is_stable(leaf_flags: u64, base_x: Declared, mid: Option<Declared>) -> bool {
    let mut trees = vec![class_tree("Base", OPEN, None, Some(base_x))];
    let parent = if let Some(mid_x) = mid {
        trees.push(class_tree("Mid", OPEN, Some("Base"), Some(mid_x)));
        "Mid"
    } else {
        "Base"
    };
    trees.push(class_tree("Leaf", leaf_flags, Some(parent), None));
    let bodies = KlibDeclarationBodies::from_body_libraries(vec![KlibBodyLibrary::new(
        "producer".to_owned(),
        [],
        KlibIrModuleTrees::from_trees(trees).expect("indexed class declarations"),
    )])
    .expect("one producer");
    bodies.module_stable_property_getter(
        "producer",
        &KlibIrSignature::Accessor(getter_signature("Leaf")),
    )
}

#[test]
fn a_final_class_reads_an_inherited_default_val_as_stable() {
    assert!(leaf_read_is_stable(0, DEFAULT_VAL, None));
}

#[test]
fn an_open_class_may_have_the_property_overridden_below_it() {
    assert!(!leaf_read_is_stable(OPEN, DEFAULT_VAL, None));
}

#[test]
fn an_inherited_var_is_not_stable() {
    let var = Declared {
        mutable: true,
        ..DEFAULT_VAL
    };
    assert!(!leaf_read_is_stable(0, var, None));
}

#[test]
fn an_inherited_custom_getter_is_not_stable() {
    let custom = Declared {
        getter_origin: "DEFINED",
        ..DEFAULT_VAL
    };
    assert!(!leaf_read_is_stable(0, custom, None));
}

#[test]
fn the_nearest_declaration_in_the_module_decides() {
    let custom = Declared {
        getter_origin: "DEFINED",
        ..DEFAULT_VAL
    };
    assert!(!leaf_read_is_stable(0, DEFAULT_VAL, Some(custom)));
    assert!(leaf_read_is_stable(0, custom, Some(DEFAULT_VAL)));
}
