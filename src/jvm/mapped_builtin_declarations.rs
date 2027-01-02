//! Federation of Kotlin builtins declarations with their mapped JVM realizations.
//!
//! A mapped classifier such as `kotlin.Throwable` has two provider inputs: Kotlin builtins metadata
//! describes its source declaration, while the JDK class describes the method that realizes it. Core
//! resolution must receive one ordinary declaration containing both views.

use crate::libraries::LibraryMember;
use crate::types::{type_name, Ty, TypeName};

mod predefined_enhancements;

pub use predefined_enhancements::{
    classpath_jdk_parameter_rejects_null, classpath_jdk_result_is_not_null,
    enhance_classpath_jdk_signature, enhance_jdk_signature, enhancement_owner,
};

const SPECIAL_REALIZATIONS_2_4: &str =
    include_str!("mapped_builtin_declarations/special_realizations_2_4.tsv");

/// Declaration kind is part of a mapped member's identity. A zero-argument function and a property
/// getter can share a descriptor without occupying the same Kotlin namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MappedBuiltinMemberKind {
    Property,
    Function,
}

/// The neutral result required by one exact Kotlin collection declaration when a JVM-erased
/// argument is not an instance of the declaration's substituted parameter type. This is target
/// ABI policy, not source lookup: callers first bind a decoded `.kotlin_builtins` declaration and
/// then ask for the policy by its full declaration identity and erased signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectionBridgeFailure {
    False,
    Null,
    NotFound,
    Argument(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollectionBridgePolicy {
    pub checked_parameters: &'static [u16],
    pub failure: CollectionBridgeFailure,
    /// kotlinc's erased collection parameter (`ERASED_COLLECTION_PARAMETER_SIGNATURES`): the one
    /// parameter is passed as the JVM `Object` it is declared as, so a call asserts no argument.
    pub erases_argument: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CollectionBridgePolicyRow {
    declaration_owner: TypeName,
    source_name: &'static str,
    descriptor: &'static str,
    kind: MappedBuiltinMemberKind,
    checked_parameters: &'static [u16],
    failure: CollectionBridgeFailure,
    erases_argument: bool,
}

/// JVM type-safe collection policy from kotlinc's special generic signatures. Declaration shape
/// remains metadata-owned; these rows contain only behavior that `.kotlin_builtins` does not encode.
/// Every key is the complete declaration identity, including its erased function signature.
fn collection_bridge_policies() -> &'static [CollectionBridgePolicyRow] {
    static POLICIES: std::sync::OnceLock<Box<[CollectionBridgePolicyRow]>> =
        std::sync::OnceLock::new();
    POLICIES.get_or_init(|| {
        use CollectionBridgeFailure::{Argument, False, NotFound, Null};
        use MappedBuiltinMemberKind::Function;
        [
            (
                "kotlin/collections/Collection",
                "contains",
                "(Ljava/lang/Object;)Z",
                &[0][..],
                False,
            ),
            (
                "kotlin/collections/MutableCollection",
                "remove",
                "(Ljava/lang/Object;)Z",
                &[0][..],
                False,
            ),
            (
                "kotlin/collections/List",
                "indexOf",
                "(Ljava/lang/Object;)I",
                &[0][..],
                NotFound,
            ),
            (
                "kotlin/collections/List",
                "lastIndexOf",
                "(Ljava/lang/Object;)I",
                &[0][..],
                NotFound,
            ),
            (
                "kotlin/collections/Map",
                "containsKey",
                "(Ljava/lang/Object;)Z",
                &[0][..],
                False,
            ),
            (
                "kotlin/collections/Map",
                "containsValue",
                "(Ljava/lang/Object;)Z",
                &[0][..],
                False,
            ),
            (
                "kotlin/collections/Map",
                "get",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                &[0][..],
                Null,
            ),
            (
                "kotlin/collections/Map",
                "getOrDefault",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                &[0][..],
                Argument(1),
            ),
            (
                "kotlin/collections/MutableMap",
                "remove",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                &[0][..],
                Null,
            ),
            (
                "kotlin/collections/MutableMap",
                "remove",
                "(Ljava/lang/Object;Ljava/lang/Object;)Z",
                &[0, 1][..],
                False,
            ),
        ]
        .into_iter()
        .map(
            |(owner, source_name, descriptor, checked_parameters, failure)| {
                CollectionBridgePolicyRow {
                    declaration_owner: type_name(owner),
                    source_name,
                    descriptor,
                    kind: Function,
                    checked_parameters,
                    failure,
                    // The single-argument members whose neutral result is fixed are kotlinc's
                    // erased signatures; `getOrDefault` returns its argument and `remove(key,
                    // value)` takes two, so both keep their generic parameters.
                    erases_argument: checked_parameters.len() == 1
                        && !matches!(failure, Argument(_)),
                }
            },
        )
        .collect::<Vec<_>>()
        .into_boxed_slice()
    })
}

pub fn collection_bridge_policy_for_declaration(
    declaration_owner: TypeName,
    source_name: &str,
    descriptor: &str,
    kind: MappedBuiltinMemberKind,
) -> Option<CollectionBridgePolicy> {
    collection_bridge_policies()
        .iter()
        .find(|row| {
            row.declaration_owner == declaration_owner
                && row.source_name == source_name
                && row.descriptor == descriptor
                && row.kind == kind
        })
        .map(|row| CollectionBridgePolicy {
            checked_parameters: row.checked_parameters,
            failure: row.failure,
            erases_argument: row.erases_argument,
        })
}

/// Whether a type-safe collection declaration with a checked argument is named `name`: a cheap
/// filter before walking a class's hierarchy for the declaration one of its methods overrides.
pub fn names_a_collection_bridge(name: &str) -> bool {
    collection_bridge_policies()
        .iter()
        .any(|row| row.source_name == name)
}

/// The complete declared signature of one overridden declaration, before any substitution.
#[derive(Clone, Copy)]
pub struct OverriddenSignature<'a> {
    pub owner: TypeName,
    pub name: &'a str,
    pub receiver: Option<crate::types::Ty>,
    pub parameters: &'a [crate::types::Ty],
    pub result: crate::types::Ty,
}

/// The call-site realization kotlinc gives an override of one type-safe collection declaration.
/// Its JVM signature mapper calls such an override through the declaration's erased signature
/// (`getOverriddenBuiltinReflectingJvmDescriptor`), so `override fun get(key: String)` of a
/// `Map<String, V>` is invoked as `get(Ljava/lang/Object;)Ljava/lang/Object;` and reaches the
/// override through its special bridge. The overridden declaration is authenticated by its
/// complete declared signature, erased, against the same policy rows its bridge uses.
/// A member extension (`receiver`) never names a collection declaration.
pub fn type_safe_override_realization(
    declaration: OverriddenSignature<'_>,
) -> Option<crate::libraries::OverriddenCallRealization> {
    let (descriptor, _) = type_safe_declaration_policy(declaration)?;
    Some(crate::libraries::OverriddenCallRealization {
        kind: crate::libraries::OverriddenCallKind::Function,
        declaration_owner: declaration.owner,
        physical_name: declaration.name.to_string(),
        descriptor,
    })
}

/// Whether this declaration is one of kotlinc's erased collection signatures
/// (`ERASED_COLLECTION_PARAMETER_SIGNATURES`) or overrides one: the call passes its one argument as
/// the JVM `Object` it is declared as, so no call asserts it. The declaration is authenticated by
/// its complete declared signature, the same way a bridge is.
pub fn declaration_erases_collection_argument(
    declaration: &crate::types::OverriddenDeclaration,
) -> bool {
    type_safe_declaration_policy(OverriddenSignature {
        owner: declaration.owner,
        name: &declaration.name,
        receiver: declaration.receiver,
        parameters: &declaration.params,
        result: declaration.ret,
    })
    .is_some_and(|(_, policy)| policy.erases_argument)
}

/// The erased descriptor and policy row of the type-safe collection declaration `declaration`
/// names. A member extension never names a collection declaration.
fn type_safe_declaration_policy(
    declaration: OverriddenSignature<'_>,
) -> Option<(String, CollectionBridgePolicy)> {
    if declaration.receiver.is_some()
        || !collection_bridge_policies().iter().any(|row| {
            row.declaration_owner == declaration.owner && row.source_name == declaration.name
        })
    {
        return None;
    }
    let parameters = declaration
        .parameters
        .iter()
        .map(|parameter| crate::jvm::bridge_erasure::bridge_erasure(*parameter))
        .collect::<Vec<_>>();
    let descriptor = crate::jvm::names::method_descriptor(
        &parameters,
        crate::jvm::bridge_erasure::bridge_erasure(declaration.result),
    );
    let policy = collection_bridge_policy_for_declaration(
        declaration.owner,
        declaration.name,
        &descriptor,
        MappedBuiltinMemberKind::Function,
    )?;
    Some((descriptor, policy))
}

/// The call-site realization kotlinc gives an override of one mapped-builtin property
/// declaration (`Collection.size`, `Map.keys`, `CharSequence.length`, ...), authenticated by its
/// complete declared owner, source name, and erased getter descriptor.
/// A member extension or contextual property never names a mapped-builtin property.
pub fn mapped_property_override_realization(
    owner: TypeName,
    name: &str,
    receiver: Option<crate::types::Ty>,
    context_count: usize,
    ty: crate::types::Ty,
) -> Option<crate::libraries::OverriddenCallRealization> {
    if receiver.is_some() || context_count > 0 {
        return None;
    }
    let descriptor =
        crate::jvm::names::method_descriptor(&[], crate::jvm::bridge_erasure::bridge_erasure(ty));
    let (_, physical_name) =
        realization_for_declaration(owner, name, &descriptor, MappedBuiltinMemberKind::Property)?;
    Some(crate::libraries::OverriddenCallRealization {
        kind: crate::libraries::OverriddenCallKind::PropertyGetter,
        declaration_owner: owner,
        physical_name: physical_name.to_string(),
        descriptor,
    })
}

/// How kotlinc writes the generic signature of one exact Kotlin collection declaration's
/// realization, where it departs from the declaration's own types. Like the type-safe policy, this
/// is behavior `.kotlin_builtins` does not encode, keyed by full declaration identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectionSignaturePolicy {
    /// kotlinc's `METHODS_WITH_DECLARATION_SITE_WILDCARDS`: every declaration-site variance of the
    /// parameters is written, so `addAll(Collection<E>)` is `Collection<? extends E>`.
    DeclarationSiteWildcards,
    /// kotlinc's `ERASED_COLLECTION_PARAMETER_SIGNATURES`: the collection parameter at this index
    /// is written star-projected, so `removeAll(Collection<E>)` is `Collection<?>`.
    ErasedCollectionParameter(u16),
}

pub fn collection_signature_policy_for_declaration(
    declaration_owner: TypeName,
    source_name: &str,
    descriptor: &str,
    kind: MappedBuiltinMemberKind,
) -> Option<CollectionSignaturePolicy> {
    use CollectionSignaturePolicy::{DeclarationSiteWildcards, ErasedCollectionParameter};
    const ROWS: [(&str, &str, &str, CollectionSignaturePolicy); 7] = [
        (
            "kotlin/collections/MutableCollection",
            "addAll",
            "(Ljava/util/Collection;)Z",
            DeclarationSiteWildcards,
        ),
        (
            "kotlin/collections/MutableList",
            "addAll",
            "(Ljava/util/Collection;)Z",
            DeclarationSiteWildcards,
        ),
        (
            "kotlin/collections/MutableList",
            "addAll",
            "(ILjava/util/Collection;)Z",
            DeclarationSiteWildcards,
        ),
        (
            "kotlin/collections/MutableMap",
            "putAll",
            "(Ljava/util/Map;)V",
            DeclarationSiteWildcards,
        ),
        (
            "kotlin/collections/Collection",
            "containsAll",
            "(Ljava/util/Collection;)Z",
            ErasedCollectionParameter(0),
        ),
        (
            "kotlin/collections/MutableCollection",
            "removeAll",
            "(Ljava/util/Collection;)Z",
            ErasedCollectionParameter(0),
        ),
        (
            "kotlin/collections/MutableCollection",
            "retainAll",
            "(Ljava/util/Collection;)Z",
            ErasedCollectionParameter(0),
        ),
    ];
    if kind != MappedBuiltinMemberKind::Function {
        return None;
    }
    ROWS.iter()
        .find(|(owner, name, row_descriptor, _)| {
            declaration_owner == type_name(owner)
                && *name == source_name
                && *row_descriptor == descriptor
        })
        .map(|(_, _, _, policy)| *policy)
}

/// Whether kotlinc boxes an `int`-carried parameter of an override of this builtin declaration
/// (`MutableCollection.remove(Object)Z`), avoiding a JVM descriptor collision with
/// `java.util.List.remove(int)`.
pub fn boxes_int_carried_collection_parameter(
    declaration_owner: TypeName,
    source_name: &str,
    descriptor: &str,
    kind: MappedBuiltinMemberKind,
) -> bool {
    kind == MappedBuiltinMemberKind::Function
        && declaration_owner == type_name("kotlin/collections/MutableCollection")
        && source_name == "remove"
        && descriptor == "(Ljava/lang/Object;)Z"
}

/// One metadata-declared Kotlin builtin member paired with its exact JVM realization.
///
/// Source and physical names deliberately remain separate. The declaring Kotlin identity and full
/// erased descriptor make this safe to apply to a concrete Java class hierarchy without teaching
/// that hierarchy about Kotlin collection names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MappedBuiltinMember {
    pub(super) declaration_owner: TypeName,
    pub(super) source_name: String,
    pub(super) physical_owner: TypeName,
    pub(super) physical_name: String,
    pub(super) descriptor: String,
    pub(super) kind: MappedBuiltinMemberKind,
    /// The builtin declaration's value-parameter names. A Java method renamed to the builtin
    /// takes them, as kotlinc's renamed copy does: the Java method's own may be absent.
    pub(super) parameter_names: Box<[String]>,
}

impl MappedBuiltinMember {
    pub(super) fn is_property(&self) -> bool {
        self.kind == MappedBuiltinMemberKind::Property
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SpecialRealization {
    declaration_owner: TypeName,
    source_name: &'static str,
    descriptor: &'static str,
    kind: MappedBuiltinMemberKind,
    physical_owner: TypeName,
    physical_name: &'static str,
}

fn special_realizations() -> &'static [SpecialRealization] {
    static REALIZATIONS: std::sync::OnceLock<Box<[SpecialRealization]>> =
        std::sync::OnceLock::new();
    REALIZATIONS.get_or_init(|| {
        SPECIAL_REALIZATIONS_2_4
            .lines()
            .enumerate()
            .filter_map(|(index, line)| {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    return None;
                }
                let mut fields = line.split('\t');
                let (
                    Some(declaration_owner),
                    Some(source_name),
                    Some(descriptor),
                    Some(kind),
                    Some(physical_owner),
                    Some(physical_name),
                    None,
                ) = (
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                    fields.next(),
                )
                else {
                    panic!(
                        "invalid mapped-builtin realization policy row {}",
                        index + 1
                    );
                };
                let kind = match kind {
                    "property" => MappedBuiltinMemberKind::Property,
                    "function" => MappedBuiltinMemberKind::Function,
                    other => panic!(
                        "invalid mapped-builtin realization kind {other:?} on row {}",
                        index + 1
                    ),
                };
                Some(SpecialRealization {
                    declaration_owner: type_name(declaration_owner),
                    source_name,
                    descriptor,
                    kind,
                    physical_owner: type_name(physical_owner),
                    physical_name,
                })
            })
            .collect::<Vec<_>>()
            .into_boxed_slice()
    })
}

/// The JVM realization policy for one exact declaration decoded from `.kotlin_builtins`.
pub fn realization_for_declaration(
    declaration_owner: TypeName,
    source_name: &str,
    descriptor: &str,
    kind: MappedBuiltinMemberKind,
) -> Option<(TypeName, &'static str)> {
    special_realizations()
        .iter()
        .find(|realization| {
            realization.declaration_owner == declaration_owner
                && realization.source_name == source_name
                && realization.descriptor == descriptor
                && realization.kind == kind
        })
        .map(|realization| (realization.physical_owner, realization.physical_name))
}

/// Target-policy realizations attached to one exact provider declaration, as kotlinc's
/// `getOverriddenBuiltinWithDifferentJvmName`
/// (core/descriptors.jvm/src/org/jetbrains/kotlin/load/java/specialBuiltinMembers.kt:88-102)
/// pre-filters them: only the source name itself (`removeAt`, `size`, `entries`). kotlinc's
/// accessor alternative (`propertyIfAccessor.name in SPECIAL_SHORT_NAMES`) matches a getter
/// spelling only when the callee is a known property accessor; here property reads already arrive
/// under the Kotlin source name (classpath reads included), so a bare `getSize` denotes a plain
/// function — a Java bean getter or a user `fun getSize()` — which kotlinc never retargets. A
/// SETTER spelling never matches either: every special property is read-only, so an overriding
/// `var`'s setter overrides nothing and keeps `setSize`.
///
/// A function row is signature-keyed
/// (SpecialGenericSignatures.NAME_AND_SIGNATURE_TO_JVM_REPRESENTATION_NAME_MAP), but the key is
/// the OVERRIDDEN BUILTIN's signature, so the call's descriptor must agree on the PARAMETERS while
/// its return may be the override's own covariant narrowing — kotlinc still retargets
/// (`S.removeAt(I)Ljava/lang/String;` → `S.remove(I)Ljava/lang/Object;` + `checkcast`) because the
/// chain, not the spelling, decides. A property row checks the FqName
/// (ClassicBuiltinSpecialProperties.hasBuiltinSpecialPropertyFqName,
/// core/descriptors.jvm/.../ClassicBuiltinSpecialProperties.kt:25-38), whose implementation also
/// requires `valueParameters.isEmpty()`: a covariant override still retargets and takes the
/// builtin's descriptor, but a same-named `fun entries(x: Int)` is no accessor and never matches.
pub(super) fn overridden_call_realizations_for_declaration(
    source_name: &str,
    descriptor: &str,
    kind: MappedBuiltinMemberKind,
) -> Vec<crate::libraries::OverriddenCallRealization> {
    special_realizations()
        .iter()
        .filter(|realization| realization.source_name == source_name)
        .filter(|realization| realization.kind == kind)
        .filter(|realization| {
            let parameters = descriptor_parameters(descriptor);
            match realization.kind {
                MappedBuiltinMemberKind::Property => parameters == "()",
                MappedBuiltinMemberKind::Function => {
                    descriptor_parameters(realization.descriptor) == parameters
                }
            }
        })
        .map(|realization| crate::libraries::OverriddenCallRealization {
            kind: match realization.kind {
                MappedBuiltinMemberKind::Function => crate::libraries::OverriddenCallKind::Function,
                MappedBuiltinMemberKind::Property => {
                    crate::libraries::OverriddenCallKind::PropertyGetter
                }
            },
            declaration_owner: realization.declaration_owner,
            physical_name: realization.physical_name.to_string(),
            descriptor: realization.descriptor.to_string(),
        })
        .collect()
}

/// Whether two JVM method descriptors take the same parameters, whatever their results.
pub(super) fn same_descriptor_parameters(left: &str, right: &str) -> bool {
    descriptor_parameters(left) == descriptor_parameters(right)
}

/// The `(…)` parameter half of a JVM method descriptor, including both parens.
fn descriptor_parameters(descriptor: &str) -> &str {
    match descriptor.find(')') {
        Some(close) => &descriptor[..=close],
        None => descriptor,
    }
}

/// Whether `physical_owner` is the JVM type a Kotlin property's realizing method is declared on.
/// `java.util.Collection` owns `size`; `java.util.List` does not, even though the JDK interface
/// also declares `size()`. That method realizes `Collection.size`.
pub(super) fn owns_property_realization(physical_owner: TypeName) -> bool {
    special_realizations().iter().any(|realization| {
        realization.kind == MappedBuiltinMemberKind::Property
            && realization.physical_owner == physical_owner
    })
}

/// Physical spelling for an already-resolved mapped-builtin call. The owner may be either the
/// Kotlin declaration identity or its exact JVM realization; the descriptor disambiguates overloads.
pub(super) fn physical_name_for_call(
    owner: TypeName,
    source_name: &str,
    descriptor: &str,
) -> Option<&'static str> {
    special_realizations()
        .iter()
        .find(|realization| {
            (realization.declaration_owner == owner || realization.physical_owner == owner)
                && realization.source_name == source_name
                && realization.descriptor == descriptor
        })
        .map(|realization| realization.physical_name)
}

/// Kotlin source name for one exact JVM realization, as the classifier `published` sees it.
/// Publishing `java.lang.Number.intValue` uses this so the member is `toInt` and the classfile
/// spelling stays on `physical_name`. A JVM class mapped one way keeps its own names: a Java
/// `AtomicInteger` has `get`, and only Kotlin's `AtomicInt` calls it `load`.
pub(super) fn source_name_for_realization(
    published: TypeName,
    physical_owner: TypeName,
    physical_name: &str,
    descriptor: &str,
) -> Option<&'static str> {
    let kotlin_face = !super::jvm_class_map::is_explicit_jvm_spelling(published)
        && (super::jvm_class_map::maps_to_distinct_jvm_internal(published)
            || super::jvm_class_map::jvm_to_kotlin_builtin_metadata_name(published).is_some());
    if !kotlin_face {
        return None;
    }
    special_realizations()
        .iter()
        .find(|realization| {
            realization.kind == MappedBuiltinMemberKind::Function
                && realization.physical_owner == physical_owner
                && realization.physical_name == physical_name
                && realization.descriptor == descriptor
        })
        .map(|realization| realization.source_name)
}

/// Whether a concrete classfile method is the realization of an exact mapped builtin property.
pub(super) fn is_property_realization(
    physical_owner: TypeName,
    source_name: &str,
    physical_name: &str,
    descriptor: &str,
) -> bool {
    special_realizations().iter().any(|realization| {
        realization.kind == MappedBuiltinMemberKind::Property
            && realization.physical_owner == physical_owner
            && realization.source_name == source_name
            && realization.physical_name == physical_name
            && realization.descriptor == descriptor
    })
}

/// The Kotlin declaration of the property that the classfile method `physical_name` of the mapped
/// Java classifier `physical_owner` realizes: `java/lang/CharSequence.length()` is
/// `kotlin/CharSequence.length`.
pub(super) fn property_realization_declaration(
    physical_owner: TypeName,
    physical_name: &str,
    descriptor: &str,
) -> Option<TypeName> {
    special_realizations()
        .iter()
        .find(|realization| {
            realization.kind == MappedBuiltinMemberKind::Property
                && realization.physical_owner == physical_owner
                && realization.physical_name == physical_name
                && realization.descriptor == descriptor
        })
        .map(|realization| realization.declaration_owner)
}

/// Overlay source-semantic constructor facts onto the matching physical constructors.
///
/// Constructors that exist only on the JVM remain available when the JVM class is also a face of
/// the builtin: Kotlin's JVM builtins customizer may expose platform constructors beyond the common
/// builtins declaration. A one-way builtin (`AtomicArray`) publishes only its declared constructors,
/// so `AtomicReferenceArray(int)`, which fills its elements with null, stays out of reach. A
/// declaration without a physical match is not published from this path because it has no JVM
/// realization.
pub(super) fn overlay_constructor_semantics(
    physical: &mut Vec<LibraryMember>,
    (kotlin_face, jvm_owner): (TypeName, TypeName),
    semantic: Vec<LibraryMember>,
) {
    // kotlinc's JVM-builtins policy hides some JDK constructors from the Kotlin face.
    super::jvm_libraries::mapped_builtin_member_status::retain_visible_mapped_constructors(
        kotlin_face,
        jvm_owner,
        physical,
    );
    let declared_only = super::jvm_class_map::mapped_builtin_is_one_way(kotlin_face);
    let mut realized = vec![false; physical.len()];
    for declaration in semantic {
        let Some(index) = physical
            .iter()
            .position(|candidate| realizes_constructor(candidate, &declaration))
        else {
            continue;
        };
        realized[index] = true;
        let realization = &mut physical[index];

        // Keep descriptor/owner/physical types from the classfile realization. Everything below is
        // declaration semantics and therefore comes from Kotlin builtins metadata.
        realization.params = declaration.params;
        realization.ret = declaration.ret;
        realization.generic_sig = declaration.generic_sig;
        realization.visibility = declaration.visibility;
        realization.call_sig = declaration.call_sig;
    }
    if declared_only {
        let mut realized = realized.into_iter();
        physical.retain(|_| realized.next().unwrap_or(false));
    }
}

/// Whether a physical constructor realizes a builtin constructor declaration. A generic one is
/// compared through its signature, its type parameters matched by position: the JDK's
/// `AtomicReference(V)` realizes the builtin `AtomicReference<T>(value: T)`.
fn realizes_constructor(physical: &LibraryMember, declaration: &LibraryMember) -> bool {
    // Every formal is bound to its slot, so substitution never reads an unbound one as its bound.
    let positional = |signature: Option<&crate::libraries::GenericSig>| {
        signature
            .into_iter()
            .flat_map(|signature| signature.formals.iter().enumerate())
            .map(|(index, formal)| {
                (
                    *formal,
                    Ty::ty_param(&format!("#{index}"), Ty::nullable(Ty::obj("kotlin/Any"))),
                )
            })
            .collect::<crate::fx_hash::HashMap<_, _>>()
    };
    let parameters = |member: &LibraryMember| {
        let formals = positional(member.generic_sig.as_ref());
        member
            .generic_sig
            .as_ref()
            .map_or(&member.params, |signature| &signature.params)
            .iter()
            .map(|&parameter| {
                crate::types::ty_subst(parameter, &formals)
                    .non_null()
                    .canonical_semantic()
            })
            .collect::<Vec<_>>()
    };
    let formal_count =
        |member: &LibraryMember| member.generic_sig.as_ref().map_or(0, |s| s.formals.len());
    formal_count(physical) == formal_count(declaration)
        && parameters(physical) == parameters(declaration)
}

#[cfg(test)]
mod tests {
    use super::{
        collection_bridge_policy_for_declaration, is_property_realization,
        overlay_constructor_semantics, physical_name_for_call, realization_for_declaration,
        special_realizations, CollectionBridgeFailure, MappedBuiltinMemberKind,
    };
    use crate::libraries::{CallSig, LibraryMember};
    use crate::types::{type_name, Ty};

    #[test]
    fn semantic_overlay_preserves_the_physical_constructor_realization() {
        let mut physical = vec![LibraryMember::new(
            "<init>".to_string(),
            vec![Ty::platform_nullable(Ty::String)],
            Ty::Unit,
            "(Ljava/lang/String;)V".to_string(),
        )];
        let mut semantic = LibraryMember::new(
            "<init>".to_string(),
            vec![Ty::nullable(Ty::String)],
            Ty::Unit,
            String::new(),
        );
        semantic.call_sig =
            CallSig::metadata_member(1, vec!["message".to_string()], vec![false], None);

        let throwable = (
            type_name("kotlin/Throwable"),
            type_name("java/lang/Throwable"),
        );
        overlay_constructor_semantics(&mut physical, throwable, vec![semantic]);

        assert_eq!(physical[0].params, [Ty::nullable(Ty::String)]);
        assert_eq!(
            physical[0].physical_params,
            [Ty::platform_nullable(Ty::String)]
        );
        assert_eq!(physical[0].call_sig.param_names, ["message"]);
        assert_eq!(physical[0].descriptor, "(Ljava/lang/String;)V");
    }

    #[test]
    fn special_realization_policy_is_exact_and_identity_qualified() {
        let rows = special_realizations()
            .iter()
            .copied()
            .collect::<crate::fx_hash::HashSet<_>>();
        assert_eq!(special_realizations().len(), 51);
        assert_eq!(rows.len(), special_realizations().len());

        assert_eq!(
            realization_for_declaration(
                type_name("kotlin/collections/Map"),
                "keys",
                "()Ljava/util/Set;",
                MappedBuiltinMemberKind::Property,
            ),
            Some((type_name("java/util/Map"), "keySet"))
        );
        assert_eq!(
            realization_for_declaration(
                type_name("kotlin/collections/Set"),
                "keys",
                "()Ljava/util/Set;",
                MappedBuiltinMemberKind::Property,
            ),
            None,
            "a same-named property on another declaration must not inherit Map's policy"
        );
        assert_eq!(
            realization_for_declaration(
                type_name("kotlin/Enum"),
                "name",
                "()Ljava/lang/String;",
                MappedBuiltinMemberKind::Property,
            ),
            Some((type_name("java/lang/Enum"), "name"))
        );
        assert_eq!(
            realization_for_declaration(
                type_name("kotlin/Enum"),
                "ordinal",
                "()I",
                MappedBuiltinMemberKind::Property,
            ),
            Some((type_name("java/lang/Enum"), "ordinal"))
        );
        assert_eq!(
            realization_for_declaration(
                type_name("kotlin/Enum"),
                "name",
                "()Ljava/lang/Object;",
                MappedBuiltinMemberKind::Property,
            ),
            None,
            "a same-named property with another descriptor must not inherit Enum.name's policy"
        );
        assert_eq!(
            realization_for_declaration(
                type_name("kotlin/collections/MutableList"),
                "removeAt",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                MappedBuiltinMemberKind::Function,
            ),
            None,
            "a same-named overload must not inherit removeAt(Int)'s policy"
        );
        assert_eq!(
            physical_name_for_call(
                type_name("java/util/List"),
                "removeAt",
                "(I)Ljava/lang/Object;",
            ),
            Some("remove")
        );
        assert!(is_property_realization(
            type_name("java/util/Map"),
            "entries",
            "entrySet",
            "()Ljava/util/Set;",
        ));
        assert!(!is_property_realization(
            type_name("fixtures/MapLike"),
            "entries",
            "entrySet",
            "()Ljava/util/Set;",
        ));
    }

    #[test]
    fn collection_barrier_policy_uses_the_complete_declaration_signature() {
        let get = collection_bridge_policy_for_declaration(
            type_name("kotlin/collections/Map"),
            "get",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            MappedBuiltinMemberKind::Function,
        )
        .expect("Map.get policy");
        assert_eq!(get.checked_parameters, [0]);
        assert_eq!(get.failure, CollectionBridgeFailure::Null);
        assert_eq!(
            collection_bridge_policy_for_declaration(
                type_name("example/Map"),
                "get",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                MappedBuiltinMemberKind::Function,
            ),
            None,
            "a same-spelled user declaration has no platform policy"
        );
        assert_eq!(
            collection_bridge_policy_for_declaration(
                type_name("kotlin/collections/Map"),
                "get",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                MappedBuiltinMemberKind::Function,
            ),
            None,
            "owner and name without the full signature are insufficient"
        );
    }
}
