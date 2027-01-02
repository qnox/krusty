//! Receiver-bound specialization of declared member signatures.

use super::{
    infer_generic_call_bindings_from_symbols, merge_call_argument_bindings,
    merge_specialized_return, seed_undeclared_return_bindings, seeded_gsig_binds, ty_subst,
    ty_subst_keep_unbound, unify_receiver_from_symbols, CallArgKind, CallSig, GSigBinds,
};
use crate::libraries::{
    FunctionInfo, GenericSig, InlineBodyPlan, InlineCollectionAppend, InlineCollectionCapacity,
    InlineIterationTraversal, LibraryCallable, LibraryMember, PropertyInfo,
};
use crate::symbol_resolver::SemanticPlatform;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};

#[derive(Clone, Copy)]
pub(crate) enum TypePosition {
    In,
    Out,
    Invariant,
}

#[derive(Clone, Copy)]
pub(crate) enum UnboundSpecialization {
    Preserve,
    UseUpperBound,
}

/// Where an occurrence's inline bound comes from, which decides whether a non-null bound proves a
/// written `T & Any`.
#[derive(Clone, Copy)]
enum Occurrences {
    /// Receiver specialization of a member as declared: an occurrence whose bound excludes null
    /// while its projected binding admits null is a written `T & Any`, because a classifier
    /// argument is always within its formal's declared bound.
    Written,
    /// An inferred call slot: its occurrences may carry the declaration-owned formal bound, so a
    /// non-null bound (`T : Any`) says nothing about a written `& Any`.
    Declared,
}

/// How one member-type walk treats unbound formals and non-null occurrences.
#[derive(Clone, Copy)]
struct SlotPolicy {
    unbound: UnboundSpecialization,
    occurrences: Occurrences,
}

impl SlotPolicy {
    const fn written(unbound: UnboundSpecialization) -> Self {
        Self {
            unbound,
            occurrences: Occurrences::Written,
        }
    }

    const fn declared(unbound: UnboundSpecialization) -> Self {
        Self {
            unbound,
            occurrences: Occurrences::Declared,
        }
    }
}

/// A capture that closes the value input itself. Nested function/classifier slots retain their
/// own type-mismatch diagnostics rather than prohibiting the whole source argument.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InputProjection {
    Out,
    Star,
}

#[cfg(test)]
pub(super) fn bind_member_return(
    source: &dyn SymbolSource,
    gsig: &GenericSig,
    receiver: Ty,
    args: &[Ty],
    type_args: &[Ty],
    provider_ret: Ty,
) -> Ty {
    let args = args
        .iter()
        .copied()
        .map(CallArgKind::Typed)
        .collect::<Vec<_>>();
    bind_member_return_from_call_args_tracking(
        source,
        gsig,
        MemberReturnCall {
            receiver,
            arguments: &args,
            type_arguments: type_args,
            vararg_index: None,
            no_infer_params: &[],
            provider_return: provider_ret,
            receiver_applied: false,
        },
    )
    .0
}

/// The type arguments that leave every formal of `member` unbound in its result.
pub(super) fn symbolic_formals(member: &FunctionInfo) -> Vec<Ty> {
    let Some(signature) = member.generic_sig.as_ref() else {
        return Vec::new();
    };
    signature
        .formals
        .iter()
        .enumerate()
        .map(|(index, formal)| {
            let bound = signature
                .formal_bounds
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
            Ty::ty_param(formal, bound)
        })
        .collect()
}

/// The logical result of the member `o` selected on `recv`, with the type variables it bound.
pub(super) fn bound_member_return_tracking(
    lib: &dyn SemanticPlatform,
    source: &dyn SymbolSource,
    o: &FunctionInfo,
    recv: Ty,
    args: &[CallArgKind],
    type_args: &[Ty],
) -> (Ty, GSigBinds) {
    let (ret, bindings) = bind_function_member_return_tracking(source, o, recv, args, type_args);
    let ret = o.ret.apply(
        o.generic_sig
            .as_ref()
            .map_or(ret, |sig| sig.apply_return_policy(lib, ret)),
    );
    (ret, bindings)
}

/// Bind a super-call's selected member to its declared result with symbolic member formals; the
/// checker binds the member's own formals at the call.
pub(super) fn bound_super_member(
    lib: &dyn SemanticPlatform,
    source: &dyn SymbolSource,
    selected: &FunctionInfo,
    recv: Ty,
    args: &[CallArgKind],
) -> LibraryMember {
    let (ret, _) = bound_member_return_tracking(
        lib,
        source,
        selected,
        recv,
        args,
        &symbolic_formals(selected),
    );
    selected.member_with_return(ret)
}

pub(super) fn bind_function_member_return_tracking(
    source: &dyn SymbolSource,
    function: &FunctionInfo,
    receiver: Ty,
    arguments: &[CallArgKind],
    type_arguments: &[Ty],
) -> (Ty, GSigBinds) {
    function.generic_sig.as_ref().map_or_else(
        || (function.callable.ret, GSigBinds::default()),
        |gsig| {
            bind_member_return_from_call_args_tracking(
                source,
                gsig,
                MemberReturnCall {
                    receiver,
                    arguments,
                    type_arguments,
                    vararg_index: function.call_sig.vararg_index,
                    no_infer_params: &function.call_sig.no_infer_params,
                    provider_return: function.callable.ret,
                    receiver_applied: function.source_inputs.is_some(),
                },
            )
        },
    )
}

/// The call that completes one member return: its receiver, value arguments, explicit type
/// arguments, and the erased provider return those arguments specialize.
pub(super) struct MemberReturnCall<'a> {
    pub(super) receiver: Ty,
    pub(super) arguments: &'a [CallArgKind],
    pub(super) type_arguments: &'a [Ty],
    pub(super) vararg_index: Option<usize>,
    /// Declaration parameters that do not contribute argument-inference constraints.
    pub(super) no_infer_params: &'a [bool],
    pub(super) provider_return: Ty,
    pub(super) receiver_applied: bool,
}

pub(super) fn bind_member_return_from_call_args_tracking(
    source: &dyn SymbolSource,
    gsig: &GenericSig,
    call: MemberReturnCall<'_>,
) -> (Ty, GSigBinds) {
    let MemberReturnCall {
        receiver,
        arguments: args,
        type_arguments: type_args,
        vararg_index,
        no_infer_params,
        provider_return: provider_ret,
        receiver_applied,
    } = call;
    let mut binds = seeded_gsig_binds(gsig, type_args);
    if !receiver_applied {
        if let TyKind::Obj(owner, arguments) = receiver.non_null().kind() {
            if let Some(classifier) = source.classifier(owner) {
                for (formal, argument) in classifier.type_params.iter().zip(arguments) {
                    if !gsig.formals.iter().any(|method| method == formal) {
                        binds
                            .entry(crate::types::TyParamName::new(formal))
                            .or_insert(*argument);
                    }
                }
            }
        }
    }
    if let Some(declared_receiver) = gsig.receiver {
        unify_receiver_from_symbols(source, declared_receiver, receiver, &mut binds);
        preserve_receiver_identity_bindings(declared_receiver, receiver, &mut binds);
    } else {
        seed_undeclared_return_bindings(gsig.ret, provider_ret, &gsig.formals, &mut binds);
    }
    let receiver_bindings = binds.clone();
    let inferred = infer_generic_call_bindings_from_symbols(
        source,
        gsig,
        gsig.params.iter().zip(args).enumerate().filter_map(
            |(parameter, (&declared, argument))| {
                (!no_infer_params.get(parameter).copied().unwrap_or(false)
                    && !argument.is_omitted_default()
                    && (!argument.is_expected_type_callable()
                        || argument.result_is_input_constrained()))
                .then_some((
                    parameter,
                    argument.inference_type(source, declared),
                    argument.is_spread(),
                ))
            },
        ),
        vararg_index,
    );
    merge_call_argument_bindings(
        source,
        gsig,
        type_args,
        &receiver_bindings,
        &mut binds,
        inferred,
    );
    crate::trace_compiler!(
        "expected_call",
        "bind member return declared={:?} provider={provider_ret:?} bindings={binds:?}",
        gsig.ret,
    );
    let ret = instantiate_slot(
        source,
        Some(gsig),
        gsig.ret,
        &binds,
        TypePosition::Out,
        UnboundSpecialization::UseUpperBound,
    );
    // A direct METHOD-owned return variable specializes to the inferred argument even when its
    // erased provider return is a non-top upper bound (`<A : Annotation> … : A` physically returns
    // `Annotation`). Owner variables are deliberately excluded: their provider-specialized return
    // is the receiver binding that `seed_undeclared_return_bindings` recovered above.
    let direct_method_return = gsig
        .ret
        .non_null()
        .ty_param_name()
        .is_some_and(|name| gsig.formals.iter().any(|formal| formal == name));
    let ret = if direct_method_return {
        ret
    } else {
        merge_specialized_return(provider_ret, ret)
    };
    (ret, binds)
}

/// Receiver substitution must preserve a caller's still-symbolic type parameter. General call
/// inference intentionally ignores `T = T`, but a selected member on `Owner<T>` returning that same
/// `T` must not erase it to its upper bound while the enclosing generic declaration is being checked.
pub(crate) fn preserve_receiver_identity_bindings(
    declared: Ty,
    actual: Ty,
    bindings: &mut GSigBinds,
) {
    match (declared.non_null().kind(), actual.non_null().kind()) {
        (TyKind::TyParam(declared, _), TyKind::TyParam(found, _))
        | (TyKind::Var(declared, _), TyKind::Var(found, _))
            if declared == found =>
        {
            bindings
                .entry(crate::types::TyParamName::new(&declared))
                .or_insert(actual.non_null());
        }
        (TyKind::Obj(declared, declared_args), TyKind::Obj(found, actual_args))
            if declared == found =>
        {
            for (&declared, &actual) in declared_args.iter().zip(actual_args) {
                preserve_receiver_identity_bindings(declared, actual, bindings);
            }
        }
        (TyKind::InProjection(declared), TyKind::InProjection(actual))
        | (TyKind::OutProjection(declared), TyKind::OutProjection(actual)) => {
            preserve_receiver_identity_bindings(declared, actual, bindings);
        }
        _ => {}
    }
}

pub(crate) fn compose_position(
    position: TypePosition,
    variance: crate::types::TypeVariance,
) -> TypePosition {
    use crate::types::TypeVariance;
    match (position, variance) {
        (TypePosition::Invariant, _) | (_, TypeVariance::Invariant) => TypePosition::Invariant,
        (TypePosition::Out, TypeVariance::Out) | (TypePosition::In, TypeVariance::In) => {
            TypePosition::Out
        }
        (TypePosition::Out, TypeVariance::In) | (TypePosition::In, TypeVariance::Out) => {
            TypePosition::In
        }
    }
}

/// Substitute receiver-bound type parameters through a member signature while retaining use-site
/// projection semantics. Projection belongs to the classifier argument (`Box<out X>`); a value type
/// never becomes `out X`: reads expose `X`, writes admit `Nothing`, and nested function/class variance
/// composes with the surrounding position.
fn specialize_member_type_with_unbound(
    source: &dyn SymbolSource,
    ty: Ty,
    bindings: &GSigBinds,
    position: TypePosition,
    policy: SlotPolicy,
    input_projection: &mut Option<InputProjection>,
) -> Ty {
    match ty.kind() {
        TyKind::TyParam(name, bound) | TyKind::Var(name, bound) => {
            let Some(binding) = bindings
                .get(name.as_str())
                .copied()
                .map(Ty::raw_binding_read)
            else {
                return match policy.unbound {
                    UnboundSpecialization::Preserve => ty,
                    UnboundSpecialization::UseUpperBound => bound.non_null(),
                };
            };
            let narrows_projection = matches!(policy.occurrences, Occurrences::Written)
                && !bound.upper_bound_admits_null();
            let adjusted = |binding: Ty| {
                // A flexible binding satisfies a declared non-null bound and keeps its mark; an
                // occurrence only tightened to `T & Any` (a Java `@NotNull T`) reads non-null.
                if crate::types::binding_satisfies_bound(binding, bound)
                    && (bound.upper_bound_admits_null()
                        || bindings.is_declared_non_null(name.as_str()))
                {
                    binding
                } else {
                    // `S & Any` takes the argument's own `& Any` (`T` becomes `T & Any`).
                    binding.non_null().definitely_non_null()
                }
            };
            match (position, binding.kind()) {
                // The projection already carries the capture's readable bound. Applying the
                // declaration bound again would silently narrow the actual capture before a
                // selected-call or recovery consumer observes its value type; only an occurrence
                // that excludes null (`T & Any`) reads that bound without its `?`.
                (
                    TypePosition::Out,
                    TyKind::OutProjection(inner) | TyKind::StarProjection(inner),
                ) if narrows_projection => adjusted(inner),
                (
                    TypePosition::Out,
                    TyKind::OutProjection(inner) | TyKind::StarProjection(inner),
                ) => inner,
                (TypePosition::In, TyKind::OutProjection(_)) => {
                    *input_projection = Some(InputProjection::Out);
                    Ty::Nothing
                }
                (TypePosition::In, TyKind::StarProjection(_)) => {
                    *input_projection = Some(InputProjection::Star);
                    Ty::Nothing
                }
                // A capture of such a projection admits no value either: the input stays the
                // capture, so a call may still relate it, and records why nothing fits it.
                (TypePosition::In, TyKind::Captured(_, bounds)) if bounds.lower == Ty::Nothing => {
                    *input_projection = Some(match bounds.projection.kind() {
                        TyKind::StarProjection(_) => InputProjection::Star,
                        _ => InputProjection::Out,
                    });
                    binding
                }
                (TypePosition::Out, TyKind::InProjection(_)) => bound,
                (TypePosition::In, TyKind::InProjection(inner)) => adjusted(inner),
                // A classifier argument keeps the projection. An occurrence that excludes null
                // narrows the bound the projection reads, as kotlinc approximates the capture:
                // `Box<T & Any>` through `Holder<*>` is `Box<out Any>`.
                (
                    TypePosition::Invariant,
                    TyKind::OutProjection(inner) | TyKind::StarProjection(inner),
                ) if narrows_projection && adjusted(inner) != inner => {
                    Ty::out_projection(adjusted(inner))
                }
                (TypePosition::Invariant, TyKind::InProjection(inner)) if narrows_projection => {
                    Ty::in_projection(adjusted(inner))
                }
                (TypePosition::Invariant, TyKind::InProjection(_)) => binding,
                (TypePosition::Invariant, TyKind::OutProjection(_) | TyKind::StarProjection(_)) => {
                    binding
                }
                _ => adjusted(binding),
            }
        }
        TyKind::Fun(signature) => signature.with_components(
            signature
                .params
                .iter()
                .map(|parameter| {
                    specialize_member_type_with_unbound(
                        source,
                        *parameter,
                        bindings,
                        compose_position(position, crate::types::TypeVariance::In),
                        policy,
                        &mut None,
                    )
                })
                .collect(),
            specialize_member_type_with_unbound(
                source,
                signature.ret,
                bindings,
                position,
                policy,
                &mut None,
            ),
        ),
        TyKind::Nullable(inner) => Ty::nullable(specialize_member_type_with_unbound(
            source,
            inner,
            bindings,
            position,
            policy,
            input_projection,
        )),
        // `T & Any` is one occurrence of `T`: the binding contributes its non-null form
        // (`String?` becomes `String`), and a still-symbolic binding stays `U & Any`.
        TyKind::DefinitelyNotNull(inner) => specialize_member_type_with_unbound(
            source,
            inner,
            bindings,
            position,
            policy,
            input_projection,
        )
        .contributed_through_nullable_formal(),
        TyKind::PlatformNullable(inner) => {
            let declared = inner;
            let specialized = specialize_member_type_with_unbound(
                source,
                declared,
                bindings,
                position,
                policy,
                input_projection,
            );
            // A flexible variable is the interval `T..T?`. A nullable binding makes both faces
            // identical and therefore produces that rigid nullable type; every other binding
            // retains the flexible wrapper. This belongs to selected-slot instantiation, not the
            // general type-substitution walk used by aliases, hierarchy projection, and bounds.
            if declared.is_ty_param() && specialized.is_nullable() {
                specialized
            } else {
                Ty::platform_nullable(specialized)
            }
        }
        TyKind::MutabilityFlexible(inner) => {
            Ty::mutability_flexible(specialize_member_type_with_unbound(
                source,
                inner,
                bindings,
                position,
                policy,
                input_projection,
            ))
        }
        TyKind::InProjection(inner) => Ty::in_projection(specialize_member_type_with_unbound(
            source,
            inner,
            bindings,
            compose_position(position, crate::types::TypeVariance::In),
            policy,
            &mut None,
        )),
        TyKind::OutProjection(inner) => Ty::out_projection(specialize_member_type_with_unbound(
            source,
            inner,
            bindings,
            compose_position(position, crate::types::TypeVariance::Out),
            policy,
            &mut None,
        )),
        TyKind::StarProjection(inner) => Ty::star_projection(specialize_member_type_with_unbound(
            source,
            inner,
            bindings,
            compose_position(position, crate::types::TypeVariance::Out),
            policy,
            &mut None,
        )),
        TyKind::Obj(internal, arguments) if !arguments.is_empty() => {
            let variances = source
                .classifier(internal)
                .map(|classifier| classifier.type_param_variances.clone())
                .unwrap_or_default();
            Ty::obj_args_name(
                internal,
                &arguments
                    .iter()
                    .enumerate()
                    .map(|(index, argument)| {
                        // A use-site projection replaces the parameter's declared variance:
                        // `Class<in T>` read from a member puts `T` in a contravariant position,
                        // so a captured `in Any` approximates to its lower bound `Any` there.
                        let argument_position = match argument.kind() {
                            TyKind::InProjection(_)
                            | TyKind::OutProjection(_)
                            | TyKind::StarProjection(_) => position,
                            _ => compose_position(
                                position,
                                variances.get(index).copied().unwrap_or_default(),
                            ),
                        };
                        specialize_member_type_with_unbound(
                            source,
                            *argument,
                            bindings,
                            argument_position,
                            policy,
                            &mut None,
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        }
        _ => ty,
    }
}

/// What a Java type variable that a slot binds to a type parameter becomes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoundTypeParameters {
    /// An override slot: a variable bound to a reference type, a type parameter included, is that
    /// type flexibly (`Consumer<in T!>`), so an override states either face of it.
    Rigid,
    /// A result slot: substituting the caller's `T` for the flexible variable gives `T!`
    /// (`Arrays.asList(t)` is a `List<T!>`), as any other substituted type.
    Flexible,
    /// A parameter slot: as [`Flexible`](Self::Flexible), and a variable bound to a nullable type
    /// `N` is `(N & Any)..N`, so the parameter admits the not-null argument as well
    /// (`Class<T>` with `T = Matcher?` takes a `Class<Matcher>`). A result keeps the nullable
    /// element it was given (`singletonList(x)` for `x: String?` is a `List<String?>`).
    FlexibleInput,
}

/// `specialized` with each classifier argument that the declaration wrote as a Java type variable
/// (`Class<? extends T>`) kept flexible. Such a variable is `T!` at that occurrence: its bound
/// records the Java flexibility, so binding it to a not-null `File` gives `Class<out File!>`, which
/// a Kotlin override may state with either face. A variable bound to a type parameter follows
/// `type_parameters`. The specialization itself (raw erasure, refreshed bounds) is already done;
/// where the two shapes differ there is no argument to rewrap.
pub(crate) fn retain_flexible_type_arguments(
    declared: Ty,
    specialized: Ty,
    type_parameters: BoundTypeParameters,
) -> Ty {
    let argument =
        |declared: Ty, specialized: Ty| flexible_argument(declared, specialized, type_parameters);
    match (declared.kind(), specialized.kind()) {
        (TyKind::Obj(declared_owner, declared_arguments), TyKind::Obj(owner, arguments))
            if declared_owner == owner
                && !arguments.is_empty()
                && declared_arguments.len() == arguments.len() =>
        {
            Ty::obj_args_name(
                owner,
                &declared_arguments
                    .iter()
                    .zip(arguments.iter())
                    .map(|(declared, specialized)| argument(*declared, *specialized))
                    .collect::<Vec<_>>(),
            )
        }
        (TyKind::PlatformNullable(declared), TyKind::PlatformNullable(specialized)) => {
            Ty::platform_nullable(retain_flexible_type_arguments(
                declared,
                specialized,
                type_parameters,
            ))
        }
        (TyKind::Nullable(declared), TyKind::Nullable(specialized)) => Ty::nullable(
            retain_flexible_type_arguments(declared, specialized, type_parameters),
        ),
        (TyKind::MutabilityFlexible(declared), TyKind::MutabilityFlexible(specialized)) => {
            Ty::mutability_flexible(retain_flexible_type_arguments(
                declared,
                specialized,
                type_parameters,
            ))
        }
        _ => specialized,
    }
}

/// A callback reads the declared occurrences inside its nominal parameter. A flexible type
/// variable remains flexible after method inference supplies its concrete lower bound.
pub(crate) fn callback_parameter_type(declared: Ty, specialized: Ty) -> Ty {
    let declared = declared.non_null();
    let specialized = specialized.non_null();
    if declared == specialized {
        return specialized;
    }
    retain_flexible_type_arguments(declared, specialized, BoundTypeParameters::Flexible)
}

/// One classifier argument of [`retain_flexible_type_arguments`].
fn flexible_argument(declared: Ty, specialized: Ty, type_parameters: BoundTypeParameters) -> Ty {
    match (declared.kind(), specialized.kind()) {
        (TyKind::OutProjection(declared), TyKind::OutProjection(specialized)) => {
            Ty::out_projection(flexible_argument(declared, specialized, type_parameters))
        }
        (TyKind::InProjection(declared), TyKind::InProjection(specialized)) => {
            Ty::in_projection(flexible_argument(declared, specialized, type_parameters))
        }
        (TyKind::TyParam(_, bound) | TyKind::Var(_, bound), _)
            if bound.is_platform_nullable()
                && !specialized.is_nullable()
                && !specialized.is_platform_nullable()
                && !matches!(
                    specialized.kind(),
                    TyKind::TyParam(_, specialized_bound) | TyKind::Var(_, specialized_bound)
                        if specialized_bound.is_platform_nullable()
                )
                && match type_parameters {
                    // `J<T>` implemented by `K<T>` spans `(T & Any)..T?` as any other binding.
                    BoundTypeParameters::Rigid => specialized.is_reference(),
                    // A Java type variable is a reference. An explicit primitive argument is
                    // that variable's boxed platform type (`Box.create<Int>()` is `Box<Int!>!`),
                    // not the rigid scalar `Int`.
                    BoundTypeParameters::Flexible => {
                        specialized.is_reference() || specialized.scalar_value_repr().is_some()
                    }
                    // A parameter keeps a not-null argument as written; only a nullable one
                    // gains the not-null face.
                    BoundTypeParameters::FlexibleInput => false,
                } =>
        {
            Ty::platform_nullable(specialized)
        }
        // A Java type variable binds to a nullable type as `(N & Any)..N`, so `Class<T>` with
        // `T = Matcher?` admits `Class<Matcher>` as well as `Class<Matcher?>`.
        (TyKind::TyParam(_, bound) | TyKind::Var(_, bound), TyKind::Nullable(inner))
            if bound.is_platform_nullable()
                && type_parameters == BoundTypeParameters::FlexibleInput
                && inner.is_reference() =>
        {
            Ty::platform_nullable(inner)
        }
        _ => retain_flexible_type_arguments(declared, specialized, type_parameters),
    }
}

pub(super) fn specialize_member_type(
    source: &dyn SymbolSource,
    ty: Ty,
    bindings: &GSigBinds,
    position: TypePosition,
) -> Ty {
    specialize_member_type_with_unbound(
        source,
        ty,
        bindings,
        position,
        SlotPolicy::written(UnboundSpecialization::Preserve),
        &mut None,
    )
}

/// THE decision point for what a projected type argument means to a consumer. A binding map may
/// legitimately carry a use-site projection (`List<*>` binds a formal to `out Any?` — the stand-in
/// for kotlinc's captured type); what that capture means depends only on the POSITION of the slot
/// being instantiated, never on the callee: a read sees the projection's readable bound, a write
/// admits `Nothing`, and a classifier-argument position keeps the projection, because `List<out X>`
/// is a legal type. Raw `ty_subst`/`ty_subst_keep_unbound` ARE that invariant rule and stay correct
/// wherever a receiver or classifier argument is formed; every slot that types a VALUE — parameter,
/// return, lambda input — instantiates through here instead. `signature` supplies `formal_bounds`
/// for bound-aware reads, since the inline `TyParam` bound is not always populated.
pub(crate) fn instantiate_slot(
    source: &dyn SymbolSource,
    signature: Option<&GenericSig>,
    ty: Ty,
    bindings: &GSigBinds,
    position: TypePosition,
    unbound: UnboundSpecialization,
) -> Ty {
    instantiate_slot_with_input_projection(
        source, signature, ty, bindings, position, unbound, &mut None,
    )
}

/// Instantiate a mapped source input and retain the capture that closes that input. The same
/// position-aware walk owns both the resulting type and the reason it admits no values.
pub(crate) fn instantiate_input_slot(
    source: &dyn SymbolSource,
    signature: Option<&GenericSig>,
    ty: Ty,
    bindings: &GSigBinds,
    unbound: UnboundSpecialization,
) -> (Ty, Option<InputProjection>) {
    let mut projection = None;
    let ty = instantiate_slot_with_input_projection(
        source,
        signature,
        ty,
        bindings,
        TypePosition::In,
        unbound,
        &mut projection,
    );
    (ty, projection)
}

/// A result or parameter slot keeps the Java flexibility of a type variable its declaration wrote
/// as a type argument: `<E> List<E> of(E)` instantiated with `E = String` returns
/// `(Mutable)List<String!>!`, so the elements admit `null`, and `Class<T>` with `T = String?`
/// takes a `Class<String>`. [`retain_flexible_type_arguments`] is the one walker for that rule,
/// shared with the override slot.
fn instantiate_slot_with_input_projection(
    source: &dyn SymbolSource,
    signature: Option<&GenericSig>,
    ty: Ty,
    bindings: &GSigBinds,
    position: TypePosition,
    unbound: UnboundSpecialization,
    input_projection: &mut Option<InputProjection>,
) -> Ty {
    let instantiated = instantiate_declared_slot(
        source,
        signature,
        ty,
        bindings,
        position,
        unbound,
        input_projection,
    );
    match (signature, position) {
        (Some(_), TypePosition::Out) => {
            retain_flexible_type_arguments(ty, instantiated, BoundTypeParameters::Flexible)
        }
        (Some(_), TypePosition::In) => {
            retain_flexible_type_arguments(ty, instantiated, BoundTypeParameters::FlexibleInput)
        }
        _ => instantiated,
    }
}

fn instantiate_declared_slot(
    source: &dyn SymbolSource,
    signature: Option<&GenericSig>,
    ty: Ty,
    bindings: &GSigBinds,
    position: TypePosition,
    unbound: UnboundSpecialization,
    input_projection: &mut Option<InputProjection>,
) -> Ty {
    let bindings = &*signature.map_or(std::borrow::Cow::Borrowed(bindings), |signature| {
        super::with_intersection_upper_types(source, signature, bindings)
    });
    if !bindings
        .values()
        .any(|binding| binding.projection_inner().is_some() || binding.is_captured())
        && !contains_flexible_variable(ty)
    {
        return match unbound {
            UnboundSpecialization::Preserve => ty_subst_keep_unbound(ty, bindings),
            UnboundSpecialization::UseUpperBound => ty_subst(ty, bindings),
        };
    }
    let ty = signature.map_or(ty, |signature| {
        let bounds: crate::types::TyParamBindings = signature
            .formals
            .iter()
            .zip(&signature.formal_bounds)
            .filter_map(|(formal, bounds)| {
                bounds
                    .first()
                    .map(|bound| (crate::types::TyParamName::from(formal), *bound))
            })
            .collect();
        if bounds.is_empty() {
            ty
        } else {
            crate::types::ty_with_param_bounds(ty, &bounds)
        }
    });
    specialize_member_type_with_unbound(
        source,
        ty,
        bindings,
        position,
        SlotPolicy::declared(unbound),
        input_projection,
    )
}

/// Instantiate every value-parameter slot from one semantic declaration signature. Keeping the
/// walk here makes projected/flexible slot policy one responsibility; candidate selection supplies
/// bindings but does not duplicate the substitution contract.
pub(crate) fn instantiate_signature_parameters(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    bindings: &GSigBinds,
    unbound: UnboundSpecialization,
) -> Vec<Ty> {
    signature
        .params
        .iter()
        .map(|parameter| {
            instantiate_slot(
                source,
                Some(signature),
                *parameter,
                bindings,
                TypePosition::In,
                unbound,
            )
        })
        .collect()
}

/// Instantiate the result slot from one semantic declaration signature under the same policy as
/// [`instantiate_signature_parameters`].
pub(crate) fn instantiate_signature_result(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    bindings: &GSigBinds,
    unbound: UnboundSpecialization,
) -> Ty {
    instantiate_slot(
        source,
        Some(signature),
        signature.ret,
        bindings,
        TypePosition::Out,
        unbound,
    )
}

/// Instantiate the source element type when the selected trailing array parameter is consumed as
/// a vararg. Equal arity alone is not enough: one ordinary element and one spread array both have
/// one argument, so the already-applied parameter and actual shapes decide which call was selected.
pub(crate) fn instantiate_vararg_element(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    applied_parameters: &[Ty],
    actual_arguments: &[CallArgKind],
    bindings: &GSigBinds,
) -> Option<Ty> {
    let vararg = applied_parameters
        .last()
        .is_some_and(|parameter| parameter.array_elem().is_some())
        && (applied_parameters.len() != actual_arguments.len()
            || actual_arguments.last().is_some_and(|argument| {
                !argument.is_spread()
                    && applied_parameters
                        .last()
                        .is_some_and(|parameter| argument.ty() != *parameter)
            }));
    if !vararg || signature.params.is_empty() {
        return None;
    }
    let inner = signature.params.last()?.array_read_elem()?;
    Some(instantiate_slot(
        source,
        Some(signature),
        inner,
        bindings,
        TypePosition::In,
        UnboundSpecialization::UseUpperBound,
    ))
}

fn contains_flexible_variable(ty: Ty) -> bool {
    match ty.kind() {
        TyKind::PlatformNullable(inner) if inner.is_ty_param() => true,
        TyKind::DefinitelyNotNull(inner)
        | TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner) => contains_flexible_variable(inner),
        TyKind::Obj(_, arguments) => arguments.iter().copied().any(contains_flexible_variable),
        TyKind::Intersection(parts) => parts.iter().copied().any(contains_flexible_variable),
        TyKind::Fun(signature) => {
            signature
                .params
                .iter()
                .copied()
                .any(contains_flexible_variable)
                || contains_flexible_variable(signature.ret)
        }
        _ => false,
    }
}

pub(crate) fn specialize_signature_input_type(
    source: &dyn SymbolSource,
    ty: Ty,
    bindings: &GSigBinds,
) -> Ty {
    specialize_member_type_with_unbound(
        source,
        ty,
        bindings,
        TypePosition::In,
        SlotPolicy::declared(UnboundSpecialization::Preserve),
        &mut None,
    )
}

pub(crate) fn specialize_signature_output_type(
    source: &dyn SymbolSource,
    ty: Ty,
    bindings: &GSigBinds,
) -> Ty {
    specialize_member_type_with_unbound(
        source,
        ty,
        bindings,
        TypePosition::Out,
        SlotPolicy::declared(UnboundSpecialization::Preserve),
        &mut None,
    )
}

pub(crate) fn specialize_final_signature_output_type(
    source: &dyn SymbolSource,
    ty: Ty,
    bindings: &GSigBinds,
) -> Ty {
    specialize_member_type_with_unbound(
        source,
        ty,
        bindings,
        TypePosition::Out,
        SlotPolicy::declared(UnboundSpecialization::UseUpperBound),
        &mut None,
    )
}

pub(crate) fn specialize_signature_receiver_type(
    source: &dyn SymbolSource,
    ty: Ty,
    bindings: &GSigBinds,
) -> Ty {
    specialize_member_type_with_unbound(
        source,
        ty,
        bindings,
        TypePosition::Invariant,
        SlotPolicy::declared(UnboundSpecialization::Preserve),
        &mut None,
    )
}

/// Apply an already-selected provider member declaration to one concrete dispatch receiver.
/// Unlike ordinary member resolution this performs no name lookup or overload selection: decoded
/// inline-body plans use it to specialize the exact stable declaration named by their bytecode.
fn specialize_fixed_member_receiver(
    source: &dyn SymbolSource,
    receiver: Ty,
    member: &LibraryMember,
) -> Option<LibraryMember> {
    let owner = member.owner?;
    let classifier = source.classifier(owner)?;
    let applied_owner = super::applied_hierarchy(source, receiver)
        .into_iter()
        .find_map(|(candidate, applied, _)| (candidate == owner).then_some(applied))?;
    let bindings = super::classifier_bindings(&classifier, applied_owner);
    let declaration_formals = crate::types::TyParamName::all(classifier.type_params())
        .into_iter()
        .chain(
            member
                .generic_sig
                .as_ref()
                .into_iter()
                .flat_map(|signature| signature.formals.iter().copied()),
        )
        .collect::<Vec<_>>();
    let mut specialized = member.clone();
    // `params`/`ret` are the erased callable realization for classpath members. Kotlin metadata's
    // generic signature is the semantic declaration and retains the owning classifier's type
    // parameters (`Map<K, V>.entries: Set<Map.Entry<K, V>>`, `Iterator<T>.next(): T`). Apply the
    // already-selected receiver to that declaration; using the erased fields here would turn the
    // exact stable chain back into `Set`/`Iterator`/`Any` after resolution.
    let (declared_params, declared_ret) = member
        .generic_sig
        .as_ref()
        .map_or((member.params.as_slice(), member.ret), |signature| {
            (signature.params.as_slice(), signature.ret)
        });
    specialized.params = declared_params
        .iter()
        .map(|parameter| specialize_signature_input_type(source, *parameter, &bindings))
        .collect();
    specialized.ret = specialize_signature_output_type(source, declared_ret, &bindings);
    member_slots_are_applied(&specialized.params, specialized.ret, &declaration_formals)
        .then_some(specialized)
}

fn member_slots_are_applied(
    params: &[Ty],
    ret: Ty,
    declaration_formals: &[crate::types::TyParamName],
) -> bool {
    !params
        .iter()
        .any(|parameter| crate::types::ty_mentions_param(*parameter, declaration_formals))
        && !crate::types::ty_mentions_param(ret, declaration_formals)
}

/// Specialize the exact member chain decoded for an iteration body. The declaration identities are
/// already fixed by the provider; this applies receiver type arguments only and never performs a
/// spelling lookup or overload scan.
pub(crate) fn specialize_inline_iteration_traversal(
    source: &dyn SymbolSource,
    receiver: Ty,
    traversal: &mut InlineIterationTraversal,
) -> Option<()> {
    match traversal {
        InlineIterationTraversal::Iterator {
            prepare,
            has_next,
            next,
        } => {
            let mut current = receiver;
            for member in prepare {
                *member = specialize_fixed_member_receiver(source, current, member)?;
                current = member.ret;
            }
            **has_next = specialize_fixed_member_receiver(source, current, has_next)?;
            **next = specialize_fixed_member_receiver(source, current, next)?;
        }
        InlineIterationTraversal::Array => {}
        InlineIterationTraversal::Counted { size, get } => {
            **size = specialize_fixed_member_receiver(source, receiver, size)?;
            **get = specialize_fixed_member_receiver(source, receiver, get)?;
        }
    }
    Some(())
}

fn specialize_fixed_extension(
    source: &dyn SymbolSource,
    receiver: Ty,
    arguments: &[Ty],
    callable: &LibraryCallable,
) -> Option<LibraryCallable> {
    let signature = callable.generic_sig.as_deref()?;
    let declared_receiver = signature.receiver?;
    if signature.params.len() != arguments.len() {
        return None;
    }
    let mut bindings = GSigBinds::default();
    super::unify_receiver_from_symbols(source, declared_receiver, receiver, &mut bindings);
    for (&declared, &actual) in signature.params.iter().zip(arguments) {
        super::unify_ty_from_symbols(source, declared, actual, &mut bindings);
    }
    let mut specialized = callable.clone();
    specialized.params = std::iter::once(specialize_signature_receiver_type(
        source,
        declared_receiver,
        &bindings,
    ))
    .chain(
        signature
            .params
            .iter()
            .map(|parameter| specialize_signature_input_type(source, *parameter, &bindings)),
    )
    .collect();
    specialized.ret = specialize_signature_output_type(source, signature.ret, &bindings);
    specialized.source_receiver = specialized.params.first().copied();
    let [specialized_receiver, specialized_arguments @ ..] = specialized.params.as_slice() else {
        return None;
    };
    (member_slots_are_applied(&specialized.params, specialized.ret, &signature.formals)
        && super::semantic_arg_assignable(source, specialized_receiver, &receiver)
        && specialized_arguments
            .iter()
            .zip(arguments)
            .all(|(declared, actual)| super::semantic_arg_assignable(source, declared, actual)))
    .then_some(specialized)
}

/// Apply selected receiver/output types to every exact dependency in a decoded collection body.
/// The provider already fixed each declaration identity; this only specializes its metadata
/// signature and never performs callable lookup or name-based dispatch.
pub(crate) fn specialize_inline_collection_transform(
    source: &dyn SymbolSource,
    receiver: Ty,
    part: Ty,
    output: Ty,
    plan: &mut InlineBodyPlan,
) -> Option<()> {
    let InlineBodyPlan::CollectionTransform {
        traversal,
        factory,
        capacity,
        append,
        ..
    } = plan
    else {
        return None;
    };
    specialize_inline_iteration_traversal(source, receiver, traversal)?;
    let factory_owner = factory.owner?;
    if source.classifier(factory_owner)?.type_params().len() != 1 {
        return None;
    }
    let accumulator = Ty::obj_args_name(factory_owner, &[output]);
    if let Some(capacity) = capacity {
        match capacity {
            InlineCollectionCapacity::Member(member) => {
                **member = specialize_fixed_member_receiver(source, receiver, member)?;
            }
            InlineCollectionCapacity::Extension { callable, .. } => {
                **callable = specialize_fixed_extension(source, receiver, &[Ty::Int], callable)?;
            }
        }
    }
    match append {
        InlineCollectionAppend::Member(member) => {
            **member = specialize_fixed_member_receiver(source, accumulator, member)?;
        }
        InlineCollectionAppend::Extension(callable) => {
            **callable = specialize_fixed_extension(source, accumulator, &[part], callable)?;
        }
    }
    Some(())
}

pub(super) fn specialize_callable(
    source: &dyn SymbolSource,
    callable: &mut LibraryCallable,
    bindings: &GSigBinds,
) {
    callable.params = callable
        .params
        .iter()
        .map(|ty| specialize_member_type(source, *ty, bindings, TypePosition::In))
        .collect();
    callable.ret = specialize_member_type(source, callable.ret, bindings, TypePosition::Out);
    callable.source_receiver = callable
        .source_receiver
        .map(|ty| specialize_member_type(source, ty, bindings, TypePosition::Invariant));
    // A declared bare type parameter stays one: bound to a value class it is still a box read out
    // of an erased slot, and only the unsubstituted declaration says so.
    callable.declared_ret = callable.declared_ret.map(|ty| match ty.kind() {
        TyKind::TyParam(..) | TyKind::Var(..) => ty,
        _ => specialize_member_type(source, ty, bindings, TypePosition::Out),
    });
}

/// Apply already-solved declaration type arguments to one selected Kotlin property.
///
/// Property type parameters can be constrained by more than the extension receiver: context
/// parameters are declaration inputs too.  Selection owns that inference and publishes one fully
/// specialized semantic property; consumers must not try to recover it from an accessor spelling
/// or from a backend realization.
pub(crate) fn apply_property_bindings(
    source: &dyn SymbolSource,
    property: &mut PropertyInfo,
    bindings: &GSigBinds,
) {
    property.receiver = property
        .receiver
        .map(|ty| specialize_member_type(source, ty, bindings, TypePosition::Invariant));
    property.ty = specialize_member_type(source, property.ty, bindings, TypePosition::Out);
    specialize_callable(source, &mut property.getter, bindings);
    property.getter.ret = property.ty;
    if let Some(setter) = &mut property.setter {
        specialize_callable(source, setter, bindings);
    }
}

pub(super) fn specialize_call_sig(
    source: &dyn SymbolSource,
    call_sig: &mut crate::libraries::CallSig,
    bindings: &GSigBinds,
) {
    for parameters in &mut call_sig.lambda_param_types {
        for parameter in parameters {
            *parameter = specialize_member_type(source, *parameter, bindings, TypePosition::Out);
        }
    }
    for receiver in &mut call_sig.lambda_receivers {
        *receiver =
            receiver.map(|ty| specialize_member_type(source, ty, bindings, TypePosition::Out));
    }
}

/// Specialize the selected member's lambda-parameter slots from concrete argument evidence.
///
/// This is shared by Java SAM and Kotlin function-type expectations; naming it after either
/// origin would encourage the checker to grow parallel specialization paths for semantically
/// identical lambda arguments.
pub(crate) fn specialized_member_params(
    member: &LibraryMember,
    args: &[CallArgKind],
    type_args: &[Ty],
) -> Vec<Ty> {
    specialized_params(
        &member.params,
        member.generic_sig.as_ref(),
        Some(&member.call_sig),
        args,
        type_args,
    )
}

/// Specialize a function candidate while leaving unresolved lambda-owned variables unbound. A
/// materialized lambda's concrete type is ordinary evidence, matching overload selection; graph
/// evaluation invokes this only after selection, without publishing its temporary `Error` probe.
pub(crate) fn specialized_function_params(
    function: &FunctionInfo,
    args: &[CallArgKind],
    type_args: &[Ty],
) -> Vec<Ty> {
    let parameters = function.applied_params();
    specialized_params(
        parameters.as_ref(),
        function.generic_sig.as_ref(),
        Some(&function.call_sig),
        args,
        type_args,
    )
}

fn specialized_params(
    params: &[Ty],
    generic_sig: Option<&GenericSig>,
    call_sig: Option<&CallSig>,
    args: &[CallArgKind],
    type_args: &[Ty],
) -> Vec<Ty> {
    let Some(gsig) = generic_sig.filter(|sig| sig.params.len() == params.len()) else {
        return params.to_vec();
    };
    // Explicit call type arguments bind the formals before argument inference. `CallArgKind`
    // deliberately owns the syntactic lambda/literal provenance, so this generic specialization
    // never has to keep parallel boolean slices aligned with the argument types.
    let mut binds = seeded_gsig_binds(gsig, type_args);
    for (index, (&param, arg)) in gsig.params.iter().zip(args).enumerate() {
        if call_sig.is_some_and(|call_sig| !call_sig.parameter_contributes_to_inference(index)) {
            continue;
        }
        if arg.contributes_type_to_inference() {
            super::unify_inferred_ty(param, arg.type_for(param), &mut binds);
        }
    }
    let mut specialized = params.to_vec();
    for (index, parameter) in specialized.iter_mut().enumerate() {
        if args
            .get(index)
            .is_some_and(|argument| argument.is_lambda_literal())
        {
            *parameter = ty_subst_keep_unbound(gsig.params[index], &binds);
        }
    }
    specialized
}

/// Whether two override input types are subtype-equivalent and agree on every type parameter's
/// face, reading which of a classifier's parameters are declared flexible, and the read-only face
/// of a flexible collection, from `source`.
pub(super) fn override_types_equivalent(
    source: &dyn SymbolSource,
    inherited: Ty,
    implementation: Ty,
) -> bool {
    super::resolution_subtype(source, inherited, implementation)
        && super::resolution_subtype(source, implementation, inherited)
        && crate::assignable::parameter_faces_agree(inherited, implementation, &|owner, index| {
            classifier_parameter_is_flexible(source, owner, index)
        })
}

/// Whether the `index`th type parameter of `owner` is declared flexible, as a Java classifier's
/// parameters are (`Any!`), so that an `out` projection of its argument admits either face.
fn classifier_parameter_is_flexible(
    source: &dyn SymbolSource,
    owner: crate::types::TypeName,
    index: usize,
) -> bool {
    source
        .classifier(owner)
        .and_then(|class| class.type_parameters.type_param_bounds.get(index).cloned())
        .is_some_and(|bounds| bounds.iter().any(|bound| bound.is_platform_nullable()))
}

/// The declared result of a member specialized for `receiver`, recorded on the member. A
/// declaration that returns a bare type parameter hands the call an erased reference the call site
/// reads at the receiver's argument. Metadata members already publish that declaration; one read
/// from a class file alone does not, and the receiver's binding is about to replace it.
pub(super) fn specialize_declared_result(function: &mut FunctionInfo, receiver: Ty) -> Ty {
    let declared_result = function
        .generic_sig
        .as_ref()
        .map_or(function.callable.ret, |signature| signature.ret);
    if function.callable.declared_ret.is_none() && declared_result.is_ty_param() {
        function.callable.declared_ret = Some(declared_result);
    }
    function
        .callable
        .enhanced_result
        .specialize(receiver.kotlin_class_internal(), declared_result);
    declared_result
}

#[cfg(test)]
mod projected_member_view_tests {
    use super::{
        instantiate_input_slot, instantiate_slot, instantiate_vararg_element,
        member_slots_are_applied, specialize_member_type, CallArgKind, GSigBinds, InputProjection,
        TypePosition, UnboundSpecialization,
    };
    use crate::libraries::{GenericReturnPolicy, GenericSig, LibraryType};
    use crate::symbol_source::SymbolSource;
    use crate::types::{type_name, Ty, TypeName};

    struct Source;

    impl SymbolSource for Source {
        fn classifier(&self, _internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
            None
        }
    }

    fn bindings(projected: Ty) -> GSigBinds {
        GSigBinds::from_iter([("T".into(), projected)])
    }

    #[test]
    fn a_direct_projected_input_retains_its_restriction_through_nullability() {
        let parameter = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        for (binding, projection) in [
            (Ty::out_projection(Ty::String), InputProjection::Out),
            (Ty::star_projection(Ty::String), InputProjection::Star),
        ] {
            assert_eq!(
                instantiate_input_slot(
                    &Source,
                    None,
                    parameter,
                    &bindings(binding),
                    UnboundSpecialization::Preserve
                ),
                (Ty::Nothing, Some(projection))
            );
            assert_eq!(
                instantiate_input_slot(
                    &Source,
                    None,
                    Ty::nullable(parameter),
                    &bindings(binding),
                    UnboundSpecialization::Preserve
                ),
                (Ty::nullable(Ty::Nothing), Some(projection))
            );
        }
    }

    #[test]
    fn nested_and_literal_bottom_inputs_do_not_prohibit_the_whole_argument() {
        let parameter = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let projected = bindings(Ty::out_projection(Ty::String));
        for input in [
            Ty::Nothing,
            Ty::fun(Vec::new(), parameter),
            Ty::fun(vec![parameter], Ty::Unit),
        ] {
            let (_, projection) = instantiate_input_slot(
                &Source,
                None,
                input,
                &projected,
                UnboundSpecialization::Preserve,
            );
            assert_eq!(projection, None);
        }
        assert_eq!(
            instantiate_input_slot(
                &Source,
                None,
                parameter,
                &bindings(Ty::in_projection(Ty::String)),
                UnboundSpecialization::Preserve
            ),
            (Ty::String, None)
        );
    }

    #[test]
    fn projected_classifier_arguments_become_read_and_write_views() {
        let parameter = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let out = bindings(Ty::out_projection(Ty::String));
        assert_eq!(
            specialize_member_type(&Source, parameter, &out, TypePosition::Out),
            Ty::String
        );
        assert_eq!(
            specialize_member_type(&Source, parameter, &out, TypePosition::In),
            Ty::Nothing
        );

        let input = bindings(Ty::in_projection(Ty::String));
        assert_eq!(
            specialize_member_type(&Source, parameter, &input, TypePosition::Out),
            Ty::nullable(Ty::obj("kotlin/Any"))
        );
        assert_eq!(
            specialize_member_type(&Source, parameter, &input, TypePosition::In),
            Ty::String
        );
    }

    #[test]
    fn function_parameter_position_reverses_the_member_position() {
        let parameter = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let callback = Ty::fun(vec![parameter], Ty::Unit);
        let out = bindings(Ty::out_projection(Ty::String));
        assert_eq!(
            specialize_member_type(&Source, callback, &out, TypePosition::In),
            Ty::fun(vec![Ty::String], Ty::Unit)
        );
    }

    #[test]
    fn projected_binding_stays_projected_in_invariant_nested_position() {
        let parameter = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let nested = Ty::obj_args_name(type_name("sample/Invariant"), &[parameter]);
        let out = bindings(Ty::out_projection(Ty::String));
        assert_eq!(
            specialize_member_type(&Source, nested, &out, TypePosition::Out),
            Ty::obj_args("sample/Invariant", &[Ty::out_projection(Ty::String)])
        );
    }

    #[test]
    fn applied_member_slots_preserve_an_enclosing_declaration_identity() {
        let provider_formals = [crate::types::TyParamName::new("T")];
        let provider_t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let source_e = Ty::ty_param("\0tp:source:emit:E", Ty::nullable(Ty::obj("kotlin/Any")));

        assert!(member_slots_are_applied(&[], source_e, &provider_formals));
        assert!(!member_slots_are_applied(
            &[],
            provider_t,
            &provider_formals
        ));
    }

    #[test]
    fn flexible_variable_instantiation_collapses_only_a_nullable_binding() {
        let variable = Ty::ty_param("T", Ty::platform_nullable(Ty::obj("kotlin/Any")));
        let flexible = Ty::platform_nullable(variable);

        assert_eq!(
            instantiate_slot(
                &Source,
                None,
                flexible,
                &bindings(Ty::nullable(Ty::String)),
                TypePosition::Out,
                UnboundSpecialization::Preserve,
            ),
            Ty::nullable(Ty::String)
        );
        assert_eq!(
            instantiate_slot(
                &Source,
                None,
                flexible,
                &bindings(Ty::String),
                TypePosition::Out,
                UnboundSpecialization::Preserve,
            ),
            Ty::platform_nullable(Ty::String)
        );
    }

    #[test]
    fn a_spread_array_is_not_reclassified_as_one_vararg_element() {
        let variable = Ty::ty_param("T", Ty::platform_nullable(Ty::obj("kotlin/Any")));
        let signature = GenericSig {
            formals: vec![crate::types::TyParamName::new("T")],
            formal_bounds: vec![vec![Ty::platform_nullable(Ty::obj("kotlin/Any"))]],
            receiver: None,
            params: vec![Ty::platform_nullable(Ty::array(variable))],
            ret: variable,
            return_policy: GenericReturnPolicy::Exact,
        };
        let applied = [Ty::platform_nullable(Ty::array(Ty::nullable(Ty::String)))];
        let spread = [CallArgKind::Spread(Ty::array(Ty::nullable(Ty::String)))];

        assert_eq!(
            instantiate_vararg_element(
                &Source,
                &signature,
                &applied,
                &spread,
                &bindings(Ty::nullable(Ty::String)),
            ),
            None
        );
    }

    #[test]
    fn already_applied_receiver_does_not_rebind_same_named_nested_formal() {
        use crate::libraries::{FnKind, FunctionInfo, LibraryCallable};

        struct WrapperSource;
        impl SymbolSource for WrapperSource {
            fn classifier(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
                if internal == type_name("demo/Wrapper") {
                    let mut wrapper = LibraryType::declaration_header();
                    wrapper.type_parameters = crate::types::TypeParameters::new(
                        vec!["T".to_string()],
                        vec![vec![Ty::nullable(Ty::obj("kotlin/Any"))]],
                        vec![crate::types::TypeVariance::Invariant],
                    );
                    wrapper.own_type_parameter_count = 1;
                    return Some(std::sync::Arc::new(wrapper));
                }
                None
            }
        }

        let any_nullable = Ty::nullable(Ty::obj("kotlin/Any"));
        let class_t = Ty::ty_param("T", any_nullable);
        let declared_receiver = Ty::obj_args("demo/Wrapper", &[class_t]);
        let callable = LibraryCallable::library(
            type_name("demo/Wrapper"),
            "getValue",
            vec![],
            class_t,
            any_nullable,
            "()Ljava/lang/Object;",
        );
        let mut function = FunctionInfo::plain(FnKind::Member, Some(declared_receiver), callable);
        function.generic_sig = Some(GenericSig {
            formals: Vec::new(),
            formal_bounds: Vec::new(),
            receiver: None,
            params: Vec::new(),
            ret: class_t,
            return_policy: GenericReturnPolicy::Exact,
        });

        let outer_t = Ty::ty_param("T", Ty::obj("kotlin/Any"));
        let boxed_t = Ty::obj_args("demo/Box", &[outer_t]);
        let applied_receiver = Ty::obj_args("demo/Wrapper", &[boxed_t]);
        let receiver_bindings = GSigBinds::from_iter([("T".into(), boxed_t)]);
        super::super::member_hierarchy::specialize_member_function(
            &WrapperSource,
            applied_receiver,
            &mut function,
            &receiver_bindings,
            &crate::libraries::ReceiverInputBounds::from_declared([(
                "T".to_string(),
                vec![any_nullable],
            )]),
        );

        let (ret, _) = super::bind_function_member_return_tracking(
            &WrapperSource,
            &function,
            applied_receiver,
            &[],
            &[],
        );
        assert_eq!(ret, boxed_t);
    }
}
