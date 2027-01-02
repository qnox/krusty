//! Declaration-side most-specific selection and the genericity tiebreaker.

use crate::libraries::{FunctionInfo, GenericSig};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TypeName};

/// A declaration as kotlinc's declaration comparison reads it at a positional call of `arguments`
/// value arguments: its receiver and its own type variables over the first `arguments` value
/// parameters, without its context parameters. A defaulted parameter the call omits takes no part,
/// and a vararg parameter stands for the element its one argument supplies. A declaration with
/// fewer value parameters than arguments (a several-element vararg) has no shape this comparison
/// can express. A call that names its arguments maps them itself and uses [`mapped_call_shape`].
pub(crate) fn declared_call_shape(
    candidate: &FunctionInfo,
    arguments: usize,
) -> Option<GenericSig> {
    let signature = candidate.semantic_signature();
    let contexts = candidate.context_count.min(signature.params.len());
    let mut mapped = signature.params[contexts..].to_vec();
    if mapped.len() < arguments {
        return None;
    }
    mapped.truncate(arguments);
    if let Some(vararg) = candidate.call_sig.vararg_index {
        if let Some(parameter) = mapped.get_mut(vararg.checked_sub(contexts)?) {
            *parameter = parameter.array_read_elem().unwrap_or(*parameter);
        }
    }
    Some(mapped_call_shape(&signature, mapped))
}

/// A declaration as kotlinc's declaration comparison reads it at one call: its receiver and its own
/// type variables over exactly the value parameters the call's arguments map to, in argument order.
/// A defaulted parameter the call omits takes no part, so an overload that omits defaults is
/// compared by the parameters it actually receives.
pub(crate) fn mapped_call_shape(declared: &GenericSig, mapped: Vec<Ty>) -> GenericSig {
    GenericSig {
        params: mapped,
        ..declared.clone()
    }
}

/// Whether `general` is strictly less specific than `specific` by declaration: it accepts
/// `specific`'s receiver and parameters over its own type variables, and `specific` does not accept
/// its. `C.h(vararg e: T)` accepts `C.h(e: Collection<T>?)` with `T := Collection<T>?`, so the
/// collection overload is the more specific one.
fn declaration_strictly_less_specific(
    src: &dyn SymbolSource,
    general: &GenericSig,
    specific: &GenericSig,
) -> bool {
    super::generic_declaration_accepts_parameters_of(src, general, specific)
        && !super::generic_declaration_accepts_parameters_of(src, specific, general)
}

/// Whether neither declaration accepts the other's parameters, which kotlinc reports as ambiguous.
pub(crate) fn declarations_incomparable(
    src: &dyn SymbolSource,
    left: &GenericSig,
    right: &GenericSig,
) -> bool {
    !super::generic_declaration_accepts_parameters_of(src, left, right)
        && !super::generic_declaration_accepts_parameters_of(src, right, left)
}

/// The positions of the shapes that no other shape is strictly more specific than. A `None` shape
/// takes no part in the comparison: it is never dominated and dominates nothing.
pub(crate) fn declaration_dominance_maxima(
    src: &dyn SymbolSource,
    shapes: &[Option<GenericSig>],
) -> Vec<usize> {
    (0..shapes.len())
        .filter(|&index| {
            let Some(general) = &shapes[index] else {
                return true;
            };
            !shapes.iter().enumerate().any(|(other, specific)| {
                other != index
                    && specific.as_ref().is_some_and(|specific| {
                        declaration_strictly_less_specific(src, general, specific)
                    })
            })
        })
        .collect()
}

/// Break an overload specificity tie by comparing the declarations' uninstantiated call shapes.
pub(crate) fn unique_by_declaration_specificity<'a, T: Copy>(
    src: &dyn SymbolSource,
    tied: &[T],
    function_of: impl Fn(T) -> &'a FunctionInfo,
    arguments: usize,
) -> Option<T> {
    let shapes = tied
        .iter()
        .map(|&candidate| declared_call_shape(function_of(candidate), arguments).map(Some))
        .collect::<Option<Vec<_>>>()?;
    match declaration_dominance_maxima(src, &shapes).as_slice() {
        [selected] => Some(tied[*selected]),
        _ => None,
    }
}

pub(super) fn most_specific_indices(
    parameter_shapes: &[&[Ty]],
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
) -> Vec<usize> {
    parameter_shapes
        .iter()
        .enumerate()
        .filter_map(|(index, params)| {
            let dominated = parameter_shapes
                .iter()
                .enumerate()
                .any(|(other_index, other)| {
                    index != other_index
                        && other.len() == params.len()
                        && other.iter().zip(*params).enumerate().all(
                            |(position, (&left, &right))| {
                                at_least_as_specific(position, left, right)
                            },
                        )
                        && !params.iter().zip(*other).enumerate().all(
                            |(position, (&left, &right))| {
                                at_least_as_specific(position, left, right)
                            },
                        )
                });
            (!dominated).then_some(index)
        })
        .collect()
}

fn declaration_maxima(
    src: &dyn SymbolSource,
    receivers: &[Option<Ty>],
    parameter_shapes: &[&[Ty]],
    generic: &[bool],
) -> Vec<usize> {
    assert_eq!(
        (receivers.len(), parameter_shapes.len()),
        (generic.len(), generic.len()),
        "every declaration-specificity shape must carry its genericity fact"
    );
    // Declarations over no type parameter compare by their full types. A type variable has no
    // identity in that comparison (an enclosing declaration's parameter and a candidate's own
    // read alike), so a set with a generic declaration compares classifiers and leaves the rest
    // to the generic signature steps that follow. A parameter that takes a lambda (a function type
    // or a functional interface) is compared by its function shape, whose parameters are
    // contravariant, so those sets also keep the classifier comparison for the steps that follow.
    let takes_lambda = |ty: &Ty| super::sam::function_shape(src, *ty).is_some();
    let full_types = generic.iter().all(|generic| !generic)
        && !receivers
            .iter()
            .flatten()
            .chain(
                parameter_shapes
                    .iter()
                    .flat_map(|parameters| parameters.iter()),
            )
            .any(takes_lambda);
    let has_generic = generic.iter().any(|generic| *generic);
    let specificity_shapes = receivers
        .iter()
        .zip(parameter_shapes)
        .map(|(receiver, parameters)| {
            if full_types {
                specificity_shape(*receiver, parameters)
            } else {
                classifier_shape(*receiver, parameters, has_generic)
            }
        })
        .collect::<Vec<_>>();
    let borrowed = specificity_shapes
        .iter()
        .map(Vec::as_slice)
        .collect::<Vec<_>>();
    let mut maximal = most_specific_indices(&borrowed, |_, left, right| {
        type_at_least_as_specific(src, left, right)
    });
    if maximal.iter().any(|index| !generic[*index]) {
        maximal.retain(|index| !generic[*index]);
    }
    maximal
}

/// A declaration's receiver and value parameters as specificity compares them: the full types,
/// nullability and type arguments with their projections included, over their declared bounds, as
/// kotlinc's specificity check compares the declarations' types.
fn specificity_shape(receiver: Option<Ty>, parameters: &[Ty]) -> Vec<Ty> {
    receiver
        .iter()
        .chain(parameters.iter())
        .map(|&parameter| open_type_parameters(parameter))
        .collect()
}

/// A declaration's receiver and value parameters as the classifiers specificity compares. A
/// function type is its classifier too (arity, receiver and suspend flags) when `erase_functions`:
/// a generic declaration's type variables arrive read as their bounds, and a function type's
/// parameters are contravariant, so comparing them would rank `(T) -> Unit` over `(X) -> Unit`
/// although `T` is a variable that accepts `X`. Each erased input preserves its own nullability
/// (`Any?` vs `Any`) so opposing nullable constraints (`A<T>.foo((T?) -> Unit)` against
/// `B<T>.foo((T) -> Unit)`) stay incomparable for the generic signature steps that follow.
/// Nullability stays on an erased function type.
fn classifier_shape(receiver: Option<Ty>, parameters: &[Ty], erase_functions: bool) -> Vec<Ty> {
    let top = Ty::nullable(Ty::obj("kotlin/Any"));
    let non_null_top = Ty::obj("kotlin/Any");
    receiver
        .iter()
        .chain(parameters.iter())
        .map(|parameter| {
            let nullable = parameter.is_nullable();
            let parameter = parameter.non_null();
            if erase_functions {
                if let TyKind::Fun(signature) = parameter.kind() {
                    let shape = Ty::fun_with_shape(
                        signature
                            .params
                            .iter()
                            .map(|&input| {
                                if input.is_nullable() {
                                    top
                                } else {
                                    non_null_top
                                }
                            })
                            .collect(),
                        top,
                        signature.context_count,
                        signature.has_receiver,
                        signature.suspend,
                    );
                    // A nullable function type is no subtype of a type variable bounded by `Any`.
                    return if nullable { Ty::nullable(shape) } else { shape };
                }
            }
            parameter
                .kotlin_class_internal()
                .map_or(parameter, Ty::obj_name)
        })
        .collect()
}

/// Whether two classifier shapes are at least as specific as each other, position by position.
fn equally_specific(src: &dyn SymbolSource, left: &[Ty], right: &[Ty]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(&a, &b)| {
            type_at_least_as_specific(src, a, b) && type_at_least_as_specific(src, b, a)
        })
}

fn type_at_least_as_specific(src: &dyn SymbolSource, left: Ty, right: Ty) -> bool {
    left == right
        || super::resolution_subtype(src, left, right)
        || (left.is_nullable() == right.is_nullable()
            && builtin_numeric_is_more_specific(
                left.non_null().canonical_semantic(),
                right.non_null().canonical_semantic(),
            ))
}

/// kotlinc compares builtin numeric declarations even when neither type is a subtype. The literal's
/// default integer type wins over the types the same literal can adapt to; the rest is the order
/// call-argument specificity uses.
fn builtin_numeric_is_more_specific(left: Ty, right: Ty) -> bool {
    super::call_argument::integer_literal_type_adapts_to(left, right)
        || super::overload_selection::numeric_parameter_at_least_as_specific(left, right)
}

/// `ty` with each type parameter read as its declared bound, nullability included: an open
/// `T : Any?` admits what `T` itself does, so declarations that differ only in the identity of their
/// type parameters stay equally specific.
pub(crate) fn open_type_parameters(ty: Ty) -> Ty {
    match ty.kind() {
        TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => open_type_parameters(bound),
        TyKind::Nullable(inner) => Ty::nullable(open_type_parameters(inner)),
        TyKind::Fun(signature) => Ty::fun_with_shape(
            signature
                .params
                .iter()
                .map(|&parameter| open_type_parameters(parameter))
                .collect(),
            open_type_parameters(signature.ret),
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
        ),
        TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            name,
            &arguments
                .iter()
                .map(|&argument| open_type_parameters(argument))
                .collect::<Vec<_>>(),
        ),
        _ => ty,
    }
}

/// Whether two declarations are each at least as specific as the other, the only relation in
/// which Kotlin's omitted-default and vararg discrimination may choose between them. Each side's
/// type parameters are open variables while the other side is checked against it, so
/// `(Int) -> T1` and `(Int) -> T2` are equally specific; type arguments are compared in full, so
/// `(Int) -> String` and `(Int) -> Int` are not.
pub(crate) fn declarations_equally_specific(
    src: &dyn SymbolSource,
    (left_receiver, left): (Option<Ty>, &[Ty]),
    (right_receiver, right): (Option<Ty>, &[Ty]),
) -> bool {
    let left = left_receiver
        .iter()
        .chain(left)
        .copied()
        .collect::<Vec<_>>();
    let right = right_receiver
        .iter()
        .chain(right)
        .copied()
        .collect::<Vec<_>>();
    let at_least_as_specific = |specific: Ty, general: Ty| {
        specific == general
            || super::resolution_subtype(src, specific, open_type_parameters(general))
    };
    left.len() == right.len()
        && left
            .iter()
            .zip(&right)
            .all(|(&l, &r)| at_least_as_specific(l, r) && at_least_as_specific(r, l))
}

/// Whether `left` strictly beats `right` in the shape tie-break that follows parameter specificity.
///
/// A fixed arity beats a vararg even when the fixed declaration omits more defaults. Fewer omitted
/// defaults then choose between declarations with the same vararg status. Callers apply this only
/// when the two declarations are equally specific, so a more specific parameter type is never
/// discarded for omitting a default or for being a vararg.
pub(crate) fn fixed_arity_then_fewer_omitted_defaults(
    left_fixed: bool,
    left_omitted: usize,
    right_fixed: bool,
    right_omitted: usize,
) -> bool {
    match (left_fixed, right_fixed) {
        (true, false) => true,
        (false, true) => false,
        _ => left_omitted < right_omitted,
    }
}

/// Drop each declaration that another, equally specific one beats in the shape tie-break. A
/// candidate's shape is its fixed-arity status, its omitted defaults and the parameter types its
/// source arguments map to, or `None` when one of them is unmapped.
pub(crate) fn retain_fixed_arity_among_equally_specific<T>(
    src: &dyn SymbolSource,
    candidates: &mut Vec<T>,
    shape: impl Fn(&T) -> (bool, usize, Option<Vec<Ty>>),
) {
    let shapes = candidates.iter().map(shape).collect::<Vec<_>>();
    let beaten = |(fixed, omitted, parameters): &(bool, usize, Option<Vec<Ty>>)| {
        shapes.iter().any(|(other_fixed, other_omitted, other)| {
            fixed_arity_then_fewer_omitted_defaults(*other_fixed, *other_omitted, *fixed, *omitted)
                && matches!((other, parameters), (Some(other), Some(parameters))
                    if declarations_equally_specific(src, (None, other), (None, parameters)))
        })
    };
    let kept = shapes
        .iter()
        .map(|shape| !beaten(shape))
        .collect::<Vec<_>>();
    let mut index = 0;
    candidates.retain(|_| {
        index += 1;
        kept[index - 1]
    });
}

/// Retain declarations after semantic specificity, then apply non-genericity only as a tiebreaker.
/// Value shapes arrive aligned to source arguments; an extension's resolved declared receiver is a
/// separate leading position. Named/default/vararg mapping is never reconstructed here.
pub(crate) fn retain_most_specific_declarations<T>(
    src: &dyn SymbolSource,
    intersection_receiver: Option<Ty>,
    candidates: &mut Vec<T>,
    shape: impl Fn(&T) -> (Option<Ty>, &[Ty], bool, Option<TypeName>),
) {
    if candidates.len() < 2 {
        return;
    }
    let declarations = candidates.iter().map(&shape).collect::<Vec<_>>();
    let receivers = declarations
        .iter()
        .map(|(receiver, _, _, _)| *receiver)
        .collect::<Vec<_>>();
    let parameter_shapes = declarations
        .iter()
        .map(|(_, parameters, _, _)| *parameters)
        .collect::<Vec<_>>();
    let generic = declarations
        .iter()
        .map(|(_, _, generic, _)| *generic)
        .collect::<Vec<_>>();
    let retained = declaration_maxima(src, &receivers, &parameter_shapes, &generic)
        .into_iter()
        .collect::<crate::fx_hash::HashSet<_>>();
    let mut index = 0;
    candidates.retain(|_| {
        let keep = retained.contains(&index);
        index += 1;
        keep
    });
    retain_earliest_intersection_member(src, intersection_receiver, candidates, |candidate| {
        let (_, parameters, _, owner) = shape(candidate);
        owner.map(|owner| (owner, parameters.to_vec()))
    });
}

/// The candidates kotlinc's overload resolution keeps after ranking by applicability: those of the
/// best rank, and any of a lower rank that no higher-ranked candidate beats by declaration. A
/// candidate with a better rank outranks another only where its declaration is also the more
/// specific one, so incomparable declarations (`f(Any, Int)` beside `f(String, Number)`) stay
/// together for the specificity and ambiguity steps. Returns indices into `candidates`.
pub(crate) fn retain_not_outranked<T, R: Ord + Copy>(
    src: &dyn SymbolSource,
    candidates: &[T],
    rank: impl Fn(&T) -> R,
    shape: impl Fn(&T) -> (Option<Ty>, &[Ty], bool, Option<TypeName>),
) -> Vec<usize> {
    let Some(best) = candidates.iter().map(&rank).max() else {
        return Vec::new();
    };
    (0..candidates.len())
        .filter(|&index| {
            let entry = &candidates[index];
            rank(entry) == best
                || !candidates.iter().enumerate().any(|(other_index, other)| {
                    if other_index == index || rank(other) <= rank(entry) {
                        return false;
                    }
                    let mut pair = vec![other, entry];
                    // Only a strictly more specific declaration outranks: genericity is a tiebreaker
                    // between equally specific declarations, never a reason to drop a candidate here.
                    retain_most_specific_declarations(src, None, &mut pair, |candidate| {
                        let (receiver, parameters, _, owner) = shape(candidate);
                        (receiver, parameters, false, owner)
                    });
                    if pair.len() == 1 {
                        return std::ptr::eq(pair[0], other);
                    }
                    // Declarations the classifier comparison cannot tell apart are decided by the
                    // exact-fit rank, as the argument shapes (a spread `Array<out T>` against
                    // `Array<out Any>`) are finer than the classifiers.
                    let (receiver, parameters, ..) = shape(entry);
                    let (other_receiver, other_parameters, ..) = shape(other);
                    equally_specific(
                        src,
                        &classifier_shape(receiver, parameters, false),
                        &classifier_shape(other_receiver, other_parameters, false),
                    )
                })
        })
        .collect()
}

/// Retain only the most specific callable declarations in `candidates` using declaration
/// specificity and the non-genericity tiebreaker.
pub(crate) fn retain_most_specific_functions(
    src: &dyn SymbolSource,
    candidates: Vec<FunctionInfo>,
) -> Vec<FunctionInfo> {
    if candidates.len() <= 1 {
        return candidates;
    }
    let mut contenders = candidates
        .into_iter()
        .map(|candidate| {
            let generic = candidate
                .generic_sig
                .as_ref()
                .is_some_and(|signature| !signature.formals.is_empty());
            let parameters = candidate.semantic_params().into_owned();
            (candidate, parameters, generic)
        })
        .collect::<Vec<_>>();
    retain_most_specific_declarations(
        src,
        None,
        &mut contenders,
        |(candidate, parameters, generic)| {
            let receiver = candidate
                .is_extension()
                .then(|| candidate.semantic_receiver())
                .flatten();
            let member_owner = (candidate.kind == crate::libraries::FnKind::Member)
                .then_some(candidate.callable.owner);
            (receiver, parameters.as_slice(), *generic, member_owner)
        },
    );
    contenders
        .into_iter()
        .map(|(candidate, _, _)| candidate)
        .collect()
}

struct ApplicableExtension {
    candidate: usize,
    receiver: Option<Ty>,
    supplied: Vec<Ty>,
    generic: bool,
}

/// Resolve equal instantiated shapes after a receiver-call pass has proved applicability.
pub(super) fn retain_equivalent_applicable_extensions(
    source: &dyn SymbolSource,
    candidates: &mut Vec<(Vec<Ty>, &FunctionInfo)>,
    arguments: &[super::CallArgKind],
    at_least_as_specific: impl Fn(usize, Ty, Ty) -> bool,
) {
    if candidates.len() < 2 {
        return;
    }
    let supplied = arguments
        .iter()
        .enumerate()
        .filter_map(|(slot, argument)| (!argument.is_omitted_default()).then_some(slot))
        .collect::<Vec<_>>();
    if supplied.is_empty() {
        return;
    }
    let equivalent = |left: &[Ty], right: &[Ty]| {
        supplied.iter().all(|&slot| {
            at_least_as_specific(slot, left[slot], right[slot])
                && at_least_as_specific(slot, right[slot], left[slot])
        })
    };
    let open = crate::types::TyParamBindings::default();
    let mut entries = Vec::new();
    // This caller's common argument slots are already in value-parameter order. An expanded
    // vararg is a different mapping and remains with the vararg selector's own comparison.
    for (index, (applied, candidate)) in candidates.iter().enumerate() {
        if !candidate.is_extension()
            || candidate.call_sig.vararg
            || applied.len() != arguments.len()
        {
            continue;
        }
        let signature = candidate.semantic_signature();
        let context = candidate.context_count.min(signature.params.len());
        let declared = &signature.params[context..];
        if declared.len() != arguments.len() {
            continue;
        }
        let receiver = signature
            .receiver
            .map(|ty| crate::types::ty_subst(ty, &open));
        let params = supplied
            .iter()
            .map(|&slot| crate::types::ty_subst(declared[slot], &open))
            .collect::<Vec<_>>();
        entries.push(ApplicableExtension {
            candidate: index,
            receiver,
            supplied: params,
            generic: !signature.formals.is_empty(),
        });
    }
    let mut groups: Vec<Vec<&ApplicableExtension>> = Vec::new();
    for entry in &entries {
        let applied = &candidates[entry.candidate].0;
        if let Some(group) = groups
            .iter_mut()
            .find(|group| equivalent(applied, &candidates[group[0].candidate].0))
        {
            group.push(entry);
        } else {
            groups.push(vec![entry]);
        }
    }
    let mut keep = vec![true; candidates.len()];
    for mut group in groups {
        if group.len() < 2 {
            continue;
        }
        for entry in &group {
            keep[entry.candidate] = false;
        }
        retain_most_specific_declarations(source, None, &mut group, |entry| {
            (entry.receiver, &entry.supplied, entry.generic, None)
        });
        for entry in group {
            keep[entry.candidate] = true;
        }
    }
    let mut keep = keep.into_iter();
    candidates.retain(|_| keep.next().expect("one verdict per candidate"));
}

/// Several intersection components can contribute one member slot, including inherited
/// declarations with distinct default arguments. Specificity does not choose among them. The
/// canonical component order is the type's identity, so the earliest component whose hierarchy
/// declares the slot supplies the call, defaults included.
/// A real overload family — different parameter shapes, or two survivors on that earliest
/// component — stays intact for the ordinary ambiguity diagnostic.
fn retain_earliest_intersection_member<T>(
    src: &dyn SymbolSource,
    receiver: Option<Ty>,
    candidates: &mut Vec<T>,
    member: impl Fn(&T) -> Option<(TypeName, Vec<Ty>)>,
) {
    if candidates.len() < 2 {
        return;
    }
    let Some(parts) = receiver.and_then(super::hierarchy_projection::intersection_components)
    else {
        return;
    };
    let shapes = candidates.iter().map(&member).collect::<Vec<_>>();
    let Some(parameters) = shapes
        .first()
        .and_then(|shape| shape.as_ref().map(|(_, parameters)| parameters.clone()))
    else {
        return;
    };
    if shapes.iter().any(|shape| {
        shape
            .as_ref()
            .is_none_or(|(_, candidate_parameters)| candidate_parameters != &parameters)
    }) {
        return;
    }
    let owners = shapes
        .iter()
        .filter_map(|shape| shape.as_ref().map(|(owner, _)| *owner))
        .collect::<Vec<_>>();
    let Some(preferred) = parts.iter().find_map(|part| {
        let reachable = super::hierarchy_projection::receiver_hierarchy(src, *part)
            .into_iter()
            .filter_map(|(applied, depth)| {
                let owner = applied.kotlin_class_internal()?;
                owners.contains(&owner).then_some((owner, depth))
            })
            .collect::<Vec<_>>();
        let nearest = reachable.iter().map(|(_, depth)| *depth).min()?;
        Some(
            reachable
                .into_iter()
                .filter_map(|(owner, depth)| (depth == nearest).then_some(owner))
                .collect::<crate::fx_hash::HashSet<_>>(),
        )
    }) else {
        return;
    };
    let mut index = 0;
    candidates.retain(|_| {
        let keep = shapes[index]
            .as_ref()
            .is_some_and(|(owner, _)| preferred.contains(owner));
        index += 1;
        keep
    });
}

/// kotlinc's second most-specific pass (`discriminateGenerics`): when declarations are left tied,
/// a non-generic one is more specific than a generic one, and two generic ones are incomparable.
/// A generic declaration that a call instantiates to a non-generic one's parameters (`make<T>(T)`
/// and `make(Int)` for `make(0)`) therefore loses to it instead of making the call ambiguous.
pub(super) fn discriminate_generics<T: Copy>(
    selection: super::overload_selection::CandidateSelectionWithTies<T>,
    generic: impl Fn(T) -> bool,
) -> super::overload_selection::CandidateSelectionWithTies<T> {
    use super::overload_selection::CandidateSelectionWithTies;
    let CandidateSelectionWithTies::Ambiguous(tied) = selection else {
        return selection;
    };
    if tied.iter().all(|&candidate| !generic(candidate)) {
        return CandidateSelectionWithTies::Ambiguous(tied);
    }
    let non_generic = tied
        .iter()
        .copied()
        .filter(|&candidate| !generic(candidate))
        .collect::<Vec<_>>();
    match non_generic.as_slice() {
        [] => CandidateSelectionWithTies::Ambiguous(tied),
        [selected] => CandidateSelectionWithTies::Selected(*selected),
        _ => CandidateSelectionWithTies::Ambiguous(non_generic),
    }
}
