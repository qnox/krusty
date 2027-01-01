//! Generic functional-interface construction.
//!
//! A SAM constructor is not an interface constructor with a synthetic vararg. Its single function
//! operand constrains the classifier's type parameters, and the selected result is the applied
//! interface type. This module owns that inference boundary so ordinary constructor argument mapping
//! never has to approximate it.

use crate::kotlin_version::{Quirk, ReferenceProfile};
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
    /// An expected type whose `out` or star projections leave some arguments to the operand.
    Partial(ExpectedSamApplication),
    /// A `typealias` expansion that leaves some of the alias's formals to the operand.
    Alias(SamAliasApplication),
}

/// The interface a `typealias` constructor call applies, over the alias's own formals.
#[derive(Clone)]
pub(super) struct SamAliasApplication {
    pub application: Ty,
    /// The alias formals neither written arguments nor an expected type fixed.
    pub open: Vec<crate::types::TyParamName>,
    /// Whether an open formal takes the bound of the interface parameter it stands for, which
    /// kotlinc leaves unchecked ([`Quirk::AliasSamConstructorSkipsInferredBound`]).
    bounded: bool,
}

impl SamAliasApplication {
    pub(super) fn new(
        application: Ty,
        formals: &[crate::types::TyParamName],
        reference: &ReferenceProfile,
    ) -> Self {
        let open = formals
            .iter()
            .copied()
            .filter(|formal| {
                let bound = std::iter::once((*formal, Ty::Unit)).collect::<GSigBinds>();
                crate::types::ty_subst_formals(application, &[*formal], &bound) != application
            })
            .collect();
        let bounded = !reference.has(Quirk::AliasSamConstructorSkipsInferredBound);
        Self {
            application,
            open,
            bounded,
        }
    }

    fn open_formal_bounds(&self, classifier_bounds: &[Vec<Ty>]) -> Vec<Vec<Ty>> {
        let arguments = self.application.type_args();
        self.open
            .iter()
            .map(|&formal| {
                arguments
                    .iter()
                    .zip(classifier_bounds)
                    .filter(|(argument, _)| argument.ty_param_name() == Some(formal.as_str()))
                    .flat_map(|(_, bounds)| bounds.iter().copied())
                    .collect()
            })
            .collect()
    }
}

/// What an enclosing expected type says about a SAM constructor's type arguments.
#[derive(Clone)]
pub(super) struct ExpectedSamApplication {
    /// The application the operand is checked against. A fixed slot is its type; an open slot is
    /// the classifier's own formal, which constrains nothing the operand produces.
    pub application: Ty,
    /// Per slot: `None` when the expected type fixes it, or the bound of the `out` or star
    /// projection that leaves it open.
    pub open: Vec<Option<Ty>>,
    /// The operand is a lambda, whose body the caller checks again against the completed result.
    pub rechecked_lambda: bool,
}

impl ExpectedSamApplication {
    pub(super) fn has_open_slots(&self) -> bool {
        self.open.iter().any(Option::is_some)
    }

    pub(super) fn into_target(self) -> FixedSamTarget {
        if self.has_open_slots() {
            FixedSamTarget::Partial(self)
        } else {
            FixedSamTarget::Expected(self.application)
        }
    }
}

/// Written type arguments fix the constructed type. An empty argument list leaves it to inference.
pub(super) fn explicit_sam_application(present: bool, target: Ty) -> Option<FixedSamTarget> {
    present.then_some(FixedSamTarget::Explicit(target))
}

/// The application an enclosing expected type fixes for a SAM constructor call.
///
/// A constructor's type arguments are types, never projections. An expected `I<in X>` bounds the
/// constructor's argument from below by `X`, and kotlinc fixes it to that `X`:
/// `sortWith(Comparator { a, b -> … })` constructs `Comparator<String>`, whose method the lambda
/// implements directly, not `Comparator<in String>`. An invariant argument is the type. An `out X`
/// or star projection only bounds the argument from above, so the operand decides it
/// (`Source { "s" }` under `Source<out CharSequence>` is a `Source<String>`), while the fixed
/// arguments still type the operand (`Mapper<String, out CharSequence>` gives `it` its `String`).
pub(super) fn expected_sam_application(
    source: &dyn SymbolSource,
    expected: Ty,
) -> ExpectedSamApplication {
    let TyKind::Obj(internal, arguments) = expected.kind() else {
        return ExpectedSamApplication {
            application: expected,
            open: Vec::new(),
            rechecked_lambda: false,
        };
    };
    if !arguments
        .iter()
        .any(|argument| argument.projection_inner().is_some())
    {
        return ExpectedSamApplication {
            application: expected,
            open: vec![None; arguments.len()],
            rechecked_lambda: false,
        };
    }
    // An open slot is the classifier's own formal, as an unapplied constructor sees it, so the
    // operand's result is its own type rather than the slot's bound.
    let classifier = source.classifier(internal);
    let open_formal = |index: usize, fallback: Ty| {
        classifier
            .as_ref()
            .and_then(|classifier| {
                let name = classifier.type_params.get(index)?;
                let bound = classifier
                    .type_param_bounds
                    .get(index)
                    .and_then(|bounds| bounds.first())
                    .copied()
                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
                Some(Ty::ty_param(name, bound))
            })
            .unwrap_or(fallback)
    };
    let (checked, open): (Vec<_>, Vec<_>) = arguments
        .iter()
        .enumerate()
        .map(|(index, &argument)| match argument.kind() {
            TyKind::InProjection(bound) => (bound, None),
            TyKind::OutProjection(bound) | TyKind::StarProjection(bound) => {
                (open_formal(index, bound), Some(bound))
            }
            _ => (argument, None),
        })
        .unzip();
    ExpectedSamApplication {
        application: Ty::obj_args_name(internal, &checked),
        open,
        rechecked_lambda: false,
    }
}

/// Complete an expected application from the operand. Each open slot takes the argument the
/// operand implies; one it leaves at `Nothing` takes its projection's bound instead, as kotlinc
/// fixes a variable with only a `Nothing` lower constraint to its upper one (`{ _, _ -> null }`
/// under `Remap<…, out String?>` implements `Remap<…, String?>`).
fn complete_expected_application(
    source: &dyn SymbolSource,
    signature: SamSignature,
    expected: ExpectedSamApplication,
    actual: Ty,
) -> Option<SelectedSamConstructor> {
    let inferred = open_sam_signature(source, &signature)
        .and_then(|open| infer_application(source, open, actual, None));
    let fixed = expected.application.type_args();
    let arguments = expected
        .open
        .iter()
        .enumerate()
        .map(|(index, open)| match open {
            None => fixed[index],
            Some(bound) => inferred
                .as_ref()
                .and_then(|selected| selected.result.type_args().get(index).copied())
                .filter(|argument| {
                    // `null` is the nullable `Nothing`: a lower constraint that fixes nothing.
                    *argument != Ty::Null
                        && argument.non_null() != Ty::Nothing
                        && !argument.mentions_error()
                        && crate::assignable::is_assignable(
                            &crate::assignable::TyCtx::new(),
                            &crate::symbol_resolver::SourceOracle(source),
                            *argument,
                            *bound,
                        )
                })
                .unwrap_or(*bound),
        })
        .collect::<Vec<_>>();
    let result = Ty::obj_args_name(signature.internal, &arguments);
    let applied = crate::symbol_resolver::semantic_sam_signature(source, result)?;
    // A lambda's result was checked against an open slot's declared bound. The caller checks its
    // body again against the completed result, so only its inputs are validated here.
    let actual = match actual.non_null().kind() {
        TyKind::Fun(function) if expected.rechecked_lambda => {
            function.with_components(function.params.to_vec(), applied.ret)
        }
        _ => actual,
    };
    validate_fixed_application(source, applied, result, actual)
}

/// The function shape a SAM constructor's argument is expected to have.
///
/// The enclosing call's parameter is this constructor's expected type, delivered as the function
/// shape of the interface it expects (`Comparator<in String>` as `(String, String) -> Int`). The
/// classifier's formals the written arguments leave open are completed from it by the selection the
/// body check applies to the operand, so the lambda is entered with those types, not the formals
/// themselves.
pub(crate) fn sam_argument_shape(
    source: &dyn SymbolSource,
    sam: &SamSignature,
    expected: Option<Ty>,
) -> Ty {
    let shape = function_shape(sam);
    match expected {
        Some(contextual)
            if shape.mentions_ty_param() && matches!(contextual.kind(), TyKind::Fun(_)) =>
        {
            select_sam_constructor(source, sam.clone(), None, contextual)
                .map_or(shape, |selected| function_shape(&selected.signature))
        }
        _ => shape,
    }
}

fn function_shape(signature: &SamSignature) -> Ty {
    Ty::fun_with_shape(
        signature.params.clone(),
        signature.ret,
        signature.context_count,
        signature.has_receiver,
        signature.suspend,
    )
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
                let open = open_sam_signature(source, &signature)?;
                infer_application(source, open, actual, None)
            })
        }
        Some(FixedSamTarget::Partial(expected)) => {
            complete_expected_application(source, signature, expected, actual)
        }
        Some(FixedSamTarget::Alias(alias)) => {
            let signature =
                crate::symbol_resolver::semantic_sam_signature(source, alias.application)?;
            let signature = signature.for_constructor_application(false);
            infer_application(source, signature, actual, Some(&alias))
        }
        None => infer_application(source, signature, actual, None),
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
        sam_parameter_views(source, &signature, result)
            .into_iter()
            .map(|view| view.check)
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

/// How one SAM parameter is checked, and how that parameter is rendered when the check fails.
///
/// `check` is the type the operand must accept. `diagnostic` is the type named in the diagnostic.
/// They differ when a nullable type argument is still flexible: `String?` applied to `T` accepts
/// `String`, and the diagnostic still says `String?`.
pub(super) struct SamParameterView {
    pub(super) check: Ty,
    pub(super) diagnostic: Ty,
}

/// The SAM parameters of `application`, paired with the method's open declaration.
///
/// Flexibility belongs to the declared parameter. A Java type parameter (`T` or `T!` on the open
/// method) stays flexible after substitution, so `String?` applied to `T` still accepts `String`.
/// A parameter the method itself declares, including `@Nullable String` that happens to equal that
/// argument, keeps the nullability the provider recorded. Kotlin fun interfaces are not flexible.
pub(super) fn sam_parameter_views(
    source: &dyn SymbolSource,
    signature: &SamSignature,
    application: Ty,
) -> Vec<SamParameterView> {
    let open = open_sam_signature(source, signature);
    signature
        .params
        .iter()
        .enumerate()
        .map(|(index, &parameter)| {
            let declared = open
                .as_ref()
                .and_then(|open| open.params.get(index).copied())
                .unwrap_or(parameter);
            sam_parameter_view(signature, application, declared, parameter)
        })
        .collect()
}

fn sam_parameter_view(
    signature: &SamSignature,
    application: Ty,
    declared: Ty,
    parameter: Ty,
) -> SamParameterView {
    let argument = (!signature.kotlin_interface)
        .then_some(declared)
        .and_then(java_type_parameter_name)
        .and_then(|name| application_argument(signature, application, name));
    let Some(argument) = argument else {
        return SamParameterView {
            check: parameter,
            diagnostic: parameter,
        };
    };
    // A nullable argument is still flexible for the check (`String` fits `T = String?`) and is
    // rendered as that argument. A non-null argument is the platform type (`Int!`). The specialized
    // parameter may be an enhanced flexible type, which spells as `Int`; re-wrapping that spelling
    // stays `Int`, so the mismatch is named from the plain platform type.
    let diagnostic = if argument.is_nullable() {
        argument
    } else {
        Ty::platform_nullable(parameter.non_null())
    };
    SamParameterView {
        check: Ty::platform_nullable(parameter),
        diagnostic,
    }
}

/// The type parameter an open Java method parameter is, when the parameter is that occurrence
/// (`T` or platform `T!`) and not a type that merely mentions it.
fn java_type_parameter_name(declared: Ty) -> Option<&'static str> {
    match declared.kind() {
        TyKind::TyParam(name, _) => Some(name.as_str()),
        TyKind::PlatformNullable(inner) => inner.ty_param_name(),
        _ => None,
    }
}

fn application_argument(signature: &SamSignature, application: Ty, name: &str) -> Option<Ty> {
    let index = signature
        .type_parameters
        .iter()
        .position(|parameter| parameter.name == name)?;
    application.type_args().get(index).copied()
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

/// The application of a constructor whose lambda body waits for the enclosing call: nothing has
/// fixed the interface's formals, so they stay open for that call's parameter to solve, as the
/// formals of any generic constructor call do. Completing them to their bounds here would fix
/// `P<Any?>` before the enclosing call could relate them to its own variables.
pub(super) fn postponed_application(
    source: &dyn SymbolSource,
    signature: &SamSignature,
) -> Option<SelectedSamConstructor> {
    let classifier = source.classifier(signature.internal)?;
    if classifier.type_params.is_empty() {
        return None;
    }
    let arguments = classifier
        .type_params
        .iter()
        .enumerate()
        .map(|(index, formal)| {
            let bound = classifier
                .type_param_bounds
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
            Ty::ty_param(
                crate::types::nested_result_type_variable(crate::types::intern(formal)),
                bound,
            )
        })
        .collect::<Vec<_>>();
    Some(SelectedSamConstructor {
        result: Ty::obj_args_name(signature.internal, &arguments),
        signature: signature.clone(),
    })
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
    // A `typealias` call infers the alias formals it leaves open, wherever the alias places them
    // in the interface's arguments.
    alias: Option<&SamAliasApplication>,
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
    let (formals, formal_bounds, variances) = match alias {
        // An alias formal declares no bound and no variance. Where the alias hands it straight to
        // the interface, it can take the bounds of the parameter it stands for.
        Some(alias) => (
            alias.open.clone(),
            if alias.bounded {
                alias.open_formal_bounds(&classifier.type_param_bounds)
            } else {
                Vec::new()
            },
            Vec::new(),
        ),
        None => (
            crate::types::TyParamName::all(&classifier.type_params),
            classifier.type_param_bounds.clone(),
            classifier.type_param_variances.clone(),
        ),
    };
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
        bindings.entry(*formal).or_insert_with(|| {
            unconstrained_argument(
                variances.get(index).copied().unwrap_or_default(),
                formal_bounds
                    .get(index)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
            )
        });
    }
    let generic = GenericSig {
        formals: formals.clone(),
        formal_bounds,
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
    if let Some(alias) = alias {
        let result = crate::types::ty_subst_formals(alias.application, &alias.open, &bindings);
        return Some(SelectedSamConstructor { result, signature });
    }
    let arguments = formals
        .iter()
        .map(|formal| bindings.get(formal).copied())
        .collect::<Option<Vec<_>>>()?;
    Some(SelectedSamConstructor {
        result: Ty::obj_args_name(signature.internal, &arguments),
        signature,
    })
}

/// The type a SAM constructor call constructs, from its operand and the arguments the call spells:
/// written ones, or the expansion of the `typealias` it names.
pub(super) fn sam_construction_type(
    source: &dyn SymbolSource,
    internal: crate::types::TypeName,
    actual: Ty,
    type_arguments: &[Ty],
    alias: Option<SamAliasApplication>,
) -> Option<Ty> {
    let type_arguments = match &alias {
        None => type_arguments,
        Some(alias) if alias.open.is_empty() => alias.application.type_args(),
        Some(_) => &[],
    };
    let classifier = source.classifier(internal)?;
    if !type_arguments.is_empty() && type_arguments.len() != classifier.type_params.len() {
        return None;
    }
    let open_alias = alias.clone().filter(|alias| !alias.open.is_empty());
    let target = open_alias.as_ref().map_or_else(
        || Ty::obj_args_name(internal, type_arguments),
        |alias| alias.application,
    );
    let signature = crate::symbol_resolver::semantic_sam_signature(source, target)?;
    let fixed = open_alias
        .map(FixedSamTarget::Alias)
        .or_else(|| explicit_sam_application(!type_arguments.is_empty(), target));
    let signature = signature.for_constructor_application(!type_arguments.is_empty());
    select_sam_constructor(source, signature, fixed, actual).map(|selected| selected.result)
}
