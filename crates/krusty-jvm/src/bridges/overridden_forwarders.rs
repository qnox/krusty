//! The members a class overrides, as bridge derivation reads them: the declarations its override
//! edges name, and the forwarders its superclasses generate for those declarations. A forwarder is
//! a method of its class with a signature of its own (`put(int): Object` for `Cell<Int>`'s
//! `put(value: T): Any`), so an override of the member replaces it too, and a call through the
//! superclass names it.

use std::borrow::Cow;

use krusty::fir::ResolvedDelegatedMember;
use krusty::ir::{IrFile, IrForwarderResults, IrFunctionOverride, IrPropertyOverride};
use krusty::types::{Ty, TypeName};

use super::{BridgeTargetClass, SuperclassSources};
use crate::collection_boxed_parameters::{
    is_int_carried_parameter, overrides_int_boxed_collection_declaration,
};
use crate::override_results::boxed_forwarder_result;

/// One overridden member.
pub(super) struct Overridden<'e, E: Clone> {
    pub(super) edge: Cow<'e, E>,
    /// What the member returns where it is a superclass's forwarder, `None` for a declaration. The
    /// edge's declared parameters are then the forwarder's, which is named as the implementation
    /// is and has no other fact of the declaration it forwards.
    pub(super) forwarder_result: Option<Ty>,
}

/// The functions `target` overrides.
pub(super) fn functions<'e>(
    ir: &IrFile,
    target: &BridgeTargetClass<'e>,
    superclasses: &SuperclassSources<'_>,
) -> Vec<Overridden<'e, IrFunctionOverride>> {
    let mut overridden = declarations(target.function_overrides);
    for &superclass in target.superclass_chain {
        let forwarders = superclasses.forwarding_functions(ir, superclass);
        for edge in target.function_overrides {
            if edge.implementation_owner != target.fq_name {
                continue;
            }
            let Some(forwarder) = forwarders
                .iter()
                .find(|forwarder| forwarder.overridden == edge.overridden)
            else {
                continue;
            };
            let realized = || {
                forwarders.iter().filter(|other| {
                    other.implementation == forwarder.implementation
                        && other.implementation_function == forwarder.implementation_function
                })
            };
            let mut parameters = forwarder.implementation_parameters.clone();
            if let [parameter] = parameters.as_mut_slice() {
                if is_int_carried_parameter(ir, *parameter)
                    && realized().any(|declaration| {
                        overrides_int_boxed_collection_declaration(
                            superclasses.classpath,
                            declaration.overridden_owner,
                            &declaration.name,
                            &declaration.declared_parameters,
                            declaration.declared_result,
                        )
                    })
                {
                    *parameter = Ty::nullable(*parameter);
                }
            }
            let mut result = forwarder.implementation_result;
            if !forwarder.suspend {
                result = physical_result(
                    result,
                    realized().map(|declaration| declaration.declared_result),
                );
            }
            overridden.push(Overridden {
                edge: Cow::Owned(IrFunctionOverride {
                    overridden_owner: superclass,
                    overridden_is_interface: false,
                    collection_barrier: None,
                    declared_parameters: parameters,
                    declared_result: forwarder.implementation_result,
                    overridden_parameter_identities: forwarder
                        .implementation_parameter_identities
                        .clone(),
                    ..edge.clone()
                }),
                forwarder_result: Some(result),
            });
        }
    }
    overridden
}

/// The properties `target` overrides.
pub(super) fn properties<'e>(
    ir: &IrFile,
    target: &BridgeTargetClass<'e>,
    superclasses: &SuperclassSources<'_>,
) -> Vec<Overridden<'e, IrPropertyOverride>> {
    let mut overridden = declarations(target.property_overrides);
    for &superclass in target.superclass_chain {
        let forwarders = superclasses.forwarding_properties(ir, superclass);
        for edge in target.property_overrides {
            if edge.implementation_owner != target.fq_name {
                continue;
            }
            let Some(forwarder) = forwarders
                .iter()
                .find(|forwarder| forwarder.overridden == edge.overridden)
            else {
                continue;
            };
            let realized = forwarders.iter().filter(|other| {
                other.implementation == forwarder.implementation
                    && other.implementation_getter == forwarder.implementation_getter
            });
            overridden.push(Overridden {
                edge: Cow::Owned(IrPropertyOverride {
                    overridden_owner: superclass,
                    overridden_is_interface: false,
                    declared_type: forwarder.implementation_type,
                    declared_receiver: forwarder.implementation_receiver,
                    overridden_setter_value: forwarder
                        .implementation_mutable
                        .then(|| forwarder.overridden_setter_value.clone())
                        .flatten(),
                    ..edge.clone()
                }),
                forwarder_result: Some(physical_result(
                    forwarder.implementation_type,
                    realized.map(|declaration| declaration.declared_type),
                )),
            });
        }
    }
    overridden
}

fn declarations<E: Clone>(edges: &[E]) -> Vec<Overridden<'_, E>> {
    edges
        .iter()
        .map(|edge| Overridden {
            edge: Cow::Borrowed(edge),
            forwarder_result: None,
        })
        .collect()
}

/// `result`, or its wrapper where a declaration the forwarder realizes returns a reference.
fn physical_result(result: Ty, overridden: impl Iterator<Item = Ty>) -> Ty {
    let boxed = boxed_forwarder_result(&IrForwarderResults {
        declared: result,
        overridden: overridden.collect(),
    });
    match boxed {
        Some(_) => Ty::nullable(result),
        None => result,
    }
}

impl SuperclassSources<'_> {
    /// The edges of the functions `class` generates for its interface delegations: this file's
    /// where it declares the class, the declaration records of another file of the module otherwise.
    /// A class of a dependency has its forwarders among its declared members.
    fn forwarding_functions(&self, ir: &IrFile, class: TypeName) -> Vec<IrFunctionOverride> {
        if ir.class_id_by_name(class).is_some() {
            return ir
                .function_overrides
                .get(&class)
                .into_iter()
                .flatten()
                .filter(|edge| {
                    edge.implementation_owner == class
                        && edge.implementation_function.is_some_and(|function| {
                            ir.interface_delegation_origins.contains_key(&function)
                        })
                })
                .cloned()
                .collect();
        }
        self.delegated_members(class)
            .filter_map(|member| match member {
                ResolvedDelegatedMember::Function(function) => Some(function),
                ResolvedDelegatedMember::Property(_) => None,
            })
            .flat_map(|function| IrFunctionOverride::from_delegated_function(class, function, None))
            .collect()
    }

    /// As [`Self::forwarding_functions`], for the properties.
    fn forwarding_properties(&self, ir: &IrFile, class: TypeName) -> Vec<IrPropertyOverride> {
        if ir.class_id_by_name(class).is_some() {
            return ir
                .property_overrides
                .get(&class)
                .into_iter()
                .flatten()
                .filter(|edge| {
                    edge.implementation_owner == class
                        && edge.implementation_getter.is_some_and(|function| {
                            ir.interface_delegation_origins.contains_key(&function)
                        })
                })
                .cloned()
                .collect();
        }
        self.delegated_members(class)
            .filter_map(|member| match member {
                ResolvedDelegatedMember::Property(property) => Some(property),
                ResolvedDelegatedMember::Function(_) => None,
            })
            .flat_map(|property| {
                IrPropertyOverride::from_delegated_property(class, property, None, None)
            })
            .collect()
    }

    fn delegated_members(&self, class: TypeName) -> impl Iterator<Item = &ResolvedDelegatedMember> {
        self.module
            .source_class_members(class)
            .into_iter()
            .flat_map(|members| members.interface_delegations.iter())
            .flat_map(|delegation| delegation.members.iter())
    }
}
