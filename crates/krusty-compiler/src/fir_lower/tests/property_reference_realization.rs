//! [`crate::backend::property_reference_values::realize`] over programs lowered from source: only a
//! reference an emitted body reaches becomes a function value with its adapters. A reference that
//! stays in the arena as an orphan, or inside a retained inline template, is never executed, so it
//! introduces no adapter body and none of that body's dependency roots.

use crate::ir::{ExprId, IrCheckedOperation, IrExpr, IrFile};

const PROGRAM: &str = "\
var p = 0
inline fun template(): kotlin.reflect.KMutableProperty0<Int> = ::p
fun box(): String {
    val r = ::p
    r.set(1)
    return if (p == 1) \"OK\" else \"fail\"
}
";

/// The program with `template` a retained inline-only template, as the inliner leaves a body it
/// keeps only to clone.
fn lowered() -> IrFile {
    let mut ir = super::lower_single_source_with_jvm_stdlib(PROGRAM, "Reference");
    let template = ir
        .functions
        .iter()
        .position(|function| function.name == "template")
        .expect("the inline function is lowered") as u32;
    ir.inline_only_fns.insert(template);
    ir
}

fn checked_references(ir: &IrFile) -> Vec<ExprId> {
    (0..ir.exprs.len() as ExprId)
        .filter(|&id| {
            matches!(
                ir.expr(id),
                IrExpr::Checked(checked)
                    if matches!(&**checked, IrCheckedOperation::PropertyReference { .. })
            )
        })
        .collect()
}

fn adapters(ir: &IrFile) -> usize {
    ir.functions
        .iter()
        .filter(|function| function.name.starts_with("$property_ref_"))
        .count()
}

#[test]
fn only_an_emitted_reference_is_realized() {
    let mut ir = lowered();
    let before = checked_references(&ir);
    assert_eq!(
        before.len(),
        2,
        "one reference in `box`, one in the template"
    );

    crate::backend::property_reference_values::realize(&mut ir);

    let after = checked_references(&ir);
    assert_eq!(after.len(), 1, "the template's reference stays checked");
    // The emitted reference gets a read adapter and, being mutable, its writer. The template's
    // would add two more.
    assert_eq!(adapters(&ir), 2);
}

#[test]
fn an_orphan_reference_is_not_realized() {
    let mut ir = lowered();
    let reference = checked_references(&ir)[0];
    let orphan = ir.add_expr(ir.expr(reference).clone());

    crate::backend::property_reference_values::realize(&mut ir);

    assert!(
        matches!(ir.expr(orphan), IrExpr::Checked(_)),
        "an expression no emitted body reaches stays as lowered"
    );
    assert_eq!(adapters(&ir), 2, "only `box`'s reference has adapters");
}

#[test]
fn enum_entry_bound_references_use_entry_subclass_and_explicit_enum_casts_keep_enum() {
    use crate::fir::FirPropertyReferenceTarget;
    use crate::ir::IrCallableReferenceTarget;
    use crate::types::type_name;

    let source = "\
enum class X {
    B {
        override val value = \"OK\"
        val rThis = this::value
        val rImplicit = ::value
        val rLambda = { this::value }
        val rNested = object {
            val rOuter = this@B::value
            fun outerRef() = this@B::value
        }
        val rCast = (this as X)::value
        val rName = this::name
        val rFoo = this::foo
        val rToString = this::toString
        override fun foo(): String = \"OK\"
    };
    abstract val value: String
    abstract fun foo(): String
}
fun outside() = X.B::value
";
    let ir = super::lower_single_source_with_jvm_stdlib(source, "EnumEntryBoundRefs");
    let entry_owner = type_name("X$B");
    let enum_owner = type_name("X");

    let mut module_prop_owners = Vec::new();
    let mut external_prop_owners = Vec::new();
    let mut callable_ref_owners = Vec::new();
    let mut external_callable_receivers = Vec::new();
    for id in checked_references(&ir) {
        let IrExpr::Checked(checked) = ir.expr(id) else {
            continue;
        };
        let IrCheckedOperation::PropertyReference { target, .. } = &**checked else {
            continue;
        };
        match target {
            FirPropertyReferenceTarget::SpecializedModule {
                reflection_owner, ..
            } => {
                let owner_class = ir
                    .expression_owners
                    .get(&id)
                    .map(|owner| owner.render())
                    .unwrap_or_default();
                module_prop_owners.push((owner_class, *reflection_owner));
            }
            FirPropertyReferenceTarget::External {
                reflection_owner, ..
            } => external_prop_owners.push(
                reflection_owner
                    .as_ref()
                    .and_then(|ty| ty.get().obj_internal()),
            ),
            _ => {}
        }
    }
    for expr in &ir.exprs {
        if let IrExpr::CallableReference(reference) = expr {
            callable_ref_owners.push(reference.reflection_owner);
            if let IrCallableReferenceTarget::External { receiver, .. } = &reference.target {
                external_callable_receivers.push(receiver.and_then(|ty| ty.obj_internal()));
            }
        }
    }

    let entry_count = module_prop_owners
        .iter()
        .filter(|(_, owner)| *owner == Some(entry_owner))
        .count();
    let enum_count = module_prop_owners
        .iter()
        .filter(|(_, owner)| *owner == Some(enum_owner))
        .count();
    // `this::value`, `::value`, `{ this::value }`, `this@B::value` (init and method) -> `X$B`;
    // `(this as X)::value` and `X.B::value` -> `X`.
    assert!(
        entry_count >= 5 && enum_count == 2 && module_prop_owners.len() == entry_count + enum_count,
        "unexpected module_prop_owners: {:?}",
        module_prop_owners
    );
    // `this::name` -> `Some(X$B)` rather than `Some(Enum)`.
    assert_eq!(external_prop_owners, vec![Some(entry_owner)]);
    // `this::foo` and `this::toString` -> `Some(X$B)` (not `Some(X)` / `None`), and external target
    // receiver for `this::toString` also records `X$B`.
    assert_eq!(
        callable_ref_owners
            .iter()
            .filter(|owner| **owner == Some(entry_owner))
            .count(),
        2,
        "expected both `this::foo` and `this::toString` to target `{}`; got {:?}",
        entry_owner.render(),
        callable_ref_owners
    );
    assert!(
        !callable_ref_owners.contains(&Some(enum_owner)),
        "no enum-entry bound callable reference should record base enum `{}`: {:?}",
        enum_owner.render(),
        callable_ref_owners
    );
    assert_eq!(external_callable_receivers, vec![Some(entry_owner)]);
}
