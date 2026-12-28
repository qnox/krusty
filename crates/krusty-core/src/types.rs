//! Type model: Kotlin scalar, object, array, function, nullable, platform-flexible, and type-parameter
//! shapes. Backend-specific names and descriptors are kept out of this module.

mod annotation_values;
pub mod any_member;
pub use annotation_values::{AnnotationValue, ExactFloat};
mod builtin_classes;
pub use builtin_classes::REPRESENTED_BUILTINS;
mod classifier_declarations;
mod declared_bounds;
mod deprecation;
mod diagnostic_rendering;
mod intersection;
pub use intersection::declaration_approximation;
pub use intersection::{same_component_set, same_structure};
mod overridden_declaration;
mod semantic_call_role;
mod semantic_callable_owner;
mod suspension;
mod value_conversion;
pub use classifier_declarations::{
    ClassifierDeclarationFacts, ClassifierDeclarationKind, ClassifierDeclarationName,
    DeclaredValueClass, EnumEntryFacts, GeneratedClassifierFact, GeneratedClassifierKind,
    GeneratedClassifierPurpose, SerializableClassElements, SerializableElement,
    SerializationGeneratedMemberStatuses,
};
pub use deprecation::{
    DeclaredDeprecation, DeprecatedDeclaration, DeprecatedSinceKotlin, Deprecation,
    DeprecationLevel,
};
pub use overridden_declaration::OverriddenDeclaration;
pub use semantic_call_role::{
    ConstNumericOperation, ConstStringOperation, ConstUnaryNumeric, SemanticCallRole,
};
pub use semantic_callable_owner::SemanticCallableOwner;
pub use suspension::continuation_passing;
pub use value_conversion::{value_conversion, ValueConversion};
mod annotation_targets;
mod interning;
pub use annotation_targets::PropertyAnnotationHost;
pub use annotation_targets::{
    AnnotationTargets, DeclaredTargetPolicies, KotlinTarget, PropertyAnnotationDefaultTargetMode,
    PropertyAnnotationSite, PropertyAnnotationSites,
};
mod equality_mode;
mod substitute;
mod type_parameter_identity;
pub use equality_mode::EqualityMode;

pub use substitute::{
    declares_formal, ty_canonicalize_params, ty_map_symbols, ty_rename_params,
    ty_replace_formals_along, ty_subst_alias_expansion, ty_subst_formals, ty_subst_keep_unbound,
    ty_subst_keep_unbound_closed, ty_subst_supertype_template, ty_with_param_bounds,
    ty_with_transitive_param_bounds, ty_without_type_use_annotations, undeclared_type_parameters,
    TyParamBindings,
};
pub use substitute::{ty_subst, ty_subst_all, ty_subst_applied_arguments, TyParamKey};

pub use crate::context_parameters::{CapturedContextKind, ContextParameterKind};
pub use crate::inline_parameter_modifier::{InlineExpansionMode, InlineParameterModifier};
mod inline_parameters;
pub use inline_parameters::is_inline_parameter;
use interning::ShardedInterner;
mod array_types;
mod primitive_arrays;
mod raw_erasure;
pub use raw_erasure::{formal_erasures, raw_member_type, DeclaredFormals};
mod thin_handles;
mod ty_kind;
mod ty_table;
pub use crate::{
    existing_type_name, existing_type_name_child, existing_type_name_in,
    existing_type_name_nested_child, insert_type_name_in, same, type_name, type_name_child,
    type_name_from, type_name_from_multifile_facade, type_name_nested_child, InternalName,
    TypeName, KOTLIN_ARRAY, KOTLIN_BOOLEAN, KOTLIN_BYTE, KOTLIN_CHAR, KOTLIN_DOUBLE, KOTLIN_FLOAT,
    KOTLIN_INT, KOTLIN_LONG, KOTLIN_NOTHING, KOTLIN_SHORT, KOTLIN_STRING, KOTLIN_UBYTE,
    KOTLIN_UINT, KOTLIN_ULONG, KOTLIN_UNIT, KOTLIN_USHORT,
};
pub use primitive_arrays::{prim_array_element, prim_array_name, primitive_array_creator_element};
use std::fmt;
use std::sync::OnceLock;
pub use thin_handles::{CaptureBoundsRef, IntersectionParts, TyList, TyParamName};
mod capture;
pub use ty_kind::{CaptureBounds, CaptureId, CaptureOrigin, TyKind};
mod type_name_list;
pub use type_name_list::TypeNameList;
pub use type_parameter_identity::declaration_type_parameter;
pub use type_parameter_identity::type_parameter_source_name;
pub use type_parameter_identity::{
    call_site_type_variable, call_site_variable, constructor_type_parameter,
    generated_function_type_parameter, hidden_captured_type_parameter,
    is_nested_result_type_variable, metadata_type_parameter, nested_result_type_variable,
    postponed_call_type_variable, postponed_variable_origin, ty_declared_at_call,
    ty_mentions_call_variable, ty_names_call_formal, CallSiteIdentity,
};

pub use crate::assertions::{AssertionCompilation, AssertionMode};

/// Semantic shape of one compiler-provided Kotlin array factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrayFactoryKind {
    PrimitiveVararg(Ty),
    PrimitiveSize(Ty),
    ReferenceVararg,
    ReferenceSize,
    EmptyReference,
    NullableReference,
}

/// Semantic type of a pre-interned builtin classifier, compared by identity.
///
/// `Unit` and `Nothing` are the enum variants. The scalar and `String` classifiers are the
/// `Ty::Obj` constants. Every other name, including `kotlin/Array`, is `None`.
pub fn builtin_semantic(name: TypeName) -> Option<Ty> {
    Some(match name {
        KOTLIN_BOOLEAN => Ty::Boolean,
        KOTLIN_BYTE => Ty::Byte,
        KOTLIN_SHORT => Ty::Short,
        KOTLIN_INT => Ty::Int,
        KOTLIN_LONG => Ty::Long,
        KOTLIN_CHAR => Ty::Char,
        KOTLIN_FLOAT => Ty::Float,
        KOTLIN_DOUBLE => Ty::Double,
        KOTLIN_UBYTE => Ty::UByte,
        KOTLIN_USHORT => Ty::UShort,
        KOTLIN_UINT => Ty::UInt,
        KOTLIN_ULONG => Ty::ULong,
        KOTLIN_STRING => Ty::String,
        KOTLIN_UNIT => Ty::Unit,
        KOTLIN_NOTHING => Ty::Nothing,
        _ => return None,
    })
}

/// Intern a generic type-parameter name. This must not be used for class/FQN storage; class names live
/// in the type name tree as [`TypeName`].
pub fn intern(name: &str) -> &'static str {
    static I: OnceLock<ShardedInterner<str>> = OnceLock::new();
    I.get_or_init(ShardedInterner::default)
        .intern_ref_with(name, |value| Box::leak(value.to_owned().into_boxed_str()))
}

pub mod wk;

mod classifier_roles;
pub use classifier_roles::{ClassifierRole, CollectionKind, MappedCollection};

/// Intern a generic type-argument list to a canonical `&'static [Ty]` so equal instantiations share a
/// pointer (the derived `Eq`/`Hash` on `Ty::Obj` compares the slice by reference). Empty → `&[]`.
pub fn intern_tys(ts: &[Ty]) -> &'static [Ty] {
    if ts.is_empty() {
        return &[];
    }
    static I: OnceLock<ShardedInterner<[Ty]>> = OnceLock::new();
    I.get_or_init(ShardedInterner::default)
        .intern_ref_with(ts, |value| Box::leak(value.to_vec().into_boxed_slice()))
}

/// Intern a per-parameter flag list to a canonical `&'static [bool]`. A signature's flag lists
/// repeat a handful of patterns across every declaration, so equal lists share one allocation.
pub fn intern_bools(values: &[bool]) -> &'static [bool] {
    if values.is_empty() {
        return &[];
    }
    static I: OnceLock<ShardedInterner<[bool]>> = OnceLock::new();
    I.get_or_init(ShardedInterner::default)
        .intern_ref_with(values, |value| Box::leak(value.to_vec().into_boxed_slice()))
}

/// A function type's signature: parameter types and return type. Interned (`intern_fnsig`) so
/// `Ty::Fun` stays `Copy`. Lets a `Fun`-typed call recover its real return type (not erased `Object`).
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct FnSig {
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// Leading parameters that bind as context receivers.
    pub context_count: usize,
    /// Whether the parameter after the context receivers binds as `this`.
    pub has_receiver: bool,
    /// A `suspend` function type (`suspend (A) -> R`).
    pub suspend: bool,
    /// Type-use annotations written on the function type or on one of its components, as resolved
    /// classifier identities in source order. Empty for the common unannotated type.
    pub annotations: Vec<FnAnnotation>,
}

/// One type-use annotation of a function type: where it was written and the annotation classifier.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct FnAnnotation {
    pub site: FnAnnotationSite,
    pub annotation: TypeName,
}

/// The part of a function type a type-use annotation applies to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum FnAnnotationSite {
    /// The whole function type: `@Ann A.() -> Unit`.
    Type,
    /// The parameter at this index in [`FnSig::params`] (context receivers and the extension
    /// receiver included): `(@Ann A).() -> Unit` annotates parameter 0.
    Parameter(u32),
    /// The result type: `() -> @Ann A`.
    Result,
}

/// Intern a `FnSig` to a canonical `&'static FnSig` (leaked; the compiler is short-lived).
pub fn intern_fnsig(s: FnSig) -> &'static FnSig {
    static I: OnceLock<ShardedInterner<FnSig>> = OnceLock::new();
    I.get_or_init(ShardedInterner::default).intern_owned(s)
}

/// `java.lang.annotation.ElementType` constants in DECLARATION order. kotlinc projects a Kotlin
/// `@Target` onto an `EnumSet<ElementType>`, so the `@java.lang.annotation.Target` mirror it writes is
/// always in this order — never the order the Kotlin targets were written in.
pub const JAVA_ELEMENT_TYPES: [&str; 10] = [
    "TYPE",
    "FIELD",
    "METHOD",
    "PARAMETER",
    "CONSTRUCTOR",
    "LOCAL_VARIABLE",
    "ANNOTATION_TYPE",
    "PACKAGE",
    "TYPE_PARAMETER",
    "TYPE_USE",
];

/// A type: a 4-byte id into the process-wide type table. Equal types share one id, so equality
/// and hashing compare ids; [`Ty::kind`] reads the structure, and the variants are documented on
/// [`TyKind`].
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ty(u32);

impl fmt::Debug for Ty {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind().fmt(formatter)
    }
}

pub fn stored_value_ty(ty: Ty) -> Ty {
    if ty == Ty::Unit {
        Ty::obj("kotlin/Unit")
    } else {
        ty
    }
}

/// Replace every NOT-DETERMINED marker inside `ty` with `replacement`.
pub fn ty_replace_pending(ty: Ty, replacement: Ty) -> Ty {
    match ty.kind() {
        TyKind::Pending => replacement,
        TyKind::Nullable(inner) => Ty::nullable(ty_replace_pending(inner, replacement)),
        TyKind::Obj(name, args) if args.iter().any(|argument| argument.mentions_pending()) => {
            Ty::obj_args_name(
                name,
                &args
                    .iter()
                    .map(|argument| ty_replace_pending(*argument, replacement))
                    .collect::<Vec<_>>(),
            )
        }
        // A FUNCTION type carries the marker in its return or its parameters, not in type arguments:
        // `C::foo` is `(C) -> <not determined>` while `foo`'s own return is being determined. Without
        // this arm such a type passed through untouched and the declaration declined even though the
        // answer had already been obtained.
        TyKind::Fun(signature) if signature.mentions_pending() => signature.with_components(
            signature
                .params
                .iter()
                .map(|parameter| ty_replace_pending(*parameter, replacement))
                .collect::<Vec<_>>(),
            ty_replace_pending(signature.ret, replacement),
        ),
        _ => ty,
    }
}

impl FnSig {
    /// The function type with these components and this signature's shape and annotations.
    ///
    /// Annotations are positional, so they are kept only while the parameter count is unchanged;
    /// a reshaped signature has no defined position for them.
    pub fn with_components(&self, params: Vec<Ty>, ret: Ty) -> Ty {
        let annotations = if params.len() == self.params.len() {
            self.annotations.clone()
        } else {
            Vec::new()
        };
        Ty::intern(TyKind::Fun(intern_fnsig(FnSig {
            context_count: self.context_count.min(params.len()),
            params,
            ret,
            has_receiver: self.has_receiver,
            suspend: self.suspend,
            annotations,
        })))
    }

    /// The parameters a lambda arrow declares: no context receivers, no receiver.
    pub fn value_arity(&self) -> usize {
        self.params.len()
            - self.context_count.min(self.params.len())
            - usize::from(self.has_receiver)
    }

    /// The context receiver types, the receiver, and the value parameters.
    pub fn split(&self) -> (Vec<Ty>, Option<Ty>, Vec<Ty>) {
        let contexts = self.context_count.min(self.params.len());
        let value_start = if self.has_receiver {
            (contexts + 1).min(self.params.len())
        } else {
            contexts
        };
        (
            self.params[..contexts].to_vec(),
            self.has_receiver
                .then(|| self.params.get(contexts).copied())
                .flatten(),
            self.params[value_start..].to_vec(),
        )
    }

    /// The annotations applying to the parameter at `index`.
    pub fn parameter_annotations(&self, index: usize) -> impl Iterator<Item = TypeName> + '_ {
        self.annotations
            .iter()
            .filter(move |written| written.site == FnAnnotationSite::Parameter(index as u32))
            .map(|written| written.annotation)
    }

    /// The annotations written on the whole function type.
    pub fn type_annotations(&self) -> impl Iterator<Item = TypeName> + '_ {
        self.annotations
            .iter()
            .filter(|written| written.site == FnAnnotationSite::Type)
            .map(|written| written.annotation)
    }

    /// Whether this signature carries the NOT-DETERMINED marker in its return or parameters.
    pub fn mentions_pending(&self) -> bool {
        self.ret.mentions_pending()
            || self
                .params
                .iter()
                .any(|parameter| parameter.mentions_pending())
    }
}

/// The ids the type table reserves, in the order of its reserved kinds. Kotlin built-ins are
/// ordinary classifiers; these constants keep call sites concise and usable as patterns.
#[allow(non_upper_case_globals)]
impl Ty {
    pub const Unit: Ty = Ty(0);
    pub const Null: Ty = Ty(1);
    pub const Nothing: Ty = Ty(2);
    pub const Error: Ty = Ty(3);
    pub const Pending: Ty = Ty(4);
    pub const Boolean: Ty = Ty(5);
    pub const Byte: Ty = Ty(6);
    pub const Short: Ty = Ty(7);
    pub const Int: Ty = Ty(8);
    pub const Long: Ty = Ty(9);
    pub const Char: Ty = Ty(10);
    pub const Float: Ty = Ty(11);
    pub const Double: Ty = Ty(12);
    pub const UByte: Ty = Ty(13);
    pub const UShort: Ty = Ty(14);
    pub const UInt: Ty = Ty(15);
    pub const ULong: Ty = Ty(16);
    pub const String: Ty = Ty(17);
}

impl Ty {
    /// A class reference type from an internal name (no generic arguments).
    pub fn obj(internal: &str) -> Ty {
        Ty::intern(TyKind::Obj(
            type_name(internal),
            crate::types::TyList::EMPTY,
        ))
    }

    /// A class reference type from an existing tree-backed internal name.
    pub fn obj_name(internal: TypeName) -> Ty {
        Ty::intern(TyKind::Obj(internal, TyList::EMPTY))
    }

    /// A generic class reference type — `internal<args…>`.
    pub fn obj_args(internal: &str, args: &[Ty]) -> Ty {
        Ty::intern(TyKind::Obj(type_name(internal), TyList::new(args)))
    }

    pub fn obj_args_name(internal: TypeName, args: &[Ty]) -> Ty {
        Ty::intern(TyKind::Obj(internal, TyList::new(args)))
    }

    /// The generic type arguments of a reference type (empty for non-generic / non-`Obj`).
    /// The classifier and type arguments of a reference type, for slice-pattern matching.
    pub fn obj_parts(self) -> Option<(TypeName, &'static [Ty])> {
        match self.kind() {
            TyKind::Obj(name, args) => Some((name, args.as_slice())),
            _ => None,
        }
    }

    pub fn type_args(self) -> &'static [Ty] {
        match self.kind() {
            TyKind::Obj(_, args) => args.as_slice(),
            TyKind::TyParam(_, b)
            | TyKind::Var(_, b)
            | TyKind::PlatformNullable(b)
            | TyKind::MutabilityFlexible(b) => b.type_args(),
            TyKind::Captured(_, bounds) => bounds.upper.type_args(),
            _ => &[],
        }
    }

    /// Substitute known type parameters and erase an unbound parameter to its non-null upper bound.
    /// This is a type-shape operation used while publishing and specializing metadata; it is not an
    /// overload-selection decision.
    pub fn substitute_erased<K: TyParamKey>(self, bindings: &crate::fx_hash::HashMap<K, Ty>) -> Ty {
        match self.kind() {
            TyKind::TyParam(name, bound) | TyKind::Var(name, bound) => bindings
                .get(name.as_str())
                .copied()
                .map(Ty::raw_binding_read)
                .map(|binding| {
                    if bound.upper_bound_admits_null() {
                        binding
                    } else {
                        binding.non_null()
                    }
                })
                .unwrap_or_else(|| bound.non_null()),
            TyKind::Fun(signature) => signature.with_components(
                signature
                    .params
                    .iter()
                    .map(|parameter| parameter.substitute_erased(bindings))
                    .collect(),
                signature.ret.substitute_erased(bindings),
            ),
            TyKind::Nullable(inner) => Ty::nullable(inner.substitute_erased(bindings)),
            TyKind::PlatformNullable(inner) => {
                Ty::platform_nullable(inner.substitute_erased(bindings))
            }
            TyKind::MutabilityFlexible(inner) => {
                Ty::mutability_flexible(inner.substitute_erased(bindings))
            }
            TyKind::InProjection(inner) => Ty::in_projection(inner.substitute_erased(bindings)),
            TyKind::OutProjection(inner) => Ty::out_projection(inner.substitute_erased(bindings)),
            TyKind::StarProjection(inner) => Ty::star_projection(inner.substitute_erased(bindings)),
            TyKind::RawProjection(inner) => Ty::raw_projection(inner.substitute_erased(bindings)),
            TyKind::Obj(internal, arguments) if !arguments.is_empty() => {
                let arguments = arguments
                    .iter()
                    .map(|argument| argument.substitute_erased(bindings))
                    .collect::<Vec<_>>();
                Ty::obj_args_name(internal, &arguments)
            }
            TyKind::Intersection(parts) => Ty::intersection(
                &parts
                    .iter()
                    .map(|part| part.substitute_erased(bindings))
                    .collect::<Vec<_>>(),
            ),
            _ => self,
        }
    }

    /// The nullable form `T?` of a type. Idempotent (Kotlin has no `T??`), and degenerate inputs
    /// collapse: `Null?` = `Null`, `Error?` = `Error`. `Nothing?` is kept — it's the real type of the
    /// `null` literal.
    pub fn nullable(inner: Ty) -> Ty {
        match inner.kind() {
            // `(T & Any)?` is the original parameter's `T?`. The intersection exists only to satisfy
            // a non-null bound; nullability restores the caller parameter and its recorded bound.
            TyKind::DefinitelyNotNull(original) => Ty::nullable(original),
            TyKind::Nullable(_) | TyKind::Null | TyKind::Error => inner,
            TyKind::PlatformNullable(inner) => Ty::intern(TyKind::Nullable(inner)),
            // `(Mutable)X<..>?` stays flexible in its mutability: nullability is independent of it.
            _ => Ty::intern(TyKind::Nullable(inner)),
        }
    }

    /// Java's flexible platform-nullability form `T!`.
    pub fn platform_nullable(inner: Ty) -> Ty {
        // Re-wrapping the enhanced spelling must not turn its diagnostic text back into `T!`.
        if inner.spells_enhanced_flexible() {
            return inner;
        }
        match inner.kind() {
            TyKind::Nullable(inner) => Ty::platform_nullable(inner),
            TyKind::PlatformNullable(inner) | TyKind::MutabilityFlexible(inner) => {
                Ty::intern(TyKind::PlatformNullable(inner))
            }
            TyKind::Null | TyKind::Error => inner,
            // A flexible type variable replaced by a projection (`SELF!` bound to `out X`) is the
            // projection: it is not a type, so it has no platform interval of its own.
            TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_) => inner,
            _ => Ty::intern(TyKind::PlatformNullable(inner)),
        }
    }

    /// The non-null Java collection type `(Mutable)X<..>` over its mutable face `inner`. The
    /// provider builds it only for a face whose read-only counterpart differs; any nullability
    /// already on `inner` is dropped, since this form is non-null.
    pub fn mutability_flexible(inner: Ty) -> Ty {
        match inner.kind() {
            TyKind::Nullable(inner) => Ty::mutability_flexible(inner),
            TyKind::PlatformNullable(inner) | TyKind::MutabilityFlexible(inner) => {
                Ty::intern(TyKind::MutabilityFlexible(inner))
            }
            TyKind::Null | TyKind::Error => inner,
            _ => Ty::intern(TyKind::MutabilityFlexible(inner)),
        }
    }

    /// Re-apply this type's nullability wrapper to `inner`, which must be this type's non-null
    /// semantic content. `T?` yields `inner?` and Java's `T!` yields `inner!`; any other shape
    /// yields `inner` unchanged. Normalization that replaces the nominal classifier (for example a
    /// `FunctionN` projection onto its callable shape) must go through here so a platform wrapper
    /// is not silently collapsed to non-null.
    pub fn rewrap_nullability(self, inner: Ty) -> Ty {
        match self.kind() {
            TyKind::Nullable(_) => Ty::nullable(inner),
            TyKind::PlatformNullable(_) => Ty::platform_nullable(inner),
            _ => inner,
        }
    }

    pub fn in_projection(inner: Ty) -> Ty {
        Ty::intern(TyKind::InProjection(inner))
    }

    pub fn out_projection(inner: Ty) -> Ty {
        Ty::intern(TyKind::OutProjection(inner))
    }

    pub fn star_projection(upper_bound: Ty) -> Ty {
        Ty::intern(TyKind::StarProjection(upper_bound))
    }

    /// The capture of the projected type argument `projection` (`*`, `out X` or `in X`) of a
    /// classifier whose formal is declared with `formal_bound`: kotlinc's captured type. The capture
    /// is a subtype of the bound its projection reads (`*` and `out X` keep the readable bound they
    /// carry; `in X` reads the formal's declared bound) and a supertype of `X` for `in X`.
    pub fn captured(id: CaptureId, projection: Ty, formal_bound: Ty) -> Ty {
        Self::capture(id, projection, formal_bound, None)
    }

    /// Capture an argument while retaining its original classifier parameter for approximation.
    pub fn captured_argument(
        id: CaptureId,
        projection: Ty,
        formal_bound: Ty,
        origin: CaptureOrigin,
    ) -> Ty {
        Self::capture(id, projection, formal_bound, Some(origin))
    }

    fn capture(
        id: CaptureId,
        projection: Ty,
        formal_bound: Ty,
        origin: Option<CaptureOrigin>,
    ) -> Ty {
        let (projection, upper, lower) = match projection.kind() {
            TyKind::StarProjection(_) => (
                Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any"))),
                formal_bound,
                Ty::Nothing,
            ),
            TyKind::OutProjection(up) => (projection, Ty::out_upper(up, formal_bound), Ty::Nothing),
            TyKind::InProjection(lower) => (projection, formal_bound, lower),
            _ => return projection,
        };
        Ty::intern(TyKind::Captured(
            id,
            CaptureBoundsRef::new(CaptureBounds {
                projection,
                origin,
                upper,
                lower,
            }),
        ))
    }

    /// Whether this is a captured type.
    pub fn is_captured(self) -> bool {
        matches!(self.kind(), TyKind::Captured(..))
    }

    /// One argument of a Java raw type occurrence; see [`TyKind::RawProjection`].
    pub fn raw_projection(erased: Ty) -> Ty {
        Ty::intern(TyKind::RawProjection(erased))
    }

    /// Whether this is one argument of a Java raw type occurrence.
    pub fn is_raw_projection(self) -> bool {
        matches!(self.kind(), TyKind::RawProjection(_))
    }

    /// The type a formal bound to this argument reads as. A Java raw argument is read through its
    /// erasure (`Box.raw().get()` is the `CharSequence!` bound of `Box<T extends CharSequence>`);
    /// every other argument is itself.
    pub fn raw_binding_read(self) -> Ty {
        match self.kind() {
            TyKind::RawProjection(erased) => erased,
            _ => self,
        }
    }

    /// Whether this is a Java raw type occurrence: an application whose arguments are all
    /// [`TyKind::RawProjection`]s. A raw occurrence is written without arguments, so renderers
    /// that spell Java's view of it drop them.
    pub fn is_raw_application(self) -> bool {
        matches!(self.kind(), TyKind::Obj(_, arguments)
            if !arguments.is_empty() && arguments.iter().all(|argument| argument.is_raw_projection()))
    }

    /// `A & B & …`. See [`intersection::canonical`].
    pub fn intersection(parts: &[Ty]) -> Ty {
        intersection::canonical(parts)
    }

    /// `A & B & …` that approximates to `approximation` where a supertype is wanted. See
    /// [`TyKind::Intersection`].
    pub fn intersection_approximated_to(parts: &[Ty], approximation: Option<Ty>) -> Ty {
        let intersection = intersection::canonical(parts);
        approximation.map_or(intersection, |approximation| {
            intersection.with_intersection_approximation(approximation)
        })
    }

    /// This type, with an intersection at its root (under a nullable marker) approximating to
    /// `approximation` where a supertype is wanted. Any other type is returned unchanged.
    pub fn with_intersection_approximation(self, approximation: Ty) -> Ty {
        match self.kind() {
            TyKind::Nullable(inner) => {
                Ty::nullable(inner.with_intersection_approximation(approximation))
            }
            TyKind::Intersection(parts) => Ty::from(TyKind::Intersection(IntersectionParts::new(
                parts.parts(),
                Some(approximation),
            ))),
            _ => self,
        }
    }

    /// This intersection without the upper type it was fixed below, so it approximates by its own
    /// components. Any other type is returned unchanged.
    pub fn without_intersection_approximation(self) -> Ty {
        match self.kind() {
            TyKind::Intersection(parts) if parts.approximation().is_some() => Ty::from(
                TyKind::Intersection(IntersectionParts::new(parts.parts(), None)),
            ),
            _ => self,
        }
    }

    pub fn projection_inner(self) -> Option<Ty> {
        match self.kind() {
            TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner) => Some(inner),
            _ => None,
        }
    }

    /// The expression type obtained by reading a value through a use-site projection. Projection
    /// wrappers describe a classifier argument/capture, not a type an expression can retain:
    /// covariant reads expose their upper bound, while a contravariant capture can only be read as
    /// nullable `Any`. Non-projected types are already valid read types.
    pub fn projection_read_ty(self) -> Ty {
        match self.kind() {
            TyKind::OutProjection(inner) | TyKind::StarProjection(inner) => inner,
            TyKind::InProjection(_) => Ty::nullable(Ty::obj("kotlin/Any")),
            _ => self,
        }
    }

    /// What this actual argument supplies to a variable the declaration places under `in`: a star or
    /// `out` projection and a capture without a lower bound close it from above only (the bottom
    /// type), a capture with one supplies it, and any other argument is its own type.
    pub fn contributed_to_in_projection(self) -> Ty {
        match self.kind() {
            TyKind::OutProjection(_) | TyKind::StarProjection(_) => Ty::Nothing,
            TyKind::Captured(_, bounds) => bounds.lower,
            _ => self.projection_inner().unwrap_or(self),
        }
    }

    /// What this actual argument supplies to a variable the declaration places under `out`: the
    /// type it reads, so a capture supplies its upper bound and a later argument can still widen
    /// the variable (`Array<Cap>` and `Array<Any>` are both `Array<out Any>`).
    pub fn contributed_to_out_projection(self) -> Ty {
        match self.kind() {
            TyKind::Captured(_, bounds) => bounds.upper,
            _ => self.projection_inner().unwrap_or(self),
        }
    }

    /// The type a value must have to be written through a use-site projection: a contravariant
    /// projection admits its bound, while a covariant or star projection admits only `Nothing`.
    pub fn projection_write_ty(self) -> Ty {
        match self.kind() {
            TyKind::InProjection(inner) => inner,
            TyKind::OutProjection(_) | TyKind::StarProjection(_) => Ty::Nothing,
            _ => self,
        }
    }

    /// Whether this type is nullable (`T?`).
    pub fn is_nullable(self) -> bool {
        matches!(self.kind(), TyKind::Nullable(_))
    }

    /// Whether this type occurrence admits `null`: an explicit nullable type or a flexible platform
    /// type. A bare type parameter does not admit `null`, even when its upper bound is `Any?`: the
    /// parameter may still be instantiated with a non-null type, and only `T?` accepts the literal.
    /// This is distinct from [`Self::is_nullable`], which identifies source `T?` syntax and must not
    /// collapse `T!` to that single bound.
    pub fn admits_null(self) -> bool {
        match self.kind() {
            // `null` fits a capture only through the lower bound it admits.
            TyKind::Captured(_, bounds) => bounds.lower.admits_null(),
            kind => matches!(
                kind,
                TyKind::Nullable(_) | TyKind::PlatformNullable(_) | TyKind::Null
            ),
        }
    }

    /// Whether this type's upper-bound chain admits `null`. This is for substitution and generic
    /// constraint reasoning only; it deliberately does not make a bare [`Ty::TyParam`] nullable as
    /// a source type occurrence (see [`Self::admits_null`]).
    pub fn upper_bound_admits_null(self) -> bool {
        let mut current = self;
        let mut seen = crate::fx_hash::HashSet::default();
        loop {
            match current.kind() {
                TyKind::Nullable(_) | TyKind::PlatformNullable(_) | TyKind::Null => return true,
                TyKind::TyParam(name, bound) | TyKind::Var(name, bound) if seen.insert(name) => {
                    current = bound
                }
                TyKind::Captured(_, bounds) => current = bounds.upper,
                TyKind::Intersection(parts) => {
                    return parts.iter().copied().all(Ty::upper_bound_admits_null);
                }
                _ => return false,
            }
        }
    }

    /// The non-null form: strips a `?` if present, else returns `self`.
    pub fn non_null(self) -> Ty {
        match self.kind() {
            TyKind::Nullable(inner) | TyKind::PlatformNullable(inner) => inner.non_null(),
            // The mutable face: a commitment to non-null has nothing left to strip, and every
            // structural reader of a non-null type sees the classifier it carries.
            TyKind::MutabilityFlexible(inner) => inner,
            _ => self,
        }
    }

    /// The non-null form that keeps a Java collection's `(Mutable)` interval: `(Mutable)List<T>?`
    /// yields `(Mutable)List<T>`, where [`Self::non_null`] commits to the mutable face.
    pub fn non_null_keeping_mutability(self) -> Ty {
        match self.kind() {
            TyKind::Nullable(inner) | TyKind::PlatformNullable(inner) => inner,
            _ => self,
        }
    }

    /// Kotlin's definitely-non-null form (`T & Any`). Unlike [`Self::non_null`], this retains a
    /// type parameter's identity while making its occurrence bound non-null, so substituting a
    /// nullable type argument through a metadata or source signature cannot erase the intersection.
    ///
    /// A parameter whose bound already excludes null stays that parameter. Source `T & Any` tightens
    /// the occurrence bound and keeps the parameter identity. Inference of a nullable use records
    /// [`Ty::DefinitelyNotNull`] instead, so the original bound can be reopened by [`Self::nullable`].
    pub fn definitely_non_null(self) -> Ty {
        match self.kind() {
            TyKind::Null => Ty::Nothing,
            TyKind::DefinitelyNotNull(_) | TyKind::MutabilityFlexible(_) => self,
            TyKind::TyParam(..) | TyKind::Var(..) => {
                self.with_symbol_bound(self.ty_param_bound().unwrap().definitely_non_null())
            }
            TyKind::Captured(_, bounds) if bounds.upper.upper_bound_admits_null() => {
                Ty::intern(TyKind::DefinitelyNotNull(self))
            }
            // `T?` and a flexible `T!` are not null exactly when `T & Any` is.
            TyKind::Nullable(inner) | TyKind::PlatformNullable(inner) if inner.is_ty_param() => {
                inner.definitely_non_null()
            }
            // Narrowing `(A & B)?` to non-null intersects it with `Any`, which builds a new
            // intersection: the upper type the original was fixed below no longer applies.
            TyKind::Nullable(inner) if matches!(inner.kind(), TyKind::Intersection(_)) => {
                inner.without_intersection_approximation()
            }
            _ => self.non_null_keeping_mutability(),
        }
    }

    /// The type of a not-null operator (`!!`, the left of `?:`, the receiver of `?.`) applied to a
    /// value of this type, under the reproduced `profile`. It differs from smart-casting the
    /// value to non-null only for a nullable intersection fixed below an upper type, whose operator
    /// result keeps that upper type from 2.5.
    pub fn not_null_operator_result(self, profile: crate::kotlin_version::ReferenceProfile) -> Ty {
        if profile.has(crate::kotlin_version::Quirk::NotNullOperatorDropsIntersectionApproximation)
        {
            self.definitely_non_null()
        } else {
            self.non_null_keeping_intersection_bound()
        }
    }

    /// This type made non-null, keeping the upper type a nullable intersection was fixed below.
    pub fn non_null_keeping_intersection_bound(self) -> Ty {
        match self.kind() {
            TyKind::Nullable(inner) if matches!(inner.kind(), TyKind::Intersection(_)) => inner,
            _ => self.definitely_non_null(),
        }
    }

    /// The intersection `T & Any` of a type parameter whose bound admits null, as a KLIB
    /// serializes a definitely-non-null type. Any other type is already as non-null as it can be.
    pub fn marked_definitely_not_null(self) -> Ty {
        if self.is_ty_param() && self.upper_bound_admits_null() {
            Ty::from(TyKind::DefinitelyNotNull(self))
        } else {
            self
        }
    }

    /// The constraint a nullable formal position contributes.
    ///
    /// Concrete types contribute their non-null form. A type parameter whose bound admits null
    /// contributes `T & Any` ([`Ty::DefinitelyNotNull`]) rather than a copy whose bound was rewritten
    /// to `Any`: that copy is indistinguishable from a parameter declared `T : Any`. A parameter
    /// already bounded by non-null `Any` is contributed unchanged.
    pub fn contributed_through_nullable_formal(self) -> Ty {
        let actual = self.non_null_keeping_mutability();
        match actual.kind() {
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound)
                if bound.upper_bound_admits_null() =>
            {
                Ty::intern(TyKind::DefinitelyNotNull(actual))
            }
            TyKind::Captured(_, bounds) if bounds.upper.upper_bound_admits_null() => {
                Ty::intern(TyKind::DefinitelyNotNull(actual))
            }
            _ => actual,
        }
    }

    /// Lower bound of a flexible Java platform type; fixed Kotlin types are unchanged.
    pub fn platform_lower_bound(self) -> Ty {
        match self.kind() {
            TyKind::PlatformNullable(inner) | TyKind::MutabilityFlexible(inner) => inner,
            _ => self,
        }
    }

    /// Kotlin class identity for types that have one in source-level member/subtype lookup.
    ///
    /// This is not a JVM descriptor mapping: it returns Kotlin internal names (`kotlin/Int`,
    /// `kotlin/String`, user class names), and deliberately ignores backend wrapper/internal names.
    /// Nullable and type-parameter forms delegate to their non-null/bound class identity.
    pub fn kotlin_class_internal(self) -> Option<TypeName> {
        match self.kind() {
            TyKind::Obj(i, _) => Some(i),
            TyKind::DefinitelyNotNull(inner)
            | TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner) => inner.kotlin_class_internal(),
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => bound.kotlin_class_internal(),
            TyKind::Captured(_, bounds) => bounds.upper.kotlin_class_internal(),
            _ => None,
        }
    }

    /// Whether this is Kotlin's semantic top reference type, including a physical JVM spelling that may
    /// arrive from classpath metadata.
    pub fn is_erased_top(self) -> bool {
        self.non_null()
            .kotlin_class_internal()
            .is_some_and(|n| same(n, wk::any()) || same(n, wk::java_object()))
    }

    /// Whether this is Kotlin's top type itself, `Any`/`Any?` or a physical JVM `Object` spelling.
    /// Unlike [`Self::is_erased_top`], a type parameter whose bound is `Any?` is not the top type:
    /// it erases to `Object`, but only values of that parameter are its subtypes.
    pub fn is_semantic_top(self) -> bool {
        match self.kind() {
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner) => inner.is_semantic_top(),
            TyKind::Obj(n, _) => same(n, wk::any()) || same(n, wk::java_object()),
            _ => false,
        }
    }

    /// The canonical **extension-receiver key**: the `Ty` two receivers must share for an extension
    /// declared on one to resolve on the other. A Kotlin-level erasure that reproduces the equivalence
    /// the old JVM descriptor key gave for *reference* receivers, without referencing the backend — it
    /// drops a nullable reference's `?` (`String?` and `String` take the same extensions), generic
    /// arguments (`List<Int>` and `List<String>` share `List`'s extensions, recursively through
    /// arrays), and a type parameter to its (also-erased) bound (`fun T.f()` keys under the bound).
    /// `null`/`Nothing`/error key under `Any` (a `null` receiver reaches an `Any?` extension). Replaces
    /// a computed JVM descriptor string, which leaked the backend representation and allocated on every
    /// insert and lookup.
    ///
    /// It is deliberately NOT a faithful descriptor clone in two corners the descriptor folded only by
    /// accident of JVM erasure: signed vs unsigned primitives stay distinct (the descriptor merged
    /// `Int`/`UInt` because both erase to `I`), and function-type receivers stay distinct by full
    /// signature (the descriptor merged every arity-N `Fun` to `FunctionN`; that merge let an
    /// `((Int)->Int).f()` extension resolve on an `((String)->String)` receiver, which kotlinc rejects).
    /// A nullable *primitive* IS kept distinct from the unboxed primitive (`Int?` boxes — same key as an
    /// already-boxed `Array<Int>` element — while `Int` does not), matching the descriptor.
    pub fn erased_recv(self) -> Ty {
        match self.kind() {
            // Nullability is semantic and remains in the receiver key. No JVM wrapper classifier is
            // manufactured in core merely because this receiver may use one on a JVM boundary.
            TyKind::Nullable(inner) if inner.scalar_value_repr().is_some() => {
                Ty::nullable(inner.erased_recv())
            }
            TyKind::Nullable(inner) => inner.erased_recv(),
            TyKind::PlatformNullable(inner) | TyKind::MutabilityFlexible(inner) => {
                inner.erased_recv()
            }
            TyKind::DefinitelyNotNull(inner)
            | TyKind::TyParam(_, inner)
            | TyKind::Var(_, inner) => inner.erased_recv(),
            TyKind::Captured(_, bounds) => bounds.upper.erased_recv(),
            // `Array<T>` keeps its array-ness but erases the ELEMENT's own generics (`Array<List<Int>>` →
            // `Array<List>`) — an array receiver keys per element class. Use the identity-form
            // object constructor (NOT `Ty::array`, which collapses a bare-primitive element to an
            // `IntArray` = `[I`, breaking the boxed `Array<Int>` = `[Integer;` receiver) so the
            // boxed array form is preserved.
            TyKind::Obj(n, args) if n == wk::array() => {
                let e = args
                    .first()
                    .copied()
                    .unwrap_or_else(|| Ty::obj("kotlin/Any"));
                Ty::obj_args_name(wk::array(), &[e.erased_recv()])
            }
            TyKind::Obj(n, _) => Ty::intern(TyKind::Obj(n, crate::types::TyList::EMPTY)),
            // `null`/`Nothing` (and the error placeholder) are subtypes of every reference type, so a
            // receiver of one of these can invoke an `Any`/`Any?`-receiver extension — key them under
            // `Any` (`null.unsafeCast()` reaches `fun <T> Any?.unsafeCast()`).
            TyKind::Null | TyKind::Nothing | TyKind::Error => Ty::obj("kotlin/Any"),
            _ => self,
        }
    }

    /// Semantic extension receiver key preserving nullability and generic receiver shape.
    pub fn extension_recv_key(self) -> Ty {
        match self.kind() {
            TyKind::Nullable(inner) => Ty::nullable(inner.extension_recv_key()),
            TyKind::PlatformNullable(inner) => Ty::platform_nullable(inner.extension_recv_key()),
            TyKind::MutabilityFlexible(inner) => inner.extension_recv_key(),
            TyKind::DefinitelyNotNull(inner) => inner.extension_recv_key(),
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => {
                Ty::ty_param("\u{0}", bound.extension_recv_key())
            }
            TyKind::Captured(_, bounds) => bounds.upper.extension_recv_key(),
            TyKind::Obj(n, args) if n == wk::array() => {
                let element = args
                    .first()
                    .copied()
                    .unwrap_or_else(|| Ty::obj("kotlin/Any"));
                Ty::obj_args_name(wk::array(), &[element.extension_recv_key()])
            }
            TyKind::Obj(n, _) => Ty::intern(TyKind::Obj(n, crate::types::TyList::EMPTY)),
            _ => self,
        }
    }

    /// Candidate extension-receiver lookup keys, most-specific first. Generic receivers such as
    /// `val <T> T.p` or `val <T> Array<T>.p` register under `Any`/`Array<Any>`, while concrete receivers
    /// keep their precise erased key first so concrete overloads still win.
    pub fn erased_recv_candidates(self) -> Vec<Ty> {
        let mut keys = vec![self.erased_recv()];
        if matches!(keys[0].kind(), TyKind::Obj(n, _) if n == wk::array()) {
            keys.push(Ty::obj_args_name(wk::array(), &[Ty::obj("kotlin/Any")]));
        }
        keys.push(Ty::obj("kotlin/Any"));
        keys.dedup();
        keys
    }

    /// A generic type-parameter type `T` with the given declared upper bound (`kotlin/Any` if unbounded).
    pub fn ty_param(name: &str, bound: Ty) -> Ty {
        Ty::intern(TyKind::TyParam(TyParamName::new(name), bound))
    }

    /// The inference variable `name` of one call, standing for the called declaration's formal
    /// and carrying that formal's instantiated upper bound.
    pub fn type_variable(name: TyParamName, bound: Ty) -> Ty {
        Ty::intern(TyKind::Var(name, bound))
    }

    /// This type parameter or inference variable with its upper bound replaced, keeping its kind
    /// and identity. Any other type is returned unchanged.
    pub fn with_symbol_bound(self, bound: Ty) -> Ty {
        match self.kind() {
            TyKind::TyParam(name, _) => Ty::intern(TyKind::TyParam(name, bound)),
            TyKind::Var(name, _) => Ty::type_variable(name, bound),
            _ => self,
        }
    }

    /// Whether this is a generic type-parameter reference (`T`) or a call's inference variable
    /// standing for one. Until every call solves only its variables, the solver treats both alike.
    pub fn is_ty_param(self) -> bool {
        matches!(self.kind(), TyKind::TyParam(..) | TyKind::Var(..))
    }

    /// Whether a type parameter appears ANYWHERE in this type — as the type itself, a type argument,
    /// an array element, a function parameter/return, or under a `?`. A type that mentions one is not
    /// yet a concrete answer: it still needs the use site's substitution, so asserting it (as a
    /// reference type's argument, say) records `T.() -> String` where `Int.() -> String` is meant.
    /// Whether this type carries the NOT-DETERMINED marker anywhere inside it.
    ///
    /// `Ty::Pending` is not only a whole answer: a declaration can be typed `KProperty1<C, Pending>`
    /// by referencing a member whose own type is still being determined. Publishing that is exactly
    /// what publishing the bare marker would be, and the emission boundary rejects it the same way,
    /// so "is this determined" has to ask about the whole type rather than its outermost layer.
    pub fn mentions_pending(self) -> bool {
        self.mentions_marker(&|ty| ty == Ty::Pending)
    }

    /// Whether this type carries the ERROR placeholder anywhere inside it.
    ///
    /// The same containment question as [`mentions_pending`](Ty::mentions_pending), asked about
    /// "gave up" rather than "not yet". A publish boundary needs both: an answer of `Error` is not a
    /// type either, and it erases to `java/lang/Object` in a descriptor and to `<error>` in
    /// `@Metadata`, so publishing one is how a resolution failure turns into a wrong program rather
    /// than a diagnostic.
    pub fn mentions_error(self) -> bool {
        self.mentions_marker(&|ty| ty == Ty::Error)
    }

    /// Whether a call's inference variable occurs anywhere inside this type, including inside the
    /// bound a type parameter carries.
    ///
    /// A variable belongs to the solver of the call that introduced it, so it is a third way a type
    /// can still be undetermined. Publication boundaries reject it rather than reading it as its
    /// bound: the bound is a constraint on the eventual answer, not the answer. A type parameter's
    /// bound travels with the parameter into every later phase, so a variable stored there leaks
    /// exactly as one written in the type itself.
    pub fn mentions_type_variable(self) -> bool {
        self.mentions_marker(&|ty| match ty.kind() {
            TyKind::Var(..) => true,
            TyKind::TyParam(_, bound) => bound.mentions_type_variable(),
            _ => false,
        })
    }

    /// The containment walk all three questions share: the type itself, a nullability/projection wrapper's
    /// inner type, a reference type's arguments, and a function type's parameters and return.
    fn mentions_marker(self, marker: &dyn Fn(Ty) -> bool) -> bool {
        if marker(self) {
            return true;
        }
        match self.kind() {
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::DefinitelyNotNull(inner) => inner.mentions_marker(marker),
            TyKind::Intersection(parts) => parts.iter().any(|part| part.mentions_marker(marker)),
            TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => inner.mentions_marker(marker),
            TyKind::Obj(_, args) => args.iter().any(|a| a.mentions_marker(marker)),
            TyKind::Fun(signature) => {
                signature.ret.mentions_marker(marker)
                    || signature.params.iter().any(|p| p.mentions_marker(marker))
            }
            _ => false,
        }
    }

    pub fn mentions_ty_param(self) -> bool {
        match self.kind() {
            TyKind::TyParam(..) | TyKind::Var(..) => true,
            TyKind::DefinitelyNotNull(inner) => inner.mentions_ty_param(),
            TyKind::Intersection(parts) => parts.iter().any(|part| part.mentions_ty_param()),
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => inner.mentions_ty_param(),
            TyKind::Obj(_, args) => args.iter().any(|a| a.mentions_ty_param()),
            TyKind::Fun(signature) => {
                signature.ret.mentions_ty_param()
                    || signature.params.iter().any(|p| p.mentions_ty_param())
            }
            _ => false,
        }
    }

    /// Whether this type mentions a call variable, or a type parameter for which `fixed` does not
    /// hold. A type parameter lexically in scope names the enclosing declaration's own type and is
    /// as determined as any classifier; any other one is still open.
    pub fn mentions_open_ty_param(self, fixed: &dyn Fn(&str) -> bool) -> bool {
        match self.kind() {
            TyKind::TyParam(name, _) => !fixed(name.as_str()),
            TyKind::Var(..) => true,
            TyKind::DefinitelyNotNull(inner)
            | TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => inner.mentions_open_ty_param(fixed),
            TyKind::Intersection(parts) => {
                parts.iter().any(|part| part.mentions_open_ty_param(fixed))
            }
            TyKind::Obj(_, args) => args.iter().any(|a| a.mentions_open_ty_param(fixed)),
            TyKind::Fun(signature) => {
                signature.ret.mentions_open_ty_param(fixed)
                    || signature
                        .params
                        .iter()
                        .any(|p| p.mentions_open_ty_param(fixed))
            }
            _ => false,
        }
    }

    /// The name of a type-parameter type (`T`) or of a call's variable standing for one, else
    /// `None`.
    pub fn ty_param_name(self) -> Option<&'static str> {
        match self.kind() {
            TyKind::TyParam(n, _) | TyKind::Var(n, _) => Some(n.as_str()),
            _ => None,
        }
    }

    /// The declared upper bound of a type-parameter type or a call's variable, else `None`.
    pub fn ty_param_bound(self) -> Option<Ty> {
        match self.kind() {
            TyKind::TyParam(_, b) | TyKind::Var(_, b) => Some(b),
            _ => None,
        }
    }

    /// The upper bound carried by an occurrence of the type parameter identified by `name`.
    pub fn type_parameter_occurrence_bound(self, name: &str) -> Option<Ty> {
        match self.kind() {
            TyKind::TyParam(candidate, bound) | TyKind::Var(candidate, bound) => {
                (candidate == name).then_some(bound)
            }
            TyKind::DefinitelyNotNull(inner) => inner.type_parameter_occurrence_bound(name),
            TyKind::Intersection(parts) => parts
                .iter()
                .find_map(|part| part.type_parameter_occurrence_bound(name)),
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => inner.type_parameter_occurrence_bound(name),
            TyKind::Obj(_, arguments) => arguments
                .iter()
                .find_map(|argument| argument.type_parameter_occurrence_bound(name)),
            TyKind::Fun(signature) => signature
                .params
                .iter()
                .chain(std::iter::once(&signature.ret))
                .find_map(|component| component.type_parameter_occurrence_bound(name)),
            _ => None,
        }
    }

    /// The unboxed primitive of a nullable primitive (`Int?` → `Int`), else `None`. Replaces the old
    /// "is this a boxed-wrapper `Obj`?" probe (`t.obj_internal().and_then(prim_of_wrapper)`).
    pub fn nullable_primitive(self) -> Option<Ty> {
        match self.kind() {
            TyKind::Nullable(inner) | TyKind::PlatformNullable(inner)
                if inner.boxed_ref().is_some() =>
            {
                Some(inner)
            }
            _ => None,
        }
    }

    /// The nullable form `T?` of a primitive that krusty can box (`Int` → `Int?`, `UInt` → `UInt?` boxed
    /// as `kotlin/UInt`). `None` for a non-primitive (already a reference). Unsigned boxes via its wrapper,
    /// so it is supported (parallel to [`Ty::nullable_primitive`], which already admits unsigned).
    pub fn nullable_boxed(self) -> Option<Ty> {
        self.boxed_ref().is_some().then(|| Ty::nullable(self))
    }

    /// Source-level nullable form for non-reference values that still have a valid reference
    /// representation. `Unit?` and `Nothing?` are real source types; primitive `T?` is represented as
    /// `Nullable(T)` until the backend picks its boxed carrier.
    pub fn nullable_non_ref(self) -> Option<Ty> {
        match self {
            Ty::Nothing | Ty::Unit => Some(Ty::nullable(self)),
            _ => self.nullable_boxed(),
        }
    }

    /// A function type `(params) -> ret`.
    pub fn fun(params: Vec<Ty>, ret: Ty) -> Ty {
        Self::fun_with_shape(params, ret, 0, false, false)
    }

    /// A function type carrying type-use annotations.
    pub fn fun_annotated(
        params: Vec<Ty>,
        ret: Ty,
        context_count: usize,
        has_receiver: bool,
        suspend: bool,
        annotations: Vec<FnAnnotation>,
    ) -> Ty {
        Ty::intern(TyKind::Fun(intern_fnsig(FnSig {
            context_count: context_count.min(params.len()),
            params,
            ret,
            has_receiver,
            suspend,
            annotations,
        })))
    }

    pub fn fun_with_shape(
        params: Vec<Ty>,
        ret: Ty,
        context_count: usize,
        has_receiver: bool,
        suspend: bool,
    ) -> Ty {
        Ty::intern(TyKind::Fun(intern_fnsig(FnSig {
            context_count: context_count.min(params.len()),
            params,
            ret,
            has_receiver,
            suspend,
            annotations: Vec::new(),
        })))
    }

    /// A context function type.
    pub fn fun_context(params: Vec<Ty>, ret: Ty, context_count: usize) -> Ty {
        Self::fun_with_shape(params, ret, context_count, false, false)
    }

    /// A `suspend` function type `suspend (params) -> ret`.
    pub fn fun_suspend(params: Vec<Ty>, ret: Ty) -> Ty {
        Self::fun_with_shape(params, ret, 0, false, true)
    }

    /// A suspend context function type.
    pub fn fun_suspend_context(params: Vec<Ty>, ret: Ty, context_count: usize) -> Ty {
        Self::fun_with_shape(params, ret, context_count, false, true)
    }

    /// Arity of a function type.
    pub fn fun_arity(self) -> Option<u8> {
        match self.kind() {
            TyKind::Fun(s) => Some(s.params.len() as u8),
            _ => None,
        }
    }

    /// Return type of a function type.
    pub fn fun_ret(self) -> Option<Ty> {
        match self.kind() {
            TyKind::Fun(s) => Some(s.ret),
            _ => None,
        }
    }

    /// Parameter types of a function type.
    pub fn fun_params(self) -> Option<&'static [Ty]> {
        match self.kind() {
            TyKind::Fun(s) => Some(&s.params),
            _ => None,
        }
    }

    /// Normalize Kotlin builtin classifier objects to their dedicated semantic variants, including
    /// occurrences nested under generic, nullable, projected, function, and type-parameter shapes.
    /// Type substitution can reconstruct `Obj(kotlin/Int)` even though source `Int` is `Ty::Int`;
    /// leaving both representations alive makes representation-sensitive semantic operations disagree.
    pub fn canonical_semantic(self) -> Ty {
        match self.kind() {
            TyKind::Obj(name, arguments) if arguments.is_empty() => {
                builtin_semantic(name).unwrap_or_else(|| Ty::obj_name(name))
            }
            TyKind::Obj(name, arguments) => Ty::obj_args_name(
                name,
                &arguments
                    .iter()
                    .copied()
                    .map(Ty::canonical_semantic)
                    .collect::<Vec<_>>(),
            ),
            // Canonicalization changes classifier representation, not occurrence identity. Keep
            // the intersection wrapper and its original nullable-bound provenance so a later `?`
            // can still reopen the caller's type parameter.
            TyKind::DefinitelyNotNull(inner) => {
                Ty::intern(TyKind::DefinitelyNotNull(inner.canonical_semantic()))
            }
            TyKind::Nullable(inner) => Ty::nullable(inner.canonical_semantic()),
            TyKind::PlatformNullable(inner) if self.spells_enhanced_flexible() => {
                Ty::enhanced_flexible(inner.canonical_semantic())
            }
            TyKind::PlatformNullable(inner) => Ty::platform_nullable(inner.canonical_semantic()),
            TyKind::MutabilityFlexible(inner) => {
                Ty::mutability_flexible(inner.canonical_semantic())
            }
            TyKind::InProjection(inner) => Ty::in_projection(inner.canonical_semantic()),
            TyKind::OutProjection(inner) => Ty::out_projection(inner.canonical_semantic()),
            TyKind::StarProjection(inner) => Ty::star_projection(inner.canonical_semantic()),
            TyKind::RawProjection(inner) => Ty::raw_projection(inner.canonical_semantic()),
            TyKind::Intersection(parts) => Ty::intersection_approximated_to(
                &parts
                    .iter()
                    .copied()
                    .map(Ty::canonical_semantic)
                    .collect::<Vec<_>>(),
                parts.approximation().map(Ty::canonical_semantic),
            ),
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => {
                self.with_symbol_bound(bound.canonical_semantic())
            }
            TyKind::Fun(signature) => signature.with_components(
                signature
                    .params
                    .iter()
                    .copied()
                    .map(Ty::canonical_semantic)
                    .collect(),
                signature.ret.canonical_semantic(),
            ),
            _ => self,
        }
    }

    pub fn from_name(name: &str) -> Option<Ty> {
        // Qualified source spellings denote the same builtin classifier as their default-import
        // spelling. Canonicalize them here so `kotlin.Unit` cannot leak into semantic checking as
        // `Obj("kotlin/Unit")` while `Unit` is `Ty::Unit` (and likewise for scalar classifiers).
        let name = name.strip_prefix("kotlin.").unwrap_or(name);
        Some(match name {
            "Int" => Ty::Int,
            "Byte" => Ty::Byte,
            "Short" => Ty::Short,
            "Long" => Ty::Long,
            "Float" => Ty::Float,
            "Double" => Ty::Double,
            "Boolean" => Ty::Boolean,
            "Char" => Ty::Char,
            "UByte" => Ty::UByte,
            "UShort" => Ty::UShort,
            "UInt" => Ty::UInt,
            "ULong" => Ty::ULong,
            "String" => Ty::String,
            "Unit" => Ty::Unit,
            "Nothing" => Ty::Nothing,
            "Any" => Ty::obj("kotlin/Any"),
            _ => return None,
        })
    }

    /// The element type of a specialized primitive array type name (`IntArray` → `Int`, …).
    /// `Array<T>` is handled separately (it carries its element as a type argument).
    pub fn primitive_array_element(name: &str) -> Option<Ty> {
        primitive_array_creator_element(name).filter(|_| name.ends_with("Array"))
    }

    /// JVM wrapper classifier for a Kotlin scalar. This is a temporary compatibility seam used by the
    /// JVM pipeline; semantic types remain the Kotlin classifiers above.
    pub fn boxed_ref(self) -> Option<Ty> {
        Some(Ty::obj(match self {
            Ty::Int => "java/lang/Integer",
            Ty::Byte => "java/lang/Byte",
            Ty::Short => "java/lang/Short",
            Ty::Long => "java/lang/Long",
            Ty::Float => "java/lang/Float",
            Ty::Double => "java/lang/Double",
            Ty::Boolean => "java/lang/Boolean",
            Ty::Char => "java/lang/Character",
            // Unsigned types box to their OWN inline-class wrapper (`UInt` → `kotlin/UInt`), not a
            // `java/lang/*`; `kotlin_prim_to_wrapper` maps the wrapper to itself.
            Ty::UByte => "kotlin/UByte",
            Ty::UShort => "kotlin/UShort",
            Ty::UInt => "kotlin/UInt",
            Ty::ULong => "kotlin/ULong",
            _ => return None,
        }))
    }

    /// Boxed JVM wrapper for a primitive, excluding unsigned inline classes.
    pub fn jvm_boxed_ref(self) -> Option<Ty> {
        self.boxed_ref().filter(|_| !self.is_unsigned())
    }

    /// Inverse JVM-wrapper mapping. Semantic `kotlin/Int` is already the classifier and does not match.
    pub fn unboxed_primitive(self) -> Option<Ty> {
        Some(match self.kind() {
            TyKind::Obj(n, _) if n.matches("java/lang/Integer") => Ty::Int,
            TyKind::Obj(n, _) if n.matches("java/lang/Byte") => Ty::Byte,
            TyKind::Obj(n, _) if n.matches("java/lang/Short") => Ty::Short,
            TyKind::Obj(n, _) if n.matches("java/lang/Long") => Ty::Long,
            TyKind::Obj(n, _) if n.matches("java/lang/Float") => Ty::Float,
            TyKind::Obj(n, _) if n.matches("java/lang/Double") => Ty::Double,
            TyKind::Obj(n, _) if n.matches("java/lang/Boolean") => Ty::Boolean,
            TyKind::Obj(n, _) if n.matches("java/lang/Character") => Ty::Char,
            _ => return None,
        })
    }

    /// Render a Kotlin source type.
    pub fn source_name(self) -> String {
        self.source_name_with_type_parameter(&|name| type_parameter_source_name(name).to_string())
    }

    /// Render a Kotlin source type while letting a diagnostic qualify type-parameter names with
    /// their declaration owner. Semantic type identities remain unchanged.
    pub fn source_name_with_type_parameter(
        self,
        type_parameter: &dyn Fn(&str) -> String,
    ) -> String {
        self.source_name_with_type_parameter_in(std::slice::from_ref(&self), type_parameter)
    }

    /// Render one type among the types named by the same diagnostic. Classifiers normally use their
    /// simple source name; colliding classifiers retain their package so the message distinguishes
    /// them.
    pub fn source_name_with_type_parameter_in(
        self,
        context: &[Ty],
        type_parameter: &dyn Fn(&str) -> String,
    ) -> String {
        self.source_name_with_classifier_in(context, type_parameter, &|_| None, &|lower| lower)
    }

    /// Render one type for a diagnostic while allowing the frontend to replace an opaque semantic
    /// classifier identity with its recorded source declaration name. The callback is consulted
    /// only while rendering; lookup and equality continue to use the interned identity.
    pub fn source_name_with_classifier_in(
        self,
        context: &[Ty],
        type_parameter: &dyn Fn(&str) -> String,
        classifier: &dyn Fn(TypeName) -> Option<String>,
        platform_upper_bound: &dyn Fn(Ty) -> Ty,
    ) -> String {
        let render = |ty: Ty| {
            ty.source_name_with_classifier_in(
                context,
                type_parameter,
                classifier,
                platform_upper_bound,
            )
        };
        // A builtin keeps its simple name unless the diagnostic also names a different classifier
        // spelled the same (`java.lang.String` beside `kotlin.String`).
        let builtin = |simple: &str| {
            let identity = type_name(&format!("kotlin/{simple}"));
            if context
                .iter()
                .any(|ty| ty.contains_distinct_classifier_with_segment(identity))
            {
                format!("kotlin.{simple}")
            } else {
                simple.to_string()
            }
        };
        match self.kind() {
            TyKind::INT => builtin("Int"),
            TyKind::BYTE => builtin("Byte"),
            TyKind::SHORT => builtin("Short"),
            TyKind::LONG => builtin("Long"),
            TyKind::FLOAT => builtin("Float"),
            TyKind::DOUBLE => builtin("Double"),
            TyKind::BOOLEAN => builtin("Boolean"),
            TyKind::CHAR => builtin("Char"),
            TyKind::UBYTE => builtin("UByte"),
            TyKind::USHORT => builtin("UShort"),
            TyKind::UINT => builtin("UInt"),
            TyKind::ULONG => builtin("ULong"),
            TyKind::STRING => builtin("String"),
            TyKind::Unit => builtin("Unit"),
            TyKind::Obj(n, args) => {
                let base = classifier(n).unwrap_or_else(|| {
                    if context
                        .iter()
                        .copied()
                        .any(|ty| ty.contains_distinct_classifier_with_segment(n))
                    {
                        n.render().replace(['/', '$'], ".")
                    } else {
                        n.segment_ref().replace('$', ".")
                    }
                });
                if args.is_empty() {
                    base
                } else if self.is_raw_application() {
                    diagnostic_rendering::raw_type(
                        &base,
                        &base,
                        &args,
                        diagnostic_rendering::RawNullability::NOT_NULL,
                        render,
                    )
                } else {
                    let arguments = args
                        .iter()
                        .map(|argument| render(*argument))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{base}<{arguments}>")
                }
            }
            TyKind::Null => "Null".to_string(),
            TyKind::Nothing => "Nothing".to_string(),
            TyKind::Error => "<error>".to_string(),
            TyKind::Fun(signature) => diagnostic_rendering::function_type(
                signature,
                context,
                type_parameter,
                classifier,
                platform_upper_bound,
            ),
            // A type parameter's nullability marker belongs to its name, ahead of any owner text a
            // diagnostic appends: `T? (of class Box<T>)`, `T! (of class Box<T>)`.
            TyKind::Nullable(inner) | TyKind::PlatformNullable(inner)
                if matches!(inner.kind(), TyKind::TyParam(..) | TyKind::Var(..)) =>
            {
                diagnostic_rendering::qualified_type_parameter(
                    inner,
                    matches!(self.kind(), TyKind::Nullable(_)),
                    type_parameter,
                )
            }
            // The enhancement is what the diagnostic names. Checking still uses the platform type.
            TyKind::PlatformNullable(inner) if self.spells_enhanced_flexible() => render(inner),
            TyKind::Nullable(inner) if inner.is_raw_application() => {
                diagnostic_rendering::nullable_raw_type(inner, render, platform_upper_bound)
            }
            TyKind::Nullable(inner) => intersection::spell_nullable(inner, render, true),
            TyKind::PlatformNullable(inner) => diagnostic_rendering::platform_type(
                inner,
                true,
                context,
                type_parameter,
                classifier,
                platform_upper_bound,
            ),
            TyKind::MutabilityFlexible(inner) => diagnostic_rendering::platform_type(
                inner,
                false,
                context,
                type_parameter,
                classifier,
                platform_upper_bound,
            ),
            TyKind::InProjection(inner) => match inner.kind() {
                TyKind::OutProjection(conflicting) => {
                    format!("CONFLICTING-PROJECTION {}", render(conflicting))
                }
                _ => format!("in {}", render(inner)),
            },
            TyKind::OutProjection(inner) => match inner.kind() {
                TyKind::InProjection(conflicting) => {
                    format!("CONFLICTING-PROJECTION {}", render(conflicting))
                }
                _ => format!("out {}", render(inner)),
            },
            TyKind::StarProjection(_) => "*".to_string(),
            TyKind::RawProjection(erased) => render(erased),
            TyKind::DefinitelyNotNull(inner) => format!("{} & Any", render(inner)),
            TyKind::Intersection(parts) => parts
                .iter()
                .map(|part| render(*part))
                .collect::<Vec<_>>()
                .join(" & "),
            // kotlinc words a capture by its projection alone; the identity stays in `name`.
            // Captures of one projection that a single diagnostic tells apart are numbered in
            // order of appearance across `context`, as kotlinc numbers them.
            TyKind::Captured(id, bounds) => {
                let mut mentioned = Vec::new();
                for ty in context {
                    ty.captures_in_order(&mut mentioned);
                }
                let same = mentioned
                    .iter()
                    .filter(|(_, projection)| *projection == bounds.projection)
                    .map(|(known, _)| *known)
                    .collect::<Vec<_>>();
                let name = format!("CapturedType({})", render(bounds.projection));
                match same.iter().position(|known| *known == id) {
                    Some(position) if same.len() > 1 => format!("{name}#{}", position + 1),
                    _ => name,
                }
            }
            // A call's variable is never published; a diagnostic about one is worded by the formal
            // it stands for.
            TyKind::TyParam(n, _) | TyKind::Var(n, _) => type_parameter(n.as_str()),
            // Only reachable from a diagnostic rendered while the declaration is still being
            // resolved; it never names a real type.
            TyKind::Pending => "<not determined>".to_string(),
        }
    }

    fn contains_distinct_classifier_with_segment(self, classifier: TypeName) -> bool {
        match self.kind() {
            TyKind::Obj(name, arguments) => {
                (name != classifier && name.segment_ref() == classifier.segment_ref())
                    || arguments.iter().copied().any(|argument| {
                        argument.contains_distinct_classifier_with_segment(classifier)
                    })
            }
            TyKind::Fun(signature) => {
                signature.params.iter().copied().any(|parameter| {
                    parameter.contains_distinct_classifier_with_segment(classifier)
                }) || signature
                    .ret
                    .contains_distinct_classifier_with_segment(classifier)
            }
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => {
                inner.contains_distinct_classifier_with_segment(classifier)
            }
            _ => false,
        }
    }

    pub fn name(self) -> String {
        match self.kind() {
            TyKind::INT => "Int".to_string(),
            TyKind::BYTE => "Byte".to_string(),
            TyKind::SHORT => "Short".to_string(),
            TyKind::LONG => "Long".to_string(),
            TyKind::FLOAT => "Float".to_string(),
            TyKind::DOUBLE => "Double".to_string(),
            TyKind::BOOLEAN => "Boolean".to_string(),
            TyKind::CHAR => "Char".to_string(),
            TyKind::UBYTE => "UByte".to_string(),
            TyKind::USHORT => "UShort".to_string(),
            TyKind::UINT => "UInt".to_string(),
            TyKind::ULONG => "ULong".to_string(),
            TyKind::STRING => "String".to_string(),
            TyKind::Unit => "Unit".to_string(),
            TyKind::Obj(name, _) => name.render(),
            TyKind::Null => "Null".to_string(),
            TyKind::Nothing => "Nothing".to_string(),
            TyKind::Error => "<error>".to_string(),
            TyKind::Pending => "<not determined>".to_string(),
            TyKind::Fun(_) => "Function".to_string(),
            TyKind::Nullable(inner) => intersection::spell_nullable(inner, Ty::name, false),
            TyKind::PlatformNullable(inner) => format!("{}!", inner.name()),
            TyKind::MutabilityFlexible(inner) => inner.name(),
            TyKind::InProjection(inner) => format!("in {}", inner.name()),
            TyKind::OutProjection(inner) => format!("out {}", inner.name()),
            TyKind::StarProjection(_) => "*".to_string(),
            TyKind::RawProjection(erased) => erased.name(),
            TyKind::TyParam(name, _) | TyKind::Var(name, _) => name.to_string(),
            TyKind::DefinitelyNotNull(inner) => format!("{} & Any", inner.name()),
            TyKind::Intersection(parts) => parts
                .iter()
                .map(|part| part.name())
                .collect::<Vec<_>>()
                .join(" & "),
            TyKind::Captured(id, bounds) => {
                format!("CapturedType({})#{}", bounds.projection.name(), id.0)
            }
        }
    }

    /// The classifier a class type names under its nullability and flexibility, without following
    /// a type parameter to its bound.
    pub fn nominal_classifier(self) -> Option<TypeName> {
        match self.kind() {
            TyKind::Obj(name, _) => Some(name),
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner) => inner.nominal_classifier(),
            _ => None,
        }
    }

    /// Internal class name if this is an object type.
    pub fn obj_internal(self) -> Option<TypeName> {
        match self.kind() {
            TyKind::Obj(n, _) => Some(n),
            // A type parameter follows its bound for object identity queries.
            TyKind::DefinitelyNotNull(inner) => inner.obj_internal(),
            TyKind::TyParam(_, b)
            | TyKind::Var(_, b)
            | TyKind::PlatformNullable(b)
            | TyKind::MutabilityFlexible(b) => b.obj_internal(),
            TyKind::Captured(_, bounds) => bounds.upper.obj_internal(),
            _ => None,
        }
    }

    /// True for values that can carry `null` in the language model. Any nullable type is reference-like;
    /// a type parameter follows its bound.
    pub fn is_reference(self) -> bool {
        match self.kind() {
            _ if self.scalar_value_repr().is_some() => false,
            TyKind::DefinitelyNotNull(_) | TyKind::Intersection(_) => true,
            TyKind::TyParam(_, b) | TyKind::Var(_, b) => b.is_reference(),
            TyKind::Captured(_, bounds) => bounds.upper.is_reference(),
            // A flexible Java `T!` can be consumed as its non-null lower bound, but until that
            // commitment it also admits null and is represented by a reference — including a method
            // type variable specialized to a source primitive (`Boolean!`).
            TyKind::PlatformNullable(_) | TyKind::MutabilityFlexible(_) => true,
            _ => matches!(
                self.kind(),
                TyKind::Obj(..) | TyKind::Null | TyKind::Fun(_) | TyKind::Nullable(_)
            ),
        }
    }

    pub fn is_numeric(self) -> bool {
        matches!(
            self,
            Ty::Int | Ty::Byte | Ty::Short | Ty::Long | Ty::Float | Ty::Double
        )
    }

    pub fn is_numeric_or_char(self) -> bool {
        self.is_numeric() || self == Ty::Char
    }

    /// True when a zero-argument callable may supply an inferred property-like read facet. Real
    /// [`PropertyInfo`](crate::libraries::PropertyInfo) declarations do not use this predicate:
    /// `Unit` is a valid property value and `Error` still reserves the declared name.
    pub fn is_read_value_result(self) -> bool {
        !matches!(self, Ty::Unit | Ty::Error)
    }

    /// Whether an otherwise-structured type contains an unresolved component.
    ///
    /// Resolution deliberately preserves generic/function structure around [`Ty::Error`] so later
    /// diagnostics can name the failing nested `TypeRef`: `List<Missing>` is an `Obj` whose argument
    /// is `Error`, and `(Missing) -> String` is a `Fun` whose parameter is `Error`. Consumers that
    /// check only `ty == Ty::Error` silently miss both shapes. Keep the recursion here as the single
    /// semantic predicate instead of teaching individual expression forms about every `Ty` variant.
    pub fn contains_error(self) -> bool {
        match self.kind() {
            TyKind::Error => true,
            TyKind::Obj(_, arguments) => arguments.iter().copied().any(Ty::contains_error),
            TyKind::Fun(signature) => {
                signature.params.iter().copied().any(Ty::contains_error)
                    || signature.ret.contains_error()
            }
            TyKind::Nullable(inner) | TyKind::DefinitelyNotNull(inner) => inner.contains_error(),
            TyKind::Intersection(parts) => parts.iter().copied().any(Ty::contains_error),
            _ => false,
        }
    }

    /// True for the signed integral types whose Kotlin range overload yields `IntRange`.
    pub fn is_int_range_operand(self) -> bool {
        matches!(self.range_operand_bound(), Ty::Byte | Ty::Short | Ty::Int)
    }

    /// Classifier that participates in built-in range overload selection. A type parameter uses its
    /// declared upper bound: `<T : Char>` has the same `rangeTo`/`contains` surface as `Char`, while
    /// the expression itself remains `T` everywhere else in the type system.
    pub fn range_operand_bound(self) -> Ty {
        match self.kind() {
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => bound.range_operand_bound(),
            TyKind::Captured(_, bounds) => bounds.upper.range_operand_bound(),
            TyKind::PlatformNullable(inner) | TyKind::MutabilityFlexible(inner) => {
                inner.range_operand_bound()
            }
            _ => self,
        }
    }

    /// The type kotlinc's `RangeContainsLowering` compares a membership in (`computeComparisonClass`):
    /// the widest numeric type of the bounds and the value (`leastCommonPrimitiveNumericType`).
    pub fn range_comparison_type(start: Ty, end: Ty, value: Ty) -> Option<Ty> {
        let widest = |left: Ty, right: Ty| {
            let either = |types: &[Ty]| types.contains(&left) || types.contains(&right);
            Some(if either(&[Ty::Double]) {
                Ty::Double
            } else if either(&[Ty::Float]) {
                Ty::Float
            } else if either(&[Ty::ULong]) {
                Ty::ULong
            } else if either(&[Ty::UInt, Ty::UShort, Ty::UByte]) {
                Ty::UInt
            } else if either(&[Ty::Long]) {
                Ty::Long
            } else if either(&[Ty::Int, Ty::Short, Ty::Byte]) {
                Ty::Int
            } else if either(&[Ty::Char]) {
                Ty::Char
            } else {
                return None;
            })
        };
        widest(widest(start, end)?, value)
    }

    /// Loop counter type for a same-typed Kotlin range bound, if krusty can lower it as counted.
    pub fn range_counter_type(self) -> Option<Ty> {
        let operand = self.range_operand_bound();
        Some(match operand {
            Ty::Byte | Ty::Short => Ty::Int,
            Ty::UByte | Ty::UShort => Ty::UInt,
            Ty::Int | Ty::Long | Ty::UInt | Ty::ULong | Ty::Char => operand,
            _ => return None,
        })
    }

    /// Counted-loop element selected by the built-in range overload for a pair of bounds.
    /// Mixed signed integral bounds widen exactly as the corresponding range value does
    /// (`Int until Long` produces a `LongRange`); unsigned and character ranges remain uniform.
    pub fn range_counter_type_for(lo: Ty, hi: Ty) -> Option<Ty> {
        let lo = lo.range_operand_bound();
        let hi = hi.range_operand_bound();
        Some(match (lo, hi) {
            (Ty::Char, Ty::Char) => Ty::Char,
            (Ty::UByte, Ty::UByte) | (Ty::UShort, Ty::UShort) | (Ty::UInt, Ty::UInt) => Ty::UInt,
            (Ty::ULong, Ty::ULong) => Ty::ULong,
            (left, right) if left.is_int_range_operand() && right.is_int_range_operand() => Ty::Int,
            (left, right)
                if (left.is_int_range_operand() || left == Ty::Long)
                    && (right.is_int_range_operand() || right == Ty::Long) =>
            {
                Ty::Long
            }
            _ => return None,
        })
    }

    /// Kotlin range value type for `lo..hi`/`lo..<hi`, if the operand pair is supported.
    pub fn range_value_type(lo: Ty, hi: Ty) -> Option<Ty> {
        let lo = lo.range_operand_bound();
        let hi = hi.range_operand_bound();
        Some(match (lo, hi) {
            (Ty::Char, Ty::Char) => Ty::obj("kotlin/ranges/CharRange"),
            (Ty::UInt, Ty::UInt) => Ty::obj("kotlin/ranges/UIntRange"),
            (Ty::ULong, Ty::ULong) => Ty::obj("kotlin/ranges/ULongRange"),
            (Ty::Double, Ty::Double) | (Ty::Float, Ty::Float) => {
                Ty::obj("kotlin/ranges/ClosedFloatingPointRange")
            }
            (l, r) if l.is_int_range_operand() && r.is_int_range_operand() => {
                Ty::obj("kotlin/ranges/IntRange")
            }
            (l, r)
                if (l.is_int_range_operand() || l == Ty::Long)
                    && (r.is_int_range_operand() || r == Ty::Long) =>
            {
                Ty::obj("kotlin/ranges/LongRange")
            }
            _ => return None,
        })
    }

    /// Scalar type used while evaluating Kotlin operations that widen small integral values to `Int`.
    pub fn int_arithmetic_repr(self) -> Ty {
        match self {
            Ty::Byte | Ty::Short | Ty::Char => Ty::Int,
            t => t,
        }
    }

    /// Whether a numeric `actual` can be assigned to this numeric target in source checking.
    pub fn accepts_numeric(self, actual: Ty) -> bool {
        match self {
            Ty::Byte | Ty::Short => matches!(actual, Ty::Int | Ty::Byte | Ty::Short),
            Ty::Long => matches!(actual, Ty::Int | Ty::Byte | Ty::Short | Ty::Char),
            Ty::Float | Ty::Double => matches!(
                actual,
                Ty::Int | Ty::Long | Ty::Byte | Ty::Short | Ty::Char | Ty::Float
            ),
            _ => false,
        }
    }

    /// True for the unsigned integer types (inline classes over a signed primitive).
    pub fn is_unsigned(self) -> bool {
        matches!(self, Ty::UByte | Ty::UShort | Ty::UInt | Ty::ULong)
    }

    /// True for a builtin scalar classifier: a signed number, `Char`, `Boolean`, or unsigned.
    pub fn is_builtin_scalar(self) -> bool {
        self.is_numeric_or_char() || self == Ty::Boolean || self.is_unsigned()
    }

    /// Whether a property of this type may carry metadata `HAS_CONSTANT`.
    ///
    /// kotlinc's `canBeUsedForConstVal`: the platform lower bound is a primitive, `String`, or an
    /// unsigned type. A nullable `String?` does not qualify; a platform `String!` does.
    pub fn can_be_used_for_const_val(self) -> bool {
        let ty = self.platform_lower_bound().canonical_semantic();
        matches!(
            ty,
            Ty::Boolean
                | Ty::Byte
                | Ty::Short
                | Ty::Int
                | Ty::Long
                | Ty::Char
                | Ty::Float
                | Ty::Double
                | Ty::String
        ) || ty.is_unsigned()
    }

    /// The zero-extension mask an unsigned value needs when it leaves its own representation, or
    /// `None` when the representation already spans the whole operation width (`UInt` = `int`,
    /// `ULong` = `long`). `UByte`/`UShort` live in a `byte`/`short`, which the JVM SIGN-extends on
    /// every load, so `UByte.toInt()` is `iload; sipush 255; iand` — exactly what kotlinc emits.
    pub fn unsigned_widen_mask(self) -> Option<i32> {
        match self {
            Ty::UByte => Some(0xFF),
            Ty::UShort => Some(0xFFFF),
            _ => None,
        }
    }

    /// The unsigned type an operator on `self` actually computes in. Kotlin gives `UByte`/`UShort` no
    /// arithmetic of their own: each operator is defined as `toInt()` (zero-extend) followed by the
    /// `UInt` operator, so both promote to `UInt` and an operation on them yields `UInt`. `UInt`/`ULong`
    /// operate in themselves. `None` for a signed type.
    pub fn unsigned_op_type(self) -> Option<Ty> {
        match self {
            Ty::UByte | Ty::UShort | Ty::UInt => Some(Ty::UInt),
            Ty::ULong => Some(Ty::ULong),
            _ => None,
        }
    }

    /// True for Kotlin scalar values that the JVM backend carries in primitive slots.
    pub fn is_jvm_scalar(self) -> bool {
        self.scalar_value_repr().is_some()
    }

    /// The primitive representation used for built-in scalar values.
    pub fn scalar_value_repr(self) -> Option<Ty> {
        Some(match self.kind() {
            TyKind::INT
            | TyKind::BYTE
            | TyKind::SHORT
            | TyKind::LONG
            | TyKind::FLOAT
            | TyKind::DOUBLE
            | TyKind::BOOLEAN
            | TyKind::CHAR => self,
            TyKind::UBYTE => Ty::Byte,
            TyKind::USHORT => Ty::Short,
            TyKind::UINT => Ty::Int,
            TyKind::ULONG => Ty::Long,
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => return bound.scalar_value_repr(),
            TyKind::Captured(_, bounds) => return bounds.upper.scalar_value_repr(),
            _ => return None,
        })
    }

    /// A primitive whose generic upper bound (`fun <T: Int>`) specializes a function type parameter
    /// to its scalar representation, matching kotlinc's callable descriptor.
    pub fn is_specializable_bound(self) -> bool {
        matches!(
            self,
            Ty::Int
                | Ty::Byte
                | Ty::Short
                | Ty::Long
                | Ty::Float
                | Ty::Double
                | Ty::Boolean
                | Ty::Char
        )
    }

    /// Numeric promotion rank for binary arithmetic (Int < Long < Double).
    fn rank(self) -> u8 {
        match self {
            // Byte/Short share Int's rank: Kotlin arithmetic on them produces `Int`.
            Ty::Byte | Ty::Short | Ty::Int => 1,
            Ty::Long => 2,
            Ty::Float => 3,
            Ty::Double => 4,
            _ => 0,
        }
    }

    /// Result type of numeric promotion, or `None` if either side isn't numeric. `Byte`/`Short`
    /// promote to `Int` (Kotlin has no byte/short arithmetic — operands widen to `Int`).
    pub fn promote(a: Ty, b: Ty) -> Option<Ty> {
        if a.is_numeric() && b.is_numeric() {
            let r = if a.rank() >= b.rank() { a } else { b };
            Some(r.int_arithmetic_repr())
        } else {
            None
        }
    }
}

/// Semantic type of one declared value-parameter slot. A `vararg element: T` is callable as an
/// `Array<T>` slot even though the source annotation itself denotes the element type.
pub fn semantic_value_parameter_ty(declared: Ty, is_vararg: bool) -> Ty {
    if is_vararg {
        Ty::array(declared)
    } else {
        declared
    }
}

/// Every type-parameter or inference-variable name `ty` mentions.
pub fn collect_type_parameters(ty: Ty, parameters: &mut crate::fx_hash::HashSet<&'static str>) {
    match ty.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _) => {
            parameters.insert(name.as_str());
        }
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner) => collect_type_parameters(inner, parameters),
        // A star's upper bound is a computed capture fact, not a source occurrence that can
        // constrain a postponed call's type parameters.
        TyKind::StarProjection(_) => {}
        TyKind::Obj(_, arguments) => {
            for argument in arguments {
                collect_type_parameters(*argument, parameters);
            }
        }
        TyKind::Fun(signature) => {
            for parameter in &signature.params {
                collect_type_parameters(*parameter, parameters);
            }
            collect_type_parameters(signature.ret, parameters);
        }
        _ => {}
    }
}

/// Whether `ty` mentions any of the named type parameters (`T` itself, `List<T>`, `(T) -> T`,
/// `T?`). A pure `Ty` predicate shared by the checker (generic-shape classification) and lowering
/// (generic-shape gates).
pub fn ty_mentions_param<F: TyParamKey>(ty: Ty, names: &[F]) -> bool {
    match ty.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _) => declares_formal(names, &name),
        TyKind::DefinitelyNotNull(inner) => ty_mentions_param(inner, names),
        TyKind::Intersection(parts) => parts.iter().any(|part| ty_mentions_param(*part, names)),
        TyKind::Obj(_, arguments) => arguments
            .iter()
            .any(|argument| ty_mentions_param(*argument, names)),
        TyKind::Fun(signature) => {
            signature
                .params
                .iter()
                .any(|parameter| ty_mentions_param(*parameter, names))
                || ty_mentions_param(signature.ret, names)
        }
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner)
        | TyKind::RawProjection(inner) => ty_mentions_param(inner, names),
        _ => false,
    }
}

/// Whether `ty` mentions ANY type parameter, whatever its identity. Semantic type-parameter names
/// are checker-generated (`\0tp:…`), so a source-name list cannot match them — use this where the
/// only question is "does a type variable appear at all".
pub fn ty_mentions_any_param(ty: Ty) -> bool {
    match ty.kind() {
        TyKind::TyParam(..) | TyKind::Var(..) => true,
        TyKind::Intersection(parts) => parts.iter().any(|part| ty_mentions_any_param(*part)),
        TyKind::Obj(_, arguments) => arguments
            .iter()
            .any(|argument| ty_mentions_any_param(*argument)),
        TyKind::Fun(signature) => {
            signature
                .params
                .iter()
                .any(|parameter| ty_mentions_any_param(*parameter))
                || ty_mentions_any_param(signature.ret)
        }
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner)
        | TyKind::RawProjection(inner) => ty_mentions_any_param(inner),
        _ => false,
    }
}

/// Whether an occurrence names a parameter outside the supplied declaration scope.
/// Declaration-owned bounds are checked separately from the occurrences they contain.
pub fn ty_mentions_undeclared_param<F: TyParamKey>(ty: Ty, names: &[F]) -> bool {
    ty.mentions_marker(
        &|occurrence| matches!(occurrence.kind(), TyKind::TyParam(name, _) | TyKind::Var(name, _) if !declares_formal(names, &name)),
    )
}

/// Kotlin's `ReturnValueStatus` of a callable: whether a caller must use its result. It is a
/// declaration fact that Kotlin metadata records (`Function.flags` bits 16-17, `Property.flags` bits
/// 17-18) and that an override inherits from the first declaration it overrides; with the return
/// value checker disabled (every supported kotlinc's default) inheritance is its only source.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum ReturnValueStatus {
    #[default]
    Unspecified,
    MustUse,
    ExplicitlyIgnorable,
}

impl ReturnValueStatus {
    /// The `ProtoBuf.ReturnValueStatus` ordinal a metadata flag word stores.
    pub fn from_metadata(value: u64) -> ReturnValueStatus {
        match value {
            1 => ReturnValueStatus::MustUse,
            2 => ReturnValueStatus::ExplicitlyIgnorable,
            _ => ReturnValueStatus::Unspecified,
        }
    }

    pub fn metadata_value(self) -> u64 {
        match self {
            ReturnValueStatus::Unspecified => 0,
            ReturnValueStatus::MustUse => 1,
            ReturnValueStatus::ExplicitlyIgnorable => 2,
        }
    }
}

/// Kotlin declaration visibility — the modifier on a `fun`/`val`/`class` (from source) or the
/// `@Metadata`/bytecode flags of a library declaration. `PRIVATE_TO_THIS` folds into `Private`;
/// `LOCAL` is not represented (locals are never surfaced as declarations). This records what a
/// declaration IS; whether a given call site may access it (`protected`/`internal`/`private`) is a
/// separate context-dependent decision made during resolution.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Visibility {
    #[default]
    Public,
    Internal,
    Protected,
    Private,
    /// A Java class-file declaration with no access modifier.
    PackagePrivate,
}

impl Visibility {
    /// kotlinc's `Visibilities.compare`: how permissive `self` is next to `other`, `None` when
    /// neither is the more permissive. `private` is below `internal` and `protected`, which are
    /// incomparable with each other, and every one of them is below `public`. A Java
    /// package-private declaration has no place in that order.
    pub fn compare_permissiveness(self, other: Self) -> Option<std::cmp::Ordering> {
        fn rank(visibility: Visibility) -> Option<u8> {
            match visibility {
                Visibility::Private => Some(0),
                Visibility::Internal | Visibility::Protected => Some(1),
                Visibility::Public => Some(2),
                Visibility::PackagePrivate => None,
            }
        }
        if self == other {
            return Some(std::cmp::Ordering::Equal);
        }
        let (own, other) = (rank(self)?, rank(other)?);
        (own != other).then(|| own.cmp(&other))
    }

    /// The Kotlin visibility a declaration is compared as: a Java declaration with no access
    /// modifier is `protected` (`JavaVisibilities.PackageVisibility.normalize()`).
    pub fn normalized(self) -> Self {
        match self {
            Self::PackagePrivate => Self::Protected,
            visibility => visibility,
        }
    }

    /// The visibility of a constructor declared with `self` in a class that is or is not sealed:
    /// a sealed class's constructors are protected unless declared private.
    pub fn constructor_of(self, class_is_sealed: bool) -> Self {
        match self {
            Self::Private => Self::Private,
            _ if class_is_sealed => Self::Protected,
            declared => declared,
        }
    }
}

/// Kotlin annotation retention after frontend resolution. `Default` is runtime retention without
/// an explicit `@Retention` declaration; keeping it distinct lets metadata emission omit the Kotlin
/// meta-annotation while still stamping the JVM runtime policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotationRetention {
    Default,
    Runtime,
    Binary,
    Source,
}

impl AnnotationRetention {
    /// The retention an enum entry denotes when its declaring enum is exactly
    /// `kotlin.annotation.AnnotationRetention`. An entry of any other enum, whatever its name, is no
    /// retention. `owner` is the resolved or provider-normalized declaring classifier; `entry` is the
    /// entry's declared name.
    pub fn of_entry(owner: TypeName, entry: &str) -> Option<Self> {
        if owner != type_name("kotlin/annotation/AnnotationRetention") {
            return None;
        }
        Some(match entry {
            "RUNTIME" => Self::Runtime,
            "BINARY" => Self::Binary,
            "SOURCE" => Self::Source,
            _ => return None,
        })
    }
}

/// One resolved annotation application published as part of a classifier record. This is the
/// provider-neutral semantic payload consumers may inspect: the annotation and every class-valued
/// argument are stable semantic types, never descriptors or source spellings.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedAnnotation {
    pub annotation: TypeName,
    pub arguments: Vec<(String, AnnotationValue)>,
    pub facts: AnnotationSemanticFacts,
    /// How a source application was written. `None` for an application read from a class file or
    /// made by a compiler plugin, which has no written form.
    pub written: Option<Box<WrittenAnnotation>>,
}

/// How a checked source application was written, beyond the values it folded to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenAnnotation {
    /// The annotation class's name as the source wrote it: its last segment, an import alias's
    /// name when the source used one. For rendering only; the application's identity is resolved.
    pub short_name: Box<str>,
    /// The use-site target written before the annotation's name (`@get:A`), if any. A nested
    /// annotation has none.
    pub use_site: Option<PropertyAnnotationSite>,
    /// The arguments the application wrote, as indices into its declaration-ordered arguments, in
    /// the order the source wrote them; a `vararg` element once, where its first value is. An
    /// argument absent here was not written: an omitted Kotlin `vararg` element folds to an empty
    /// array all the same.
    pub order: Box<[u16]>,
}

impl ResolvedAnnotation {
    pub fn is_deprecated_hidden(&self) -> bool {
        self.facts.deprecated_hidden
    }
}

/// Provider-normalized meaning of an annotation application. Consumers inspect these facts instead
/// of recovering semantics from an enum constant's source spelling or physical encoding.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AnnotationSemanticFacts {
    /// `@kotlin.Deprecated(level = DeprecationLevel.HIDDEN)`.
    pub deprecated_hidden: bool,
    /// `@kotlin.Deprecated(level = DeprecationLevel.ERROR)`.
    pub deprecated_error: bool,
    /// An `@OptionalExpectation` without an actual here (see `ir::DeclarationAnnotations`).
    pub optional_expectation: bool,
}

/// Provider-neutral checked facts for a classifier. Consumers receive stable identities and typed
/// declaration facts without gaining name lookup, callable selection, or backend access.
pub trait ClassifierFactSource {
    fn classifier_annotations(&self, classifier: TypeName) -> Option<Vec<ResolvedAnnotation>>;

    /// Whether this classifier's single instance is reachable as an object value. A plugin that
    /// names a classifier it does not declare must not infer this from its name or type arity:
    /// reading `INSTANCE` off an ordinary class is a link-time failure.
    fn classifier_is_object(&self, _classifier: TypeName) -> Option<bool> {
        None
    }

    /// The declaration shape of a classifier this compilation unit does not declare: what a plugin
    /// needs to name the members the classifier's own compilation generated for it. `None` when the
    /// provider does not know the classifier.
    fn classifier_declaration(&self, _classifier: TypeName) -> Option<ClassifierDeclarationFacts> {
        None
    }

    /// The entries of the enum `classifier`, in declaration order, each with the annotations its
    /// declaration states. `None` when the classifier is not an enum or the provider cannot state
    /// its entries' annotations.
    fn enum_entries(&self, _classifier: TypeName) -> Option<Vec<EnumEntryFacts>> {
        None
    }

    /// Exact singleton generated by the serialization plugin for `classifier`. Providers publish
    /// this only from a declaration/classifier record; consumers must not manufacture the plugin's
    /// nested-class spelling and probe it.
    fn generated_serializer_singleton(&self, _classifier: TypeName) -> Option<TypeName> {
        None
    }

    /// The serial elements of `classifier`, a `@Serializable` class whose serializer the
    /// serialization plugin generated, as a subclass compiled apart from it inherits them.
    fn serializable_class_elements(
        &self,
        _classifier: TypeName,
    ) -> Option<SerializableClassElements> {
        None
    }

    /// The provider-confirmed `serializer(KSerializer<...>...)` accessor on an exact companion.
    fn has_serialization_serializer_accessor(
        &self,
        _companion: TypeName,
        _type_parameters: usize,
    ) -> bool {
        false
    }

    /// Exact companion singleton that owns a generated serializer accessor, including a companion
    /// contributed by the classifier's frontend plugin rather than written in source.
    fn serialization_companion(&self, _classifier: TypeName) -> Option<(Box<str>, TypeName)> {
        None
    }

    /// The underlying type of this classifier when it is a `value class`, as declared — its sole
    /// property's type, carrying its own nullability. `None` for any other classifier, and for one
    /// the provider does not know.
    ///
    /// A plugin sees only the file it runs on, so a value class declared in a SIBLING file of the
    /// module, or on the classpath, is visible to it only through this answer.
    fn classifier_value_underlying(&self, _classifier: TypeName) -> Option<Ty> {
        None
    }

    /// The value class's declared underlying type over its own type parameters. A provider that
    /// answers [`Self::classifier_value_underlying`] for a declaration answers this for it too.
    fn classifier_value_declaration(&self, _classifier: TypeName) -> Option<DeclaredValueClass> {
        None
    }

    /// Source identity of the sole underlying property for a value class. This travels beside the
    /// underlying type so a representation backend never has to reopen metadata or inspect a
    /// classfile to recover it.
    fn classifier_value_property(&self, _classifier: TypeName) -> Option<String> {
        None
    }

    /// The role the classifier's declaration plays in type checks and casts, as its provider
    /// published it. `None` for an ordinary classifier and for one the provider does not know.
    fn classifier_role(&self, _classifier: TypeName) -> Option<ClassifierRole> {
        None
    }
}

/// A resolved annotation application, including its declaration-ordered element values and
/// semantic retention. This is a frontend decision; common lowering must not reopen source or a
/// symbol provider to reconstruct it.
#[derive(Clone, Debug, PartialEq)]
pub struct AppliedAnnotation {
    pub internal: TypeName,
    pub values: Vec<(String, AnnotationValue)>,
    pub facts: AnnotationSemanticFacts,
    pub written: Box<WrittenAnnotation>,
    pub retention: AnnotationRetention,
    /// The annotation's DECLARED `@Target` set (see [`AnnotationTargets`]).
    pub targets: AnnotationTargets,
    /// Selected destinations when this application belongs to a property declaration. Non-property
    /// applications have no property placement; an empty set is not an absent decision.
    pub property_sites: Option<PropertyAnnotationSites>,
}

impl AppliedAnnotation {
    /// The application as published with its declaration, written form included.
    pub fn resolved(&self) -> ResolvedAnnotation {
        ResolvedAnnotation {
            annotation: self.internal,
            arguments: self.values.clone(),
            facts: self.facts,
            written: Some(self.written.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TypeVariance {
    #[default]
    Invariant,
    In,
    Out,
}

#[derive(Clone, Debug, Default)]
pub struct TypeParameterView<B> {
    pub type_params: Vec<String>,
    pub type_param_bounds: B,
    pub type_param_variances: Vec<TypeVariance>,
}

#[derive(Clone, Debug, Default)]
pub struct TypeParameters<B>(TypeParameterView<B>);

impl<B> std::ops::Deref for TypeParameters<B> {
    type Target = TypeParameterView<B>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub trait TypeParameterBounds {
    fn valid_for(&self, names: &[String]) -> bool;
}

impl<T> TypeParameterBounds for Vec<Vec<T>> {
    fn valid_for(&self, names: &[String]) -> bool {
        self.len() == names.len()
    }
}

impl TypeParameterBounds for Vec<Ty> {
    fn valid_for(&self, names: &[String]) -> bool {
        self.len() == names.len()
    }
}

impl<T> TypeParameterBounds for Vec<(String, T)> {
    fn valid_for(&self, _names: &[String]) -> bool {
        true
    }
}

impl<B: TypeParameterBounds> TypeParameters<B> {
    pub fn new(
        type_params: Vec<String>,
        type_param_bounds: B,
        type_param_variances: Vec<TypeVariance>,
    ) -> Self {
        assert_eq!(type_params.len(), type_param_variances.len());
        assert!(type_param_bounds.valid_for(&type_params));
        Self(TypeParameterView {
            type_params,
            type_param_bounds,
            type_param_variances,
        })
    }

    pub fn type_params(&self) -> &Vec<String> {
        &self.0.type_params
    }

    pub fn type_param_bounds(&self) -> &B {
        &self.0.type_param_bounds
    }

    pub fn type_param_variances(&self) -> &Vec<TypeVariance> {
        &self.0.type_param_variances
    }

    pub fn replace(&mut self, names: Vec<String>, bounds: B, variances: Vec<TypeVariance>) {
        *self = Self::new(names, bounds, variances);
    }

    pub fn map_bounds(&mut self, map: impl FnOnce(&mut B))
    where
        B: Clone,
    {
        let mut bounds = self.0.type_param_bounds.clone();
        map(&mut bounds);
        self.replace(
            self.0.type_params.clone(),
            bounds,
            self.0.type_param_variances.clone(),
        );
    }
}

impl<B> TypeParameters<B>
where
    B: Default + TypeParameterBounds,
{
    pub fn invariant(type_params: Vec<String>, type_param_bounds: B) -> Self {
        let type_param_variances = vec![TypeVariance::Invariant; type_params.len()];
        Self::new(type_params, type_param_bounds, type_param_variances)
    }
}

impl Visibility {
    /// The kotlin-metadata `Flags.VISIBILITY` enum value → `Visibility`. Order:
    /// INTERNAL=0, PRIVATE=1, PROTECTED=2, PUBLIC=3, PRIVATE_TO_THIS=4, LOCAL=5. Unknown/`LOCAL`
    /// conservatively map to `Private` (never wrongly widens access).
    pub fn from_metadata(v: u64) -> Visibility {
        match v {
            0 => Visibility::Internal,
            2 => Visibility::Protected,
            3 => Visibility::Public,
            _ => Visibility::Private,
        }
    }

    /// The source visibility modifier keyword → `Visibility`; no/unknown modifier is `public`
    /// (Kotlin's default). `PRIVATE_TO_THIS` is not a source keyword.
    pub fn from_modifier(m: &str) -> Visibility {
        match m {
            "private" => Visibility::Private,
            "protected" => Visibility::Protected,
            "internal" => Visibility::Internal,
            _ => Visibility::Public,
        }
    }

    /// Coarse map from a legacy `is_public` bool, for synthetic/top-level callables that never carry a
    /// finer visibility (a top-level or extension can be `public`/`internal`/`private` but NEVER
    /// `protected`, so no protected information is lost here). `internal` top-levels still read back as
    /// `Private` until the finer decode reaches those arms — a deliberate interim under-approximation.
    pub fn from_public(is_public: bool) -> Visibility {
        if is_public {
            Visibility::Public
        } else {
            Visibility::Private
        }
    }

    /// Whether this is the `public` visibility — the exact predicate the pre-context resolver used
    /// (`is_public`). Kept so the current public-only filter is expressible verbatim while the
    /// context-aware `accessible(...)` gate is introduced separately.
    pub fn is_public(self) -> bool {
        self == Visibility::Public
    }

    /// Whether this is `private` — the source `is_private` bool the parser/AST previously carried.
    pub fn is_private(self) -> bool {
        self == Visibility::Private
    }

    /// Kotlin's `Visibility.isPublicAPI`: visible outside the module through inheritance or
    /// directly (`public`, `protected`).
    pub fn is_public_api(self) -> bool {
        matches!(self, Visibility::Public | Visibility::Protected)
    }
}

/// The metadata-declared reflection function interface. Callable-reference parameter/return shape is
/// retained independently as `Ty::Fun`; it is never reconstructed from a classifier spelling.
pub const KFUNCTION_INTERNAL: &str = "kotlin/reflect/KFunction";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibilities_compare_like_kotlinc() {
        use std::cmp::Ordering::{Equal, Greater, Less};
        use Visibility::{Internal, PackagePrivate, Private, Protected, Public};
        let order = [
            (Public, Public, Some(Equal)),
            (Public, Protected, Some(Greater)),
            (Public, Internal, Some(Greater)),
            (Public, Private, Some(Greater)),
            (Protected, Public, Some(Less)),
            (Internal, Public, Some(Less)),
            (Private, Public, Some(Less)),
            (Protected, Private, Some(Greater)),
            (Internal, Private, Some(Greater)),
            (Private, Protected, Some(Less)),
            (Private, Internal, Some(Less)),
            (Protected, Internal, None),
            (Internal, Protected, None),
            (Protected, Protected, Some(Equal)),
            (PackagePrivate, Public, None),
            (Public, PackagePrivate, None),
        ];
        for (first, second, expected) in order {
            assert_eq!(
                first.compare_permissiveness(second),
                expected,
                "{first:?} against {second:?}"
            );
        }
    }

    #[test]
    fn nullability_composes_with_a_mutability_interval() {
        let mutable = Ty::obj_args("kotlin/collections/MutableList", &[Ty::String]);
        let flexible = Ty::mutability_flexible(mutable);
        let nullable = Ty::nullable(flexible);

        assert!(nullable.is_nullable());
        assert_eq!(nullable.non_null_keeping_mutability(), flexible);
        assert_eq!(nullable.non_null(), mutable);
        assert_eq!(nullable.definitely_non_null(), flexible);
        assert_eq!(flexible.definitely_non_null(), flexible);
        assert_eq!(nullable.contributed_through_nullable_formal(), flexible);
        assert_eq!(flexible.contributed_through_nullable_formal(), flexible);
        assert_eq!(Ty::nullable(nullable), nullable);
        assert_eq!(Ty::mutability_flexible(nullable), flexible);
        assert_eq!(
            Ty::platform_nullable(nullable),
            Ty::platform_nullable(mutable)
        );
    }

    #[test]
    fn array_read_element_approximates_use_site_projections() {
        let platform_string = Ty::platform_nullable(Ty::String);
        assert_eq!(
            Ty::obj_args("kotlin/Array", &[Ty::out_projection(platform_string)]).array_read_elem(),
            Some(platform_string)
        );
        assert_eq!(
            Ty::obj_args("kotlin/Array", &[Ty::in_projection(Ty::String)]).array_read_elem(),
            Some(Ty::nullable(Ty::obj("kotlin/Any")))
        );
        assert_eq!(Ty::array(Ty::Int).array_read_elem(), Some(Ty::Int));
        assert_eq!(Ty::array(Ty::String).array_read_elem(), Some(Ty::String));
    }

    #[test]
    fn a_whole_array_for_a_vararg_is_read_through_its_element() {
        let string = Ty::String;
        let expected = Ty::spread_array(string);
        assert_eq!(Ty::array(string).vararg_whole_array_expectation(), expected);
        assert_eq!(expected.vararg_whole_array_expectation(), expected);
        // A primitive array keeps its declared type: it has no projected form.
        assert_eq!(
            Ty::obj("kotlin/IntArray").vararg_whole_array_expectation(),
            Ty::obj("kotlin/IntArray")
        );
    }

    #[test]
    fn boxed_array_operations_preserve_the_well_known_identity() {
        let list = Ty::obj_args("kotlin/collections/List", &[Ty::String]);
        let array = Ty::obj_args_name(wk::array(), &[list]);

        assert_eq!(array.array_elem(), Some(list));
        assert!(array.is_array());
        assert!(array.is_reference_array());
        assert_eq!(Ty::array(Ty::String).obj_internal(), Some(wk::array()));

        let erased = array.erased_recv();
        assert_eq!(erased.obj_internal(), Some(wk::array()));
        assert_eq!(
            erased.array_elem(),
            Some(Ty::obj("kotlin/collections/List"))
        );

        let generic = Ty::obj_args_name(wk::array(), &[Ty::ty_param("T", Ty::obj("kotlin/Any"))]);
        assert_eq!(
            generic.extension_recv_key().obj_internal(),
            Some(wk::array())
        );
        assert_eq!(
            array.erased_recv_candidates()[1],
            Ty::obj_args_name(wk::array(), &[Ty::obj("kotlin/Any")])
        );
    }

    #[test]
    fn type_name_tree_operations_preserve_identity_without_text_round_trip() {
        let names = crate::name_tree::NameTree::default();
        let int = type_name_from(&names, names.insert("kotlin/Int"));
        assert_eq!(int, Ty::Int.kotlin_class_internal().unwrap());

        let dotted = type_name("kotlin/collections/Map.Entry");
        let dollar = type_name("kotlin/collections/Map$Entry");
        assert_eq!(dotted, dollar);
        assert_eq!(
            existing_type_name("kotlin/collections/Map.Entry"),
            Some(dollar)
        );
        assert_eq!(
            type_name_from(&names, names.insert("kotlin/collections/Map.Entry")),
            dollar
        );
        let copied = insert_type_name_in(&names, dollar);
        assert_eq!(type_name_from(&names, copied), dollar);

        let nested = type_name_child(type_name("demo"), "Outer/Inner");
        assert!(nested.matches("demo/Outer/Inner"));
        assert!(nested
            .parent()
            .is_some_and(|parent| parent.matches("demo/Outer")));
    }

    #[test]
    fn exact_generated_package_child_wins_before_nested_spelling_decomposition() {
        let generated = type_name("GeneratedKt$box$1");
        assert_eq!(
            existing_type_name_child(TypeName::ROOT, "GeneratedKt$box$1"),
            Some(generated)
        );
    }

    #[test]
    fn builtin_aliases_are_the_ordinary_classifier_types() {
        assert_eq!(Ty::Int, Ty::obj("kotlin/Int"));
        assert_eq!(Ty::String, Ty::obj("kotlin/String"));
        assert_eq!(Ty::obj("kotlin/Int").canonical_semantic(), Ty::Int);
        assert_eq!(Ty::obj("kotlin/String").canonical_semantic(), Ty::String);
        assert_eq!(Ty::obj("kotlin/Unit").canonical_semantic(), Ty::Unit);
        assert_eq!(Ty::obj("kotlin/Nothing").canonical_semantic(), Ty::Nothing);
        assert_eq!(builtin_semantic(type_name("kotlin/UInt")), Some(Ty::UInt));
        assert_eq!(builtin_semantic(type_name("kotlin/Unit")), Some(Ty::Unit));
        assert_eq!(
            builtin_semantic(type_name("kotlin/Nothing")),
            Some(Ty::Nothing)
        );
        assert_eq!(builtin_semantic(type_name("sample/NotABuiltin")), None);
        assert_eq!(type_name("kotlin/Array"), wk::array());
        assert_eq!(builtin_semantic(wk::array()), None);
        let user = Ty::obj("sample/NotABuiltin");
        assert_eq!(user.canonical_semantic(), user);
    }

    #[test]
    fn nullable_any_upper_bound_is_still_the_erased_top_domain() {
        assert!(Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any"))).is_erased_top());
    }

    #[test]
    fn mixed_signed_integral_range_uses_long_counter() {
        assert_eq!(
            Ty::range_counter_type_for(Ty::Int, Ty::Long),
            Some(Ty::Long)
        );
        assert_eq!(
            Ty::range_counter_type_for(Ty::Short, Ty::Byte),
            Some(Ty::Int)
        );
        assert_eq!(Ty::range_counter_type_for(Ty::Int, Ty::UInt), None);
    }

    #[test]
    fn declaring_package_is_the_namespace_identity() {
        let nested = type_name("kotlin/collections/Map$Entry");
        let sibling = type_name("kotlin/collections/List");
        let other = type_name("java/util/Map$Entry");
        let root = type_name("RootClass");
        assert_eq!(nested.namespace(), sibling.namespace());
        assert_eq!(nested.namespace().render(), nested.package());
        assert!(sibling.package_matches(&nested.package()));
        assert_ne!(nested.namespace(), other.namespace());
        assert!(!other.package_matches(&nested.package()));
        assert_eq!(root.namespace(), TypeName::ROOT);
        assert_eq!(root.package(), "");
        assert!(TypeName::ROOT.matches(&root.package()));
    }

    #[test]
    fn textual_name_comparison_does_not_intern_a_miss() {
        let missing = "__type_name_comparison_must_not_intern__/Missing";
        assert_eq!(existing_type_name(missing), None);
        assert!(!type_name("kotlin/String").matches(missing));
        assert_eq!(existing_type_name(missing), None);
    }

    #[test]
    fn ty_param_carries_name_and_bound() {
        let t = Ty::ty_param("T", Ty::obj("kotlin/CharSequence"));
        assert!(t.is_ty_param());
        assert_eq!(t.ty_param_name(), Some("T"));
        assert_eq!(t.ty_param_bound(), Some(Ty::obj("kotlin/CharSequence")));
    }

    #[test]
    fn nested_type_parameter_occurrence_retains_its_semantic_bound() {
        let bound = Ty::ty_param("Outer", Ty::obj("example/Recursive"));
        let nested = Ty::obj_args("kotlin/collections/List", &[Ty::ty_param("T", bound)]);

        assert_eq!(nested.type_parameter_occurrence_bound("T"), Some(bound));
        assert_eq!(nested.type_parameter_occurrence_bound("Outer"), None);
    }

    #[test]
    fn ty_param_is_reference_follows_its_bound() {
        assert!(Ty::ty_param("T", Ty::obj("kotlin/Any")).is_reference());
        // A primitive-bounded `<T : Int>` is not a reference (it specializes to the primitive).
        assert!(!Ty::ty_param("T", Ty::Int).is_reference());
    }

    #[test]
    fn non_ty_param_reports_none() {
        assert!(!Ty::Int.is_ty_param());
        assert_eq!(Ty::Int.ty_param_name(), None);
        assert_eq!(Ty::Int.ty_param_bound(), None);
    }

    #[test]
    fn kotlin_class_internal_is_source_class_identity() {
        assert!(Ty::Int
            .kotlin_class_internal()
            .is_some_and(|n| n.matches("kotlin/Int")));
        assert!(Ty::String
            .kotlin_class_internal()
            .is_some_and(|n| n.matches("kotlin/String")));
        assert!(Ty::obj_args("demo/Box", &[Ty::Int])
            .kotlin_class_internal()
            .is_some_and(|n| n.matches("demo/Box")));
        assert!(Ty::nullable(Ty::UInt)
            .kotlin_class_internal()
            .is_some_and(|n| n.matches("kotlin/UInt")));
        assert_eq!(
            Ty::ty_param("T", Ty::obj("kotlin/CharSequence")).kotlin_class_internal(),
            Some(type_name("kotlin/CharSequence"))
        );
        assert_eq!(Ty::Null.kotlin_class_internal(), None);
    }

    #[test]
    fn erased_recv_folds_nullability_generics_and_type_params() {
        // Nullability: `String?` and `String` resolve the same extensions.
        assert_eq!(Ty::nullable(Ty::String).erased_recv(), Ty::String);
        // Generic arguments are dropped (instantiation-independent).
        assert_eq!(
            Ty::obj_args("kotlin/collections/List", &[Ty::Int]).erased_recv(),
            Ty::obj_args("kotlin/collections/List", &[Ty::String]).erased_recv()
        );
        assert_eq!(
            Ty::obj_args("kotlin/collections/List", &[Ty::Int]).erased_recv(),
            Ty::obj("kotlin/collections/List")
        );
        // A type parameter keys under its (also-erased) bound.
        assert_eq!(
            Ty::ty_param("T", Ty::obj_args("kotlin/collections/List", &[Ty::Int])).erased_recv(),
            Ty::obj("kotlin/collections/List")
        );
        // Array element generics erase too, but the array-ness is kept.
        assert_eq!(
            Ty::array(Ty::obj_args("kotlin/collections/List", &[Ty::Int])).erased_recv(),
            Ty::array(Ty::obj("kotlin/collections/List"))
        );
        // Reference vs primitive and signed vs unsigned stay distinct.
        assert_ne!(Ty::Int.erased_recv(), Ty::UInt.erased_recv());
        assert_eq!(Ty::Int.erased_recv(), Ty::Int);
        // A nullable scalar stays distinct without inventing a wrapper classifier in core.
        assert_ne!(Ty::nullable(Ty::Int).erased_recv(), Ty::Int.erased_recv());
        assert_eq!(Ty::nullable(Ty::Int).erased_recv(), Ty::nullable(Ty::Int));
        assert_eq!(Ty::nullable(Ty::UInt).erased_recv(), Ty::nullable(Ty::UInt));
        // A nullable reference shares the non-null key.
        assert_eq!(Ty::nullable(Ty::String).erased_recv(), Ty::String);
        // `null`/`Nothing`/error all key under `Any` (a `null` receiver reaches an `Any?` extension).
        assert_eq!(Ty::Null.erased_recv(), Ty::obj("kotlin/Any"));
        assert_eq!(Ty::Nothing.erased_recv(), Ty::obj("kotlin/Any"));
        assert_eq!(
            Ty::nullable(Ty::obj("kotlin/Any")).erased_recv(),
            Ty::obj("kotlin/Any")
        );
    }

    #[test]
    fn extension_receiver_key_retains_nullability_and_generic_identity() {
        assert_ne!(
            Ty::nullable(Ty::String).extension_recv_key(),
            Ty::String.extension_recv_key()
        );
        assert_eq!(
            Ty::obj_args("kotlin/collections/List", &[Ty::Int]).extension_recv_key(),
            Ty::obj_args("kotlin/collections/List", &[Ty::String]).extension_recv_key()
        );
        assert!(Ty::ty_param("T", Ty::obj("kotlin/Any"))
            .extension_recv_key()
            .is_ty_param());
        assert_eq!(
            Ty::ty_param("T", Ty::obj("kotlin/Any")).extension_recv_key(),
            Ty::ty_param("R", Ty::obj("kotlin/Any")).extension_recv_key()
        );
        let array_key = Ty::obj_args(
            "kotlin/Array",
            &[Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")))],
        )
        .extension_recv_key();
        assert!(array_key
            .type_args()
            .first()
            .is_some_and(|element| element.is_ty_param()));
    }

    #[test]
    fn nullable_wraps_inner_and_reports_nullable() {
        let t = Ty::nullable(Ty::Int);
        assert!(t.is_nullable());
        assert_eq!(t.non_null(), Ty::Int);
    }

    #[test]
    fn platform_nullability_has_flexible_source_shape_and_erased_identity() {
        let platform = Ty::platform_nullable(Ty::String);
        assert_eq!(platform.source_name(), "String!");
        let enhanced = Ty::enhanced_flexible(Ty::String);
        assert!(enhanced.is_platform_nullable());
        assert_eq!(enhanced.platform_lower_bound(), Ty::String);
        assert_eq!(enhanced.source_name(), "String");
        assert_eq!(
            Ty::fun(vec![enhanced], Ty::Unit).source_name(),
            "(String) -> Unit"
        );
        assert!(!platform.is_nullable());
        assert_eq!(platform.platform_lower_bound(), Ty::String);
        assert_eq!(
            platform.kotlin_class_internal(),
            Ty::String.kotlin_class_internal()
        );
        assert_eq!(Ty::nullable(platform), Ty::nullable(Ty::String));
    }

    #[test]
    fn contains_error_descends_through_semantic_type_shapes() {
        // Generic and function resolvers intentionally retain their outer type around an erroneous
        // nested reference. The shared predicate must see both without declaring resolved bottom or
        // scalar types erroneous.
        assert!(Ty::obj_args("demo/Box", &[Ty::Error]).contains_error());
        assert!(Ty::fun(vec![Ty::Error], Ty::String).contains_error());
        assert!(Ty::fun(vec![Ty::String], Ty::Error).contains_error());
        assert!(!Ty::obj_args("demo/Box", &[Ty::Nothing]).contains_error());
        assert!(!Ty::String.contains_error());
    }

    #[test]
    fn non_null_type_is_not_nullable() {
        assert!(!Ty::Int.is_nullable());
        assert_eq!(Ty::Int.non_null(), Ty::Int);
    }

    #[test]
    fn ordinary_dnn_compacts_the_bound_while_nullable_formal_inference_keeps_provenance() {
        let nullable_any = Ty::nullable(Ty::obj("kotlin/Any"));
        let caller = Ty::ty_param("T", nullable_any);
        let compact = Ty::ty_param("T", Ty::obj("kotlin/Any"));
        let provenance = Ty::intern(TyKind::DefinitelyNotNull(caller));

        assert_eq!(
            caller.definitely_non_null(),
            compact,
            "ordinary source and expression DNN paths retain the established compact identity"
        );
        assert_eq!(
            caller.contributed_through_nullable_formal(),
            provenance,
            "nullable-formal inference alone records the bound needed to reopen T?"
        );
        assert_eq!(Ty::nullable(provenance), Ty::nullable(caller));

        let non_null_caller = Ty::ty_param("U", Ty::obj("kotlin/Any"));
        assert_eq!(non_null_caller.definitely_non_null(), non_null_caller);
    }

    #[test]
    fn nullable_formal_contribution_keeps_a_non_null_bound_and_reopens_an_intersection() {
        let any = Ty::obj("kotlin/Any");
        let nullable_caller = Ty::ty_param("T", Ty::nullable(any));
        let non_null_caller = Ty::ty_param("T", any);
        let intersection = nullable_caller.contributed_through_nullable_formal();

        assert_eq!(
            intersection,
            Ty::intern(TyKind::DefinitelyNotNull(nullable_caller))
        );
        assert_eq!(Ty::nullable(intersection), Ty::nullable(nullable_caller));
        assert_eq!(
            non_null_caller.contributed_through_nullable_formal(),
            non_null_caller
        );
        assert_eq!(
            Ty::nullable(non_null_caller).non_null().ty_param_bound(),
            Some(any)
        );
    }

    #[test]
    fn semantic_canonicalization_preserves_definitely_non_null_provenance() {
        let caller = Ty::ty_param("caller:T", Ty::nullable(Ty::obj("kotlin/Any")));
        let intersection = Ty::intern(TyKind::DefinitelyNotNull(caller));

        let canonical = intersection.canonical_semantic();

        assert_eq!(canonical, intersection);
        assert_eq!(Ty::nullable(canonical), Ty::nullable(caller));
        assert_eq!(
            Ty::nullable(canonical).non_null().ty_param_bound(),
            Some(Ty::nullable(Ty::obj("kotlin/Any")))
        );
    }

    #[test]
    fn substitution_preserves_definitely_non_null_type_parameter_occurrence() {
        let declared = Ty::ty_param("T", Ty::obj("kotlin/Any"));
        let argument = Ty::nullable(Ty::ty_param("F", Ty::obj("kotlin/Any")));
        let bindings = crate::fx_hash::HashMap::from_iter([("T".to_string(), argument)]);

        assert_eq!(
            ty_subst(declared, &bindings),
            Ty::ty_param("F", Ty::obj("kotlin/Any"))
        );
    }

    #[test]
    fn nullable_is_idempotent_no_double_wrap() {
        // Kotlin has no `T??`: wrapping an already-nullable type is a no-op.
        let once = Ty::nullable(Ty::obj("demo/Point"));
        assert_eq!(Ty::nullable(once), once);
    }

    #[test]
    fn nullable_primitive_is_a_reference_so_null_is_valid() {
        // `Int?` boxes — it accepts `null`, unlike the unboxed `Int`.
        assert!(!Ty::Int.is_reference());
        assert!(Ty::nullable(Ty::Int).is_reference());
    }

    #[test]
    fn nullable_idempotent_over_a_primitive() {
        let once = Ty::nullable(Ty::Int);
        assert_eq!(Ty::nullable(once), once);
    }

    #[test]
    fn nullable_of_null_or_error_collapses() {
        // `Null?`/`Error?` are degenerate — wrapping them is meaningless.
        assert_eq!(Ty::nullable(Ty::Null), Ty::Null);
        assert_eq!(Ty::nullable(Ty::Error), Ty::Error);
    }

    #[test]
    fn nullable_of_nothing_is_a_real_distinct_type() {
        // Kotlin's `Nothing?` is the type of the `null` literal — a real nullable type, kept.
        assert!(Ty::nullable(Ty::Nothing).is_nullable());
        assert_eq!(Ty::nullable(Ty::Nothing).non_null(), Ty::Nothing);
    }

    #[test]
    fn nullable_primitive_recovers_the_unboxed_primitive() {
        assert_eq!(Ty::nullable(Ty::Int).nullable_primitive(), Some(Ty::Int));
        // Not a nullable primitive → None.
        assert_eq!(Ty::Int.nullable_primitive(), None);
        assert_eq!(Ty::nullable(Ty::String).nullable_primitive(), None);
        assert_eq!(Ty::obj("demo/Point").nullable_primitive(), None);
    }

    #[test]
    fn nullable_boxed_is_the_supported_nullable_form_of_a_primitive() {
        assert_eq!(Ty::Int.nullable_boxed(), Some(Ty::nullable(Ty::Int)));
        assert_eq!(Ty::Char.nullable_boxed(), Some(Ty::nullable(Ty::Char)));
        // Unsigned boxes to its inline-class wrapper (`UInt?` → boxed `kotlin/UInt`).
        assert_eq!(Ty::UInt.nullable_boxed(), Some(Ty::nullable(Ty::UInt)));
        assert_eq!(Ty::ULong.nullable_boxed(), Some(Ty::nullable(Ty::ULong)));
        // Already a reference → not a primitive to box.
        assert_eq!(Ty::String.nullable_boxed(), None);
    }

    #[test]
    fn nullable_non_ref_keeps_source_forms() {
        assert_eq!(Ty::Unit.nullable_non_ref(), Some(Ty::nullable(Ty::Unit)));
        assert_eq!(
            Ty::Nothing.nullable_non_ref(),
            Some(Ty::nullable(Ty::Nothing))
        );
        assert_eq!(Ty::Int.nullable_non_ref(), Some(Ty::nullable(Ty::Int)));
        assert_eq!(Ty::String.nullable_non_ref(), None);
    }

    #[test]
    fn source_name_renders_simple_generic_nullable_types() {
        let ty = Ty::nullable(Ty::obj_args(
            "demo/Outer$Holder",
            &[
                Ty::String,
                Ty::obj_args("kotlin/collections/List", &[Ty::Int]),
            ],
        ));
        assert_eq!(ty.source_name(), "Outer.Holder<String, List<Int>>?");
    }

    #[test]
    fn diagnostic_source_names_qualify_colliding_classifiers() {
        let actual = Ty::nullable(Ty::obj("right/Box"));
        let expected = Ty::obj("left/Box");
        let context = [actual, expected];

        assert_eq!(
            actual.source_name_with_type_parameter_in(&context, &|name: &str| {
                type_parameter_source_name(name).to_string()
            }),
            "right.Box?"
        );
        assert_eq!(
            expected.source_name_with_type_parameter_in(&context, &|name: &str| {
                type_parameter_source_name(name).to_string()
            }),
            "left.Box"
        );
    }
}
