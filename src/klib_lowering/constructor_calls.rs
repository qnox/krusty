//! Constructor declarations authenticated independently of function invocation signatures.

use super::class_headers;
use super::decline::KlibBodyDeclineReason;
use super::function_lowering::vararg_parameters::VarargParameters;
use super::klib_types::semantic_type;
use crate::fir::ResolvedParameterIdentity;
use crate::fx_hash::{HashMap, HashSet};
use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::{
    ExternalCallableKind, KlibBodyCallable, KlibBodyClassParameters, KlibDependencyCallable,
    ParamFlags,
};
use crate::metadata::klib_ir::signature_type::KlibIrSignatureType;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrExprId, KlibIrExprKind, KlibIrFunction,
    KlibIrMemberAccess, KlibIrNullability, KlibIrStatement, KlibIrType,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};
use crate::types::{Ty, TyKind, TypeName};

#[derive(Clone)]
pub(super) struct ConstructorDeclaration {
    pub(super) classifier: TypeName,
    params: Vec<Ty>,
    class_parameters: KlibBodyClassParameters,
    defaults: ParamFlags,
    pub(super) semantic_role: Option<crate::types::SemanticCallRole>,
    /// Whether a support unit materializes the class with its members, so that a source class may
    /// extend it. A class the target represents is not, and is the target's to lay out.
    pub(super) class_emits_members: bool,
    /// Whether the constructor's first parameter is the outer instance of an inner class, which
    /// a call supplies as its dispatch receiver ahead of the value arguments.
    pub(super) enclosing_instance: bool,
}

fn mismatch(detail: &str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::SignatureMismatch(detail.to_owned())
}

pub(super) fn require_constructor_kind(
    function: &KlibIrFunction,
) -> Result<(), KlibBodyDeclineReason> {
    if function.base.symbol.kind != KlibIrSymbolKind::Constructor || !function.constructor {
        return Err(mismatch(
            "the selected constructor is not serialized in a constructor slot",
        ));
    }
    Ok(())
}

/// The constructor's initial delegation and the statements it runs afterwards.
pub(super) fn secondary_body<'a>(
    arena: &'a KlibIrArena,
    function: &'a KlibIrFunction,
) -> Result<Option<(&'a KlibIrMemberAccess, &'a [KlibIrStatement])>, KlibBodyDeclineReason> {
    let Some(KlibIrBody::Block(statements)) = &function.body else {
        return Ok(None);
    };
    let Some((KlibIrStatement::Expression(delegate), statements)) = statements.split_first() else {
        return Err(mismatch("a secondary constructor does not delegate"));
    };
    let KlibIrExprKind::DelegatingConstructorCall(access) = &arena.expr(*delegate).kind else {
        return Err(mismatch(
            "a secondary constructor does not delegate before its own statements",
        ));
    };
    Ok(Some((access, statements)))
}

pub(super) fn authenticate(
    selected: KlibBodyCallable<'_>,
    bodies: &KlibDeclarationBodies,
) -> Result<ConstructorDeclaration, KlibBodyDeclineReason> {
    let mut declaration = authenticate_declaration(selected)?;
    let header = class_headers::authenticate(selected, bodies)?;
    let function = header.function;
    require_constructor_kind(function)?;
    if !function.type_parameters.is_empty() {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "constructor-owned type parameters",
        ));
    }
    if function.extension_receiver.is_some()
        || !function.context_parameters.is_empty()
        || selected.context_count() != 0
        || function.companion_extension_class.is_some()
    {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a constructor receiver or context",
        ));
    }
    // Only an inner class's constructor takes the outer instance, as its dispatch receiver.
    let outer = match (&function.dispatch_receiver, header.outer) {
        (Some(receiver), Some(outer)) => {
            if semantic_type(header.arena, &header.types, receiver.ty)? != outer.ty {
                return Err(mismatch(
                    "an inner class constructor receives another outer instance",
                ));
            }
            Some(outer.ty)
        }
        (None, None) => None,
        _ => {
            return Err(mismatch(
                "a constructor's outer instance disagrees with its class being inner",
            ))
        }
    };
    if function.name != selected.name()
        || crate::metadata::semantic::declaration_visibility(function.base.flags)
            != selected.visibility()
        || !function.overridden.is_empty()
        || function.regular_parameters.len() != selected.params().len()
        || selected.parameter_identities().len() != selected.params().len()
    {
        return Err(mismatch(
            "the serialized constructor header disagrees with its declaration",
        ));
    }
    let defaults = declaration.defaults;
    let compiled_parameters = header
        .contract
        .compiled_constructor_parameters(selected.signature());
    if compiled_parameters.is_some_and(|parameters| parameters.len() != selected.params().len()) {
        return Err(mismatch(
            "the provider's compiled constructor parameter count disagrees with its declaration",
        ));
    }
    let mut symbols = HashSet::default();
    let mut varargs = VarargParameters::default();
    // A call is checked against what the library's IR serializes, which a compiler plugin may have
    // widened beyond the declared parameter types.
    let mut serialized = Vec::with_capacity(function.regular_parameters.len());
    for (index, parameter) in function.regular_parameters.iter().enumerate() {
        let ty = semantic_type(header.arena, &header.types, parameter.ty)?;
        let expected_type = match compiled_parameters {
            Some(parameters) => {
                parameters[index] == KlibIrSignatureType::read(header.arena, parameter.ty)
            }
            None => selected.params()[index] == ty,
        };
        if parameter.base.symbol.kind != KlibIrSymbolKind::ValueParameter
            || !symbols.insert(&parameter.base.symbol)
            || selected.parameter_identities()[index]
                != ResolvedParameterIdentity::Source(parameter.name.as_str().into())
            || !expected_type
            || parameter.default_value.is_some() != defaults[index]
        {
            return Err(mismatch(
                "a constructor value parameter disagrees with its declaration",
            ));
        }
        serialized.push(ty);
        if let Some(element) = parameter.vararg_element_type {
            varargs.record(
                index,
                true,
                ty,
                semantic_type(header.arena, &header.types, element)?,
            )?;
        }
    }
    varargs.authenticate(Some(selected), false)?;
    if !matches!(header.arena.ty(function.return_type),
        KlibIrType::Simple { classifier, nullability: KlibIrNullability::NotSpecified | KlibIrNullability::DefinitelyNotNull, .. }
        if classifier.kind == KlibIrSymbolKind::Class
            && classifier.signature == KlibIrSignature::Public(header.contract.signature.clone()))
    {
        return Err(mismatch(
            "a constructor result names another class declaration",
        ));
    }
    let result = semantic_type(header.arena, &header.types, function.return_type)?;
    let expected = Ty::obj_args_name(
        header.contract.classifier,
        &header.contract.parameters.formals,
    );
    if result != expected {
        return Err(mismatch(
            "a constructor result is not its declared class application",
        ));
    }
    declaration.params = serialized;
    Ok(match outer {
        Some(outer) => declaration.with_outer_instance(outer),
        None => declaration,
    })
}

/// Declaration authentication for an already defined initializer. This does not authorize
/// materialization or allocation: the caller must hold the exact producer-definition capability.
/// A known serialized declaration still follows the complete ordinary authentication path.
pub(super) fn authenticate_retained(
    selected: KlibBodyCallable<'_>,
    bodies: &KlibDeclarationBodies,
) -> Result<ConstructorDeclaration, KlibBodyDeclineReason> {
    let declaration = authenticate_declaration(selected)?;
    let class = class_headers::authenticate_contract(selected)?;
    let known_class = bodies
        .class_header(&selected.identity().module, &class.signature)
        .map_err(mismatch)?
        .is_some();
    if known_class || bodies.function(selected.identity()).is_some() {
        return authenticate(selected, bodies);
    }
    if class.kind != crate::libraries::TypeKind::Class
        || class.is_value
        || class.is_inner
        || class.is_expect
    {
        return Err(mismatch(
            "an emitted initializer has an incompatible declaring class",
        ));
    }
    class_headers::class_parameter_identities(&class.parameters)?;
    Ok(declaration)
}

fn authenticate_declaration(
    selected: KlibBodyCallable<'_>,
) -> Result<ConstructorDeclaration, KlibBodyDeclineReason> {
    if selected.kind() != ExternalCallableKind::Constructor
        || selected.name() != "<init>"
        || selected.ret() != Ty::Unit
        || selected.generic_signature().is_some()
        || !selected.type_parameters().is_empty()
        || !selected.reified_type_parameter_ordinals().is_empty()
    {
        return Err(mismatch(
            "a constructor has an incompatible selected invocation contract",
        ));
    }
    let class = class_headers::authenticate_contract(selected)?;
    if selected.context_count() != 0
        || selected.accessor().is_some()
        || selected.singleton_dispatch().is_some()
        || selected.singleton_classifier().is_some()
        || selected.companion_receiver().is_some()
        || selected.declaration_owner()
            != Some(crate::types::SemanticCallableOwner::Classifier(
                class.classifier,
            ))
        || selected.parameter_identities().len() != selected.params().len()
    {
        return Err(mismatch(
            "a constructor has an incompatible declared parameter frame",
        ));
    }
    let defaults = selected
        .parameter_defaults()
        .ok_or_else(|| mismatch("a constructor has no known declared default parameters"))?;
    if defaults.len() != selected.params().len() {
        return Err(mismatch(
            "constructor default flags are not parallel to its parameters",
        ));
    }
    let mut parameters = HashSet::default();
    for parameter in selected.parameter_identities() {
        let ResolvedParameterIdentity::Source(name) = parameter else {
            return Err(mismatch(
                "a constructor has incompatible declared parameter identities",
            ));
        };
        if !parameters.insert(name.as_ref()) {
            return Err(mismatch(
                "a constructor has incompatible declared parameter identities",
            ));
        }
    }
    if selected
        .vararg_index()
        .is_some_and(|ordinal| ordinal >= selected.params().len())
    {
        return Err(mismatch(
            "a constructor has an invalid declared vararg ordinal",
        ));
    }
    Ok(ConstructorDeclaration {
        classifier: class.classifier,
        params: selected.params().to_vec(),
        class_parameters: class.parameters.clone(),
        defaults,
        semantic_role: selected.semantic_role(),
        class_emits_members: class.emits_members(),
        enclosing_instance: false,
    })
}

/// The frozen invocation contract of the compiler root, independently of an executable body.
pub(super) fn authenticate_root_declaration(
    selected: KlibBodyCallable<'_>,
) -> Result<(), KlibBodyDeclineReason> {
    let owner = crate::types::wk::any();
    let class = selected
        .class_contract()
        .ok_or_else(|| mismatch("a root constructor has no declared class"))?;
    if selected.kind() != ExternalCallableKind::Constructor
        || selected.ret() != Ty::Unit
        || selected.name() != "<init>"
        || !selected.params().is_empty()
        || !selected.parameter_identities().is_empty()
        || selected.context_count() != 0
        || selected.generic_signature().is_some()
        || !selected.type_parameters().is_empty()
        || selected.semantic_role().is_some()
        || selected.compiler_intrinsic().is_some()
        || selected.range_construction().is_some()
        || selected.singleton_dispatch().is_some()
        || selected.singleton_classifier().is_some()
        || selected.companion_receiver().is_some()
        || selected.accessor().is_some()
        || selected.visibility() != crate::types::Visibility::Public
        || selected.declaration_modifiers().is_some_and(|modifiers| {
            modifiers.is_inline || modifiers.is_suspend || modifiers.property_is_external
        })
        || !selected.reified_type_parameter_ordinals().is_empty()
        || selected.vararg_index().is_some()
        || selected
            .parameter_defaults()
            .is_none_or(|defaults| !defaults.is_empty())
        || selected.declaration_owner()
            != Some(crate::types::SemanticCallableOwner::Classifier(owner))
        || class.module != selected.identity().module
        || class.classifier != owner
        || class.signature
            != crate::metadata::id_signature::KlibPublicIdSignature::classifier(owner)
        || class.primary_constructor.as_ref().is_some_and(|primary| {
            selected.signature()
                != &crate::libraries::KlibDeclarationSignature::Public(primary.clone())
        })
        || class.kind != crate::libraries::TypeKind::Class
        || class.is_value
        || class.is_inner
        || class.is_expect
        || !class.parameters.formals.is_empty()
        || !class.parameters.bounds.is_empty()
        || !class.parameters.variances.is_empty()
        || class.parameters.own_count != 0
    {
        return Err(mismatch(
            "a frozen root constructor has an incompatible declaration contract",
        ));
    }
    Ok(())
}

/// Validate a known serialized root header; absence of its body does not erase contradictions.
pub(super) fn authenticate_root_header(
    identity: &KlibDependencyCallable,
    bodies: &KlibDeclarationBodies,
) -> Result<(), KlibBodyDeclineReason> {
    let member = bodies
        .class_member_header(
            identity,
            &crate::metadata::id_signature::KlibPublicIdSignature::classifier(
                crate::types::wk::any(),
            ),
            Some(crate::libraries::KlibAccessorRole::Getter),
        )
        .map_err(mismatch)?
        .ok_or_else(|| mismatch("a known root constructor is not its class's member"))?;
    let function = member.function;
    require_constructor_kind(function)?;
    if member.class.base.symbol.kind != KlibIrSymbolKind::Class
        || crate::metadata::semantic::class_kind(member.class.base.flags)
            != crate::libraries::TypeKind::Class
        || crate::metadata::semantic::class_is_value(member.class.base.flags)
        || member.class.value_class_representation.is_some()
        || crate::metadata::semantic::declaration_visibility(function.base.flags)
            != crate::types::Visibility::Public
        || !member.class.type_parameters.is_empty()
        || !member.class.supertypes.is_empty()
        || function.name != "<init>"
        || !function.regular_parameters.is_empty()
        || !function.context_parameters.is_empty()
        || function.dispatch_receiver.is_some()
        || function.extension_receiver.is_some()
        || !function.type_parameters.is_empty()
        || !function.overridden.is_empty()
        || function.companion_extension_class.is_some()
        || !matches!(member.arena.ty(function.return_type), KlibIrType::Simple {
            classifier, nullability: KlibIrNullability::NotSpecified | KlibIrNullability::DefinitelyNotNull,
            arguments, ..
        } if classifier.kind == KlibIrSymbolKind::Class && arguments.is_empty()
            && classifier.signature == KlibIrSignature::Public(crate::metadata::id_signature::KlibPublicIdSignature::classifier(crate::types::wk::any())))
    {
        return Err(mismatch(
            "a known root constructor has an incompatible serialized header",
        ));
    }
    Ok(())
}

impl ConstructorDeclaration {
    pub(super) fn declared_parameters(&self) -> &[Ty] {
        &self.params
    }

    /// The element of the authenticated array constructor taking a size and an element
    /// initializer: `kotlin.Array<T>`'s, whose element is its type parameter, or a primitive
    /// array class's, whose element is the primitive. Constructor authentication already checks
    /// the selected name and serialized declaration.
    pub(super) fn array_initializer_element(&self) -> Option<Ty> {
        if self.enclosing_instance || self.defaults.as_slice() != [false, false] {
            return None;
        }
        let [Ty::Int, initializer] = self.params.as_slice() else {
            return None;
        };
        let element = if self.classifier == crate::types::wk::array() {
            match (
                self.class_parameters.own_count,
                self.class_parameters.formals.as_ref(),
            ) {
                (1, [element]) => *element,
                _ => return None,
            }
        } else {
            let element = crate::types::prim_array_element(self.classifier)
                .filter(|element| !element.is_unsigned())?;
            if self.class_parameters.own_count != 0 {
                return None;
            }
            element
        };
        matches!(initializer.kind(), TyKind::Fun(function)
            if function.params == [Ty::Int]
                && function.ret == element
                && function.context_count == 0
                && !function.has_receiver
                && !function.suspend)
        .then_some(element)
    }

    /// A constructor this library materializes for a file-local class, with no provider record.
    pub(super) fn local(
        classifier: TypeName,
        params: Vec<Ty>,
        class_parameters: KlibBodyClassParameters,
        defaults: ParamFlags,
    ) -> Self {
        Self {
            classifier,
            params,
            class_parameters,
            defaults,
            semantic_role: None,
            class_emits_members: true,
            enclosing_instance: false,
        }
    }

    /// The same declaration of an inner class, whose first parameter is its outer instance.
    pub(super) fn with_enclosing_instance(mut self) -> Self {
        self.enclosing_instance = true;
        self
    }

    /// Another constructor of the same installed class, with its own value parameters.
    pub(super) fn with_local_parameters(&self, params: Vec<Ty>, defaults: ParamFlags) -> Self {
        Self {
            params,
            defaults,
            ..self.clone()
        }
    }

    /// The published declaration of an inner class, whose parameters do not list the outer
    /// instance of type `outer` it takes first.
    fn with_outer_instance(mut self, outer: Ty) -> Self {
        self.params.insert(0, outer);
        self.defaults.insert(0, false);
        self.with_enclosing_instance()
    }

    pub(super) fn default_allowed(&self, ordinal: usize) -> bool {
        self.defaults.get(ordinal).copied().unwrap_or(false)
    }

    /// Whether `result` is the class type applied to `arguments`, or that type with some argument
    /// approximated by a projection of it. A call whose type argument is inferred from a captured
    /// star projection carries the argument's bound and the approximated type `C<out Bound>`.
    fn call_type_covers(&self, arguments: &[Ty], result: Ty) -> bool {
        if result == Ty::obj_args_name(self.classifier, arguments) {
            return true;
        }
        let TyKind::Obj(classifier, applied) = result.kind() else {
            return false;
        };
        classifier == self.classifier
            && applied.len() == arguments.len()
            && applied.iter().zip(arguments).all(|(applied, argument)| {
                *applied == *argument
                    || match applied.kind() {
                        TyKind::StarProjection(_) => true,
                        TyKind::InProjection(bound) | TyKind::OutProjection(bound) => {
                            bound == *argument
                        }
                        _ => false,
                    }
            })
    }

    /// The declared parameters of the constructor, each type parameter of its class read at the
    /// bound the class declares it with, and the class's type parameters: the site a
    /// star-projected argument of a call is captured at.
    pub(super) fn capture_formals(&self) -> (Vec<Ty>, Vec<crate::types::TyParamName>) {
        let mut names = Vec::new();
        let mut bindings = HashMap::default();
        for (formal, bounds) in self
            .class_parameters
            .formals
            .iter()
            .zip(self.class_parameters.bounds.iter())
        {
            let TyKind::TyParam(name, _) = formal.kind() else {
                continue;
            };
            bindings.insert(
                name,
                Ty::ty_param(name.as_str(), declared_upper_bound(bounds)),
            );
            names.push(name);
        }
        let parameters = self
            .params
            .iter()
            .map(|declared| crate::types::ty_subst_formals(*declared, &names, &bindings))
            .collect();
        (parameters, names)
    }

    pub(super) fn instantiate(
        &self,
        arguments: &[Ty],
        result: Ty,
        mut proves: impl FnMut(Ty, Ty) -> bool,
    ) -> Result<Vec<Ty>, KlibBodyDeclineReason> {
        if arguments.len() != self.class_parameters.formals.len() {
            return Err(mismatch(
                "a constructor passes another number of class type arguments",
            ));
        }
        let mut bindings = HashMap::default();
        for (formal, argument) in self.class_parameters.formals.iter().zip(arguments) {
            if argument.contains_error()
                || argument.mentions_pending()
                || matches!(
                    argument.kind(),
                    TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_)
                )
            {
                return Err(mismatch("a constructor has an invalid class type argument"));
            }
            let TyKind::TyParam(name, _) = formal.kind() else {
                return Err(mismatch(
                    "a constructor class formal has no semantic identity",
                ));
            };
            bindings.insert(name.as_str().to_owned(), *argument);
        }
        if !self.call_type_covers(arguments, result) {
            return Err(mismatch(
                "a constructor call result disagrees with its class arguments",
            ));
        }
        for (argument, bounds) in arguments.iter().zip(&self.class_parameters.bounds) {
            let implicit;
            let bounds = if bounds.is_empty() {
                implicit = [Ty::nullable(Ty::obj("kotlin/Any"))];
                implicit.as_slice()
            } else {
                bounds.as_slice()
            };
            for bound in bounds {
                let bound = crate::types::ty_subst_applied_arguments(*bound, &bindings);
                if bound.contains_error() || bound.mentions_pending() || !proves(*argument, bound) {
                    return Err(mismatch(
                        "a constructor class argument does not meet its declared bounds",
                    ));
                }
            }
        }
        // The call type's arguments bind the class parameters as a member call's receiver does, a
        // star reading as the star of its declared bound; a parameter over a captured one is
        // placed at its bound.
        let formal_names = self
            .class_parameters
            .formals
            .iter()
            .filter_map(|formal| match formal.kind() {
                TyKind::TyParam(name, _) => Some(name.as_str().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let parameters = crate::types::TypeParameters::invariant(
            formal_names.clone(),
            self.class_parameters.bounds.to_vec(),
        );
        let call_arguments = crate::libraries::application_arguments_with_star_bounds(
            &parameters,
            result.type_args(),
        );
        let applied: HashMap<String, Ty> = formal_names.into_iter().zip(call_arguments).collect();
        Ok(self
            .params
            .iter()
            .map(|declared| {
                let parameter = crate::types::ty_subst_applied_arguments(*declared, &applied);
                argument_expectation(*declared, parameter, &applied)
            })
            .collect())
    }
}

/// The upper bound a class type parameter declares: the one bound, the intersection of several,
/// or `Any?` when it declares none.
fn declared_upper_bound(bounds: &[Ty]) -> Ty {
    match bounds {
        [] => Ty::nullable(Ty::obj_name(crate::types::wk::any())),
        [bound] => *bound,
        bounds => Ty::intersection(bounds),
    }
}

/// The type an argument for the parameter `declared` is checked against, where `parameter` is
/// `declared` at the call's receiver, which binds the class's type parameters to `bindings`. A
/// class type parameter the receiver reads through an `in` or a star projection (`E` on a
/// `MutableCollection<in T>`, `T` on a `Comparable<*>`) has a captured type. kotlinc approximates
/// every occurrence of that captured type in the parameter to the type parameter's bound when it
/// places the argument's implicit casts: at the top (`add(element: E)` takes an `Any?`) and
/// inside the parameter type (`addAll(elements: Collection<E>)` takes a `Collection<Any?>`).
pub(super) fn argument_expectation(
    declared: Ty,
    parameter: Ty,
    bindings: &crate::fx_hash::HashMap<String, Ty>,
) -> Ty {
    let approximations = bindings
        .iter()
        .filter(|(_, binding)| {
            matches!(
                binding.kind(),
                crate::types::TyKind::InProjection(_) | crate::types::TyKind::StarProjection(_)
            )
        })
        .filter_map(|(name, _)| {
            let bound = declared.type_parameter_occurrence_bound(name)?;
            Some((name.clone(), bound.substitute_erased(bindings)))
        })
        .collect::<Vec<_>>();
    if approximations.is_empty() {
        return parameter;
    }
    let mut approximated = bindings.clone();
    approximated.extend(approximations);
    declared.substitute_erased(&approximated)
}

/// A constructor call's arguments in its constructor's parameter order: an inner class's outer
/// instance, its dispatch receiver, comes first, as a flat argument list already orders it.
pub(super) fn constructor_arguments(
    access: &KlibIrMemberAccess,
    enclosing_instance: bool,
) -> Result<Vec<Option<KlibIrExprId>>, KlibBodyDeclineReason> {
    match &access.arguments {
        KlibIrArguments::Flat(values) => Ok(values.clone()),
        KlibIrArguments::Split {
            dispatch_receiver: None,
            extension_receiver: None,
            values,
        } if !enclosing_instance => Ok(values.clone()),
        KlibIrArguments::Split {
            dispatch_receiver: Some(outer),
            extension_receiver: None,
            values,
        } if enclosing_instance => Ok(std::iter::once(Some(*outer))
            .chain(values.iter().copied())
            .collect()),
        _ => Err(mismatch(
            "a constructor call supplies a dispatch or extension receiver",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::klib_lowering::{klib_types::KlibTypeParameters, type_evidence};
    use crate::types::{type_name, TypeVariance};

    fn declaration(formals: Vec<Ty>, bounds: Vec<Vec<Ty>>) -> ConstructorDeclaration {
        let count = formals.len();
        ConstructorDeclaration {
            classifier: type_name("demo/Carrier"),
            params: formals.clone(),
            class_parameters: KlibBodyClassParameters {
                formals: formals.into_boxed_slice(),
                bounds: bounds.into_boxed_slice(),
                variances: vec![TypeVariance::Invariant; count].into_boxed_slice(),
                own_count: count,
            },
            defaults: ParamFlags::repeat(false, count),
            semantic_role: None,
            class_emits_members: true,
            enclosing_instance: false,
        }
    }

    #[test]
    fn array_initialization_requires_the_declared_array_element_and_index_types() {
        let bound = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
        let element = Ty::ty_param("kotlin.Array.T", bound);
        let mut array = declaration(vec![element], vec![vec![bound]]);
        array.classifier = crate::types::wk::array();
        array.params = vec![Ty::Int, Ty::fun(vec![Ty::Int], element)];
        array.defaults = ParamFlags::repeat(false, 2);
        assert!(array.array_initializer_element().is_some());

        let mut other_owner = array.clone();
        other_owner.classifier = type_name("fixture/Array");
        let mut other_index = array.clone();
        other_index.params[1] = Ty::fun(vec![Ty::Long], element);
        let mut other_result = array.clone();
        other_result.params[1] = Ty::fun(vec![Ty::Int], Ty::ty_param("fixture.Other.T", bound));
        let mut defaulted = array;
        defaulted.defaults = ParamFlags::repeat(true, 2);
        for constructor in [other_owner, other_index, other_result, defaulted] {
            assert!(constructor.array_initializer_element().is_none());
        }
    }

    #[test]
    fn a_primitive_array_initialization_stores_its_primitive_element() {
        let mut ints = declaration(vec![], vec![]);
        ints.classifier = type_name("kotlin/IntArray");
        ints.params = vec![Ty::Int, Ty::fun(vec![Ty::Int], Ty::Int)];
        ints.defaults = ParamFlags::repeat(false, 2);
        assert_eq!(ints.array_initializer_element(), Some(Ty::Int));

        let mut wrong_element = ints.clone();
        wrong_element.params[1] = Ty::fun(vec![Ty::Int], Ty::Long);
        let mut unsigned = ints.clone();
        unsigned.classifier = type_name("kotlin/UIntArray");
        let mut other_owner = ints;
        other_owner.classifier = type_name("fixture/IntArray");
        for constructor in [wrong_element, unsigned, other_owner] {
            assert!(constructor.array_initializer_element().is_none());
        }
    }

    #[test]
    fn a_capture_site_reads_a_class_parameter_at_its_whole_declared_bound() {
        let any = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
        let left = Ty::obj("demo/Left");
        let right = Ty::obj("demo/Right");
        let formals = vec![
            Ty::ty_param("demo.Carrier.A", any),
            Ty::ty_param("demo.Carrier.B", any),
            Ty::ty_param("demo.Carrier.C", any),
        ];
        let mut carrier = declaration(formals.clone(), vec![vec![left, right], vec![left], vec![]]);
        carrier.params = formals;
        let (parameters, _) = carrier.capture_formals();
        let bounds: Vec<Option<Ty>> = parameters.iter().map(|ty| ty.ty_param_bound()).collect();
        assert_eq!(
            bounds,
            vec![
                Some(Ty::intersection(&[left, right])),
                Some(left),
                Some(any)
            ]
        );
    }

    #[test]
    fn klib_constructor_substitution_proves_secondary_interdependent_and_f_bounds() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let left = Ty::obj("demo/Left");
        let right = Ty::obj("demo/Right");
        let a = Ty::ty_param("demo.Carrier.A", any);
        let b = Ty::ty_param("demo.Carrier.B", any);
        let c = Ty::ty_param("demo.Carrier.C", any);
        let comparable = |ty| Ty::obj_args_name(type_name("demo/Comparable"), &[ty]);
        let declaration = declaration(
            vec![a, b, c],
            vec![vec![left, right], vec![a], vec![comparable(c)]],
        );
        let t = Ty::ty_param("demo.caller.T", left);
        let u = Ty::ty_param("demo.caller.U", any);
        let v = Ty::ty_param("demo.caller.V", any);
        let args = [t, u, v];
        let result = Ty::obj_args_name(declaration.classifier, &args);
        let mut caller = KlibTypeParameters::default();
        assert!(caller.record_bounds(t, vec![left, right]));
        assert!(caller.record_bounds(u, vec![any, t]));
        assert!(caller.record_bounds(v, vec![comparable(v)]));
        let instantiate = |caller: &KlibTypeParameters| {
            declaration.instantiate(&args, result, |argument, bound| {
                type_evidence::satisfies(None, caller, argument, bound)
            })
        };
        assert_eq!(instantiate(&caller).unwrap(), args);
        for missing in 0..3 {
            let mut incomplete = KlibTypeParameters::default();
            assert!(incomplete.record_bounds(
                t,
                if missing == 0 {
                    vec![left]
                } else {
                    vec![left, right]
                }
            ));
            assert!(incomplete.record_bounds(
                u,
                if missing == 1 {
                    vec![any]
                } else {
                    vec![any, t]
                }
            ));
            assert!(incomplete.record_bounds(
                v,
                if missing == 2 {
                    vec![any]
                } else {
                    vec![comparable(v)]
                }
            ));
            assert!(
                instantiate(&incomplete).is_err(),
                "bound {missing} cannot be inferred from a carried primary bound"
            );
        }
    }

    #[test]
    fn klib_constructor_call_typed_by_an_approximated_capture_accepts_the_projected_value() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal = Ty::ty_param("demo.Carrier.T", any);
        let selector = |argument| Ty::obj_args("demo/Sel", &[argument]);
        let mut declaration = declaration(vec![formal], vec![vec![]]);
        declaration.params = vec![selector(formal)];
        let approximated = Ty::obj_args_name(declaration.classifier, &[Ty::out_projection(any)]);
        assert_eq!(
            declaration
                .instantiate(&[any], approximated, |_, _| true)
                .unwrap(),
            [selector(Ty::out_projection(any))]
        );
        let unrelated = Ty::obj_args_name(
            declaration.classifier,
            &[Ty::out_projection(Ty::obj("demo/Other"))],
        );
        assert!(declaration
            .instantiate(&[any], unrelated, |_, _| true)
            .is_err());
    }

    #[test]
    fn klib_constructor_substitution_checks_result_arity_and_every_bound() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal = Ty::ty_param("demo.Carrier.T", any);
        let marker = Ty::obj("demo/Marker");
        let declaration = declaration(vec![formal], vec![vec![any, marker]]);
        let argument = Ty::obj("demo/Actual");
        let result = Ty::obj_args_name(declaration.classifier, &[argument]);
        let mut proofs = Vec::new();
        assert_eq!(
            declaration
                .instantiate(&[argument], result, |source, bound| {
                    proofs.push((source, bound));
                    true
                })
                .unwrap(),
            [argument]
        );
        assert_eq!(proofs, [(argument, any), (argument, marker)]);
        assert!(declaration
            .instantiate(&[argument], result, |_, bound| bound == any)
            .is_err());
        assert!(declaration
            .instantiate(&[argument], Ty::obj_name(declaration.classifier), |_, _| {
                true
            })
            .is_err());
        assert!(declaration.instantiate(&[], result, |_, _| true).is_err());
        for invalid in [Ty::Error, Ty::out_projection(argument)] {
            assert!(declaration
                .instantiate(
                    &[invalid],
                    Ty::obj_args_name(declaration.classifier, &[invalid]),
                    |_, _| true
                )
                .is_err());
        }
        assert!(!declaration.default_allowed(0));
        assert!(!declaration.default_allowed(1));
    }
}
