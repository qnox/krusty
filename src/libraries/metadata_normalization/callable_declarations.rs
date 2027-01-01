//! Kotlin functions and properties normalized into common library candidates.
//!
//! One declaration model covers every place a function or property can sit: at package level, as
//! a member of a class, or named through a classifier with no value operand. The placement decides
//! the candidate's kind and owners; every type stays semantic either way.

use super::parameter_identities::{FunctionParameterIdentities, PropertyParameterIdentities};
use super::type_signatures::{
    declared_function_equality_bound, declared_function_generic_sig, declared_property_generic_sig,
    only_input_type_formals_with_identities, reified_type_parameter_ordinals, EnclosingBounds,
};
use super::TypeParameterIdentities;
use crate::libraries::{
    CallSig, FnFlags, FnKind, FunctionInfo, InlineKind, LibraryCallable, LibraryConst, PropKind,
    PropertyInfo, PropertyProducer, PropertyReadStability,
};
use crate::metadata::semantic::{KotlinFunction, KotlinModality, KotlinProperty};
use crate::types::{stored_value_ty, SemanticCallableOwner, Ty, TyKind, TypeName};

/// Where a normalized function or property is declared and how a call reaches it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CallablePlacement {
    /// A top-level declaration of a package, or an extension declared there.
    Package(TypeName),
    /// A member of a class, or a member extension, dispatched on an instance of `owner`.
    Member {
        owner: TypeName,
        owner_is_interface: bool,
    },
    /// Named through `classifier` with no value operand: a `companion { … }` block member, which
    /// `classifier` declares and whose lexical body owns its private access, or a companion
    /// extension (`companion fun C.name()`), which a package declares. A written receiver names
    /// the classifier and is not a parameter.
    Associated {
        classifier: TypeName,
        declaration_owner: SemanticCallableOwner,
        access_owner: Option<TypeName>,
    },
}

impl CallablePlacement {
    fn declaration_owner(self) -> SemanticCallableOwner {
        match self {
            Self::Package(package) => SemanticCallableOwner::Package(package),
            Self::Member { owner, .. } => SemanticCallableOwner::Classifier(owner),
            Self::Associated {
                declaration_owner, ..
            } => declaration_owner,
        }
    }

    fn owner_is_interface(self) -> bool {
        matches!(
            self,
            Self::Member {
                owner_is_interface: true,
                ..
            }
        )
    }

    fn associated(self) -> (Option<TypeName>, Option<TypeName>) {
        match self {
            Self::Associated {
                classifier,
                access_owner,
                ..
            } => (Some(classifier), access_owner),
            Self::Package(_) | Self::Member { .. } => (None, None),
        }
    }

    /// Whether the declaration's written receiver is an extension receiver parameter.
    fn receiver_is_parameter(self) -> bool {
        !matches!(self, Self::Associated { .. })
    }
}

/// A KLIB inline function's call obligation. A public inline function is an ordinary callable
/// too, so a call may be made when its body is not expanded. An `@InlineOnly` declaration has no
/// standalone code and reified type parameters have no erased meaning, so either one must be
/// expanded at every call.
fn declared_inline(function: &KotlinFunction, reified: bool) -> InlineKind {
    let inline_only = function
        .annotations
        .contains(&crate::types::type_name("kotlin/internal/InlineOnly"));
    InlineKind::from_flags(
        function.is_inline,
        function.is_inline && (inline_only || reified),
    )
}

/// Normalize one function at `placement` into a selection candidate. `enclosing` bounds the type
/// parameters of the classes around the declaration.
///
/// Every type stays semantic: the callable's parameters are the declared ones in physical source
/// order (leading context parameters, then the extension receiver, then value parameters), and its
/// result is the declared result. The candidate names no physical owner or descriptor and carries
/// no provider identity; the provider that publishes it assigns one.
///
/// `parameters` are the function's validated parameter identities, which also prove that its
/// context parameters are a prefix of its parameters.
///
/// Normalization attaches no target realization: a compiler intrinsic or a semantic role is a
/// fact a provider decides from what its artifact says about the declaration's implementation.
///
/// A member is a [`FnKind::Member`], or a [`FnKind::Extension`] when it declares an extension
/// receiver; an associated function is receiver-less and names its classifier.
pub(crate) fn declared_function(
    placement: CallablePlacement,
    function: &KotlinFunction,
    parameters: &FunctionParameterIdentities,
    type_parameters: &TypeParameterIdentities,
    enclosing: &EnclosingBounds,
) -> FunctionInfo {
    let mut generic_sig = declared_function_generic_sig(function, enclosing, type_parameters);
    if !placement.receiver_is_parameter() {
        generic_sig.receiver = None;
    }
    let (contexts, values) = generic_sig
        .params
        .split_at_checked(function.context_count)
        .expect("validated declarations list their context parameters first");
    let params = contexts
        .iter()
        .chain(&generic_sig.receiver)
        .chain(values)
        .copied()
        .collect();
    let kind = match (generic_sig.receiver, placement) {
        (Some(_), _) => FnKind::Extension,
        (None, CallablePlacement::Member { .. }) => FnKind::Member,
        (None, CallablePlacement::Package(_) | CallablePlacement::Associated { .. }) => {
            FnKind::TopLevel
        }
    };
    let reified = reified_type_parameter_ordinals(&function.formals);
    let inline = declared_inline(function, !reified.is_empty());
    let declaration_owner = placement.declaration_owner();
    let is_abstract = function.modality == KotlinModality::Abstract;

    let mut callable = LibraryCallable::library(
        declaration_owner.name(),
        function.name.clone(),
        params,
        generic_sig.ret,
        generic_sig.ret,
        String::new(),
    );
    callable.declaration_owner = Some(declaration_owner);
    callable.owner_is_interface = placement.owner_is_interface();
    callable.is_abstract = is_abstract;
    callable.visibility = function.visibility;
    callable.inline = inline;
    callable.suspend = function.is_suspend;
    if function.is_suspend {
        callable.declared_ret = declared_suspend_result(generic_sig.ret);
    }
    callable.source_receiver = generic_sig.receiver;
    callable.generic_sig = Some(crate::shared::Shared::from(generic_sig.clone()));
    callable.declared_params = Some(generic_sig.parameters_with_receiver(function.context_count));
    if function.is_suspend {
        callable.declared_ret = crate::libraries::declared_nonnull_return(generic_sig.ret);
    }
    callable.reified_type_parameter_ordinals = reified.clone().into_boxed_slice();
    callable.inline_modifiers = function.inline_modifiers.clone().into_boxed_slice();
    callable.context_count = function.context_count;
    callable.annotations = function.annotations.clone().into();
    callable.return_value_status = Some(function.return_value_status);
    callable.contract = function
        .contract
        .as_ref()
        .map(|contract| type_parameters.normalize_contract(contract));
    callable.equality_bound =
        declared_function_equality_bound(function, enclosing, type_parameters);

    let mut normalized = FunctionInfo::plain(kind, generic_sig.receiver, callable);
    (
        normalized.associated_classifier,
        normalized.associated_access_owner,
    ) = placement.associated();
    // A receiver function type (`Recv.() -> R`) is a receiver parameter of the call: publish the
    // mark every lambda-shape site reads, with the receiver its type declares.
    let (lambda_receivers, lambda_receiver_params) = generic_sig
        .params
        .iter()
        .map(|parameter| match parameter.non_null().kind() {
            crate::types::TyKind::Fun(signature) if signature.has_receiver => {
                (signature.params.get(signature.context_count).copied(), true)
            }
            _ => (None, false),
        })
        .unzip();
    normalized.call_sig = CallSig::metadata_function(
        generic_sig.params.len(),
        function.param_names.clone(),
        function.param_defaults.clone(),
        lambda_receivers,
        lambda_receiver_params,
        Vec::new(),
        function.vararg,
    );
    normalized.call_sig.parameter_identities = parameters.arguments.clone().into();
    normalized.call_sig.inline_modifiers = function.inline_modifiers.clone();
    normalized.call_sig.only_input_type_formals =
        only_input_type_formals_with_identities(&function.formals, type_parameters);
    normalized.call_sig.reified_type_parameter_ordinals = reified;
    normalized.generic_sig = Some(generic_sig);
    normalized.context_count = function.context_count;
    normalized.visibility = function.visibility;
    normalized.flags = FnFlags {
        inline,
        reified: function.has_reified_type_params,
        suspend: function.is_suspend,
        operator: function.is_operator,
        infix: function.is_infix,
        is_abstract,
        is_final: function.modality == KotlinModality::Final,
        deprecated_hidden: false,
        inherited_by_delegation: false,
        signature_polymorphic: false,
        return_value_status: Some(function.return_value_status),
        hidden_renamed: false,
        realizes_kotlin_property: false,
    };
    normalized
}

/// The declared result of a suspend function the member hierarchy publishes on the declarations
/// that override it: a non-null classifier or a declared type parameter. `Unit`, a function type
/// and a nullable result have no carrier to publish, since a nullable result crosses the
/// continuation as a box.
fn declared_suspend_result(result: Ty) -> Option<Ty> {
    (!result.is_nullable()
        && matches!(
            result.non_null().kind(),
            TyKind::Obj(..) | TyKind::TyParam(..) | TyKind::Var(..)
        ))
    .then_some(result)
}

/// The declared names of a property's accessors, as the publishing artifact names them.
pub(crate) struct PropertyAccessorNames<'a> {
    pub(crate) getter: &'a str,
    /// Present exactly for a `var`.
    pub(crate) setter: Option<&'a str>,
}

/// Normalize one property at `placement` into a selection candidate.
///
/// The property type and every accessor parameter stay semantic. Each accessor lists its
/// parameters in physical source order (leading context parameters, then the extension receiver,
/// then a setter's value); its result is the property type, or `Unit` for a setter. The candidate
/// names no physical owner, descriptor, or storage and carries no provider identity; the provider
/// that publishes it assigns one to each accessor and to the property. As for functions,
/// normalization attaches no compiler intrinsic and no semantic role to either accessor.
///
/// A member is a [`PropKind::Member`], or a [`PropKind::MemberExtension`] when it declares an
/// extension receiver; an associated property is receiver-less and names its classifier.
pub(crate) fn declared_property(
    placement: CallablePlacement,
    property: &KotlinProperty,
    parameters: &PropertyParameterIdentities,
    type_parameters: &TypeParameterIdentities,
    accessors: PropertyAccessorNames<'_>,
    enclosing: &EnclosingBounds,
) -> PropertyInfo {
    let mut generic_sig = declared_property_generic_sig(property, enclosing, type_parameters);
    if !placement.receiver_is_parameter() {
        generic_sig.receiver = None;
    }
    let receiver = generic_sig.receiver;
    let ty = generic_sig.ret;
    let declaration_owner = placement.declaration_owner();
    let reified = reified_type_parameter_ordinals(&property.formals);
    let getter_params: Vec<Ty> = generic_sig
        .params
        .iter()
        .chain(&receiver)
        .copied()
        .collect();
    let accessor =
        |name: &str,
         params: Vec<Ty>,
         declared_params: Vec<Ty>,
         ret: Ty,
         assigned_values: usize,
         modifiers: &crate::metadata::semantic::KotlinAccessorModifiers| {
            let mut callable = LibraryCallable::library(
                declaration_owner.name(),
                name,
                params,
                ret,
                ret,
                String::new(),
            );
            callable.declared_params = Some(declared_params.into_boxed_slice());
            callable.declaration_owner = Some(declaration_owner);
            callable.owner_is_interface = placement.owner_is_interface();
            callable.is_abstract = modifiers.modality == KotlinModality::Abstract;
            callable.visibility = modifiers.visibility;
            callable.inline = InlineKind::from_flags(
                modifiers.is_inline,
                modifiers.is_inline
                    && (!reified.is_empty()
                        || modifiers
                            .annotations
                            .contains(&crate::types::type_name("kotlin/internal/InlineOnly"))),
            );
            callable.annotations = modifiers.annotations.clone().into();
            callable.reified_type_parameter_ordinals = reified.clone().into_boxed_slice();
            callable.source_receiver = receiver;
            callable.context_count = property.context_count;
            // An accessor's parameters are its context parameters and a setter's assigned value;
            // none of them can write `noinline` or `crossinline`.
            callable.inline_modifiers = vec![
                crate::types::InlineParameterModifier::None;
                property.context_count + assigned_values
            ]
            .into_boxed_slice();
            callable
        };

    let mut getter = accessor(
        accessors.getter,
        getter_params.clone(),
        getter_params.clone(),
        ty,
        0,
        &property.getter_modifiers,
    );
    for annotation in &property.annotations {
        if !getter.annotations.contains(annotation) {
            getter.annotations.edit(|values| values.push(*annotation));
        }
    }
    let mut setter = accessors.setter.map(|name| {
        let params = getter_params
            .iter()
            .copied()
            .chain([stored_value_ty(ty)])
            .collect();
        let declared_params = getter_params.iter().copied().chain([ty]).collect();
        accessor(
            name,
            params,
            declared_params,
            Ty::Unit,
            1,
            &property.setter_modifiers,
        )
    });
    if !generic_sig.formals.is_empty() {
        if let Some(setter) = &mut setter {
            let mut setter_sig = generic_sig.clone();
            setter_sig.params.push(ty);
            setter_sig.ret = Ty::Unit;
            setter.generic_sig = Some(crate::shared::Shared::from(setter_sig));
        }
        getter.generic_sig = Some(crate::shared::Shared::from(generic_sig.clone()));
    }
    // A property typed by a bare type parameter declares it: once specialized to a primitive-bound
    // argument (`Map.Entry<String, Int>.value`) only the declaration tells the erased slot from
    // the applied type.
    if matches!(ty.kind(), crate::types::TyKind::TyParam(..)) {
        getter.declared_ret = Some(ty);
    }

    let compile_time_constant = property
        .constant
        .clone()
        .filter(|_| property.is_const)
        .map(|value| LibraryConst { ty, value });
    let kind = match (receiver, placement) {
        (Some(_), CallablePlacement::Member { .. }) => PropKind::MemberExtension,
        (Some(_), _) => PropKind::Extension,
        (None, CallablePlacement::Member { .. }) => PropKind::Member,
        (None, CallablePlacement::Package(_) | CallablePlacement::Associated { .. }) => {
            PropKind::TopLevel
        }
    };
    let (associated_classifier, associated_access_owner) = placement.associated();
    PropertyInfo {
        stores_backing_field: false,
        name: property.name.clone(),
        kind,
        receiver,
        associated_classifier,
        associated_access_owner,
        companion_associated: associated_classifier.is_some(),
        formals: generic_sig.formals,
        ty,
        context_count: property.context_count,
        context_param_names: property.context_param_names.clone(),
        context_parameter_identities: parameters.contexts.clone(),
        getter,
        setter: setter.map(Box::new),
        setter_visibility: property.setter_modifiers.visibility,
        setter_parameter_name: property.setter_parameter_name.clone(),
        is_const: property.is_const,
        implicit_integer_coercion: property
            .annotations
            .iter()
            .any(|annotation| *annotation == crate::types::wk::implicit_integer_coercion()),
        compile_time_constant,
        metadata_constant_read: false,
        deprecated_hidden: false,
        accessor_availability: Default::default(),
        is_final: property.modality == KotlinModality::Final,
        visibility: property.visibility,
        owner: declaration_owner.name(),
        receiver_rank: 0,
        source_key: None,
        stable_declaration: None,
        source_visible: true,
        getter_declaration: None,
        setter_declaration: None,
        source_member: None,
        producer: PropertyProducer::KotlinAccessor,
        // A dependency property's reads are never stable for smart casts.
        read_stability: PropertyReadStability::Unstable,
        return_value_status: Some(property.return_value_status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::metadata_normalization::parameter_identities::function_parameter_identities;
    use crate::metadata::semantic::{KotlinType, KotlinTypeParameter, KotlinTypeParameterId};

    fn test_function(ret: KotlinType, formals: Vec<KotlinTypeParameter>) -> KotlinFunction {
        KotlinFunction {
            name: "fetch".to_owned(),
            receiver: None,
            params: Vec::new(),
            ret,
            formals,
            param_names: Vec::new(),
            param_defaults: Vec::new(),
            inline_modifiers: Vec::new(),
            vararg: None,
            visibility: crate::types::Visibility::Public,
            modality: KotlinModality::Open,
            is_inline: false,
            has_reified_type_params: false,
            is_suspend: true,
            is_operator: false,
            is_infix: false,
            is_synthesized: false,
            is_expect: false,
            is_external: false,
            is_static: false,
            context_count: 0,
            context_kinds: Vec::new(),
            annotations: Vec::new(),
            annotation_applications: Vec::new(),
            return_value_status: Default::default(),
            contract: None,
            equality_bound: None,
        }
    }

    #[test]
    fn declared_function_records_nonnull_declared_ret() {
        let placement = CallablePlacement::Member {
            owner: crate::types::type_name("demo/Service"),
            owner_is_interface: true,
        };
        let enclosing = EnclosingBounds::default();

        let string_fn = test_function(KotlinType::class("kotlin/String"), Vec::new());
        let string_params = function_parameter_identities(&string_fn).expect("string params");
        let string_tparams = TypeParameterIdentities::from_provider_with_enclosing(
            &string_fn.formals,
            None,
            |_, formal| crate::types::intern(&formal.name),
        );
        let normalized_string = declared_function(
            placement,
            &string_fn,
            &string_params,
            &string_tparams,
            &enclosing,
        );
        assert_eq!(normalized_string.callable.declared_ret, Some(Ty::String));

        let formal = KotlinTypeParameter {
            id: KotlinTypeParameterId(1),
            name: "T".to_owned(),
            reified: false,
            only_input: false,
            variance: crate::types::TypeVariance::Invariant,
            bounds: Vec::new(),
        };
        let generic_fn = test_function(
            KotlinType::Param {
                name: "T".to_owned(),
                id: KotlinTypeParameterId(1),
                nullable: false,
                type_annotations: Box::default(),
            },
            vec![formal],
        );
        let generic_params = function_parameter_identities(&generic_fn).expect("generic params");
        let generic_tparams = TypeParameterIdentities::from_provider_with_enclosing(
            &generic_fn.formals,
            None,
            |_, formal| crate::types::intern(&formal.name),
        );
        let normalized_generic = declared_function(
            placement,
            &generic_fn,
            &generic_params,
            &generic_tparams,
            &enclosing,
        );
        assert_eq!(
            normalized_generic.callable.declared_ret,
            Some(Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any"))))
        );

        let nullable_fn = test_function(
            KotlinType::Class {
                internal: "kotlin/String".to_owned(),
                args: Vec::new(),
                nullable: true,
                shape: Default::default(),
            },
            Vec::new(),
        );
        let nullable_params = function_parameter_identities(&nullable_fn).expect("nullable params");
        let nullable_tparams = TypeParameterIdentities::from_provider_with_enclosing(
            &nullable_fn.formals,
            None,
            |_, formal| crate::types::intern(&formal.name),
        );
        let normalized_nullable = declared_function(
            placement,
            &nullable_fn,
            &nullable_params,
            &nullable_tparams,
            &enclosing,
        );
        assert_eq!(normalized_nullable.callable.declared_ret, None);

        let mut plain_fn = test_function(KotlinType::class("kotlin/String"), Vec::new());
        plain_fn.is_suspend = false;
        let plain_params = function_parameter_identities(&plain_fn).expect("plain params");
        let plain_tparams = TypeParameterIdentities::from_provider_with_enclosing(
            &plain_fn.formals,
            None,
            |_, formal| crate::types::intern(&formal.name),
        );
        let normalized_plain = declared_function(
            placement,
            &plain_fn,
            &plain_params,
            &plain_tparams,
            &enclosing,
        );
        assert_eq!(normalized_plain.callable.declared_ret, None);
    }
}
