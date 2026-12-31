//! Java's nullability at the classfile provider boundary.
//!
//! A Java type with no nullability qualifier is flexible (`T!`); `@NotNull`/`@Nullable` fix it.
//! A Java result additionally records how kotlinc's signature enhancement may treat it
//! ([`ResultEnhancement`]).

use super::super::classreader::{FormalBoundQualifier, TypeArgumentQualifier, TypePathStep};
use super::super::JavaNullability;
use super::java_nullness_scope::JavaNullnessScope;
use crate::libraries::ResultEnhancement;
use crate::types::{Ty, TyKind, TypeName};

/// Normalize a Java field type. An enum constant (`ACC_ENUM`) is not-null: kotlinc reports
/// `Enum.ENTRY == null` as always false and emits no platform guard. Every other unqualified Java
/// reference field stays flexible, including a static field whose type is an enum but which is not
/// an enum constant.
pub(super) fn java_field_type(
    ty: Ty,
    access: u16,
    annotated: Option<JavaNullability>,
    qualifiers: &[TypeArgumentQualifier],
    scope: JavaNullnessScope,
) -> Ty {
    let nullability = if access & super::super::classreader::ACC_ENUM != 0 {
        Some(JavaNullability::NotNull)
    } else {
        annotated
    };
    // A `@NullMarked` container makes the field's own type not-null, but kotlinc leaves the types
    // written inside it flexible.
    if scope == JavaNullnessScope::Marked && !ty.is_ty_param() {
        let nullability = nullability.or(Some(JavaNullability::NotNull));
        return java_qualified_type(ty, nullability, qualifiers, JavaNullnessScope::Unmarked);
    }
    java_qualified_type(ty, nullability, qualifiers, scope)
}

pub(super) fn java_type_nullability(ty: Ty, nullability: Option<JavaNullability>) -> Ty {
    java_qualified_type(ty, nullability, &[], JavaNullnessScope::Unmarked)
}

impl super::JvmLibraries {
    /// A descriptor names a generic classifier bare whether or not the source applied it.
    /// Only a method without a generic signature wrote it raw.
    pub(super) fn qualify_java_descriptor(
        &self,
        params: &mut [Ty],
        ret: &mut Ty,
        method: &super::super::classreader::MethodSig,
        scope: JavaNullnessScope,
    ) {
        let qualify = |ty, nullability, qualifiers: &[TypeArgumentQualifier], result: bool| {
            let qualified = if result {
                java_qualified_result
            } else {
                java_qualified_type
            };
            let ty = qualified(
                super::return_types::java_collection_return_lower_bound(ty),
                nullability,
                qualifiers,
                scope,
            );
            if method.signature.is_none() {
                self.java_raw_occurrences(ty)
            } else {
                ty
            }
        };
        let qualifiers = &method.type_argument_nullability;
        for (index, parameter) in params.iter_mut().enumerate() {
            *parameter = qualify(
                *parameter,
                method.parameter_nullability.get(index).copied().flatten(),
                qualifiers.parameters.get(index).map_or(&[], Vec::as_slice),
                false,
            );
        }
        *ret = qualify(*ret, method.return_nullability, &qualifiers.result, true);
    }
}

/// A Java member's result type. kotlinc keeps an unannotated bare type variable result flexible
/// (`T!`) in a null-marked scope, so a platform value check still guards it at the call, where
/// every other unannotated null-marked reference result is rigid.
pub(super) fn java_qualified_result(
    ty: Ty,
    nullability: Option<JavaNullability>,
    qualifiers: &[TypeArgumentQualifier],
    scope: JavaNullnessScope,
) -> Ty {
    let bare_variable =
        scope == JavaNullnessScope::Marked && nullability.is_none() && ty.non_null().is_ty_param();
    let qualified = java_qualified_type(ty, nullability, qualifiers, scope);
    if bare_variable {
        apply_java_nullability(qualified, None)
    } else {
        qualified
    }
}

/// A Java member type with the nullability `TYPE_USE` annotations state on it
/// (`nullability`, the outermost classifier) and on the types written inside it (`qualifiers`):
/// `Pair<@Nullable T, @NotNull String>` is `Pair<T?, String>`, where the unqualified
/// `Pair<T, String>` is `Pair<T!, String!>`.
pub(super) fn java_qualified_type(
    ty: Ty,
    nullability: Option<JavaNullability>,
    qualifiers: &[TypeArgumentQualifier],
    scope: JavaNullnessScope,
) -> Ty {
    if !ty.is_reference() {
        return ty;
    }
    // With no type-use qualifier, Java's flexibility applies recursively: `String[]` exposes
    // `Array<String!>!`, and `List<String>` exposes `List<String!>!`. Qualifying only the outer
    // classifier incorrectly rejects `null` as an expanded Java `String...` element.
    let ty = match ty.non_null().kind() {
        TyKind::Obj(name, arguments) if !arguments.is_empty() => {
            let mut arguments = arguments
                .iter()
                .map(|argument| java_type_argument_nullability(*argument, scope))
                .collect::<Vec<_>>();
            for qualifier in qualifiers {
                qualify_written_type(&mut arguments, &qualifier.path, qualifier.nullability);
            }
            // Retain the invariant lower bound of Java's flexible array projection. Common type
            // semantics derives `Array<out T>` as the upper bound of the surrounding platform type.
            Ty::obj_args_name(name, &arguments)
        }
        TyKind::Fun(signature) => signature.with_components(
            signature
                .params
                .iter()
                .map(|parameter| java_type_argument_nullability(*parameter, scope))
                .collect(),
            java_type_argument_nullability(signature.ret, scope),
        ),
        // A Java type variable's bound is a Java type, so it admits null (`E`'s implicit bound is
        // `Any!`). As a whole member type (`E get(int)`) the variable is flexible through the
        // platform wrapper below alone; its own bound is the upper face of that Java bound (`Any?`)
        // and does not repeat the wrapper's flexibility, which a bare variable's bound records
        // only where it is an argument (`List<E>`). The parse leaves a placeholder `Any` here, and
        // read as the bound of `E & Any` it made `ArrayList<V?>.get` substitute the non-null `V`.
        TyKind::TyParam(name, bound) if scope == JavaNullnessScope::Unmarked => {
            Ty::ty_param(name.as_str(), Ty::nullable(bound.non_null()))
        }
        _ => ty,
    };
    // Java wrapper classes are Kotlin primitive types with Java's flexible/nullability qualifier.
    // Keep the physical wrapper in the JVM descriptor; the semantic signature must be `Int!`, not
    // `java.lang.Integer!`, so core type checking needs no representation-specific compatibility rule.
    let ty = ty
        .non_null()
        .obj_internal()
        .and_then(super::super::jvm_class_map::wrapper_to_kotlin_prim_name)
        .map(super::super::classpath::kotlin_name_to_ty)
        .unwrap_or(ty);
    let nullability = nullability.or_else(|| {
        (scope == JavaNullnessScope::Marked && !ty.is_ty_param())
            .then_some(JavaNullability::NotNull)
    });
    if scope == JavaNullnessScope::Marked && nullability.is_none() {
        return ty;
    }
    apply_java_nullability(ty, nullability)
}

/// Qualify one class or method formal bound before hydrating references to it.
pub(super) fn qualify_formal_bound(
    ty: Ty,
    formal: usize,
    bound: usize,
    qualifiers: &[FormalBoundQualifier],
    scope: JavaNullnessScope,
) -> Ty {
    if qualifiers.is_empty() {
        return java_qualified_type(ty, None, &[], scope);
    }
    let mut outer = None;
    let mut inner = Vec::new();
    for qualifier in qualifiers {
        if usize::from(qualifier.formal) == formal && usize::from(qualifier.bound) == bound {
            if qualifier.qualifier.path.is_empty() {
                outer = Some(qualifier.qualifier.nullability);
            } else {
                inner.push(qualifier.qualifier.clone());
            }
        }
    }
    java_qualified_type(ty, outer, &inner, scope)
}

/// Fix `ty`'s nullability as a Java qualifier states it, keeping the mutability interval of a Java
/// collection.
fn apply_java_nullability(ty: Ty, nullability: Option<JavaNullability>) -> Ty {
    match nullability {
        // `@NotNull T` is `T & Any`: a nullable argument substituted for `T` stays non-null. A
        // collection keeps the mutability its Java type leaves open: `@NotNull List<T>` is
        // `(Mutable)List<T!>`, not `MutableList<T!>`. A reference array keeps that same non-null
        // interval: the invariant `Array<T>` stays the lower bound, and common type semantics
        // reads `Array<out T>` as its upper bound, so `Array<out String>` overrides
        // `String @NotNull []`.
        Some(JavaNullability::NotNull) => {
            let ty = ty.definitely_non_null();
            if java_type_keeps_flexible_upper_bound(ty) {
                Ty::mutability_flexible(ty)
            } else {
                ty
            }
        }
        // `@Nullable Iterable<T>` is `(Mutable)Iterable<T!>?`: the qualifier fixes nullability only,
        // so the collection keeps the mutability its Java type leaves open.
        Some(JavaNullability::Nullable) => {
            let ty = ty.non_null();
            if super::super::jvm_class_map::platform_flexible_upper_bound(ty) != ty {
                Ty::nullable(Ty::mutability_flexible(ty))
            } else {
                Ty::nullable(ty)
            }
        }
        None => Ty::platform_nullable(ty),
    }
}

/// Whether `@NotNull` still leaves a non-null flexible interval. A mapped collection keeps
/// `(Mutable)X..X`. A reference array keeps `Array<T>..Array<out T>`: this provider retains the
/// invariant lower bound, and common type semantics reads the covariant upper bound.
fn java_type_keeps_flexible_upper_bound(ty: Ty) -> bool {
    super::super::jvm_class_map::platform_flexible_upper_bound(ty) != ty || ty.is_reference_array()
}

/// Fix the nullability of the written type `path` addresses below a classifier whose arguments are
/// `arguments`. A path that leaves the written types (a missing argument, a type that is no
/// classifier application) qualifies nothing.
fn qualify_written_type(arguments: &mut [Ty], path: &[TypePathStep], nullability: JavaNullability) {
    let Some((TypePathStep::Argument(index), rest)) = path.split_first() else {
        return;
    };
    if let Some(slot) = arguments.get_mut(usize::from(*index)) {
        *slot = qualify_argument(*slot, rest, nullability);
    }
}

fn qualify_argument(ty: Ty, path: &[TypePathStep], nullability: JavaNullability) -> Ty {
    let Some((step, rest)) = path.split_first() else {
        return apply_java_nullability(ty.non_null(), Some(nullability));
    };
    match (step, ty.kind()) {
        (TypePathStep::WildcardBound, TyKind::OutProjection(bound)) => {
            Ty::out_projection(qualify_argument(bound, rest, nullability))
        }
        (TypePathStep::WildcardBound, TyKind::InProjection(bound)) => {
            Ty::in_projection(qualify_argument(bound, rest, nullability))
        }
        (TypePathStep::Argument(_), _) => match ty.non_null_keeping_mutability().kind() {
            TyKind::Obj(name, arguments) => {
                let mut arguments = arguments.to_vec();
                qualify_written_type(&mut arguments, path, nullability);
                ty.rewrap_nullability(Ty::obj_args_name(name, &arguments))
            }
            _ => ty,
        },
        _ => ty,
    }
}

/// Apply Java's unqualified flexibility inside a generic argument without discarding its semantic
/// wrapper. A declaration variable keeps its stable symbolic identity while its bound records the
/// Java declaration's flexibility. Selected-call publication owns the occurrence-level `T!` fact;
/// putting that wrapper into the shared semantic type would leak a Java provider detail through
/// Kotlin collection supertypes and source-declared generic operations. Use-site variance stays a
/// projection whose interior is flexible.
fn java_type_argument_nullability(ty: Ty, scope: JavaNullnessScope) -> Ty {
    match ty.kind() {
        TyKind::TyParam(_, _) if scope == JavaNullnessScope::Marked => ty,
        TyKind::TyParam(name, bound) => {
            Ty::ty_param(name.as_str(), java_type_nullability(bound, None))
        }
        TyKind::InProjection(inner) => {
            Ty::in_projection(java_type_argument_nullability(inner, scope))
        }
        TyKind::OutProjection(inner) => {
            Ty::out_projection(java_type_argument_nullability(inner, scope))
        }
        // A star's bound is the signature parser's placeholder, not a Java type use. Declaration
        // bounds replace the placeholder when the application meets its classifier; wrapping it in
        // platform nullability first hides it from that step and a F-bounded `SELF` collapses to
        // `Any!` (AssertJ's `AbstractThrowableAssert<?, ? extends Throwable>`).
        TyKind::StarProjection(_) => ty,
        _ => java_qualified_type(ty, None, &[], scope),
    }
}

/// A class's direct supertype templates with the nullability its declaration states for their
/// arguments. A JAVA class's supertype arguments carry Java's flexible nullability, exactly as its
/// member signatures do: `class Document implements Map<String, Object>` exposes
/// `MutableMap<String!, Any!>`, so `doc["k"] = null` is legal, and `class Sub<T> extends J<T>`
/// writes the flexible `J<T!>`, whose occurrence keeps its platform bound for substitution to read.
/// A pure implementation's rigid `purely_implemented` supertype replaces the Java edge to the same
/// collection interface. A Kotlin class states its own nullability in `@Metadata` and keeps it, and
/// a mapped Kotlin builtin (`MutableList` over `java.util.List`) is a Kotlin declaration in
/// Kotlin's scope, whose edges name its own type variables rigidly.
pub(super) fn supertype_template_nullability(
    templates: Vec<Ty>,
    purely_implemented: &[Ty],
    is_mapped_builtin: bool,
    class: &super::super::classreader::ClassInfo,
    scope: JavaNullnessScope,
) -> Vec<Ty> {
    if is_mapped_builtin {
        return templates
            .into_iter()
            .map(rigid_type_variable_arguments)
            .collect();
    }
    if class.meta.is_present() {
        return templates;
    }
    let collection = |ty: Ty| {
        ty.obj_internal()
            .and_then(crate::jvm::jvm_class_map::mapped_collection)
            .map(|mapped| mapped.kind)
    };
    // A rigid pure supertype replaces the Java edge to the same interface: the same mapped
    // collection, or the same class for one that is not mapped.
    let replaced_by_pure = |template: Ty| {
        purely_implemented
            .iter()
            .any(|pure| match collection(*pure) {
                Some(kind) => collection(template) == Some(kind),
                None => template.obj_internal() == pure.obj_internal(),
            })
    };
    templates
        .into_iter()
        .enumerate()
        .filter(|&(_, template)| !replaced_by_pure(template))
        .map(|(index, template)| match template.kind() {
            TyKind::Obj(name, arguments) if !arguments.is_empty() => {
                let mut arguments = arguments
                    .iter()
                    .map(|argument| java_type_argument_nullability(*argument, scope))
                    .collect::<Vec<_>>();
                let target = if index == 0 {
                    u16::MAX
                } else {
                    (index - 1) as u16
                };
                for (supertype, qualifier) in class.supertype_argument_nullability() {
                    if *supertype == target {
                        qualify_written_type(
                            &mut arguments,
                            &qualifier.path,
                            qualifier.nullability,
                        );
                    }
                }
                Ty::obj_args_name(name, &arguments)
            }
            _ => template,
        })
        .chain(purely_implemented.iter().copied())
        .collect()
}

/// A supertype template whose type-variable arguments are rigid: each reads its declared Java bound
/// as the nullable upper end of that flexible bound (`E: Any!` becomes `E: Any?`), so substitution
/// reads the applied argument exactly as written, a flexible `String!` included.
fn rigid_type_variable_arguments(template: Ty) -> Ty {
    let TyKind::Obj(name, arguments) = template.kind() else {
        return template;
    };
    if arguments.is_empty() {
        return template;
    }
    let arguments = arguments
        .iter()
        .map(|argument| match argument.kind() {
            TyKind::TyParam(variable, bound) => Ty::ty_param(
                variable.as_str(),
                Ty::nullable(bound.platform_lower_bound()),
            ),
            _ => *argument,
        })
        .collect::<Vec<_>>();
    Ty::obj_args_name(name, &arguments)
}

/// Java reference parameters are flexible unless `@NotNull` or a predefined enhancement fixes
/// them. The enhancement is the row for the physical class file, which is the owner the table
/// names even when the published classifier is the mapped Kotlin face.
pub(super) fn java_platform_nullable_parameters(
    parameters: &[Ty],
    method: &super::super::classreader::MethodSig,
    enclosing_prefix: usize,
    jvm_owner: TypeName,
    scope: JavaNullnessScope,
) -> Vec<bool> {
    parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let annotated = method
                .parameter_nullability
                .get(index + enclosing_prefix)
                .copied()
                .flatten();
            parameter.is_reference()
                && annotated != Some(JavaNullability::NotNull)
                && (scope != JavaNullnessScope::Marked || annotated.is_some())
                && !crate::jvm::mapped_builtin_declarations::classpath_jdk_parameter_rejects_null(
                    jvm_owner,
                    &method.name,
                    &method.descriptor,
                    index,
                )
        })
        .collect()
}

/// The enhancement a Java method's result starts from, before any overridden declaration is known.
///
/// `@NotNull` enhances it outright. A method of a JDK class that realizes a mapped Kotlin builtin
/// (`java.lang.Throwable` for `kotlin.Throwable`) is not a Java declaration in Kotlin's scope:
/// kotlinc's `JvmMappedScope` shows the builtin declaration it overrides instead, so an override
/// gives it that declaration's result without marking it enhanced.
/// The classes a Java call's nullability is read from.
#[derive(Clone, Copy)]
pub(super) struct CallOwners {
    /// The class that declares the method.
    pub(super) declaring: TypeName,
    /// The class whose predefined enhancement row applies: the declaring class, or the JDK
    /// declaration it overrides.
    pub(super) enhancement: TypeName,
}

impl CallOwners {
    /// kotlinc enhances a Java override with the predefined row of the declaration it overrides
    /// (`ConcurrentHashMap.computeIfAbsent` reads `Map.computeIfAbsent`). `classes` is the class
    /// whose member table is read and the class that declares the call.
    pub(super) fn resolve(
        classpath: &super::super::classpath::Classpath,
        (class, declaring): (TypeName, TypeName),
        method: &super::super::classreader::MethodSig,
        java_semantics: bool,
    ) -> Self {
        let enhancement = if java_semantics && !method.is_static() {
            super::super::mapped_builtin_declarations::enhancement_owner(
                class,
                &method.name,
                &method.descriptor,
                |class, owner| {
                    super::classifier_facts::class_implements_name(classpath, class, owner)
                },
            )
        } else {
            class
        };
        Self {
            declaring,
            enhancement,
        }
    }
}

/// Publish the nullability of a Java call's parameters and result. Keep declared parameter
/// qualifiers separate from the predefined enhancements used to shape Kotlin forwarders.
pub(super) fn publish_call(
    member: &mut crate::libraries::LibraryMember,
    platform_nullable_params: Vec<bool>,
    owners: CallOwners,
    method: &super::super::classreader::MethodSig,
    scope: JavaNullnessScope,
    enclosing_prefix: usize,
    physical_params: &[Ty],
) {
    let CallOwners {
        declaring: owner,
        enhancement: enhancement_owner,
    } = owners;
    let annotations = method.parameter_nullability_after(enclosing_prefix);
    if scope == JavaNullnessScope::Marked || annotations.contains(&Some(JavaNullability::NotNull)) {
        let declared_params = member
            .generic_sig
            .as_ref()
            .map(|signature| signature.params.as_slice())
            .filter(|params| params.len() == member.params.len())
            .unwrap_or(&member.params);
        member.call_sig.java_declared_nonnull_params = declared_params
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                let is_reference = physical_params
                    .get(index + enclosing_prefix)
                    .is_some_and(|physical| physical.is_reference());
                let enhanced = match annotations.get(index).copied().flatten() {
                    Some(nullability) => nullability == JavaNullability::NotNull,
                    None => scope == JavaNullnessScope::Marked && !parameter.is_ty_param(),
                };
                is_reference && enhanced
            })
            .collect();
    }
    if scope == JavaNullnessScope::Marked {
        let declared_params = member
            .generic_sig
            .as_ref()
            .map(|signature| signature.params.as_slice())
            .filter(|params| params.len() == member.params.len())
            .unwrap_or(&member.params);
        member.call_sig.java_marked_type_variable_params = declared_params
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                parameter.is_ty_param()
                    && annotations.get(index).copied().flatten().is_none()
                    && physical_params
                        .get(index + enclosing_prefix)
                        .is_some_and(|physical| physical.is_reference())
            })
            .collect();
    }
    member.call_sig.java_warning_nonnull_params = (0..member.params.len())
        .map(|index| {
            physical_params
                .get(index + enclosing_prefix)
                .is_some_and(|physical| physical.is_reference())
                && method
                    .parameter_warns_on_null_after(enclosing_prefix)
                    .get(index)
                    == Some(&true)
        })
        .collect::<Vec<_>>()
        .into();
    let enhanced = (0..platform_nullable_params.len())
        .map(|index| {
            crate::jvm::mapped_builtin_declarations::classpath_jdk_parameter_rejects_null(
                enhancement_owner,
                &method.name,
                &method.descriptor,
                index,
            )
        })
        .collect::<Vec<_>>();
    member.call_sig.platform_nullable_params = platform_nullable_params.into();
    member.call_sig.enhanced_params = enhanced.into();
    let declared_result = member
        .generic_sig
        .as_ref()
        .map_or(member.ret, |sig| sig.ret);
    member.call_sig.result_enhancement =
        java_result_enhancement(owner, enhancement_owner, method, scope, declared_result);
    if scope == JavaNullnessScope::Marked {
        if let Some(signature) = &member.generic_sig {
            member.enhanced_result.marks = marked_result(signature.ret).declared();
        }
    }
    member.enhanced_result.marks = std::mem::take(&mut member.enhanced_result.marks)
        .with_use_warning(method.return_warns_nullable);
}

/// Keep the indexed enhancement on nested Java result types so that a later member selection
/// can substitute a marked argument. The declaration's outer guard is published separately.
fn marked_result(ty: Ty) -> crate::libraries::TypeEnhancement {
    use crate::libraries::TypeEnhancement;
    match ty.kind() {
        TyKind::Nullable(inner) | TyKind::PlatformNullable(inner) => {
            marked_result(inner).declared()
        }
        TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner) => marked_result(inner),
        TyKind::Obj(_, arguments) => {
            TypeEnhancement::new(true, arguments.iter().copied().map(marked_result).collect())
        }
        TyKind::Fun(signature) => TypeEnhancement::new(
            true,
            signature
                .params
                .iter()
                .copied()
                .chain([signature.ret])
                .map(marked_result)
                .collect(),
        ),
        TyKind::StarProjection(_) => TypeEnhancement::NONE,
        _ => TypeEnhancement::new(true, Vec::new()),
    }
}

/// A marked type variable whose bound admits `null` (`T extends @Nullable Object`) leaves its
/// result as nullable as the argument chosen for it; one with a not-null bound is not-null.
fn declares_nullable_type_variable(declared_result: Ty) -> bool {
    let declared = declared_result.non_null();
    declared.is_ty_param() && declared.upper_bound_admits_null()
}

/// A marked scope makes an unannotated result not-null, except for a type variable whose bound
/// admits null: its value takes the nullability of the substitution. A variable with a non-null
/// bound (`<V> V` in a marked scope is `V : Any`) never holds null.
fn declared_result_is_not_null_in_marked_scope(declared_result: Ty) -> bool {
    match declared_result.non_null().kind() {
        TyKind::TyParam(_, bound) => {
            !bound.is_nullable() && !matches!(bound.kind(), TyKind::PlatformNullable(_))
        }
        _ => true,
    }
}

fn java_result_enhancement(
    owner: TypeName,
    enhancement_owner: TypeName,
    method: &super::super::classreader::MethodSig,
    scope: JavaNullnessScope,
    declared_result: Ty,
) -> ResultEnhancement {
    if method.return_nullability == Some(JavaNullability::NotNull)
        || (method.return_nullability.is_none()
            && scope == JavaNullnessScope::Marked
            && !declares_nullable_type_variable(declared_result)
            && declared_result_is_not_null_in_marked_scope(declared_result)
            && super::super::physical_type::method_return_slot(&method.descriptor).reference)
        || crate::jvm::mapped_builtin_declarations::classpath_jdk_result_is_not_null(
            enhancement_owner,
            &method.name,
            &method.descriptor,
        )
    {
        ResultEnhancement::NotNull
    } else if super::super::jvm_class_map::maps_to_distinct_jvm_internal(owner) {
        ResultEnhancement::MappedRealization
    } else {
        ResultEnhancement::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_java_type_variable_member_type_is_flexible_with_a_bound_that_admits_null() {
        let any = Ty::obj("kotlin/Any");
        let number = Ty::obj("kotlin/Number");

        assert_eq!(
            java_type_nullability(Ty::ty_param("E", any), None),
            Ty::platform_nullable(Ty::ty_param("E", Ty::nullable(any)))
        );
        assert_eq!(
            java_type_nullability(Ty::ty_param("T", Ty::platform_nullable(number)), None),
            Ty::platform_nullable(Ty::ty_param("T", Ty::nullable(number)))
        );
        assert_eq!(
            java_type_nullability(Ty::ty_param("E", any), Some(JavaNullability::Nullable)),
            Ty::nullable(Ty::ty_param("E", Ty::nullable(any)))
        );
        assert_eq!(
            java_type_nullability(Ty::ty_param("E", any), Some(JavaNullability::NotNull)),
            Ty::ty_param("E", any),
            "`@NotNull E` stays `E & Any`"
        );
    }

    #[test]
    fn not_null_reference_array_keeps_covariant_upper_bound() {
        let base = Ty::obj("fixtures/Base");
        assert_eq!(
            java_type_nullability(Ty::array(base), Some(JavaNullability::NotNull)),
            Ty::mutability_flexible(Ty::obj_args("kotlin/Array", &[Ty::platform_nullable(base)],)),
        );
        assert_eq!(
            java_type_nullability(Ty::obj("kotlin/IntArray"), Some(JavaNullability::NotNull)),
            Ty::obj("kotlin/IntArray"),
        );
    }

    #[test]
    fn an_unqualified_java_type_variable_keeps_identity_and_a_flexible_bound() {
        let variable = Ty::ty_param("T", Ty::obj("java/lang/Object"));

        assert_eq!(
            java_type_argument_nullability(variable, JavaNullnessScope::Unmarked),
            Ty::ty_param("T", Ty::platform_nullable(Ty::obj("java/lang/Object")),)
        );
    }
}
