//! A file-private class declared with secondary constructors only.

use super::super::{validated, DependencyBodyUnit};
use crate::ir::CtorDelegateTarget;
use crate::symbol_source::SymbolSource;

const SOURCE: &str = "\
package fixture
private open class Base(val seed: Int)
private class Queue : Base {
    var total = 1
    constructor(count: Int) : super(count) {
        total = count
    }
    constructor() : this(3) {
        total = 5
    }
}
private class Plain {
    var mark = 1
    constructor(value: Int) {
        mark = value
    }
    constructor(value: String) {
        mark = 2
    }
    constructor() : this(7)
}
fun queue(): Any = Queue()
fun plain(): Any = Plain(\"abc\")
";

fn lowered(name: &str) -> DependencyBodyUnit {
    let Some((directory, libraries)) =
        super::produce_library(&format!("secondary-only-{name}"), SOURCE)
    else {
        return DependencyBodyUnit::default();
    };
    let symbols = libraries.symbols(
        crate::symbol_source::SymbolNamespace::Package(crate::types::type_name("fixture")),
        name,
    );
    let [function] = symbols.callables.functions() else {
        panic!("one producer declaration {name}")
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
    .unwrap_or_else(|decline| panic!("{name}: {decline}"));
    validated(unit.ir());
    let _ = std::fs::remove_dir_all(&directory);
    unit
}

/// How each constructor of the unit's one class without a primary constructor delegates.
fn delegates(unit: &DependencyBodyUnit) -> Vec<&'static str> {
    let [class] = unit
        .ir()
        .classes
        .iter()
        .filter(|candidate| !candidate.has_primary_ctor)
        .collect::<Vec<_>>()[..]
    else {
        panic!("one materialized class without a primary constructor")
    };
    class
        .secondary_ctors
        .iter()
        .map(|constructor| match constructor.delegate {
            CtorDelegateTarget::This { .. } => "this",
            CtorDelegateTarget::Super { .. } => "super",
            CtorDelegateTarget::ImplicitEnumBase => "enum",
        })
        .collect()
}

#[test]
fn official_klib_materializes_a_class_without_a_primary_constructor() {
    if super::super::distribution_root().is_none() {
        return;
    }
    let unit = lowered("queue");
    assert_eq!(delegates(&unit), ["super", "this"]);
}

#[test]
fn official_klib_materializes_each_constructor_delegating_to_the_superclass() {
    if super::super::distribution_root().is_none() {
        return;
    }
    let unit = lowered("plain");
    assert_eq!(delegates(&unit), ["super", "super", "this"]);
}
