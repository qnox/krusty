//! A null test proves a read of a member property through its getter only when nothing can change
//! what the getter answers. kotlinc 2.2 serializes the smart cast of such a read as the bare
//! getter call, with no `IMPLICIT_CAST`. The producer here is newer and serializes the cast, so
//! each case rewrites the serialized trees of the producer's real library to carry the bare read
//! (the producer's own `as Int` stands for the smart cast of the properties that are not
//! stable, which source cannot smart cast). The property is an `Int?`: a nullable read of a
//! reference class passes unchecked where its non-null type is expected, so only a primitive
//! tells a proven read from an unproven one.

use super::same_library_class::produce_library;
use super::*;
use crate::metadata::klib_ir::tree::KlibIrTypeOperator;
use crate::metadata::klib_ir::{read_declaration_trees, KlibIrModuleTrees};

const SOURCE: &str = r#"
package fixture

class Stable(val x: Int?)
class Mutable(var x: Int?)
class Custom(val seed: Int?) {
    val x: Int? get() = seed
}
class Delegated(val seed: Int?) {
    val x: Int? by lazy { seed }
}
open class Overridable(open val x: Int?)

fun sink(s: Int): Int = s

fun readStable(c: Stable): Int = if (c.x != null) sink(c.x) else 0
fun readMutable(c: Mutable): Int = if (c.x != null) sink(c.x as Int) else 0
fun readCustom(c: Custom): Int = if (c.x != null) sink(c.x as Int) else 0
fun readDelegated(c: Delegated): Int = if (c.x != null) sink(c.x as Int) else 0
fun readOverridable(c: Overridable): Int = if (c.x != null) sink(c.x as Int) else 0
"#;

/// The producer's trees with every cast of a read stripped to the bare read: the serialization of
/// an older producer, which leaves a smart cast to the flow facts of the surrounding code.
fn bodies_without_casts(library: &std::path::Path, module: &str) -> KlibDeclarationBodies {
    let mut trees = read_declaration_trees(
        &crate::klib::KlibArchive::open(library).expect("the producer library opens"),
    )
    .expect("the producer IR decodes")
    .into_trees();
    for tree in &mut trees {
        let arena = &mut tree.arena;
        for index in 0..arena.expr_count() {
            let id = arena.expr_id(index);
            let KlibIrExprKind::TypeOperator {
                operator: KlibIrTypeOperator::ImplicitCast | KlibIrTypeOperator::Cast,
                argument,
                ..
            } = arena.expr(id).kind
            else {
                continue;
            };
            let bare = arena.expr(argument).clone();
            *arena.expr_mut(id) = bare;
        }
    }
    KlibDeclarationBodies::from_libraries(vec![(
        module.to_owned(),
        KlibIrModuleTrees::from_trees(trees).expect("the rewritten trees index"),
    )])
    .expect("the rewritten module joins")
}

fn lower_read(name: &str, class: &str) -> Result<(), String> {
    // One producer directory per case: the cases run in parallel and each removes its own.
    let library = format!("stable-property-null-{name}");
    let Some((directory, libraries)) = produce_library(&library, SOURCE) else {
        return Ok(());
    };
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), name);
    let [function] = symbols.callables.functions() else {
        panic!("one producer function {name}")
    };
    let selected = libraries
        .external_callable(function.callable.external_identity.unwrap())
        .unwrap();
    let callable = selected.klib_body_callable().unwrap();
    let checked = crate::compiler::checked_klib_bodies::for_checked_klib_bodies(
        &libraries,
        libraries.declaration_bodies(),
        [callable],
        &[],
    )
    .unwrap_or_else(|identity| panic!("{name}: no checked facts for {identity:?}"));
    let getter_id = libraries
        .classifier(type_name(&format!("fixture/{class}")))
        .expect("the producer declares the class")
        .declared_callables["x"]
        .properties()[0]
        .getter
        .external_identity
        .expect("the getter has an exact identity");
    let getter = libraries
        .external_callable(getter_id)
        .expect("the provider realizes its own identity");
    let getter = getter.klib_body_callable().expect("a KLIB getter");
    let sink = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), "sink");
    let [sink] = sink.callables.functions() else {
        panic!("one producer function sink")
    };
    let sink_id = sink.callable.external_identity.unwrap();
    let sink = libraries.external_callable(sink_id).unwrap();
    let sink = sink.klib_body_callable().unwrap();
    let callees =
        KlibCalleeFacts::new([callable, getter, sink]).with_checked_dependency_facts(&checked);
    // The getter is emitted with its class elsewhere; the body only calls it.
    let mut externals = crate::fx_hash::HashMap::default();
    externals.insert(
        getter.identity().clone(),
        super::super::EmittedDependencyCallable::new(getter_id, None, None),
    );
    externals.insert(
        sink.identity().clone(),
        super::super::EmittedDependencyCallable::new(sink_id, None, None),
    );
    let bodies = bodies_without_casts(&directory.join(&library), &callable.identity().module);
    let mut unit = DependencyBodyUnit::default();
    let lowered = unit
        .lower_function_with_declarations(
            callable,
            &bodies,
            &callees,
            libraries.intrinsic_facts(),
            &externals,
            &libraries,
        )
        .map(|_| validated(unit.ir()))
        .map_err(|decline| decline.to_string());
    let _ = std::fs::remove_dir_all(&directory);
    lowered
}

#[test]
fn a_null_test_proves_the_bare_default_getter_read_of_an_immutable_final_property() {
    assert_eq!(lower_read("readStable", "Stable"), Ok(()));
}

#[test]
fn a_null_test_proves_no_getter_read_of_a_property_that_can_change() {
    for (name, class) in [
        ("readMutable", "Mutable"),
        ("readCustom", "Custom"),
        ("readDelegated", "Delegated"),
        ("readOverridable", "Overridable"),
    ] {
        assert_eq!(
            lower_read(name, class),
            Err(format!(
                "the KLIB body of `fixture.{name}` (it converts a value implicitly)"
            )),
            "{class}"
        );
    }
}
