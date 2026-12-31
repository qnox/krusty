//! Programs the KLIB kotlinc compilers fail on, which krusty reproduces while its reference profile
//! has the defect ([`crate::kotlin_version::Quirk::PrimitiveBoundAfterInterfaceBoundCrashes`]).

use crate::ir::{Callee, FunId, IrExpr, IrFile};
use crate::types::Ty;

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

/// The declaration a call reaches, for the callees that name a function declared in this
/// compilation: a function of this file, or a callable of another source unit of the module.
enum Declared {
    Function(FunId),
    Module(crate::fir::CallableId),
}

fn declared(callee: &Callee) -> Option<Declared> {
    match callee {
        Callee::Local { function, .. }
        | Callee::LocalDefault(function)
        | Callee::LocalWithDefaults { function, .. }
        | Callee::ClassStatic { function, .. }
        | Callee::ClassStaticWithDefaults { function, .. }
        | Callee::ClassStaticDefault { function, .. } => Some(Declared::Function(*function)),
        Callee::Module { target, .. }
        | Callee::ModuleWithDefaults { target, .. }
        | Callee::ModuleDefaultEntry { target, .. } => Some(Declared::Module(*target)),
        Callee::CrossFile {
            module_target: Some(target),
            ..
        } => Some(Declared::Module(*target)),
        _ => None,
    }
}

/// Whether a declaration with these own type parameters (their semantic names and complete bounds,
/// each with whether it is an interface) passes or returns by value a parameter whose first bound
/// is an interface and a later one a primitive class.
fn has_primitive_bound_after_interface<'a>(
    type_parameters: impl Iterator<Item = (&'a str, &'a [(Ty, bool)])>,
    types: &[Ty],
) -> bool {
    type_parameters.into_iter().any(|(name, bounds)| {
        matches!(bounds.first(), Some((_, true)))
            && bounds
                .iter()
                .skip(1)
                .any(|(bound, _)| bound.scalar_value_repr() == Some(*bound))
            && types
                .iter()
                .any(|ty| ty.non_null().ty_param_name() == Some(name))
    })
}

/// The message of the loop lowering failure.
const STEP_NEGATION_FAILURE: &str = "Backend Internal error: Exception during IR lowering of a \
                                     loop that negates a step of a type parameter's type";

/// The failure the JVM kotlinc reports for a loop of `ir`, when the compilation reproduces it:
/// its loop lowering negates the step of a decreasing or reversed progression through the step's
/// class, which a type parameter does not have (`for (i in 9 downTo 0 step x)` with `x: T`,
/// `T : Int`).
pub fn failed_jvm_loop_lowering(ir: &IrFile) -> Option<&'static str> {
    (ir.kotlinc_crashes.negated_type_parameter_step && ir.kotlinc_crashes.jvm_step_negation)
        .then_some(STEP_NEGATION_FAILURE)
}

/// The failure `compiler` reports for `ir`, when the compilation reproduces it: a call of a
/// function with a type parameter whose first bound is an interface and a later bound a primitive
/// class (`<X> where X : Comparable<Int>, X : Int`), passed or returned by value as itself.
/// kotlinc-native erases the parameter through the interface and reads the value as the primitive,
/// which its LLVM lowering rejects. A value class over it, or an unsigned bound, compiles. The
/// function may be declared in this file or in another source unit of the module.
pub fn failed_lowering(ir: &IrFile, compiler: KlibCompiler) -> Option<&'static str> {
    let step_negation = match compiler {
        KlibCompiler::Native => ir.kotlinc_crashes.klib_step_negation.native,
        KlibCompiler::Wasm => ir.kotlinc_crashes.klib_step_negation.wasm,
    };
    if ir.kotlinc_crashes.negated_type_parameter_step && step_negation {
        return Some(STEP_NEGATION_FAILURE);
    }
    let reproduced = match compiler {
        KlibCompiler::Native => ir.kotlinc_crashes.primitive_bound.native,
        KlibCompiler::Wasm => ir.kotlinc_crashes.primitive_bound.wasm,
    };
    if !reproduced {
        return None;
    }
    let crashes = ir.exprs.iter().any(|expression| {
        let IrExpr::Call { callee, .. } = expression else {
            return false;
        };
        match declared(callee) {
            Some(Declared::Function(function)) => {
                ir.signatures.get(&function).is_some_and(|signature| {
                    let types = signature
                        .params
                        .iter()
                        .copied()
                        .chain(signature.ret)
                        .collect::<Vec<_>>();
                    has_primitive_bound_after_interface(
                        signature.declared_type_parameters().map(|parameter| {
                            (parameter.semantic_name.as_str(), &*parameter.bounds)
                        }),
                        &types,
                    )
                })
            }
            Some(Declared::Module(target)) => ir
                .referenced_module_callables
                .get(&target)
                .is_some_and(|callable| {
                    let types = callable
                        .parameters
                        .iter()
                        .copied()
                        .chain(std::iter::once(callable.result))
                        .collect::<Vec<_>>();
                    has_primitive_bound_after_interface(
                        callable
                            .type_parameters
                            .iter()
                            .filter(|parameter| !parameter.captured_from_enclosing)
                            .map(|parameter| {
                                (parameter.semantic_name.as_str(), &*parameter.bounds)
                            }),
                        &types,
                    )
                }),
            None => false,
        }
    });
    crashes.then(|| compiler.failure())
}
