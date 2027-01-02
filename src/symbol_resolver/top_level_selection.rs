//! Overload selection over one top-level callable family.
//!
//! A family is selected under one argument list when every declaration maps the source arguments
//! to the same parameters; otherwise each declaration carries its own mapping and the family is
//! compared in source-argument order ([`super::separately_mapped_selection`]). Both forms run
//! applicability, `@LowPriorityInOverloadResolution`, integer-literal adaptation and specificity.

use super::declaration_specificity::{
    discriminate_generics, retain_fixed_arity_among_equally_specific,
    unique_by_declaration_specificity,
};
use super::overload_selection::low_priority_candidate;
use super::separately_mapped_selection::{
    select_separately_mapped, MappedDeclaration, SeparatelyMapped,
};
use super::*;

/// One declaration instantiated for the call under its own arguments.
struct Instantiated<'a> {
    function: &'a FunctionInfo,
    args: &'a [CallArgKind],
    /// The arguments as this declaration's applicability reads them: a lambda literal's inputs
    /// carry the bindings its own formals received.
    fit_args: std::borrow::Cow<'a, [CallArgKind]>,
    call: Option<&'a CandidateCall>,
    params: Vec<Ty>,
    ret: Ty,
    bindings: GSigBinds,
}

/// A top-level family's selection. An ambiguous one keeps the tied declarations, in family order,
/// so the ambiguity can name them.
pub(crate) enum TopLevelSelection<T> {
    None,
    Selected(T),
    Ambiguous(Vec<FunctionInfo>),
}

/// An internal failure while normalizing a selected callable back to its source declaration.
pub(super) enum TopLevelSelectionError {
    UnpairedDefaultBridge,
}

impl<T> TopLevelSelection<T> {
    /// The selected declaration; a call no declaration accepts, or an ambiguous one, has none.
    pub(crate) fn selected(self) -> Option<T> {
        match self {
            Self::Selected(selected) => Some(selected),
            Self::None | Self::Ambiguous(_) => None,
        }
    }
}

/// Kotlin's internal `@Exact` is a declaration-site applicability constraint. After the callable's
/// type parameters are fixed (explicitly, or inferred from this call), an annotated parameter admits
/// only the same semantic type—not an ordinary subtype.
fn top_level_exact_parameters_admit(
    candidate: &FunctionInfo,
    args: &[CallArgKind],
    type_args: &[Ty],
) -> bool {
    if !candidate.call_sig.exact_params.iter().any(|exact| *exact) {
        return true;
    }
    let signature = candidate.semantic_signature();
    let mut bindings = seeded_gsig_binds(&signature, type_args);
    if type_args.is_empty() {
        for (index, (&parameter, argument)) in signature
            .params
            .iter()
            .skip(candidate.context_count)
            .zip(args)
            .enumerate()
        {
            if !candidate
                .call_sig
                .parameter_contributes_to_inference(index + candidate.context_count)
            {
                continue;
            }
            if argument.is_omitted_default() {
                continue;
            }
            unify_inferred_ty(parameter, argument.ty(), &mut bindings);
        }
    }
    signature
        .params
        .iter()
        .skip(candidate.context_count)
        .zip(args)
        .enumerate()
        .all(|(index, (&parameter, argument))| {
            if argument.is_omitted_default() {
                return true;
            }
            candidate.call_sig.parameter_admits(
                index + candidate.context_count,
                ty_subst(parameter, &bindings),
                argument.ty(),
            )
        })
}

impl SymbolResolver<'_> {
    /// Select from one top-level family under `arguments`. Distinguishes a call no declaration
    /// accepts from an ambiguous one.
    pub(crate) fn select_top_level_candidates(
        &self,
        name: &str,
        candidates: Vec<FunctionInfo>,
        arguments: FamilyArguments<'_>,
        type_args: &[Ty],
        expected: Option<Ty>,
        include_invisible: bool,
    ) -> TopLevelSelection<(FunctionInfo, LibraryCallable)> {
        self.resolve_top_level_candidates_checked(
            name,
            candidates,
            arguments,
            type_args,
            expected,
            include_invisible,
        )
        .unwrap_or(TopLevelSelection::None)
    }

    /// Select from one top-level family while distinguishing an unpaired default-bridge realization
    /// from genuine non-applicability.
    pub(super) fn resolve_top_level_candidates_checked(
        &self,
        name: &str,
        candidates: Vec<FunctionInfo>,
        arguments: FamilyArguments<'_>,
        type_args: &[Ty],
        expected: Option<Ty>,
        include_invisible: bool,
    ) -> Result<TopLevelSelection<(FunctionInfo, LibraryCallable)>, TopLevelSelectionError> {
        let functions = FunctionSet {
            overloads: candidates,
        };
        let (selected, callable) = match self.pick_top_level_with_visibility(
            name,
            &functions,
            arguments,
            type_args,
            expected,
            include_invisible,
        ) {
            TopLevelSelection::Selected(selected) => selected,
            TopLevelSelection::None => return Ok(TopLevelSelection::None),
            TopLevelSelection::Ambiguous(tied) => return Ok(TopLevelSelection::Ambiguous(tied)),
        };
        if let Some(selected) = selected {
            return Ok(TopLevelSelection::Selected((selected, callable)));
        }
        // A default bridge is a provider-owned physical callable rather than one of the projected
        // source candidates above: it carries its realization's coordinates (`HttpClient$default`
        // and the bridge descriptor), so pair it back to the base declaration whose realization it
        // is. An ordinary selection carries its exact candidate identity out of the overload
        // engine and still matches by its own coordinates.
        let selected = functions.top_level().find(|candidate| {
            candidate.callable.owner == callable.owner
                && candidate.callable.name == callable.name
                && candidate.callable.descriptor == callable.descriptor
                || (callable.default_call
                    && candidate
                        .callable
                        .default_realization
                        .as_deref()
                        .is_some_and(|realization| {
                            realization.owner == callable.owner
                                && realization.name == callable.physical_name()
                                && realization.descriptor == callable.descriptor
                        }))
        });
        match selected {
            Some(selected) => Ok(TopLevelSelection::Selected((selected.clone(), callable))),
            None => Err(TopLevelSelectionError::UnpairedDefaultBridge),
        }
    }

    /// Whether a single already-instantiated top-level candidate admits its mapped arguments.
    fn candidate_is_applicable(&self, candidate: &Instantiated<'_>) -> bool {
        let fits = |p: &Ty, a: &CallArgKind| a.fits_parameter(self.lib, &self.src, *p);
        let adapts = |p: &Ty, a: &CallArgKind, _i: usize| a.adapts_integer_literal_to(*p);
        let Instantiated {
            function: o,
            fit_args: args,
            params,
            ..
        } = candidate;
        fixed_parameter_shape(params, args, |_, parameter, argument| {
            fits(parameter, argument)
        })
        .is_some()
            || omitted_parameter_shape(params, args, |position, parameter, argument| {
                fits(parameter, argument) || adapts(parameter, argument, position)
            })
            .is_some()
            || candidate_vararg_shape(o, params, args, |position, parameter, argument| {
                fits(parameter, argument) || adapts(parameter, argument, position)
            })
            .is_some()
    }

    /// Instantiate a candidate only when it is visible (unless `include_invisible`), matches any
    /// explicit type arguments, satisfies `@Exact`, and maps this call's arguments.
    fn instantiate_admitted_candidate<'b>(
        &self,
        name: &str,
        candidate: &'b FunctionInfo,
        (args, call): (&'b [CallArgKind], Option<&'b CandidateCall>),
        type_args: &[Ty],
        expected: Option<Ty>,
        include_invisible: bool,
    ) -> Option<Instantiated<'b>> {
        if !(include_invisible || self.non_member_callable_accessible(candidate)) {
            return None;
        }
        if !candidate
            .semantic_signature()
            .admits_explicit_type_arguments(type_args.len())
        {
            return None;
        }
        if !top_level_exact_parameters_admit(candidate, args, type_args) {
            return None;
        }
        self.instantiate(name, candidate, args, call, type_args, expected)
    }

    /// Whether any visible candidate in a mapped family admits its non-postponed (typed) arguments
    /// when postponed arguments are replaced by `CallArgKind::OmittedDefault`.
    pub(super) fn family_admits_typed_arguments(
        &self,
        name: &str,
        candidates: &[FunctionInfo],
        arguments: &[CallArgKind],
        type_args: &[Ty],
    ) -> bool {
        let typed_only = arguments
            .iter()
            .map(|argument| match argument {
                CallArgKind::LambdaLiteral(_) => CallArgKind::OmittedDefault,
                CallArgKind::Typed(ty) if *ty == Ty::Error => CallArgKind::OmittedDefault,
                other => other.clone(),
            })
            .collect::<Vec<_>>();
        candidates.iter().any(|candidate| {
            candidate.kind == FnKind::TopLevel
                && self
                    .instantiate_admitted_candidate(
                        name,
                        candidate,
                        (&typed_only, None),
                        type_args,
                        None,
                        false,
                    )
                    .is_some_and(|instantiated| self.candidate_is_applicable(&instantiated))
        })
    }

    /// Select from a family one scope-tower level at a time, nearest first: the first level whose
    /// selection is not empty owns the call, so a farther declaration never competes with a nearer
    /// applicable one on specificity, and a nearer level whose declarations do not apply leaves the
    /// call to the next.
    pub(super) fn pick_top_level_with_visibility(
        &self,
        name: &str,
        fs: &FunctionSet,
        arguments: FamilyArguments<'_>,
        type_args: &[Ty],
        expected: Option<Ty>,
        include_invisible: bool,
    ) -> TopLevelSelection<(Option<FunctionInfo>, LibraryCallable)> {
        let level = super::scope_level_callables::scope_level;
        let mut admitted = (0..fs.overloads.len()).collect::<Vec<_>>();
        let source = match arguments {
            FamilyArguments::Shared(args) => args,
            FamilyArguments::PerCandidate { source, .. } => source,
        };
        CallArgKind::retain_spread_candidates(source, &mut admitted, |&index| {
            fs.overloads[index].call_sig.vararg
        });
        let mut levels = admitted
            .iter()
            .map(|&index| level(&fs.overloads[index]))
            .collect::<Vec<_>>();
        levels.sort_unstable();
        levels.dedup();
        if levels.len() <= 1 && admitted.len() == fs.overloads.len() {
            return self.pick_top_level_at_level(
                name,
                fs,
                arguments,
                type_args,
                expected,
                include_invisible,
            );
        }
        for nearest in levels {
            let members = admitted
                .iter()
                .copied()
                .filter(|&index| level(&fs.overloads[index]) == nearest)
                .collect::<Vec<_>>();
            let functions = FunctionSet {
                overloads: members
                    .iter()
                    .map(|&index| fs.overloads[index].clone())
                    .collect(),
            };
            let calls;
            let arguments = match arguments {
                FamilyArguments::Shared(args) => FamilyArguments::Shared(args),
                FamilyArguments::PerCandidate { calls: all, source } => {
                    calls = members
                        .iter()
                        .map(|&index| all[index].clone())
                        .collect::<Vec<_>>();
                    FamilyArguments::PerCandidate {
                        calls: &calls,
                        source,
                    }
                }
            };
            match self.pick_top_level_at_level(
                name,
                &functions,
                arguments,
                type_args,
                expected,
                include_invisible,
            ) {
                TopLevelSelection::None => {}
                selection => return selection,
            }
        }
        TopLevelSelection::None
    }

    fn pick_top_level_at_level(
        &self,
        name: &str,
        fs: &FunctionSet,
        arguments: FamilyArguments<'_>,
        type_args: &[Ty],
        expected: Option<Ty>,
        include_invisible: bool,
    ) -> TopLevelSelection<(Option<FunctionInfo>, LibraryCallable)> {
        let candidates: Vec<(&FunctionInfo, &[CallArgKind], Option<&CandidateCall>)> =
            match &arguments {
                FamilyArguments::Shared(args) => fs.top_level().map(|o| (o, *args, None)).collect(),
                FamilyArguments::PerCandidate { calls, .. } => fs
                    .overloads
                    .iter()
                    .zip(calls.iter())
                    .filter(|(o, _)| o.kind == FnKind::TopLevel)
                    .map(|(o, call)| (o, call.args.as_slice(), Some(call)))
                    .collect(),
            };
        let mut parsed: Vec<Instantiated<'_>> = candidates
            .into_iter()
            .filter_map(|(o, args, call)| {
                self.instantiate_admitted_candidate(
                    name,
                    o,
                    (args, call),
                    type_args,
                    expected,
                    include_invisible,
                )
            })
            .collect();
        let fits = |p: &Ty, a: &CallArgKind| a.fits_parameter(self.lib, &self.src, *p);
        let adapts = |p: &Ty, a: &CallArgKind, _i: usize| a.adapts_integer_literal_to(*p);

        // Kotlin removes low-priority declarations only when an ordinary declaration is actually
        // applicable. Do that once, before specificity, so every exact/literal/default/vararg branch
        // below sees one coherent candidate tier.
        let low_priority = |candidate: &Instantiated<'_>| {
            low_priority_candidate(
                &self.src,
                candidate.function,
                &candidate.params,
                &candidate.fit_args,
            )
        };
        if parsed
            .iter()
            .any(|candidate| !low_priority(candidate) && self.candidate_is_applicable(candidate))
        {
            parsed.retain(|candidate| !low_priority(candidate));
        }

        let pick = match arguments {
            FamilyArguments::Shared(args) => {
                match self.pick_shared(&parsed, args, &fits, &adapts) {
                    CandidateSelectionWithTies::Selected(pick) => Some(pick),
                    CandidateSelectionWithTies::Ambiguous(tied) => return tied_declarations(tied),
                    CandidateSelectionWithTies::None => {
                        let arg_tys: Vec<Ty> = args.iter().map(CallArgKind::ty).collect();
                        if let Some(c) = self
                            .select_top_level_default_callable(name, &arg_tys, type_args, expected)
                        {
                            crate::trace_compiler!(
                                "resolve",
                                "top-level {name} args={arg_tys:?} -> {}.{}{} default inline={:?}",
                                c.owner.render(),
                                c.name,
                                c.descriptor,
                                c.inline
                            );
                            return TopLevelSelection::Selected((None, c));
                        }
                        None
                    }
                }
            }
            FamilyArguments::PerCandidate { source, .. } => {
                let entries = parsed
                    .iter()
                    .map(|entry| SeparatelyMapped {
                        function: entry.function,
                        params: &entry.params,
                        args: &entry.fit_args,
                        call: entry
                            .call
                            .expect("a separately mapped family carries every declaration's call"),
                    })
                    .collect::<Vec<_>>();
                match select_separately_mapped(
                    &self.src,
                    &entries,
                    source,
                    self.eager_lambda_results,
                    &fits,
                    &adapts,
                ) {
                    CandidateSelectionWithTies::Selected(pick) => Some(&parsed[pick]),
                    CandidateSelectionWithTies::Ambiguous(tied) => {
                        return tied_declarations(
                            tied.into_iter().map(|pick| &parsed[pick]).collect(),
                        )
                    }
                    CandidateSelectionWithTies::None => None,
                }
            }
        };
        let Some(Instantiated {
            function: o,
            args,
            params,
            ret,
            bindings,
            ..
        }) = pick
        else {
            return TopLevelSelection::None;
        };
        let c = &o.callable;
        let mut vararg_elem = None;
        let ret_ty = o
            .generic_sig
            .as_ref()
            .map(|gsig| {
                vararg_elem = instantiate_vararg_element(&self.src, gsig, params, args, bindings);
                instantiate_signature_result(
                    &self.src,
                    gsig,
                    bindings,
                    UnboundSpecialization::Preserve,
                )
            })
            .unwrap_or(*ret);
        // The signature owns post-substitution behavior, so every provider and callable origin
        // reaches the same realization path after ordinary inference. A suspend callable's physical
        // `Object` result is not its source return; its generic metadata remains authoritative too.
        let ret_ty = o.ret.apply(
            o.generic_sig
                .as_ref()
                .map_or(ret_ty, |sig| sig.apply_return_policy(self.lib, ret_ty)),
        );

        crate::trace_compiler!(
            "resolve",
            "top-level {name} args={:?} -> {}.{}{} inline={:?}",
            args.iter().map(CallArgKind::ty).collect::<Vec<_>>(),
            c.owner.render(),
            c.name,
            c.descriptor,
            c.inline
        );
        let callable = LibraryCallable {
            // A function with leading CONTEXT parameters emits the FULL parameter list (context
            // included) so the lowerer can prepend the implicit context sources; the matched
            // `params` were value-only for arity purposes. Without context, the matched list is
            // the full list (platform-nullability applied).
            params: if o.context_count > 0 {
                c.params.clone()
            } else {
                params.clone().into()
            },
            ret: ret_ty,
            physical_ret: *ret,
            default_call: false,
            vararg_elem,
            vararg_index: vararg_elem.and(o.call_sig.vararg_index),
            ..c.clone()
        };
        TopLevelSelection::Selected((Some((*o).clone()), callable))
    }

    /// Drop the separately mapped declarations that an equally specific one beats in the shape
    /// tie-break: a fixed arity, then fewer omitted defaults.
    pub(crate) fn retain_preferred_mapped<T>(
        &self,
        candidates: &mut Vec<T>,
        shape: impl Fn(&T) -> (bool, usize, Option<Vec<Ty>>),
    ) {
        retain_fixed_arity_among_equally_specific(&self.src, candidates, shape);
    }

    /// The declaration final selection takes among `mappings`, each a declaration with its own
    /// arguments and the source argument each parameter takes.
    pub(crate) fn choose_among_mappings(
        &self,
        name: &str,
        mappings: &[MappedDeclaration<'_>],
        source: &[CallArgKind],
        type_args: &[Ty],
    ) -> Option<FunctionInfo> {
        let calls = mappings
            .iter()
            .map(|mapped| CandidateCall::from_slots(mapped.args, mapped.slots, source.len()))
            .collect::<Vec<_>>();
        let (selected, _) = self
            .select_top_level_candidates(
                name,
                mappings
                    .iter()
                    .map(|mapped| mapped.function.clone())
                    .collect(),
                FamilyArguments::PerCandidate {
                    calls: &calls,
                    source,
                },
                type_args,
                None,
                false,
            )
            .selected()?;
        Some(selected)
    }

    /// Infer one declaration's type arguments from its own arguments and instantiate its value
    /// parameters. `None` when the inferred bindings break a bound.
    fn instantiate<'a>(
        &self,
        name: &str,
        o: &'a FunctionInfo,
        args: &'a [CallArgKind],
        call: Option<&'a CandidateCall>,
        type_args: &[Ty],
        expected: Option<Ty>,
    ) -> Option<Instantiated<'a>> {
        // Exact/default probes see ordinary runtime types; `args` separately drives adaptation.
        let arg_tys: Vec<Ty> = args.iter().map(|arg| arg.ty()).collect();
        let semantic = o.semantic_signature();
        let mut bindings = seeded_gsig_binds(&semantic, type_args);
        let value_count = semantic.params.len().saturating_sub(o.context_count);
        let inferred = infer_generic_call_bindings_from_symbols(
            &self.src,
            &semantic,
            args.iter()
                .enumerate()
                .filter_map(|(argument_index, argument)| {
                    if argument.is_omitted_default() {
                        return None;
                    }
                    let value_parameter = value_parameter_of_argument(
                        o.call_sig
                            .vararg_index
                            .map(|vararg| vararg.saturating_sub(o.context_count)),
                        value_count,
                        args.len(),
                        argument_index,
                    )?;
                    let parameter = o.context_count + value_parameter;
                    let declared = *semantic.params.get(parameter)?;
                    let whole_array = argument.is_spread();
                    let expected = if o.call_sig.vararg_index == Some(parameter) && !whole_array {
                        declared.array_read_elem().unwrap_or(declared)
                    } else {
                        declared
                    };
                    Some((
                        parameter,
                        argument.inference_type(&self.src, expected),
                        whole_array,
                    ))
                }),
            o.call_sig.vararg_index,
        );
        bindings.bind_missing(inferred);
        if let Some(expected) = expected {
            if let Some(inferred_return) = infer_generic_return_bindings_from_symbols(
                &self.src,
                &semantic,
                expected,
                |actual, bound| resolution_subtype(&self.src, actual, bound),
            ) {
                for (formal, actual) in inferred_return {
                    bindings.entry(formal).or_insert(actual);
                }
            }
        }
        if !generic_bindings_satisfy_bounds(&semantic, &bindings, |actual, bound| {
            resolution_subtype(&self.src, actual, bound)
        }) {
            crate::trace_compiler!(
                "resolve",
                "reject top-level candidate {}: bindings={:?}, bounds={:?}",
                name,
                bindings,
                semantic.formal_bounds
            );
            return None;
        }
        let params = apply_platform_call_parameter_nullability(
            instantiate_signature_parameters(
                &self.src,
                &semantic,
                &bindings,
                UnboundSpecialization::Preserve,
            ),
            &o.call_sig.platform_nullable_params,
            &arg_tys,
            o.call_sig.vararg,
        );
        // Leading CONTEXT parameters are supplied implicitly by the caller, never
        // positionally — matching and arity checks see only the value parameters.
        let value_params = params[o.context_count.min(params.len())..].to_vec();
        let fit_args = if args.iter().any(CallArgKind::is_lambda_literal) {
            std::borrow::Cow::Owned(
                args.iter()
                    .map(|argument| {
                        argument.with_lambda_inputs_instantiated(|input| {
                            instantiate_slot(
                                &self.src,
                                Some(&semantic),
                                input,
                                &bindings,
                                TypePosition::In,
                                UnboundSpecialization::Preserve,
                            )
                        })
                    })
                    .collect(),
            )
        } else {
            std::borrow::Cow::Borrowed(args)
        };
        Some(Instantiated {
            function: o,
            args,
            fit_args,
            call,
            params: value_params,
            ret: o.callable.ret,
            bindings,
        })
    }

    /// A family under one shared mapping: an exact match, then integer-literal adaptation, then
    /// the most specific fixed shape, then the most specific vararg shape, parameter by parameter.
    fn pick_shared<'p, 'a>(
        &self,
        parsed: &'p [Instantiated<'a>],
        args: &[CallArgKind],
        fits: &dyn Fn(&Ty, &CallArgKind) -> bool,
        adapts: &dyn Fn(&Ty, &CallArgKind, usize) -> bool,
    ) -> CandidateSelectionWithTies<&'p Instantiated<'a>> {
        let exact = |adapted: bool| {
            move |candidate: &&Instantiated<'_>| {
                candidate.params.len() == args.len()
                    && candidate
                        .params
                        .iter()
                        .zip(args)
                        .all(|(parameter, argument)| {
                            *parameter == argument.type_for(*parameter)
                                && (adapted
                                    || !argument.adapts_integer_literal_to(parameter.non_null()))
                        })
            }
        };
        // A generic declaration the call instantiates to a non-generic one's parameters is the
        // less specific of the two (`discriminate_generics`). Only an argument's own type decides
        // that here: integer-literal adaptation (`maxOf(1, 2)` against `maxOf(Long, Long)`) is the
        // next step's choice.
        if let Some(exact) = parsed
            .iter()
            .filter(exact(false))
            .find(|candidate| !is_generic(candidate.function))
            .or_else(|| parsed.iter().find(exact(true)))
        {
            return CandidateSelectionWithTies::Selected(exact);
        }
        let generic = |candidate: &Instantiated<'_>| is_generic(candidate.function);
        match discriminate_generics(
            integer_literal_overload_with_ties(
                parsed.iter().map(|entry| (entry.params.clone(), entry)),
                args,
                |_, param, arg| fits(param, arg),
                |_position, left, right, arg| {
                    parameter_at_least_as_specific(&self.src, left, right, arg)
                        || resolution_subtype(&self.src, left, right)
                },
                |_, _| false,
            ),
            generic,
        ) {
            CandidateSelectionWithTies::None => {}
            selection => return selection,
        }
        let resolve_declaration_tie =
            |selection: CandidateSelectionWithTies<&'p Instantiated<'a>>| match selection {
                CandidateSelectionWithTies::Ambiguous(tied) => {
                    match unique_by_declaration_specificity(
                        &self.src,
                        &tied,
                        |entry| entry.function,
                        args.len(),
                    ) {
                        Some(selected) => CandidateSelectionWithTies::Selected(selected),
                        None => CandidateSelectionWithTies::Ambiguous(tied),
                    }
                }
                other => other,
            };
        match resolve_declaration_tie(discriminate_generics(
            unique_most_specific_with_conflicts_and_ties(
                parsed.iter().filter_map(|entry| {
                    fixed_parameter_shape(&entry.params, &entry.fit_args, |_, param, arg| {
                        fits(param, arg)
                    })
                    .map(|shape| (shape, entry))
                }),
                |_, left, right| resolution_subtype(&self.src, left, right),
                |_, _| false,
            ),
            generic,
        )) {
            CandidateSelectionWithTies::None => {}
            selection => return selection,
        }
        resolve_declaration_tie(discriminate_generics(
            unique_most_specific_with_conflicts_and_ties(
                parsed.iter().filter_map(|entry| {
                    candidate_vararg_shape(
                        entry.function,
                        &entry.params,
                        &entry.fit_args,
                        |i, param, arg| fits(param, arg) || adapts(param, arg, i),
                    )
                    .map(|shape| (shape, entry))
                }),
                |_, left, right| resolution_subtype(&self.src, left, right),
                |_, _| false,
            ),
            generic,
        ))
    }
}

/// Whether a declaration declares type parameters of its own.
fn is_generic(function: &FunctionInfo) -> bool {
    !function.semantic_signature().formals.is_empty()
}

/// The declarations an ambiguous selection left tied.
fn tied_declarations<T>(tied: Vec<&Instantiated<'_>>) -> TopLevelSelection<T> {
    TopLevelSelection::Ambiguous(
        tied.into_iter()
            .map(|entry| entry.function.clone())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::SymbolResolver;
    use crate::libraries::{
        EmptySymbolSource, FnKind, FunctionInfo, GenericReturnPolicy, GenericSig, LibraryCallable,
    };
    use crate::symbol_resolver::CallArgKind;
    use crate::types::{Ty, TyParamName};

    fn generic_lazy_overload(formal: &str, first_param: Ty, descriptor: &str) -> FunctionInfo {
        let bound = Ty::nullable(Ty::obj("kotlin/Any"));
        let tp = Ty::ty_param(formal, bound);
        let init = Ty::fun(Vec::new(), tp);
        let ret = Ty::obj_args("kotlin/Lazy", &[tp]);
        let callable = LibraryCallable::library(
            "kotlin/LazyKt",
            "lazy",
            vec![first_param, init],
            ret,
            ret,
            descriptor,
        );
        let mut info = FunctionInfo::plain(FnKind::TopLevel, None, callable);
        info.generic_sig = Some(GenericSig {
            formals: vec![TyParamName::new(formal)],
            formal_bounds: vec![Vec::new()],
            receiver: None,
            params: vec![first_param, init],
            ret,
            return_policy: GenericReturnPolicy::Exact,
        });
        info
    }

    #[test]
    fn postponed_lambda_top_level_overloads_with_distinct_formals_use_declaration_specificity() {
        let mode_ty = Ty::obj("kotlin/LazyThreadSafetyMode");
        let any_nullable = Ty::nullable(Ty::obj("kotlin/Any"));
        let mode_overload = generic_lazy_overload(
            "\0metadata-tp:110",
            mode_ty,
            "(Lkotlin/LazyThreadSafetyMode;Lkotlin/jvm/functions/Function0;)Lkotlin/Lazy;",
        );
        let lock_overload = generic_lazy_overload(
            "\0metadata-tp:111",
            any_nullable,
            "(Ljava/lang/Object;Lkotlin/jvm/functions/Function0;)Lkotlin/Lazy;",
        );

        let resolver = SymbolResolver::new(&EmptySymbolSource);
        let args = [
            CallArgKind::Typed(mode_ty),
            CallArgKind::LambdaLiteral(Ty::fun(Vec::new(), Ty::Error)),
        ];
        let (selected, _) = resolver
            .select_top_level_function_candidates(
                "lazy",
                vec![lock_overload, mode_overload],
                &args,
                &[],
            )
            .expect("declaration specificity picks the mode overload over Any?");
        assert_eq!(
            selected.callable.descriptor,
            "(Lkotlin/LazyThreadSafetyMode;Lkotlin/jvm/functions/Function0;)Lkotlin/Lazy;"
        );
    }
}
