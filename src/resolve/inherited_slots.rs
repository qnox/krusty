//! The members a class inherits for one callable slot, without overriding them.
//!
//! A class's supertypes can declare the same function or property several times: along one
//! inheritance chain (each declaration overrides the one before it) and across unrelated
//! supertypes (which the class must reconcile). A slot is one function signature or one property
//! name, and its specific members are the declarations no other declaration of the slot overrides:
//! the members kotlinc's fake override for the class stands for.

use super::Checker;
use crate::ast::ClassDecl;
use crate::libraries::{FunctionInfo, PropKind, PropertyInfo};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName, Visibility};

/// One declaration of an inherited slot, as its own classifier sees it.
pub(super) struct InheritedMember {
    pub(super) owner: TypeName,
    pub(super) in_interface: bool,
    pub(super) is_abstract: bool,
    pub(super) visibility: Visibility,
}

/// A function signature or a property that the class's supertypes declare.
pub(super) struct InheritedSlot {
    pub(super) name: String,
    pub(super) is_property: bool,
    /// The declarations no other declaration of the slot overrides, in hierarchy order.
    pub(super) members: Vec<InheritedMember>,
}

impl Checker<'_> {
    /// The inherited slots of `declaration` that its supertypes declare more than once. A property
    /// name or function signature the class declares itself is left out: the class overrides it.
    pub(super) fn inherited_slots(
        &self,
        declaration: &ClassDecl,
        receiver: Ty,
    ) -> Vec<InheritedSlot> {
        let source = self.fed_source();
        let hierarchy = crate::symbol_resolver::applied_hierarchy(&source, receiver);
        // The members of a delegated interface are implemented by the class's own forwarders.
        let Some(delegated) = self.delegated_owners(declaration, receiver) else {
            return Vec::new();
        };
        // A supertype that already holds several of a slot's members reconciles them itself, so
        // its subclasses inherit that fake override instead of the members.
        let direct_supertype_hierarchies =
            <Self as crate::assignable::TypeOracle>::direct_supertypes(self, receiver)
                .into_iter()
                .map(|supertype| {
                    crate::symbol_resolver::applied_hierarchy(&source, supertype)
                        .into_iter()
                        .map(|(owner, _, _)| owner)
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
        // A supertype that already holds several of a slot's members reconciles them itself: the
        // class inherits that supertype's one fake override, not the members.
        let collapse = |members: Vec<InheritedMember>| {
            let mut members = members;
            for hierarchy in &direct_supertype_hierarchies {
                let (reconciled, mut rest): (Vec<_>, Vec<_>) = members
                    .into_iter()
                    .partition(|member| hierarchy.contains(&member.owner));
                match reconciled.len() {
                    0 | 1 => rest.extend(reconciled),
                    _ => rest.push(InheritedMember {
                        // kotlinc names the supertype whose fake override reconciles them.
                        owner: hierarchy[0],
                        in_interface: reconciled.iter().all(|member| member.in_interface),
                        is_abstract: reconciled.iter().all(|member| member.is_abstract),
                        visibility: reconciled[0].visibility,
                    }),
                }
                members = rest;
            }
            members
        };
        let mut names = hierarchy
            .iter()
            .filter_map(|(owner, _, _)| source.classifier(*owner))
            .flat_map(|classifier| {
                classifier
                    .declared_callables
                    .keys()
                    .map(|name| name.to_string())
                    .collect::<Vec<_>>()
            })
            .filter(|name| {
                !declaration
                    .methods
                    .iter()
                    .any(|method| &method.name == name)
                    && !declaration
                        .body_props
                        .iter()
                        .any(|property| &property.name == name)
                    && !declaration
                        .props
                        .iter()
                        .any(|parameter| parameter.is_property && &parameter.name == name)
            })
            .collect::<Vec<_>>();
        names.sort();
        names.dedup();
        let supertypes_of = |owner: TypeName| {
            crate::symbol_resolver::applied_hierarchy(&source, Ty::obj_name(owner))
                .into_iter()
                .map(|(owner, _, _)| owner)
                .collect::<Vec<_>>()
        };
        let in_interface = |owner: TypeName| {
            source
                .classifier(owner)
                .is_some_and(|classifier| classifier.is_interface())
        };
        // A forwarder implements a delegated interface's members and hides the overrides of them
        // that other supertypes declare.
        let implemented_by_delegation = |members: &[InheritedMember]| {
            members.iter().any(|member| {
                delegated.hierarchy.contains(&member.owner)
                    || supertypes_of(member.owner)
                        .iter()
                        .any(|owner| delegated.interfaces.contains(owner))
            })
        };
        let mut slots = Vec::new();
        for name in names {
            // Each classifier's own declarations as that classifier sees them through the applied
            // hierarchy; the merged member view hides an abstract declaration behind the
            // implementation that satisfies it.
            let declared = |applied: Ty| {
                crate::symbol_resolver::declared_member_declarations(&source, applied, &name)
                    .into_parts()
            };
            let functions = hierarchy
                .iter()
                .flat_map(|(_, applied, _)| declared(*applied).0.overloads)
                .filter(|function| function.visibility != Visibility::Private)
                .collect::<Vec<_>>();
            let mut groups: Vec<Vec<&FunctionInfo>> = Vec::new();
            for function in &functions {
                match groups.iter_mut().find(|group| {
                    group[0].semantic_params().len() == function.semantic_params().len()
                        && crate::symbol_resolver::function_override_input_slots_match(
                            &source, group[0], function,
                        )
                }) {
                    Some(group) => group.push(function),
                    None => groups.push(vec![function]),
                }
            }
            for group in groups {
                let members = group
                    .iter()
                    .filter(|member| {
                        !group.iter().any(|other| {
                            let other = declaring_function_owner(other);
                            other != declaring_function_owner(member)
                                && supertypes_of(other).contains(&declaring_function_owner(member))
                        })
                    })
                    .map(|member| {
                        let owner = declaring_function_owner(member);
                        InheritedMember {
                            owner,
                            in_interface: in_interface(owner),
                            is_abstract: member.flags.is_abstract,
                            visibility: member.visibility,
                        }
                    })
                    .collect::<Vec<_>>();
                let members = collapse(one_per_declaration(members));
                if members.len() > 1 && !implemented_by_delegation(&members) {
                    slots.push(InheritedSlot {
                        name: name.clone(),
                        is_property: false,
                        members,
                    });
                }
            }
            let properties = hierarchy
                .iter()
                .flat_map(|(_, applied, _)| declared(*applied).1.overloads)
                .filter(|property| {
                    // A synthetic property over a Java accessor (`isEmpty()`) is a use-site view
                    // of that method, not a property a class overrides.
                    property.kind == PropKind::Member
                        && !property.accessor_derived()
                        && property.visibility != Visibility::Private
                })
                .collect::<Vec<_>>();
            let members = properties
                .iter()
                .filter(|member| {
                    !properties.iter().any(|other| {
                        other.owner != member.owner
                            && supertypes_of(other.owner).contains(&member.owner)
                    })
                })
                .map(|member: &PropertyInfo| InheritedMember {
                    owner: member.owner,
                    in_interface: in_interface(member.owner),
                    is_abstract: member.getter.is_abstract,
                    visibility: member.visibility,
                })
                .collect::<Vec<_>>();
            let members = collapse(one_per_declaration(members));
            if members.len() > 1 && !implemented_by_delegation(&members) {
                slots.push(InheritedSlot {
                    name: name.clone(),
                    is_property: true,
                    members,
                });
            }
        }
        slots
    }
}

/// The interfaces `declaration` delegates and everything they inherit.
struct DelegatedInterfaces {
    interfaces: crate::fx_hash::HashSet<TypeName>,
    hierarchy: crate::fx_hash::HashSet<TypeName>,
}

impl Checker<'_> {
    /// The interfaces `declaration` implements by delegation, or `None` when the delegation
    /// cannot be resolved.
    fn delegated_owners(
        &self,
        declaration: &ClassDecl,
        receiver: Ty,
    ) -> Option<DelegatedInterfaces> {
        let mut delegated = DelegatedInterfaces {
            interfaces: crate::fx_hash::HashSet::default(),
            hierarchy: crate::fx_hash::HashSet::default(),
        };
        if declaration.interface_delegations.is_empty() {
            return Some(delegated);
        }
        let source = self.fed_source();
        let index = self.resolved_index?;
        let owner = match receiver.kind() {
            crate::types::TyKind::Obj(owner, _) => owner,
            _ => return None,
        };
        let header = index.classifier_header(index.classifier_declaration(owner)?)?;
        for delegation in &header.interface_delegations {
            let interface = delegation.interface.get();
            if let crate::types::TyKind::Obj(owner, _) = interface.kind() {
                delegated.interfaces.insert(owner);
            }
            delegated.hierarchy.extend(
                crate::symbol_resolver::applied_hierarchy(&source, interface)
                    .into_iter()
                    .map(|(owner, _, _)| owner),
            );
        }
        Some(delegated)
    }
}

fn declaring_function_owner(function: &FunctionInfo) -> TypeName {
    function
        .callable
        .declaration_owner
        .map_or(function.callable.owner, |owner| owner.name())
}

/// A library's mapped types declare one member twice (`kotlin.collections.Map` and
/// `java.util.Map`): faces of one JVM class are one declaration, and the Kotlin face states its
/// modality while the JVM method is only its realization.
fn one_per_declaration(members: Vec<InheritedMember>) -> Vec<InheritedMember> {
    let mut kept: Vec<InheritedMember> = Vec::new();
    for member in members {
        match kept.iter_mut().find(|earlier| {
            crate::jvm::jvm_class_map::type_names_map_to_same_jvm_internal(
                earlier.owner,
                member.owner,
            )
        }) {
            Some(earlier) => earlier.is_abstract |= member.is_abstract,
            None => kept.push(member),
        }
    }
    kept
}
