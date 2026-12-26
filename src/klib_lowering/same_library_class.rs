//! A non-public class used by a body of the library that declares it.
//!
//! A file-local signature names a declaration only inside the KLIB that serialized it. The same
//! file and slot in another library are a different declaration and stay refused. The class is
//! not published, so lowering materializes it in the unit that lowers the body, and the
//! constructor call builds that class instead of an external dependency constructor.
//!
//! Fields are stored from their initializer expressions, in member order, through the same
//! initialization steps a public class uses. Supertypes written on the class are the supertypes
//! subtyping reads: `Any`, because the constructor's delegation to it was authenticated, or an
//! interface this library's producer graph serializes. Any other hierarchy is refused before the
//! class is admitted.
//!
//! A non-public interface is installed the same way without a constructor: it declares abstract
//! members only, so no class of this unit implements it unless a later preparation admits one. A
//! type test or a member call of it needs the installed interface to name.
//!
//! A class private to its enclosing class is linked the same way. Its signatures are public, but
//! no provider publishes it and no other library names it.

use super::class_initialization::{record_initializer, InitializationStep};
use super::class_storage::{member_field, stored_field};
use super::constructor_calls::{require_constructor_kind, ConstructorDeclaration};
use super::decline::KlibBodyDeclineReason;
use super::function_lowering::{local_initializer_header, local_member_header, FunctionHeader};
use super::klib_types::{semantic_type_in, KlibTypeParameters};
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{
    ClassId, IrClass, IrConstructorAccess, IrConstructorTarget, IrCtorArg,
    IrCtorParameterProvenance, IrField,
};
use crate::klib_libraries::{KlibDeclarationBodies, LocatedClass, LocatedMember};
use crate::libraries::{KlibBodyClassParameters, KlibDependencyCallable, TypeKind};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrClass, KlibIrExprId, KlibIrExprKind,
    KlibIrFunction, KlibIrMember, KlibIrMemberAccess, KlibIrStatement, KlibIrType,
    KlibIrTypeParameter, KlibIrValueClassRepresentation, KlibIrVariance,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::metadata::semantic::{
    class_is_value, class_kind, declaration_modality, declaration_visibility, KotlinModality,
};
use crate::types::{Ty, TyKind, TypeName, TypeVariance, Visibility};

/// The module and file-local signature that identify one declaration inside one library.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub(super) struct LocalIdentity {
    pub(super) module: String,
    pub(super) signature: KlibIrSignature,
}

/// The constructor a same-library file-local construction invokes.
pub(super) struct LocalConstructor {
    pub(super) declaration: ConstructorDeclaration,
    pub(super) access: IrConstructorAccess,
    /// Whether the constructor creates the one instance of an object.
    pub(super) object: bool,
    /// The constructor's place in its class: 0 for the primary, `n` for the `n`th secondary.
    pub(super) ordinal: u32,
}

/// A secondary constructor of a materialized class.
pub(super) struct LocalSecondaryConstruction {
    pub(super) constructor: KlibIrSignature,
    pub(super) declaration: ConstructorDeclaration,
    pub(super) access: IrConstructorAccess,
}

/// The constructor that builds a materialized class, which an interface does not have.
pub(super) struct LocalConstruction {
    pub(super) constructor: KlibIrSignature,
    pub(super) declaration: ConstructorDeclaration,
    pub(super) access: IrConstructorAccess,
    /// Whether [`MaterializedLocalClass::class`] is an object.
    pub(super) object: bool,
    /// The class's secondary constructors, in the order of their places from 1.
    pub(super) secondaries: Vec<LocalSecondaryConstruction>,
}

impl LocalConstruction {
    /// The constructor `signature` of the class, by its place, when the class declares it.
    fn select(&self, signature: &KlibIrSignature) -> Option<LocalConstructor> {
        if self.constructor == *signature {
            return Some(LocalConstructor {
                declaration: self.declaration.clone(),
                access: self.access,
                object: self.object,
                ordinal: 0,
            });
        }
        let index = self
            .secondaries
            .iter()
            .position(|secondary| secondary.constructor == *signature)?;
        let secondary = &self.secondaries[index];
        Some(LocalConstructor {
            declaration: secondary.declaration.clone(),
            access: secondary.access,
            object: false,
            ordinal: u32::try_from(index + 1).expect("a constructor ordinal fits u32"),
        })
    }
}

/// One file-local class or interface materialized in the unit that lowers its library's bodies.
pub(super) struct MaterializedLocalClass {
    pub(super) class: ClassId,
    pub(super) classifier: TypeName,
    /// `None` for an interface.
    pub(super) construction: Option<LocalConstruction>,
    pub(super) formals: Vec<Ty>,
    /// The supertypes written on [`Self::class`]. Subtyping reads this same list.
    pub(super) supertypes: Vec<Ty>,
    pub(super) self_type: Ty,
    pub(super) class_type_parameters: Vec<String>,
}

/// A field the class initializer and its members store through, in declaration order.
#[derive(Clone, Copy)]
pub(super) struct LocalStoredField<'a> {
    pub(super) symbol: &'a KlibIrSymbol,
    pub(super) ty: Ty,
    pub(super) final_: bool,
}

/// The initializer frame queued for a file-local class.
pub(super) struct LocalInitialize<'a> {
    pub(super) class: ClassId,
    /// The serialized declaration of `class`.
    pub(super) declaring: &'a KlibIrSymbol,
    pub(super) receiver_symbol: &'a KlibIrSymbol,
    pub(super) receiver_ty: Ty,
    pub(super) fields: Vec<LocalStoredField<'a>>,
    pub(super) steps: Vec<InitializationStep<'a>>,
    pub(super) outer: Option<OuterInstance<'a>>,
    /// Whether the class is a value class, whose initialization only reads its one field.
    pub(super) value: bool,
    /// The arguments the constructor passes its superclass's constructor.
    pub(super) superclass_arguments: Vec<Option<KlibIrExprId>>,
}

/// The field frame of one member of a file-local class.
pub(super) struct LocalMemberFields<'a> {
    pub(super) class: ClassId,
    /// The serialized declaration of `class`.
    pub(super) declaring: &'a KlibIrSymbol,
    pub(super) receiver: Ty,
    pub(super) fields: Vec<LocalStoredField<'a>>,
    /// The class's properties with a backing field: the property, then that field.
    pub(super) properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
    pub(super) outer: Option<OuterInstance<'a>>,
    /// The storage of the class holding an inner class's instance, once it is materialized.
    pub(super) enclosing: Option<super::body_lowering::EnclosingStorage<'a>>,
    /// Whether the receiver is a value class instance, whose one field is only ever read.
    pub(super) value: bool,
}

/// Work a file-local class adds to the body queue.
pub(super) enum LocalBody<'a> {
    Initialize(LocalInitialize<'a>),
    Member(LocalMemberFields<'a>),
    /// A secondary constructor's delegation and statements.
    Delegation(LocalSecondaryBody<'a>),
}

impl<'a> LocalBody<'a> {
    pub(super) fn member_fields(&self) -> Option<&LocalMemberFields<'a>> {
        match self {
            Self::Member(fields) => Some(fields),
            Self::Initialize(_) | Self::Delegation(_) => None,
        }
    }
}

/// The delegation of a file-local class's secondary constructor, lowered in the frame of the
/// class's members.
pub(super) struct LocalSecondaryBody<'a> {
    pub(super) member: LocalMemberFields<'a>,
    /// The constructor's index among the class's secondary constructors.
    pub(super) secondary: usize,
    /// The serialized argument it passes for each parameter of the constructor it delegates to.
    pub(super) arguments: Vec<Option<KlibIrExprId>>,
}

/// Where a lowering reads the library that owns the body, and how it checks a root delegation.
/// The prepared class borrows only the library; the module name and the root check do not.
pub(super) struct LocalClassSource<'bodies, 'call> {
    pub(super) bodies: &'bodies KlibDeclarationBodies,
    pub(super) declarations: &'bodies dyn crate::symbol_source::SymbolSource,
    /// The class hierarchy the checker froze for the selected bodies, when it froze one.
    pub(super) classes: Option<&'bodies dyn crate::assignable::TypeOracle>,
    pub(super) module: &'call str,
    pub(super) validate_root:
        &'call dyn Fn(&KlibPublicIdSignature) -> Result<(), KlibBodyDeclineReason>,
}

/// A class ready to install, or the constructor of one already installed for this library.
/// The prepared class is boxed so the ready constructor does not carry its frame.
pub(super) enum LocalLink<'a> {
    Ready(LocalConstructor),
    Prepared(Box<PreparedLocalClass<'a>>),
}

/// One member function, declared before its body is lowered so an initializer can call it.
pub(super) struct PreparedMember<'a> {
    pub(super) function: &'a KlibIrFunction,
    pub(super) signature: KlibIrSignature,
    pub(super) symbol: &'a KlibIrSymbol,
    pub(super) statements: &'a [KlibIrStatement],
    pub(super) header: FunctionHeader,
    /// Interface members this function overrides, authenticated against the admitted supertypes.
    pub(super) overrides: Vec<MemberOverride>,
    /// Members of the class's non-public interfaces this function overrides, by their file-local
    /// signatures in the class's module. The linker installs those interfaces before the class.
    pub(super) installed_overrides: Vec<KlibIrSignature>,
    pub(super) visibility: Visibility,
    /// The function's own type parameters and their declared bounds, which a call binds.
    pub(super) formals: Vec<(crate::types::TyParamName, Vec<Ty>)>,
    /// The runtime symbol the library binds this member to, when it declares one.
    pub(super) runtime_binding: Option<crate::ir::RuntimeBinding>,
    /// Whether the member is declared without an implementation.
    pub(super) is_abstract: bool,
}

/// An overridden member, joined by its checked dependency identity.
///
/// `declared_*` is the declaration's signature with its own type parameters. `applied_*` is that
/// signature after substituting the implementing type's supertype arguments. Neither is the
/// implementation member's signature.
pub(super) struct MemberOverride {
    pub(super) identity: KlibDependencyCallable,
    pub(super) owner: TypeName,
    pub(super) declared_parameters: Vec<Ty>,
    pub(super) declared_parameter_identities: Vec<crate::fir::ResolvedParameterIdentity>,
    pub(super) declared_result: Ty,
    pub(super) applied_parameters: Vec<Ty>,
    pub(super) applied_result: Ty,
    pub(super) semantic_role: Option<crate::types::SemanticCallRole>,
    pub(super) is_interface: bool,
}

/// `parameters` and `result` after substituting each declaring type parameter in `formals` with
/// the supertype argument in the same position. A parameter the arguments do not mention stays.
/// The two lists are one substitution: a different count is not a signature.
pub(super) fn substitute_applied_signature(
    parameters: &[Ty],
    result: Ty,
    formals: &[Ty],
    arguments: &[Ty],
) -> Result<(Vec<Ty>, Ty), KlibBodyDeclineReason> {
    if formals.len() != arguments.len() {
        return Err(mismatch(
            "an override's declaring type has another number of type arguments",
        ));
    }
    if formals.is_empty() {
        return Ok((parameters.to_vec(), result));
    }
    let mut bindings = HashMap::default();
    for (formal, argument) in formals.iter().copied().zip(arguments.iter().copied()) {
        let Some(name) = formal.ty_param_name() else {
            return Err(mismatch(
                "a declaring type parameter is not a type parameter",
            ));
        };
        if bindings
            .insert(crate::types::TyParamName::new(name), argument)
            .is_some()
        {
            return Err(mismatch("a declaring type repeats a type parameter"));
        }
    }
    Ok((
        parameters
            .iter()
            .copied()
            .map(|parameter| crate::types::ty_subst_applied_arguments(parameter, &bindings))
            .collect(),
        crate::types::ty_subst_applied_arguments(result, &bindings),
    ))
}

/// The override edge of an object member to the declaration `identity`, which the producer
/// published as the member's overridden symbol.
///
/// `declarations` is the provider's registry. `None` when it realizes no declaration of that exact
/// identity. A getter answers only a property member and a function only a function member; a
/// setter is never an object literal's override.
pub(super) fn declared_override(
    identity: KlibDependencyCallable,
    declarations: &dyn crate::symbol_source::SymbolSource,
    bodies: &KlibDeclarationBodies,
    supertypes: &[Ty],
    property: bool,
    applied_supertype: &dyn Fn(Ty, TypeName) -> Option<Ty>,
) -> Result<Option<MemberOverride>, KlibBodyDeclineReason> {
    let Some((_, realization)) = declarations.external_callable_by_dependency(&identity) else {
        return Ok(None);
    };
    let getter = realization
        .klib_body_accessor
        .as_ref()
        .map(|accessor| matches!(accessor.role, crate::libraries::KlibAccessorRole::Getter));
    match getter {
        Some(false) => {
            return Err(mismatch("an object literal overrides a property setter"));
        }
        Some(true) if !property => return Err(mismatch("a function overrides a property")),
        None if property => return Err(mismatch("a property overrides a function")),
        Some(true) | None => {}
    }
    realized_member_override(
        identity,
        &realization,
        bodies,
        property,
        supertypes,
        applied_supertype,
    )
    .map(Some)
}

/// The override `realization` declares, viewed through one of `supertypes`.
///
/// The owner is the realization's classifier. The applied signature substitutes that classifier's
/// own type parameters with the arguments of the supertype whose hierarchy reaches it. A
/// supertype is never selected by its position. `property` declines a getter whose declaration
/// still has value parameters.
fn realized_member_override(
    identity: KlibDependencyCallable,
    realization: &crate::libraries::ExternalCallableRealization,
    bodies: &KlibDeclarationBodies,
    property: bool,
    supertypes: &[Ty],
    applied_supertype: &dyn Fn(Ty, TypeName) -> Option<Ty>,
) -> Result<MemberOverride, KlibBodyDeclineReason> {
    let Some(crate::types::SemanticCallableOwner::Classifier(owner)) =
        realization.declaration_owner
    else {
        return Err(mismatch(
            "an override's declaration has no classifier owner",
        ));
    };
    if realization
        .klib_body_class_contract
        .as_ref()
        .is_some_and(|contract| contract.classifier != owner)
    {
        return Err(mismatch("an override's class contract names another owner"));
    }
    let compiled = match realization.klib_body_callable() {
        Some(selected) => super::member_override_abi::MemberSignature::compiled(selected, bodies)?,
        None => None,
    };
    let (declared_parameters, declared_result, declared_parameter_identities) = match compiled {
        Some(signature) => (signature.params, signature.ret, signature.identities),
        None => {
            let (params, ret) = declared_member_signature(realization);
            (params, ret, Vec::new())
        }
    };
    if property && !declared_parameters.is_empty() {
        return Err(mismatch(
            "an object literal overrides a property with parameters",
        ));
    }
    let applied = supertype_application(supertypes, owner, applied_supertype)?;
    let formals = declaring_formals(realization, applied.type_args())?;
    let (applied_parameters, applied_result) = substitute_applied_signature(
        &declared_parameters,
        declared_result,
        &formals,
        applied.type_args(),
    )?;
    Ok(MemberOverride {
        identity,
        owner,
        declared_parameters,
        declared_parameter_identities,
        declared_result,
        applied_parameters,
        applied_result,
        semantic_role: realization.callable.semantic_role,
        is_interface: realization
            .klib_body_class_contract
            .as_ref()
            .is_some_and(|contract| contract.kind == TypeKind::Interface),
    })
}

/// The declaration's own parameters and result, before the implementing type's arguments.
fn declared_member_signature(
    realization: &crate::libraries::ExternalCallableRealization,
) -> (Vec<Ty>, Ty) {
    let callable = &realization.callable;
    let parameters = callable
        .declared_params
        .clone()
        .map(|parameters| parameters.to_vec())
        .or_else(|| {
            callable.generic_sig.as_ref().map(|signature| {
                if realization.kind == crate::libraries::ExternalCallableKind::Extension {
                    signature
                        .parameters_with_receiver(callable.context_count)
                        .to_vec()
                } else {
                    signature.params.clone()
                }
            })
        })
        .unwrap_or_else(|| callable.params.clone());
    let result = callable
        .declared_ret
        .or_else(|| callable.generic_sig.as_ref().map(|signature| signature.ret))
        .unwrap_or(callable.ret);
    (parameters, result)
}

/// The classifier's own type parameters, when `arguments` is the application that views them.
fn declaring_formals(
    realization: &crate::libraries::ExternalCallableRealization,
    arguments: &[Ty],
) -> Result<Vec<Ty>, KlibBodyDeclineReason> {
    let Some(contract) = realization.klib_body_class_contract.as_ref() else {
        if arguments.is_empty() {
            return Ok(Vec::new());
        }
        return Err(mismatch(
            "an override's declaring class has no type-parameter contract",
        ));
    };
    let formals = &contract.parameters.formals;
    let own = contract.parameters.own_count;
    if own > formals.len() || arguments.len() != own {
        return Err(mismatch(
            "an override's declaring type has another number of type arguments",
        ));
    }
    Ok(formals[..own].to_vec())
}

/// The one supertype of the object whose hierarchy is `owner`, with that classifier's arguments.
fn supertype_application(
    supertypes: &[Ty],
    owner: TypeName,
    applied_supertype: &dyn Fn(Ty, TypeName) -> Option<Ty>,
) -> Result<Ty, KlibBodyDeclineReason> {
    let mut found = None;
    for supertype in supertypes.iter().copied() {
        let candidate = supertype.non_null();
        let view = if candidate.kotlin_class_internal() == Some(owner) {
            Some(candidate)
        } else {
            applied_supertype(candidate, owner)
        };
        let Some(view) = view else {
            continue;
        };
        if view.non_null().kotlin_class_internal() != Some(owner) {
            return Err(mismatch("an applied supertype names another classifier"));
        }
        let view = view.non_null();
        match found {
            None => found = Some(view),
            Some(existing) if existing == view => {}
            Some(_) => return Err(mismatch("an object repeats one overridden supertype")),
        }
    }
    // `Any` is the supertype of every class, declared or not.
    found
        .or_else(|| (owner == crate::types::type_name("kotlin/Any")).then(|| Ty::obj_name(owner)))
        .ok_or_else(|| mismatch("an override's declaring type is not a supertype of the object"))
}

struct AdmittedInterface {
    name: TypeName,
    arguments: Vec<Ty>,
}

/// A class's declared supertypes: every one in order, the interfaces among them, its
/// superclass other than `Any`, and, when that is a library class, its application.
struct AuthenticatedSupertypes {
    supertypes: Vec<Ty>,
    interfaces: Vec<AdmittedInterface>,
    /// The non-public interfaces of the same library among [`Self::supertypes`], by signature,
    /// each with its classifier.
    local_interfaces: Vec<(KlibIrSignature, TypeName)>,
    superclass: Option<TypeName>,
    /// The signature of the same-library superclass, when [`Self::superclass`] is one.
    local_superclass: Option<KlibIrSignature>,
    library_superclass: Option<AdmittedInterface>,
}

struct InterfaceSignature {
    parameters: Vec<Ty>,
    result: Ty,
}

/// A file-local class authenticated and not yet added to the unit.
pub(super) struct PreparedLocalClass<'a> {
    pub(super) key: LocalIdentity,
    pub(super) classifier: TypeName,
    pub(super) self_type: Ty,
    pub(super) supertypes: Vec<Ty>,
    pub(super) interfaces: Vec<TypeName>,
    /// The non-public interfaces of the same library among [`Self::interfaces`], by signature,
    /// which the linker installs before the class.
    pub(super) local_interfaces: Vec<KlibIrSignature>,
    pub(super) fields: Vec<IrField>,
    pub(super) stored: Vec<LocalStoredField<'a>>,
    /// The class's properties with a backing field: the property, then that field.
    pub(super) properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
    pub(super) ctor_args: Vec<IrCtorArg>,
    pub(super) declaration: ConstructorDeclaration,
    pub(super) access: IrConstructorAccess,
    pub(super) formals: Vec<Ty>,
    pub(super) class_type_parameters: Vec<String>,
    /// The declared bounds of each class type parameter, in its order.
    pub(super) class_type_parameter_bounds: Vec<Vec<Ty>>,
    pub(super) constructor_symbol: &'a KlibIrSymbol,
    /// The serialized declaration of the class.
    pub(super) declaring: &'a KlibIrSymbol,
    pub(super) arena: &'a KlibIrArena,
    pub(super) receiver_symbol: &'a KlibIrSymbol,
    pub(super) receiver_ty: Ty,
    pub(super) init_header: FunctionHeader,
    /// The constructors that delegate to another constructor of the class, in place order.
    pub(super) secondaries: Vec<super::same_library_secondary::PreparedLocalSecondary<'a>>,
    pub(super) steps: Vec<InitializationStep<'a>>,
    pub(super) members: Vec<PreparedMember<'a>>,
    /// An inner class's outer instance.
    pub(super) outer: Option<OuterInstance<'a>>,
    /// The class holding an inner class's instance: its classifier, serialized declaration and
    /// instance type.
    pub(super) enclosing: Option<(TypeName, &'a KlibIrClass, Ty)>,
    /// The same-library superclass the constructor delegates to; `Any` otherwise.
    pub(super) superclass: Option<LocalSuperclass<'a>>,
    pub(super) open: bool,
    pub(super) is_abstract: bool,
    pub(super) is_sealed: bool,
    /// How Kotlin names a top-level class private to its file: in its file's package, by its
    /// declared name. Any other file-local class has no name of its own here.
    pub(super) naming: Option<crate::ir::IrLocalClassNameProvenance>,
    /// Whether the class is an object, whose one instance its singleton value reads.
    pub(super) object: bool,
    /// The annotations that decide where an object keeps its instance.
    pub(super) instance_annotations: crate::ir::DeclarationAnnotations,
    /// Whether the class is a value class: its one stored field is the value itself, which the
    /// target carries unboxed wherever it can, so the class has no initialization of its own.
    pub(super) value: bool,
}

/// A same-library superclass constructor a class's constructor delegates to, and the serialized
/// argument it passes for each of its parameters.
pub(super) struct LocalSuperclass<'a> {
    pub(super) constructor: SuperclassConstructor<'a>,
    pub(super) arguments: Vec<Option<KlibIrExprId>>,
}

/// The constructor a same-library class's constructor delegates to.
#[derive(Clone, Copy)]
pub(super) enum SuperclassConstructor<'a> {
    /// A constructor of another class only this library's bodies link.
    Local(&'a KlibIrSignature),
    /// A published constructor of the library class `classifier`.
    Library {
        signature: &'a KlibPublicIdSignature,
        classifier: TypeName,
    },
}

/// The outer instance an inner class holds: the outer class's `this`, which the inner class's
/// bodies read, and the field the constructor stores it in.
#[derive(Clone, Copy)]
pub(super) struct OuterInstance<'a> {
    pub(super) symbol: &'a KlibIrSymbol,
    pub(super) field: u32,
}

/// The classifier identity of a class only `module`'s bodies link. A file-local class is named
/// by its file and slot, not its source spelling. A class private to its enclosing class keeps
/// the qualified name its public signature serializes, as every type that mentions it does.
pub(super) fn classifier_name(module: &str, signature: &KlibIrSignature) -> Option<TypeName> {
    let (file, slot) = match signature {
        KlibIrSignature::FileLocal { file, slot } => (file, slot),
        KlibIrSignature::Public(public) => {
            return super::klib_types::classifier_name(public).ok();
        }
        KlibIrSignature::Accessor(_) | KlibIrSignature::TypeParameter { .. } => return None,
    };
    Some(
        TypeName::ROOT
            .nested_child("klib-local")
            .nested_child(module)
            .nested_child(&file.to_string())
            .nested_child(&slot.to_string()),
    )
}

/// The direct supertypes a library declares for its non-public class `name`, read from the class
/// the library serializes at the file-local signature `name` identifies. `None` when no library
/// serializes such a class; an error when one does and its hierarchy is not one the lowering
/// admits, so a class that fails authentication is never read as an unrelated one.
pub(crate) fn declared_supertypes(
    bodies: &KlibDeclarationBodies,
    name: TypeName,
) -> Result<Option<Vec<TypeName>>, KlibBodyDeclineReason> {
    for module in bodies.module_names() {
        let Some((arena, class)) = bodies.module_local_class_where(module, |signature| {
            classifier_name(module, signature) == Some(name)
        }) else {
            continue;
        };
        let resolve = |signature: &KlibIrSignature| classifier(bodies, module, signature);
        let outer = if crate::metadata::semantic::class_is_inner(class.base.flags) {
            Some(arena.enclosing_class(class).ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "an inner class is not a member of a class".to_string(),
                )
            })?)
        } else {
            None
        };
        let formals = class_formals(arena, bodies, module, class, outer, &resolve)?;
        let headers =
            authenticate_supertypes(bodies, module, arena, class, &formals.types, &resolve)?;
        return Ok(Some(
            headers
                .supertypes
                .iter()
                .filter_map(|ty| ty.non_null().obj_internal())
                .collect(),
        ));
    }
    Ok(None)
}

/// The classifier `module` itself declares at `signature`, when that declaration is a class.
pub(super) fn classifier(
    bodies: &KlibDeclarationBodies,
    module: &str,
    signature: &KlibIrSignature,
) -> Result<Option<TypeName>, KlibBodyDeclineReason> {
    let Some(name) = classifier_name(module, signature) else {
        return Ok(None);
    };
    let Some((_, class)) = bodies.module_local_class(module, signature) else {
        return Ok(None);
    };
    if class.base.symbol.kind != KlibIrSymbolKind::Class
        || class.base.symbol.signature != *signature
    {
        return Ok(None);
    }
    // A value class serializes its representation; the two never come apart.
    if class_is_value(class.base.flags) != class.value_class_representation.is_some() {
        return Err(mismatch(
            "a class's value flag disagrees with its value class representation",
        ));
    }
    match class_kind(class.base.flags) {
        TypeKind::Class | TypeKind::Object | TypeKind::Interface => Ok(Some(name)),
        _ => Err(unsupported(
            "a non-public classifier other than a class, an object or an interface",
        )),
    }
}

/// Whether the classifier `name` is an interface, or `None` when no declaration of it is known.
/// A class `module` declares without publishing it is that library's own declaration of the name,
/// so it is read from its bodies; every other classifier is the selected declarations'. This is the
/// one lookup the linkers share.
pub(super) fn classifier_is_interface(
    declarations: &dyn crate::symbol_source::SymbolSource,
    bodies: &KlibDeclarationBodies,
    module: &str,
    name: TypeName,
) -> Option<bool> {
    match bodies.module_local_class_where(module, |signature| {
        classifier_name(module, signature) == Some(name)
    }) {
        Some((_, class)) => Some(class_kind(class.base.flags) == TypeKind::Interface),
        None => declarations
            .classifier(name)
            .map(|record| record.is_interface()),
    }
}

/// The calling compilation's class model `public`, extended with the same-library classes
/// materialized in `classes`: the direct supertypes of a materialized class are the ones written on
/// it, so every subtype rule, function-type variance included, reads it as any other class. A class
/// from another library is absent here, so it stays outside this relation. Without the calling
/// compilation's model, only the materialized classes have a hierarchy.
pub(super) struct MaterializedClassModel<'a> {
    pub(super) classes: &'a HashMap<LocalIdentity, MaterializedLocalClass>,
    pub(super) public: Option<&'a dyn crate::assignable::TypeOracle>,
}

impl MaterializedClassModel<'_> {
    /// Whether `sub` is a subtype of `sup`. Without the calling compilation's model, the unit
    /// proves relations from its materialized classes and the upper bounds recorded in its frame.
    pub(super) fn is_subtype(&self, parameters: &KlibTypeParameters, sub: Ty, sup: Ty) -> bool {
        let model: &dyn crate::assignable::TypeOracle = self;
        let has_bound_evidence = matches!(
            sub.non_null().kind(),
            TyKind::TyParam(name, _) if parameters.declared_bounds(name.as_str()).is_some()
        );
        let known = self.public.is_some() || self.names_materialized(sub) || has_bound_evidence;
        super::type_evidence::ordinary_subtype(known.then_some(model), parameters, sub, sup)
    }

    fn names_materialized(&self, ty: Ty) -> bool {
        match ty.kind() {
            TyKind::Nullable(inner) => self.names_materialized(inner),
            TyKind::Obj(name, _) => self.materialized(name).is_some(),
            _ => false,
        }
    }

    fn materialized(&self, classifier: TypeName) -> Option<&MaterializedLocalClass> {
        self.classes
            .values()
            .find(|class| class.classifier == classifier)
    }
}

impl crate::assignable::TypeOracle for MaterializedClassModel<'_> {
    fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
        applied_local_supertypes(self.classes, ty).unwrap_or_else(|| {
            self.public
                .map_or_else(Vec::new, |public| public.direct_supertypes(ty))
        })
    }

    fn same_class_name(&self, left: TypeName, right: TypeName) -> bool {
        self.public
            .map_or(left == right, |public| public.same_class_name(left, right))
    }

    fn type_param_variance(&self, owner: TypeName, index: usize) -> TypeVariance {
        // A materialized class records no declaration-site variance, so its arguments are only
        // ever proven invariant.
        match self.materialized(owner) {
            Some(_) => TypeVariance::Invariant,
            None => self.public.map_or(TypeVariance::Invariant, |public| {
                public.type_param_variance(owner, index)
            }),
        }
    }

    fn type_param_upper_bounds(&self, owner: TypeName, index: usize) -> Vec<Ty> {
        match self.materialized(owner) {
            Some(class) => class
                .formals
                .get(index)
                .and_then(|formal| formal.ty_param_bound())
                .into_iter()
                .collect(),
            None => self.public.map_or_else(
                || vec![Ty::nullable(Ty::obj("kotlin/Any"))],
                |public| public.type_param_upper_bounds(owner, index),
            ),
        }
    }

    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        self.public
            .map_or(lower, |public| public.platform_flexible_upper_bound(lower))
    }

    fn type_variable_bounds(&self, name: &str) -> Vec<Ty> {
        self.public
            .map_or_else(Vec::new, |public| public.type_variable_bounds(name))
    }
}

/// The class model `materialized`, with the hierarchy of each class `module` keeps private read
/// from its serialized header. A private class's place in the producer's hierarchy does not
/// depend on the order in which the consumer links executable bodies: a constructor bound, or a
/// lambda's value of a private class an inline function constructs, is checked before any
/// instance of the class is needed.
pub(super) struct DeclaredClassModel<'a> {
    pub(super) bodies: &'a KlibDeclarationBodies,
    pub(super) module: &'a str,
    pub(super) materialized: MaterializedClassModel<'a>,
}

impl DeclaredClassModel<'_> {
    /// Whether `sub` is a subtype of `sup`, as [`MaterializedClassModel::is_subtype`] decides it,
    /// with the header of a private class `sub` names as evidence of its hierarchy.
    pub(super) fn is_subtype(&self, parameters: &KlibTypeParameters, sub: Ty, sup: Ty) -> bool {
        let declared = matches!(
            sub.non_null().kind(),
            TyKind::Obj(name, _) if self.local_header(name).is_some()
        );
        if !declared {
            return self.materialized.is_subtype(parameters, sub, sup);
        }
        super::type_evidence::ordinary_subtype(Some(self), parameters, sub, sup)
    }

    fn local_header(&self, name: TypeName) -> Option<(&KlibIrArena, &KlibIrClass)> {
        self.bodies
            .module_local_class_where(self.module, |signature| {
                classifier_name(self.module, signature) == Some(name)
            })
    }

    fn local_formals(&self, arena: &KlibIrArena, class: &KlibIrClass) -> Option<ClassFormals> {
        let outer = if crate::metadata::semantic::class_is_inner(class.base.flags) {
            Some(arena.enclosing_class(class)?)
        } else {
            None
        };
        let resolve = |signature: &KlibIrSignature| classifier(self.bodies, self.module, signature);
        class_formals(arena, self.bodies, self.module, class, outer, &resolve).ok()
    }
}

impl crate::assignable::TypeOracle for DeclaredClassModel<'_> {
    fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
        let TyKind::Obj(name, arguments) = ty.kind() else {
            return self.materialized.direct_supertypes(ty);
        };
        let Some((arena, class)) = self.local_header(name) else {
            return self.materialized.direct_supertypes(ty);
        };
        let Some(formals) = self.local_formals(arena, class) else {
            return Vec::new();
        };
        let resolve = |signature: &KlibIrSignature| classifier(self.bodies, self.module, signature);
        let Ok(headers) = authenticate_supertypes(
            self.bodies,
            self.module,
            arena,
            class,
            &formals.types,
            &resolve,
        ) else {
            return Vec::new();
        };
        substitute_local_supertypes(&formals.formals, &arguments, &headers.supertypes)
            .unwrap_or_default()
    }

    fn same_class_name(&self, left: TypeName, right: TypeName) -> bool {
        self.materialized.same_class_name(left, right)
    }

    fn type_param_variance(&self, owner: TypeName, index: usize) -> TypeVariance {
        let Some((arena, class)) = self.local_header(owner) else {
            return self.materialized.type_param_variance(owner, index);
        };
        self.local_formals(arena, class)
            .and_then(|formals| formals.variances.get(index).copied())
            .unwrap_or(TypeVariance::Invariant)
    }

    fn type_param_upper_bounds(&self, owner: TypeName, index: usize) -> Vec<Ty> {
        let Some((arena, class)) = self.local_header(owner) else {
            return self.materialized.type_param_upper_bounds(owner, index);
        };
        self.local_formals(arena, class)
            .and_then(|formals| formals.bounds.get(index).cloned())
            .unwrap_or_default()
    }

    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        self.materialized.platform_flexible_upper_bound(lower)
    }
}

/// A class model `inner` extended with the hierarchy of the classes a body declares itself:
/// `local` gives the direct supertypes of such a class, and every other class is `inner`'s.
pub(super) struct BodyDeclaredClassModel<'a> {
    pub(super) local: &'a dyn Fn(Ty) -> Option<Vec<Ty>>,
    pub(super) inner: &'a dyn crate::assignable::TypeOracle,
}

impl crate::assignable::TypeOracle for BodyDeclaredClassModel<'_> {
    fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
        (self.local)(ty).unwrap_or_else(|| self.inner.direct_supertypes(ty))
    }

    fn same_class_name(&self, left: TypeName, right: TypeName) -> bool {
        self.inner.same_class_name(left, right)
    }

    fn type_param_variance(&self, owner: TypeName, index: usize) -> TypeVariance {
        self.inner.type_param_variance(owner, index)
    }

    fn type_param_upper_bounds(&self, owner: TypeName, index: usize) -> Vec<Ty> {
        self.inner.type_param_upper_bounds(owner, index)
    }

    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        self.inner.platform_flexible_upper_bound(lower)
    }

    fn type_variable_bounds(&self, name: &str) -> Vec<Ty> {
        self.inner.type_variable_bounds(name)
    }
}

/// The supertypes the materialized class `sub` names declares, at the type arguments `sub`
/// applies to the class. `None` when `sub` is not a materialized local class.
fn applied_local_supertypes(
    classes: &HashMap<LocalIdentity, MaterializedLocalClass>,
    sub: Ty,
) -> Option<Vec<Ty>> {
    let TyKind::Obj(name, arguments) = sub.kind() else {
        return None;
    };
    let local = classes.values().find(|class| class.classifier == name)?;
    substitute_local_supertypes(&local.formals, &arguments, &local.supertypes)
}

fn substitute_local_supertypes(
    formals: &[Ty],
    arguments: &[Ty],
    supertypes: &[Ty],
) -> Option<Vec<Ty>> {
    if arguments.len() != formals.len() {
        return None;
    }
    let mut bindings = HashMap::default();
    for (formal, argument) in formals.iter().zip(arguments) {
        let TyKind::TyParam(identity, _) = formal.kind() else {
            return None;
        };
        bindings.insert(identity.as_str().to_owned(), *argument);
    }
    Some(
        supertypes
            .iter()
            .map(|declared| crate::types::ty_subst_applied_arguments(*declared, &bindings))
            .collect(),
    )
}

/// `owner` as the non-null `sub` applies it: `sub` itself, or the supertype a materialized local
/// class's hierarchy applies, ending at one the calling compilation's class model applies.
pub(super) fn applied_supertype(
    classes: &HashMap<LocalIdentity, MaterializedLocalClass>,
    sub: Ty,
    owner: TypeName,
    public: &dyn Fn(Ty, TypeName) -> Option<Ty>,
) -> Option<Ty> {
    applied_local_supertype(classes, sub, owner, public, 0)
}

fn applied_local_supertype(
    classes: &HashMap<LocalIdentity, MaterializedLocalClass>,
    sub: Ty,
    owner: TypeName,
    public: &dyn Fn(Ty, TypeName) -> Option<Ty>,
    depth: u8,
) -> Option<Ty> {
    if depth == 8 {
        return None;
    }
    if sub.kotlin_class_internal() == Some(owner) {
        return Some(sub);
    }
    let Some(supertypes) = applied_local_supertypes(classes, sub) else {
        return public(sub, owner);
    };
    supertypes
        .into_iter()
        .find_map(|applied| applied_local_supertype(classes, applied, owner, public, depth + 1))
}

/// The call shape of a member already declared for `class`.
pub(super) fn linked_member(
    class: &MaterializedLocalClass,
    (function, formals): (crate::ir::FunId, &[(crate::types::TyParamName, Vec<Ty>)]),
    ir: &crate::ir::IrFile,
    defaults: Vec<bool>,
) -> super::body_lowering::LinkedCallee {
    let declared = &ir.functions[function as usize];
    super::body_lowering::LinkedCallee {
        callee: crate::ir::Callee::local(function),
        receiver: Some(class.self_type),
        params: declared.params.clone(),
        ret: declared.ret,
        context_count: 0,
        singleton_dispatch: None,
        type_parameters: formals.iter().map(|(name, _)| *name).collect(),
        type_parameter_bounds: Some(formals.iter().map(|(_, bounds)| bounds.clone()).collect()),
        class_type_parameters: class.class_type_parameters.clone(),
        parameter_defaults: defaults,
        vararg: None,
        edge: super::CallEdge::default(),
    }
}

/// The file-local constructor `signature` of the body module. A class already materialized for
/// this library answers immediately; a new one is prepared and left for the linker to install.
pub(super) fn link<'bodies>(
    source: LocalClassSource<'bodies, '_>,
    signature: &KlibIrSignature,
    cache: &HashMap<LocalIdentity, MaterializedLocalClass>,
) -> Result<LocalLink<'bodies>, KlibBodyDeclineReason> {
    let Some((arena, function)) = source
        .bodies
        .module_local_function(source.module, signature)
    else {
        return Err(unsupported("a call of a file-private constructor"));
    };
    require_constructor_kind(function)?;
    if function.extension_receiver.is_some()
        || !function.context_parameters.is_empty()
        || function.companion_extension_class.is_some()
        || !function.overridden.is_empty()
    {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a constructor receiver or context",
        ));
    }
    if !function.type_parameters.is_empty() {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "constructor-owned type parameters",
        ));
    }
    let class_signature = constructor_class(arena, function)?;
    let key = LocalIdentity {
        module: source.module.to_owned(),
        signature: class_signature,
    };
    if let Some(known) = cache.get(&key) {
        let Some(construction) = &known.construction else {
            return Err(mismatch("a constructor names an interface"));
        };
        return construction
            .select(signature)
            .map(LocalLink::Ready)
            .ok_or_else(|| mismatch("a constructor is not one of its materialized class"));
    }
    let Some((class_arena, class)) = source
        .bodies
        .module_local_class(source.module, &key.signature)
    else {
        return Err(non_public_type());
    };
    if !std::ptr::eq(arena, class_arena) {
        return Err(mismatch("a constructor is not a member of its class"));
    }
    // Only an inner class's constructor takes the outer instance as its dispatch receiver.
    if function.dispatch_receiver.is_some()
        != crate::metadata::semantic::class_is_inner(class.base.flags)
    {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a constructor receiver or context",
        ));
    }
    // The class installs with all of its constructors, whichever of them a body names first.
    let constructors = super::same_library_secondary::constructors(arena, class)?;
    let primary = constructors.primary;
    if primary.base.symbol.signature != *signature
        && !constructors
            .secondaries
            .iter()
            .any(|secondary| secondary.base.symbol.signature == *signature)
    {
        return Err(mismatch("a constructor is not one of its class's"));
    }
    Ok(LocalLink::Prepared(Box::new(prepare(
        source,
        &primary.base.symbol.signature,
        arena,
        class,
        primary,
        key,
    )?)))
}

/// An interface ready to install, or one already installed for this library.
pub(super) enum InterfaceLink<'a> {
    Ready,
    Prepared(Box<PreparedLocalInterface<'a>>),
}

/// A file-local interface: its supertypes, its formals and its abstract members, declared
/// before any body that names it is lowered.
pub(super) struct PreparedLocalInterface<'a> {
    pub(super) arena: &'a KlibIrArena,
    /// The serialized declaration of the interface.
    pub(super) declaring: &'a KlibIrSymbol,
    pub(super) key: LocalIdentity,
    pub(super) classifier: TypeName,
    pub(super) self_type: Ty,
    pub(super) supertypes: Vec<Ty>,
    pub(super) interfaces: Vec<TypeName>,
    /// The non-public interfaces of the same library among [`Self::interfaces`], by signature,
    /// which the linker installs before this one.
    pub(super) local_interfaces: Vec<KlibIrSignature>,
    pub(super) formals: Vec<Ty>,
    pub(super) types: KlibTypeParameters,
    pub(super) class_type_parameters: Vec<String>,
    /// The declared bounds of each interface type parameter, in its order.
    pub(super) class_type_parameter_bounds: Vec<Vec<Ty>>,
    pub(super) members: Vec<PreparedMember<'a>>,
    pub(super) is_sealed: bool,
}

/// The file-local interface `signature` of the body module. One already installed for this
/// library answers immediately; a new one is prepared and left for the linker to install.
pub(super) fn link_interface<'bodies>(
    source: LocalClassSource<'bodies, '_>,
    signature: &KlibIrSignature,
    cache: &HashMap<LocalIdentity, MaterializedLocalClass>,
) -> Result<InterfaceLink<'bodies>, KlibBodyDeclineReason> {
    let key = LocalIdentity {
        module: source.module.to_owned(),
        signature: signature.clone(),
    };
    if cache
        .get(&key)
        .is_some_and(|known| known.construction.is_none())
    {
        return Ok(InterfaceLink::Ready);
    }
    let Some((arena, class)) = source.bodies.module_local_class(source.module, signature) else {
        return Err(non_public_type());
    };
    if class_kind(class.base.flags) != TypeKind::Interface {
        return Err(mismatch("an interface is named by a class declaration"));
    }
    Ok(InterfaceLink::Prepared(Box::new(prepare_interface(
        source, arena, class, key,
    )?)))
}

/// Whether the published interface `name` declares or inherits any callable member.
///
/// An interface not found in `declarations` is assumed to have members so a missing supertype
/// never looks empty. `kotlin/Any` is ignored because every interface implicitly extends it.
fn published_interface_has_members(
    declarations: &dyn crate::symbol_source::SymbolSource,
    name: TypeName,
    visited: &mut Vec<TypeName>,
) -> bool {
    if name == crate::types::wk::any() || visited.contains(&name) {
        return false;
    }
    visited.push(name);
    let Some(record) = declarations.classifier(name) else {
        return true;
    };
    !record.declared_callables.is_empty()
        || record
            .supertypes
            .iter()
            .any(|parent| published_interface_has_members(declarations, parent, visited))
}

/// Whether the interface `module` declares at `signature` has a member, its own or one it inherits
/// from a supertype interface (local or published). A supertype whose declaration is unavailable is
/// assumed to have members; `kotlin/Any` is ignored; an invalid public classifier identity declines
/// instead of falling back.
fn local_interface_has_members(
    bodies: &KlibDeclarationBodies,
    declarations: &dyn crate::symbol_source::SymbolSource,
    module: &str,
    signature: &KlibIrSignature,
    visited: &mut Vec<KlibIrSignature>,
    published_visited: &mut Vec<TypeName>,
) -> Result<bool, KlibBodyDeclineReason> {
    let public_name = match signature {
        KlibIrSignature::Public(public) => {
            let name = super::klib_types::classifier_name(public)?;
            if name == crate::types::wk::any() {
                return Ok(false);
            }
            Some(name)
        }
        _ => None,
    };
    let Some((arena, class)) = bodies.module_local_class(module, signature) else {
        return Ok(match public_name {
            Some(name) => published_interface_has_members(declarations, name, published_visited),
            None => true,
        });
    };
    if visited.contains(signature) {
        return Ok(false);
    }
    visited.push(signature.clone());
    if class.members.iter().any(|member| {
        matches!(
            member,
            KlibIrMember::Function(_) | KlibIrMember::Property(_) | KlibIrMember::Field(_)
        )
    }) {
        return Ok(true);
    }
    for &supertype in &class.supertypes {
        let has_members = match arena.ty(supertype) {
            KlibIrType::Simple { classifier, .. } => local_interface_has_members(
                bodies,
                declarations,
                module,
                &classifier.signature,
                visited,
                published_visited,
            )?,
            _ => true,
        };
        if has_members {
            return Ok(true);
        }
    }
    Ok(false)
}

fn prepare_interface<'a>(
    source: LocalClassSource<'a, '_>,
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    key: LocalIdentity,
) -> Result<PreparedLocalInterface<'a>, KlibBodyDeclineReason> {
    let resolve = |signature: &KlibIrSignature| classifier(source.bodies, source.module, signature);
    let classifier_name = resolve(&class.base.symbol.signature)?.ok_or_else(non_public_type)?;
    let ClassFormals {
        types,
        formals,
        variances: _,
        bounds,
        // An interface is never inner, so no outer instance's type parameters are its own.
    } = class_formals(arena, source.bodies, source.module, class, None, &resolve)?;
    let AuthenticatedSupertypes {
        supertypes,
        interfaces,
        local_interfaces,
        superclass,
        local_superclass: _,
        library_superclass,
    } = authenticate_supertypes(source.bodies, source.module, arena, class, &types, &resolve)?;
    // Only an interface can be a supertype of an interface: a superclass of either kind is a
    // declaration this installation did not authenticate.
    if superclass.is_some() || library_superclass.is_some() {
        return Err(mismatch("an interface lists a superclass"));
    }
    // An installed interface's members take numbers of their own, which one extending it would
    // have to share.
    // An interface with no member of its own or inherited one takes no number, so extending it
    // shares nothing.
    for (parent, _) in &local_interfaces {
        let declares_members = local_interface_has_members(
            source.bodies,
            source.declarations,
            source.module,
            parent,
            &mut Vec::new(),
            &mut Vec::new(),
        )?;
        if declares_members {
            return Err(unsupported(
                "a non-public interface extending a non-public interface that declares members",
            ));
        }
    }
    let (local_interfaces, local_interface_names): (Vec<_>, Vec<_>) =
        local_interfaces.into_iter().unzip();
    let self_type = Ty::obj_args_name(classifier_name, &formals);
    let Some(receiver) = &class.this_receiver else {
        return Err(mismatch("an interface has no instance receiver"));
    };
    if semantic_type_in(arena, &types, receiver.ty, &resolve)? != self_type {
        return Err(mismatch(
            "an interface instance receiver has another declared type",
        ));
    }
    let scope = MemberScope {
        types: &types,
        resolve: &resolve,
        self_type,
        bodies: source.bodies,
        declarations: source.declarations,
        classes: source.classes,
        module: source.module,
        interfaces: &interfaces,
        local_interfaces: &[],
        local_superclass: None,
        library_superclass: None,
        supertypes: &supertypes,
    };
    let members = abstract_members(arena, class, &scope)?;
    let class_type_parameters = formals
        .iter()
        .map(|formal| match formal.kind() {
            TyKind::TyParam(identity, _) => Ok(identity.as_str().to_owned()),
            _ => Err(mismatch(
                "a non-public interface type parameter has no symbol",
            )),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PreparedLocalInterface {
        arena,
        declaring: &class.base.symbol,
        key,
        classifier: classifier_name,
        self_type,
        supertypes,
        interfaces: interfaces
            .iter()
            .map(|interface| interface.name)
            .chain(local_interface_names)
            .collect(),
        local_interfaces,
        formals,
        types,
        class_type_parameters,
        class_type_parameter_bounds: bounds,
        members,
        is_sealed: declaration_modality(class.base.flags) == KotlinModality::Sealed,
    })
}

/// The members of an interface, in declaration order, each with the body it declares as its
/// default. A stored property and an initializer are refused.
fn abstract_members<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    scope: &MemberScope<'_>,
) -> Result<Vec<PreparedMember<'a>>, KlibBodyDeclineReason> {
    let mut members = Vec::new();
    for declaration in &class.members {
        if member_field(declaration).is_some() {
            return Err(unsupported("a stored property of a non-public interface"));
        }
        match declaration {
            KlibIrMember::Function(id) => {
                let function = arena.function(*id);
                if function.constructor {
                    return Err(mismatch("an interface declares a constructor"));
                }
                members.push(prepare_abstract_member(arena, function, scope)?);
            }
            KlibIrMember::Property(property) => {
                for id in [property.getter, property.setter].into_iter().flatten() {
                    members.push(prepare_abstract_member(arena, arena.function(id), scope)?);
                }
            }
            KlibIrMember::Field(_) | KlibIrMember::AnonymousInitializer { .. } => {
                return Err(unsupported("an initializer of a non-public interface"))
            }
            // A nested class is its own declaration, prepared when a body names it.
            KlibIrMember::Class(_) => {}
            KlibIrMember::EnumEntry(_) => return Err(unsupported("a non-public enum")),
            KlibIrMember::TypeAlias(_) => {
                return Err(unsupported("a type alias of a non-public interface"))
            }
        }
    }
    Ok(members)
}

fn prepare_abstract_member<'a>(
    arena: &'a KlibIrArena,
    function: &'a KlibIrFunction,
    scope: &MemberScope<'_>,
) -> Result<PreparedMember<'a>, KlibBodyDeclineReason> {
    // An implementation is the member's own body; a runtime-bound or synthetic one is not a
    // plain default.
    let statements = match &function.body {
        None => &[][..],
        Some(KlibIrBody::Block(statements)) => statements.as_slice(),
        Some(KlibIrBody::Synthetic(_)) => {
            return Err(unsupported("a synthetic member of a non-public interface"))
        }
    };
    let header = local_member_header(function, arena, scope.types, scope.self_type, scope.resolve)?;
    let MemberOverrides {
        published: overrides,
        installed: installed_overrides,
    } = member_overrides(function, scope)?;
    Ok(PreparedMember {
        function,
        signature: function.base.symbol.signature.clone(),
        symbol: &function.base.symbol,
        statements,
        formals: header.own_formals(function),
        header,
        overrides,
        installed_overrides,
        visibility: declaration_visibility(function.base.flags),
        runtime_binding: None,
        is_abstract: function.body.is_none(),
    })
}

fn constructor_class(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Result<KlibIrSignature, KlibBodyDeclineReason> {
    let KlibIrType::Simple {
        classifier,
        arguments,
        ..
    } = arena.ty(function.return_type)
    else {
        return Err(mismatch("a constructor result names another class"));
    };
    if classifier.kind != KlibIrSymbolKind::Class {
        return Err(mismatch("a constructor result names another class"));
    }
    let _ = arguments;
    match &classifier.signature {
        KlibIrSignature::FileLocal { .. } | KlibIrSignature::Public(_) => {
            Ok(classifier.signature.clone())
        }
        KlibIrSignature::Accessor(_) | KlibIrSignature::TypeParameter { .. } => {
            Err(non_public_type())
        }
    }
}

fn prepare<'a>(
    source: LocalClassSource<'a, '_>,
    signature: &KlibIrSignature,
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    function: &'a KlibIrFunction,
    key: LocalIdentity,
) -> Result<PreparedLocalClass<'a>, KlibBodyDeclineReason> {
    let class_name = classifier(source.bodies, source.module, &class.base.symbol.signature)?
        .ok_or_else(non_public_type)?;
    let resolve = |signature: &KlibIrSignature| classifier(source.bodies, source.module, signature);
    // An inner class also reads its outer class's type parameters, which its type applies after
    // its own.
    let outer = match &function.dispatch_receiver {
        Some(_) => Some(
            arena
                .enclosing_class(class)
                .ok_or_else(|| mismatch("an inner class is not a member of a class"))?,
        ),
        None => None,
    };
    let formals = class_formals(arena, source.bodies, source.module, class, outer, &resolve)?;
    prepare_class(
        source,
        signature,
        ClassDeclaration {
            arena,
            class,
            function,
            key,
            class_name,
            outer,
        },
        formals,
    )
}

/// Authenticates the storage role of `object`'s instance from its annotations, each joined to its
/// declared classifier; one of unknown identity cannot prove it. A per-thread object keeps one
/// instance on every thread, which its installed class records as its annotation does.
fn object_storage(object: &KlibIrClass) -> Result<(), KlibBodyDeclineReason> {
    if object
        .base
        .annotations
        .iter()
        .any(|annotation| super::klib_types::annotation_classifier(annotation).is_none())
    {
        return Err(unsupported(
            "a non-public object annotation of unknown identity",
        ));
    }
    Ok(())
}

/// One class declaration and the constructor that builds it, with the identity it is cached by.
struct ClassDeclaration<'a> {
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    function: &'a KlibIrFunction,
    key: LocalIdentity,
    class_name: TypeName,
    /// The class an inner class's instance holds an instance of.
    outer: Option<&'a KlibIrClass>,
}

fn prepare_class<'a>(
    source: LocalClassSource<'a, '_>,
    signature: &KlibIrSignature,
    declaration: ClassDeclaration<'a>,
    formals: ClassFormals,
) -> Result<PreparedLocalClass<'a>, KlibBodyDeclineReason> {
    let ClassDeclaration {
        arena,
        class,
        function,
        key,
        class_name,
        outer,
    } = declaration;
    let naming = file_private_naming(source.bodies, &key);
    if class
        .members
        .iter()
        .any(|member| matches!(member, KlibIrMember::EnumEntry(_)))
    {
        return Err(unsupported("a non-public enum"));
    }
    let constructors = super::same_library_secondary::constructors(arena, class)?;
    if constructors.primary.base.symbol.signature != *signature {
        return Err(mismatch(
            "a class is prepared by a constructor that is not primary",
        ));
    }
    let delegation =
        superclass_delegation(arena, &class.base.symbol, function, source.validate_root)?;
    // An object's private constructor creates its one instance, which no call constructs again.
    let object = class_kind(class.base.flags) == TypeKind::Object;
    if object
        && (declaration_visibility(function.base.flags) != Visibility::Private
            || !function.regular_parameters.is_empty()
            || !class.type_parameters.is_empty())
    {
        return Err(mismatch(
            "an object is not created by its private constructor alone",
        ));
    }
    if object {
        object_storage(class)?;
    }
    let instance_annotations = super::object_instances::instance_annotations(class);
    let resolve = |signature: &KlibIrSignature| classifier(source.bodies, source.module, signature);
    let ClassFormals {
        types,
        formals,
        variances,
        bounds,
    } = formals;
    let AuthenticatedSupertypes {
        supertypes,
        interfaces,
        local_interfaces,
        superclass,
        local_superclass: local_superclass_signature,
        library_superclass,
    } = authenticate_supertypes(source.bodies, source.module, arena, class, &types, &resolve)?;
    let (local_interfaces, local_interface_names): (Vec<_>, Vec<_>) =
        local_interfaces.into_iter().unzip();
    let self_type = Ty::obj_args_name(class_name, &formals);
    let result = semantic_type_in(arena, &types, function.return_type, &resolve)?;
    if result != self_type {
        return Err(mismatch(
            "a constructor result is not its declared class application",
        ));
    }
    let Some(receiver) = &class.this_receiver else {
        return Err(mismatch("a class initializer has no instance receiver"));
    };
    if semantic_type_in(arena, &types, receiver.ty, &resolve)? != self_type {
        return Err(mismatch(
            "a class instance receiver has another declared type",
        ));
    }
    let scope = MemberScope {
        types: &types,
        resolve: &resolve,
        self_type,
        bodies: source.bodies,
        declarations: source.declarations,
        classes: source.classes,
        module: source.module,
        interfaces: &interfaces,
        local_interfaces: &local_interfaces,
        local_superclass: local_superclass_signature.as_ref(),
        library_superclass: library_superclass.as_ref(),
        supertypes: &supertypes,
    };
    let StoredMembers {
        mut fields,
        stored,
        steps,
        members,
    } = members_and_storage(arena, class, &scope)?;
    let ConstructorParameters {
        mut params,
        mut defaults,
        arguments: mut ctor_args,
    } = constructor_parameters(arena, function, &types, &resolve)?;
    let value = value_class_storage(class, function, object, &fields, &params)?;
    if value {
        ctor_args = vec![value_ctor_arg(fields[0].name.clone(), params[0])];
    }
    // An inner class stores the outer instance its constructor receives first in a field after
    // its own, before the superclass constructor runs, and its members read the outer class's
    // `this` from there.
    let mut enclosing = None;
    let outer_instance = match (outer, &function.dispatch_receiver) {
        (Some(outer), Some(receiver)) => {
            let ty = semantic_type_in(arena, &types, receiver.ty, &resolve)?;
            let this = outer
                .this_receiver
                .as_ref()
                .ok_or_else(|| mismatch("an outer class has no instance receiver"))?;
            if semantic_type_in(arena, &types, this.ty, &resolve)? != ty {
                return Err(mismatch(
                    "an inner class constructor receives another outer instance",
                ));
            }
            let field = u32::try_from(fields.len()).expect("a field list fits u32");
            if let Some(owner) = classifier_name(source.module, &outer.base.symbol.signature) {
                enclosing = Some((owner, outer, ty));
            }
            fields.push(IrField::new("this$0".to_owned(), ty).with_is_final(true));
            params.insert(0, ty);
            defaults.insert(0, false);
            ctor_args.insert(
                0,
                IrCtorArg {
                    name: None,
                    context_kind: crate::types::ContextParameterKind::None,
                    ty,
                    declared_ty: None,
                    is_field: true,
                    field_index: Some(field),
                    has_default: false,
                    is_vararg: false,
                    type_param: None,
                    check: None,
                    anonymous_super_forward: None,
                    capture: None,
                    provenance: IrCtorParameterProvenance::EnclosingInstance,
                    capture_identity: None,
                },
            );
            Some(OuterInstance {
                symbol: &this.base.symbol,
                field,
            })
        }
        (None, None) => None,
        _ => return Err(mismatch("an inner class constructor has no outer instance")),
    };
    let superclass = local_superclass(
        source,
        LocalDelegation {
            delegation,
            superclass,
        },
    )?;
    let class_type_parameters = formals
        .iter()
        .map(|formal| match formal.kind() {
            TyKind::TyParam(identity, _) => Ok(identity.as_str().to_owned()),
            _ => Err(mismatch("a non-public class type parameter has no symbol")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let init_header = local_initializer_header(
        function,
        receiver,
        self_type,
        outer_instance.map(|_| params[0]),
        arena,
        &types,
        &resolve,
    )?;
    let class_type_parameter_bounds = bounds.clone();
    let class_parameters = KlibBodyClassParameters {
        formals: formals.clone().into_boxed_slice(),
        bounds: bounds.into_boxed_slice(),
        variances: variances.into_boxed_slice(),
        own_count: class.type_parameters.len(),
    };
    let secondaries = if constructors.secondaries.is_empty() {
        Vec::new()
    } else if object || value || outer_instance.is_some() {
        return Err(unsupported(
            "a secondary constructor of a non-public object, value class or inner class",
        ));
    } else {
        let frame = super::same_library_secondary::SecondaryClass {
            arena,
            classifier: class_name,
            parameters: &class_parameters,
            receiver,
            self_type,
            types: &types,
            resolve: &resolve,
        };
        constructors
            .secondaries
            .iter()
            .map(|secondary| super::same_library_secondary::prepare(&frame, secondary))
            .collect::<Result<Vec<_>, _>>()?
    };
    Ok(PreparedLocalClass {
        key,
        classifier: class_name,
        self_type,
        supertypes,
        interfaces: interfaces
            .iter()
            .map(|interface| interface.name)
            .chain(local_interface_names)
            .collect(),
        local_interfaces,
        fields,
        stored,
        properties: super::class_storage::backed_properties(&class.members),
        ctor_args,
        declaration: {
            let declaration = ConstructorDeclaration::local(
                class_name,
                params,
                class_parameters,
                defaults.into_iter().collect(),
            );
            if outer_instance.is_some() {
                declaration.with_enclosing_instance()
            } else {
                declaration
            }
        },
        access: constructor_access(function),
        formals,
        class_type_parameters,
        class_type_parameter_bounds,
        constructor_symbol: &function.base.symbol,
        declaring: &class.base.symbol,
        arena,
        receiver_symbol: &receiver.base.symbol,
        receiver_ty: self_type,
        init_header,
        secondaries,
        steps,
        members,
        outer: outer_instance,
        enclosing,
        superclass,
        open: declaration_modality(class.base.flags) != KotlinModality::Final,
        is_abstract: declaration_modality(class.base.flags).is_abstract(),
        is_sealed: declaration_modality(class.base.flags) == KotlinModality::Sealed,
        naming,
        object,
        instance_annotations,
        value,
    })
}

/// Whether `class` is a value class, after checking that its storage is exactly one value
/// field the primary constructor takes. A value class with several fields, or one that is
/// an object or inner, is not one the unit can lay out.
fn value_class_storage(
    class: &KlibIrClass,
    constructor: &KlibIrFunction,
    object: bool,
    fields: &[IrField],
    parameters: &[Ty],
) -> Result<bool, KlibBodyDeclineReason> {
    if !class_is_value(class.base.flags) {
        return Ok(false);
    }
    if !matches!(
        class.value_class_representation,
        Some(KlibIrValueClassRepresentation::Inline { .. })
    ) {
        return Err(unsupported("a non-public multi-field value class"));
    }
    if object || constructor.dispatch_receiver.is_some() {
        return Err(mismatch("a value class is an object or an inner class"));
    }
    match (fields, parameters) {
        ([field], [parameter]) if field.ty == *parameter => Ok(true),
        _ => Err(unsupported(
            "a non-public value class without exactly one backing field its constructor takes",
        )),
    }
}

/// The constructor parameter of a value class: its value, stored as the class's one field.
fn value_ctor_arg(name: String, ty: Ty) -> IrCtorArg {
    IrCtorArg {
        name: Some(name),
        context_kind: crate::types::ContextParameterKind::None,
        ty,
        declared_ty: Some(ty),
        is_field: true,
        field_index: Some(0),
        has_default: false,
        is_vararg: false,
        type_param: None,
        check: None,
        anonymous_super_forward: None,
        capture: None,
        provenance: IrCtorParameterProvenance::Value,
        capture_identity: None,
    }
}

/// The naming provenance of the class `key` names when it is a class private to its file:
/// rooted in that file's package, owned by the classes it is nested in, if any, with no ordinal.
fn file_private_naming(
    bodies: &KlibDeclarationBodies,
    key: &LocalIdentity,
) -> Option<crate::ir::IrLocalClassNameProvenance> {
    let (package, enclosing, class) =
        bodies.module_file_private_class(&key.module, &key.signature)?;
    let package = package.iter().fold(TypeName::ROOT, |parent, segment| {
        crate::types::type_name_child(parent, segment)
    });
    // A nested class is named inside its outer class's name, as the source declares it.
    let lexical_owner = enclosing.split_first().map(|(first, nested)| {
        crate::ir::IrLocalClassOwner::External(nested.iter().fold(
            crate::types::type_name_child(package, first),
            |parent, segment| crate::types::type_name_nested_child(parent, segment),
        ))
    });
    Some(crate::ir::IrLocalClassNameProvenance {
        source: crate::ir::IrLocalClassNameRoot::Dependency { package },
        lexical_owner,
        segments: Box::new([class.name.clone()]),
        ordinal: None,
        parents: Box::new([]),
    })
}

/// A class's constructor delegation to the constructor of its same-library superclass, and what
/// it checks that delegation against.
struct LocalDelegation<'a> {
    delegation: Option<&'a KlibIrMemberAccess>,
    superclass: Option<TypeName>,
}

/// The same-library superclass a class's constructor delegates to, with the serialized argument
/// it passes for each of that constructor's parameters. The class's initializer evaluates them in
/// the constructor's frame, as it evaluates the rest of the constructor's body.
fn local_superclass<'a>(
    source: LocalClassSource<'a, '_>,
    delegation: LocalDelegation<'a>,
) -> Result<Option<LocalSuperclass<'a>>, KlibBodyDeclineReason> {
    let LocalDelegation {
        delegation,
        superclass,
    } = delegation;
    let (access, superclass) = match (delegation, superclass) {
        (None, None) => return Ok(None),
        (Some(access), Some(superclass)) => (access, superclass),
        _ => {
            return Err(mismatch(
                "a constructor delegates apart from its class's superclass",
            ))
        }
    };
    let constructor = match source
        .bodies
        .module_local_function(source.module, &access.symbol.signature)
    {
        Some((super_arena, super_function)) => {
            let super_class = constructor_class(super_arena, super_function)?;
            if classifier(source.bodies, source.module, &super_class)? != Some(superclass) {
                return Err(mismatch(
                    "a constructor delegates to another class than its superclass",
                ));
            }
            SuperclassConstructor::Local(&access.symbol.signature)
        }
        None => match &access.symbol.signature {
            // A library superclass's constructor is published; the linker proves its class.
            KlibIrSignature::Public(signature) => SuperclassConstructor::Library {
                signature,
                classifier: superclass,
            },
            _ => {
                return Err(mismatch(
                    "a superclass constructor has no linkable signature",
                ))
            }
        },
    };
    let arguments = match &access.arguments {
        KlibIrArguments::Flat(values) => values.clone(),
        KlibIrArguments::Split {
            dispatch_receiver,
            extension_receiver: None,
            values,
        } => dispatch_receiver
            .iter()
            .map(|receiver| Some(*receiver))
            .chain(values.iter().copied())
            .collect(),
        KlibIrArguments::Split { .. } => {
            return Err(mismatch(
                "a superclass delegation passes an extension receiver",
            ))
        }
    };
    Ok(Some(LocalSuperclass {
        constructor,
        arguments,
    }))
}

fn authenticate_supertypes(
    bodies: &KlibDeclarationBodies,
    module: &str,
    arena: &KlibIrArena,
    class: &KlibIrClass,
    types: &KlibTypeParameters,
    resolve: &dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
) -> Result<AuthenticatedSupertypes, KlibBodyDeclineReason> {
    let mut supertypes = Vec::new();
    let mut interfaces = Vec::new();
    let mut local_interfaces = Vec::new();
    let mut superclass = None;
    let mut local_superclass = None;
    let mut library_superclass = None;
    for supertype in &class.supertypes {
        let ty = semantic_type_in(arena, types, *supertype, resolve)?;
        if ty == Ty::obj_name(crate::types::wk::any()) {
            supertypes.push(ty);
            continue;
        }
        let KlibIrType::Simple { classifier, .. } = arena.ty(*supertype) else {
            return Err(unsupported("a superclass other than Any"));
        };
        // A same-library interface is installed with the class that implements it; a same-library
        // class is the superclass, which the class's constructor delegates to.
        if let Some(local) = resolve(&classifier.signature)? {
            let is_interface = bodies
                .module_local_class(module, &classifier.signature)
                .is_some_and(|(_, local)| class_kind(local.base.flags) == TypeKind::Interface);
            if is_interface {
                local_interfaces.push((classifier.signature.clone(), local));
                supertypes.push(ty);
                continue;
            }
            if superclass.replace(local).is_some() {
                return Err(mismatch("a class lists two superclasses"));
            }
            local_superclass = Some(classifier.signature.clone());
            supertypes.push(ty);
            continue;
        }
        let KlibIrSignature::Public(signature) = &classifier.signature else {
            return Err(unsupported("a non-public supertype"));
        };
        match bodies.public_class(module, signature) {
            LocatedClass::Missing => {
                return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                    "a supertype this library does not authenticate",
                ))
            }
            LocatedClass::Several => return Err(mismatch("two libraries serialize one supertype")),
            LocatedClass::One(found) => {
                // A library class is the superclass, which the unit materializes from its own
                // initialization when the class's constructor delegates to it.
                if class_kind(found.base.flags) == TypeKind::Class {
                    let TyKind::Obj(name, _) = ty.kind() else {
                        return Err(mismatch("a superclass is not a class"));
                    };
                    if superclass.replace(name).is_some() {
                        return Err(mismatch("a class lists two superclasses"));
                    }
                    library_superclass = Some(AdmittedInterface {
                        name,
                        arguments: ty.type_args().to_vec(),
                    });
                    supertypes.push(ty);
                    continue;
                }
                if class_kind(found.base.flags) != TypeKind::Interface {
                    return Err(unsupported("a superclass other than Any"));
                }
                let TyKind::Obj(name, _) = ty.kind() else {
                    return Err(mismatch("an interface supertype is not a class"));
                };
                interfaces.push(AdmittedInterface {
                    name,
                    arguments: ty.type_args().to_vec(),
                });
                supertypes.push(ty);
            }
        }
    }
    Ok(AuthenticatedSupertypes {
        supertypes,
        interfaces,
        local_interfaces,
        superclass,
        local_superclass,
        library_superclass,
    })
}

struct StoredMembers<'a> {
    fields: Vec<IrField>,
    stored: Vec<LocalStoredField<'a>>,
    steps: Vec<InitializationStep<'a>>,
    members: Vec<PreparedMember<'a>>,
}

struct MemberScope<'a> {
    types: &'a KlibTypeParameters,
    resolve: &'a dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
    self_type: Ty,
    bodies: &'a KlibDeclarationBodies,
    declarations: &'a dyn crate::symbol_source::SymbolSource,
    classes: Option<&'a dyn crate::assignable::TypeOracle>,
    module: &'a str,
    interfaces: &'a [AdmittedInterface],
    /// The non-public interfaces of the class's own library it implements, by signature.
    local_interfaces: &'a [KlibIrSignature],
    /// The non-public class of the class's own library it extends, by signature.
    local_superclass: Option<&'a KlibIrSignature>,
    library_superclass: Option<&'a AdmittedInterface>,
    /// The supertypes written on the class, the same-library superclass's application among them.
    supertypes: &'a [Ty],
}

impl MemberScope<'_> {
    /// Whether `signature` is the same-library superclass or one of its same-library ancestors.
    fn extends_local_class(&self, signature: &KlibIrSignature) -> bool {
        let mut next = self.local_superclass.cloned();
        while let Some(class) = next {
            if class == *signature {
                return true;
            }
            next = self
                .bodies
                .module_local_class(self.module, &class)
                .and_then(|(arena, declared)| {
                    declared.supertypes.iter().find_map(|supertype| {
                        let KlibIrType::Simple { classifier, .. } = arena.ty(*supertype) else {
                            return None;
                        };
                        let (_, ancestor) = self
                            .bodies
                            .module_local_class(self.module, &classifier.signature)?;
                        (class_kind(ancestor.base.flags) == TypeKind::Class)
                            .then(|| classifier.signature.clone())
                    })
                });
        }
        false
    }
}

fn members_and_storage<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    scope: &MemberScope<'_>,
) -> Result<StoredMembers<'a>, KlibBodyDeclineReason> {
    let mut fields = Vec::new();
    let mut stored = Vec::new();
    let mut identities = HashSet::default();
    let mut steps = Vec::new();
    let mut members = Vec::new();
    for declaration in &class.members {
        let field = if let Some(field) = member_field(declaration) {
            let index = u32::try_from(fields.len()).expect("a field list fits u32");
            let authenticated = stored_field(field, &mut identities, || {
                semantic_type_in(arena, scope.types, field.ty, scope.resolve)
            })?;
            fields.push(
                IrField::new(authenticated.name, authenticated.ty)
                    .with_is_final(authenticated.final_)
                    .with_is_private(authenticated.private),
            );
            stored.push(LocalStoredField {
                symbol: &field.base.symbol,
                ty: authenticated.ty,
                final_: authenticated.final_,
            });
            Some((index, field))
        } else {
            None
        };
        record_initializer(declaration, field, &mut steps)?;
        match declaration {
            KlibIrMember::Function(id) => {
                let function = arena.function(*id);
                if !function.constructor {
                    members.push(prepare_member(arena, function, scope)?);
                }
            }
            KlibIrMember::Property(property) => {
                for id in [property.getter, property.setter].into_iter().flatten() {
                    members.push(prepare_member(arena, arena.function(id), scope)?);
                }
            }
            KlibIrMember::Field(_) | KlibIrMember::AnonymousInitializer { .. } => {}
            // A nested class is its own declaration, prepared when a body constructs it or
            // calls one of its members. It shares no storage or initialization with this class.
            KlibIrMember::Class(_) => {}
            KlibIrMember::EnumEntry(_) => return Err(unsupported("a non-public enum")),
            KlibIrMember::TypeAlias(_) => {
                return Err(unsupported("a type alias of a non-public class"))
            }
        }
    }
    Ok(StoredMembers {
        fields,
        stored,
        steps,
        members,
    })
}

fn prepare_member<'a>(
    arena: &'a KlibIrArena,
    function: &'a KlibIrFunction,
    scope: &MemberScope<'_>,
) -> Result<PreparedMember<'a>, KlibBodyDeclineReason> {
    let (statements, runtime_binding) = match &function.body {
        Some(KlibIrBody::Block(statements)) => (
            statements.as_slice(),
            crate::klib_libraries::runtime_export_symbol(arena, function)
                .map(|symbol| crate::ir::RuntimeBinding::Export(symbol.to_owned())),
        ),
        Some(KlibIrBody::Synthetic(_)) => {
            return Err(unsupported("a synthetic member of a non-public class"))
        }
        None => match crate::klib_libraries::runtime_entry_symbol(arena, function) {
            Some(symbol) => (
                &[][..],
                Some(crate::ir::RuntimeBinding::Entry(symbol.to_owned())),
            ),
            // An abstract member of an abstract class is a slot without an implementation.
            None if declaration_modality(function.base.flags).is_abstract() => (&[][..], None),
            None => return Err(unsupported("a member of a non-public class without a body")),
        },
    };
    let header = local_member_header(function, arena, scope.types, scope.self_type, scope.resolve)?;
    let MemberOverrides {
        published: overrides,
        installed: installed_overrides,
    } = member_overrides(function, scope)?;
    Ok(PreparedMember {
        function,
        signature: function.base.symbol.signature.clone(),
        symbol: &function.base.symbol,
        statements,
        formals: header.own_formals(function),
        header,
        overrides,
        installed_overrides,
        visibility: declaration_visibility(function.base.flags),
        runtime_binding,
        is_abstract: function.body.is_none()
            && declaration_modality(function.base.flags).is_abstract(),
    })
}

/// What one member overrides: published declarations by their dependency identity, and members
/// of the class's non-public interfaces by their file-local signatures.
struct MemberOverrides {
    published: Vec<MemberOverride>,
    installed: Vec<KlibIrSignature>,
}

fn member_overrides(
    function: &KlibIrFunction,
    scope: &MemberScope<'_>,
) -> Result<MemberOverrides, KlibBodyDeclineReason> {
    // An override overrides every declaration the ones it names override in turn:
    // `ArrayAsCollection.iterator` overrides `Collection.iterator` and, through it,
    // `Iterable.iterator`, which interface dispatch keys by.
    let mut identities = Vec::<KlibDependencyCallable>::new();
    let mut installed = Vec::new();
    for symbol in &function.overridden {
        if symbol.kind != KlibIrSymbolKind::Function {
            return Err(unsupported(
                "an override of a declaration other than a function",
            ));
        }
        // A member of a non-public interface the class implements is no published declaration:
        // it is the member the installed interface declares, whether the interface is private to
        // its file or to its enclosing class and so serializes its members under public
        // signatures. A non-public interface extends no other that declares members, so nothing
        // further is overridden through it.
        let local_interface_member = scope
            .bodies
            .module_class_declaring(scope.module, &symbol.signature)
            .map(|(_, class)| &class.base.symbol.signature)
            .is_some_and(|class| scope.local_interfaces.contains(class));
        if local_interface_member {
            if !installed.contains(&symbol.signature) {
                installed.push(symbol.signature.clone());
            }
            continue;
        }
        if let KlibIrSignature::FileLocal { file, slot } = symbol.signature {
            let declaring = scope
                .bodies
                .module_class_declaring(scope.module, &symbol.signature)
                .map(|(_, class)| &class.base.symbol.signature);
            match declaring {
                Some(class)
                    if scope.local_interfaces.contains(class)
                        || scope.extends_local_class(class) =>
                {
                    if !installed.contains(&symbol.signature) {
                        installed.push(symbol.signature.clone());
                    }
                }
                // No class declares it: a fake override of a class private to its file, which
                // inherits the declarations the closure names.
                None => {
                    let closure = scope
                        .bodies
                        .overridden_closure(
                            scope.module,
                            &crate::metadata::id_signature::KlibDeclarationSignature::FileLocal {
                                file,
                                slot,
                            },
                        )
                        .map_err(|_| unsupported("an override of a non-public declaration"))?;
                    for identity in closure {
                        if !identities.contains(&identity) {
                            identities.push(identity);
                        }
                    }
                }
                Some(_) => return Err(unsupported("an override of a non-public declaration")),
            }
            continue;
        }
        // A property accessor overrides the interface's accessor by its accessor signature, as a
        // function overrides by its public one; `function_owner` locates either.
        let Some(declaration) = crate::klib_libraries::member_signature(&symbol.signature) else {
            return Err(unsupported("an override of a non-public declaration"));
        };
        let closure = scope
            .bodies
            .overridden_closure(scope.module, &declaration)
            .map_err(|_| {
                KlibBodyDeclineReason::UnsupportedDeclaration(
                    "an override this library does not authenticate",
                )
            })?;
        for identity in closure {
            if !identities.contains(&identity) {
                identities.push(identity);
            }
        }
    }
    let supertypes = applied_supertypes(scope);
    let mut overrides = Vec::with_capacity(identities.len());
    for identity in identities {
        let Some((_, realization)) = scope
            .declarations
            .external_callable_by_dependency(&identity)
        else {
            return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                "an override this library does not authenticate",
            ));
        };
        let (owner_arena, owner, declared) = match scope.bodies.member_owner(&identity) {
            LocatedMember::One {
                module: owner_module,
                arena,
                class,
                function,
            } => {
                if owner_module != identity.module {
                    return Err(mismatch("an overridden function is not in its class"));
                }
                (arena, class, function)
            }
            LocatedMember::Several => {
                return Err(mismatch("two classes serialize one overridden function"))
            }
            LocatedMember::Missing => {
                return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                    "an override this library does not authenticate",
                ))
            }
        };
        let is_interface = class_kind(owner.base.flags) == TypeKind::Interface;
        let metadata_owner = match realization.declaration_owner {
            Some(crate::types::SemanticCallableOwner::Classifier(owner)) => owner,
            _ => return Err(unsupported("an override without a classifier owner")),
        };
        if realization
            .klib_body_class_contract
            .as_ref()
            .is_none_or(|contract| {
                contract.classifier != metadata_owner
                    || contract.kind != class_kind(owner.base.flags)
                    || contract.module != identity.module
                    || KlibIrSignature::Public(contract.signature.clone())
                        != owner.base.symbol.signature
            })
        {
            return Err(mismatch(
                "an override owner disagrees with its provider contract",
            ));
        }
        let (owner_name, arguments) = if metadata_owner == crate::types::wk::any() {
            (metadata_owner, &[][..])
        } else {
            // A supertype above the class's written ones is applied as the walk from them
            // reaches it.
            let Some((_, applied)) = supertypes
                .iter()
                .find(|(classifier, _)| *classifier == metadata_owner)
            else {
                return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                    "an override of a supertype this library does not authenticate",
                ));
            };
            let Some((_, arguments)) = applied.non_null().obj_parts() else {
                return Err(mismatch(
                    "an overridden supertype is not a class application",
                ));
            };
            (metadata_owner, arguments)
        };
        // Locating the member by its signature does not prove membership. The declaring class's
        // raw header must hold it directly: a function as a member, an accessor in its own
        // property group and in the slot of its shape.
        let KlibIrSignature::Public(owner_signature) = &owner.base.symbol.signature else {
            return Err(mismatch(
                "an overridden member's class has no public signature",
            ));
        };
        match scope
            .bodies
            .class_member_header(&identity, owner_signature, None)
        {
            Ok(Some(member)) if std::ptr::eq(member.function, declared) => {}
            Ok(_) => {
                return Err(mismatch(
                    "an overridden member is not a direct member of its class's header",
                ))
            }
            Err(reason) => return Err(mismatch(reason)),
        }
        if declared.constructor {
            return Err(unsupported("an override of a constructor declaration"));
        }
        let mut formals = Vec::new();
        let mut declared_types = bind_interface_parameters(owner, |parameter| {
            let formal = Ty::ty_param(
                crate::types::metadata_type_parameter(&parameter.name),
                Ty::nullable(Ty::obj("kotlin/Any")),
            );
            formals.push(formal);
            Ok(formal)
        })?;
        // The overridden declaration's own type parameters stay formals of its signature; only
        // its class's are applied.
        for parameter in &declared.type_parameters {
            let formal = Ty::ty_param(
                crate::types::metadata_type_parameter(&parameter.name),
                Ty::nullable(Ty::obj("kotlin/Any")),
            );
            if !declared_types.bind(&parameter.base.symbol, formal) {
                return Err(mismatch(
                    "an overridden declaration repeats a type parameter",
                ));
            }
        }
        let declared_signature =
            interface_signature(owner_arena, declared, &declared_types, scope.resolve)?;
        // The serialized signature keeps dispatch separate. Context and extension receivers
        // occupy value slots before regular parameters on both sides of the override edge.
        if declared.context_parameters.len() != function.context_parameters.len()
            || declared.extension_receiver.is_some() != function.extension_receiver.is_some()
            || declared.regular_parameters.len() != function.regular_parameters.len()
        {
            return Err(unsupported(
                "an override whose parameters differ from the interface member",
            ));
        }
        let (applied_parameters, applied_result) = substitute_applied_signature(
            &declared_signature.parameters,
            declared_signature.result,
            &formals,
            arguments,
        )?;
        let declared_parameter_identities = match realization.klib_body_callable() {
            Some(selected) => {
                super::member_override_abi::MemberSignature::compiled(selected, scope.bodies)?
                    .map_or_else(Vec::new, |signature| signature.identities)
            }
            None => Vec::new(),
        };
        overrides.push(MemberOverride {
            identity,
            owner: owner_name,
            declared_parameters: declared_signature.parameters,
            declared_parameter_identities,
            declared_result: declared_signature.result,
            applied_parameters,
            applied_result,
            semantic_role: realization.callable.semantic_role,
            is_interface,
        });
    }
    Ok(MemberOverrides {
        published: overrides,
        installed,
    })
}

/// Every supertype from a class's written interfaces and its library superclass up, at the
/// application the walk from them reaches it with, through the hierarchy the checker froze.
/// Without that evidence only the written supertypes themselves are known.
fn applied_supertypes(scope: &MemberScope<'_>) -> Vec<(TypeName, Ty)> {
    let mut supertypes = Vec::<(TypeName, Ty)>::new();
    let local_roots = local_superclass_roots(scope);
    let written = scope
        .interfaces
        .iter()
        .chain(scope.library_superclass)
        .map(|written| Ty::obj_args_name(written.name, &written.arguments))
        .chain(local_roots);
    for root in written {
        for (classifier, applied, _) in
            crate::assignable::applied_hierarchy_through(root, |_, applied| {
                scope
                    .classes
                    .map_or_else(Vec::new, |classes| classes.direct_supertypes(applied))
            })
        {
            if !supertypes.iter().any(|(known, _)| *known == classifier) {
                supertypes.push((classifier, applied));
            }
        }
    }
    supertypes
}

/// The published supertypes the same-library superclass chain of the class writes, at the
/// application the class's own written superclass type reaches them with: the roots from which
/// the checker's hierarchy continues. A same-library class is no root, for the calling
/// compilation's model does not know it.
fn local_superclass_roots(scope: &MemberScope<'_>) -> Vec<Ty> {
    let mut roots = Vec::new();
    let mut next = scope.local_superclass.cloned().and_then(|signature| {
        let name = classifier_name(scope.module, &signature)?;
        let applied =
            scope.supertypes.iter().copied().find(
                |ty| matches!(ty.non_null().kind(), TyKind::Obj(found, _) if found == name),
            )?;
        Some((signature, applied))
    });
    while let Some((signature, applied)) = next.take() {
        let Some((arena, class)) = scope.bodies.module_local_class(scope.module, &signature) else {
            break;
        };
        let Ok(ClassFormals { types, formals, .. }) = class_formals(
            arena,
            scope.bodies,
            scope.module,
            class,
            None,
            scope.resolve,
        ) else {
            break;
        };
        let Some(arguments) = applied
            .non_null()
            .obj_parts()
            .map(|(_, arguments)| arguments)
        else {
            break;
        };
        for supertype in &class.supertypes {
            let Ok(declared) = semantic_type_in(arena, &types, *supertype, scope.resolve) else {
                continue;
            };
            let Some(applied_supertype) =
                substitute_local_supertypes(&formals, arguments, &[declared])
                    .and_then(|substituted| substituted.first().copied())
            else {
                continue;
            };
            let KlibIrType::Simple { classifier, .. } = arena.ty(*supertype) else {
                continue;
            };
            let is_local_class = scope
                .bodies
                .module_local_class(scope.module, &classifier.signature)
                .is_some_and(|(_, local)| class_kind(local.base.flags) == TypeKind::Class);
            if is_local_class {
                next = Some((classifier.signature.clone(), applied_supertype));
            } else if !matches!(
                applied_supertype.non_null().kind(),
                TyKind::Obj(name, _) if name == crate::types::wk::any()
            ) {
                roots.push(applied_supertype);
            }
        }
    }
    roots
}

fn bind_interface_parameters(
    owner: &KlibIrClass,
    mut formal: impl FnMut(&KlibIrTypeParameter) -> Result<Ty, KlibBodyDeclineReason>,
) -> Result<KlibTypeParameters, KlibBodyDeclineReason> {
    let mut types = KlibTypeParameters::default();
    for parameter in &owner.type_parameters {
        if parameter.base.symbol.kind != KlibIrSymbolKind::TypeParameter {
            return Err(mismatch("an interface type parameter has no symbol"));
        }
        if !types.bind(&parameter.base.symbol, formal(parameter)?) {
            return Err(mismatch("an interface repeats a type parameter"));
        }
    }
    Ok(types)
}

fn interface_signature(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    types: &KlibTypeParameters,
    resolve: &dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
) -> Result<InterfaceSignature, KlibBodyDeclineReason> {
    let parameters = function
        .context_parameters
        .iter()
        .chain(function.extension_receiver.iter())
        .chain(&function.regular_parameters)
        .map(|parameter| semantic_type_in(arena, types, parameter.ty, resolve))
        .collect::<Result<Vec<_>, _>>()?;
    let result = semantic_type_in(arena, types, function.return_type, resolve)?;
    Ok(InterfaceSignature { parameters, result })
}

struct ClassFormals {
    types: KlibTypeParameters,
    formals: Vec<Ty>,
    variances: Vec<TypeVariance>,
    bounds: Vec<Vec<Ty>>,
}

fn class_formals(
    arena: &KlibIrArena,
    bodies: &KlibDeclarationBodies,
    module: &str,
    class: &KlibIrClass,
    outer: Option<&KlibIrClass>,
    resolve: &dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
) -> Result<ClassFormals, KlibBodyDeclineReason> {
    let parameters = class
        .type_parameters
        .iter()
        .chain(outer.into_iter().flat_map(|outer| &outer.type_parameters))
        .collect::<Vec<_>>();
    let mut types = KlibTypeParameters::default();
    let mut formals = Vec::with_capacity(parameters.len());
    let mut variances = Vec::with_capacity(parameters.len());
    for &parameter in &parameters {
        if parameter.is_reified() {
            return Err(unsupported(
                "a reified type parameter of a non-public class",
            ));
        }
        if parameter.base.symbol.kind != KlibIrSymbolKind::TypeParameter {
            return Err(mismatch("a non-public class type parameter has no symbol"));
        }
        let variance = variance(parameter)?;
        let formal = Ty::ty_param(
            crate::types::metadata_type_parameter(&parameter.name),
            Ty::nullable(Ty::obj("kotlin/Any")),
        );
        if !types.bind(&parameter.base.symbol, formal) {
            return Err(mismatch("a non-public class repeats a type parameter"));
        }
        formals.push(formal);
        variances.push(variance);
    }
    let mut bounds = Vec::with_capacity(parameters.len());
    for &parameter in &parameters {
        let mut parameter_bounds = Vec::with_capacity(parameter.supertypes.len());
        for bound in &parameter.supertypes {
            parameter_bounds.push(semantic_type_in(arena, &types, *bound, resolve)?);
        }
        bounds.push(parameter_bounds);
    }
    // Each formal carries its first declared bound, as a provider's formal does: a value of
    // `T : Enum<T>` is an `Enum`, whose members a body calls on it. A bound naming a formal reads
    // it unbounded, as the provider decodes a recursive bound.
    let mut types = KlibTypeParameters::default();
    for ((&parameter, formal), parameter_bounds) in parameters.iter().zip(&mut formals).zip(&bounds)
    {
        if let (Some(&bound), Some(name)) = (parameter_bounds.first(), formal.ty_param_name()) {
            *formal = Ty::ty_param(name, bound);
        }
        if !types.bind(&parameter.base.symbol, *formal) {
            return Err(mismatch("a non-public class repeats a type parameter"));
        }
    }
    for (((&formal, &variance), declared), parameter) in
        formals.iter().zip(&variances).zip(&bounds).zip(parameters)
    {
        for (&id, &bound) in parameter.supertypes.iter().zip(declared) {
            types.record_bound_classifier(arena, id, bound);
        }
        if !types.record_bounds(formal, declared.clone())
            || !types.record_variance(formal, variance)
        {
            return Err(mismatch("a non-public class repeats a type parameter"));
        }
    }
    // A field or bound may name another public declaration's own type parameter, as a plugin
    // wrote it; it reads as that parameter's erasure.
    super::foreign_type_parameters::bind(&mut types, arena, bodies, module)?;
    Ok(ClassFormals {
        types,
        formals,
        variances,
        bounds,
    })
}

fn variance(parameter: &KlibIrTypeParameter) -> Result<TypeVariance, KlibBodyDeclineReason> {
    match parameter.variance() {
        Some(KlibIrVariance::Invariant) => Ok(TypeVariance::Invariant),
        Some(KlibIrVariance::In) => Ok(TypeVariance::In),
        Some(KlibIrVariance::Out) => Ok(TypeVariance::Out),
        None => Err(mismatch(
            "a non-public class type parameter has no variance",
        )),
    }
}

pub(super) struct ConstructorParameters {
    pub(super) params: Vec<Ty>,
    pub(super) defaults: Vec<bool>,
    pub(super) arguments: Vec<IrCtorArg>,
}

pub(super) fn constructor_parameters(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    types: &KlibTypeParameters,
    resolve: &dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
) -> Result<ConstructorParameters, KlibBodyDeclineReason> {
    let mut params = Vec::with_capacity(function.regular_parameters.len());
    let mut defaults = Vec::with_capacity(function.regular_parameters.len());
    let mut arguments = Vec::with_capacity(function.regular_parameters.len());
    for parameter in &function.regular_parameters {
        if parameter.vararg_element_type.is_some() {
            return Err(unsupported("a vararg constructor of a non-public class"));
        }
        if parameter.base.symbol.kind != KlibIrSymbolKind::ValueParameter {
            return Err(mismatch("a constructor parameter has no value symbol"));
        }
        let ty = semantic_type_in(arena, types, parameter.ty, resolve)?;
        defaults.push(parameter.default_value.is_some());
        params.push(ty);
        arguments.push(IrCtorArg {
            name: Some(parameter.name.clone()),
            context_kind: crate::types::ContextParameterKind::None,
            ty,
            declared_ty: Some(ty),
            is_field: false,
            field_index: None,
            has_default: parameter.default_value.is_some(),
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            provenance: IrCtorParameterProvenance::Value,
            capture_identity: None,
        });
    }
    Ok(ConstructorParameters {
        params,
        defaults,
        arguments,
    })
}

/// The superclass constructor a primary constructor delegates to before initializing its own
/// instance: `None` for `Any`'s, or the delegation to a same-library superclass.
fn superclass_delegation<'a>(
    arena: &'a KlibIrArena,
    class_symbol: &KlibIrSymbol,
    function: &'a KlibIrFunction,
    validate_root: &dyn Fn(&KlibPublicIdSignature) -> Result<(), KlibBodyDeclineReason>,
) -> Result<Option<&'a KlibIrMemberAccess>, KlibBodyDeclineReason> {
    let Some(KlibIrBody::Block(statements)) = &function.body else {
        return Err(unsupported("a nontrivial primary constructor body"));
    };
    let [KlibIrStatement::Expression(delegate), KlibIrStatement::Expression(initialize)] =
        statements.as_slice()
    else {
        return Err(unsupported("a nontrivial primary constructor body"));
    };
    let KlibIrExprKind::DelegatingConstructorCall(access) = &arena.expr(*delegate).kind else {
        return Err(mismatch(
            "a primary constructor does not delegate before initialization",
        ));
    };
    if access.symbol.kind != KlibIrSymbolKind::Constructor
        || !matches!(
            &arena.expr(*initialize).kind,
            KlibIrExprKind::InstanceInitializerCall(class) if class == class_symbol
        )
    {
        return Err(mismatch(
            "an ordinary class does not delegate to a superclass and initialize its own instance",
        ));
    }
    let root = match &access.symbol.signature {
        KlibIrSignature::Public(signature) => {
            super::ir_builtins::root_constructor(signature, || validate_root(signature))?
        }
        _ => false,
    };
    if !root {
        return Ok(Some(access));
    }
    let no_operands = match &access.arguments {
        KlibIrArguments::Flat(values) => values.is_empty(),
        KlibIrArguments::Split {
            dispatch_receiver,
            extension_receiver,
            values,
        } => dispatch_receiver.is_none() && extension_receiver.is_none() && values.is_empty(),
    };
    if !no_operands || !access.type_arguments.is_empty() {
        return Err(mismatch(
            "an ordinary class does not delegate to Any and initialize its own instance",
        ));
    }
    Ok(None)
}

fn mismatch(detail: &str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::SignatureMismatch(detail.to_owned())
}

fn unsupported(form: &'static str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::UnsupportedOperation(form)
}

fn non_public_type() -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::UnsupportedType("a type of a non-public class")
}

/// Who may call the serialized constructor `function`.
pub(super) fn constructor_access(function: &KlibIrFunction) -> IrConstructorAccess {
    match declaration_visibility(function.base.flags) {
        Visibility::Private => IrConstructorAccess::Private,
        _ => IrConstructorAccess::Unrestricted,
    }
}

/// The construction target recorded for a same-library constructor at its place in its class.
pub(super) fn construction_target(
    access: IrConstructorAccess,
    ordinal: u32,
) -> IrConstructorTarget {
    IrConstructorTarget { ordinal, access }
}

/// The class shape a prepared file-local class installs. Its supertypes are the authenticated
/// list, and its fields are stored by the initializer rather than by parameter spelling.
pub(super) fn installed_class(prepared: &PreparedLocalClass<'_>) -> IrClass {
    let mut class = IrClass::synthetic(prepared.classifier);
    // A class private to its enclosing class is a member classifier its public signature names,
    // as its source declares it, and a top-level class private to its file is named by its
    // provenance; any other file-local one has no name of its own here.
    class.is_source_declared =
        matches!(prepared.key.signature, KlibIrSignature::Public(_)) || prepared.naming.is_some();
    class.supertypes = prepared.supertypes.clone();
    for interface in &prepared.interfaces {
        class.interfaces.push_name(*interface);
    }
    // A generic class keeps its declared formals and their bounds.
    for (identity, bounds) in prepared
        .class_type_parameters
        .iter()
        .zip(&prepared.class_type_parameter_bounds)
    {
        class.type_params.push(identity.clone());
        class
            .type_param_bounds
            .extend(bounds.iter().map(|bound| (identity.clone(), *bound)));
    }
    class.fields = prepared.fields.clone();
    class.ctor_args = prepared.ctor_args.clone();
    if prepared.value {
        // A box stores the value its construction receives; the class runs no initialization.
        class.is_value = true;
        class.ctor_param_count = 1;
        class.properties = prepared
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                crate::ir::IrProperty::stored_value(
                    field.name.clone(),
                    field.ty,
                    u32::try_from(index).expect("a field list fits u32"),
                )
            })
            .collect();
    } else {
        class.ctor_param_count = 0;
        class.explicit_param_stores = true;
    }
    class.is_open = prepared.open;
    class.is_abstract = prepared.is_abstract;
    class.is_sealed = prepared.is_sealed;
    if let Some(outer) = &prepared.outer {
        class.is_inner_class = true;
        class.constructor_prefix_count = 1;
        class.pre_super_param_fields.push((0, outer.field));
    }
    class.is_object = prepared.object;
    class.applied_annotations = prepared.instance_annotations.clone();
    class
}

/// The interface shape a prepared file-local interface installs. Its members are declared by the
/// linker; none has a body.
pub(super) fn installed_interface(prepared: &PreparedLocalInterface<'_>) -> IrClass {
    let mut class = IrClass::synthetic(prepared.classifier);
    class.is_interface = true;
    class.is_sealed = prepared.is_sealed;
    class.has_primary_ctor = false;
    class.supertypes = prepared.supertypes.clone();
    for interface in &prepared.interfaces {
        class.interfaces.push_name(*interface);
    }
    for (identity, bounds) in prepared
        .class_type_parameters
        .iter()
        .zip(&prepared.class_type_parameter_bounds)
    {
        class.type_params.push(identity.clone());
        class
            .type_param_bounds
            .extend(bounds.iter().map(|bound| (identity.clone(), *bound)));
    }
    class
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::type_name;

    #[test]
    fn supertype_application_allows_matching_diamond_and_rejects_conflict() {
        let iface = type_name("fixture/Tag");
        let left = type_name("fixture/Left");
        let right_same = type_name("fixture/RightSame");
        let right_conflict = type_name("fixture/RightConflict");
        let tag_string = Ty::obj_args_name(iface, &[Ty::String]);
        let tag_int = Ty::obj_args_name(iface, &[Ty::Int]);
        let lookup = |candidate: Ty, owner: TypeName| {
            if owner != iface {
                return None;
            }
            match candidate.kotlin_class_internal() {
                Some(name) if name == left || name == right_same => Some(tag_string),
                Some(name) if name == right_conflict => Some(tag_int),
                _ => None,
            }
        };

        assert_eq!(
            supertype_application(
                &[Ty::obj_name(left), Ty::obj_name(right_same)],
                iface,
                &lookup
            ),
            Ok(tag_string),
        );
        assert_eq!(
            supertype_application(
                &[Ty::obj_name(left), Ty::obj_name(right_conflict)],
                iface,
                &lookup
            ),
            Err(mismatch("an object repeats one overridden supertype")),
        );
    }

    #[test]
    fn any_is_the_supertype_of_an_object_that_declares_none() {
        let lookup = |_: Ty, _: TypeName| None;
        let any = type_name("kotlin/Any");
        assert_eq!(
            supertype_application(&[], any, &lookup),
            Ok(Ty::obj_name(any))
        );
        let other = type_name("fixture/Tag");
        assert_eq!(
            supertype_application(&[], other, &lookup),
            Err(mismatch(
                "an override's declaring type is not a supertype of the object"
            )),
        );
    }

    #[test]
    fn local_interface_has_members_checks_published_and_inherited_supertypes() {
        use crate::klib_libraries::{KlibBodyLibrary, KlibDeclarationBodies};
        use crate::libraries::{
            Callables, FnKind, FunctionInfo, FunctionSet, LibraryCallable, LibraryType,
        };
        use crate::metadata::id_signature::{class_signature, ClassScope, DeclarationContainer};
        use crate::metadata::klib_ir::tree::{
            KlibIrDeclarationBase, KlibIrNullability, KlibIrTypeId,
        };
        use crate::metadata::klib_ir::{KlibIrDeclarationTree, KlibIrModuleTrees};
        use crate::metadata::semantic::KotlinType;
        use crate::symbol_source::SymbolSource;
        use std::sync::Arc;

        struct PublishedInterfacesSource {
            public_with_members: TypeName,
            public_empty: TypeName,
            public_marker: TypeName,
        }

        impl SymbolSource for PublishedInterfacesSource {
            fn declared_classifier(&self, internal: TypeName) -> Option<Arc<LibraryType>> {
                let mut record = LibraryType::declaration_header();
                record.kind = TypeKind::Interface;
                if internal == self.public_with_members {
                    record.insert_declared_callables(
                        "accept".to_owned(),
                        Callables::Functions(FunctionSet {
                            overloads: vec![FunctionInfo::plain(
                                FnKind::Member,
                                None,
                                LibraryCallable::library(
                                    "fixture/PublicWithMembers",
                                    "accept",
                                    vec![],
                                    Ty::Unit,
                                    Ty::Unit,
                                    "()V",
                                ),
                            )],
                        }),
                    );
                    Some(Arc::new(record))
                } else if internal == self.public_empty {
                    record.supertypes =
                        vec![crate::types::wk::any(), self.public_with_members].into();
                    Some(Arc::new(record))
                } else if internal == self.public_marker {
                    record.supertypes = vec![crate::types::wk::any()].into();
                    Some(Arc::new(record))
                } else {
                    None
                }
            }
        }

        let public_symbol = |package: &[&str], name: &str| {
            let package: Vec<String> = package.iter().map(|part| (*part).to_owned()).collect();
            let class = ClassScope {
                name,
                type_parameters: Vec::new(),
                expect: false,
            };
            let signature = class_signature(
                DeclarationContainer::<KotlinType> {
                    package: &package,
                    classes: &[],
                    native_interop_library: false,
                },
                &class,
            );
            KlibIrSymbol {
                kind: KlibIrSymbolKind::Class,
                signature: KlibIrSignature::Public(signature),
            }
        };

        let empty_local_interface = |slot: u32, name: &str, supertype_symbol: KlibIrSymbol| {
            let mut arena = KlibIrArena::default();
            let super_ty: KlibIrTypeId = arena.push_type(KlibIrType::Simple {
                classifier: supertype_symbol,
                nullability: KlibIrNullability::NotSpecified,
                arguments: Vec::new(),
                annotations: Vec::new(),
                abbreviation: None,
            });
            let signature = KlibIrSignature::FileLocal { file: 0, slot };
            let class = arena.push_class(KlibIrClass {
                base: KlibIrDeclarationBase {
                    symbol: KlibIrSymbol {
                        kind: KlibIrSymbolKind::Class,
                        signature: signature.clone(),
                    },
                    origin: "DEFINED".to_owned(),
                    flags: 0,
                    annotations: Vec::new(),
                },
                name: name.to_owned(),
                this_receiver: None,
                type_parameters: Vec::new(),
                supertypes: vec![super_ty],
                members: Vec::new(),
                value_class_representation: None,
                sealed_subclasses: Vec::new(),
            });
            (
                signature,
                KlibIrDeclarationTree {
                    arena,
                    declaration: KlibIrMember::Class(class),
                },
            )
        };

        let (sig_any, tree_any) =
            empty_local_interface(1, "EmptyAny", public_symbol(&["kotlin"], "Any"));
        let (sig_public_members, tree_public_members) = empty_local_interface(
            2,
            "EmptyPublicMembers",
            public_symbol(&["fixture"], "PublicWithMembers"),
        );
        let (sig_public_transitive, tree_public_transitive) = empty_local_interface(
            3,
            "EmptyPublicTransitive",
            public_symbol(&["fixture"], "PublicEmpty"),
        );
        let (sig_public_marker, tree_public_marker) = empty_local_interface(
            4,
            "EmptyMarker",
            public_symbol(&["fixture"], "PublicMarker"),
        );
        let (sig_missing, tree_missing) = empty_local_interface(
            5,
            "EmptyMissing",
            public_symbol(&["fixture"], "MissingPublic"),
        );
        let (sig_invalid, tree_invalid) =
            empty_local_interface(6, "EmptyInvalid", public_symbol(&["fixture"], "Bad/Name"));

        let trees = KlibIrModuleTrees::from_trees(vec![
            tree_any,
            tree_public_members,
            tree_public_transitive,
            tree_public_marker,
            tree_missing,
            tree_invalid,
        ])
        .expect("distinct local interface signatures");
        let bodies = KlibDeclarationBodies::from_body_libraries(vec![KlibBodyLibrary::new(
            "demo".to_owned(),
            Vec::<String>::new(),
            trees,
        )])
        .expect("single body library");
        let source = PublishedInterfacesSource {
            public_with_members: type_name("fixture/PublicWithMembers"),
            public_empty: type_name("fixture/PublicEmpty"),
            public_marker: type_name("fixture/PublicMarker"),
        };

        let has_members = |signature: &KlibIrSignature| {
            local_interface_has_members(
                &bodies,
                &source,
                "demo",
                signature,
                &mut Vec::new(),
                &mut Vec::new(),
            )
        };
        assert_eq!(has_members(&sig_any), Ok(false));
        assert_eq!(has_members(&sig_public_members), Ok(true));
        assert_eq!(has_members(&sig_public_transitive), Ok(true));
        assert_eq!(has_members(&sig_public_marker), Ok(false));
        assert_eq!(has_members(&sig_missing), Ok(true));
        assert_eq!(
            has_members(&sig_invalid),
            Err(KlibBodyDeclineReason::UnsupportedType(
                "a class with an invalid identity path",
            )),
        );
    }
}
