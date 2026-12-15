//! Non-public value classes materialized inside the unit lowering their library's bodies.

use super::*;
use crate::klib_lowering::lowering_checkpoint::LoweringCheckpoint;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrClass, KlibIrExprKind, KlibIrFunction,
    KlibIrMember, KlibIrMemberAccess, KlibIrNullability, KlibIrParameter, KlibIrType,
    KlibIrValueClassRepresentation,
};
use crate::metadata::klib_ir::{KlibIrDeclarationTree, KlibIrSymbolKind};
use crate::symbol_source::SymbolNamespace;
use crate::types::{type_name, Ty};

const PRIVATE_VALUE_CLASSES: &str = r#"
package fixture

private value class Meter(val raw: Int) {
    val doubled: Int get() = raw * 2
    fun add(other: Meter): Meter = Meter(raw + other.raw)
}

internal value class SharedBits(val bits: Int)

private value class SharedView(val inner: SharedBits) {
    fun shifted(): Int = inner.bits + 5
}

private fun inspect(m: Meter, v: SharedView): Int = m.doubled + m.raw + v.shifted()

fun compute(x: Int): Int {
    val a = Meter(x).add(Meter(3))
    val b = SharedView(SharedBits(x))
    return inspect(a, b)
}
"#;

const PRIVATE_VALUE_CLASS_WITH_INIT: &str = r#"
package fixture

private value class Guarded(val raw: Int) {
    init {
        if (raw < 0) error("negative")
    }
    fun read(): Int = raw
}

fun makeGuarded(x: Int): Int = Guarded(x).read()
"#;

#[test]
fn official_klib_private_value_classes_materialize_and_validate() {
    let Some((directory, libraries)) =
        produce_library("private-value-classes", PRIVATE_VALUE_CLASSES)
    else {
        return;
    };
    let package = SymbolNamespace::Package(type_name("fixture"));
    let compute_symbols = libraries.symbols(package, "compute");
    let [compute_fn] = compute_symbols.callables.functions() else {
        panic!("one producer compute function");
    };
    let compute_ext = libraries
        .external_callable(compute_fn.callable.external_identity.unwrap())
        .unwrap();
    let compute = compute_ext.klib_body_callable().unwrap();

    let shared_symbols = libraries.symbols(package, "SharedBits");
    let shared_classifier = shared_symbols
        .classifier
        .as_ref()
        .expect("SharedBits classifier");
    assert_eq!(shared_classifier.constructors.len(), 1);
    let shared_ctor_id = shared_classifier.constructors[0].external_identity.unwrap();
    let shared_ctor_ext = libraries.external_callable(shared_ctor_id).unwrap();
    let shared_ctor_callable = shared_ctor_ext.klib_body_callable().unwrap();
    let mut seen = crate::fx_hash::HashSet::default();
    let mut queue = std::collections::VecDeque::new();
    let compute_id = compute.identity().clone();
    seen.insert(compute_id.clone());
    queue.push_back(compute_id);
    while let Some(current) = queue.pop_front() {
        for edge in
            crate::klib_lowering::derive_emitted_body(libraries.declaration_bodies(), &current)
                .callables
        {
            if seen.insert(edge.clone()) {
                queue.push_back(edge);
            }
        }
    }
    let resolved = seen
        .iter()
        .filter_map(|identity| libraries.external_callable_by_dependency(identity))
        .collect::<Vec<_>>();
    let callables = resolved
        .iter()
        .filter_map(|(_, realization)| realization.klib_body_callable())
        .collect::<Vec<_>>();
    let checked = crate::resolve::for_checked_klib_bodies(
        &libraries,
        libraries.declaration_bodies(),
        callables.iter().copied(),
        &[],
    )
    .expect("checked facts for private value class fixture");
    let reference_declarations = resolved
        .iter()
        .filter_map(|(target, realization)| {
            realization
                .klib_body_callable()
                .map(|callable| (*target, callable))
        })
        .collect::<Vec<_>>();
    let authorized_edges = callables
        .iter()
        .map(|callable| {
            (
                callable.identity().clone(),
                crate::klib_lowering::CallEdge::default(),
            )
        })
        .collect::<Vec<_>>();
    let callees = crate::klib_lowering::KlibCalleeFacts::with_reference_declarations(
        callables.iter().copied(),
        reference_declarations,
    )
    .with_checked_dependency_facts(&checked)
    .with_authorized_member_edges(authorized_edges);
    let externals = [(
        shared_ctor_callable.identity().clone(),
        crate::klib_lowering::EmittedDependencyCallable::constructor(shared_ctor_id),
    )]
    .into_iter()
    .collect::<ProducedExternals>();

    let mut unit = DependencyBodyUnit::default();
    unit.lower_function_with_declarations(
        compute,
        libraries.declaration_bodies(),
        &callees,
        libraries.intrinsic_facts(),
        &externals,
        &libraries,
    )
    .unwrap_or_else(|decline| panic!("`compute` with private value classes declined: {decline}"));
    let ir = unit.ir();
    validated(ir);

    let private_value_classes = ir
        .classes
        .iter()
        .filter(|class| class.is_value && class.fq_name != type_name("fixture/SharedBits"))
        .collect::<Vec<_>>();
    assert_eq!(
        private_value_classes.len(),
        2,
        "expected Meter and SharedView to materialize as value classes: {:#?}",
        ir.classes.iter().map(|c| c.fq_name).collect::<Vec<_>>()
    );
    let mut underlyings = Vec::new();
    for class in private_value_classes {
        assert!(class.is_value);
        assert_eq!(class.fields.len(), 1);
        assert_eq!(class.properties.len(), 1);
        assert_eq!(class.properties[0].backing_field, Some(0));
        assert_eq!(class.ctor_param_count, 1);
        assert!(!class.explicit_param_stores);
        assert!(class.init_body.is_none());
        let underlying = *ir
            .external_value_class_name(class.fq_name)
            .expect("materialized private value class must record underlying type");
        underlyings.push(underlying);
    }
    assert!(underlyings.contains(&Ty::Int));
    assert!(underlyings.contains(&Ty::obj("fixture/SharedBits")));

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn non_public_value_class_with_init_block_declines_and_rolls_back() {
    let Some((unit, lowered)) = lower_fixture_function(
        "private-value-class-init",
        PRIVATE_VALUE_CLASS_WITH_INIT,
        "makeGuarded",
    ) else {
        return;
    };
    let decline = lowered.expect_err("a value class with an initializer body must decline");
    assert_eq!(
        decline,
        super::super::KlibBodyDeclineReason::UnsupportedOperation(
            "a non-public value class with an initializer body"
        )
    );
    assert!(unit.ir().classes.is_empty());
    assert!(unit.ir().value_class_names().next().is_none());

    // Verify LoweringCheckpoint::restore removes newly recorded external_value_class_name entries.
    let mut ir = crate::ir::IrFile::default();
    let checkpoint = LoweringCheckpoint::of(&ir);
    let added = type_name("klib-local/fixture/0/1");
    ir.add_class(crate::ir::IrClass::synthetic(added));
    ir.insert_external_value_class_name(added, Ty::Int);
    checkpoint.restore(&mut ir);
    assert!(ir.external_value_class_name(added).is_none());
}

#[test]
fn non_public_multi_field_value_class_declines() {
    let mut arena = KlibIrArena::default();
    let class_sym = file_local(KlibIrSymbolKind::Class, CLASS_SLOT);
    let ctor_sym = file_local(KlibIrSymbolKind::Constructor, CONSTRUCTOR_SLOT);
    let class_ty = arena.push_type(KlibIrType::Simple {
        classifier: class_sym.clone(),
        nullability: KlibIrNullability::NotSpecified,
        arguments: Vec::new(),
        annotations: Vec::new(),
        abbreviation: None,
    });
    let int = arena.push_type(T::Int.klib());
    let any = arena.push_type(T::Any.klib());
    let ctor_body = delegation(&mut arena, &class_sym);
    let constructor = arena.push_function(KlibIrFunction {
        base: private(base(ctor_sym.clone())),
        name: "<init>".to_owned(),
        constructor: true,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: Vec::new(),
        return_type: class_ty,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: Some(KlibIrBody::Block(ctor_body)),
    });
    let mut class_base = private(base(class_sym.clone()));
    class_base.flags |= 1 << 13;
    let class = arena.push_class(KlibIrClass {
        base: class_base,
        name: "PairValue".to_owned(),
        this_receiver: Some(KlibIrParameter {
            base: base(file_local(KlibIrSymbolKind::ValueParameter, THIS_SLOT)),
            name: "<this>".to_owned(),
            ty: class_ty,
            vararg_element_type: None,
            default_value: None,
        }),
        type_parameters: Vec::new(),
        supertypes: vec![any],
        members: vec![KlibIrMember::Function(constructor)],
        value_class_representation: Some(KlibIrValueClassRepresentation::MultiField {
            underlying_properties: vec![("a".to_owned(), int), ("b".to_owned(), int)],
        }),
        sealed_subclasses: Vec::new(),
    });
    let tree = KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Class(class),
    };
    let demo = demo_with(&[EMPTY_MAKE], vec![tree], |_, body| {
        let call = body.expr(
            T::Any,
            KlibIrExprKind::ConstructorCall {
                access: KlibIrMemberAccess {
                    symbol: ctor_sym.clone(),
                    arguments: KlibIrArguments::Flat(Vec::new()),
                    type_arguments: Vec::new(),
                    origin: None,
                },
                constructor_type_arguments: 0,
            },
        );
        Some(vec![body.ret(call)])
    });
    let mut unit = DependencyBodyUnit::default();
    let decline = demo
        .lower(&mut unit, "make", &["make"])
        .expect_err("a non-public multi-field value class must decline");
    assert!(matches!(
        decline.reason(),
        super::super::KlibBodyDeclineReason::UnsupportedOperation(
            "a non-public multi-field value class"
        )
    ));
}
