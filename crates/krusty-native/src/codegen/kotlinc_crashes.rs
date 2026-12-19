//! Programs kotlinc-native fails to compile, which krusty reproduces while its reference profile
//! has the defect ([`krusty::kotlin_version::Quirk::NativePrimitiveBoundAfterInterfaceBoundCrashes`]).

use krusty::ir::{Callee, FunId, IrExpr, IrFile};

/// The message kotlinc-native's failure is reported under.
const PRIMITIVE_BOUND_AFTER_INTERFACE_BOUND: &str =
    "Backend Internal error: kotlinc-native fails lowering a call of a function whose type \
     parameter has a primitive class bound after an interface bound";

/// The function a call reaches, for the callees that name a function declared in this file.
fn declared_function(callee: &Callee) -> Option<FunId> {
    match callee {
        Callee::Local { function, .. }
        | Callee::LocalDefault(function)
        | Callee::LocalWithDefaults { function, .. }
        | Callee::ClassStatic { function, .. }
        | Callee::ClassStaticWithDefaults { function, .. }
        | Callee::ClassStaticDefault { function, .. } => Some(*function),
        _ => None,
    }
}

/// The failure kotlinc-native reports for `ir`, when the compilation reproduces it: a call of a
/// function with a type parameter whose first bound is an interface and a later bound a primitive
/// class (`<X> where X : Comparable<Int>, X : Int`), passed or returned by value as itself.
/// kotlinc-native erases the parameter through the interface and reads the value as the primitive,
/// which its LLVM lowering rejects. A value class over it, or an unsigned bound, compiles.
pub(super) fn failed_lowering(ir: &IrFile) -> Option<&'static str> {
    if !ir.native_primitive_bound_crashes {
        return None;
    }
    let crashes = ir.exprs.iter().any(|expression| {
        let IrExpr::Call { callee, .. } = expression else {
            return false;
        };
        declared_function(callee)
            .and_then(|function| ir.signatures.get(&function))
            .is_some_and(|signature| {
                signature.declared_type_parameters().any(|parameter| {
                    matches!(parameter.bounds.first(), Some((_, true)))
                        && parameter
                            .bounds
                            .iter()
                            .skip(1)
                            .any(|(bound, _)| bound.scalar_value_repr() == Some(*bound))
                        && signature
                            .params
                            .iter()
                            .chain(signature.ret.as_ref())
                            .any(|ty| {
                                ty.non_null().ty_param_name()
                                    == Some(parameter.semantic_name.as_str())
                            })
                })
            })
    });
    crashes.then_some(PRIMITIVE_BOUND_AFTER_INTERFACE_BOUND)
}
