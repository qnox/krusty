//! Programs the KLIB kotlinc compilers fail on, which krusty reproduces while its reference profile
//! has the defect ([`crate::kotlin_version::Quirk::PrimitiveBoundAfterInterfaceBoundCrashes`]).

use crate::ir::{Callee, FunId, IrExpr, IrFile};

/// How a KLIB kotlinc fails a call of a function with a primitive class bound after an interface
/// bound.
#[derive(Clone, Copy, Debug)]
pub enum KlibCompiler {
    /// kotlinc-native's LLVM lowering rejects the module.
    Native,
    /// kotlinc-wasm emits a module the host refuses to compile.
    Wasm,
}

impl KlibCompiler {
    fn failure(self) -> &'static str {
        match self {
            Self::Native => {
                "Backend Internal error: kotlinc-native fails lowering a call of a function whose \
                 type parameter has a primitive class bound after an interface bound"
            }
            Self::Wasm => {
                "Backend Internal error: kotlinc-wasm emits an invalid module for a call of a \
                 function whose type parameter has a primitive class bound after an interface bound"
            }
        }
    }
}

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

/// The failure `compiler` reports for `ir`, when the compilation reproduces it: a call of a
/// function with a type parameter whose first bound is an interface and a later bound a primitive
/// class (`<X> where X : Comparable<Int>, X : Int`), passed or returned by value as itself.
/// kotlinc-native erases the parameter through the interface and reads the value as the primitive,
/// which its LLVM lowering rejects. A value class over it, or an unsigned bound, compiles.
pub fn failed_lowering(ir: &IrFile, compiler: KlibCompiler) -> Option<&'static str> {
    let reproduced = match compiler {
        KlibCompiler::Native => ir.primitive_bound_crashes.native,
        KlibCompiler::Wasm => ir.primitive_bound_crashes.wasm,
    };
    if !reproduced {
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
    crashes.then(|| compiler.failure())
}
