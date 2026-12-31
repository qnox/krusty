//! The default bodies a file's interfaces declare. An interface has no layout for a later file of
//! the module to read, so a backend that compiles file by file records these, by the member's
//! checked identity, for that file's `super` calls to enter.

use crate::fir::{CallableId, PropertyId};
use crate::ir::{ClassId, ClassOwnership, FunId, IrFile, IrLocalPropertyLayout};

/// The checked identity of a member an interface may give a default body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InterfaceMember {
    Function(CallableId),
    Getter(PropertyId),
    Setter(PropertyId),
}

/// Every member with a body that an interface this file declares has, with its function.
pub fn interface_default_bodies(ir: &IrFile) -> Vec<(InterfaceMember, FunId)> {
    let declared_here = |class: ClassId| {
        let declaration = &ir.classes[class as usize];
        declaration.is_interface
            && declaration.ownership != ClassOwnership::EarlierUnit
            && !declaration.is_local_class
            && !declaration.is_anonymous_object
            && !super::is_declared_in_executable_code(ir, class)
    };
    let functions = ir
        .checked_callable_functions
        .iter()
        .filter_map(|(&callable, &function)| {
            let owner = ir.functions[function as usize].dispatch_receiver?;
            declared_here(ir.class_id_by_name(owner)?)
                .then_some((InterfaceMember::Function(callable), function))
        });
    let accessors = ir
        .local_property_layouts
        .iter()
        .filter_map(|(&property, layout)| match layout {
            IrLocalPropertyLayout::Member {
                class,
                property: index,
                ..
            } if declared_here(*class) => {
                let declared = &ir.classes[*class as usize].properties[*index as usize];
                Some([
                    declared
                        .getter
                        .map(|function| (InterfaceMember::Getter(property), function)),
                    declared
                        .setter
                        .map(|function| (InterfaceMember::Setter(property), function)),
                ])
            }
            _ => None,
        })
        .flatten()
        .flatten();
    functions
        .chain(accessors)
        .filter(|&(_, function)| ir.functions[function as usize].body.is_some())
        .collect()
}
