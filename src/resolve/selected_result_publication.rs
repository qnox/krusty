//! Provider-neutral declaration/result shape of one selected call.
//!
//! Publication sidecars consume this boundary after overload selection. They do not match call
//! origins independently or reopen a declaration to recover its generic result.

use super::ResolvedCall;
use crate::fx_hash::HashMap;
use crate::libraries::{
    FunctionInfo, GenericSig, LibraryCallable, LibraryMember, PropertyInfo, TypeEnhancement,
};
use crate::types::{Ty, TyKind, TypeName};

pub(super) fn whole_array_arguments(
    arguments: &[crate::fir::ResolvedSigCallArgument<'_>],
) -> Box<[bool]> {
    arguments
        .iter()
        .map(|argument| argument.spread || argument.name.is_some())
        .collect()
}

#[derive(Clone, Copy)]
pub(super) enum DispatchBinding {
    /// The call's checked explicit receiver supplies the declaring classifier's arguments.
    Explicit(TypeName),
    /// A selected implicit receiver already carries its semantic type.
    Implicit { owner: TypeName, actual: Ty },
}

/// Declaration-owned result facts normalized from every [`ResolvedCall`] variant once.
pub(super) struct SelectedResultTarget<'a> {
    pub(super) signature: Option<&'a GenericSig>,
    pub(super) declared: Ty,
    pub(super) dispatch: Option<DispatchBinding>,
    pub(super) receiver_parameter: bool,
    /// `None` for call kinds that do not participate in Java enhancement propagation.
    pub(super) enhancement: Option<(&'a TypeEnhancement, bool)>,
}

#[derive(Clone, Copy)]
pub(super) enum StarProjectionPolicy {
    /// Flexible publication retains the readable upper-bound shape recorded for a star.
    Descend,
    /// Enhanced nullability cannot bind a callable formal through an unknown star argument.
    Stop,
}

fn declared_result(
    signature: Option<&GenericSig>,
    selected: Ty,
    declared: Option<Ty>,
    enhanced: &crate::libraries::EnhancedResult,
) -> (Ty, Option<TypeName>) {
    if let Some((owner, declared)) = enhanced.declared {
        return (declared, Some(owner));
    }
    (
        signature
            .map(|signature| signature.ret)
            .or(declared)
            .unwrap_or(selected),
        None,
    )
}

/// Declaration-owned result facts retained after compact-signature call selection.  The compact
/// graph evaluates ordinary Kotlin types first; declaration publication later replays only the
/// selected declaration's generic relationship over the already-evaluated receiver and arguments.
/// No spelling or overload candidate survives in this record.
#[derive(Clone, Debug)]
pub(super) struct CompactSelectedResultPublication {
    signature: Option<GenericSig>,
    declared: Ty,
    selected: Ty,
    receiver: Option<Ty>,
    enhancement: TypeEnhancement,
    arguments: Box<[Option<CompactPublicationArgument>]>,
    /// The call's written type arguments, in the selected declaration's formal order (empty when
    /// the call wrote none). They fix the declaration's substitution as written.
    explicit_type_arguments: Box<[Ty]>,
    /// The typealias the selected declaration spelled its result through. kotlinc's call result
    /// carries that abbreviation, so an inferred declaration result reached through it records
    /// the alias.
    result_alias: Option<crate::libraries::DeclaredResultAlias>,
    /// The selected declaration's value parameters under the selection's solved substitution,
    /// position for position with `signature.params`. They carry the solved type arguments even
    /// where no operand's own type does (`tagged(Child(), Base())` solves `T := Base`).
    selected_parameters: Box<[Ty]>,
    /// The classifier declaring the selected member, whose type parameters a result alias may
    /// mention (`fun taggedOf(): Tagged<T>` in `class Store<T>`).
    declaring_owner: Option<TypeName>,
}

/// A selection's normalized declaration signature together with the parameters selection
/// instantiated from it, index for index. Both come from the one selected declaration, so a
/// supplied context prefix or an extension receiver is either absent from both or present in both.
pub(super) struct SelectedSignature {
    pub(super) signature: Option<GenericSig>,
    pub(super) parameters: Box<[Ty]>,
}

impl SelectedSignature {
    /// `selected` with the parameters `callable`, its instantiation at this call, gives it.
    pub(super) fn of_call(selected: &FunctionInfo, callable: &LibraryCallable) -> Self {
        Self {
            signature: selected.generic_sig.clone(),
            parameters: selected.applied_layout(&callable.params).into(),
        }
    }

    /// `selected` with the value parameters selection instantiated. The context prefix it
    /// supplied separately keeps the declaration's own types.
    pub(super) fn with_supplied_context(selected: &FunctionInfo, values: &[Ty]) -> Self {
        let declared = selected.semantic_params();
        let context = &declared[..selected.context_count.min(declared.len())];
        Self {
            signature: selected.generic_sig.clone(),
            parameters: context.iter().chain(values).copied().collect(),
        }
    }

    /// The getter of a selected extension property, read with no value arguments.
    pub(super) fn of_getter(property: &PropertyInfo) -> Self {
        Self {
            signature: property.getter.generic_sig.as_deref().cloned(),
            parameters: property.semantic_getter_params().into(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct CompactPublicationArgument {
    parameter: u32,
    vararg_element: bool,
}

impl CompactSelectedResultPublication {
    /// Discharge captures when moving a selected signature out of its operand solver.
    pub(super) fn remove_solver_local_captures(&mut self) {
        let publish = |ty: Ty| {
            let ty = ty.approximate_captures();
            debug_assert!(!ty.mentions_capture());
            ty
        };
        self.declared = publish(self.declared);
        self.selected = publish(self.selected);
        self.receiver = self.receiver.map(publish);
        for parameter in &mut self.selected_parameters {
            *parameter = publish(*parameter);
        }
        if let Some(signature) = &mut self.signature {
            signature.receiver = signature.receiver.map(publish);
            signature.ret = publish(signature.ret);
            for ty in signature
                .params
                .iter_mut()
                .chain(signature.formal_bounds.iter_mut().flatten())
            {
                *ty = publish(*ty);
            }
        }
    }

    /// The selected generic signature when the call left a result-only formal open: no explicit
    /// type arguments and a formal only the result names.
    pub(super) fn open_result_signature(&self) -> Option<&GenericSig> {
        self.signature.as_ref().filter(|signature| {
            self.explicit_type_arguments.is_empty()
                && crate::symbol_resolver::has_result_only_formal(signature)
        })
    }

    /// The expectation under which this call is checked again beside `sibling` when it left a
    /// result-only formal open, read through the symbols of `scope`'s file.
    pub(super) fn open_result_expectation(
        &self,
        table: &super::SymbolTable,
        scope: crate::fir::SignatureScope,
        sibling: crate::fir::ResolvedTy,
    ) -> Option<crate::fir::ResolvedTy> {
        let signature = self.open_result_signature()?;
        let module = crate::module_symbols::ModuleSymbols::for_file(table, scope.source.raw());
        let source = crate::symbol_source::CompositeSource::new(vec![
            &module as &dyn crate::symbol_source::SymbolSource,
            &*table.libraries as &dyn crate::symbol_source::SymbolSource,
        ]);
        let expectation = crate::symbol_resolver::generic_return_expectation_from_sibling(
            &source,
            signature,
            sibling.get(),
            |actual, bound| crate::symbol_resolver::resolution_subtype(&source, actual, bound),
        )?;
        crate::fir::ResolvedTy::new(expectation).ok()
    }

    pub(super) fn with_selected(mut self, selected: Ty) -> Self {
        self.selected = selected;
        self
    }

    /// The abbreviations the written type arguments `written` carry (one per formal, in order) at
    /// each place the declaration's result mentions that formal. A mention below a nullable, a
    /// function type or a projection is not reachable by argument indices and is left out.
    pub(super) fn written_type_argument_abbreviations(
        &self,
        written: &[Option<crate::fir::ResolvedTypeAbbreviation>],
    ) -> Vec<crate::fir::ResolvedTypeAbbreviation> {
        fn mentions(
            ty: Ty,
            formal: crate::types::TyParamName,
            path: &mut Vec<u32>,
            out: &mut Vec<(Box<[u32]>, bool)>,
        ) {
            let is_formal = |ty: Ty| matches!(ty.kind(), TyKind::TyParam(name, _) | TyKind::Var(name, _) if name == formal);
            match ty.kind() {
                _ if is_formal(ty) => out.push((path.as_slice().into(), false)),
                TyKind::Nullable(inner) if is_formal(inner) => {
                    out.push((path.as_slice().into(), true));
                }
                TyKind::Obj(_, arguments) => {
                    for (index, argument) in arguments.iter().enumerate() {
                        path.push(index as u32);
                        mentions(*argument, formal, path, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
        let Some(signature) = &self.signature else {
            return Vec::new();
        };
        let mut abbreviations = Vec::new();
        for (formal, written) in signature.formals.iter().zip(written) {
            let Some(written) = written else {
                continue;
            };
            let mut found = Vec::new();
            mentions(self.declared, *formal, &mut Vec::new(), &mut found);
            for (argument_path, marked_nullable) in found {
                abbreviations.push(crate::fir::ResolvedTypeAbbreviation {
                    argument_path,
                    marked_nullable: written.marked_nullable || marked_nullable,
                    ..written.clone()
                });
            }
        }
        abbreviations
    }

    /// The selection with the typealias application its source declaration's published signature
    /// spells the result through, when the candidate itself carried none.
    pub(super) fn with_result_alias(
        mut self,
        alias: Option<crate::libraries::DeclaredResultAlias>,
    ) -> Self {
        self.result_alias = self.result_alias.or(alias);
        self
    }

    /// The declaration's result alias application with the declaration's type parameters bound
    /// the way this selection bound them: through the `receiver`, the `arguments` in source
    /// order, and the result it produced. `None` when the declaration spelled no alias, or a
    /// parameter the alias mentions stays unbound.
    pub(super) fn applied_result_alias(
        &self,
        receiver: Option<Ty>,
        arguments: &[Ty],
        declaring_self: impl FnOnce(TypeName) -> Option<Ty>,
        view: impl FnMut(Ty, TypeName) -> Option<(Ty, Vec<Ty>)>,
    ) -> Option<crate::libraries::DeclaredResultAlias> {
        let declared = self.result_alias?;
        let (formals, _) = self.formals();
        let formal_bounds = self
            .signature
            .as_ref()
            .map_or(&[][..], |signature| signature.formal_bounds.as_slice());
        let declaring_self = self.declaring_owner.and_then(declaring_self);
        let mut constraints = Vec::new();
        // Solved parameters come first. A narrower argument cannot override the selection.
        if let Some(signature) = &self.signature {
            if signature.params.len() != self.selected_parameters.len() {
                return None;
            }
            constraints.extend(
                signature
                    .params
                    .iter()
                    .copied()
                    .zip(self.selected_parameters.iter().copied()),
            );
        }
        constraints.push((self.declared, self.selected));
        constraints.extend(self.receiver.zip(receiver));
        constraints.extend(declaring_self.zip(receiver));
        if let Some(signature) = &self.signature {
            constraints.extend(arguments.iter().zip(&self.arguments).filter_map(
                |(&actual, binding)| {
                    let binding = binding.as_ref()?;
                    let &parameter = signature.params.get(binding.parameter as usize)?;
                    let declared = if binding.vararg_element {
                        parameter.array_read_elem().unwrap_or(parameter)
                    } else {
                        parameter
                    };
                    Some((declared, actual))
                },
            ));
        }
        let explicit = self.signature.iter().flat_map(|signature| {
            signature
                .formals
                .iter()
                .copied()
                .zip(self.explicit_type_arguments.iter().copied())
                .filter(|&(_, argument)| argument != Ty::Error)
        });
        let (formals, bindings) = bind_result_alias_arguments(
            formals,
            formal_bounds,
            declaring_self,
            constraints,
            explicit,
            view,
        );
        let mut mentioned = Vec::new();
        for argument in declared.arguments().iter() {
            collect_type_parameters(*argument, &mut mentioned);
        }
        let unbound = mentioned.iter().any(|parameter| {
            formals.contains(parameter) && !bindings.contains_key(parameter.as_str())
        });
        (!unbound).then(|| {
            declared.substituted(|application| crate::types::ty_subst(application, &bindings))
        })
    }

    /// The type parameters selection binds: the callable's own, then those of its declared
    /// receiver that the callable does not declare.
    fn formals(
        &self,
    ) -> (
        Vec<crate::types::TyParamName>,
        Vec<crate::types::TyParamName>,
    ) {
        let callable_formals = self
            .signature
            .as_ref()
            .map(|signature| signature.formals.clone())
            .unwrap_or_default();
        let mut receiver_formals = Vec::new();
        if let Some(receiver) = self.receiver {
            collect_type_parameters(receiver, &mut receiver_formals);
        }
        receiver_formals.retain(|formal| !callable_formals.contains(formal));
        let mut formals = callable_formals;
        for formal in &receiver_formals {
            if !formals.contains(formal) {
                formals.push(*formal);
            }
        }
        (formals, receiver_formals)
    }

    pub(super) fn callable(
        callable: &LibraryCallable,
        selection: SelectedSignature,
        parameter_by_argument: Box<[Option<u32>]>,
        whole_array_arguments: Box<[bool]>,
        explicit_type_arguments: Box<[Ty]>,
    ) -> Self {
        let (declared, _) = declared_result(
            selection.signature.as_ref(),
            callable.ret,
            callable.declared_ret,
            &callable.enhanced_result,
        );
        Self {
            receiver: selection
                .signature
                .as_ref()
                .and_then(|signature| signature.receiver),
            signature: selection.signature,
            declared,
            selected: callable.ret,
            enhancement: callable.enhanced_result.marks.clone(),
            arguments: publication_arguments(
                parameter_by_argument.as_ref(),
                callable.vararg_index,
                whole_array_arguments.as_ref(),
            ),
            explicit_type_arguments,
            result_alias: callable.result_alias,
            selected_parameters: selection.parameters,
            declaring_owner: Some(callable.owner),
        }
    }

    /// The publication of an extension selected through a receiver: `parameters` are the value
    /// parameters selection instantiated, `result` the result it produced.
    pub(super) fn extension(
        selected: &FunctionInfo,
        result: Ty,
        parameters: &[Ty],
        parameter_by_argument: Box<[Option<u32>]>,
        whole_array_arguments: Box<[bool]>,
        explicit_type_arguments: Box<[Ty]>,
    ) -> Self {
        let mut callable = selected.callable.clone();
        callable.ret = result;
        Self::callable(
            &callable,
            SelectedSignature::with_supplied_context(selected, parameters),
            parameter_by_argument,
            whole_array_arguments,
            explicit_type_arguments,
        )
    }

    /// A member selected through a receiver as the selection instantiated it, with its
    /// publication: `parameters` are its instantiated value parameters, `result` its result.
    pub(super) fn member_call(
        selected: &FunctionInfo,
        result: Ty,
        parameters: Vec<Ty>,
        parameter_by_argument: Box<[Option<u32>]>,
        whole_array_arguments: Box<[bool]>,
        explicit_type_arguments: Box<[Ty]>,
    ) -> (LibraryMember, Self) {
        let mut member = selected.member_with_return(result);
        member.params = parameters;
        let publication = Self::member(
            &member,
            selected.receiver,
            parameter_by_argument,
            whole_array_arguments,
            explicit_type_arguments,
        );
        (member, publication)
    }

    pub(super) fn member(
        member: &LibraryMember,
        receiver: Option<Ty>,
        parameter_by_argument: Box<[Option<u32>]>,
        whole_array_arguments: Box<[bool]>,
        explicit_type_arguments: Box<[Ty]>,
    ) -> Self {
        let signature = member.generic_sig.as_ref();
        let (declared, _) = declared_result(
            signature,
            member.ret,
            member.declared_ret,
            &member.enhanced_result,
        );
        Self {
            signature: signature.cloned(),
            declared,
            selected: member.ret,
            receiver,
            enhancement: member.enhanced_result.marks.with_head(
                member.call_sig.result_enhancement == crate::libraries::ResultEnhancement::NotNull,
            ),
            arguments: publication_arguments(
                parameter_by_argument.as_ref(),
                member.call_sig.vararg_index,
                whole_array_arguments.as_ref(),
            ),
            explicit_type_arguments,
            result_alias: member.result_alias,
            selected_parameters: member.params.clone().into(),
            declaring_owner: member.owner,
        }
    }

    pub(super) fn constructor(
        owner: TypeName,
        formals: Vec<crate::types::TyParamName>,
        bounds: Vec<Ty>,
        parameters: Vec<Ty>,
        selected: Ty,
        parameter_by_argument: Box<[Option<u32>]>,
        vararg: Option<usize>,
        whole_array_arguments: Box<[bool]>,
        explicit_type_arguments: Box<[Ty]>,
    ) -> Self {
        // A constructor yields its classifier's own type, whose arguments are rigid type
        // parameters. Only an inferred argument takes the flexibility of the Java usage it was
        // inferred through; an explicit one is substituted as written.
        let declared_arguments = formals
            .iter()
            .enumerate()
            .map(|(index, formal)| {
                let bound = bounds
                    .get(index)
                    .copied()
                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
                let bound = if !explicit_type_arguments.is_empty() && bound.is_platform_nullable() {
                    Ty::nullable(bound.platform_lower_bound())
                } else {
                    bound
                };
                Ty::ty_param(formal, bound)
            })
            .collect::<Vec<_>>();
        Self {
            signature: Some(GenericSig {
                formals,
                formal_bounds: bounds.into_iter().map(|bound| vec![bound]).collect(),
                receiver: None,
                params: parameters,
                ret: Ty::obj_args_name(owner, &declared_arguments),
                return_policy: Default::default(),
            }),
            declared: Ty::obj_args_name(owner, &declared_arguments),
            selected,
            receiver: None,
            enhancement: TypeEnhancement::NONE,
            arguments: publication_arguments(
                parameter_by_argument.as_ref(),
                vararg,
                whole_array_arguments.as_ref(),
            ),
            explicit_type_arguments,
            result_alias: None,
            selected_parameters: Box::new([]),
            declaring_owner: None,
        }
    }

    /// Project publication-only platform occurrences through this exact selected declaration.
    /// `view` is the resolver-owned hierarchy operation used when a receiver/argument reaches a
    /// declared classifier through a supertype; this module never looks a classifier up itself.
    pub(super) fn publish(
        &self,
        receiver: Option<(Ty, Ty)>,
        arguments: &[(Ty, Ty)],
        mut view: impl FnMut(Ty, Ty, TypeName) -> Option<(Ty, Vec<Ty>)>,
    ) -> Ty {
        let (formals, receiver_formals) = self.formals();
        let mut constraints: HashMap<String, Vec<Ty>> = HashMap::default();
        let mut publication_view =
            |actual, publication: &Ty, owner| view(actual, strip_projection(*publication), owner);
        if let (Some(declared), Some((actual, publication))) = (self.receiver, receiver) {
            let receiver_constraints = if !self.explicit_type_arguments.is_empty() {
                receiver_formals.as_slice()
            } else {
                formals.as_slice()
            };
            constrain_parameters(
                receiver_constraints,
                declared,
                actual,
                &publication,
                &mut constraints,
                StarProjectionPolicy::Descend,
                &mut publication_view,
            );
        }
        if self.explicit_type_arguments.is_empty() {
            if let Some(signature) = &self.signature {
                for (argument, binding) in arguments.iter().zip(&self.arguments) {
                    let Some(binding) = binding else {
                        continue;
                    };
                    let Some(parameter) = signature.params.get(binding.parameter as usize).copied()
                    else {
                        continue;
                    };
                    let parameter = if binding.vararg_element {
                        parameter.array_read_elem().unwrap_or(parameter)
                    } else {
                        parameter
                    };
                    constrain_parameters(
                        &formals,
                        parameter,
                        argument.0,
                        &argument.1,
                        &mut constraints,
                        StarProjectionPolicy::Descend,
                        &mut publication_view,
                    );
                }
            }
        }
        let bindings = constraints
            .into_iter()
            .filter_map(|(formal, values)| {
                let mut values = values.into_iter().map(strip_projection);
                let first = values.next()?;
                let publication = values.fold(first, meet_publication);
                Some((crate::types::TyParamName::from(formal), publication))
            })
            .collect::<HashMap<_, _>>();
        let published = publish_selected(self.declared, self.selected, &bindings);
        suppress_enhanced_flexibility(self.selected, published, &self.enhancement)
    }
}

/// Java enhancement has already selected a rigid semantic face at these exact positions. Compact
/// declaration publication may restore unenhanced flexible intervals around them, but must not
/// turn an enhanced position back into a platform type.
fn suppress_enhanced_flexibility(selected: Ty, published: Ty, enhancement: &TypeEnhancement) -> Ty {
    match (selected.kind(), published.kind()) {
        // Mutability flexibility is not a nesting level: the enhancement applies to its classifier.
        (TyKind::MutabilityFlexible(selected), TyKind::MutabilityFlexible(published)) => {
            Ty::mutability_flexible(suppress_enhanced_flexibility(
                selected,
                published,
                enhancement,
            ))
        }
        (TyKind::Obj(selected_owner, selected), TyKind::Obj(owner, published))
            if selected_owner == owner && selected.len() == published.len() =>
        {
            Ty::obj_args_name(
                owner,
                &selected
                    .iter()
                    .copied()
                    .zip(published.iter().copied())
                    .enumerate()
                    .map(|(index, (selected, published))| {
                        suppress_enhanced_flexibility(
                            selected,
                            published,
                            enhancement.argument(index),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        }
        (TyKind::Fun(selected), TyKind::Fun(published))
            if selected.context_count == published.context_count
                && selected.has_receiver == published.has_receiver
                && selected.suspend == published.suspend
                && selected.params.len() == published.params.len() =>
        {
            published.with_components(
                selected
                    .params
                    .iter()
                    .copied()
                    .zip(published.params.iter().copied())
                    .enumerate()
                    .map(|(index, (selected, published))| {
                        suppress_enhanced_flexibility(
                            selected,
                            published,
                            enhancement.argument(index),
                        )
                    })
                    .collect(),
                suppress_enhanced_flexibility(
                    selected.ret,
                    published.ret,
                    enhancement.argument(selected.params.len()),
                ),
            )
        }
        (TyKind::Nullable(selected), TyKind::Nullable(published)) => Ty::nullable(
            suppress_enhanced_flexibility(selected, published, enhancement)
                .non_null_keeping_mutability(),
        ),
        (_, TyKind::PlatformNullable(published)) if !selected.is_nullable() => {
            let published = suppress_enhanced_flexibility(selected, published, enhancement)
                .platform_lower_bound();
            if enhancement.head() {
                published
            } else {
                Ty::platform_nullable(published)
            }
        }
        (_, _) if enhancement.head() => selected,
        (_, _) => published,
    }
}

fn publication_arguments(
    parameter_by_argument: &[Option<u32>],
    vararg: Option<usize>,
    whole_array_arguments: &[bool],
) -> Box<[Option<CompactPublicationArgument>]> {
    parameter_by_argument
        .iter()
        .copied()
        .enumerate()
        .map(|(argument, parameter)| {
            parameter.map(|parameter| CompactPublicationArgument {
                parameter,
                vararg_element: vararg == Some(parameter as usize)
                    && !whole_array_arguments
                        .get(argument)
                        .copied()
                        .unwrap_or(false),
            })
        })
        .collect()
}

fn collect_type_parameters(ty: Ty, output: &mut Vec<crate::types::TyParamName>) {
    match ty.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _) => {
            if !output.contains(&name) {
                output.push(name);
            }
        }
        TyKind::Obj(_, arguments) => {
            for argument in arguments {
                collect_type_parameters(*argument, output);
            }
        }
        TyKind::Fun(signature) => {
            for parameter in &signature.params {
                collect_type_parameters(*parameter, output);
            }
            collect_type_parameters(signature.ret, output);
        }
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::DefinitelyNotNull(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner) => collect_type_parameters(inner, output),
        _ => {}
    }
}

/// `callable`'s result `selected`, as its owner's hierarchy substitutes it, with the flexibility its
/// declared occurrences carry: a Java type argument naming a type variable stays flexible
/// (`Inv<T!>` substituted is `Inv<E!>`), and a position Java enhancement fixed stays rigid.
pub(super) fn inherited_result(callable: &LibraryCallable, selected: Ty) -> Ty {
    let (declared, _) = declared_result(
        callable.generic_sig.as_deref(),
        selected,
        callable.declared_ret,
        &callable.enhanced_result,
    );
    let published = publish_selected(declared, selected, &HashMap::default());
    suppress_enhanced_flexibility(selected, published, &callable.enhanced_result.marks)
}

fn publish_selected(declared: Ty, selected: Ty, bindings: &crate::types::TyParamBindings) -> Ty {
    match (declared.kind(), selected.kind()) {
        (TyKind::TyParam(name, declared_bound) | TyKind::Var(name, declared_bound), _) => {
            let publication = bindings
                .get(name.as_str())
                .copied()
                .map(|publication| align_publication(publication, selected))
                .unwrap_or(selected);
            if declared_bound.is_platform_nullable() && !selected.is_nullable() {
                Ty::platform_nullable(publication.platform_lower_bound())
            } else {
                publication
            }
        }
        (TyKind::PlatformNullable(declared), TyKind::Nullable(selected)) => Ty::nullable(
            publish_selected(declared, selected, bindings).non_null_keeping_mutability(),
        ),
        (TyKind::MutabilityFlexible(declared), TyKind::MutabilityFlexible(selected)) => {
            Ty::mutability_flexible(publish_selected(declared, selected, bindings))
        }
        (TyKind::PlatformNullable(declared), TyKind::PlatformNullable(selected)) => {
            Ty::platform_nullable(
                publish_selected(declared, selected, bindings).platform_lower_bound(),
            )
        }
        (TyKind::PlatformNullable(declared), _) if !selected.is_nullable() => {
            Ty::platform_nullable(
                publish_selected(declared, selected, bindings).platform_lower_bound(),
            )
        }
        (TyKind::Nullable(declared), TyKind::Nullable(selected)) => Ty::nullable(
            publish_selected(declared, selected, bindings).non_null_keeping_mutability(),
        ),
        (TyKind::DefinitelyNotNull(declared), TyKind::DefinitelyNotNull(selected)) => Ty::from(
            TyKind::DefinitelyNotNull(publish_selected(declared, selected, bindings)),
        ),
        (TyKind::InProjection(declared), TyKind::InProjection(selected)) => {
            Ty::in_projection(publish_selected(declared, selected, bindings))
        }
        (TyKind::OutProjection(declared), TyKind::OutProjection(selected)) => {
            Ty::out_projection(publish_selected(declared, selected, bindings))
        }
        (TyKind::StarProjection(declared), TyKind::StarProjection(selected)) => {
            Ty::star_projection(publish_selected(declared, selected, bindings))
        }
        (TyKind::Obj(owner, declared), TyKind::Obj(selected_owner, selected))
            if owner == selected_owner && declared.len() == selected.len() =>
        {
            Ty::obj_args_name(
                owner,
                &declared
                    .iter()
                    .copied()
                    .zip(selected.iter().copied())
                    .map(|(declared, selected)| publish_selected(declared, selected, bindings))
                    .collect::<Vec<_>>(),
            )
        }
        (TyKind::Fun(declared), TyKind::Fun(selected))
            if declared.context_count == selected.context_count
                && declared.has_receiver == selected.has_receiver
                && declared.suspend == selected.suspend
                && declared.params.len() == selected.params.len() =>
        {
            selected.with_components(
                declared
                    .params
                    .iter()
                    .copied()
                    .zip(selected.params.iter().copied())
                    .map(|(declared, selected)| publish_selected(declared, selected, bindings))
                    .collect(),
                publish_selected(declared.ret, selected.ret, bindings),
            )
        }
        _ => selected,
    }
}

fn align_publication(publication: Ty, selected: Ty) -> Ty {
    match (publication.kind(), selected.kind()) {
        (TyKind::PlatformNullable(publication), TyKind::Nullable(selected)) => {
            Ty::nullable(align_publication(publication, selected).non_null_keeping_mutability())
        }
        (TyKind::PlatformNullable(publication), TyKind::PlatformNullable(selected)) => {
            Ty::platform_nullable(align_publication(publication, selected).platform_lower_bound())
        }
        (TyKind::PlatformNullable(publication), _) if !selected.is_nullable() => {
            Ty::platform_nullable(align_publication(publication, selected).platform_lower_bound())
        }
        (TyKind::Obj(owner, publication), TyKind::Obj(selected_owner, selected))
            if owner == selected_owner && publication.len() == selected.len() =>
        {
            Ty::obj_args_name(
                owner,
                &publication
                    .iter()
                    .copied()
                    .zip(selected.iter().copied())
                    .map(|(publication, selected)| align_publication(publication, selected))
                    .collect::<Vec<_>>(),
            )
        }
        (TyKind::Fun(publication), TyKind::Fun(selected))
            if publication.context_count == selected.context_count
                && publication.has_receiver == selected.has_receiver
                && publication.suspend == selected.suspend
                && publication.params.len() == selected.params.len() =>
        {
            selected.with_components(
                publication
                    .params
                    .iter()
                    .copied()
                    .zip(selected.params.iter().copied())
                    .map(|(publication, selected)| align_publication(publication, selected))
                    .collect(),
                align_publication(publication.ret, selected.ret),
            )
        }
        (TyKind::Nullable(publication), TyKind::Nullable(selected)) => {
            Ty::nullable(align_publication(publication, selected).non_null_keeping_mutability())
        }
        (TyKind::MutabilityFlexible(publication), TyKind::MutabilityFlexible(selected)) => {
            Ty::mutability_flexible(align_publication(publication, selected))
        }
        _ => selected,
    }
}

fn meet_publication(left: Ty, right: Ty) -> Ty {
    if left == right {
        return left;
    }
    let (left_flexible, left) = match left.kind() {
        TyKind::PlatformNullable(inner) => (true, inner),
        _ => (false, left),
    };
    let (right_flexible, right) = match right.kind() {
        TyKind::PlatformNullable(inner) => (true, inner),
        _ => (false, right),
    };
    let lower = match (left.kind(), right.kind()) {
        (TyKind::Obj(owner, left), TyKind::Obj(right_owner, right))
            if owner == right_owner && left.len() == right.len() =>
        {
            Ty::obj_args_name(
                owner,
                &left
                    .iter()
                    .copied()
                    .zip(right.iter().copied())
                    .map(|(left, right)| meet_publication(left, right))
                    .collect::<Vec<_>>(),
            )
        }
        (TyKind::Fun(left), TyKind::Fun(right))
            if left.context_count == right.context_count
                && left.has_receiver == right.has_receiver
                && left.suspend == right.suspend
                && left.params.len() == right.params.len() =>
        {
            left.with_components(
                left.params
                    .iter()
                    .copied()
                    .zip(right.params.iter().copied())
                    .map(|(left, right)| meet_publication(left, right))
                    .collect(),
                meet_publication(left.ret, right.ret),
            )
        }
        (_, _) if left == right => left,
        (_, _) => left.platform_lower_bound(),
    };
    if left_flexible && right_flexible {
        Ty::platform_nullable(lower.platform_lower_bound())
    } else {
        lower
    }
}

impl ResolvedCall {
    pub(super) fn selected_result_target(&self) -> SelectedResultTarget<'_> {
        let not_null = |enhancement| enhancement == crate::libraries::ResultEnhancement::NotNull;
        match self {
            ResolvedCall::Member(selected) => {
                let signature = selected.member.generic_sig.as_ref();
                let (declared, declaring_owner) = declared_result(
                    signature,
                    selected.ret,
                    selected.member.declared_ret,
                    &selected.member.enhanced_result,
                );
                SelectedResultTarget {
                    signature,
                    declared,
                    dispatch: declaring_owner
                        .or(selected.member.owner)
                        .map(DispatchBinding::Explicit),
                    receiver_parameter: false,
                    enhancement: Some((
                        &selected.member.enhanced_result.marks,
                        not_null(selected.member.call_sig.result_enhancement),
                    )),
                }
            }
            ResolvedCall::Companion(member) => {
                let signature = member.generic_sig.as_ref();
                let (declared, declaring_owner) = declared_result(
                    signature,
                    member.ret,
                    member.declared_ret,
                    &member.enhanced_result,
                );
                SelectedResultTarget {
                    signature,
                    declared,
                    dispatch: declaring_owner.map(DispatchBinding::Explicit),
                    receiver_parameter: false,
                    enhancement: Some((
                        &member.enhanced_result.marks,
                        not_null(member.call_sig.result_enhancement),
                    )),
                }
            }
            ResolvedCall::TopLevel(selected) => {
                let signature = selected.callable.generic_sig.as_deref();
                let (declared, declaring_owner) = declared_result(
                    signature,
                    selected.callable.ret,
                    selected.callable.declared_ret,
                    &selected.callable.enhanced_result,
                );
                SelectedResultTarget {
                    signature,
                    declared,
                    dispatch: declaring_owner.map(DispatchBinding::Explicit),
                    receiver_parameter: false,
                    enhancement: Some((
                        &selected.callable.enhanced_result.marks,
                        not_null(selected.call_sig.result_enhancement),
                    )),
                }
            }
            ResolvedCall::Extension(selected) => {
                let signature = selected.callable.generic_sig.as_deref();
                let (declared, declaring_owner) = declared_result(
                    signature,
                    selected.callable.ret,
                    selected.callable.declared_ret,
                    &selected.callable.enhanced_result,
                );
                SelectedResultTarget {
                    signature,
                    declared,
                    dispatch: declaring_owner.map(DispatchBinding::Explicit),
                    receiver_parameter: true,
                    enhancement: Some((&selected.callable.enhanced_result.marks, false)),
                }
            }
            ResolvedCall::LocalFunction(selected) => {
                let signature = selected.sig.generic_sig.as_ref();
                SelectedResultTarget {
                    signature,
                    declared: signature.map_or(selected.sig.ret, |signature| signature.ret),
                    dispatch: None,
                    receiver_parameter: signature
                        .is_some_and(|signature| signature.receiver.is_some()),
                    enhancement: None,
                }
            }
            ResolvedCall::MemberExtension {
                generic_sig,
                ret,
                declared_ret,
                owner,
                dispatch_receiver,
                ..
            } => {
                let signature = generic_sig.as_deref();
                let (declared, _) = declared_result(
                    signature,
                    *ret,
                    *declared_ret,
                    &crate::libraries::EnhancedResult::NONE,
                );
                SelectedResultTarget {
                    signature,
                    declared,
                    dispatch: Some(DispatchBinding::Implicit {
                        owner: *owner,
                        actual: dispatch_receiver.ty,
                    }),
                    receiver_parameter: true,
                    enhancement: None,
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AliasBindingPrecision {
    /// Occurrence directly names the formal or passes through variance/mutability wrappers (`in T`,
    /// `out T`, or nested type arguments).
    Exact,
    /// Occurrence is wrapped by a nullability or intersection layer (`T?`, `T & Any`, `T!`) that
    /// constrains nullability separately from `T`.
    WrapperLossy,
    /// Occurrence lies under a star projection (`*`) whose upper bound may widen `T`.
    StarLossy,
}

impl AliasBindingPrecision {
    fn child_member(self) -> Self {
        match self {
            Self::StarLossy => Self::StarLossy,
            Self::Exact | Self::WrapperLossy => Self::Exact,
        }
    }

    fn wrap_lossy(self) -> Self {
        match self {
            Self::StarLossy => Self::StarLossy,
            Self::Exact | Self::WrapperLossy => Self::WrapperLossy,
        }
    }
}

fn strip_projection(ty: Ty) -> Ty {
    match ty.kind() {
        TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner) => inner,
        _ => ty,
    }
}

/// Bind a result alias's formals in the coordinates of the selected declaration. Exact occurrences
/// prefer the first exact constraint; lossy wrappers (`T?`, `T & Any`, `T!`, `*`) yield to any
/// exact constraint and otherwise keep the first lossy one. An exact solved or written argument can
/// replace either.
pub(super) fn bind_result_alias_arguments(
    mut formals: Vec<crate::types::TyParamName>,
    formal_bounds: &[Vec<Ty>],
    declaring_self: Option<Ty>,
    inputs: impl IntoIterator<Item = (Ty, Ty)>,
    exact: impl IntoIterator<Item = (crate::types::TyParamName, Ty)>,
    mut applied_view: impl FnMut(Ty, TypeName) -> Option<(Ty, Vec<Ty>)>,
) -> (
    Vec<crate::types::TyParamName>,
    crate::symbol_resolver::GSigBinds,
) {
    let mut nullable_formals = crate::fx_hash::HashSet::default();
    for (index, formal) in formals.iter().enumerate() {
        if formal_bounds
            .get(index)
            .is_some_and(|bounds| bounds.iter().all(|bound| bound.upper_bound_admits_null()))
        {
            nullable_formals.insert(*formal);
        }
    }
    if let Some(declaring_self) = declaring_self {
        let signature_formal_count = formals.len();
        let mut declaring_formals = Vec::new();
        collect_type_parameters(declaring_self, &mut declaring_formals);
        for formal in declaring_formals {
            if !formals.contains(&formal) {
                formals.push(formal);
            }
        }
        if let TyKind::Obj(_, arguments) = declaring_self.non_null().kind() {
            for argument in arguments {
                if let TyKind::TyParam(name, bound) | TyKind::Var(name, bound) = argument.kind() {
                    if !formals[..signature_formal_count].contains(&name)
                        && bound.upper_bound_admits_null()
                    {
                        nullable_formals.insert(name);
                    }
                }
            }
        }
    }
    let mut constraints: HashMap<crate::types::TyParamName, (Ty, AliasBindingPrecision)> =
        HashMap::default();
    for (declared, actual) in inputs {
        constrain_alias_arguments(
            &formals,
            &nullable_formals,
            declared,
            actual,
            AliasBindingPrecision::Exact,
            &mut constraints,
            &mut applied_view,
        );
    }
    let mut bindings = constraints
        .into_iter()
        .map(|(formal, (bound, _))| (formal, bound))
        .collect::<crate::symbol_resolver::GSigBinds>();
    bindings.extend(exact);
    (formals, bindings)
}

fn constrain_alias_arguments(
    formals: &[crate::types::TyParamName],
    nullable_formals: &crate::fx_hash::HashSet<crate::types::TyParamName>,
    declared: Ty,
    actual: Ty,
    precision: AliasBindingPrecision,
    constraints: &mut HashMap<crate::types::TyParamName, (Ty, AliasBindingPrecision)>,
    applied_view: &mut impl FnMut(Ty, TypeName) -> Option<(Ty, Vec<Ty>)>,
) {
    match declared.kind() {
        TyKind::TyParam(name, bound) | TyKind::Var(name, bound) if formals.contains(&name) => {
            let precision = if precision == AliasBindingPrecision::Exact
                && !bound.upper_bound_admits_null()
                && nullable_formals.contains(&name)
            {
                AliasBindingPrecision::WrapperLossy
            } else {
                precision
            };
            let bound = strip_projection(actual);
            match constraints.get(&name).copied() {
                None => {
                    constraints.insert(name, (bound, precision));
                }
                Some((_, existing))
                    if existing != AliasBindingPrecision::Exact
                        && precision == AliasBindingPrecision::Exact =>
                {
                    constraints.insert(name, (bound, precision));
                }
                Some(_) => {}
            }
        }
        TyKind::InProjection(inner) | TyKind::OutProjection(inner) => constrain_alias_arguments(
            formals,
            nullable_formals,
            inner,
            strip_projection(actual),
            precision,
            constraints,
            applied_view,
        ),
        TyKind::StarProjection(inner) => constrain_alias_arguments(
            formals,
            nullable_formals,
            inner,
            strip_projection(actual),
            AliasBindingPrecision::StarLossy,
            constraints,
            applied_view,
        ),
        TyKind::Nullable(inner) => {
            let actual = if actual == Ty::Null {
                Ty::Nothing
            } else {
                actual.non_null_keeping_mutability()
            };
            constrain_alias_arguments(
                formals,
                nullable_formals,
                inner,
                actual,
                precision.wrap_lossy(),
                constraints,
                applied_view,
            );
        }
        TyKind::DefinitelyNotNull(inner) => constrain_alias_arguments(
            formals,
            nullable_formals,
            inner,
            actual,
            precision.wrap_lossy(),
            constraints,
            applied_view,
        ),
        TyKind::PlatformNullable(inner) => {
            let (actual, precision) = match actual.kind() {
                TyKind::PlatformNullable(actual_inner) => (actual_inner, precision.wrap_lossy()),
                _ => (actual, precision),
            };
            constrain_alias_arguments(
                formals,
                nullable_formals,
                inner,
                actual,
                precision,
                constraints,
                applied_view,
            );
        }
        TyKind::MutabilityFlexible(inner) => {
            let actual = match actual.kind() {
                TyKind::MutabilityFlexible(actual_inner) => actual_inner,
                _ => actual,
            };
            constrain_alias_arguments(
                formals,
                nullable_formals,
                inner,
                actual,
                precision,
                constraints,
                applied_view,
            );
        }
        TyKind::Obj(owner, declared_arguments) if !declared_arguments.is_empty() => {
            let actual_obj = strip_projection(actual).non_null();
            let Some((viewed, actual_arguments)) = applied_view(actual_obj, owner) else {
                return;
            };
            let TyKind::Obj(actual_owner, _) = viewed.non_null().kind() else {
                return;
            };
            if owner != actual_owner || declared_arguments.len() != actual_arguments.len() {
                return;
            }
            let child_precision = precision.child_member();
            for (declared, actual) in declared_arguments.iter().copied().zip(actual_arguments) {
                constrain_alias_arguments(
                    formals,
                    nullable_formals,
                    declared,
                    actual,
                    child_precision,
                    constraints,
                    applied_view,
                );
            }
        }
        TyKind::Fun(declared_fn) => {
            let actual_fn_ty = strip_projection(actual).non_null();
            let TyKind::Fun(actual_fn) = actual_fn_ty.kind() else {
                return;
            };
            if declared_fn.params.len() != actual_fn.params.len() {
                return;
            }
            let child_precision = precision.child_member();
            for (declared, actual) in declared_fn
                .params
                .iter()
                .copied()
                .zip(actual_fn.params.iter().copied())
                .chain(std::iter::once((declared_fn.ret, actual_fn.ret)))
            {
                constrain_alias_arguments(
                    formals,
                    nullable_formals,
                    declared,
                    actual,
                    child_precision,
                    constraints,
                    applied_view,
                );
            }
        }
        _ => {}
    }
}

/// Collect facts for callable type parameters from one checked actual/declaration pair. The caller
/// supplies only how its payload is viewed through a resolved supertype; wrapper and parameter-tree
/// traversal is shared by flexible-interval and enhanced-nullability publication.
pub(super) fn constrain_parameters<F: Clone>(
    formals: &[crate::types::TyParamName],
    declared: Ty,
    actual: Ty,
    fact: &F,
    constraints: &mut HashMap<String, Vec<F>>,
    star_projection: StarProjectionPolicy,
    view: &mut impl FnMut(Ty, &F, TypeName) -> Option<(Ty, Vec<F>)>,
) {
    match declared.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _) if formals.contains(&name) => {
            constraints
                .entry(name.to_string())
                .or_default()
                .push(fact.clone());
        }
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::DefinitelyNotNull(inner) => constrain_parameters(
            formals,
            inner,
            actual.non_null(),
            fact,
            constraints,
            star_projection,
            view,
        ),
        TyKind::InProjection(inner) | TyKind::OutProjection(inner) => constrain_parameters(
            formals,
            inner,
            strip_projection(actual),
            fact,
            constraints,
            star_projection,
            view,
        ),
        TyKind::StarProjection(inner) => {
            if matches!(star_projection, StarProjectionPolicy::Descend) {
                constrain_parameters(
                    formals,
                    inner,
                    strip_projection(actual).non_null(),
                    fact,
                    constraints,
                    star_projection,
                    view,
                );
            }
        }
        TyKind::Obj(owner, declared_arguments) if !declared_arguments.is_empty() => {
            let Some((actual, facts)) = view(actual, fact, owner) else {
                return;
            };
            let TyKind::Obj(actual_owner, actual_arguments) = actual.non_null().kind() else {
                return;
            };
            if owner != actual_owner
                || declared_arguments.len() != actual_arguments.len()
                || facts.len() != actual_arguments.len()
            {
                return;
            }
            for ((declared, actual), fact) in declared_arguments
                .iter()
                .copied()
                .zip(actual_arguments.iter().copied())
                .zip(&facts)
            {
                constrain_parameters(
                    formals,
                    declared,
                    actual,
                    fact,
                    constraints,
                    star_projection,
                    view,
                );
            }
        }
        _ => {}
    }
}

/// A selected member call's result and publication facts, which travel together from candidate
/// selection to result publication.
pub(super) struct SelectedMember {
    pub(super) receiver: crate::fir::ResolvedTy,
    pub(super) result: Ty,
    pub(super) member: Option<crate::libraries::LibraryMember>,
    pub(super) source_declaration: Option<crate::fir::DeclarationId>,
    pub(super) argument_types: Vec<Ty>,
    pub(super) publication: CompactSelectedResultPublication,
}

/// The selected candidate's result, member, source declaration, argument types and publication.
pub(super) type SelectedCandidate = (
    Ty,
    Option<crate::libraries::LibraryMember>,
    Option<crate::fir::DeclarationId>,
    Vec<Ty>,
    CompactSelectedResultPublication,
);

impl SelectedMember {
    pub(super) fn new(receiver: crate::fir::ResolvedTy, selected: SelectedCandidate) -> Self {
        let (result, member, source_declaration, argument_types, publication) = selected;
        Self {
            receiver,
            result,
            member,
            source_declaration,
            argument_types,
            publication,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct_view(actual: Ty, publication: Ty, owner: TypeName) -> Option<(Ty, Vec<Ty>)> {
        let TyKind::Obj(actual_owner, _) = actual.non_null().kind() else {
            return None;
        };
        let TyKind::Obj(publication_owner, arguments) = publication.non_null().kind() else {
            return None;
        };
        (actual_owner == owner && publication_owner == owner)
            .then_some((actual.non_null(), arguments.to_vec()))
    }

    #[test]
    fn compact_selected_java_member_publishes_a_function_type_interval() {
        let function = Ty::fun(vec![Ty::String], Ty::String);
        let variable = Ty::ty_param("E", Ty::platform_nullable(Ty::obj("kotlin/Any")));
        let list = crate::types::type_name("kotlin/collections/List");
        let target = CompactSelectedResultPublication {
            signature: Some(GenericSig {
                formals: Vec::new(),
                formal_bounds: Vec::new(),
                receiver: None,
                params: Vec::new(),
                ret: variable,
                return_policy: Default::default(),
            }),
            declared: variable,
            selected: function,
            receiver: Some(Ty::obj_args_name(list, &[variable])),
            enhancement: TypeEnhancement::NONE,
            arguments: Box::new([]),
            explicit_type_arguments: Box::new([]),
            result_alias: None,
            selected_parameters: Box::new([]),
            declaring_owner: None,
        };
        let ordinary_receiver = Ty::obj_args_name(list, &[function]);
        let published_receiver =
            Ty::platform_nullable(Ty::obj_args_name(list, &[Ty::platform_nullable(function)]));

        assert_eq!(
            target.publish(
                Some((ordinary_receiver, published_receiver)),
                &[],
                direct_view,
            ),
            Ty::platform_nullable(function),
        );
    }

    #[test]
    fn compact_constructor_and_source_member_forward_nested_publication() {
        let rigid_list = Ty::obj_args("kotlin/collections/List", &[Ty::String]);
        let published_list = Ty::platform_nullable(Ty::obj_args(
            "kotlin/collections/List",
            &[Ty::platform_nullable(Ty::String)],
        ));
        let carrier = crate::types::type_name("sample/Carrier");
        let variable = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let constructed = Ty::obj_args_name(carrier, &[rigid_list]);
        let constructor = CompactSelectedResultPublication::constructor(
            carrier,
            vec![crate::types::TyParamName::new("T")],
            vec![Ty::nullable(Ty::obj("kotlin/Any"))],
            vec![variable],
            constructed,
            vec![Some(0)].into_boxed_slice(),
            None,
            vec![false].into_boxed_slice(),
            Box::new([]),
        );
        let published_carrier =
            constructor.publish(None, &[(rigid_list, published_list)], direct_view);
        assert_eq!(
            published_carrier,
            Ty::obj_args_name(carrier, &[published_list]),
        );

        let member = CompactSelectedResultPublication {
            signature: Some(GenericSig {
                formals: Vec::new(),
                formal_bounds: Vec::new(),
                receiver: None,
                params: Vec::new(),
                ret: variable,
                return_policy: Default::default(),
            }),
            declared: variable,
            selected: rigid_list,
            receiver: Some(Ty::obj_args_name(carrier, &[variable])),
            enhancement: TypeEnhancement::NONE,
            arguments: Box::new([]),
            explicit_type_arguments: Box::new([]),
            result_alias: None,
            selected_parameters: Box::new([]),
            declaring_owner: None,
        };
        assert_eq!(
            member.publish(Some((constructed, published_carrier)), &[], direct_view,),
            published_list,
        );
    }

    #[test]
    fn explicit_callable_arguments_keep_receiver_classifier_publication() {
        let carrier = crate::types::type_name("sample/Carrier");
        let class_variable = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let method_variable = Ty::ty_param("M", Ty::nullable(Ty::obj("kotlin/Any")));
        let target = CompactSelectedResultPublication {
            signature: Some(GenericSig {
                formals: vec![crate::types::TyParamName::new("M")],
                formal_bounds: vec![vec![Ty::nullable(Ty::obj("kotlin/Any"))]],
                receiver: None,
                params: vec![method_variable],
                ret: class_variable,
                return_policy: Default::default(),
            }),
            declared: class_variable,
            selected: Ty::String,
            receiver: Some(Ty::obj_args_name(carrier, &[class_variable])),
            enhancement: TypeEnhancement::NONE,
            arguments: vec![Some(CompactPublicationArgument {
                parameter: 0,
                vararg_element: false,
            })]
            .into_boxed_slice(),
            explicit_type_arguments: Box::new([Ty::String]),
            result_alias: None,
            selected_parameters: Box::new([]),
            declaring_owner: None,
        };
        let ordinary_receiver = Ty::obj_args_name(carrier, &[Ty::String]);
        let published_receiver = Ty::obj_args_name(carrier, &[Ty::platform_nullable(Ty::String)]);

        assert_eq!(
            target.publish(
                Some((ordinary_receiver, published_receiver)),
                &[(Ty::String, Ty::platform_nullable(Ty::String))],
                direct_view,
            ),
            Ty::platform_nullable(Ty::String),
        );
    }

    #[test]
    fn final_evaluator_result_replaces_the_candidate_result() {
        let variable = Ty::ty_param("T", Ty::platform_nullable(Ty::obj("kotlin/Any")));
        let target = CompactSelectedResultPublication {
            signature: Some(GenericSig {
                formals: vec![crate::types::TyParamName::new("T")],
                formal_bounds: vec![vec![Ty::platform_nullable(Ty::obj("kotlin/Any"))]],
                receiver: None,
                params: Vec::new(),
                ret: variable,
                return_policy: Default::default(),
            }),
            declared: variable,
            selected: Ty::String,
            receiver: None,
            enhancement: TypeEnhancement::NONE,
            arguments: Box::new([]),
            explicit_type_arguments: Box::new([]),
            result_alias: None,
            selected_parameters: Box::new([]),
            declaring_owner: None,
        };

        assert_eq!(
            target
                .with_selected(Ty::fun(vec![Ty::String], Ty::String))
                .publish(None, &[], direct_view),
            Ty::platform_nullable(Ty::fun(vec![Ty::String], Ty::String)),
        );
    }

    #[test]
    fn compact_publication_does_not_restore_an_enhanced_nested_interval() {
        let rigid = Ty::obj_args("kotlin/collections/Set", &[Ty::String]);
        let published = Ty::obj_args(
            "kotlin/collections/Set",
            &[Ty::platform_nullable(Ty::String)],
        );
        let enhancement = TypeEnhancement::new(false, vec![TypeEnhancement::new(true, Vec::new())]);

        assert_eq!(
            suppress_enhanced_flexibility(rigid, published, &enhancement),
            rigid,
        );
    }

    #[test]
    fn root_enhancement_preserves_unenhanced_nested_intervals() {
        let selected = Ty::obj_args("kotlin/collections/List", &[Ty::String]);
        let published = Ty::platform_nullable(Ty::obj_args(
            "kotlin/collections/List",
            &[Ty::platform_nullable(Ty::String)],
        ));
        let enhancement = TypeEnhancement::new(true, vec![TypeEnhancement::NONE]);

        assert_eq!(
            suppress_enhanced_flexibility(selected, published, &enhancement),
            Ty::obj_args(
                "kotlin/collections/List",
                &[Ty::platform_nullable(Ty::String)],
            ),
        );
    }

    #[test]
    fn provider_generic_result_precedes_the_representation_result() {
        let nested_flexible = Ty::obj_args(
            "kotlin/collections/List",
            &[Ty::platform_nullable(Ty::String)],
        );
        let signature = GenericSig {
            formals: Vec::new(),
            formal_bounds: Vec::new(),
            receiver: None,
            params: Vec::new(),
            ret: nested_flexible,
            return_policy: Default::default(),
        };

        assert_eq!(
            declared_result(
                Some(&signature),
                Ty::obj("kotlin/Any"),
                Some(Ty::obj_args("kotlin/collections/List", &[Ty::String],)),
                &crate::libraries::EnhancedResult::NONE,
            ),
            (nested_flexible, None),
        );

        let owner = crate::types::type_name("sample/Carrier");
        let enhanced_declared = Ty::obj_args("sample/Carrier", &[Ty::String]);
        assert_eq!(
            declared_result(
                Some(&signature),
                Ty::obj("kotlin/Any"),
                Some(Ty::String),
                &crate::libraries::EnhancedResult {
                    marks: TypeEnhancement::NONE,
                    declared: Some((owner, enhanced_declared)),
                },
            ),
            (enhanced_declared, Some(owner)),
        );
    }

    #[test]
    fn star_projection_policy_controls_callable_formal_binding() {
        let formals = vec![crate::types::TyParamName::new("T")];
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let declared = Ty::star_projection(Ty::ty_param("T", any));
        let mut view = |_, _: &u8, _| None;

        let mut stopped = HashMap::default();
        constrain_parameters(
            &formals,
            declared,
            Ty::String,
            &7,
            &mut stopped,
            StarProjectionPolicy::Stop,
            &mut view,
        );
        assert_eq!(stopped, HashMap::default());

        let mut descended = HashMap::default();
        constrain_parameters(
            &formals,
            declared,
            Ty::String,
            &7,
            &mut descended,
            StarProjectionPolicy::Descend,
            &mut view,
        );
        assert_eq!(descended.get("T"), Some(&vec![7]));
    }

    fn obj_view(actual: Ty, owner: TypeName) -> Option<(Ty, Vec<Ty>)> {
        let TyKind::Obj(actual_owner, arguments) = actual.non_null().kind() else {
            return None;
        };
        (actual_owner == owner).then_some((actual.non_null(), arguments.to_vec()))
    }

    #[test]
    fn result_alias_binding_strips_use_site_projections_and_prefers_exact_occurrences() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal = Ty::ty_param("T", any);
        let formal_name = crate::types::TyParamName::new("T");
        let array = crate::types::type_name("kotlin/Array");
        let list = crate::types::type_name("kotlin/collections/List");

        // `Array<out T>` with `Array<out String>` binds `T = String`, not `OutProjection(String)`.
        let (_, bindings) = bind_result_alias_arguments(
            vec![formal_name],
            &[vec![any]],
            None,
            [(
                Ty::obj_args_name(array, &[Ty::out_projection(formal)]),
                Ty::obj_args_name(array, &[Ty::out_projection(Ty::String)]),
            )],
            [],
            obj_view,
        );
        assert_eq!(bindings.get(&formal_name), Some(&Ty::String));

        // Standalone `T?` with `String?` strips `?` to `String`.
        let (_, bindings) = bind_result_alias_arguments(
            vec![formal_name],
            &[vec![any]],
            None,
            [(Ty::nullable(formal), Ty::nullable(Ty::String))],
            [],
            obj_view,
        );
        assert_eq!(bindings.get(&formal_name), Some(&Ty::String));

        // `(T?, T)` with `(null, String?)` prefers exact `T` over lossy `T?`.
        let (_, bindings) = bind_result_alias_arguments(
            vec![formal_name],
            &[vec![any]],
            None,
            [
                (Ty::nullable(formal), Ty::Null),
                (formal, Ty::nullable(Ty::String)),
            ],
            [],
            obj_view,
        );
        assert_eq!(bindings.get(&formal_name), Some(&Ty::nullable(Ty::String)));

        // `(T & Any, T)` (both `DefinitelyNotNull` and tightened `TyParam` bound) prefers exact `T`.
        let (_, bindings) = bind_result_alias_arguments(
            vec![formal_name],
            &[vec![any]],
            None,
            [
                (Ty::from(TyKind::DefinitelyNotNull(formal)), Ty::String),
                (formal, Ty::nullable(Ty::String)),
            ],
            [],
            obj_view,
        );
        assert_eq!(bindings.get(&formal_name), Some(&Ty::nullable(Ty::String)));

        let tightened_formal = formal.definitely_non_null();
        let (_, bindings) = bind_result_alias_arguments(
            vec![formal_name],
            &[vec![any]],
            None,
            [
                (tightened_formal, Ty::String),
                (formal, Ty::nullable(Ty::String)),
            ],
            [],
            obj_view,
        );
        assert_eq!(bindings.get(&formal_name), Some(&Ty::nullable(Ty::String)));

        // `List<T>?` preserves nullable `T` as exact.
        let (_, bindings) = bind_result_alias_arguments(
            vec![formal_name],
            &[vec![any]],
            None,
            [(
                Ty::nullable(Ty::obj_args_name(list, &[formal])),
                Ty::nullable(Ty::obj_args_name(list, &[Ty::nullable(Ty::String)])),
            )],
            [],
            obj_view,
        );
        assert_eq!(bindings.get(&formal_name), Some(&Ty::nullable(Ty::String)));

        // `Array<out T?>` strips both `out` and `?`.
        let (_, bindings) = bind_result_alias_arguments(
            vec![formal_name],
            &[vec![any]],
            None,
            [(
                Ty::obj_args_name(array, &[Ty::out_projection(Ty::nullable(formal))]),
                Ty::obj_args_name(array, &[Ty::out_projection(Ty::nullable(Ty::String))]),
            )],
            [],
            obj_view,
        );
        assert_eq!(bindings.get(&formal_name), Some(&Ty::String));

        // `() -> T` extracts `T` from function types.
        let (_, bindings) = bind_result_alias_arguments(
            vec![formal_name],
            &[vec![any]],
            None,
            [(Ty::fun(vec![], formal), Ty::fun(vec![], Ty::Int))],
            [],
            obj_view,
        );
        assert_eq!(bindings.get(&formal_name), Some(&Ty::Int));
    }

    #[test]
    fn compact_publication_strips_projection_around_platform_type() {
        let variable = Ty::ty_param("T", Ty::platform_nullable(Ty::obj("kotlin/Any")));
        let array = crate::types::type_name("kotlin/Array");
        let target = CompactSelectedResultPublication {
            signature: Some(GenericSig {
                formals: vec![crate::types::TyParamName::new("T")],
                formal_bounds: vec![vec![Ty::platform_nullable(Ty::obj("kotlin/Any"))]],
                receiver: None,
                params: vec![Ty::obj_args_name(array, &[Ty::out_projection(variable)])],
                ret: variable,
                return_policy: Default::default(),
            }),
            declared: variable,
            selected: Ty::String,
            receiver: None,
            enhancement: TypeEnhancement::NONE,
            arguments: vec![Some(CompactPublicationArgument {
                parameter: 0,
                vararg_element: false,
            })]
            .into_boxed_slice(),
            explicit_type_arguments: Box::new([]),
            result_alias: None,
            selected_parameters: vec![Ty::obj_args_name(array, &[Ty::out_projection(Ty::String)])]
                .into_boxed_slice(),
            declaring_owner: None,
        };
        let ordinary_arg = Ty::obj_args_name(array, &[Ty::out_projection(Ty::String)]);
        let published_arg = Ty::obj_args_name(
            array,
            &[Ty::out_projection(Ty::platform_nullable(Ty::String))],
        );

        assert_eq!(
            target.publish(None, &[(ordinary_arg, published_arg)], direct_view),
            Ty::platform_nullable(Ty::String),
        );
    }
}
