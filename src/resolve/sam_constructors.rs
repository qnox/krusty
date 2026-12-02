//! Generic functional-interface construction.
//!
//! A SAM constructor is not an interface constructor with a synthetic vararg. Its single function
//! operand constrains the classifier's type parameters, and the selected result is the applied
//! interface type. This module owns that inference boundary so ordinary constructor argument mapping
//! never has to approximate it.

use crate::libraries::{GenericReturnPolicy, GenericSig};
use crate::symbol_resolver::{
    generic_bindings_satisfy_bounds, ty_subst_keep_unbound, unify_ty_from_symbols, GSigBinds,
    SamSignature,
};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TypeVariance};

pub(super) struct SelectedSamConstructor {
    pub result: Ty,
    pub signature: SamSignature,
}

/// A SAM application the caller already fixed. Written type arguments are the constructed type.
/// An enclosing expected type may be rebuilt from the operand when that operand does not fit.
pub(super) enum FixedSamTarget {
    Explicit(Ty),
    Expected(Ty),
}

/// Written type arguments fix the constructed type. An empty argument list leaves it to inference.
pub(super) fn explicit_sam_application(present: bool, target: Ty) -> Option<FixedSamTarget> {
    present.then_some(FixedSamTarget::Explicit(target))
}

/// Select a SAM construction: validate the operand against `fixed`, or infer the application from
/// it. An expectation-derived target that does not fit is inferred again from the classifier's own
/// formals. Written type arguments are not an expected type, so a failed validation stays failed.
pub(super) fn select_sam_constructor(
    source: &dyn SymbolSource,
    signature: SamSignature,
    fixed: Option<FixedSamTarget>,
    actual: Ty,
) -> Option<SelectedSamConstructor> {
    match fixed {
        Some(FixedSamTarget::Explicit(result)) => {
            validate_fixed_application(source, signature, result, actual)
        }
        Some(FixedSamTarget::Expected(result)) => {
            validate_fixed_application(source, signature.clone(), result, actual).or_else(|| {
                // The expected instantiation is already substituted, so it cannot bind the
                // classifier formal from the written parameter. Infer from the open method.
                infer_application(source, open_sam_signature(source, &signature)?, actual)
            })
        }
        None => infer_application(source, signature, actual),
    }
}

/// Validate a SAM operand against an application already fixed by explicit type arguments or an
/// enclosing expected type. The caller-owned arguments are not inference variables of the SAM
/// constructor: reopening the classifier formals here would replace dependent lexical parameters
/// with unrelated top completions before bounds are checked.
///
/// An operand whose type is still stated over the interface's own formals (a lambda typed before
/// its call is checked) reads those formals as the fixed application's arguments.
fn validate_fixed_application(
    source: &dyn SymbolSource,
    signature: SamSignature,
    result: Ty,
    actual: Ty,
) -> Option<SelectedSamConstructor> {
    let formals = signature
        .type_parameters
        .iter()
        .map(|parameter| crate::types::TyParamName::new(&parameter.name))
        .collect::<Vec<_>>();
    let applied = formals
        .iter()
        .copied()
        .zip(result.type_args().iter().copied())
        .collect::<GSigBinds>();
    let actual = crate::types::ty_subst_formals(actual, &formals, &applied);
    // A function type is its own callable signature.
    let callable =
        crate::symbol_resolver::classifier_callable_signature(source, actual.non_null())?;
    let TyKind::Fun(actual_function) = callable.kind() else {
        return None;
    };
    let expected = Ty::fun_with_shape(
        signature
            .params
            .iter()
            .copied()
            .map(|parameter| sam_comparison_parameter(&signature, result, parameter))
            .collect(),
        signature.ret,
        signature.context_count,
        signature.has_receiver,
        signature.suspend,
    );
    let TyKind::Fun(expected) = expected.kind() else {
        unreachable!("a SAM method always has a function shape")
    };
    let oracle = crate::symbol_resolver::SourceOracle(source);
    super::callable_reference_selection::is_compatible(
        &actual_function.params,
        actual_function.ret,
        actual_function.suspend,
        expected,
        false,
        |sam_parameter, lambda_parameter| {
            // The parameter keeps the nullability the provider recorded. A platform `T!` accepts
            // its non-null lower bound; a definite `T?` does not.
            crate::assignable::is_assignable(
                &crate::assignable::TyCtx::new(),
                &oracle,
                sam_parameter,
                lambda_parameter,
            )
        },
    )
    .then_some(SelectedSamConstructor { result, signature })
}

/// The parameter a SAM application is checked against.
///
/// A Java type parameter stays flexible after substitution, including when the argument is
/// nullable (`String?` applied to `T!` is `String!`). A parameter the method itself declares
/// nullable is not that type parameter and keeps the nullability the provider recorded. Kotlin
/// fun interfaces are not flexible. The converted function that types a lambda keeps the
/// signature's own parameters; only this comparison uses the flexible form, so an expected
/// function type is not rendered with a platform marker the enhanced signature does not have.
pub(super) fn sam_comparison_parameter(
    signature: &SamSignature,
    application: Ty,
    parameter: Ty,
) -> Ty {
    if signature.kotlin_interface {
        return parameter;
    }
    let matches_type_argument = application
        .type_args()
        .iter()
        .any(|argument| *argument == parameter);
    if matches_type_argument {
        Ty::platform_nullable(parameter)
    } else {
        parameter
    }
}

/// The SAM method with the classifier's own formals still open. A raw application would replace
/// those formals with their bounds, and the expected instantiation already has.
fn open_sam_signature(source: &dyn SymbolSource, signature: &SamSignature) -> Option<SamSignature> {
    let classifier = source.classifier(signature.internal)?;
    let arguments = classifier
        .type_params
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let bound = classifier
                .type_param_bounds
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
            Ty::ty_param(name, bound)
        })
        .collect::<Vec<_>>();
    let target = if arguments.is_empty() {
        Ty::obj_name(signature.internal)
    } else {
        Ty::obj_args_name(signature.internal, &arguments)
    };
    crate::symbol_resolver::semantic_sam_signature(source, target)
}

fn unconstrained_argument(variance: TypeVariance, bounds: &[Ty]) -> Ty {
    let upper = bounds
        .first()
        .copied()
        .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
    match variance {
        TypeVariance::In if upper.is_nullable() => Ty::nullable(Ty::Nothing),
        TypeVariance::In => Ty::Nothing,
        TypeVariance::Invariant | TypeVariance::Out => upper,
    }
}

fn infer_application(
    source: &dyn SymbolSource,
    mut signature: SamSignature,
    actual: Ty,
) -> Option<SelectedSamConstructor> {
    // A function type is its own callable signature.
    let callable =
        crate::symbol_resolver::classifier_callable_signature(source, actual.non_null())?;
    let TyKind::Fun(actual_function) = callable.kind() else {
        return None;
    };
    if actual_function.params.len() != signature.params.len()
        // Suspend conversion is one-way: an ordinary function value can implement a suspend SAM
        // through the same adapter used for a suspend function-type parameter. A suspend value
        // cannot implement an ordinary SAM because that would discard its continuation contract.
        || (actual_function.suspend && !signature.suspend)
    {
        return None;
    }

    let classifier = source.classifier(signature.internal)?;
    let formals = classifier.type_params.clone();
    if formals.is_empty() {
        let expected = Ty::fun_with_shape(
            signature.params.clone(),
            signature.ret,
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
        );
        let TyKind::Fun(expected) = expected.kind() else {
            unreachable!("a SAM method always has a function shape")
        };
        let oracle = crate::symbol_resolver::SourceOracle(source);
        return super::callable_reference_selection::is_compatible(
            &actual_function.params,
            actual_function.ret,
            actual_function.suspend,
            expected,
            false,
            |actual, target| {
                crate::assignable::is_assignable(
                    &crate::assignable::TyCtx::new(),
                    &oracle,
                    actual,
                    target,
                )
            },
        )
        .then_some(SelectedSamConstructor {
            result: Ty::obj_name(signature.internal),
            signature,
        });
    }

    let declared_function = Ty::fun_with_shape(
        signature.params.clone(),
        signature.ret,
        signature.context_count,
        signature.has_receiver,
        signature.suspend,
    );
    let mut bindings = GSigBinds::default();
    let inference_actual = Ty::fun_with_shape(
        actual_function.params.clone(),
        actual_function.ret,
        signature.context_count,
        signature.has_receiver,
        actual_function.suspend,
    );
    unify_ty_from_symbols(source, declared_function, inference_actual, &mut bindings);
    for (index, formal) in formals.iter().enumerate() {
        bindings
            .entry(crate::types::TyParamName::new(formal))
            .or_insert_with(|| {
                unconstrained_argument(
                    classifier
                        .type_param_variances
                        .get(index)
                        .copied()
                        .unwrap_or_default(),
                    classifier
                        .type_param_bounds
                        .get(index)
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                )
            });
    }
    let generic = GenericSig {
        formals: crate::types::TyParamName::all(&formals),
        formal_bounds: classifier.type_param_bounds.clone(),
        receiver: None,
        params: signature.params.clone(),
        ret: signature.ret,
        return_policy: GenericReturnPolicy::Exact,
    };
    let oracle = crate::symbol_resolver::SourceOracle(source);
    if !generic_bindings_satisfy_bounds(&generic, &bindings, |actual, bound| {
        crate::assignable::is_assignable(&crate::assignable::TyCtx::new(), &oracle, actual, bound)
    }) {
        return None;
    }

    signature.params = signature
        .params
        .iter()
        .map(|parameter| ty_subst_keep_unbound(*parameter, &bindings))
        .collect();
    signature.ret = ty_subst_keep_unbound(signature.ret, &bindings);
    let arguments = formals
        .iter()
        .map(|formal| bindings.get(formal.as_str()).copied())
        .collect::<Option<Vec<_>>>()?;
    Some(SelectedSamConstructor {
        result: Ty::obj_args_name(signature.internal, &arguments),
        signature,
    })
}
