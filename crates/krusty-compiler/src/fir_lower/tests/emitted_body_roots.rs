//! The executable roots of lowered declarations.

use crate::ir::{emitted_declaration_roots, EmittedDeclaration, EmittedRoot};

#[test]
fn local_delegate_accessors_are_emitted_roots() {
    let ir = crate::fir_lower::tests::lower_single_source_with_jvm_stdlib(
        "package p\n\
         class BoxDelegate(var v: Int) {\n\
             operator fun getValue(thisRef: Any?, prop: Any): Int = v\n\
             operator fun setValue(thisRef: Any?, prop: Any, value: Int) { v = value }\n\
         }\n\
         fun demo(): Int {\n\
             var x: Int by BoxDelegate(1)\n\
             x = 2\n\
             return x\n\
         }\n",
        "LocalDelegateRoots",
    );
    assert_eq!(ir.local_delegate_plans.len(), 1);
    let plan = &ir.local_delegate_plans[0];
    let setter = plan.setter.as_ref().expect("mutable local delegate setter");
    let roots = emitted_declaration_roots(&ir);
    let delegate_roots: Vec<_> = roots
        .into_iter()
        .filter(|entry| {
            matches!(
                entry.declaration,
                EmittedDeclaration::LocalDelegateAccessor { .. }
            )
        })
        .collect();
    assert_eq!(
        delegate_roots,
        vec![
            EmittedRoot {
                declaration: EmittedDeclaration::LocalDelegateAccessor {
                    plan: 0,
                    setter: false,
                },
                root: plan.getter.body,
            },
            EmittedRoot {
                declaration: EmittedDeclaration::LocalDelegateAccessor {
                    plan: 0,
                    setter: true,
                },
                root: setter.body,
            },
        ]
    );
}
