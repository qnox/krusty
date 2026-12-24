//! Top-level dependency properties shared across multiple `DependencyBodyUnit`s.

use crate::fx_hash::{HashMap, HashSet};

use super::demo_package::{assert_unit_is_empty, demo_with, T};
use super::*;
use crate::ir::{Callee, DependencySupportEntry, IrExpr};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrDeclarationBase, KlibIrExprKind, KlibIrField, KlibIrMember,
    KlibIrMemberAccess, KlibIrProperty,
};
use crate::metadata::klib_ir::{
    KlibIrConstant, KlibIrDeclarationTree, KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind,
};
use crate::types::Ty;

const SEED_PROP_SLOT: u32 = 71;
const COUNTER_PROP_SLOT: u32 = 72;
const SEED_FIELD_SLOT: u32 = 81;
const COUNTER_FIELD_SLOT: u32 = 82;
const STATIC_VAL_FLAGS: u64 = (1 << 6) | (1 << 4) | (3 << 1);
const STATIC_VAR_FLAGS: u64 = (1 << 6) | (3 << 1);

fn field_symbol(slot: u32) -> KlibIrSymbol {
    local_symbol(KlibIrSymbolKind::Field, slot)
}

fn static_base(
    kind: KlibIrSymbolKind,
    signature: KlibIrSignature,
    flags: u64,
) -> KlibIrDeclarationBase {
    KlibIrDeclarationBase {
        flags,
        ..base(KlibIrSymbol { kind, signature })
    }
}

fn runtime_property_tree(
    name: &str,
    property_slot: u32,
    field_slot: u32,
    flags: u64,
    initializer_target: KlibPublicIdSignature,
) -> KlibIrDeclarationTree {
    let mut arena = KlibIrArena::default();
    let int = arena.push_type(T::Int.klib());
    let initializer = arena.push_expr(
        Some(int),
        KlibIrExprKind::Call {
            access: KlibIrMemberAccess {
                symbol: public_symbol(KlibIrSymbolKind::Function, initializer_target),
                arguments: KlibIrArguments::Flat(Vec::new()),
                type_arguments: Vec::new(),
                origin: None,
            },
            super_qualifier: None,
        },
    );
    let property_sig = KlibIrSignature::FileLocal {
        file: 0,
        slot: property_slot,
    };
    KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Property(KlibIrProperty {
            base: static_base(KlibIrSymbolKind::Property, property_sig, 0),
            name: name.to_owned(),
            backing_field: Some(KlibIrField {
                base: static_base(
                    KlibIrSymbolKind::Field,
                    KlibIrSignature::FileLocal {
                        file: 0,
                        slot: field_slot,
                    },
                    flags,
                ),
                name: name.to_owned(),
                ty: int,
                initializer: Some(initializer),
            }),
            getter: None,
            setter: None,
        }),
    }
}

fn constant_property_tree(
    name: &str,
    property_slot: u32,
    field_slot: u32,
    flags: u64,
    value: i32,
) -> KlibIrDeclarationTree {
    let mut arena = KlibIrArena::default();
    let int = arena.push_type(T::Int.klib());
    let initializer = arena.push_expr(Some(int), KlibIrExprKind::Const(KlibIrConstant::Int(value)));
    let property_sig = KlibIrSignature::FileLocal {
        file: 0,
        slot: property_slot,
    };
    KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Property(KlibIrProperty {
            base: static_base(KlibIrSymbolKind::Property, property_sig, 0),
            name: name.to_owned(),
            backing_field: Some(KlibIrField {
                base: static_base(
                    KlibIrSymbolKind::Field,
                    KlibIrSignature::FileLocal {
                        file: 0,
                        slot: field_slot,
                    },
                    flags,
                ),
                name: name.to_owned(),
                ty: int,
                initializer: Some(initializer),
            }),
            getter: None,
            setter: None,
        }),
    }
}

fn static_demo() -> super::demo_package::Demo {
    let seed_sig = super::demo_package::operator(&["demo"], None, "computeSeed", &[]).0;
    let extra = vec![
        runtime_property_tree(
            "seed",
            SEED_PROP_SLOT,
            SEED_FIELD_SLOT,
            STATIC_VAL_FLAGS,
            seed_sig,
        ),
        constant_property_tree(
            "counter",
            COUNTER_PROP_SLOT,
            COUNTER_FIELD_SLOT,
            STATIC_VAR_FLAGS,
            10,
        ),
    ];
    demo_with(
        &[
            ("computeSeed", &[], T::Int),
            ("first", &[], T::Int),
            ("second", &[T::Int], T::Int),
            ("unjoinedHelper", &[], T::Int),
            ("declinesAfterStatic", &[], T::Int),
        ],
        extra,
        |name, body| match name {
            "computeSeed" => {
                let v = body.int(40);
                Some(vec![body.ret(v)])
            }
            "first" => {
                let read_seed = body.expr(
                    T::Int,
                    KlibIrExprKind::GetField {
                        symbol: field_symbol(SEED_FIELD_SLOT),
                        super_qualifier: None,
                        receiver: None,
                        origin: None,
                    },
                );
                let write_counter = body.expr(
                    T::Unit,
                    KlibIrExprKind::SetField {
                        symbol: field_symbol(COUNTER_FIELD_SLOT),
                        super_qualifier: None,
                        receiver: None,
                        value: read_seed,
                        origin: None,
                    },
                );
                let read_counter = body.expr(
                    T::Int,
                    KlibIrExprKind::GetField {
                        symbol: field_symbol(COUNTER_FIELD_SLOT),
                        super_qualifier: None,
                        receiver: None,
                        origin: None,
                    },
                );
                Some(vec![
                    KlibIrStatement::Expression(write_counter),
                    body.ret(read_counter),
                ])
            }
            "second" => {
                let next = body.param(0);
                let write_counter = body.expr(
                    T::Unit,
                    KlibIrExprKind::SetField {
                        symbol: field_symbol(COUNTER_FIELD_SLOT),
                        super_qualifier: None,
                        receiver: None,
                        value: next,
                        origin: None,
                    },
                );
                let read_seed = body.expr(
                    T::Int,
                    KlibIrExprKind::GetField {
                        symbol: field_symbol(SEED_FIELD_SLOT),
                        super_qualifier: None,
                        receiver: None,
                        origin: None,
                    },
                );
                Some(vec![
                    KlibIrStatement::Expression(write_counter),
                    body.ret(read_seed),
                ])
            }
            "unjoinedHelper" => None,
            "declinesAfterStatic" => {
                let read_seed = body.expr(
                    T::Int,
                    KlibIrExprKind::GetField {
                        symbol: field_symbol(SEED_FIELD_SLOT),
                        super_qualifier: None,
                        receiver: None,
                        origin: None,
                    },
                );
                let missing = body.call("unjoinedHelper", vec![], T::Int);
                Some(vec![
                    KlibIrStatement::Expression(read_seed),
                    body.ret(missing),
                ])
            }
            _ => unreachable!("{name}"),
        },
    )
}

#[test]
fn cross_unit_static_reads_writes_and_file_initialization() {
    let demo = static_demo();
    let mut unit1 = DependencyBodyUnit::default();
    demo.lower(&mut unit1, "first", &["computeSeed"])
        .unwrap_or_else(|decline| panic!("unit 1 failed: {decline}"));
    validated(unit1.ir());

    let initialized_files = unit1.file_initialization_entries();
    assert_eq!(initialized_files.len(), 1);
    assert_eq!(initialized_files[0].0, ("demo".to_owned(), 0));

    let statics = unit1.materialized_static_entries();
    assert_eq!(statics.len(), 2);
    assert!(
        statics.iter().all(|entry| entry.writer.is_some()),
        "both runtime-initialized val `seed` and mutable var `counter` expose writer entries"
    );

    let external_statics = statics
        .into_iter()
        .map(|entry| (entry.identity, entry.field))
        .collect::<HashMap<_, _>>();
    let external_files = initialized_files
        .into_iter()
        .map(|(file, _)| file)
        .collect::<HashSet<_>>();

    let mut unit2 = DependencyBodyUnit::default()
        .reading_external_statics(external_statics)
        .with_initialized_files(external_files);
    demo.lower(&mut unit2, "second", &[])
        .unwrap_or_else(|decline| panic!("unit 2 failed: {decline}"));
    validated(unit2.ir());

    assert!(unit2.ir().statics.is_empty());
    assert!(unit2.file_initialization_entries().is_empty());
    assert!(unit2.materialized_static_entries().is_empty());

    let support_calls = unit2
        .ir()
        .exprs
        .iter()
        .filter_map(|expr| match expr {
            IrExpr::Call { callee, .. } => match &**callee {
                Callee::DependencySupportEntry { entry, params, ret } => {
                    Some((entry.clone(), params.clone(), *ret))
                }
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();

    assert!(support_calls.contains(&(
        DependencySupportEntry::FileInitializer {
            module: "demo".into(),
            file: 0,
        },
        Vec::new(),
        Ty::Unit,
    )));
    assert!(support_calls.contains(&(
        DependencySupportEntry::StaticWrite {
            module: "demo".into(),
            file: 0,
            slot: COUNTER_FIELD_SLOT,
        },
        vec![Ty::Int],
        Ty::Unit,
    )));
    assert!(support_calls.contains(&(
        DependencySupportEntry::StaticRead {
            module: "demo".into(),
            file: 0,
            slot: SEED_FIELD_SLOT,
        },
        Vec::new(),
        Ty::Int,
    )));
}

#[test]
fn checkpoint_restore_prunes_materialized_static_entries() {
    let demo = static_demo();
    let mut unit = DependencyBodyUnit::default();
    let err = demo
        .lower(&mut unit, "declinesAfterStatic", &["unjoinedHelper"])
        .expect_err("calling a bodyless helper must decline and roll back");
    assert!(matches!(
        err.reason(),
        KlibBodyDeclineReason::CalleeDeclined(_)
    ));
    assert!(unit.materialized_static_entries().is_empty());
    assert!(unit.file_initialization_entries().is_empty());
    assert!(unit.ir().statics.is_empty());
    assert_unit_is_empty(&unit);
}
