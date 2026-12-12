use super::*;

#[test]
fn checked_suspend_function_types_keep_context_and_receiver_arguments() {
    use crate::types::Ty;

    let ty = Ty::fun_with_shape(
        vec![Ty::Int, Ty::String, Ty::Boolean],
        Ty::Unit,
        1,
        true,
        true,
    );
    let TypeView::Class {
        fq_name,
        arguments,
        nullable,
    } = ty.view().unwrap()
    else {
        panic!("the checked function type has a class encoding");
    };
    assert_eq!(fq_name, "kotlin.coroutines.SuspendFunction3");
    assert_eq!(arguments, [&Ty::Int, &Ty::String, &Ty::Boolean, &Ty::Unit]);
    assert!(!nullable);
}

/// A declaration model of its own, unrelated to decoded metadata. Type parameters are numbered
/// declarations; their spelling is not part of the model at all.
enum Model {
    Class(&'static str, Vec<Model>),
    Parameter(u32),
}

impl SignatureType for Model {
    type ParameterId = u32;

    fn view(&self) -> Result<TypeView<'_, Self>, ManglingError> {
        Ok(match self {
            Model::Class(fq_name, arguments) => TypeView::Class {
                fq_name: Cow::Borrowed(fq_name),
                arguments: arguments.iter().collect(),
                nullable: false,
            },
            Model::Parameter(id) => TypeView::Parameter {
                id: *id,
                nullable: false,
            },
        })
    }
}

fn unbounded(id: u32) -> TypeParameterShape<'static, Model> {
    TypeParameterShape {
        id,
        bounds: Vec::new(),
    }
}

fn function<'a>(
    name: &'a str,
    params: Vec<&'a Model>,
    type_parameters: Vec<TypeParameterShape<'a, Model>>,
) -> CallableShape<'a, Model> {
    CallableShape {
        name,
        contexts: Vec::new(),
        receiver: None,
        params,
        vararg: None,
        type_parameters,
        expect: false,
        placement: Placement::Ordinary,
    }
}

fn top_level(package: &[String]) -> DeclarationContainer<'_, Model> {
    DeclarationContainer {
        package,
        classes: &[],
        native_interop_library: false,
    }
}

fn mangled_id(text: &str) -> u64 {
    city_hash::city_hash64(text.as_bytes())
}

#[test]
fn any_declaration_model_mangles_through_its_type_view() {
    // `kotlin.comparisons.maxOf<T : Comparable<T>>(T, T)` in the 2.4.20 stdlib KLIB.
    let bound = Model::Class("kotlin.Comparable", vec![Model::Parameter(0)]);
    let t = Model::Parameter(0);
    let package = ["kotlin".to_owned(), "comparisons".to_owned()];
    let max_of = function(
        "maxOf",
        vec![&t, &t],
        vec![TypeParameterShape {
            id: 0,
            bounds: vec![&bound],
        }],
    );
    let signature = callable_signature(top_level(&package), &max_of).unwrap();
    assert_eq!(
        signature.member_id().map(|id| id as i64),
        Some(-5_030_133_889_946_118_250)
    );
    assert_eq!(signature.mask(), 0);
}

#[test]
fn a_type_parameter_is_located_by_identity_across_scopes() {
    // `class Box<T> { fun <T> shadow(t: T); fun keep(t: T) }`: the class parameter is
    // declaration 0, the member's is declaration 1. Both are spelled `T` in source.
    let package = ["p".to_owned()];
    let classes = [ClassScope {
        name: "Box",
        type_parameters: vec![unbounded(0)],
        expect: false,
    }];
    let inside = DeclarationContainer {
        package: &package,
        classes: &classes,
        native_interop_library: false,
    };
    let member_parameter = Model::Parameter(1);
    let class_parameter = Model::Parameter(0);
    let shadow = function("shadow", vec![&member_parameter], vec![unbounded(1)]);
    let keep = function("keep", vec![&class_parameter], Vec::new());
    let reaches_out = function("reachesOut", vec![&class_parameter], vec![unbounded(1)]);
    assert_eq!(
        callable_signature(inside, &shadow).unwrap().member_id(),
        Some(mangled_id("shadow(0:0){0§<kotlin.Any?>}"))
    );
    assert_eq!(
        callable_signature(inside, &keep).unwrap().member_id(),
        Some(mangled_id("keep(1:0){}"))
    );
    assert_eq!(
        callable_signature(inside, &reaches_out)
            .unwrap()
            .member_id(),
        Some(mangled_id("reachesOut(1:0){0§<kotlin.Any?>}"))
    );
}

#[test]
fn an_unknown_type_parameter_is_an_error() {
    let package = ["p".to_owned()];
    let stray = Model::Parameter(7);
    let broken = function("f", vec![&stray], vec![unbounded(0)]);
    assert_eq!(
        callable_signature(top_level(&package), &broken)
            .unwrap_err()
            .to_string(),
        "type parameter 7 is not in scope"
    );
}

#[test]
fn expect_is_recursive_from_the_classes_around_a_declaration() {
    let package = ["p".to_owned()];
    let int = Model::Class("kotlin.Int", Vec::new());
    let classes = [
        ClassScope {
            name: "Outer",
            type_parameters: Vec::new(),
            expect: true,
        },
        ClassScope {
            name: "Nested",
            type_parameters: Vec::new(),
            expect: false,
        },
    ];
    let nested = DeclarationContainer {
        package: &package,
        classes: &classes,
        native_interop_library: false,
    };
    assert_eq!(class_signature(top_level(&package), &classes[0]).mask(), 1);
    assert_eq!(
        class_signature(
            DeclarationContainer {
                package: &package,
                classes: &classes[..1],
                native_interop_library: false,
            },
            &classes[1]
        )
        .mask(),
        1
    );
    let member = callable_signature(nested, &function("f", vec![&int], Vec::new())).unwrap();
    assert_eq!(member.mask(), 1);
    assert_eq!(enum_entry_signature(nested, "ENTRY").mask(), 1);

    let mut own = function("g", Vec::new(), Vec::new());
    own.expect = true;
    let top = callable_signature(top_level(&package), &own).unwrap();
    assert_eq!(top.mask(), 1);
    assert_eq!(top.member_id(), Some(mangled_id("g(){}")));
}

#[test]
fn every_declaration_of_an_interop_library_is_marked() {
    let package = ["platform".to_owned(), "posix".to_owned()];
    let interop = DeclarationContainer {
        package: &package,
        classes: &[],
        native_interop_library: true,
    };
    let int = Model::Class("kotlin.Int", Vec::new());
    let getpid = callable_signature(interop, &function("getpid", Vec::new(), Vec::new())).unwrap();
    assert_eq!(getpid.mask(), 4);
    let errno = PropertyShape {
        name: "errno",
        contexts: Vec::new(),
        receiver: None,
        type_parameters: Vec::new(),
        expect: true,
        placement: Placement::Ordinary,
    };
    let setter = accessor_signature(interop, &errno, Accessor::Setter { value: &int }).unwrap();
    assert_eq!(setter.mask(), 5);
    assert_eq!(setter.property().mask(), 5);
    assert_eq!(setter.member_id(), mangled_id("<set-errno>(kotlin.Int){}"));
}

#[test]
fn a_vararg_index_outside_the_value_parameters_is_an_error() {
    let package = ["p".to_owned()];
    let array = Model::Class(
        "kotlin.Array",
        vec![Model::Class("kotlin.String", Vec::new())],
    );
    let mut varargs = function("f", vec![&array], Vec::new());
    varargs.vararg = Some(0);
    assert_eq!(
        callable_signature(top_level(&package), &varargs)
            .unwrap()
            .member_id(),
        Some(mangled_id("f(kotlin.Array<kotlin.String>...){}"))
    );
    varargs.vararg = Some(1);
    assert_eq!(
        callable_signature(top_level(&package), &varargs)
            .unwrap_err()
            .to_string(),
        "f marks parameter 1 as vararg but has 1 value parameters"
    );
}

/// A companion extension's `ClassId` takes the place of its extension receiver and it is not
/// `#static`; a companion-block member is `#static`. Ids from kotlinc-native 2.4.20.
#[test]
fn a_companion_extension_names_its_class_and_a_companion_block_member_is_static() {
    let package = ["fixture".to_owned(), "signatures".to_owned()];
    let string = Model::Class("kotlin.String", Vec::new());
    let companion = Placement::CompanionExtension {
        class_id: "fixture/signatures/Registry",
    };
    let mut named = function("named", vec![&string], Vec::new());
    named.placement = companion;
    assert_eq!(
        callable_signature(top_level(&package), &named)
            .unwrap()
            .member_id()
            .map(|id| id as i64),
        Some(5_839_546_477_226_615_603)
    );
    let capacity = PropertyShape {
        name: "capacity",
        contexts: Vec::new(),
        receiver: None,
        type_parameters: Vec::new(),
        expect: false,
        placement: companion,
    };
    assert_eq!(
        property_signature(top_level(&package), &capacity)
            .unwrap()
            .member_id()
            .map(|id| id as i64),
        Some(-2_355_867_111_305_705_361)
    );
    let getter = accessor_signature(top_level(&package), &capacity, Accessor::Getter).unwrap();
    assert_eq!(getter.member_id() as i64, 4_019_905_350_587_221_818);

    let mut create = function("create", Vec::new(), Vec::new());
    create.placement = Placement::Static;
    assert_eq!(
        callable_signature(top_level(&package), &create)
            .unwrap()
            .member_id(),
        Some(mangled_id("create#static(){}"))
    );

    let registry = Model::Class("fixture.signatures.Registry", Vec::new());
    named.receiver = Some(&registry);
    assert_eq!(
        callable_signature(top_level(&package), &named)
            .unwrap_err()
            .to_string(),
        "a companion extension has no extension receiver of its own"
    );
}

#[test]
fn a_declaration_of_a_local_class_is_mangled_after_its_enclosing_function() {
    // The 2.4 wasm-js stdlib KLIB's `internal fun <T> createSimpleCoroutineFromSuspendFunction(
    // completion: Continuation<T>): CoroutineImpl = object : CoroutineImpl(…) { … exception … }`
    // reads the `protected var exception` its object inherits. kotlinc names that fake override by
    // the hash of its mangle, which starts with the enclosing function's: the function is the third
    // type-parameter container it meets (the property, the object, then the function).
    let completion = Model::Class("kotlin.coroutines.Continuation", vec![Model::Parameter(0)]);
    let create = function(
        "createSimpleCoroutineFromSuspendFunction",
        vec![&completion],
        vec![unbounded(0)],
    );
    let package = [
        "kotlin".to_owned(),
        "coroutines".to_owned(),
        "intrinsics".to_owned(),
    ];
    assert_eq!(
        callable_signature(top_level(&package), &create)
            .unwrap()
            .member_id(),
        Some(9_877_616_111_513_530_939)
    );
    let enclosing = enclosing_callable_mangled(&create, 2).unwrap();
    assert_eq!(
        enclosing,
        "createSimpleCoroutineFromSuspendFunction(kotlin.coroutines.Continuation<2:0>){0§<kotlin.Any?>}"
    );

    let exception = PropertyShape {
        name: "exception",
        contexts: Vec::new(),
        receiver: None,
        type_parameters: Vec::new(),
        expect: false,
        placement: Placement::Ordinary,
    };
    let property = property_mangled(top_level(&package), &exception).unwrap();
    let (_, getter) = accessor_mangled(top_level(&package), &exception, Accessor::Getter).unwrap();
    assert_eq!(
        mangled_id(&format!("{enclosing}{property}")),
        10_674_149_335_560_932_065
    );
    assert_eq!(
        mangled_id(&format!("{enclosing}{getter}")),
        12_584_602_556_936_782_361
    );
    let result = PropertyShape {
        name: "result",
        ..exception
    };
    let property = property_mangled(top_level(&package), &result).unwrap();
    let (_, getter) = accessor_mangled(top_level(&package), &result, Accessor::Getter).unwrap();
    assert_eq!(
        mangled_id(&format!("{enclosing}{property}")),
        7_196_426_295_780_657_864
    );
    assert_eq!(
        mangled_id(&format!("{enclosing}{getter}")),
        10_815_387_604_584_279_588
    );
}

#[test]
fn a_full_name_is_the_qualified_declaration_then_its_signature_then_its_result() {
    // Kotlin/Native names the owner of a function's type parameters this way. The text was read
    // off `KTypeParameter.hashCode` of kotlinc-native 2.4.21, which hashes it: `ident` in
    // package `demo.sub` and `Box.map`, whose result names the declaration's own parameter.
    let package = vec!["demo".to_owned(), "sub".to_owned()];
    let element = Model::Parameter(0);
    let list = Model::Class("kotlin.collections.List", vec![Model::Parameter(0)]);
    let ident = function("ident", vec![&element], vec![unbounded(0)]);
    assert_eq!(
        callable_full_name(top_level(&package), &ident, &element).unwrap(),
        "demo.sub.ident(0:0){0§<kotlin.Any?>}0:0"
    );
    let classes = [ClassScope {
        name: "Box",
        type_parameters: vec![unbounded(1)],
        expect: false,
    }];
    let member = DeclarationContainer {
        package: &package,
        classes: &classes,
        native_interop_library: false,
    };
    let map = function("map", vec![&element], vec![unbounded(0)]);
    assert_eq!(
        callable_full_name(member, &map, &list).unwrap(),
        "demo.sub.Box.map(0:0){0§<kotlin.Any?>}kotlin.collections.List<0:0>"
    );
}

#[test]
fn a_getter_full_name_carries_the_receiver_before_its_empty_parameter_list() {
    let package = vec!["demo".to_owned(), "sub".to_owned()];
    let element = Model::Parameter(0);
    let list = Model::Class("kotlin.collections.List", vec![Model::Parameter(0)]);
    let property = PropertyShape {
        name: "firstOrNull2",
        contexts: Vec::new(),
        receiver: Some(&list),
        type_parameters: vec![unbounded(0)],
        expect: false,
        placement: Placement::Ordinary,
    };
    assert_eq!(
        getter_full_name(top_level(&package), &property, &element).unwrap(),
        "demo.sub.<get-firstOrNull2>@kotlin.collections.List<0:0>(){0§<kotlin.Any?>}0:0"
    );
}
