//! The constructor overload selection chose, together with the classifier facts that choice
//! already had. Later result inference reads this record and does not open another classifier
//! or symbol source.

use super::generic_inference::constrain_constructor_result;
use super::{
    infer_generic_call_bindings_from_symbols, seeded_gsig_binds, unify_inferred_ty, CallArgKind,
    GSigBinds, SelectedConstructorCall,
};
use crate::libraries::{GenericSig, LibraryMember, LibraryType};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TyParamName, TypeName};

/// The semantic declaration and classifier-owned generic facts selected as one resolver decision.
#[derive(Clone, Debug)]
pub struct SelectedConstructorDeclaration {
    pub(crate) declaration: LibraryMember,
    pub(crate) type_parameters: crate::types::TypeParameters<Vec<Vec<Ty>>>,
    /// Direct supertypes with this classifier's formals still symbolic.
    pub(crate) supertype_templates: Vec<Ty>,
}

pub(super) fn select_constructor_call(
    lib: &dyn crate::libraries::SemanticPlatform,
    src: &dyn crate::symbol_source::SymbolSource,
    internal: TypeName,
    args: &[super::CallArgKind],
) -> Option<SelectedConstructorCall> {
    let classifier = src.classifier(internal)?;
    super::select_constructor_call_from_type(lib, src, internal, &classifier, args)
}

pub(super) fn constructor_solver_signature(
    signature: &GenericSig,
    classifier: &LibraryType,
) -> GenericSig {
    let mut signature = signature.clone();
    // A constructor's JVM/Kotlin callable signature generally lists only constructor-owned
    // formals; occurrences of the owning CLASS's parameters remain in its value-parameter types.
    // Make those finalized classifier declarations explicit to the shared solver. Otherwise it
    // correctly treats `T` as an enclosing, non-inferable variable and leaves `Box(1)` at `T`.
    let mut formals = TyParamName::all(&classifier.type_parameters.type_params);
    let mut formal_bounds = classifier.type_parameters.type_param_bounds.clone();
    for (ordinal, formal) in signature.formals.iter().enumerate() {
        if formals.contains(formal) {
            continue;
        }
        formals.push(*formal);
        formal_bounds.push(
            signature
                .formal_bounds
                .get(ordinal)
                .cloned()
                .unwrap_or_default(),
        );
    }
    signature.formals = formals;
    signature.formal_bounds = formal_bounds;
    signature
}

pub(super) fn specialized_constructor_params(
    src: &dyn SymbolSource,
    member: &LibraryMember,
    classifier: &LibraryType,
    args: &[CallArgKind],
    type_args: &[Ty],
) -> Vec<Ty> {
    let Some(signature) = member
        .generic_sig
        .as_ref()
        .filter(|signature| signature.params.len() == member.params.len())
    else {
        return member.params.clone();
    };
    let signature = constructor_solver_signature(signature, classifier);
    let mut bindings = seeded_gsig_binds(&signature, type_args);
    let inference_inputs = signature.params.iter().zip(args).enumerate().filter_map(
        |(parameter_index, (&parameter, argument))| {
            let mapped_whole_vararg_array = member.call_sig.vararg_index == Some(parameter_index)
                && argument.ty().array_elem().is_some()
                && parameter.array_elem().is_some()
                && !argument.is_spread();
            (argument.contributes_type_to_inference() && !mapped_whole_vararg_array).then(|| {
                (
                    parameter_index,
                    argument.inference_type(src, parameter),
                    argument.is_spread(),
                )
            })
        },
    );
    let inferred = infer_generic_call_bindings_from_symbols(
        src,
        &signature,
        inference_inputs,
        member.call_sig.vararg_index,
    );
    // Signature-graph constructor calls and Pass-2 body calls consume the same lower/upper
    // constraint solution. Explicit arguments remain fixed through the shared merge operation.
    super::merge_generic_bindings_from(Some(src), &signature, type_args, &mut bindings, inferred);
    // A mapped named argument at a vararg slot is a whole-array input even without `*`.
    if member.call_sig.vararg_index.is_some() {
        for (&parameter, argument) in signature.params.iter().zip(args) {
            if argument.is_omitted_default() || argument.is_lambda_literal() {
                continue;
            }
            if argument.ty().array_elem().is_some()
                && parameter.array_elem().is_some()
                && !argument.is_spread()
            {
                super::unify_inferred_ty_with_source(
                    src,
                    parameter,
                    argument.type_for(parameter),
                    &mut bindings,
                );
            }
        }
    }
    signature
        .params
        .iter()
        // Preserve any still-unbound formal in the contextual function shape until the checked
        // call contributes its result constraint.
        .map(|parameter| super::ty_subst_keep_unbound(*parameter, &bindings))
        .collect()
}

pub(super) fn complete_constructor_result_bindings(
    src: &dyn SymbolSource,
    declaration: &LibraryMember,
    signature: &GenericSig,
    classifier: &LibraryType,
    args: &[CallArgKind],
    bindings: &mut GSigBinds,
) {
    // Recover classifier arguments already specialized by overload selection first.
    for (declared, applied) in signature.params.iter().zip(&declaration.params) {
        unify_inferred_ty(*declared, *applied, bindings);
    }
    // Collect any remaining bindings from the checked argument expressions. Keep already-selected
    // and explicit bindings authoritative: this second channel fills only unresolved formals.
    let solver_signature = constructor_solver_signature(signature, classifier);
    let completed_argument_bindings = infer_generic_call_bindings_from_symbols(
        src,
        &solver_signature,
        solver_signature
            .params
            .iter()
            .zip(args)
            .enumerate()
            .filter_map(|(parameter_index, (declared, argument))| {
                let whole_array = argument.is_spread()
                    || (declaration.call_sig.vararg_index == Some(parameter_index)
                        && argument.ty().array_elem().is_some()
                        && declared.array_elem().is_some());
                (argument.contributes_type_to_inference() && argument.ty() != Ty::Error).then(
                    || {
                        (
                            parameter_index,
                            argument.inference_type(src, *declared),
                            whole_array,
                        )
                    },
                )
            }),
        declaration.call_sig.vararg_index,
    );
    for formal in &classifier.type_parameters.type_params {
        if !bindings.contains_key(formal.as_str()) {
            if let Some(argument) = completed_argument_bindings.get(formal.as_str()).copied() {
                bindings.insert(TyParamName::new(formal), argument);
            }
        }
    }
}

/// Select the constructor declaration best matching `args` after specializing against `type_args`.
pub(crate) fn select_constructor_declaration_from_type_with_type_arguments(
    lib: &dyn crate::libraries::SemanticPlatform,
    src: &dyn SymbolSource,
    classifier: &LibraryType,
    args: &[CallArgKind],
    type_args: &[Ty],
) -> Option<LibraryMember> {
    let classifier_bindings = classifier
        .type_parameters
        .type_params
        .iter()
        .map(TyParamName::from)
        .zip(type_args.iter().copied())
        .collect::<GSigBinds>();
    let candidates = classifier
        .constructors
        .iter()
        .map(|constructor| {
            let mut declaration = constructor.clone();
            declaration.params =
                specialized_constructor_params(src, constructor, classifier, args, type_args);
            if !classifier_bindings.is_empty() {
                declaration.params = declaration
                    .params
                    .iter()
                    .map(|parameter| super::ty_subst_keep_unbound(*parameter, &classifier_bindings))
                    .collect();
            }
            // Overload selection below runs with `type_args = &[]`; clearing `generic_sig`
            // keeps `specialized_params` from overwriting the already-specialized lambda slots
            // back to open class formals.
            declaration.generic_sig = None;
            declaration
        })
        .collect::<Vec<_>>();
    let selected =
        super::best_callable_member_overload(lib, src, candidates.iter(), "<init>", args, &[])?;
    let index = candidates
        .iter()
        .position(|candidate| std::ptr::eq(candidate, selected))?;
    let mut result = selected.clone();
    result.generic_sig = classifier.constructors[index].generic_sig.clone();
    Some(result)
}

pub(crate) fn capture(
    declaration: LibraryMember,
    classifier: &LibraryType,
) -> SelectedConstructorDeclaration {
    SelectedConstructorDeclaration {
        declaration,
        type_parameters: classifier.type_parameters.clone(),
        supertype_templates: classifier.supertype_templates.clone(),
    }
}

/// Result of a constructor whose classifier is not in the frontend class table. Explicit type
/// arguments stay on the selected declaration. An empty application takes its arguments from the
/// expected type, including when that type is a direct supertype (`HashMap()` as `MutableMap<K, V>`).
pub(crate) fn unlisted_constructor_type(
    source: &dyn crate::symbol_source::SymbolSource,
    selected: &SelectedConstructorDeclaration,
    owner: TypeName,
    explicit_type_arguments: &[Ty],
    expected: Option<Ty>,
) -> Ty {
    if explicit_type_arguments.is_empty() {
        if let Some(result) = result_from_expected(source, selected, owner, expected) {
            return result;
        }
        if expected.is_none() {
            if let Some(open) = open_constructor_result(selected, owner) {
                return open;
            }
        }
    }
    let member = &selected.declaration;
    if member.ret.obj_internal() == Some(owner) {
        member.ret
    } else {
        Ty::obj_name(owner)
    }
}

/// The arguments of a source class's constructor result. Nothing in a constructor call with no
/// explicit arguments and no expected type can solve the classifier's variables (`L()` for
/// `class L<E>`): they stay open for the enclosing call, as for a classifier outside the class
/// table, instead of completing from their bounds before that call has constrained them. Any other
/// variable takes its binding, then its declared bound.
pub(crate) fn constructor_result_arguments(
    selected: &SelectedConstructorDeclaration,
    owner: TypeName,
    formals: &[String],
    bounds: &[Ty],
    bindings: &GSigBinds,
    keeps_open: bool,
) -> Vec<Ty> {
    let open = keeps_open
        .then(|| open_constructor_result(selected, owner))
        .flatten();
    formals
        .iter()
        .enumerate()
        .map(|(index, formal)| {
            open.and_then(|open| open.type_args().get(index).copied())
                .or_else(|| bindings.get(formal.as_str()).copied())
                .unwrap_or_else(|| {
                    bounds
                        .get(index)
                        .copied()
                        .filter(|bound| *bound != Ty::Error)
                        .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")))
                })
        })
        .collect()
}

fn open_constructor_result(
    selected: &SelectedConstructorDeclaration,
    owner: TypeName,
) -> Option<Ty> {
    let formals = selected.type_parameters.type_params.as_slice();
    if formals.is_empty() {
        return None;
    }
    let formal_names = crate::types::TyParamName::all(formals);
    let params = selected
        .declaration
        .generic_sig
        .as_ref()
        .map_or(selected.declaration.params.as_slice(), |sig| {
            sig.params.as_slice()
        });
    if params
        .iter()
        .any(|param| crate::types::ty_mentions_param(*param, &formal_names))
    {
        return None;
    }
    if selected
        .type_parameters
        .type_param_bounds
        .iter()
        .flatten()
        .any(|bound| crate::types::ty_mentions_param(*bound, &formal_names))
    {
        return None;
    }
    let any_nullable = Ty::nullable(Ty::obj("kotlin/Any"));
    let arguments = formals
        .iter()
        .enumerate()
        .map(|(index, formal)| {
            let bound = selected
                .type_parameters
                .type_param_bounds
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .filter(|bound| *bound != Ty::Error)
                .unwrap_or(any_nullable);
            Ty::ty_param(formal, bound)
        })
        .collect::<Vec<_>>();
    Some(Ty::obj_args_name(owner, &arguments))
}

fn result_from_expected(
    source: &dyn crate::symbol_source::SymbolSource,
    selected: &SelectedConstructorDeclaration,
    owner: TypeName,
    expected: Option<Ty>,
) -> Option<Ty> {
    let formals = selected.type_parameters.type_params.as_slice();
    if formals.is_empty() {
        return None;
    }
    let mut bindings = GSigBinds::default();
    constrain_constructor_result(owner, formals, expected, &mut bindings);
    if !complete(formals, &bindings) {
        bind_direct_supertype(selected, expected, &mut bindings);
    }
    if !complete(formals, &bindings) {
        super::generic_inference::seed_unbound_constructor_result_from_symbols(
            source,
            owner,
            formals,
            &selected.type_parameters.type_param_bounds,
            expected,
            &mut bindings,
        );
    }
    if !complete(formals, &bindings) {
        return None;
    }
    let arguments = formals
        .iter()
        .map(|formal| bindings.get(formal.as_str()).copied().expect("complete"))
        .collect::<Vec<_>>();
    Some(Ty::obj_args_name(owner, &arguments))
}

fn complete(formals: &[String], bindings: &GSigBinds) -> bool {
    formals
        .iter()
        .all(|formal| bindings.contains_key(formal.as_str()))
}

fn bind_direct_supertype(
    selected: &SelectedConstructorDeclaration,
    expected: Option<Ty>,
    bindings: &mut GSigBinds,
) {
    let Some(expected) = expected.map(Ty::non_null) else {
        return;
    };
    let Some(expected_owner) = expected.obj_internal() else {
        return;
    };
    let expected_args = expected.type_args();
    let Some(template) = selected.supertype_templates.iter().find(|template| {
        template
            .non_null()
            .obj_internal()
            .is_some_and(|owner| owner == expected_owner)
    }) else {
        return;
    };
    for (formal, actual) in template
        .non_null()
        .type_args()
        .iter()
        .copied()
        .zip(expected_args.iter().copied())
    {
        if actual.is_star_projection() {
            continue;
        }
        let (TyKind::TyParam(name, _) | TyKind::Var(name, _)) = formal.non_null().kind() else {
            continue;
        };
        bindings
            .entry(crate::types::TyParamName::new(&name))
            .or_insert(actual.projection_inner().unwrap_or(actual));
    }
}

/// Infer a class's own formals from the arguments of one of its constructors, through the same
/// constraint system calls use: a projected argument and an invariant one that constrain one
/// formal (`SearchParameters<out B>` beside `PairBox<B, R>`) meet in that variable under the
/// source hierarchy. An argument that is `None` (a nested call still awaiting its parameter)
/// contributes nothing.
pub(crate) fn infer_class_formals(
    source: &dyn SymbolSource,
    (formals, formal_bounds): (&[String], &[Vec<Ty>]),
    parameters: &[Ty],
    arguments: Vec<Option<Ty>>,
) -> super::GSigBinds {
    let signature = GenericSig {
        formals: formals.iter().map(TyParamName::from).collect(),
        formal_bounds: formal_bounds.to_vec(),
        receiver: None,
        params: parameters.to_vec(),
        ret: Ty::Unit,
        return_policy: Default::default(),
    };
    super::infer_generic_call_bindings_from_symbols(
        source,
        &signature,
        arguments
            .into_iter()
            .enumerate()
            .filter_map(|(index, argument)| Some((index, argument?, false))),
        None,
    )
}

pub(crate) fn bind_alias_constructor_result(
    source: &dyn crate::symbol_source::SymbolSource,
    formals: &[String],
    expansion: Ty,
    underlying_result: Ty,
    argument: Option<Ty>,
    expected: Option<Ty>,
) -> Option<(Ty, Option<Box<[Ty]>>)> {
    /// The call site the typealias constructor binding's variables belong to. No source call owns
    /// them, and alias expansion binding never publishes a solution; its compilation sentinel is
    /// distinct from `COMPARISON_SITE` (`u64::MAX`).
    const ALIAS_CONSTRUCTOR_SITE: crate::types::CallSiteIdentity = crate::types::CallSiteIdentity {
        compilation: u64::MAX - 1,
        file: u32::MAX,
        call: u32::MAX,
    };
    let variables = super::CallSiteVariableMap::for_call(formals, ALIAS_CONSTRUCTOR_SITE);
    let instantiated_expansion = variables.instantiate_type(expansion);
    let mut raw_bindings = GSigBinds::default();
    super::unify_ty(instantiated_expansion, underlying_result, &mut raw_bindings);
    if let (Some(argument), Some(sam)) = (
        argument,
        super::semantic_sam_signature(source, instantiated_expansion),
    ) {
        let parameter = Ty::fun_with_shape(
            sam.params,
            sam.ret,
            sam.context_count,
            sam.has_receiver,
            sam.suspend,
        );
        super::unify_ty(parameter, argument, &mut raw_bindings);
    }
    if let Some(expected) = expected.filter(|expected| !expected.is_ty_param()) {
        super::unify_ty(instantiated_expansion, expected, &mut raw_bindings);
    }
    let bindings = variables.declared_bindings(raw_bindings);
    let formal_names = crate::types::TyParamName::all(formals);
    if formal_names.iter().enumerate().any(|(index, name)| {
        crate::types::ty_mentions_param(expansion, std::slice::from_ref(name))
            && !bindings.contains_key(formals[index].as_str())
    }) {
        return None;
    }
    let result = crate::types::ty_subst_formals(expansion, formals, &bindings);
    let arguments = formals
        .iter()
        .map(|formal| bindings.get(formal.as_str()).copied())
        .collect::<Option<Box<[Ty]>>>();
    Some((result, arguments))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::LibraryMember;
    use crate::types::type_name;
    use crate::types::TypeParameters;

    #[test]
    fn an_expected_direct_supertype_fills_an_unlisted_constructor() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let owner = type_name("java/util/HashMap");
        let map = type_name("kotlin/collections/MutableMap");
        let mut declaration =
            LibraryMember::new("<init>".into(), Vec::new(), Ty::Unit, "()V".into());
        declaration.owner = Some(owner);
        declaration.ret = Ty::obj_args_name(owner, &[any, any]);
        let selected = SelectedConstructorDeclaration {
            declaration,
            type_parameters: TypeParameters::invariant(
                vec!["K".to_string(), "V".to_string()],
                vec![vec![any], vec![any]],
            ),
            supertype_templates: vec![Ty::obj_args_name(
                map,
                &[Ty::ty_param("K", any), Ty::ty_param("V", any)],
            )],
        };
        assert_eq!(
            unlisted_constructor_type(
                &crate::libraries::EmptySymbolSource,
                &selected,
                owner,
                &[],
                Some(Ty::obj_args_name(map, &[Ty::Int, Ty::String])),
            ),
            Ty::obj_args_name(owner, &[Ty::Int, Ty::String])
        );
    }

    #[test]
    fn unlisted_constructor_keeps_unconstrained_formals_open_without_expected_type() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let owner = type_name("java/util/HashMap");
        let type_parameters = TypeParameters::invariant(
            vec!["K".to_string(), "V".to_string()],
            vec![vec![any], vec![any]],
        );

        let mut no_arg = LibraryMember::new("<init>".into(), Vec::new(), Ty::Unit, "()V".into());
        no_arg.owner = Some(owner);
        no_arg.ret = Ty::obj_args_name(owner, &[any, any]);
        let no_arg_selected = SelectedConstructorDeclaration {
            declaration: no_arg,
            type_parameters: type_parameters.clone(),
            supertype_templates: Vec::new(),
        };
        assert_eq!(
            unlisted_constructor_type(
                &crate::libraries::EmptySymbolSource,
                &no_arg_selected,
                owner,
                &[],
                None,
            ),
            Ty::obj_args_name(owner, &[Ty::ty_param("K", any), Ty::ty_param("V", any)]),
        );

        let map = type_name("kotlin/collections/Map");
        let map_param = Ty::obj_args_name(map, &[Ty::ty_param("K", any), Ty::ty_param("V", any)]);
        let mut from_map = LibraryMember::new(
            "<init>".into(),
            vec![map_param],
            Ty::Unit,
            "(Ljava/util/Map;)V".into(),
        );
        from_map.owner = Some(owner);
        from_map.ret = Ty::obj_args_name(owner, &[any, any]);
        let from_map_selected = SelectedConstructorDeclaration {
            declaration: from_map,
            type_parameters,
            supertype_templates: Vec::new(),
        };
        assert_eq!(
            unlisted_constructor_type(
                &crate::libraries::EmptySymbolSource,
                &from_map_selected,
                owner,
                &[],
                None,
            ),
            Ty::obj_args_name(owner, &[any, any]),
        );
    }

    #[test]
    fn an_expected_in_projected_supertype_fills_an_unlisted_constructor() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let owner = type_name("java/util/HashMap");
        let map = type_name("kotlin/collections/MutableMap");
        let mut declaration =
            LibraryMember::new("<init>".into(), Vec::new(), Ty::Unit, "()V".into());
        declaration.owner = Some(owner);
        declaration.ret = Ty::obj_args_name(owner, &[any, any]);
        let selected = SelectedConstructorDeclaration {
            declaration,
            type_parameters: TypeParameters::invariant(
                vec!["K".to_string(), "V".to_string()],
                vec![vec![any], vec![any]],
            ),
            supertype_templates: vec![Ty::obj_args_name(
                map,
                &[Ty::ty_param("K", any), Ty::ty_param("V", any)],
            )],
        };
        let mutable_list_of_string =
            Ty::obj_args_name(type_name("kotlin/collections/MutableList"), &[Ty::String]);
        let expected = Ty::obj_args_name(
            map,
            &[Ty::in_projection(Ty::String), mutable_list_of_string],
        );
        assert_eq!(
            unlisted_constructor_type(
                &crate::libraries::EmptySymbolSource,
                &selected,
                owner,
                &[],
                Some(expected),
            ),
            Ty::obj_args_name(owner, &[Ty::String, mutable_list_of_string]),
        );
    }

    #[test]
    fn unlisted_self_bounded_constructor_preserves_starred_result_without_expected_type() {
        let owner = type_name("fixtures/Fluent");
        let self_param = Ty::ty_param(
            "S",
            Ty::obj_args_name(owner, &[Ty::nullable(Ty::obj("kotlin/Any"))]),
        );
        let self_bound = Ty::obj_args_name(owner, &[self_param]);
        let completed_ret = Ty::obj_args_name(
            owner,
            &[Ty::out_projection(Ty::obj_args_name(
                owner,
                &[Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))],
            ))],
        );
        let mut declaration = LibraryMember::new(
            "<init>".into(),
            vec![Ty::String],
            Ty::Unit,
            "(Ljava/lang/String;)V".into(),
        );
        declaration.owner = Some(owner);
        declaration.ret = completed_ret;
        let selected = SelectedConstructorDeclaration {
            declaration,
            type_parameters: TypeParameters::invariant(
                vec!["S".to_string()],
                vec![vec![self_bound]],
            ),
            supertype_templates: Vec::new(),
        };
        assert_eq!(
            unlisted_constructor_type(
                &crate::libraries::EmptySymbolSource,
                &selected,
                owner,
                &[],
                None,
            ),
            completed_ret,
        );
    }
}
