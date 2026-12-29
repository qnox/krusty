//! The builtin classes' implementations of a supertype's member.
//!
//! A value of a builtin class read through one of the class's supertypes (`CharSequence`,
//! `Number`, `Comparable<Int>`) is an instance of that class, so a call of the supertype's member
//! on it runs the class's override: `String.length` for `CharSequence.length`, `Int.toLong` for
//! `Number.toLong`. A target that carries such a value in a representation of its own (a string, a
//! box) dispatches the call itself, and asks here which declaration each builtin class runs. The
//! member hierarchy's override edges answer it; the member's name only collects the candidates.

use crate::fir::{ClassMemberOverride, ExternalCallableId};
use crate::libraries::{LibraryCallable, TypeKind};
use crate::symbol_source::SymbolSource;
use crate::types::{OverriddenDeclaration, Ty, TypeName, REPRESENTED_BUILTINS};

use super::member_hierarchy::member_declarations_in_hierarchy_shared;
use super::{
    declared_member_declarations, function_declaration_identity, property_declaration_identity,
    supertype_preorder,
};

/// Whether a member is a function or a property, which decides the declarations overriding it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemberKind {
    Function,
    Property,
}

/// One member of a classifier, as the override edges of the declarations below it name it.
pub(crate) struct BaseMember<'a> {
    pub(crate) name: &'a str,
    pub(crate) kind: MemberKind,
    pub(crate) identity: OverriddenDeclaration,
}

/// One classifier's declaration overriding a member: the function, or the property's getter.
pub(crate) struct ClassifierOverride {
    pub(crate) callable: LibraryCallable,
    /// The declaration's own parameter and result types, before use-site substitution.
    pub(crate) identity: OverriddenDeclaration,
}

/// The declaration the classifier of `receiver` overrides `base` with, its own or the nearest one
/// it inherits; `None` when no declaration below `base`'s owner overrides it, so `base`'s own
/// implementation runs.
pub(crate) fn classifier_override(
    source: &dyn SymbolSource,
    receiver: Ty,
    base: &BaseMember<'_>,
) -> Option<ClassifierOverride> {
    let family = member_declarations_in_hierarchy_shared(source, receiver, base.name);
    // The hierarchy view keeps the most derived declaration of a member family, and a class
    // declares at most one override of a member.
    match base.kind {
        MemberKind::Function => family
            .functions()
            .iter()
            .find(|function| {
                function
                    .callable
                    .overridden_declarations
                    .contains(&base.identity)
            })
            .map(|function| ClassifierOverride {
                identity: function_declaration_identity(function),
                callable: function.callable.clone(),
            }),
        MemberKind::Property => family
            .properties()
            .iter()
            .find(|property| {
                property
                    .getter
                    .overridden_declarations
                    .contains(&base.identity)
            })
            .map(|property| ClassifierOverride {
                identity: property_declaration_identity(property),
                callable: property.getter.clone(),
            }),
    }
}

/// What one builtin class runs for a call of a supertype's member.
pub(crate) struct BuiltinOverride {
    /// The builtin type whose classifier is a proper subtype of the member's.
    pub(crate) receiver: Ty,
    /// The classifier's declaration overriding the member; `None` when it inherits the member's
    /// own implementation.
    pub(crate) declaration: Option<ClassifierOverride>,
}

/// Each builtin class whose classifier is a proper subtype of `owner`, with its override of
/// `owner`'s member `name` that the provider published as `identity`: the function, or the
/// property whose getter it is. Empty when no builtin classifier is below `owner`, or `owner`
/// declares no such member.
pub(crate) fn builtin_overrides(
    source: &dyn SymbolSource,
    owner: TypeName,
    name: &str,
    identity: ExternalCallableId,
) -> Vec<BuiltinOverride> {
    overrides_by(
        source,
        builtin_subtypes(source, owner),
        owner,
        name,
        identity,
    )
}

/// What each of `subtypes`, every one a proper subtype of `owner`, runs for `owner`'s member
/// `name` the provider published as `identity`.
fn overrides_by(
    source: &dyn SymbolSource,
    subtypes: Vec<Ty>,
    owner: TypeName,
    name: &str,
    identity: ExternalCallableId,
) -> Vec<BuiltinOverride> {
    if subtypes.is_empty() {
        return Vec::new();
    }
    let Some(base) = declared_member(source, owner, name, identity) else {
        return Vec::new();
    };
    subtypes
        .into_iter()
        .map(|receiver| BuiltinOverride {
            receiver,
            declaration: classifier_override(source, receiver, &base),
        })
        .collect()
}

/// The representation overrides for one selected external declaration, in the handoff form
/// consumed by checked IR and backends.
///
/// The answer depends only on the provider's declarations, so a provider that publishes a
/// [`BuiltinImplementationMemo`] computes it once per `identity` for its lifetime.
pub(crate) fn builtin_implementation_facts(
    source: &dyn SymbolSource,
    owner: TypeName,
    name: &str,
    identity: ExternalCallableId,
) -> Box<[crate::fir::BuiltinImplementation]> {
    let compute = || implementation_facts(builtin_overrides(source, owner, name, identity));
    match source.builtin_implementation_memo() {
        Some(memo) => memo.get_or_compute(identity, compute),
        None => compute(),
    }
}

/// What each of `classes` runs for `owner`'s member `name` the provider published as
/// `identity`, for the classes among them below `owner`. These are dependency classes a target
/// lays out in a representation of its own (`kotlin.text.StringBuilder` on Wasm) and dispatches a
/// call of a supertype's member on itself, as it does for a builtin class; the frontend freezes
/// their overrides from the same member hierarchy.
pub(crate) fn represented_implementation_facts(
    source: &dyn SymbolSource,
    classes: &[TypeName],
    owner: TypeName,
    name: &str,
    identity: ExternalCallableId,
) -> Vec<crate::fir::BuiltinImplementation> {
    // Each class applied to its own formals, so that the member it overrides is read against
    // them: `ArrayList<E>.get` overrides `List<E>.get`, not a `List.get` answering `Any`.
    let subtypes = classes
        .iter()
        .copied()
        .filter(|&class| is_proper_subclassifier(source, class, owner))
        .filter_map(|class| {
            source
                .classifier(class)
                .map(|declaration| declaration.declared_self_type(class))
        })
        .collect();
    implementation_facts(overrides_by(source, subtypes, owner, name, identity)).into_vec()
}

/// Every external member function of a proper supertype that `class` overrides, with the function
/// it overrides it with, from the member hierarchy's override edges. Empty unless `class` is a
/// class without type parameters that nothing extends: only a value of such a class is known to
/// run these declarations. A builtin class is left to [`builtin_implementation_facts`].
pub(crate) fn class_member_overrides(
    source: &dyn SymbolSource,
    class: TypeName,
) -> Box<[ClassMemberOverride]> {
    let nothing_extends = source.classifier(class).is_some_and(|declaration| {
        declaration.kind == TypeKind::Class
            && !declaration.inheritance.is_extensible
            && !declaration.inheritance.is_abstract
            && declaration.type_params().is_empty()
    });
    let receiver = Ty::obj_name(class);
    if !nothing_extends || REPRESENTED_BUILTINS.contains(&receiver) {
        return Box::new([]);
    }
    let mut supertypes = supertype_preorder(source, class)
        .into_iter()
        .filter(|&(_, visit)| visit > 0)
        .collect::<Vec<_>>();
    supertypes.sort_unstable_by_key(|&(_, visit)| visit);
    let mut overrides = Vec::new();
    for (owner, _) in supertypes {
        let Some(declaration) = source.classifier(owner) else {
            continue;
        };
        for name in &declaration.declared_callable_order {
            let (functions, _) =
                declared_member_declarations(source, Ty::obj_name(owner), name).into_parts();
            for function in &functions.overloads {
                let Some(overridden) = function.callable.external_identity else {
                    continue;
                };
                let base = BaseMember {
                    name,
                    kind: MemberKind::Function,
                    identity: function_declaration_identity(function),
                };
                let Some(ClassifierOverride { callable, identity }) =
                    classifier_override(source, receiver, &base)
                else {
                    continue;
                };
                if let Some(function) = callable.external_identity {
                    overrides.push(ClassMemberOverride {
                        overridden,
                        function,
                        params: identity.params,
                        ret: identity.ret,
                    });
                }
            }
        }
    }
    overrides.into_boxed_slice()
}

/// The handoff form of `overrides`, consumed by checked IR and backends.
fn implementation_facts(
    overrides: Vec<BuiltinOverride>,
) -> Box<[crate::fir::BuiltinImplementation]> {
    overrides
        .into_iter()
        .map(|implementation| {
            let declaration = implementation.declaration.map(|declaration| {
                crate::fir::BuiltinOverrideDeclaration {
                    operation: declaration
                        .callable
                        .compiler_intrinsic
                        .or(declaration.callable.member_realization.compiler_intrinsic())
                        .or_else(|| {
                            (declaration.callable.semantic_role
                                == Some(crate::types::SemanticCallRole::KotlinUnsignedCompareTo))
                            .then(|| crate::libraries::CompilerIntrinsic::UnsignedCompare {
                                carrier: if implementation.receiver == Ty::ULong {
                                    Ty::Long
                                } else {
                                    Ty::Int
                                },
                            })
                        }),
                    params: declaration.identity.params,
                    ret: declaration.identity.ret,
                }
            });
            crate::fir::BuiltinImplementation {
                receiver: implementation.receiver,
                declaration,
            }
        })
        .collect()
}

/// Every builtin class whose classifier is a proper subtype of `owner`: the builtin values an
/// instance of `owner` can be, which a target carrying them in representations of its own must
/// answer a call of `owner`'s member or a type test against `owner` for.
pub(crate) fn builtin_subtypes(source: &dyn SymbolSource, owner: TypeName) -> Vec<Ty> {
    REPRESENTED_BUILTINS
        .into_iter()
        .filter(|builtin| {
            builtin
                .kotlin_class_internal()
                .is_some_and(|classifier| is_proper_subclassifier(source, classifier, owner))
        })
        .collect()
}

/// Whether `owner` is a supertype of `classifier` other than itself.
fn is_proper_subclassifier(
    source: &dyn SymbolSource,
    classifier: TypeName,
    owner: TypeName,
) -> bool {
    supertype_preorder(source, classifier)
        .get(&owner)
        .is_some_and(|&visit| visit > 0)
}

/// `owner`'s own member `name` the provider published as `identity`: a function, or the property
/// `identity` is the getter of.
fn declared_member<'a>(
    source: &dyn SymbolSource,
    owner: TypeName,
    name: &'a str,
    identity: ExternalCallableId,
) -> Option<BaseMember<'a>> {
    let (functions, properties) =
        declared_member_declarations(source, Ty::obj_name(owner), name).into_parts();
    let published = |callable: &LibraryCallable| callable.external_identity == Some(identity);
    if let Some(function) = functions
        .overloads
        .iter()
        .find(|function| published(&function.callable))
    {
        return Some(BaseMember {
            name,
            kind: MemberKind::Function,
            identity: function_declaration_identity(function),
        });
    }
    properties
        .overloads
        .iter()
        .find(|property| published(&property.getter))
        .map(|property| BaseMember {
            name,
            kind: MemberKind::Property,
            identity: property_declaration_identity(property),
        })
}

#[cfg(test)]
mod tests;
