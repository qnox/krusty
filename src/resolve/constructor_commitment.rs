//! Selected-constructor commitment and its origin-neutral declaration contract.

use crate::ast::ExprId;
use crate::libraries::{GenericSig, LibraryMember, LibraryType};
use crate::symbol_resolver::GSigBinds;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

use super::{
    Checker, ClassSig, CtorDefaultValue, ResolvedContextArgument, SelectedArgumentBinding,
};

/// The declaration-owned generic shape shared by every selected constructor origin. Selection
/// normalizes source and provider declarations here; later publication consumes this record without
/// inspecting a constructor realization or querying a symbol provider again.
#[derive(Clone, Debug)]
pub(super) struct ConstructorDeclarationShape {
    pub(super) formals: Vec<crate::types::TyParamName>,
    pub(super) bounds: Vec<Ty>,
    pub(super) parameters: Vec<Ty>,
}

impl ConstructorDeclarationShape {
    pub(super) fn source(class: &ClassSig, parameters: Vec<Ty>) -> Self {
        Self {
            formals: crate::types::TyParamName::all(class.type_params()),
            bounds: class.type_param_bounds().clone(),
            parameters,
        }
    }

    pub(super) fn provider(classifier: &LibraryType, member: &LibraryMember) -> Self {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        Self {
            formals: crate::types::TyParamName::all(classifier.type_params()),
            bounds: classifier
                .type_param_bounds()
                .iter()
                .map(|bounds| bounds.first().copied().unwrap_or(any))
                .collect(),
            parameters: member.constructor_declaration_params().to_vec(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum ResolvedConstructor {
    Source {
        owner: TypeName,
        stable_declaration: Option<crate::fir::DeclarationId>,
        /// Explicit enclosing instance for `outer.Inner(...)`; implicit enclosing instances remain
        /// in the checker's ordinary implicit-receiver selection table.
        outer: Option<ExprId>,
        primary: bool,
        /// Already-selected implicit values for the constructor's leading context parameters.
        context_args: Vec<ResolvedContextArgument>,
        /// Declaration-owned parameter shapes before classifier type-argument substitution.
        /// Value enhancement consumes these with `argument_bindings`; it never reconstructs the
        /// constructor mapping from source syntax.
        declaration_params: Vec<Ty>,
        params: Vec<Ty>,
        argument_slots: Vec<usize>,
        /// Exact written-argument mapping selected by the frontend, including whether an argument
        /// is one expanded vararg element or the complete vararg array.
        argument_bindings: Vec<SelectedArgumentBinding>,
        argument_types: Vec<Ty>,
        omitted: Vec<usize>,
        vararg: Option<usize>,
        default_masks: Vec<i32>,
    },
    Plain {
        owner: TypeName,
        outer: Option<ExprId>,
        member: LibraryMember,
        /// Present only for a selected annotation-class constructor. This declaration-owned shape
        /// must cross into checked FIR because common lowering cannot query the symbol provider.
        annotation: Option<ResolvedAnnotationConstruction>,
        context_args: Vec<ResolvedContextArgument>,
        args: Vec<ExprId>,
    },
    PlainSlots {
        owner: TypeName,
        outer: Option<ExprId>,
        member: LibraryMember,
        annotation: Option<ResolvedAnnotationConstruction>,
        context_args: Vec<ResolvedContextArgument>,
        argument_slots: Vec<usize>,
        omitted: Vec<usize>,
    },
    Synthetic {
        owner: TypeName,
        outer: Option<ExprId>,
        ctor: crate::symbol_resolver::SyntheticCtorCall,
        annotation: Option<ResolvedAnnotationConstruction>,
        context_args: Vec<ResolvedContextArgument>,
        argument_slots: Vec<usize>,
        omitted: Vec<usize>,
        args: Vec<ExprId>,
    },
}

impl ResolvedConstructor {
    pub(crate) fn owner(&self) -> TypeName {
        match self {
            Self::Source { owner, .. }
            | Self::Plain { owner, .. }
            | Self::PlainSlots { owner, .. }
            | Self::Synthetic { owner, .. } => *owner,
        }
    }

    pub(super) fn bind_outer(&mut self, expression: ExprId) {
        match self {
            Self::Source { outer, .. }
            | Self::Plain { outer, .. }
            | Self::PlainSlots { outer, .. }
            | Self::Synthetic { outer, .. } => *outer = Some(expression),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ResolvedAnnotationConstruction {
    /// Annotation members in declaration/constructor order. Providers normalize Kotlin and Java
    /// declarations into this same semantic shape before constructor selection.
    pub members: Vec<(String, Ty)>,
    /// File-independent declaration defaults, parallel to `members`. These are declaration values,
    /// not evaluated call operands; checked FIR converts them into its compact retained form.
    pub defaults: Vec<Option<CtorDefaultValue>>,
}

/// Positive source commitment for the hidden operands of one selected local constructor.
#[derive(Clone, Debug)]
pub enum ConstructorCapturePlan {
    /// A call to this same local classifier reads its own finalized capture environment.
    OwnStorage(TypeName),
    Selected(Box<[ConstructorCaptureProjection]>),
}

#[derive(Clone, Debug)]
pub struct ConstructorCaptureProjection {
    pub(crate) required: crate::fir::ClassCaptureIdentity,
    pub(crate) source: ConstructorCaptureSource,
}

#[derive(Clone, Debug)]
pub(crate) enum ConstructorCaptureSource {
    /// A selected value or receiver beyond a class boundary crosses its exact checked capture.
    Captured,
    ClassStorage(super::ClassStorageSource),
    /// The resolver selected this exact same-named binding in its lexical namespace.
    Lexical {
        name: String,
        shadow_depth: u32,
        delegated: bool,
    },
    Receiver(super::ImplicitReceiverSelection),
}

/// Complete the argument-owned bindings of a dependency constructor before its expected result is
/// considered. Contravariant-only variables take their tightest recorded upper; a still-open class
/// variable may then be fixed through the constructed classifier's applied result supertype.
pub(super) fn initial_provider_bindings(
    source: &dyn SymbolSource,
    owner: TypeName,
    classifier: &LibraryType,
    expected: Option<Ty>,
    inferred: &GSigBinds,
    upper_only: &crate::fx_hash::HashSet<String>,
    tightest_upper: &GSigBinds,
) -> GSigBinds {
    let mut bindings = inferred.clone();
    for formal in upper_only {
        let binding = tightest_upper
            .get(formal.as_str())
            .copied()
            .unwrap_or(Ty::Nothing);
        bindings
            .entry(crate::types::TyParamName::new(formal))
            .or_insert(binding);
    }
    crate::symbol_resolver::seed_unbound_constructor_result_from_symbols(
        source,
        owner,
        classifier.type_params(),
        classifier.type_param_bounds(),
        expected,
        &mut bindings,
    );
    bindings
}

/// Extract constructor type parameters that are bounded only from above by `expected` and
/// evidenced solely by postponed lambda results, leaving their expected types as upper bounds.
pub(super) fn bounded_provider_constructor_upper_bounds(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    expected: Option<Ty>,
    explicit_bindings: &GSigBinds,
    inferred: &GSigBinds,
    upper_only: &crate::fx_hash::HashSet<String>,
    bindings: &mut GSigBinds,
) -> GSigBinds {
    let mut bounded_upper = GSigBinds::default();
    let Some(expected) = expected.filter(|expected| *expected != Ty::Error) else {
        return bounded_upper;
    };
    for formal in crate::symbol_resolver::lambda_result_formals_of(
        source,
        crate::symbol_resolver::LambdaResultShape {
            formals: &signature.formals,
            receiver: signature.receiver,
            params: &signature.params,
            ret: signature.ret,
        },
        expected,
    ) {
        if !explicit_bindings.contains_key(formal.as_str())
            && !inferred.contains_key(formal.as_str())
            && !upper_only.contains(formal.as_str())
        {
            if let Some(upper) = bindings.remove(formal.as_str()) {
                bounded_upper.insert(formal, upper);
            }
        }
    }
    bounded_upper
}

/// Inputs to check bounded lambda arguments and finalize provider constructor type bindings.
pub(super) struct BoundedProviderConstructorContext<'a> {
    pub(super) call: ExprId,
    pub(super) internal: TypeName,
    pub(super) classifier: &'a LibraryType,
    pub(super) signature: &'a GenericSig,
    pub(super) call_sig: &'a crate::libraries::CallSig,
    pub(super) args: &'a [ExprId],
    pub(super) explicit_type_arguments: &'a [Ty],
    pub(super) non_lambda_actuals: &'a [(usize, usize, Ty, bool)],
    pub(super) bounded_upper: GSigBinds,
}

/// The already-checked selection evidence needed to reconsider nullable root bindings at the
/// constructor commitment boundary. Keeping these inputs together prevents that constructor-only
/// exception from becoming another generic-inference path.
pub(super) struct ExpectedConstructorBindingInputs<'a> {
    pub(super) source: &'a dyn SymbolSource,
    pub(super) signature: &'a GenericSig,
    pub(super) expected: Ty,
    pub(super) expected_bindings: &'a GSigBinds,
    pub(super) nullable_flexible_roots: &'a crate::fx_hash::HashSet<String>,
    pub(super) explicit_type_arguments: &'a [Ty],
    pub(super) actuals: &'a [(usize, usize, Ty, bool)],
    pub(super) vararg_index: Option<usize>,
}

impl Checker<'_> {
    /// Replace a provisional nullable binding only when an invariant expected constructor result
    /// owns that class variable and every written argument still fits the resulting Java flexible
    /// slot. Ordinary generic calls keep their nullable-root inference; this exception belongs to
    /// the declaration-owned result equality of a constructor.
    pub(super) fn retain_expected_flexible_constructor_bindings(
        &self,
        inputs: ExpectedConstructorBindingInputs<'_>,
        bindings: &mut GSigBinds,
    ) {
        let ExpectedConstructorBindingInputs {
            source,
            signature,
            expected,
            expected_bindings,
            nullable_flexible_roots,
            explicit_type_arguments,
            actuals,
            vararg_index,
        } = inputs;
        for formal in crate::symbol_resolver::expected_result_equality_formals(
            source,
            signature,
            expected,
            expected_bindings,
        ) {
            let Some(index) = signature
                .formals
                .iter()
                .position(|candidate| *candidate == formal)
            else {
                continue;
            };
            if !nullable_flexible_roots.contains(formal.as_str())
                || explicit_type_arguments
                    .get(index)
                    .is_some_and(|argument| *argument != Ty::Error)
            {
                continue;
            }
            let Some(&fixed) = expected_bindings.get(formal.as_str()) else {
                continue;
            };
            let mut trial = bindings.clone();
            trial.insert(crate::types::TyParamName::new(&formal), fixed);
            if !crate::symbol_resolver::generic_bindings_satisfy_bounds(
                signature,
                &trial,
                |actual, bound| self.generic_bound_admits(actual, bound),
            ) {
                continue;
            }
            let arguments_fit = actuals
                .iter()
                .all(|&(_, parameter_index, actual, whole_array)| {
                    let mut parameter = crate::symbol_resolver::ty_subst_keep_unbound(
                        signature.params[parameter_index],
                        &trial,
                    );
                    if vararg_index == Some(parameter_index) && !whole_array {
                        parameter = parameter.array_read_elem().unwrap_or(parameter);
                    }
                    self.receiver_is_assignable(actual, parameter)
                });
            if arguments_fit {
                *bindings = trial;
            }
        }
    }

    pub(super) fn discard_constructor_commitment(&mut self, call: ExprId) {
        self.resolved_constructors.remove(&call);
        if matches!(
            self.expr_lowers.get(&call),
            Some(super::ExprLowering::ConstructorCaptures(_))
        ) {
            self.expr_lowers.remove(&call);
        }
        self.discard_constructor_declaration_shape(call);
    }

    /// Commit the one semantic target and normalized declaration shape of a construction call.
    /// Rechecking during inference may have left an earlier callable probe for the same expression;
    /// that probe is not an alternative target and must not cross the checked boundary.
    pub(super) fn commit_constructor(
        &mut self,
        scope: &super::CheckerScope<'_>,
        call: ExprId,
        target: ResolvedConstructor,
        declaration: ConstructorDeclarationShape,
    ) {
        self.resolved_calls.remove(&call);
        if matches!(
            self.expr_lowers.get(&call),
            Some(super::ExprLowering::ConstructorCaptures(_))
        ) {
            self.expr_lowers.remove(&call);
        }
        if let Some(plan) = self.selected_constructor_capture_plan(scope, target.owner()) {
            self.expr_lowers.insert(
                call,
                super::ExprLowering::ConstructorCaptures(Box::new(plan)),
            );
        }
        self.record_constructor_declaration_shape(call, declaration);
        self.resolved_constructors.insert(call, target);
    }

    /// Constrain a source classifier's own type parameters from an expected application of any
    /// semantic supertype. The hierarchy is already normalized in the stable class model, so this
    /// is the same inference operation for a direct expected `Box<T>` and an expected `Base<T>`
    /// reached through one or more declared supertypes.
    pub(super) fn constrain_source_constructor_result(
        &self,
        class: &ClassSig,
        expected: Option<Ty>,
        bindings: &mut GSigBinds,
    ) {
        let Some(classifier) = self.resolved_type_name(class.internal_name()) else {
            return;
        };
        self.constrain_provider_constructor_result(
            class.internal_name(),
            &classifier,
            expected,
            bindings,
        );
    }

    /// Constrain a classifier's own parameters from an expected application of any of its
    /// semantic supertypes. The operation is provider-neutral and therefore remains available after
    /// the temporary Pass-1 graph has been destroyed.
    pub(super) fn constrain_provider_constructor_result(
        &self,
        owner: TypeName,
        classifier: &LibraryType,
        expected: Option<Ty>,
        bindings: &mut GSigBinds,
    ) {
        fn collect_exact_expected_bindings(declared: Ty, expected: Ty, bindings: &mut GSigBinds) {
            // A use-site projection is a directional bound, not an equality. Constructor value
            // arguments remain free to infer a more precise classifier argument beneath it.
            if matches!(
                expected.kind(),
                crate::types::TyKind::InProjection(_)
                    | crate::types::TyKind::OutProjection(_)
                    | crate::types::TyKind::StarProjection(_)
            ) || matches!(
                declared.kind(),
                crate::types::TyKind::InProjection(_)
                    | crate::types::TyKind::OutProjection(_)
                    | crate::types::TyKind::StarProjection(_)
            ) {
                return;
            }
            match declared.kind() {
                crate::types::TyKind::TyParam(name, _) | crate::types::TyKind::Var(name, _) => {
                    bindings
                        .entry(crate::types::TyParamName::new(&name))
                        .or_insert(expected);
                }
                crate::types::TyKind::Nullable(inner)
                | crate::types::TyKind::PlatformNullable(inner)
                | crate::types::TyKind::MutabilityFlexible(inner) => {
                    collect_exact_expected_bindings(inner, expected.non_null(), bindings);
                }
                crate::types::TyKind::Obj(owner, arguments) => {
                    let crate::types::TyKind::Obj(expected_owner, expected_arguments) =
                        expected.non_null().kind()
                    else {
                        return;
                    };
                    if owner != expected_owner {
                        return;
                    }
                    for (&declared, &expected) in arguments.iter().zip(expected_arguments) {
                        collect_exact_expected_bindings(declared, expected, bindings);
                    }
                }
                crate::types::TyKind::Fun(declared) => {
                    let crate::types::TyKind::Fun(expected) = expected.non_null().kind() else {
                        return;
                    };
                    if declared.params.len() != expected.params.len() {
                        return;
                    }
                    for (&declared, &expected) in declared.params.iter().zip(&expected.params) {
                        collect_exact_expected_bindings(declared, expected, bindings);
                    }
                    collect_exact_expected_bindings(declared.ret, expected.ret, bindings);
                }
                _ => {}
            }
        }

        let Some(expected) = expected
            .filter(|expected| *expected != Ty::Error)
            .map(Ty::non_null)
        else {
            return;
        };
        let Some(expected_owner) = expected.obj_internal() else {
            return;
        };
        let symbolic_arguments = classifier
            .type_params()
            .iter()
            .enumerate()
            .map(|(index, name)| {
                Ty::ty_param(
                    name,
                    classifier
                        .type_param_bounds()
                        .get(index)
                        .and_then(|bounds| bounds.first())
                        .copied()
                        .filter(|bound| *bound != Ty::Error)
                        .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any"))),
                )
            })
            .collect::<Vec<_>>();
        let symbolic = Ty::obj_args_name(owner, &symbolic_arguments);
        let source = self.fed_source();
        let applied = crate::symbol_resolver::applied_hierarchy(&source, symbolic)
            .into_iter()
            .find_map(|(candidate, applied, _)| (candidate == expected_owner).then_some(applied));
        let Some(applied) = applied else {
            return;
        };
        collect_exact_expected_bindings(applied, expected, bindings);
        bindings.retain(|name, ty| {
            classifier.type_params().iter().any(|formal| formal == name) && *ty != Ty::Error
        });
    }

    /// Formals of a source constructor bounded only from above by `expected` and evidenced solely
    /// by lambda argument results.
    pub(super) fn bounded_source_constructor_lambda_formals(
        &self,
        class: &ClassSig,
        parameters: &[Ty],
        expected: Option<Ty>,
        explicitly_bound: &[bool],
    ) -> crate::fx_hash::HashSet<crate::types::TyParamName> {
        let Some(expected) = expected.filter(|expected| *expected != Ty::Error) else {
            return crate::fx_hash::HashSet::default();
        };
        let Some(classifier) = self.resolved_type_name(class.internal_name()) else {
            return crate::fx_hash::HashSet::default();
        };
        let symbolic_arguments = classifier
            .type_params()
            .iter()
            .enumerate()
            .map(|(index, name)| {
                Ty::ty_param(
                    name,
                    classifier
                        .type_param_bounds()
                        .get(index)
                        .and_then(|bounds| bounds.first())
                        .copied()
                        .filter(|bound| *bound != Ty::Error)
                        .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any"))),
                )
            })
            .collect::<Vec<_>>();
        let symbolic = Ty::obj_args_name(class.internal_name(), &symbolic_arguments);
        let formals = crate::types::TyParamName::all(class.type_params());
        let source = self.fed_source();
        let mut bounded = crate::symbol_resolver::lambda_result_formals_of(
            &source,
            crate::symbol_resolver::LambdaResultShape {
                formals: &formals,
                receiver: None,
                params: parameters,
                ret: symbolic,
            },
            expected,
        );
        bounded.retain(|formal| {
            class
                .type_params()
                .iter()
                .position(|name| name == formal.as_str())
                .is_some_and(|index| !explicitly_bound.get(index).copied().unwrap_or(false))
        });
        bounded
    }

    /// Check bounded lambda arguments for a selected provider constructor under its upper-bound
    /// expectation, solve the bounded formals from those lambda results (promoting null-only bounds
    /// through `apply_expected_result_upper_bounds`), and update `member`, `bindings`, and `selected`.
    pub(super) fn resolve_bounded_provider_constructor_lambdas(
        &mut self,
        scope: &super::CheckerScope<'_>,
        member: &mut LibraryMember,
        bindings: &mut GSigBinds,
        selected: &mut super::ResolvedCtorDelegation,
        context: BoundedProviderConstructorContext<'_>,
    ) {
        let BoundedProviderConstructorContext {
            call,
            internal,
            classifier,
            signature,
            call_sig,
            args,
            explicit_type_arguments,
            non_lambda_actuals,
            bounded_upper,
        } = context;
        if bounded_upper.is_empty() {
            return;
        }
        let arg_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let mut seeded = bindings.clone();
        for (&formal, &upper) in &bounded_upper {
            seeded.entry(formal).or_insert(upper);
        }
        let bounded_names = bounded_upper.keys().cloned().collect::<Vec<_>>();
        let label = super::lambda_returns::call_implicit_lambda_label(self.file, call);
        let mut all_actuals = non_lambda_actuals.to_vec();
        for (source_index, (&argument, &parameter)) in
            args.iter().zip(&selected.argument_slots).enumerate()
        {
            if !matches!(self.file.expr(argument), crate::ast::Expr::Lambda { .. }) {
                continue;
            }
            let whole_array = self.file.is_spread_arg(argument)
                || (call_sig.vararg_index == Some(parameter)
                    && arg_names
                        .and_then(|names| names.get(source_index))
                        .is_some_and(Option::is_some));
            let mut symbolic = signature.params[parameter];
            if call_sig.vararg_index == Some(parameter) && !whole_array {
                symbolic = symbolic.array_read_elem().unwrap_or(symbolic);
            }
            let mentions_bounded = matches!(
                symbolic.non_null().kind(),
                crate::types::TyKind::Fun(function)
                    if crate::types::ty_mentions_param(function.ret, &bounded_names)
            );
            if !mentions_bounded {
                continue;
            }
            let substituted = {
                let source = self.fed_source();
                crate::symbol_resolver::instantiate_slot(
                    &source,
                    Some(signature),
                    symbolic,
                    &seeded,
                    crate::symbol_resolver::TypePosition::In,
                    crate::symbol_resolver::UnboundSpecialization::Preserve,
                )
            };
            let crate::types::TyKind::Fun(fn_sig) = substituted.non_null().kind() else {
                continue;
            };
            let checked = self.check_lambda_with_bounded_function_type_and_params_labeled(
                scope,
                argument,
                fn_sig,
                &fn_sig.params,
                fn_sig.has_receiver,
                label,
            );
            all_actuals.push((source_index, parameter, checked, whole_array));
        }
        let source = self.fed_source();
        let constraints = crate::symbol_resolver::CallSiteVariables::solve(
            signature,
            self.call_site(call),
            |signature| {
                crate::symbol_resolver::infer_generic_call_constraints_with_argument_ordinals(
                    &source,
                    signature,
                    all_actuals,
                    call_sig.vararg_index,
                )
            },
        );
        let mut solved = bindings.clone();
        for (formal, ty) in constraints.bindings {
            if !ty.mentions_error() && !ty.mentions_pending() {
                solved.entry(formal).or_insert(ty);
            }
        }
        crate::symbol_resolver::apply_expected_result_upper_bounds(
            &signature.formals,
            |index| {
                explicit_type_arguments
                    .get(index)
                    .is_some_and(|arg| !arg.mentions_error() && !arg.mentions_pending())
            },
            &mut solved,
            &bounded_upper,
            |actual, bound| self.receiver_is_assignable(actual, bound),
        );
        for formal in bounded_upper.keys() {
            if let Some(&ty) = solved
                .get(formal.as_str())
                .filter(|ty| !ty.mentions_error() && !ty.mentions_pending())
            {
                bindings.insert(*formal, ty);
            }
        }
        let result_arguments = crate::symbol_resolver::completed_constructor_result_arguments(
            internal,
            classifier.type_params(),
            classifier.type_param_bounds(),
            bindings,
        );
        member.ret = Ty::obj_args_name(internal, &result_arguments);
        member.params = signature
            .params
            .iter()
            .map(|parameter| {
                crate::symbol_resolver::instantiate_slot(
                    &source,
                    Some(signature),
                    *parameter,
                    bindings,
                    crate::symbol_resolver::TypePosition::In,
                    crate::symbol_resolver::UnboundSpecialization::Preserve,
                )
            })
            .collect();
        for (source_index, (&parameter, argument_ty)) in selected
            .argument_slots
            .iter()
            .zip(selected.argument_types.iter_mut())
            .enumerate()
        {
            let whole_array = args
                .get(source_index)
                .is_some_and(|&arg| self.file.is_spread_arg(arg))
                || (call_sig.vararg_index == Some(parameter)
                    && arg_names
                        .and_then(|names| names.get(source_index))
                        .is_some_and(Option::is_some));
            let mut substituted = member.params[parameter];
            if call_sig.vararg_index == Some(parameter) && !whole_array {
                substituted = substituted.array_read_elem().unwrap_or(substituted);
            }
            *argument_ty = substituted;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::{Expr, ExprId};
    use crate::types::Ty;

    #[test]
    fn bounded_constructor_lambda_solves_from_own_body_and_keeps_expected_upper_bound() {
        let source = "\
interface Res<out T>
interface Holder<T>
interface An { fun name(): String }
class Cat : An { override fun name() = \"c\" }
class Plain<T>(val f: () -> T) : Res<T>
class PlainTwo<T>(val f: () -> T, val g: () -> T) : Res<T>
class Outer {
    class Nested<T>(val f: () -> T) : Res<T>
    class NestedTwo<T>(val f: () -> T, val g: () -> T) : Res<T>
    class Fixed<T>(val f: () -> T) : Holder<T>
}
fun fail(): Nothing = fail()
fun <T> mk(): T = fail()

fun covBare(): Res<An> = Plain { Cat() }
fun covQual(): Res<An> = Outer.Nested { Cat() }
fun invQual(): Holder<An> = Outer.Fixed { Cat() }
fun nullAnyBare(): Res<Any?> = Plain { null }
fun nullAnyQual(): Res<Any?> = Outer.Nested { null }
fun nullStrBare(): Res<String?> = Plain { null }
fun nullStrQual(): Res<String?> = Outer.Nested { null }
fun nothingAnyBare(): Res<Any?> = Plain { fail() }
fun nothingAnyQual(): Res<Any?> = Outer.Nested { fail() }
fun mkStrBare(): Res<String> = Plain { mk() }
fun mkStrQual(): Res<String> = Outer.Nested { mk() }
fun twoNullCatBare(): Res<Any?> = PlainTwo({ null }, { Cat() })
fun twoNullCatQual(): Res<Any?> = Outer.NestedTwo({ null }, { Cat() })
fun longLitBare(): Res<Long> = Plain { 1 }
fun longLitQual(): Res<Long> = Outer.Nested { 1 }
fun byteNullBare(): Res<Byte?> = Plain { 1 }
fun byteNullQual(): Res<Byte?> = Outer.Nested { 1 }
fun explicitBare(): Res<An> = Plain<An> { Cat() }
fun explicitQual(): Res<An> = Outer.Nested<An> { Cat() }
";
        let mut diagnostics = crate::diag::DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let info = info.expect("checked TypeInfo");
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);

        let ctor_arg = |fun_name: &str, ctor_name: &str| {
            let fundecl = file
                .decls
                .iter()
                .find_map(|id| match file.decl(*id) {
                    crate::ast::Decl::Fun(f) if f.name == fun_name => Some(f),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing function {fun_name}"));
            let call = file
                .expr_arena
                .iter()
                .enumerate()
                .find_map(|(index, expr)| match expr {
                    Expr::Call { callee, .. } => {
                        let span = file.expr_spans[index];
                        let matches_callee = match file.expr(*callee) {
                            Expr::Name(name) => name == ctor_name,
                            Expr::Member { name, .. } => name == ctor_name,
                            _ => false,
                        };
                        (span.lo >= fundecl.span.lo && span.hi <= fundecl.span.hi && matches_callee)
                            .then_some(ExprId(index as u32))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing call {ctor_name} in {fun_name}"));
            info.expr_types[call.0 as usize]
                .type_args()
                .first()
                .copied()
                .unwrap_or_else(|| panic!("missing type arg for {fun_name}"))
        };

        let any = Ty::obj("kotlin/Any");
        let cat = Ty::obj("Cat");
        let an = Ty::obj("An");
        assert_eq!(ctor_arg("covBare", "Plain"), cat);
        assert_eq!(ctor_arg("covQual", "Nested"), cat);
        assert_eq!(ctor_arg("invQual", "Fixed"), an);
        assert_eq!(ctor_arg("nullAnyBare", "Plain"), Ty::nullable(any));
        assert_eq!(ctor_arg("nullAnyQual", "Nested"), Ty::nullable(any));
        assert_eq!(ctor_arg("nullStrBare", "Plain"), Ty::nullable(Ty::String));
        assert_eq!(ctor_arg("nullStrQual", "Nested"), Ty::nullable(Ty::String));
        assert_eq!(ctor_arg("nothingAnyBare", "Plain"), Ty::Nothing);
        assert_eq!(ctor_arg("nothingAnyQual", "Nested"), Ty::Nothing);
        assert_eq!(ctor_arg("mkStrBare", "Plain"), Ty::String);
        assert_eq!(ctor_arg("mkStrQual", "Nested"), Ty::String);
        assert_eq!(ctor_arg("twoNullCatBare", "PlainTwo"), Ty::nullable(cat));
        assert_eq!(ctor_arg("twoNullCatQual", "NestedTwo"), Ty::nullable(cat));
        assert_eq!(ctor_arg("longLitBare", "Plain"), Ty::Long);
        assert_eq!(ctor_arg("longLitQual", "Nested"), Ty::Long);
        assert_eq!(ctor_arg("byteNullBare", "Plain"), Ty::Byte);
        assert_eq!(ctor_arg("byteNullQual", "Nested"), Ty::Byte);
        assert_eq!(ctor_arg("explicitBare", "Plain"), an);
        assert_eq!(ctor_arg("explicitQual", "Nested"), an);
    }

    #[test]
    fn non_null_expectation_rejects_null_only_constructor_lambda_result() {
        let source = "\
interface Res<out T>
class Plain<T>(val f: () -> T) : Res<T>
class Outer { class Nested<T>(val f: () -> T) : Res<T> }
fun badBare(): Res<String> = Plain { null }
fun badQual(): Res<String> = Outer.Nested { null }
";
        let mut diagnostics = crate::diag::DiagSink::new();
        crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let actual: Vec<_> = diagnostics
            .diags
            .iter()
            .map(|d| {
                (
                    d.severity,
                    d.message(crate::diag::DiagnosticNames::default())
                        .into_owned(),
                )
            })
            .collect();
        assert_eq!(
            actual,
            vec![
                (
                    crate::diag::Severity::Error,
                    "null cannot be a value of a non-null type 'String'.".to_string()
                ),
                (
                    crate::diag::Severity::Error,
                    "null cannot be a value of a non-null type 'String'.".to_string()
                ),
            ]
        );
    }
}
