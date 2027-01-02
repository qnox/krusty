//! Lowering of the KLIB body forms beyond a single relation: calls of dependency functions, the
//! equality and negation built-ins, local variables, no-op implicit casts and multi-branch
//! `when`s. Each lowered body is compared with checked FIR lowering of the equivalent source, on
//! hand-built trees and on the Kotlin/Native stdlib bodies that use the form.

use crate::fx_hash::HashMap;

use super::super::*;
use super::demo_package::*;
use super::{
    distribution_root, frozen_function, kotlin_class, lowered_body, public_symbol, stdlib,
    validated,
};
use crate::klib_libraries::{KlibBodyLibrary, KlibDeclarationBodies};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrExprId, KlibIrExprKind, KlibIrMemberAccess,
    KlibIrStatement, KlibIrTypeOperator,
};
use crate::metadata::klib_ir::{
    read_declaration_trees, KlibIrConstant, KlibIrModuleTrees, KlibIrSignature, KlibIrSymbolKind,
};
use crate::metadata::semantic::semantic_ty;
use crate::types::Ty;

// --- Calls --------------------------------------------------------------------------------------

pub(super) const IDENTITY_AND_CALLER: [Shape; 2] =
    [("b", &[T::Int], T::Int), ("a", &[T::Int], T::Int)];

pub(super) const IDENTITY_AND_CALLER_SOURCE: &str = "fun b(a: Int): Int {\n return a\n}\n\
     fun a(a: Int): Int {\n return b(a)\n}\n";

pub(super) fn identity_and_caller(name: &str, body: &mut Body) -> Option<Vec<KlibIrStatement>> {
    let a = body.param(0);
    let value = match name {
        "a" => body.call("b", vec![a], T::Int),
        _ => a,
    };
    Some(vec![body.ret(value)])
}

#[test]
fn a_call_of_a_dependency_function_lowers_its_callee_into_the_unit() {
    let demo = demo(&IDENTITY_AND_CALLER, identity_and_caller);
    let mut unit = DependencyBodyUnit::default();
    let a = demo.lower(&mut unit, "a", &["a", "b"]).expect("lowers");
    validated(unit.ir());
    assert_eq!(unit.ir().functions.len(), 2);
    assert_eq!(
        lowered_body(&unit, a),
        source_body(IDENTITY_AND_CALLER_SOURCE, "a", 1)
    );
    assert_eq!(
        lowered_body(&unit, a),
        "scope {scope {return@Some(0) call b(v0!: Int): Int: Nothing}: Nothing}"
    );
    // The callee was lowered once, under its own signature.
    let expressions = unit.ir().exprs.len();
    let b = demo.lower(&mut unit, "b", &[]).expect("already lowered");
    assert_eq!(unit.ir().exprs.len(), expressions);
    assert_eq!(
        lowered_body(&unit, b),
        source_body(IDENTITY_AND_CALLER_SOURCE, "b", 1)
    );
    let calls = unit
        .ir()
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            crate::ir::IrExpr::Call {
                callee: call_callee,
                ..
            } if let crate::ir::Callee::Local {
                function: callee, ..
            } = &**call_callee =>
            {
                Some(*callee)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(calls, [b]);
}

#[test]
fn a_generic_local_call_publishes_its_declared_result() {
    let demo = demo(
        &[("id", &[T::P], T::P), ("caller", &[T::String], T::String)],
        |name, body| {
            let argument = body.param(0);
            let value = match name {
                "caller" => body.generic_call("id", vec![argument], T::String, T::String),
                _ => argument,
            };
            Some(vec![body.ret(value)])
        },
    );
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "caller", &["caller", "id"])
        .expect("lowers");
    validated(unit.ir());
    let id = unit
        .ir()
        .functions
        .iter()
        .position(|function| function.name == "id")
        .expect("the generic callee") as u32;
    let declared = unit.ir().functions[id as usize].ret;
    let call = unit
        .ir()
        .exprs
        .iter()
        .position(|expression| {
            matches!(
                expression,
                crate::ir::IrExpr::Call { callee, .. }
                    if matches!(**callee, crate::ir::Callee::Local { function, .. } if function == id)
            )
        })
        .expect("the call") as u32;
    assert_eq!(
        unit.ir().call_declared_ret.get(&call).copied(),
        Some(declared)
    );
    assert!(unit.ir().checked_type(call).is_none());
    assert!(unit.ir().exprs.iter().any(|expression| {
        matches!(
            expression,
            crate::ir::IrExpr::TypeOp {
                op: crate::ir::IrTypeOp::ImplicitCoercion,
                arg,
                type_operand, .. } if *arg == call && *type_operand == Ty::String
        )
    }));
}

#[test]
fn overlapping_roots_share_their_transitive_callee_when_selected_in_reverse_order() {
    let demo = demo(&IDENTITY_AND_CALLER, identity_and_caller);
    let mut unit = DependencyBodyUnit::default();
    let b = demo
        .lower(&mut unit, "b", &["a", "b"])
        .expect("the callee root lowers first");
    let expressions_after_b = unit.ir().exprs.len();
    let a = demo
        .lower(&mut unit, "a", &["a", "b"])
        .expect("the caller root reuses its callee");
    validated(unit.ir());
    assert_eq!(unit.ir().functions.len(), 2);
    assert!(unit.ir().exprs.len() > expressions_after_b);
    let calls = unit
        .ir()
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            crate::ir::IrExpr::Call {
                callee: call_callee,
                ..
            } if let crate::ir::Callee::Local {
                function: callee, ..
            } = &**call_callee =>
            {
                Some(*callee)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(calls, [b]);
    assert_ne!(a, b);
}

#[test]
fn a_later_support_unit_links_an_exact_callee_emitted_by_an_earlier_unit() {
    let demo = demo(&IDENTITY_AND_CALLER, identity_and_caller);
    let b = demo.callable("b");
    let external = crate::fir::ExternalCallableId::from_raw(17);
    let emitted = [(
        b.identity().clone(),
        super::super::EmittedDependencyCallable::new(external, None, None),
    )]
    .into_iter()
    .collect();
    let callees = demo.callees(&["a", "b"]);
    let mut unit = DependencyBodyUnit::default();
    unit.lower_function_with_intrinsics_and_externals(
        demo.callable("a"),
        &demo.bodies,
        &callees,
        crate::klib_libraries::KlibIntrinsicFacts::empty(),
        &emitted,
    )
    .expect("the later root links its already-emitted callee");
    validated(unit.ir());
    assert_eq!(unit.ir().functions.len(), 1, "the callee is not re-emitted");
    let calls = unit
        .ir()
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            crate::ir::IrExpr::Call {
                callee: call_callee,
                ..
            } if let crate::ir::Callee::External { target, .. } = &**call_callee => Some(*target),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(calls, [external]);
}

#[test]
fn a_call_cycle_links_back_to_the_declared_function() {
    let shapes: [Shape; 2] = [("a", &[T::Int], T::Int), ("b", &[T::Int], T::Int)];
    let demo = demo(&shapes, |name, body| {
        let (relation_name, callee) = match name {
            "a" => ("less", "b"),
            _ => ("greater", "a"),
        };
        let lhs = body.param(0);
        let zero = body.int(0);
        let condition = body.builtin(relation(relation_name), vec![lhs, zero], None);
        let argument = body.param(0);
        let call = body.call(callee, vec![argument], T::Int);
        let otherwise = body.param(0);
        let conditional = body.when_("IF", vec![(condition, call)], otherwise, T::Int);
        Some(vec![body.ret(conditional)])
    });
    let source = "fun a(a: Int): Int {\n return if (a < 0) b(a) else a\n}\n\
                  fun b(a: Int): Int {\n return if (a > 0) a(a) else a\n}\n";
    let mut unit = DependencyBodyUnit::default();
    let a = demo.lower(&mut unit, "a", &["a", "b"]).expect("lowers");
    let b = demo.lower(&mut unit, "b", &[]).expect("already lowered");
    validated(unit.ir());
    assert_eq!(unit.ir().functions.len(), 2);
    assert_eq!(lowered_body(&unit, a), source_body(source, "a", 1));
    assert_eq!(lowered_body(&unit, b), source_body(source, "b", 1));
}

#[test]
fn a_contract_block_is_removed_from_a_body_as_kotlinc_does() {
    const SHAPES: [Shape; 1] = [("a", &[T::Int], T::Int)];
    let demo = demo(&SHAPES, |_, body| {
        let a = body.param(0);
        let contract = operator(&["kotlin", "contracts"], None, "contract", &[]).0;
        let block = body.call_signature(contract, Vec::new(), None, T::Unit);
        Some(vec![KlibIrStatement::Expression(block), body.ret(a)])
    });
    let mut unit = DependencyBodyUnit::default();
    let a = demo.lower(&mut unit, "a", &[]).expect("lowers");
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, a),
        source_body("fun a(a: Int): Int {\n return a\n}\n", "a", 1)
    );
}

#[test]
fn a_declining_callee_leaves_the_unit_as_it_was() {
    let shapes: [Shape; 3] = [
        ("a", &[T::Int], T::Int),
        ("b", &[T::Int], T::Int),
        ("c", &[T::Int], T::Int),
    ];
    let demo = demo(&shapes, |name, body| {
        let a = body.param(0);
        let value = match name {
            "a" => body.call("b", vec![a], T::Int),
            "b" => body.type_operator(KlibIrTypeOperator::ImplicitNotNull, a, T::Int),
            _ => a,
        };
        Some(vec![body.ret(value)])
    });
    let mut unit = DependencyBodyUnit::default();
    let c = demo.lower(&mut unit, "c", &[]).expect("lowers");
    let before = lowered_body(&unit, c);
    let expressions = unit.ir().exprs.len();
    let decline = demo
        .lower(&mut unit, "a", &["b"])
        .expect_err("the callee declines");
    assert_eq!(
        decline.to_string(),
        "the KLIB body of `demo.a` (it reaches the KLIB body of `demo.b` (it uses an implicit non-null assertion))"
    );
    assert_eq!(unit.ir().functions.len(), 1);
    assert_eq!(unit.ir().exprs.len(), expressions);
    assert_eq!(lowered_body(&unit, c), before);
    validated(unit.ir());
    // Neither the caller nor the callee is remembered: lowering the callee alone declines by its
    // own form.
    assert_eq!(
        demo.lower(&mut unit, "b", &[])
            .expect_err("it asserts non-null implicitly")
            .to_string(),
        "the KLIB body of `demo.b` (it uses an implicit non-null assertion)"
    );
}

#[test]
fn a_callee_without_a_body_declines_by_its_own_reason() {
    let demo = demo(&IDENTITY_AND_CALLER, |name, body| match name {
        "a" => identity_and_caller(name, body),
        _ => None,
    });
    assert_eq!(
        demo.declined("a", &["b"]),
        "the KLIB body of `demo.a` (it reaches the KLIB body of `demo.b` \
         (its library serializes none))"
    );
}

#[test]
fn a_callee_two_frozen_selections_describe_declines_by_name() {
    let demo = demo(&IDENTITY_AND_CALLER, identity_and_caller);
    let mut conflicting = demo.facts["b"].clone();
    conflicting.name = "different-provider-shape".to_owned();
    let callees = KlibCalleeFacts::new([
        demo.callable("b"),
        conflicting
            .klib_body_callable()
            .expect("the conflicting record retains the exact identity"),
    ]);
    let mut unit = DependencyBodyUnit::default();
    assert_eq!(
        unit.lower_function(demo.callable("a"), &demo.bodies, &callees)
            .expect_err("two incompatible records claim the callee identity")
            .to_string(),
        "the KLIB body of `demo.a` (it calls `demo.b`, which two selected declarations describe)"
    );
    assert_unit_is_empty(&unit);
}

#[test]
fn a_call_of_an_already_lowered_function_follows_the_active_selection() {
    let shapes: [Shape; 3] = [
        ("a", &[T::Int], T::Int),
        ("b", &[T::Int], T::Int),
        ("c", &[T::Int], T::Int),
    ];
    let demo = demo(&shapes, |name, body| {
        let a = body.param(0);
        let value = match name {
            "b" => a,
            _ => body.call("b", vec![a], T::Int),
        };
        Some(vec![body.ret(value)])
    });
    let mut unit = DependencyBodyUnit::default();
    demo.lower(&mut unit, "a", &["b"]).expect("lowers");
    let functions = unit.ir().functions.len();
    let expressions = unit.ir().exprs.len();
    let mut conflicting = demo.facts["b"].clone();
    conflicting.name = "different-provider-shape".to_owned();
    let ambiguous = KlibCalleeFacts::new([
        demo.callable("b"),
        conflicting
            .klib_body_callable()
            .expect("the conflicting record retains the exact identity"),
    ]);
    assert_eq!(
        unit.lower_function(demo.callable("c"), &demo.bodies, &ambiguous)
            .expect_err("`b` is ambiguous for this lowering")
            .to_string(),
        "the KLIB body of `demo.c` (it calls `demo.b`, which two selected declarations describe)"
    );
    assert_eq!(unit.ir().functions.len(), functions);
    assert_eq!(unit.ir().exprs.len(), expressions);
    // With no selection of its own, the call links to the function already in the unit, which its
    // serialized header describes as the earlier selection did.
    let c = demo.lower(&mut unit, "c", &[]).expect("lowers");
    assert_eq!(unit.ir().functions.len(), functions + 1);
    assert_eq!(
        lowered_body(&unit, c),
        "scope {scope {return@Some(0) call b(v0!: Int): Int: Nothing}: Nothing}"
    );
    validated(unit.ir());
}

#[test]
fn a_friend_body_local_call_never_uses_an_equal_signature_fact_from_another_module() {
    let demo = demo_in_module("friend", &IDENTITY_AND_CALLER, identity_and_caller);
    let mut ordinary = demo.facts["b"].clone();
    ordinary
        .dependency_callable
        .as_mut()
        .expect("a named KLIB callable")
        .module = "ordinary".to_owned();
    // Kotlin signatures do not include the return type. An unrelated module may therefore carry
    // this equal serialized signature with a different declaration header.
    ordinary.ret = Ty::String;
    let facts = KlibCalleeFacts::new([ordinary.klib_body_callable().expect("signed")]);
    let mut unit = DependencyBodyUnit::default();
    let root = unit
        .lower_function(demo.callable("a"), &demo.bodies, &facts)
        .expect("the friend-local serialized header, not the ordinary fact, describes the call");

    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, root),
        "scope {scope {return@Some(0) call b(v0!: Int): Int: Nothing}: Nothing}"
    );
}

#[test]
fn a_body_call_uses_its_producer_dependency_in_both_input_orders() {
    fn lower(unrelated_first: bool) {
        let (caller, caller_trees) =
            selected_demo_module("caller", &IDENTITY_AND_CALLER, &["a"], identity_and_caller);
        let (_, friend_trees) =
            selected_demo_module("friend", &IDENTITY_AND_CALLER, &["b"], identity_and_caller);
        let (mut unrelated, unrelated_trees) = selected_demo_module(
            "unrelated",
            &IDENTITY_AND_CALLER,
            &["b"],
            identity_and_caller,
        );
        // Public signatures do not include the return type. This deliberately makes selecting
        // the unrelated module observably incompatible with the body it serialized.
        unrelated.get_mut("b").expect("unrelated b").ret = Ty::String;
        let caller_library =
            KlibBodyLibrary::new("caller".to_owned(), ["friend".to_owned()], caller_trees);
        let friend_library = KlibBodyLibrary::new("friend".to_owned(), Vec::new(), friend_trees);
        let unrelated_library =
            KlibBodyLibrary::new("unrelated".to_owned(), Vec::new(), unrelated_trees);
        let libraries = if unrelated_first {
            vec![caller_library, unrelated_library, friend_library]
        } else {
            vec![caller_library, friend_library, unrelated_library]
        };
        let bodies = KlibDeclarationBodies::from_body_libraries(libraries)
            .expect("equal signatures in three distinct modules are legal");
        let root = caller["a"]
            .klib_body_callable()
            .expect("the caller is signed");
        let selected = unrelated["b"]
            .klib_body_callable()
            .expect("the unrelated source selection is signed");

        let mut unit = DependencyBodyUnit::default();
        let root = unit
            .lower_function(root, &bodies, &KlibCalleeFacts::new([selected]))
            .expect("the producer edge authenticates the friend, not the source selection");
        validated(unit.ir());
        assert_eq!(unit.ir().functions.len(), 2);
        assert_eq!(
            lowered_body(&unit, root),
            "scope {scope {return@Some(0) call b(v0!: Int): Int: Nothing}: Nothing}"
        );
    }

    lower(false);
    lower(true);
}

#[test]
fn a_body_call_without_a_producer_edge_never_uses_an_unrelated_source_selection() {
    let (caller, caller_trees) =
        selected_demo_module("caller", &IDENTITY_AND_CALLER, &["a"], identity_and_caller);
    let (unrelated, unrelated_trees) = selected_demo_module(
        "unrelated",
        &IDENTITY_AND_CALLER,
        &["b"],
        identity_and_caller,
    );
    let bodies = KlibDeclarationBodies::from_body_libraries(vec![
        KlibBodyLibrary::new("caller".to_owned(), Vec::new(), caller_trees),
        KlibBodyLibrary::new("unrelated".to_owned(), Vec::new(), unrelated_trees),
    ])
    .expect("two modules");
    let root = caller["a"].klib_body_callable().expect("signed caller");
    let selected = unrelated["b"]
        .klib_body_callable()
        .expect("signed unrelated selection");

    let mut unit = DependencyBodyUnit::default();
    let decline = unit
        .lower_function(root, &bodies, &KlibCalleeFacts::new([selected]))
        .expect_err("an absent producer edge cannot be reconstructed from a source selection");
    assert_unit_is_empty(&unit);
    assert_eq!(
        decline.to_string(),
        "the KLIB body of `demo.a` (it calls `demo.b`, which no reachable library serializes its declaration)"
    );
}

#[test]
fn two_reachable_modules_with_the_same_call_signature_are_ambiguous() {
    let (caller, caller_trees) =
        selected_demo_module("caller", &IDENTITY_AND_CALLER, &["a"], identity_and_caller);
    let (_, first_trees) =
        selected_demo_module("first", &IDENTITY_AND_CALLER, &["b"], identity_and_caller);
    let (_, second_trees) =
        selected_demo_module("second", &IDENTITY_AND_CALLER, &["b"], identity_and_caller);
    let bodies = KlibDeclarationBodies::from_body_libraries(vec![
        KlibBodyLibrary::new(
            "caller".to_owned(),
            ["first".to_owned(), "second".to_owned()],
            caller_trees,
        ),
        KlibBodyLibrary::new("first".to_owned(), Vec::new(), first_trees),
        KlibBodyLibrary::new("second".to_owned(), Vec::new(), second_trees),
    ])
    .expect("three modules");
    let root = caller["a"].klib_body_callable().expect("signed caller");

    let mut unit = DependencyBodyUnit::default();
    let decline = unit
        .lower_function(root, &bodies, &KlibCalleeFacts::default())
        .expect_err("the producer graph has two declaring modules");
    assert_unit_is_empty(&unit);
    assert_eq!(
        decline.to_string(),
        "the KLIB body of `demo.a` (it calls `demo.b`, whose declaration multiple producer dependencies serialize)"
    );
}

#[test]
fn a_local_body_declaration_wins_over_an_incompatible_dependency_duplicate() {
    let (caller, caller_trees) = selected_demo_module(
        "caller",
        &IDENTITY_AND_CALLER,
        &["a", "b"],
        identity_and_caller,
    );
    let dependency_shape: [Shape; 1] = [("b", &[T::Int], T::String)];
    let (dependency, dependency_trees) =
        selected_demo_module("dependency", &dependency_shape, &["b"], identity_and_caller);
    assert_eq!(
        caller["b"].declaration_signature, dependency["b"].declaration_signature,
        "return types do not distinguish public call signatures"
    );
    let bodies = KlibDeclarationBodies::from_body_libraries(vec![
        KlibBodyLibrary::new("caller".to_owned(), ["dependency".to_owned()], caller_trees),
        KlibBodyLibrary::new("dependency".to_owned(), Vec::new(), dependency_trees),
    ])
    .expect("two modules");
    let root = caller["a"].klib_body_callable().expect("signed caller");

    let mut unit = DependencyBodyUnit::default();
    unit.lower_function(root, &bodies, &KlibCalleeFacts::default())
        .expect("the caller-local declaration wins");
    validated(unit.ir());
    assert_eq!(unit.ir().functions.len(), 2);
}

#[test]
fn duplicate_producer_edges_still_select_one_dependency_origin() {
    let (caller, caller_trees) =
        selected_demo_module("caller", &IDENTITY_AND_CALLER, &["a"], identity_and_caller);
    let (_, dependency_trees) = selected_demo_module(
        "dependency",
        &IDENTITY_AND_CALLER,
        &["b"],
        identity_and_caller,
    );
    let bodies = KlibDeclarationBodies::from_body_libraries(vec![
        KlibBodyLibrary::new(
            "caller".to_owned(),
            ["dependency".to_owned(), "dependency".to_owned()],
            caller_trees,
        ),
        KlibBodyLibrary::new("dependency".to_owned(), Vec::new(), dependency_trees),
    ])
    .expect("two modules");
    let root = caller["a"].klib_body_callable().expect("signed caller");

    let mut unit = DependencyBodyUnit::default();
    unit.lower_function(root, &bodies, &KlibCalleeFacts::default())
        .expect("duplicate edges name one exact dependency");
    validated(unit.ir());
    assert_eq!(unit.ir().functions.len(), 2);
}

#[test]
fn a_body_call_reaches_a_transitive_producer_dependency() {
    let (caller, caller_trees) =
        selected_demo_module("caller", &IDENTITY_AND_CALLER, &["a"], identity_and_caller);
    let (_, dependency_trees) = selected_demo_module(
        "dependency",
        &IDENTITY_AND_CALLER,
        &["b"],
        identity_and_caller,
    );
    let bodies = KlibDeclarationBodies::from_body_libraries(vec![
        KlibBodyLibrary::new("caller".to_owned(), ["bridge".to_owned()], caller_trees),
        KlibBodyLibrary::new(
            "bridge".to_owned(),
            ["dependency".to_owned()],
            KlibIrModuleTrees::default(),
        ),
        KlibBodyLibrary::new("dependency".to_owned(), Vec::new(), dependency_trees),
    ])
    .expect("three modules");
    let root = caller["a"].klib_body_callable().expect("signed caller");

    let mut unit = DependencyBodyUnit::default();
    unit.lower_function(root, &bodies, &KlibCalleeFacts::default())
        .expect("the producer graph is transitive");
    validated(unit.ir());
    assert_eq!(unit.ir().functions.len(), 2);
}

// --- Equality and negation ----------------------------------------------------------------------

/// `f(a, b) = a OP b`, with the built-in call `build` makes of the two parameter reads.
fn binary(
    params: &'static [T],
    build: impl Fn(&mut Body, KlibIrExprId, KlibIrExprId) -> KlibIrExprId,
) -> Demo {
    demo(&[("f", params, T::Boolean)], |_, body| {
        let lhs = body.param(0);
        let rhs = body.param(1);
        let value = build(body, lhs, rhs);
        Some(vec![body.ret(value)])
    })
}

#[test]
fn equality_built_ins_lower_as_the_source_operators_do() {
    let int: &[T] = &[T::Int, T::Int];
    let double: &[T] = &[T::Double, T::Double];
    let string: &[T] = &[T::String, T::String];
    let any: &[T] = &[T::NullableAny, T::NullableAny];
    type Build = fn(&mut Body, KlibIrExprId, KlibIrExprId) -> KlibIrExprId;
    let cases: [(&'static [T], &str, &str, Build); 8] = [
        (int, "Int", "a == b", |body, a, b| {
            body.builtin(eqeq(), vec![a, b], Some("EQEQ"))
        }),
        (int, "Int", "a != b", |body, a, b| {
            let equal = body.builtin(eqeq(), vec![a, b], Some("EXCLEQ"));
            body.builtin(not(), vec![equal], Some("EXCLEQ"))
        }),
        (int, "Int", "!(a == b)", |body, a, b| {
            let equal = body.builtin(eqeq(), vec![a, b], Some("EQEQ"));
            body.builtin(not(), vec![equal], None)
        }),
        (double, "Double", "a == b", |body, a, b| {
            body.builtin(ieee754equals("Double"), vec![a, b], Some("EQEQ"))
        }),
        (double, "Double", "a != b", |body, a, b| {
            let equal = body.builtin(ieee754equals("Double"), vec![a, b], Some("EXCLEQ"));
            body.builtin(not(), vec![equal], Some("EXCLEQ"))
        }),
        (string, "String", "a == b", |body, a, b| {
            body.builtin(eqeq(), vec![a, b], Some("EQEQ"))
        }),
        (any, "Any?", "a === b", |body, a, b| {
            body.builtin(eqeqeq(), vec![a, b], Some("EQEQEQ"))
        }),
        (any, "Any?", "a !== b", |body, a, b| {
            let identical = body.builtin(eqeqeq(), vec![a, b], Some("EXCLEQEQ"));
            body.builtin(not(), vec![identical], Some("EXCLEQEQ"))
        }),
    ];
    for (params, source_type, operator, build) in cases {
        let source = format!(
            "fun f(a: {source_type}, b: {source_type}): Boolean {{\n return {operator}\n}}\n"
        );
        assert_eq!(
            lowered_f(&binary(params, build)),
            source_body(&source, "f", 2),
            "{operator} on {source_type}"
        );
    }
}

#[test]
fn a_serialized_eqeq_over_floating_operands_is_structural_equality() {
    // kotlinc's generated value-class `equals` compares its `Double` fields with `EQEQ`: the
    // total-order `Double.equals`, never the IEEE comparison a source `==` serializes as.
    let doubles = binary(&[T::Double, T::Double], |body, a, b| {
        body.builtin(eqeq(), vec![a, b], Some("EQEQ"))
    });
    assert_eq!(lowered_f(&doubles), "scope {scope {return@Some(0) Eq.Structural(v0!: Double, v1!: Double): Boolean: Nothing}: Nothing}");
}

#[test]
fn negation_lowers_as_the_source_operator_does() {
    let demo = demo(&[("f", &[T::Boolean], T::Boolean)], |_, body| {
        let a = body.param(0);
        let negated = body.builtin(not(), vec![a], None);
        Some(vec![body.ret(negated)])
    });
    let lowered = lowered_f(&demo);
    assert_eq!(
        lowered,
        source_body("fun f(a: Boolean): Boolean {\n return !a\n}\n", "f", 1)
    );
    assert_eq!(
        lowered,
        "scope {scope {return@Some(0) negation Eq(v0!: Boolean, Boolean(false)): Boolean: \
         Nothing}: Nothing}"
    );
}

#[test]
fn a_negation_with_the_origin_older_producers_serialize_lowers_as_the_bare_negation() {
    // A producer before the K2 front end marks a source `!` with the `EXCL` origin.
    let lowered = |origin: Option<&'static str>| {
        let demo = demo(&[("f", &[T::Boolean], T::Boolean)], move |_, body| {
            let a = body.param(0);
            let negated = body.builtin(not(), vec![a], origin);
            Some(vec![body.ret(negated)])
        });
        lowered_f(&demo)
    };
    assert_eq!(lowered(Some("EXCL")), lowered(None));
    assert_eq!(
        lowered(Some("EXCL")),
        source_body("fun f(a: Boolean): Boolean {\n return !a\n}\n", "f", 1)
    );
}

#[test]
fn a_nullable_function_value_without_a_null_proof_is_not_invoked() {
    // `Function.invoke` is declared on the non-null function class, so a bare read of a nullable
    // function value is invoked only under the null proof every smart-cast read needs.
    let demo = demo(&[("f", &[T::NullableFunction0Int], T::Int)], |_, body| {
        let function = body.param(0);
        let invoke = super::demo_package::operator(&["kotlin"], Some("Function0"), "invoke", &[]);
        let invocation = body.call_signature(invoke.0, vec![function], None, T::Int);
        Some(vec![body.ret(invocation)])
    });
    assert_eq!(
        demo.declined("f", &[]),
        "the KLIB body of `demo.f` (it uses an invocation of a nullable function value)"
    );
}

#[test]
fn a_branch_value_read_after_its_null_test_failed_narrows_as_source_does() {
    for (origin, source) in [
        (
            "IF",
            "fun f(a: String?): String {\n return if (a == null) \"x\" else a\n}\n",
        ),
        (
            "WHEN",
            "fun f(a: String?): String {\n return when {\n a == null -> \"x\"\n else -> a\n }\n}\n",
        ),
    ] {
        let demo = demo(&[("f", &[T::NullableString], T::String)], |_, body| {
            let checked = body.param(0);
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            let condition = body.builtin(eqeq(), vec![checked, null], Some("EQEQ"));
            let absent = body.string("x");
            let present = body.param(0);
            let value = body.when_(origin, vec![(condition, absent)], present, T::String);
            Some(vec![body.ret(value)])
        });
        assert_eq!(lowered_f(&demo), source_body(source, "f", 1), "{origin}");
    }
}

#[test]
fn a_nullable_function_value_under_a_null_proof_invokes_as_source_does() {
    let parameter = demo(&[("f", &[T::NullableFunction0Int], T::Int)], |_, body| {
        let checked = body.param(0);
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let equals = body.builtin(eqeq(), vec![checked, null], Some("EQEQ"));
        let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
        let function = body.param(0);
        let invoke = super::demo_package::operator(&["kotlin"], Some("Function0"), "invoke", &[]);
        let invocation = body.call_signature(invoke.0, vec![function], None, T::Int);
        let fallback = body.int(0);
        let guarded = body.when_("IF", vec![(condition, invocation)], fallback, T::Int);
        Some(vec![body.ret(guarded)])
    });
    assert_eq!(
        lowered_f(&parameter),
        source_body(
            "fun f(a: (() -> Int)?): Int {\n return if (a != null) a() else 0\n}\n",
            "f",
            1
        )
    );

    let local = demo(&[("f", &[T::NullableFunction0Int], T::Int)], |_, body| {
        let initial = body.param(0);
        let (variable, symbol) = body.val(T::NullableFunction0Int, initial);
        let checked = body.get(&symbol, T::NullableFunction0Int);
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let equals = body.builtin(eqeq(), vec![checked, null], Some("EQEQ"));
        let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
        let function = body.get(&symbol, T::NullableFunction0Int);
        let invoke = super::demo_package::operator(&["kotlin"], Some("Function0"), "invoke", &[]);
        let invocation = body.call_signature(invoke.0, vec![function], None, T::Int);
        let fallback = body.int(0);
        let guarded = body.when_("IF", vec![(condition, invocation)], fallback, T::Int);
        Some(vec![variable, body.ret(guarded)])
    });
    assert_eq!(
        lowered_f(&local),
        source_body(
            "fun f(a: (() -> Int)?): Int {\n val g = a\n return if (g != null) g() else 0\n}\n",
            "f",
            1
        )
    );
}

#[test]
fn a_local_initialized_from_a_read_a_null_test_proved_is_proven_too() {
    // if (a != null) { val g: (() -> Int)? = a; return g() }; return 0
    // where the producer declares the local nullable and serializes the bare read of `g`, as it
    // does the temporary of a destructuring declaration
    let demo = demo(&[("f", &[T::NullableFunction0Int], T::Int)], |_, body| {
        let checked = body.param(0);
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let equals = body.builtin(eqeq(), vec![checked, null], Some("EQEQ"));
        let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
        let initial = body.param(0);
        let (variable, symbol) = body.val(T::NullableFunction0Int, initial);
        let function = body.get(&symbol, T::NullableFunction0Int);
        let invoke = super::demo_package::operator(&["kotlin"], Some("Function0"), "invoke", &[]);
        let invocation = body.call_signature(invoke.0, vec![function], None, T::Int);
        let returned = body.ret(invocation);
        let then = body.block(vec![variable, returned], T::Unit);
        let otherwise = body.block(Vec::new(), T::Unit);
        let guarded = body.when_("IF", vec![(condition, then)], otherwise, T::Unit);
        let zero = body.int(0);
        Some(vec![KlibIrStatement::Expression(guarded), body.ret(zero)])
    });
    // The local keeps its declared nullable type, and the read of it under the proof is cast to
    // the non-null function type the invocation needs.
    assert_eq!(
        lowered_f(&demo),
        "scope {scope {exhaustive:Unit when[Ne.Structural(v0!: () -> Int?, Null: Null): Boolean -> \
         {val v1: () -> Int? = v0!: () -> Int?; return@Some(0) invoke(Cast<() -> Int>(v1!: () -> \
         Int?): () -> Int): Int: Nothing}: Nothing, else -> {{}: Unit => Unit}: Unit]: Unit; \
         return@Some(0) Int(0): Int: Nothing}: Nothing}"
    );
}

#[test]
fn a_nullable_type_parameter_under_a_null_proof_narrows_as_source_does() {
    let demo = demo(
        &[
            ("accept", &[T::Any], T::Int),
            ("f", &[T::NullableP], T::Int),
        ],
        |name, body| {
            if name == "accept" {
                let result = body.int(1);
                return Some(vec![body.ret(result)]);
            }
            let checked = body.param(0);
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            let equals = body.builtin(eqeq(), vec![checked, null], Some("EQEQ"));
            let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
            let argument = body.param(0);
            let call = body.call("accept", vec![argument], T::Int);
            let fallback = body.int(0);
            let guarded = body.when_("IF", vec![(condition, call)], fallback, T::Int);
            Some(vec![body.ret(guarded)])
        },
    );
    let mut unit = DependencyBodyUnit::default();
    let f = demo
        .lower(&mut unit, "f", &["f", "accept"])
        .expect("lowers");
    validated(unit.ir());
    assert!(unit.ir().exprs.iter().any(|expr| {
        matches!(
            expr,
            crate::ir::IrExpr::TypeOp {
                op: crate::ir::IrTypeOp::Cast,
                same_erased_upper_bound: true,
                ..
            }
        )
    }));
    let lowered = lowered_body(&unit, f);
    let (_, metadata_tail) = lowered
        .split_once("metadata-tp:")
        .expect("the KLIB body names its formal");
    let metadata_id = &metadata_tail[..metadata_tail
        .chars()
        .take_while(char::is_ascii_digit)
        .count()];
    let source = source_body(
        "fun accept(a: Any): Int {\n return 1\n}\nfun <P> f(a: P?): Int {\n return if (a != null) accept(a) else 0\n}\n",
        "f",
        1,
    );
    let (_, source_tail) = source
        .split_once("tp:")
        .expect("the source body names its formal");
    let source_id = &source_tail[..source_tail
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ':')
        .count()];
    assert_eq!(
        lowered.replace(&format!("metadata-tp:{metadata_id}"), "P"),
        source.replace(&format!("tp:{source_id}"), "P"),
    );
}

#[test]
fn a_condition_proven_local_under_an_implicit_cast_narrows_as_source_does() {
    let demo = demo(&[("f", &[T::NullableString], T::String)], |_, body| {
        let initial = body.param(0);
        let (variable, symbol) = body.val(T::NullableString, initial);
        let checked = body.get(&symbol, T::NullableString);
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let equals = body.builtin(eqeq(), vec![checked, null], Some("EQEQ"));
        let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
        let proven = body.get(&symbol, T::NullableString);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, proven, T::String);
        let fallback = body.string("");
        let guarded = body.when_("IF", vec![(condition, cast)], fallback, T::String);
        Some(vec![variable, body.ret(guarded)])
    });
    assert_eq!(
        lowered_f(&demo),
        source_body(
            "fun f(a: String?): String {\n val g = a\n return if (g != null) g else \"\"\n}\n",
            "f",
            1
        )
    );
}

/// A branch that is a read of a value its condition proves non-null is that value's smart cast, as
/// the source's branch is; a block of that one read is the same read.
#[test]
fn a_proven_read_as_a_branch_result_narrows_as_source_does() {
    let form = |wrapped: bool| {
        demo(&[("f", &[T::NullableString], T::String)], |_, body| {
            let initial = body.param(0);
            let (variable, symbol) = body.val(T::NullableString, initial);
            let checked = body.get(&symbol, T::NullableString);
            let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
            let equals = body.builtin(eqeq(), vec![checked, null], Some("EQEQ"));
            let condition = body.builtin(not(), vec![equals], Some("EXCLEQ"));
            let mut branch = body.get(&symbol, T::NullableString);
            if wrapped {
                branch = body.block(vec![KlibIrStatement::Expression(branch)], T::NullableString);
            }
            let fallback = body.string("");
            let guarded = body.when_("IF", vec![(condition, branch)], fallback, T::String);
            Some(vec![variable, body.ret(guarded)])
        })
    };
    assert_eq!(
        lowered_f(&form(false)),
        source_body(
            "fun f(a: String?): String {\n val g = a\n return if (g != null) g else \"\"\n}\n",
            "f",
            1
        )
    );
    assert_eq!(
        lowered_f(&form(true)),
        "scope {scope {val v1: String? = v0!: String?; return@Some(0) when[Ne.Structural(v1!: \
         String?, Null: Null): Boolean -> Cast<String>({ => v1!: String?}: String?): String, \
         else -> String(\"\"): String]: String: Nothing}: Nothing}"
    );
}

#[test]
fn an_ieee754_equality_reads_a_proven_non_null_operand_at_its_floating_point_type() {
    let proven = || {
        demo(
            &[("f", &[T::Double, T::NullableDouble], T::Boolean)],
            |_, body| {
                let (a, b) = (body.param(0), body.param(1));
                let equal = body.builtin(ieee754equals("Double"), vec![a, b], Some("EQEQ"));
                let checked = body.param(1);
                let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
                let absent = body.builtin(eqeq(), vec![checked, null], Some("EQEQ"));
                let condition = body.builtin(not(), vec![absent], Some("EXCLEQ"));
                let otherwise = body.boolean(false);
                let guarded = body.when_("IF", vec![(condition, equal)], otherwise, T::Boolean);
                Some(vec![body.ret(guarded)])
            },
        )
    };
    assert_eq!(
        lowered_f(&proven()),
        "scope {scope {return@Some(0) when[Ne.Structural(v1!: Double?, Null: Null): Boolean -> \
         Eq.Ieee754(v0!: Double, ImplicitCoercion<Double>(v1!: Double?): Double): Boolean, \
         else -> Boolean(false): Boolean]: Boolean: Nothing}: Nothing}"
    );
}

#[test]
fn an_ieee754_equality_reads_an_operand_a_type_test_proved() {
    let demo = demo(
        &[("f", &[T::Double, T::NullableAny], T::Boolean)],
        |_, body| {
            let (a, b) = (body.param(0), body.param(1));
            let proved = body.type_operator(KlibIrTypeOperator::ImplicitCast, b, T::Double);
            let equal = body.builtin(ieee754equals("Double"), vec![a, proved], Some("EQEQ"));
            Some(vec![body.ret(equal)])
        },
    );
    assert_eq!(
        lowered_f(&demo),
        "scope {scope {return@Some(0) Eq.Ieee754(v0!: Double, \
         ImplicitCoercion<Double>(v1!: kotlin/Any?): Double): Boolean: Nothing}: Nothing}"
    );
}

#[test]
fn an_ieee754_equality_of_an_unproven_nullable_operand_declines() {
    let demo = demo(
        &[("f", &[T::Double, T::NullableDouble], T::Boolean)],
        |_, body| {
            let (a, b) = (body.param(0), body.param(1));
            let equal = body.builtin(ieee754equals("Double"), vec![a, b], Some("EQEQ"));
            Some(vec![body.ret(equal)])
        },
    );
    let decline = demo.declined("f", &[]);
    assert!(
        decline.starts_with("the KLIB body of `demo.f`"),
        "an operand no null test proves is not coerced to its non-null type: {decline}"
    );
}

#[test]
fn an_equality_the_checker_would_classify_otherwise_declines() {
    let ints = binary(&[T::Int, T::Int], |body, a, b| {
        body.builtin(ieee754equals("Double"), vec![a, b], Some("EQEQ"))
    });
    assert_eq!(
        ints.declined("f", &[]),
        "the KLIB body of `demo.f` (it uses an IEEE 754 equality of operands other than one \
         floating-point type)"
    );
    let float_operator = binary(&[T::Double, T::Double], |body, a, b| {
        body.builtin(ieee754equals("Float"), vec![a, b], Some("EQEQ"))
    });
    assert_eq!(
        float_operator.declined("f", &[]),
        "the KLIB body of `demo.f` (its serialized declaration disagrees with the selected one: \
         `ieee754equals` compares operands of another type than its own)"
    );
}

#[test]
fn a_not_in_of_a_membership_call_negates_the_call() {
    const SHAPES: [Shape; 2] = [("has", &[T::Int], T::Boolean), ("f", &[T::Int], T::Boolean)];
    let lowered = |outer_origin: Option<&'static str>, inner_origin: Option<&'static str>| {
        let demo = demo(&SHAPES, move |name, body| {
            let a = body.param(0);
            let value = match name {
                "f" => {
                    let signature = body.signatures["has"].clone();
                    let has = body.call_signature(signature, vec![a], inner_origin, T::Boolean);
                    body.builtin(not(), vec![has], outer_origin)
                }
                _ => body.boolean(true),
            };
            Some(vec![body.ret(value)])
        });
        let mut unit = DependencyBodyUnit::default();
        let f = demo.lower(&mut unit, "f", &["f", "has"]).expect("lowers");
        validated(unit.ir());
        lowered_body(&unit, f)
    };
    // `x !in c` is `!c.contains(x)`, as the bare negation of the same call lowers.
    let plain_negation = lowered(None, None);
    assert_eq!(lowered(Some("NOT_IN"), Some("NOT_IN")), plain_negation);
    assert_eq!(lowered(Some("NOT_IN"), Some("IN")), plain_negation);
    assert_eq!(
        plain_negation,
        "scope {scope {return@Some(0) negation Eq(call has(v0!: Int): Boolean, \
         Boolean(false)): Boolean: Nothing}: Nothing}"
    );
}

#[test]
fn a_not_in_of_an_inlined_membership_negates_the_inline_block() {
    const SHAPES: [Shape; 2] = [("has", &[T::Int], T::Boolean), ("f", &[T::Int], T::Boolean)];
    let lowered = |inlined: bool| {
        let demo = demo(&SHAPES, move |name, body| {
            let a = body.param(0);
            let value = match name {
                "f" => {
                    let signature = body.signatures["has"].clone();
                    let has = body.call_signature(signature, vec![a], Some("NOT_IN"), T::Boolean);
                    let membership = if inlined {
                        // The prepared body inlined the `contains` the `in` called.
                        body.expr(
                            T::Boolean,
                            KlibIrExprKind::Block {
                                statements: vec![KlibIrStatement::Expression(has)],
                                origin: Some("INLINE_ARGS_CONTAINER".to_owned()),
                            },
                        )
                    } else {
                        has
                    };
                    body.builtin(not(), vec![membership], Some("NOT_IN"))
                }
                _ => body.boolean(true),
            };
            Some(vec![body.ret(value)])
        });
        let mut unit = DependencyBodyUnit::default();
        let f = demo.lower(&mut unit, "f", &["f", "has"]).expect("lowers");
        validated(unit.ir());
        lowered_body(&unit, f)
    };
    // The negation wraps the block the inlined call is the value of.
    assert_eq!(
        lowered(true),
        "scope {scope {return@Some(0) negation Eq({ => call has(v0!: Int): Boolean}: Boolean, \
         Boolean(false)): Boolean: Nothing}: Nothing}"
    );
    let empty_block = demo(&[("f", &[], T::Boolean)], |_, body| {
        let block = body.expr(
            T::Boolean,
            KlibIrExprKind::Block {
                statements: Vec::new(),
                origin: Some("INLINE_ARGS_CONTAINER".to_owned()),
            },
        );
        let negated = body.builtin(not(), vec![block], Some("NOT_IN"));
        Some(vec![body.ret(negated)])
    });
    assert_eq!(
        empty_block.declined("f", &[]),
        "the KLIB body of `demo.f` (its serialized declaration disagrees with the selected one: \
         a `!in` negates no membership call)"
    );
}

#[test]
fn a_negation_of_another_source_form_declines() {
    let not_in = demo(&[("f", &[T::Boolean], T::Boolean)], |_, body| {
        let a = body.param(0);
        let negated = body.builtin(not(), vec![a], Some("NOT_IN"));
        Some(vec![body.ret(negated)])
    });
    assert_eq!(
        not_in.declined("f", &[]),
        "the KLIB body of `demo.f` (its serialized declaration disagrees with the selected one: \
         a `!in` negates no membership call)"
    );
    let bare = demo(&[("f", &[T::Boolean], T::Boolean)], |_, body| {
        let a = body.param(0);
        let negated = body.builtin(not(), vec![a], Some("EXCLEQ"));
        Some(vec![body.ret(negated)])
    });
    assert_eq!(
        bare.declined("f", &[]),
        "the KLIB body of `demo.f` (its serialized declaration disagrees with the selected one: \
         a `!=` negates no built-in equality)"
    );
}

// --- Local variables ----------------------------------------------------------------------------

#[test]
fn local_variables_lower_as_the_source_declarations_do() {
    let demo = demo(&[("f", &[T::Int], T::Int)], |_, body| {
        let a = body.param(0);
        let (x_declaration, x) = body.val(T::Int, a);
        let x_read = body.get(&x, T::Int);
        let (y_declaration, y) = body.var(T::Int, x_read);
        let a = body.param(0);
        let assignment = body.set(&y, a);
        let y_read = body.get(&y, T::Int);
        Some(vec![
            x_declaration,
            y_declaration,
            assignment,
            body.ret(y_read),
        ])
    });
    let lowered = lowered_f(&demo);
    assert_eq!(
        lowered,
        source_body(
            "fun f(a: Int): Int {\n val x = a\n var y = x\n y = a\n return y\n}\n",
            "f",
            1
        )
    );
    assert_eq!(
        lowered,
        "scope {scope {val v1: Int = v0!: Int; val v2: Int = v1!: Int; v2 = v0!: Int: Unit; \
         return@Some(0) v2~: Int: Nothing}: Nothing}"
    );
}

#[test]
fn unmodelled_local_variables_decline_by_form() {
    let cases: [(u64, &str, bool, &str); 4] = [
        (
            0b1000 | 0b10,
            "DEFINED",
            true,
            "it uses a `lateinit` variable",
        ),
        (0b100, "DEFINED", true, "it uses a `const` variable"),
        (
            0,
            "IR_TEMPORARY_VARIABLE_FOR_INLINED_PARAMETER",
            true,
            "it uses a compiler-introduced variable",
        ),
        (
            0b1,
            "IR_TEMPORARY_VARIABLE",
            true,
            "it uses a mutable or annotated compiler temporary",
        ),
    ];
    for (flags, origin, initialized, reason) in cases {
        let demo = demo(&[("f", &[T::Int], T::Int)], |_, body| {
            let a = body.param(0);
            let (declaration, x) =
                body.variable_with(T::Int, initialized.then_some(a), flags, origin);
            let read = body.get(&x, T::Int);
            Some(vec![declaration, body.ret(read)])
        });
        assert_eq!(
            demo.declined("f", &[]),
            format!("the KLIB body of `demo.f` ({reason})")
        );
    }
}

/// A compiler temporary, such as the cast `other` of a data class's `equals`, is an unnamed `val`
/// the source never names.
#[test]
fn a_compiler_temporary_lowers_as_an_unnamed_local() {
    let demo = demo(&[("f", &[T::Int], T::Int)], |_, body| {
        let a = body.param(0);
        let (declaration, x) = body.variable_with(T::Int, Some(a), 0, "IR_TEMPORARY_VARIABLE");
        let read = body.get(&x, T::Int);
        Some(vec![declaration, body.ret(read)])
    });
    let mut unit = DependencyBodyUnit::default();
    let function = demo
        .lower(&mut unit, "f", &[])
        .unwrap_or_else(|decline| panic!("{decline}"));
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, function),
        "scope {scope {temp v1: Int = v0!: Int; return@Some(0) v1!: Int: Nothing}: Nothing}"
    );
}

/// An inlined loop's induction counter is a compiler `var`: an unnamed reassignable local.
#[test]
fn a_mutable_compiler_temporary_lowers_as_an_unnamed_reassignable_local() {
    let demo = demo(&[("f", &[T::Int], T::Int)], |_, body| {
        let a = body.param(0);
        let (declaration, x) = body.variable_with(T::Int, Some(a), 0b10, "IR_TEMPORARY_VARIABLE");
        let value = body.param(0);
        let assign = body.set(&x, value);
        let read = body.get(&x, T::Int);
        Some(vec![declaration, assign, body.ret(read)])
    });
    let mut unit = DependencyBodyUnit::default();
    let function = demo
        .lower(&mut unit, "f", &[])
        .unwrap_or_else(|decline| panic!("{decline}"));
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, function),
        "scope {scope {temp v1: Int = v0!: Int; v1 = v0!: Int: Unit; return@Some(0) v1~: Int: Nothing}: Nothing}"
    );
}

/// An unsigned constant is serialized as its signed value of the same width, typed unsigned: the
/// bits are the unsigned value's, and a constant of any other mismatched type still declines.
#[test]
fn an_unsigned_constant_keeps_the_bits_its_signed_serialization_carries() {
    use crate::ir::IrConst;
    use crate::klib_lowering::body_lowering::constant_value;
    use crate::metadata::klib_ir::KlibIrConstant;
    assert_eq!(
        constant_value(&KlibIrConstant::Int(-1), Ty::UInt).unwrap(),
        (IrConst::UInt(u32::MAX), Ty::UInt)
    );
    assert_eq!(
        constant_value(&KlibIrConstant::Long(-1), Ty::ULong).unwrap(),
        (IrConst::ULong(u64::MAX), Ty::ULong)
    );
    assert_eq!(
        constant_value(&KlibIrConstant::Byte(-1), Ty::UByte).unwrap(),
        (IrConst::UByte(u8::MAX), Ty::UByte)
    );
    assert_eq!(
        constant_value(&KlibIrConstant::Short(-1), Ty::UShort).unwrap(),
        (IrConst::UShort(u16::MAX), Ty::UShort)
    );
    assert_eq!(
        constant_value(&KlibIrConstant::Long(-1), Ty::UInt),
        Err(KlibBodyDeclineReason::UnsupportedOperation(
            "a constant of another type than its value's"
        ))
    );
}

/// A local declared without an initializer and assigned later lowers as the source declaration
/// does: a reassignable binding holding the deferred type's zero until its definite assignment.
#[test]
fn a_deferred_local_lowers_as_the_source_declaration() {
    for (flags, keyword) in [(0, "val"), (0b10, "var")] {
        let demo = demo(&[("f", &[T::Int], T::Int)], |_, body| {
            let (declaration, x) = body.variable_with(T::Int, None, flags, "DEFINED");
            let a = body.param(0);
            let assignment = body.set(&x, a);
            let read = body.get(&x, T::Int);
            Some(vec![declaration, assignment, body.ret(read)])
        });
        let mut unit = DependencyBodyUnit::default();
        let f = demo
            .lower(&mut unit, "f", &[])
            .unwrap_or_else(|decline| panic!("{decline}"));
        validated(unit.ir());
        assert_eq!(
            unit.ir()
                .deferred_local_types
                .values()
                .copied()
                .collect::<Vec<_>>(),
            vec![Ty::Int],
            "{keyword}"
        );
        assert_eq!(
            lowered_body(&unit, f),
            source_body(
                &format!("fun f(a: Int): Int {{\n {keyword} x: Int\n x = a\n return x\n}}\n"),
                "f",
                1
            ),
            "{keyword}"
        );
    }
}

#[test]
fn an_assignment_to_a_val_declines() {
    let demo = demo(&[("f", &[T::Int], T::Int)], |_, body| {
        let a = body.param(0);
        let (declaration, x) = body.val(T::Int, a);
        let a = body.param(0);
        let assignment = body.set(&x, a);
        let read = body.get(&x, T::Int);
        Some(vec![declaration, assignment, body.ret(read)])
    });
    assert_eq!(
        demo.declined("f", &[]),
        "the KLIB body of `demo.f` (it uses an assignment that initializes a `val`)"
    );
}

// --- Implicit casts -----------------------------------------------------------------------------

struct StringToAny;

impl crate::assignable::TypeOracle for StringToAny {
    fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
        if ty == Ty::String {
            vec![Ty::obj("kotlin/Any")]
        } else {
            Vec::new()
        }
    }
}

#[test]
fn klib_ordinary_upcast_uses_explicit_class_evidence() {
    let demo = demo(&[("f", &[T::String], T::Any)], |_, body| {
        let value = body.param(0);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, value, T::Any);
        Some(vec![body.ret(cast)])
    });
    let mut unsupported = DependencyBodyUnit::default();
    let decline = demo.lower(&mut unsupported, "f", &[]).unwrap_err();
    assert_eq!(decline.reason(), &KlibBodyDeclineReason::ImplicitConversion);
    assert_unit_is_empty(&unsupported);

    let facts = KlibCalleeFacts::default().with_type_oracle(&StringToAny);
    let mut supported = DependencyBodyUnit::default();
    let function = supported
        .lower_function(demo.callable("f"), &demo.bodies, &facts)
        .expect("the explicit semantic model proves the reference upcast");
    validated(supported.ir());
    assert_eq!(
        lowered_body(&supported, function),
        source_body("fun f(a: String): Any { return a }", "f", 1)
    );
}

/// A function value used as a function type of the same arity whose arguments it does not fit
/// (`(CharSequence) -> Unit` as `(Any) -> Unit`) is the class used as its function type that a
/// producer plugin serializes without a cast; one of another arity is no function of that type
/// and declines.
#[test]
fn a_function_class_adapts_to_a_function_type_of_its_arity_only() {
    let build = |name: &str, body: &mut Body| {
        if name != "f" {
            return Some(Vec::new());
        }
        let value = body.param(0);
        let call = body.call("g", vec![value], T::Unit);
        Some(vec![KlibIrStatement::Expression(call)])
    };
    let demo_same = demo(
        &[
            ("g", &[T::Function1AnyUnit], T::Unit),
            ("f", &[T::Function1CharSequenceUnit], T::Unit),
        ],
        build,
    );
    // The class model: a function type is an instance of its function classifier.
    struct FunctionClasses;
    impl crate::assignable::TypeOracle for FunctionClasses {
        fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
            vec![crate::libraries::function_classifiers::supertype_classifier(ty)]
        }
    }
    let facts = KlibCalleeFacts::default().with_type_oracle(&FunctionClasses);
    let mut unit = DependencyBodyUnit::default();
    unit.lower_function(demo_same.callable("f"), &demo_same.bodies, &facts)
        .expect("a function of the same arity adapts to the function type");
    validated(unit.ir());

    let demo_other = demo(
        &[
            ("g", &[T::Function1AnyUnit], T::Unit),
            ("f", &[T::Function0Int], T::Unit),
        ],
        build,
    );
    assert_eq!(
        demo_other.declined("f", &[]),
        "the KLIB body of `demo.f` (it converts a value implicitly)"
    );
}

/// A function invocation passes a value of a subtype of the function type's parameter with no
/// cast node, as `suspendCoroutine` passes its `SafeContinuation` to its
/// `(Continuation<T>) -> Unit` block. The value is one of the parameter type by subsumption,
/// proved by the class model and never assumed without it.
#[test]
fn a_subtype_invocation_argument_passes_by_subsumption_with_class_evidence() {
    struct Classes;
    impl crate::assignable::TypeOracle for Classes {
        fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
            if ty == Ty::String {
                vec![Ty::obj("kotlin/CharSequence")]
            } else {
                Vec::new()
            }
        }
    }
    let demo = demo(
        &[("f", &[T::Function1CharSequenceUnit, T::String], T::Unit)],
        |_, body| {
            let block = body.param(0);
            let value = body.param(1);
            let invoke = super::demo_package::operator(
                &["kotlin"],
                Some("Function1"),
                "invoke",
                &[T::NullableAny.kotlin()],
            );
            let invocation = body.call_signature(invoke.0, vec![block, value], None, T::Unit);
            Some(vec![KlibIrStatement::Expression(invocation)])
        },
    );
    let mut unsupported = DependencyBodyUnit::default();
    let decline = demo.lower(&mut unsupported, "f", &[]).unwrap_err();
    assert_eq!(decline.reason(), &KlibBodyDeclineReason::ImplicitConversion);
    assert_unit_is_empty(&unsupported);

    let classes = Classes;
    let facts = KlibCalleeFacts::default().with_type_oracle(&classes);
    let mut supported = DependencyBodyUnit::default();
    let function = supported
        .lower_function(demo.callable("f"), &demo.bodies, &facts)
        .expect("the explicit semantic model proves the argument's subtype");
    validated(supported.ir());
    assert_eq!(
        lowered_body(&supported, function),
        super::demo_package::source_body_with_stdlib(
            "fun f(a: (CharSequence) -> Unit, b: String) {\n a(b)\n}\n",
            "f",
            2
        )
    );
}

/// A primitive argument of a function invocation whose parameter is a reference supertype keeps
/// the representation coercion the source invocation carries.
#[test]
fn a_primitive_invocation_argument_keeps_the_source_coercion() {
    struct Classes;
    impl crate::assignable::TypeOracle for Classes {
        fn direct_supertypes(&self, _: Ty) -> Vec<Ty> {
            Vec::new()
        }
    }
    let demo = demo(
        &[("f", &[T::Function1AnyUnit, T::Int], T::Unit)],
        |_, body| {
            let block = body.param(0);
            let value = body.param(1);
            let invoke = super::demo_package::operator(
                &["kotlin"],
                Some("Function1"),
                "invoke",
                &[T::NullableAny.kotlin()],
            );
            let invocation = body.call_signature(invoke.0, vec![block, value], None, T::Unit);
            Some(vec![KlibIrStatement::Expression(invocation)])
        },
    );
    let classes = Classes;
    let facts = KlibCalleeFacts::default().with_type_oracle(&classes);
    let mut unit = DependencyBodyUnit::default();
    let function = unit
        .lower_function(demo.callable("f"), &demo.bodies, &facts)
        .expect("an Int is an Any");
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, function),
        super::demo_package::source_body_with_stdlib(
            "fun f(a: (Any) -> Unit, b: Int) {\n a(b)\n}\n",
            "f",
            2
        )
    );
}

#[test]
fn klib_primitive_upcast_retains_the_common_representation_coercion() {
    struct Classes;
    impl crate::assignable::TypeOracle for Classes {
        fn direct_supertypes(&self, _: Ty) -> Vec<Ty> {
            Vec::new()
        }
    }
    let demo = demo(&[("f", &[T::Int], T::Any)], |_, body| {
        let value = body.param(0);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, value, T::Any);
        Some(vec![body.ret(cast)])
    });
    let classes = Classes;
    let facts = KlibCalleeFacts::default().with_type_oracle(&classes);
    let mut unit = DependencyBodyUnit::default();
    let function = unit
        .lower_function(demo.callable("f"), &demo.bodies, &facts)
        .unwrap();
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, function),
        source_body("fun f(a: Int): Any { return a }", "f", 1)
    );
}

/// The cast the declaring compilation proved of a primitive to a supertype classifier that applies
/// other type arguments than the primitive's hierarchy does (`Int` as `Comparable<Any?>`, which the
/// stdlib's `CodePoint.compareTo` states) is the coercion that boxes it, as the upcast to the
/// classifier is.
#[test]
fn an_implicit_cast_of_a_primitive_to_another_application_of_its_supertype_boxes_it() {
    struct IntIsComparable;
    impl crate::assignable::TypeOracle for IntIsComparable {
        fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
            if ty == Ty::Int {
                vec![Ty::obj_args("kotlin/Comparable", &[Ty::Int])]
            } else {
                Vec::new()
            }
        }
    }
    let demo = demo(&[("f", &[T::Int], T::ComparableNullableAny)], |_, body| {
        let value = body.param(0);
        let cast = body.type_operator(
            KlibIrTypeOperator::ImplicitCast,
            value,
            T::ComparableNullableAny,
        );
        Some(vec![body.ret(cast)])
    });
    let classes = IntIsComparable;
    let facts = KlibCalleeFacts::default().with_type_oracle(&classes);
    let mut unit = DependencyBodyUnit::default();
    let function = unit
        .lower_function(demo.callable("f"), &demo.bodies, &facts)
        .unwrap();
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, function),
        "scope {scope {return@Some(0) ImplicitCoercion<Obj(TypeName(\"kotlin/Comparable\"), \
         [Nullable(Obj(TypeName(\"kotlin/Any\"), []))])>(v0!: Int): Obj(TypeName(\"kotlin/Comparable\"), \
         [Nullable(Obj(TypeName(\"kotlin/Any\"), []))]): Nothing}: Nothing}"
    );
}

/// A class that implements the builtin function classifier of the function type it is used as
/// applies its own type arguments (a runtime's function value answers `Any?` where its consumer
/// declares `Unit`); kotlinc's backends compare none of them.
#[test]
fn a_class_implementing_a_function_classifier_is_a_value_of_the_function_type() {
    use crate::ir::{IrExpr, IrTypeOp};

    struct ArrayListIsFunction;
    impl crate::assignable::TypeOracle for ArrayListIsFunction {
        fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
            if ty.non_null().type_args().len() == 1 && ty.non_null() == array_list() {
                let any = Ty::nullable(Ty::obj("kotlin/Any"));
                vec![Ty::obj_args("kotlin/Function1", &[any, any])]
            } else {
                Vec::new()
            }
        }
    }

    fn array_list() -> Ty {
        Ty::obj_args(
            "kotlin/collections/ArrayList",
            &[Ty::nullable(Ty::obj("kotlin/Any"))],
        )
    }

    let demo = demo(
        &[("f", &[T::ArrayListNullableAny], T::Function1AnyUnit)],
        |_, body| {
            let value = body.param(0);
            Some(vec![body.ret(value)])
        },
    );
    let classes = ArrayListIsFunction;
    let facts = KlibCalleeFacts::default().with_type_oracle(&classes);
    let mut unit = DependencyBodyUnit::default();
    unit.lower_function(demo.callable("f"), &demo.bodies, &facts)
        .expect("the class implements the function classifier of the function type");
    let ir = unit.ir();
    validated(ir);
    let returned = ir
        .exprs
        .iter()
        .find_map(|expr| match expr {
            IrExpr::Return(Some(value)) => Some(*value),
            _ => None,
        })
        .expect("the function returns its value");
    assert!(
        matches!(
            ir.expr(returned),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                ..
            }
        ),
        "expected a representation coercion, got {:?}",
        ir.expr(returned)
    );
}

#[test]
fn only_an_explicit_retyping_supplies_the_applied_supertype_at_a_return() {
    use crate::ir::{IrExpr, IrTypeOp};

    struct ArrayListIsList;
    impl crate::assignable::TypeOracle for ArrayListIsList {
        fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
            if ty == array_list() {
                vec![Ty::obj_args("kotlin/collections/List", ty.type_args())]
            } else {
                Vec::new()
            }
        }
    }

    fn array_list() -> Ty {
        Ty::obj_args(
            "kotlin/collections/ArrayList",
            &[Ty::nullable(Ty::obj("kotlin/Any"))],
        )
    }

    let demo = demo(
        &[
            ("cast", &[T::ArrayListNullableAny], T::ListP),
            ("uncast", &[T::ArrayListNullableAny], T::ListP),
        ],
        |name, body| {
            let value = body.param(0);
            let returned = if name == "cast" {
                body.type_operator(KlibIrTypeOperator::ImplicitCast, value, T::ListP)
            } else {
                value
            };
            Some(vec![body.ret(returned)])
        },
    );
    let classes = ArrayListIsList;
    let facts = KlibCalleeFacts::default().with_type_oracle(&classes);
    let mut uncast = DependencyBodyUnit::default();
    let decline = uncast
        .lower_function(demo.callable("uncast"), &demo.bodies, &facts)
        .unwrap_err();
    assert_eq!(decline.reason(), &KlibBodyDeclineReason::ImplicitConversion);
    assert_unit_is_empty(&uncast);

    let mut cast = DependencyBodyUnit::default();
    cast.lower_function(demo.callable("cast"), &demo.bodies, &facts)
        .expect("the serialized cast supplies the logical return type");
    let ir = cast.ir();
    validated(ir);
    let returned = ir
        .exprs
        .iter()
        .find_map(|expr| match expr {
            IrExpr::Return(Some(value)) => Some(*value),
            _ => None,
        })
        .expect("the function returns its explicitly retyped value");
    let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        type_operand,
        ..
    } = ir.expr(returned)
    else {
        panic!(
            "expected a representation coercion, got {:?}",
            ir.expr(returned)
        );
    };
    assert_eq!(
        type_operand.obj_internal(),
        Some(crate::types::type_name("kotlin/collections/List"))
    );
    assert!(matches!(type_operand.type_args(), [argument] if argument.is_ty_param()));
    assert_eq!(ir.checked_type(returned), Some(*type_operand));
    assert_eq!(ir.checked_type(*arg), Some(array_list()));
}

#[test]
fn an_implicit_cast_to_the_value_type_adds_nothing() {
    let demo = demo(&[("f", &[T::Int], T::Int)], |_, body| {
        let a = body.param(0);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, a, T::Int);
        Some(vec![body.ret(cast)])
    });
    assert_eq!(
        lowered_f(&demo),
        source_body("fun f(a: Int): Int {\n return a\n}\n", "f", 1)
    );
}

#[test]
fn an_implicit_cast_to_the_value_nullable_type_is_the_widening_coercion() {
    let demo = demo(&[("f", &[T::Int], T::NullableInt)], |_, body| {
        let a = body.param(0);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, a, T::NullableInt);
        Some(vec![body.ret(cast)])
    });
    assert_eq!(
        lowered_f(&demo),
        source_body("fun f(a: Int): Int? {\n return a\n}\n", "f", 1)
    );
}

#[test]
fn an_implicit_cast_of_a_nullable_value_to_a_non_null_supertype() {
    use crate::ir::{IrExpr, IrTypeOp};

    let demo = demo(&[("f", &[T::NullableString], T::Any)], |_, body| {
        let value = body.param(0);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, value, T::Any);
        Some(vec![body.ret(cast)])
    });
    let mut unit = DependencyBodyUnit::default();
    let decline = demo.lower(&mut unit, "f", &[]).unwrap_err();
    assert_eq!(decline.reason(), &KlibBodyDeclineReason::ImplicitConversion);
    assert_unit_is_empty(&unit);

    let facts = KlibCalleeFacts::default().with_type_oracle(&StringToAny);
    unit.lower_function(demo.callable("f"), &demo.bodies, &facts)
        .expect("the class model proves the non-null value's supertype");
    let ir = unit.ir();
    validated(ir);
    let returned = ir
        .exprs
        .iter()
        .find_map(|expr| match expr {
            IrExpr::Return(Some(value)) => Some(*value),
            _ => None,
        })
        .expect("the function returns the converted parameter");
    let target = Ty::obj("kotlin/Any");
    assert!(matches!(
        ir.expr(returned),
        IrExpr::TypeOp {
            op: IrTypeOp::Cast,
            type_operand,
            ..
        } if *type_operand == target
    ));
    assert_eq!(ir.checked_type(returned), Some(target));
}

#[test]
fn an_implicit_cast_of_a_primitive_to_another_primitive_checks_the_boxed_value() {
    use crate::ir::{IrExpr, IrTypeOp};

    let cases: [(&'static [T], T, Ty); 2] = [
        (&[T::Int], T::Double, Ty::Double),
        (&[T::Double], T::Float, Ty::Float),
    ];
    for (params, to, target) in cases {
        let demo = demo(&[("f", params, to)], move |_, body| {
            let value = body.param(0);
            let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, value, to);
            Some(vec![body.ret(cast)])
        });
        let mut unit = DependencyBodyUnit::default();
        demo.lower(&mut unit, "f", &[])
            .expect("an implicit cast between primitives lowers as a checked cast");
        let ir = unit.ir();
        validated(ir);
        let returned = ir
            .exprs
            .iter()
            .find_map(|expr| match expr {
                IrExpr::Return(Some(value)) => Some(*value),
                _ => None,
            })
            .expect("the function returns the cast parameter");
        let IrExpr::TypeOp {
            op: IrTypeOp::Cast,
            type_operand,
            arg: boxed,
            ..
        } = ir.expr(returned)
        else {
            panic!("the result is a checked cast, not a conversion");
        };
        assert_eq!(*type_operand, target);
        assert!(matches!(
            ir.expr(*boxed),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                ..
            }
        ));
        assert_eq!(ir.checked_type(returned), Some(target));
    }
}

#[test]
fn an_implicit_cast_of_null_to_a_nullable_type_adds_nothing() {
    let demo = demo(&[("f", &[], T::NullableString)], |_, body| {
        let null = body.constant(T::NullableNothing, KlibIrConstant::Null);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, null, T::NullableString);
        Some(vec![body.ret(cast)])
    });
    assert_eq!(
        lowered_f(&demo),
        source_body("fun f(): String? {\n return null\n}\n", "f", 0)
    );
}

#[test]
fn an_implicit_cast_of_a_reference_to_a_type_parameter_is_a_coercion() {
    use crate::ir::{IrExpr, IrTypeOp};

    let demo = demo(&[("f", &[T::Any], T::P)], |_, body| {
        let value = body.param(0);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, value, T::P);
        Some(vec![body.ret(cast)])
    });
    let mut unit = DependencyBodyUnit::default();
    unit.lower_function(
        demo.callable("f"),
        &demo.bodies,
        &KlibCalleeFacts::default(),
    )
    .expect("a reference smart-cast narrows to the function's type parameter");
    let ir = unit.ir();
    validated(ir);
    let returned = ir
        .exprs
        .iter()
        .find_map(|expr| match expr {
            IrExpr::Return(Some(value)) => Some(*value),
            _ => None,
        })
        .expect("the function returns its narrowed parameter");
    let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        type_operand,
        ..
    } = ir.expr(returned)
    else {
        panic!(
            "expected a coercion to the type parameter, got {:?}",
            ir.expr(returned)
        );
    };
    assert!(type_operand.is_ty_param());
    assert_eq!(ir.checked_type(returned), Some(*type_operand));
}

#[test]
fn a_converting_or_unmodelled_type_operator_declines() {
    let converting = demo(&[("f", &[T::NullableAny], T::NullableAny)], |_, body| {
        let a = body.param(0);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, a, T::String);
        let widened = body.type_operator(KlibIrTypeOperator::ImplicitCast, cast, T::NullableAny);
        Some(vec![body.ret(widened)])
    });
    assert_eq!(
        converting.declined("f", &[]),
        "the KLIB body of `demo.f` (it converts a value implicitly)"
    );
    let not_null = demo(&[("f", &[T::Int], T::Int)], |_, body| {
        let a = body.param(0);
        let cast = body.type_operator(KlibIrTypeOperator::ImplicitNotNull, a, T::Int);
        Some(vec![body.ret(cast)])
    });
    assert_eq!(
        not_null.declined("f", &[]),
        "the KLIB body of `demo.f` (it uses an implicit non-null assertion)"
    );
}

// --- Multi-branch `when` ------------------------------------------------------------------------

/// `f(a)` returning -1, 1 or 0 by the sign of `a`, as a `when` of `origin`.
fn sign(origin: &'static str) -> Demo {
    demo(&[("f", &[T::Int], T::Int)], move |_, body| {
        let a = body.param(0);
        let zero = body.int(0);
        let negative = body.builtin(relation("less"), vec![a, zero], Some("LT"));
        let minus_one = body.int(-1);
        let a = body.param(0);
        let zero = body.int(0);
        let positive = body.builtin(relation("greater"), vec![a, zero], Some("GT"));
        let one = body.int(1);
        let otherwise = body.int(0);
        let when = body.when_(
            origin,
            vec![(negative, minus_one), (positive, one)],
            otherwise,
            T::Int,
        );
        Some(vec![body.ret(when)])
    })
}

#[test]
fn a_flat_when_lowers_as_the_source_when_does() {
    let source =
        "fun f(a: Int): Int {\n return when {\n a < 0 -> -1\n a > 0 -> 1\n else -> 0\n }\n}\n";
    let lowered = lowered_f(&sign("WHEN"));
    assert_eq!(lowered, source_body(source, "f", 1));
    assert_eq!(
        lowered,
        "scope {scope {return@Some(0) exhaustive:Int when[Lt(v0!: Int, Int(0): Int): Boolean -> \
         Int(-1): Int, Gt(v0!: Int, Int(0): Int): Boolean -> Int(1): Int, else -> Int(0): Int]: \
         Int: Nothing}: Nothing}"
    );
}

#[test]
fn a_flat_if_chain_lowers_as_the_source_else_if_chain_does() {
    let source = "fun f(a: Int): Int {\n return if (a < 0) -1 else if (a > 0) 1 else 0\n}\n";
    assert_eq!(lowered_f(&sign("IF")), source_body(source, "f", 1));
}

// --- The Kotlin/Native stdlib -------------------------------------------------------------------

/// The semantic type of the class `kotlin.<name>`.
pub(super) fn kotlin(name: &str) -> Ty {
    semantic_ty(&kotlin_class(name), &HashMap::default())
}

#[test]
fn stdlib_structural_equality_lowers_as_its_source_does() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let bodies = libraries.declaration_bodies();
    let any = kotlin("Any");
    let fact = frozen_function(
        &libraries,
        "kotlin/native/internal",
        "Kotlin_equals",
        None,
        &[any, any],
    );
    let mut unit = DependencyBodyUnit::default();
    let function = unit
        .lower_function(
            fact.klib_body_callable().expect("signed"),
            bodies,
            &KlibCalleeFacts::default(),
        )
        .unwrap_or_else(|decline| panic!("{decline}"));
    validated(unit.ir());
    let source = "fun Kotlin_equals(a: Any, b: Any): Boolean {\n return a == b\n}\n";
    let lowered = lowered_body(&unit, function);
    assert_eq!(lowered, source_body(source, "Kotlin_equals", 2));
    assert_eq!(
        lowered,
        "scope {scope {return@Some(0) Eq.Structural(v0!: kotlin/Any, v1!: kotlin/Any): Boolean: Nothing}: \
         Nothing}"
    );
}

/// `kotlin.math.max` on `ULong` calls `kotlin.comparisons.maxOf`, whose body the stdlib
/// serializes with an inlined function block: the caller declines through its callee, whether a
/// checked call selected the callee or its serialized header alone describes it.
#[test]
fn stdlib_unsigned_max_declines_through_its_callee() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let bodies = libraries.declaration_bodies();
    let unsigned = kotlin("ULong");
    let max = frozen_function(
        &libraries,
        "kotlin/math",
        "max",
        None,
        &[unsigned, unsigned],
    );
    let max_of = frozen_function(
        &libraries,
        "kotlin/comparisons",
        "maxOf",
        None,
        &[unsigned, unsigned],
    );
    let callable = max.klib_body_callable().expect("signed");
    let mut unit = DependencyBodyUnit::default();
    let selected = KlibCalleeFacts::new([max_of.klib_body_callable().expect("signed")]);
    let expected = "the KLIB body of `kotlin.math.max` (it reaches the KLIB body of \
         `kotlin.comparisons.maxOf` (it uses a call through a property accessor signature))";
    assert_eq!(
        unit.lower_function(callable, bodies, &selected)
            .expect_err("the callee declines")
            .to_string(),
        expected
    );
    assert_unit_is_empty(&unit);
    assert_eq!(
        unit.lower_function(callable, bodies, &KlibCalleeFacts::default())
            .expect_err("the callee declines")
            .to_string(),
        expected
    );
    assert_unit_is_empty(&unit);
}

/// Every call the stdlib serializes of a built-in operator lowering signs passes operands of the
/// operator's own type: the table's identities are the stdlib's, operand type for operand type.
#[test]
fn stdlib_built_in_calls_have_the_signed_operands() {
    let Some(root) = distribution_root() else {
        return;
    };
    let path = root.join("klib/common/stdlib");
    let archive = crate::klib::KlibArchive::open(&path).expect("the stdlib opens");
    let trees = read_declaration_trees(&archive).expect("the stdlib IR decodes");
    let builtins = super::super::ir_builtins::IrBuiltinOperators::new();
    let mut checked = HashMap::<&'static str, usize>::default();
    for tree in trees.trees() {
        let arena = &tree.arena;
        for index in 0..arena.expr_count() {
            let KlibIrExprKind::Call { access, .. } = &arena.expr(expr_id(arena, index)).kind
            else {
                continue;
            };
            let KlibIrSignature::Public(callee) = &access.symbol.signature else {
                continue;
            };
            let Some(operator) = builtins.operator(callee) else {
                continue;
            };
            let KlibIrArguments::Flat(arguments) = &access.arguments else {
                panic!("the 2.4.20 stdlib serializes flat arguments");
            };
            let operand_types = arguments
                .iter()
                .map(|argument| {
                    let argument = argument.expect("a built-in call supplies every argument");
                    let ty = arena.expr(argument).ty.expect("an argument is typed");
                    super::super::klib_types::semantic_type(arena, &Default::default(), ty).ok()
                })
                .collect::<Vec<_>>();
            let (kind, expected) = match operator {
                super::super::ir_builtins::BuiltinOperator::Relation(relation) => {
                    ("relation", Some(relation.operand))
                }
                super::super::ir_builtins::BuiltinOperator::Ieee754Equals { operand } => {
                    ("ieee754equals", Some(operand))
                }
                super::super::ir_builtins::BuiltinOperator::IsNan { operand } => {
                    ("isNaN", Some(operand))
                }
                super::super::ir_builtins::BuiltinOperator::Not => ("not", Some(Ty::Boolean)),
                super::super::ir_builtins::BuiltinOperator::NumericConversion { from, .. } => {
                    ("numeric conversion", Some(from))
                }
                super::super::ir_builtins::BuiltinOperator::Equals => ("EQEQ", None),
                super::super::ir_builtins::BuiltinOperator::Identical => ("EQEQEQ", None),
                super::super::ir_builtins::BuiltinOperator::CheckNotNull => {
                    ("CHECK_NOT_NULL", None)
                }
                super::super::ir_builtins::BuiltinOperator::NoWhenBranchMatched => {
                    ("noWhenBranchMatchedException", None)
                }
                super::super::ir_builtins::BuiltinOperator::DataClassArrayMember(_) => {
                    // Lowering calls the array's content extension; the prewalk must reach it.
                    let call = arena.expr(expr_id(arena, index));
                    assert!(
                        super::super::array_content_members::implied_callee(arena, call).is_some(),
                        "a data class array member call has no content extension edge: {callee:?}"
                    );
                    ("data class array member", None)
                }
            };
            if let Some(expected) = expected {
                for ty in operand_types.into_iter().flatten() {
                    assert_eq!(ty.non_null(), expected, "{kind} {callee:?}");
                }
            }
            *checked.entry(kind).or_default() += 1;
        }
    }
    for kind in [
        "relation",
        "ieee754equals",
        "isNaN",
        "not",
        "numeric conversion",
        "EQEQ",
        "EQEQEQ",
        "CHECK_NOT_NULL",
        "data class array member",
    ] {
        assert!(
            checked.get(kind).copied().unwrap_or(0) > 0,
            "no {kind} call: {checked:?}"
        );
    }
}

/// The Wasm stdlibs sign the data class array member operators over `Any`, not `Any?`. Every
/// call of one in their bodies, such as `UIntArray.hashCode`'s, is the operator and reaches the
/// array's content extension.
#[test]
fn wasm_stdlib_data_class_array_member_calls_are_the_operator() {
    for target in [
        crate::compilation_target::CompilationTarget::WasmJs,
        crate::compilation_target::CompilationTarget::WasmWasi,
    ] {
        let path =
            crate::toolchain::kotlin_stdlib_klib_or_reason(target).unwrap_or_else(|reason| {
                panic!("the exact target stdlib must be provisioned: {reason}")
            });
        let archive = crate::klib::KlibArchive::open(&path).expect("the stdlib opens");
        let trees = read_declaration_trees(&archive).expect("the stdlib IR decodes");
        let builtins = super::super::ir_builtins::IrBuiltinOperators::new();
        let mut calls = 0;
        for tree in trees.trees() {
            let arena = &tree.arena;
            for index in 0..arena.expr_count() {
                let call = arena.expr(expr_id(arena, index));
                let KlibIrExprKind::Call { access, .. } = &call.kind else {
                    continue;
                };
                let KlibIrSignature::Public(callee) = &access.symbol.signature else {
                    continue;
                };
                if !callee
                    .declaration()
                    .segments()
                    .last()
                    .is_some_and(|name| name.starts_with("dataClassArrayMember"))
                {
                    continue;
                }
                assert!(
                    matches!(
                        builtins.operator(callee),
                        Some(super::super::ir_builtins::BuiltinOperator::DataClassArrayMember(_))
                    ),
                    "{target:?}: an unknown data class array member signature {callee:?}"
                );
                assert!(
                    super::super::array_content_members::implied_callee(arena, call).is_some(),
                    "{target:?}: a data class array member call has no content extension edge"
                );
                calls += 1;
            }
        }
        assert!(calls > 0, "{target:?}: no data class array member call");
    }
}

fn expr_id(arena: &KlibIrArena, index: usize) -> KlibIrExprId {
    arena.expr_id(index)
}

/// The local-variable flag layout lowering reads is the serializer's: every stdlib local that is
/// initialized and assigned again is flagged `var`, and the annotations flag is set exactly on the
/// locals that carry annotations.
#[test]
fn stdlib_local_variable_flags_have_the_decoded_layout() {
    let Some(root) = distribution_root() else {
        return;
    };
    let path = root.join("klib/common/stdlib");
    let archive = crate::klib::KlibArchive::open(&path).expect("the stdlib opens");
    let trees = read_declaration_trees(&archive).expect("the stdlib IR decodes");
    let (mut reassigned, mut annotated) = (0, 0);
    for tree in trees.trees() {
        let arena = &tree.arena;
        let assigned = (0..arena.expr_count())
            .filter_map(|index| match &arena.expr(expr_id(arena, index)).kind {
                KlibIrExprKind::SetValue { symbol, .. } => Some(symbol.clone()),
                _ => None,
            })
            .collect::<crate::fx_hash::HashSet<_>>();
        for index in 0..arena.variable_count() {
            let variable = arena.variable(arena.variable_id(index));
            let flags = variable.base.flags;
            assert_eq!(
                flags & 1 != 0,
                !variable.base.annotations.is_empty(),
                "{:?} flags {flags:#x}",
                variable.base.symbol
            );
            annotated += usize::from(flags & 1 != 0);
            if variable.initializer.is_some() && assigned.contains(&variable.base.symbol) {
                assert_eq!(
                    flags & 0b10,
                    0b10,
                    "{:?} is reassigned",
                    variable.base.symbol
                );
                reassigned += 1;
            }
        }
    }
    assert!(reassigned > 0 && annotated > 0, "{reassigned} {annotated}");
}

/// Every value node of a lowered body has a checked type a target can read: a backend that
/// types each value it emits (Wasm) never meets an untyped one. A local declaration is a
/// statement, and a function's body root is the callable's own scope; neither is a value.
#[test]
fn every_lowered_value_has_a_checked_type() {
    let shapes: [Shape; 5] = [
        ("callee", &[T::Int], T::Int),
        ("f", &[T::Int, T::Double], T::Boolean),
        ("g", &[T::Int], T::Int),
        ("h", &[T::Boolean, T::Int, T::NullableAny], T::String),
        ("t", &[T::Throwable], T::Nothing),
    ];
    let demo = demo(&shapes, |name, body| match name {
        // var x = b
        // while (x > 0) { if (a && x > 5) break; if (a) callee(x); x = callee(x) }
        // if (c is String) return c as String
        // return "x$x"
        "h" => {
            let b = body.param(1);
            let (x_declaration, x) = body.var(T::Int, b);
            let a = body.param(0);
            let x_read = body.get(&x, T::Int);
            let five = body.int(5);
            let above = body.builtin(relation("greater"), vec![x_read, five], Some("GT"));
            let otherwise = body.otherwise();
            let constant = body.boolean(false);
            let both = body.branches(
                "ANDAND",
                vec![(a, above), (otherwise, constant)],
                T::Boolean,
            );
            let broken = body.break_(1);
            let leave = body.branches("IF", vec![(both, broken)], T::Unit);
            let a = body.param(0);
            let x_read = body.get(&x, T::Int);
            let called = body.call("callee", vec![x_read], T::Int);
            let coerced = body.coerced(called);
            let effect = body.branches("IF", vec![(a, coerced)], T::Unit);
            let x_read = body.get(&x, T::Int);
            let called = body.call("callee", vec![x_read], T::Int);
            let assignment = body.set(&x, called);
            let loop_body = body.block(
                vec![
                    KlibIrStatement::Expression(leave),
                    KlibIrStatement::Expression(effect),
                    assignment,
                ],
                T::Unit,
            );
            let x_read = body.get(&x, T::Int);
            let zero = body.int(0);
            let positive = body.builtin(relation("greater"), vec![x_read, zero], Some("GT"));
            let looped = body.loop_(1, positive, loop_body, false);
            let c = body.param(2);
            let string = body.ty(T::String);
            let check = body.expr(
                T::Boolean,
                KlibIrExprKind::TypeOperator {
                    operator: KlibIrTypeOperator::InstanceOf,
                    operand: string,
                    argument: c,
                },
            );
            let c = body.param(2);
            let cast = body.type_operator(KlibIrTypeOperator::Cast, c, T::String);
            let returned = body.return_(cast);
            let guard = body.branches("IF", vec![(check, returned)], T::Unit);
            let text = body.string("x");
            let x_read = body.get(&x, T::Int);
            let template = body.concat(vec![text, x_read]);
            Some(vec![
                x_declaration,
                looped,
                KlibIrStatement::Expression(guard),
                body.ret(template),
            ])
        }
        "t" => {
            let a = body.param(0);
            Some(vec![KlibIrStatement::Expression(body.throw(a))])
        }
        "callee" => {
            let a = body.param(0);
            Some(vec![body.ret(a)])
        }
        "f" => {
            let a = body.param(0);
            let (x_declaration, x) = body.var(T::Int, a);
            let a = body.param(0);
            let called = body.call("callee", vec![a], T::Int);
            let assignment = body.set(&x, called);
            let x_read = body.get(&x, T::Int);
            let zero = body.int(0);
            let equal = body.builtin(eqeq(), vec![x_read, zero], Some("EXCLEQ"));
            let different = body.builtin(not(), vec![equal], Some("EXCLEQ"));
            let b = body.param(1);
            let c = body.param(1);
            let nan = body.builtin(ieee754equals("Double"), vec![b, c], Some("EQEQ"));
            let not_nan = body.builtin(not(), vec![nan], None);
            let y_read = body.get(&x, T::Int);
            let cast = body.type_operator(KlibIrTypeOperator::ImplicitCast, y_read, T::Int);
            let zero = body.int(0);
            let positive = body.builtin(relation("greater"), vec![cast, zero], Some("GT"));
            let otherwise = body.constant(T::Boolean, KlibIrConstant::Boolean(false));
            let when = body.when_(
                "IF",
                vec![(different, not_nan), (positive, not_nan)],
                otherwise,
                T::Boolean,
            );
            Some(vec![x_declaration, assignment, body.ret(when)])
        }
        _ => None,
    });
    let mut unit = DependencyBodyUnit::default();
    let f = demo
        .lower(&mut unit, "f", &["callee"])
        .unwrap_or_else(|decline| panic!("{decline}"));
    let g = sign("WHEN");
    let g_function = g
        .lower(&mut unit, "f", &[])
        .unwrap_or_else(|decline| panic!("{decline}"));
    for name in ["h", "t"] {
        demo.lower(&mut unit, name, &["callee"])
            .unwrap_or_else(|decline| panic!("{decline}"));
    }
    validated(unit.ir());
    let ir = unit.ir();
    let roots = ir
        .functions
        .iter()
        .map(|function| function.body.expect("a lowered function has a body"))
        .collect::<Vec<_>>();
    assert_eq!(ir.functions.len(), 5, "{f} {g_function}");
    let untyped = (0..ir.exprs.len())
        .map(|index| crate::ir::ExprId::try_from(index).expect("fits"))
        .filter(|expression| !roots.contains(expression))
        // Declarations, loops and jumps are statements.
        .filter(|expression| {
            !matches!(
                ir.expr(*expression),
                crate::ir::IrExpr::Variable { .. }
                    | crate::ir::IrExpr::While { .. }
                    | crate::ir::IrExpr::Break { .. }
                    | crate::ir::IrExpr::Continue { .. }
            )
        })
        .filter(|expression| ir.checked_type(*expression).is_none())
        .map(|expression| format!("{:?}", ir.expr(expression)))
        .collect::<Vec<_>>();
    assert_eq!(untyped, Vec::<String>::new());
}

/// The stdlib's `rangeTo` of the scalar class `owner` over its own type, as a dependency
/// inventory declares it.
fn declared_range_to(
    libraries: &crate::klib_libraries::KlibLibraries,
    owner: &str,
    element: Ty,
) -> crate::libraries::ExternalCallableRealization {
    use crate::symbol_source::SymbolSource;
    let class = libraries
        .classifier(crate::types::type_name(owner))
        .expect("stdlib class");
    let target = class.declared_callables["rangeTo"]
        .functions()
        .iter()
        .find(|function| function.callable.params == [element])
        .and_then(|function| function.callable.external_identity)
        .expect("provider identity");
    libraries
        .external_callable(target)
        .expect("exact declaration")
}

/// `Char.isSurrogate()` is `this in MIN_SURROGATE..MAX_SURROGATE`: the range literal's
/// `contains` stays that call, which counted-loop realization compares with the bounds after
/// the body is linked. The support unit declines at that member call, which it does not link.
#[test]
fn stdlib_range_literal_membership_keeps_a_selected_contains() {
    use crate::symbol_source::SymbolSource;
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let range_to = declared_range_to(&libraries, "kotlin/Char", Ty::Char);
    let range = libraries
        .classifier(crate::types::type_name("kotlin/ranges/CharRange"))
        .expect("stdlib class");
    let contains = range.declared_callables["contains"]
        .functions()
        .iter()
        .find(|function| function.callable.params == [Ty::Char])
        .and_then(|function| function.callable.external_identity)
        .and_then(|target| libraries.external_callable(target))
        .expect("exact declaration");
    let fact = frozen_function(
        &libraries,
        "kotlin/text",
        "isSurrogate",
        Some(Ty::Char),
        &[],
    );
    let facts = KlibCalleeFacts::with_declarations(
        [contains.klib_body_callable().unwrap()],
        [range_to.klib_body_callable().unwrap()],
    );
    let mut unit = DependencyBodyUnit::default();
    let lowered = unit.lower_function(
        fact.klib_body_callable().expect("signed"),
        libraries.declaration_bodies(),
        &facts,
    );
    assert_eq!(
        lowered
            .map(|function| lowered_body(&unit, function))
            .map_err(|decline| decline.to_string()),
        Err(
            "the KLIB body of `kotlin.text.isSurrogate` (it uses a call of a member function)"
                .to_owned()
        )
    );
}

/// `checkRadix` tests `radix !in MIN_RADIX..MAX_RADIX`: the membership is its ordinary
/// `rangeTo` and `contains` calls, which the checked dependency graph freezes like any other
/// member call, so the body declines only at its exception's constructor.
#[test]
fn stdlib_range_literal_negation_lowers_past_the_membership() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let fact = frozen_function(&libraries, "kotlin/text", "checkRadix", None, &[Ty::Int]);
    let callable = fact.klib_body_callable().expect("signed");
    let checked = crate::compiler::checked_klib_bodies::for_checked_klib_bodies(
        &libraries,
        libraries.declaration_bodies(),
        [callable],
        &[],
    )
    .expect("checkRadix has checked call edges");
    let members = super::sam_conversions::checked_member_declarations(&libraries, &checked);
    let facts = KlibCalleeFacts::with_reference_declarations(
        [callable],
        members.iter().filter_map(|(target, declaration)| {
            declaration
                .klib_body_callable()
                .map(|callable| (*target, callable))
        }),
    )
    .with_checked_dependency_facts(&checked);
    let mut unit = DependencyBodyUnit::default();
    assert_eq!(
        unit.lower_function(callable, libraries.declaration_bodies(), &facts)
            .map(|function| lowered_body(&unit, function))
            .map_err(|decline| decline.to_string()),
        Err(
            "the KLIB body of `kotlin.text.checkRadix` (it calls `kotlin.IllegalArgumentException.<init>`)"
                .to_owned()
        )
    );
    assert_unit_is_empty(&unit);
}

/// `Char.isSurrogate()` is `this in MIN_SURROGATE..MAX_SURROGATE`. The serialized `IN` origin
/// marks its `contains` call as the operator's, so counted-loop realization compares the value
/// with the bounds, as kotlinc's `RangeContainsLowering` does for a KLIB body, and builds no range.
#[test]
fn stdlib_range_literal_membership_is_a_bounds_comparison_after_realization() {
    let Some(root) = distribution_root() else {
        return;
    };
    let libraries = stdlib(&root);
    let fact = frozen_function(
        &libraries,
        "kotlin/text",
        "isSurrogate",
        Some(Ty::Char),
        &[],
    );
    let callable = fact.klib_body_callable().expect("signed");
    // A target laying out `CharRange` itself, as Native and Wasm do: the range operator is the
    // construction checked FIR lowers a source `a..b` to.
    let represents_every_classifier = |_: crate::types::TypeName| true;
    let checked = crate::compiler::checked_klib_bodies::for_checked_klib_bodies(
        &libraries,
        libraries.declaration_bodies(),
        [callable],
        &[],
    )
    .expect("isSurrogate has checked call edges");
    let members = super::sam_conversions::checked_member_declarations(&libraries, &checked);
    let facts = KlibCalleeFacts::with_reference_declarations(
        [callable],
        members.iter().filter_map(|(target, declaration)| {
            declaration
                .klib_body_callable()
                .map(|callable| (*target, callable))
        }),
    )
    .with_checked_dependency_facts(&checked)
    .with_target_classifiers(&represents_every_classifier);
    let mut unit = DependencyBodyUnit::default();
    let function = unit
        .lower_function_with_intrinsics(
            callable,
            libraries.declaration_bodies(),
            &facts,
            libraries.intrinsic_facts(),
        )
        .unwrap_or_else(|decline| panic!("{decline}"));
    let module = crate::backend::BackendModuleFacts::from_classifiers([], [])
        .expect("no module classifiers");
    let classifiers = crate::backend::CheckedBackendClassifiers::new(&module, &libraries);
    let mut ir = unit.into_ir();
    let callables = crate::backend::CheckedBackendCallables::freeze_with_class_declarations(
        &ir,
        &libraries,
        &classifiers,
    )
    .expect("dependency facts of the body");
    crate::backend::counted_loops::realize(
        &mut ir,
        &callables,
        &classifiers,
        crate::js::backend::COUNTED_LOOPS,
    );
    validated(&ir);
    assert_eq!(
        super::render(&ir, ir.functions[function as usize].body.expect("a body")),
        "scope {scope {return@Some(0) when[Le(Char(55296): kotlin/Char, v0: kotlin/Char): \
         Boolean -> Le(v0: kotlin/Char, Char(57343): kotlin/Char): Boolean, else -> \
         Boolean(false): Boolean]: Boolean: Nothing}: Nothing}"
    );
}

#[test]
fn a_check_not_null_widened_to_a_non_null_supertype_lowers_and_rejects_mismatch() {
    use super::super::ir_builtins::{BuiltinOperator, IrBuiltinOperators};

    let operators = IrBuiltinOperators::new();
    let check_not_null = operators
        .signature(BuiltinOperator::CheckNotNull)
        .expect("`CHECK_NOT_NULL` signature");

    struct IntAndStringToAny;

    impl crate::assignable::TypeOracle for IntAndStringToAny {
        fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
            if ty == Ty::String || ty == Ty::Int {
                vec![Ty::obj("kotlin/Any")]
            } else {
                Vec::new()
            }
        }
    }

    let facts = KlibCalleeFacts::default().with_type_oracle(&IntAndStringToAny);

    let widened_ref = demo(&[("f", &[T::NullableString], T::Any)], |_, body| {
        let a = body.param(0);
        let string_ty = body.ty(T::String);
        let call = body.expr(
            T::Any,
            KlibIrExprKind::Call {
                access: KlibIrMemberAccess {
                    symbol: public_symbol(KlibIrSymbolKind::Function, check_not_null.clone()),
                    arguments: KlibIrArguments::Flat(vec![Some(a)]),
                    type_arguments: vec![Some(string_ty)],
                    origin: None,
                },
                super_qualifier: None,
            },
        );
        Some(vec![body.ret(call)])
    });
    let mut unit = DependencyBodyUnit::default();
    unit.lower_function(widened_ref.callable("f"), &widened_ref.bodies, &facts)
        .expect("a CHECK_NOT_NULL widened to Any lowers");
    let ir = unit.ir();
    validated(ir);
    assert!(ir.exprs.iter().any(|expr| matches!(
        expr,
        crate::ir::IrExpr::NotNullAssert {
            check: crate::ir::NullCheck::Source,
            ..
        }
    )));

    let widened_primitive = demo(&[("f", &[T::NullableInt], T::Any)], |_, body| {
        let a = body.param(0);
        let int_ty = body.ty(T::Int);
        let call = body.expr(
            T::Any,
            KlibIrExprKind::Call {
                access: KlibIrMemberAccess {
                    symbol: public_symbol(KlibIrSymbolKind::Function, check_not_null.clone()),
                    arguments: KlibIrArguments::Flat(vec![Some(a)]),
                    type_arguments: vec![Some(int_ty)],
                    origin: None,
                },
                super_qualifier: None,
            },
        );
        Some(vec![body.ret(call)])
    });
    let mut boxed_unit = DependencyBodyUnit::default();
    boxed_unit
        .lower_function(
            widened_primitive.callable("f"),
            &widened_primitive.bodies,
            &facts,
        )
        .expect("a primitive CHECK_NOT_NULL widened to Any lowers with coercion");
    let boxed_ir = boxed_unit.ir();
    validated(boxed_ir);
    assert!(boxed_ir.exprs.iter().any(|expr| matches!(
        expr,
        crate::ir::IrExpr::TypeOp {
            op: crate::ir::IrTypeOp::ImplicitCoercion,
            type_operand,
            ..
        } if *type_operand == Ty::obj("kotlin/Any")
    )));

    let nullable_form = demo(
        &[("f", &[T::NullableString], T::NullableString)],
        |_, body| {
            let a = body.param(0);
            let string_ty = body.ty(T::String);
            let call = body.expr(
                T::NullableString,
                KlibIrExprKind::Call {
                    access: KlibIrMemberAccess {
                        symbol: public_symbol(KlibIrSymbolKind::Function, check_not_null.clone()),
                        arguments: KlibIrArguments::Flat(vec![Some(a)]),
                        type_arguments: vec![Some(string_ty)],
                        origin: None,
                    },
                    super_qualifier: None,
                },
            );
            Some(vec![body.ret(call)])
        },
    );
    let mut nullable_unit = DependencyBodyUnit::default();
    nullable_unit
        .lower_function(nullable_form.callable("f"), &nullable_form.bodies, &facts)
        .expect("a CHECK_NOT_NULL typed as the nullable form of its type argument lowers");
    validated(nullable_unit.ir());
    assert!(nullable_unit.ir().exprs.iter().any(|expr| matches!(
        expr,
        crate::ir::IrExpr::NotNullAssert {
            check: crate::ir::NullCheck::Source,
            ..
        }
    )));

    let nullable_result = demo(&[("f", &[T::NullableString], T::NullableAny)], |_, body| {
        let a = body.param(0);
        let string_ty = body.ty(T::String);
        let call = body.expr(
            T::NullableAny,
            KlibIrExprKind::Call {
                access: KlibIrMemberAccess {
                    symbol: public_symbol(KlibIrSymbolKind::Function, check_not_null.clone()),
                    arguments: KlibIrArguments::Flat(vec![Some(a)]),
                    type_arguments: vec![Some(string_ty)],
                    origin: None,
                },
                super_qualifier: None,
            },
        );
        Some(vec![body.ret(call)])
    });
    let mut nullable_result_unit = DependencyBodyUnit::default();
    nullable_result_unit
        .lower_function(
            nullable_result.callable("f"),
            &nullable_result.bodies,
            &facts,
        )
        .expect("a CHECK_NOT_NULL typed as a nullable supertype of its type argument lowers");
    validated(nullable_result_unit.ir());

    let unrelated_result = demo(&[("f", &[T::NullableString], T::Int)], |_, body| {
        let a = body.param(0);
        let string_ty = body.ty(T::String);
        let call = body.expr(
            T::Int,
            KlibIrExprKind::Call {
                access: KlibIrMemberAccess {
                    symbol: public_symbol(KlibIrSymbolKind::Function, check_not_null.clone()),
                    arguments: KlibIrArguments::Flat(vec![Some(a)]),
                    type_arguments: vec![Some(string_ty)],
                    origin: None,
                },
                super_qualifier: None,
            },
        );
        Some(vec![body.ret(call)])
    });
    assert_eq!(
        unrelated_result.declined("f", &[]),
        "the KLIB body of `demo.f` (its serialized declaration disagrees with the selected one: `CHECK_NOT_NULL` is typed apart from its type argument)"
    );
}
