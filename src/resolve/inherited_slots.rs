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
        // Only declarations of this module are reconciled: a library's mapped types declare one
        // member more than once (`kotlin.collections.Map` and `java.util.Map`).
        let in_source = |owner: TypeName| {
            self.resolved_type_name(owner)
                .is_some_and(|shape| shape.source_file.is_some())
        };
        let reconciled_below = |members: &[InheritedMember]| {
            direct_supertype_hierarchies.iter().any(|hierarchy| {
                members
                    .iter()
                    .filter(|member| hierarchy.contains(&member.owner))
                    .count()
                    > 1
            })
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
                if members.len() > 1
                    && members.iter().all(|member| in_source(member.owner))
                    && !reconciled_below(&members)
                {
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
                    property.kind == PropKind::Member && property.visibility != Visibility::Private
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
            if members.len() > 1
                && members.iter().all(|member| in_source(member.owner))
                && !reconciled_below(&members)
            {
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

fn declaring_function_owner(function: &FunctionInfo) -> TypeName {
    function
        .callable
        .declaration_owner
        .map_or(function.callable.owner, |owner| owner.name())
}
