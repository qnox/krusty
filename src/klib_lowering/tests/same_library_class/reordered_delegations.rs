//! A file-private class whose secondary constructors delegate with named arguments written out of
//! order: kotlinc evaluates them into temporaries ahead of the delegation.

use super::super::{validated, DependencyBodyUnit};
use crate::ir::CtorDelegateTarget;
use crate::symbol_source::SymbolSource;

const SOURCE: &str = "\
package fixture
private fun seen(value: Int): Int = value
private open class Base(val first: Int, val second: Int)
private class Reordered : Base {
    var total = 0
    constructor(a: Int, b: Int) : super(second = seen(b), first = seen(a)) {
        total = a
    }
    constructor(a: Int) : this(b = seen(1), a = seen(a))
}
fun reordered(): Any = Reordered(1)
";

#[test]
fn official_klib_evaluates_a_reordered_delegation_ahead_of_it() {
    if super::super::distribution_root().is_none() {
        return;
    }
    let Some((directory, libraries)) = super::produce_library("reordered-delegations", SOURCE)
    else {
        return;
    };
    let symbols = libraries.symbols(
        crate::symbol_source::SymbolNamespace::Package(crate::types::type_name("fixture")),
        "reordered",
    );
    let [function] = symbols.callables.functions() else {
        panic!("one producer declaration reordered")
    };
    let selected = libraries
        .external_callable(function.callable.external_identity.unwrap())
        .unwrap();
    let callable = selected.klib_body_callable().unwrap();
    let mut unit = DependencyBodyUnit::default();
    unit.lower_function_with_declarations(
        callable,
        libraries.declaration_bodies(),
        &super::super::super::KlibCalleeFacts::new([callable]),
        libraries.intrinsic_facts(),
        &Default::default(),
        &libraries,
    )
    .unwrap_or_else(|decline| panic!("reordered: {decline}"));
    validated(unit.ir());
    let _ = std::fs::remove_dir_all(&directory);
    let [class] = unit
        .ir()
        .classes
        .iter()
        .filter(|candidate| !candidate.has_primary_ctor)
        .collect::<Vec<_>>()[..]
    else {
        panic!("one materialized class without a primary constructor")
    };
    let delegations = class
        .secondary_ctors
        .iter()
        .map(|constructor| {
            let target = match constructor.delegate {
                CtorDelegateTarget::This { .. } => "this",
                CtorDelegateTarget::Super { .. } => "super",
                CtorDelegateTarget::ImplicitEnumBase => "enum",
            };
            (target, constructor.delegate_prelude.len())
        })
        .collect::<Vec<_>>();
    assert_eq!(delegations, [("super", 2), ("this", 2)]);
}
