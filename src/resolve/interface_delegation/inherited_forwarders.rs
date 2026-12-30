//! Selection of the delegation forwarders a class inherits as the implementation of members of
//! the interfaces it adds ([`crate::fir::ResolvedInheritedForwarder`]).
//!
//! A forwarder is planned with the class that delegates, against that class's own supertypes. A
//! subclass that adds an interface whose member matches the forwarder's slot implements it with
//! the same forwarder. The match reads the same override slots as every other override edge.

use crate::fir::{
    DeclarationId, DelegatedPropertyLookup, ResolvedDelegatedMember, ResolvedDelegatedMemberId,
    ResolvedDelegatedPropertyDeclaration, ResolvedFunctionOverrideTarget,
    ResolvedInheritedForwarder, ResolvedInheritedForwarderDeclarations, ResolvedModuleIndex,
    ResolvedPropertyOverrideTarget,
};
use crate::libraries::{FunctionInfo, PropertyInfo};
use crate::resolve::override_plans;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

use super::{
    applied_function_result, applied_property_receiver, applied_property_signature,
    delegated_function_declaration, delegated_property_declaration, PropertySlotRole,
};

/// The forwarders `classifier` inherits as implementations of members its superclass does not
/// already implement.
pub(in crate::resolve) fn inherited_forwarders(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    classifier: DeclarationId,
) -> Vec<ResolvedInheritedForwarder> {
    let Some(superclass) = delegating_superclass(index, classifier) else {
        return Vec::new();
    };
    let Some(hierarchy) = index.classifier_hierarchy(classifier) else {
        return Vec::new();
    };
    let Some(own) = hierarchy.iter().find(|entry| entry.depth == 0) else {
        return Vec::new();
    };
    let inherited = index
        .classifier_declaration(superclass)
        .and_then(|declaration| index.classifier_hierarchy(declaration))
        .unwrap_or_default();
    let selection = Selection {
        source,
        index,
        superclass,
        root: own.applied.get(),
        hierarchy: hierarchy
            .iter()
            .map(|entry| (entry.classifier, entry.applied.get()))
            .collect(),
    };
    let mut forwarders = Vec::new();
    for added in hierarchy.iter().filter(|entry| entry.depth != 0) {
        if inherited
            .iter()
            .any(|entry| entry.classifier == added.classifier)
        {
            continue;
        }
        let Some(interface) = source
            .classifier(added.classifier)
            .filter(|classifier| classifier.is_interface())
        else {
            continue;
        };
        for name in &interface.declared_callable_order {
            for obligation in
                override_plans::overridable_declared_functions(source, added.applied.get(), name)
            {
                selection.function(classifier, name, &obligation, &mut forwarders);
            }
            for obligation in
                override_plans::declared_member_properties(source, added.applied.get(), name)
            {
                selection.property(classifier, name, &obligation, added.depth, &mut forwarders);
            }
        }
    }
    forwarders
}

/// The superclass of `classifier`, where it or a class above it delegates an interface.
fn delegating_superclass(
    index: &ResolvedModuleIndex,
    classifier: DeclarationId,
) -> Option<TypeName> {
    let chain = index.superclass_chain(classifier)?;
    chain
        .iter()
        .any(|&class| {
            index
                .classifier_declaration(class)
                .and_then(|declaration| index.classifier_header(declaration))
                .is_some_and(|header| !header.interface_delegations.is_empty())
        })
        .then(|| chain[0])
}

struct Selection<'a> {
    source: &'a dyn SymbolSource,
    index: &'a ResolvedModuleIndex,
    superclass: TypeName,
    /// The inheriting class applied to its own type parameters.
    root: Ty,
    hierarchy: Vec<(TypeName, Ty)>,
}

impl Selection<'_> {
    fn applied(&self, owner: TypeName) -> Option<Ty> {
        self.hierarchy
            .iter()
            .find(|(classifier, _)| *classifier == owner)
            .map(|&(_, applied)| applied)
    }

    /// Every member the superclasses' delegations forward, nearest superclass first.
    fn forwarded(
        &self,
    ) -> impl Iterator<
        Item = (
            ResolvedDelegatedMemberId,
            TypeName,
            &ResolvedDelegatedMember,
        ),
    > {
        let chain = self
            .index
            .classifier_declaration(self.superclass)
            .and_then(|declaration| self.index.superclass_chain(declaration))
            .unwrap_or_default();
        std::iter::once(self.superclass)
            .chain(chain.iter().copied())
            .filter_map(|class| {
                let declaration = self.index.classifier_declaration(class)?;
                Some((
                    declaration,
                    class,
                    self.index.classifier_header(declaration)?,
                ))
            })
            .flat_map(|(classifier, class, header)| {
                header.interface_delegations.iter().zip(0..).flat_map(
                    move |(delegation, ordinal)| {
                        delegation.members.iter().zip(0..).map(move |(member, at)| {
                            let id = ResolvedDelegatedMemberId {
                                classifier,
                                delegation: ordinal,
                                member: at,
                            };
                            (id, class, member)
                        })
                    },
                )
            })
    }

    fn function(
        &self,
        classifier: DeclarationId,
        name: &str,
        obligation: &FunctionInfo,
        forwarders: &mut Vec<ResolvedInheritedForwarder>,
    ) {
        let Some(target) = override_plans::function_target(self.index, obligation) else {
            return;
        };
        if self
            .index
            .function_overrides(classifier)
            .iter()
            .any(|edge| edge.overridden == target)
        {
            return;
        }
        let selected = self.forwarded().find_map(|(id, owner, member)| {
            let ResolvedDelegatedMember::Function(function) = member else {
                return None;
            };
            (&*function.name == name
                && function.overridden.iter().any(|declaration| {
                    self.index
                        .function_forwarder(self.superclass, declaration.target)
                        == Some(id)
                        && self.function_implements(
                            (declaration.owner, declaration.target),
                            name,
                            obligation,
                        )
                }))
            .then_some((id, owner))
        });
        let Some((forwarder, owner)) = selected else {
            return;
        };
        let Some(declaration) =
            delegated_function_declaration(self.source, self.index, self.root, obligation)
        else {
            return;
        };
        if let Some(ResolvedInheritedForwarderDeclarations::Function(overridden)) = forwarders
            .iter_mut()
            .find(|known| known.forwarder == forwarder)
            .map(|known| &mut known.overridden)
        {
            overridden.push(declaration);
            return;
        }
        forwarders.push(ResolvedInheritedForwarder {
            forwarder,
            owner,
            overridden: ResolvedInheritedForwarderDeclarations::Function(vec![declaration]),
        });
    }

    /// Whether the member a forwarder answers as `declaration` overrides `obligation`, both seen
    /// from the inheriting class.
    fn function_implements(
        &self,
        (owner, target): (TypeName, ResolvedFunctionOverrideTarget),
        name: &str,
        obligation: &FunctionInfo,
    ) -> bool {
        let Some(applied) = self.applied(owner) else {
            return false;
        };
        let Some(result) = applied_function_result(self.source, self.index, self.root, obligation)
            .map(|result| canonical_formals(obligation, result))
        else {
            return false;
        };
        override_plans::overridable_declared_functions(self.source, applied, name)
            .iter()
            .filter(|function| {
                override_plans::function_target(self.index, function) == Some(target)
            })
            .any(|function| {
                crate::symbol_resolver::function_override_input_slots_match(
                    self.source,
                    obligation,
                    function,
                ) && applied_function_result(self.source, self.index, self.root, function)
                    .map(|forwarded| canonical_formals(function, forwarded))
                    .is_some_and(|forwarded| {
                        crate::symbol_resolver::resolution_subtype(self.source, forwarded, result)
                    })
            })
    }

    fn property(
        &self,
        classifier: DeclarationId,
        name: &str,
        obligation: &PropertyInfo,
        depth: u32,
        forwarders: &mut Vec<ResolvedInheritedForwarder>,
    ) {
        let Some(declared) = override_plans::property_declaration(self.index, obligation) else {
            return;
        };
        if self
            .index
            .property_overrides(classifier)
            .iter()
            .any(|edge| edge.overridden == declared.target)
        {
            return;
        }
        let Some((_, applied_ty)) =
            applied_property_signature(self.source, self.index, self.root, obligation)
        else {
            return;
        };
        let selected = self.forwarded().find_map(|(id, owner, member)| {
            let ResolvedDelegatedMember::Property(property) = member else {
                return None;
            };
            (&*property.name == name
                && (obligation.setter.is_none() || property.setter.is_some())
                && property.overridden.iter().any(|declaration| {
                    lookup(declaration).is_some_and(|target| {
                        self.index.property_forwarder(self.superclass, target) == Some(id)
                    }) && self.property_implements(declaration, name, obligation)
                }))
            .then_some((id, owner))
        });
        let Some((forwarder, owner)) = selected else {
            return;
        };
        let Some(declaration) = delegated_property_declaration(
            &declared,
            obligation,
            applied_ty,
            PropertySlotRole {
                setter_value: override_plans::setter_value(obligation),
                interface: true,
                depth,
            },
        ) else {
            return;
        };
        if let Some(ResolvedInheritedForwarderDeclarations::Property(overridden)) = forwarders
            .iter_mut()
            .find(|known| known.forwarder == forwarder)
            .map(|known| &mut known.overridden)
        {
            overridden.push(declaration);
            return;
        }
        forwarders.push(ResolvedInheritedForwarder {
            forwarder,
            owner,
            overridden: ResolvedInheritedForwarderDeclarations::Property(vec![declaration]),
        });
    }

    /// As [`Self::function_implements`]: one receiver, the same contexts, and a type the
    /// obligation's readers accept, or exactly its own where it can be written.
    fn property_implements(
        &self,
        declaration: &ResolvedDelegatedPropertyDeclaration,
        name: &str,
        obligation: &PropertyInfo,
    ) -> bool {
        let signature = |property: &PropertyInfo| {
            let (contexts, ty) =
                applied_property_signature(self.source, self.index, self.root, property)?;
            let receiver = applied_property_receiver(self.source, self.index, self.root, property);
            Some((contexts, receiver, ty))
        };
        let Some((contexts, receiver, wanted)) = signature(obligation) else {
            return false;
        };
        let equivalent = |left, right| override_plans::equivalent(self.source, left, right);
        self.applied(declaration.owner)
            .into_iter()
            .flat_map(|applied| {
                override_plans::declared_member_properties(self.source, applied, name)
            })
            .filter(|property| {
                override_plans::property_declaration(self.index, property)
                    .is_some_and(|declared| declared.target == declaration.target)
            })
            .filter_map(|property| signature(&property))
            .any(|(own_contexts, own_receiver, forwarded)| {
                own_contexts.len() == contexts.len()
                    && own_contexts
                        .iter()
                        .zip(&contexts)
                        .all(|(&left, &right)| equivalent(left, right))
                    && match (own_receiver, receiver) {
                        (Some(left), Some(right)) => equivalent(left, right),
                        (None, None) => true,
                        _ => false,
                    }
                    && if obligation.setter.is_some() {
                        equivalent(forwarded, wanted)
                    } else {
                        crate::symbol_resolver::resolution_subtype(self.source, forwarded, wanted)
                    }
            })
    }
}

/// The identity a property declaration is looked up by.
fn lookup(declaration: &ResolvedDelegatedPropertyDeclaration) -> Option<DelegatedPropertyLookup> {
    match declaration.target {
        ResolvedPropertyOverrideTarget::Module(property) => {
            Some(DelegatedPropertyLookup::Module(property))
        }
        ResolvedPropertyOverrideTarget::External(_) => declaration
            .external_property
            .map(DelegatedPropertyLookup::External),
    }
}

/// `ty` with the function's own type parameters renamed by position, so two generic members
/// compare up to the names of their type parameters.
fn canonical_formals(function: &FunctionInfo, ty: Ty) -> Ty {
    let formals = function
        .generic_sig
        .as_ref()
        .map(|signature| signature.formals.as_slice())
        .unwrap_or_default();
    crate::types::ty_canonicalize_params(ty, formals)
}
