//! The generic signature kotlinc writes for a member that overrides a mapped collection declaration
//! with a signature policy.
//!
//! kotlinc's JVM signature mapper writes the realization of a few builtin collection members other
//! than as declared, and every override inherits that: an override of `Collection.containsAll` or
//! `MutableCollection.removeAll`/`retainAll` (`ERASED_COLLECTION_PARAMETER_SIGNATURES`) takes its
//! collection parameter star-projected, `containsAll(Collection<?>)`, and an override of
//! `MutableCollection.addAll`, `MutableList.addAll` or `MutableMap.putAll`
//! (`METHODS_WITH_DECLARATION_SITE_WILDCARDS`) writes every declaration-site variance of its
//! parameters, `addAll(Collection<? extends String>)`. An override of a type-safe declaration
//! (`contains`, `indexOf`, `Map.get`, ...) that keeps the declaration's erased descriptor writes
//! the checked parameters as `Object`. The policy belongs to the overridden
//! declaration, keyed by its owner, name and erased descriptor and found through the class's exact
//! override edges and the builtin supertypes of that owner.

use crate::read_only_collection_stubs::{overridden_declaration_policy, star_projected};
use krusty::fir::{InheritedMemberName, ResolvedInheritedDefault};
use krusty::fx_hash::HashMap;
use krusty::ir::{FunId, IrFile};
use krusty::jvm::classpath::Classpath;
use krusty::jvm::mapped_builtin_declarations::{
    collection_bridge_policy_for_declaration, collection_signature_policy_for_declaration,
    CollectionSignaturePolicy, MappedBuiltinMemberKind,
};
use krusty::jvm::method_descriptors::{jvm_declared_ty, jvm_tys};
use krusty::jvm::names::method_descriptor;
use krusty::types::{Ty, TypeName};

/// How kotlinc signs an override of a collection declaration with a signature policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OverrideSignature {
    /// The declaration's [`CollectionSignaturePolicy`].
    Policy(CollectionSignaturePolicy),
    /// A type-safe declaration (`contains`, `Map.get`) whose override keeps the declaration's
    /// erased descriptor: the checked parameters are written as the erased `Object`, so
    /// `contains(T)` of a generic class carries no `Signature` and `get(K)` is `(Ljava/lang/Object;)TV;`.
    /// An override with another descriptor keeps its own types; its special bridge does the check.
    ErasedCheckedParameters(&'static [u16]),
}

impl OverrideSignature {
    /// Rewrite an override's `parameters` to the types its signature names. `keeps_erased` says
    /// whether the override has the declaration's erased descriptor, which is when a type-safe
    /// declaration's checked parameters are written as `Object`.
    pub(super) fn shape_parameters(self, parameters: &mut [Ty], keeps_erased: bool) {
        match self {
            Self::Policy(CollectionSignaturePolicy::ErasedCollectionParameter(index)) => {
                let parameter = &mut parameters[usize::from(index)];
                *parameter = star_projected(*parameter);
            }
            Self::Policy(CollectionSignaturePolicy::DeclarationSiteWildcards) => {}
            Self::ErasedCheckedParameters(checked) => {
                if keeps_erased {
                    for &index in checked {
                        parameters[usize::from(index)] = Ty::nullable(Ty::obj("kotlin/Any"));
                    }
                }
            }
        }
    }

    pub(super) fn writes_declaration_site_wildcards(self) -> bool {
        self == Self::Policy(CollectionSignaturePolicy::DeclarationSiteWildcards)
    }
}

/// An interface member a class inherits, by the interface that declares it, its name and its
/// erased descriptor.
type InheritedKey = (TypeName, String, String);

/// The signature of each function of this file that overrides a declaration with a policy, and of
/// each inherited interface member a class republishes that does.
#[derive(Default)]
pub(crate) struct CollectionOverrideSignatures {
    by_function: HashMap<FunId, OverrideSignature>,
    by_inherited: HashMap<InheritedKey, OverrideSignature>,
}

impl CollectionOverrideSignatures {
    pub(super) fn policy(&self, function: FunId) -> Option<OverrideSignature> {
        self.by_function.get(&function).copied()
    }

    /// Whether `function` is signed with its checked parameters erased to `Object`, a signature
    /// kotlinc keeps even where it spells the descriptor back.
    pub(super) fn erases_checked_parameters(&self, function: FunId) -> bool {
        matches!(
            self.policy(function),
            Some(OverrideSignature::ErasedCheckedParameters(_))
        )
    }

    /// The policy of the declaration an inherited interface member overrides.
    pub(super) fn inherited_policy(
        &self,
        default: &ResolvedInheritedDefault,
    ) -> Option<OverrideSignature> {
        self.by_inherited.get(&inherited_key(default)?).copied()
    }
}

fn inherited_key(default: &ResolvedInheritedDefault) -> Option<InheritedKey> {
    let InheritedMemberName::Function(name) = &default.name else {
        return None;
    };
    Some((
        default.declaring_interface,
        name.to_string(),
        method_descriptor(
            &jvm_tys(&default.parameters),
            jvm_declared_ty(&default.result),
        ),
    ))
}

/// The policy the collection declarations `owner` is or overrides give `name descriptor`.
fn declaration_policy(
    classpath: &Classpath,
    owner: TypeName,
    name: &str,
    descriptor: &str,
    keeps_erased: impl FnOnce(&[u16]) -> bool,
) -> Option<OverrideSignature> {
    overridden_declaration_policy(classpath, owner, |owner| {
        collection_signature_policy_for_declaration(
            owner,
            name,
            descriptor,
            MappedBuiltinMemberKind::Function,
        )
    })
    .map(OverrideSignature::Policy)
    .or_else(|| {
        let type_safe = overridden_declaration_policy(classpath, owner, |owner| {
            collection_bridge_policy_for_declaration(
                owner,
                name,
                descriptor,
                MappedBuiltinMemberKind::Function,
            )
        })?;
        keeps_erased(type_safe.checked_parameters).then_some(
            OverrideSignature::ErasedCheckedParameters(type_safe.checked_parameters),
        )
    })
}

pub(super) fn select(ir: &IrFile, classpath: &Classpath) -> CollectionOverrideSignatures {
    let mut result = CollectionOverrideSignatures::default();
    for (class_index, class) in ir.classes.iter().enumerate() {
        if !crate::override_results::realizes_overrides(ir, class_index) {
            continue;
        }
        let owner = class.fq_name;
        let Some(edges) = ir.function_overrides.get(&owner) else {
            continue;
        };
        for edge in edges {
            if edge.implementation_owner != owner || edge.suspend {
                continue;
            }
            let Some(function) = crate::bridges::implementation_function(ir, edge) else {
                continue;
            };
            if !class.methods.contains(&function) || result.by_function.contains_key(&function) {
                continue;
            }
            // An override that returns `Nothing` (`java.lang.Void`) realizes none of the
            // declaration's JVM descriptor: its own method is `contains(T): Void`, and the
            // declaration's `contains(Object): boolean` is a bridge to it. kotlinc then signs the
            // method with its own declared types, so the policy of the declaration does not apply.
            let void = Ty::obj("java/lang/Void");
            if jvm_declared_ty(&ir.functions[function as usize].ret) == void
                && jvm_declared_ty(&edge.declared_result) != void
            {
                continue;
            }
            let declared_parameters = jvm_tys(&edge.declared_parameters);
            let descriptor =
                method_descriptor(&declared_parameters, jvm_declared_ty(&edge.declared_result));
            let policy = declaration_policy(
                classpath,
                edge.overridden_owner,
                &edge.name,
                &descriptor,
                |checked| {
                    let parameters = jvm_tys(&ir.functions[function as usize].params);
                    checked.iter().all(|&index| {
                        let index = usize::from(index);
                        parameters.get(index) == declared_parameters.get(index)
                    })
                },
            );
            if let Some(policy) = policy {
                result.by_function.insert(function, policy);
            }
        }
    }
    for default in ir.inherited_defaults.values().flatten() {
        let Some(key) = inherited_key(default) else {
            continue;
        };
        if result.by_inherited.contains_key(&key) {
            continue;
        }
        // Each classifier above the declaring interface may be the collection declaration.
        let policy = ir
            .classifier_hierarchies
            .get(&default.declaring_interface)
            .into_iter()
            .flatten()
            .find_map(|entry| {
                declaration_policy(classpath, entry.classifier, &key.1, &key.2, |_| true)
            });
        if let Some(policy) = policy {
            result.by_inherited.insert(key, policy);
        }
    }
    result
}
