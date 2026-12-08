//! Checked parameter types tested at an erased function value's entry.

use super::{FunId, IrCallableReferenceTarget, IrExpr, IrFile};
use crate::fx_hash::HashSet;
use crate::symbol_resolver::ReifiedDeclarations;
use crate::types::{Ty, TyKind};

impl IrFile {
    /// Freeze the bridge checks after common lowering has installed every function value adapter
    /// and completed its declaration signature. Targets only realize the selected tests.
    pub(crate) fn record_function_bridge_parameters(
        &mut self,
        classifiers: &dyn crate::backend::BackendClassifierSource,
    ) {
        let adapters = self.function_value_adapters();
        self.function_bridge_parameters = with_declarations(classifiers, |declarations| {
            adapters
                .into_iter()
                .map(|adapter| {
                    let parameters = self.functions[adapter as usize]
                        .params
                        .iter()
                        .map(|&parameter| {
                            parameter_test_type(self, declarations, adapter, parameter)
                        })
                        .collect();
                    (adapter, parameters)
                })
                .collect()
        });
    }

    fn function_value_adapters(&self) -> HashSet<FunId> {
        let mut adapters = HashSet::default();
        for expression in &self.exprs {
            match expression {
                IrExpr::Lambda { impl_fn, .. } => {
                    adapters.insert(*impl_fn);
                }
                IrExpr::CallableReference(reference) => {
                    adapters.insert(reference.adapter);
                    if let IrCallableReferenceTarget::Property(property) = &reference.target {
                        if let Some(writer) = property.writer.filter(|_| property.reflective) {
                            adapters.insert(writer);
                        }
                    }
                }
                _ => {}
            }
        }
        adapters
    }

    /// The type a bridge to `function` checks its erased `parameter` against before it calls the
    /// override, as kotlinc's generated bridge casts to the override's erased parameter: the same
    /// test a function value's entry makes.
    fn override_entry_test(
        &self,
        classifiers: &dyn crate::backend::BackendClassifierSource,
        function: FunId,
        parameter: Ty,
    ) -> Option<Ty> {
        with_declarations(classifiers, |declarations| {
            parameter_test_type(self, declarations, function, parameter)
        })
    }

    /// The type a bridge entering `function` checks an argument against, where the member the
    /// bridge implements declares the operand as `declared` and `function` takes it as
    /// `implementation`: kotlinc's bridge casts there only when the two erase differently. Two
    /// types of one classifier erase alike whatever their arguments (`Result<T>` and
    /// `Result<Int>` of `Continuation.resumeWith`).
    pub fn override_bridge_check(
        &self,
        classifiers: &dyn crate::backend::BackendClassifierSource,
        function: FunId,
        declared: Ty,
        implementation: Ty,
    ) -> Option<Ty> {
        self.override_entry_test(classifiers, function, implementation)
            .filter(
                |tested| match (tested.nominal_classifier(), declared.nominal_classifier()) {
                    (Some(tested), Some(declared)) => tested != declared,
                    _ => tested.non_null() != declared.non_null(),
                },
            )
    }

    pub fn function_bridge_parameters(&self, adapter: FunId) -> &[Option<Ty>] {
        self.function_bridge_parameters
            .get(&adapter)
            .map_or(&[], Box::as_ref)
    }
}

fn with_declarations<R>(
    classifiers: &dyn crate::backend::BackendClassifierSource,
    use_declarations: impl FnOnce(&ReifiedDeclarations<'_>) -> R,
) -> R {
    let declarations = ReifiedDeclarations {
        direct_supertypes: &|name| Some(classifiers.classifier(name)?.supertypes.to_vec()),
        variance_at: &|name, index| {
            classifiers
                .classifier(name)?
                .type_param_variances
                .get(index)
                .copied()
        },
    };
    use_declarations(&declarations)
}

/// The runtime type checked when an erased function value receives a typed argument.
fn parameter_test_type(
    ir: &IrFile,
    declarations: &ReifiedDeclarations<'_>,
    function: FunId,
    parameter: Ty,
) -> Option<Ty> {
    let tested = if let TyKind::DefinitelyNotNull(inner) = parameter.kind() {
        ir.declared_parameter_erasure(inner, Some(function), None)?
            .non_null()
    } else if parameter.non_null().is_ty_param() {
        let erased = ir.declared_parameter_erasure(parameter, Some(function), None)?;
        if parameter.is_nullable() {
            Ty::nullable(erased)
        } else {
            erased
        }
    } else {
        parameter
    };
    // An inferred intersection constrains source uses inside the body. Its erased entry
    // receives one shared classifier, the same approximation used for reified runtime types.
    let tested = if matches!(tested.non_null().kind(), TyKind::Intersection(_)) {
        let erased = crate::symbol_resolver::reified_runtime_type(tested, declarations);
        if matches!(erased.non_null().kind(), TyKind::Intersection(_)) {
            let any = Ty::obj_name(crate::types::wk::any());
            if erased.is_nullable() {
                Ty::nullable(any)
            } else {
                any
            }
        } else {
            erased
        }
    } else {
        tested
    };
    (!(tested.is_nullable() && tested.is_semantic_top())).then_some(tested)
}
