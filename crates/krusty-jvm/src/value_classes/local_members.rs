//! Members of classes declared in executable code. kotlinc gives such a member the value-class hash
//! only when it overrides another declaration; otherwise it keeps its source name.

use super::member_names::{vc_mangle, vc_member_impl_name, ValueClassNames};
use crate::property_references::PropertyReferenceRealizations;
use krusty::fir::ResolvedPropertyOverrideTarget;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{
    ClassId, FunId, IrFile, IrLocalPropertyLayout, IrPropertyImplementation, IrPropertyOverride,
    JvmAccessorSide,
};
use krusty::types::{Ty, TypeName};

/// The functions and default property accessors of this file that override a declaration.
pub(super) struct LocalMembers {
    functions: HashSet<FunId>,
    accessors: HashSet<(ClassId, u32, JvmAccessorSide)>,
}

impl LocalMembers {
    pub(super) fn of(ir: &IrFile) -> Self {
        let mut members = Self {
            functions: HashSet::default(),
            accessors: HashSet::default(),
        };
        for edge in ir.function_overrides.values().flatten() {
            members
                .functions
                .extend(crate::bridges::implementation_function(ir, edge));
        }
        for edge in ir.property_overrides.values().flatten() {
            members.add_property(ir, edge);
        }
        members
    }

    /// A `var` overriding a `val` overrides only with its getter.
    fn add_property(&mut self, ir: &IrFile, edge: &IrPropertyOverride) {
        let setter_overrides = edge.overridden_setter_value.is_some();
        self.functions.extend(edge.implementation_getter);
        self.functions
            .extend(edge.implementation_setter.filter(|_| setter_overrides));
        let (member, getter, setter) = match edge.implementation {
            IrPropertyImplementation::Checked(ResolvedPropertyOverrideTarget::Module(property)) => {
                match ir.local_property_layouts.get(&property) {
                    Some(IrLocalPropertyLayout::Member {
                        class,
                        property,
                        getter,
                        setter,
                        ..
                    }) => (Some((*class, *property)), *getter, *setter),
                    Some(IrLocalPropertyLayout::MemberExtension { getter, setter, .. }) => {
                        (None, Some(*getter), *setter)
                    }
                    _ => return,
                }
            }
            IrPropertyImplementation::Lexical { owner, property } => {
                let class = ir.class_id_by_name(owner);
                (class.map(|class| (class, property)), None, None)
            }
            IrPropertyImplementation::Checked(_) => return,
        };
        self.functions.extend(getter);
        self.functions.extend(setter.filter(|_| setter_overrides));
        if let Some((class, property)) = member {
            self.accessors
                .insert((class, property, JvmAccessorSide::Getter));
            if setter_overrides {
                self.accessors
                    .insert((class, property, JvmAccessorSide::Setter));
            }
        }
    }

    /// The functions of this file that keep their source names.
    pub(super) fn functions_keeping_source_names(&self, ir: &IrFile) -> HashSet<FunId> {
        (0..ir.functions.len() as FunId)
            .filter(|&function| {
                ir.functions[function as usize]
                    .dispatch_receiver
                    .and_then(|owner| ir.class_id_by_name(owner))
                    .is_some_and(|class| is_local(ir, class))
                    && !self.functions.contains(&function)
            })
            .collect()
    }

    pub(super) fn accessor_keeps_source_name(
        &self,
        ir: &IrFile,
        class: ClassId,
        property: u32,
        side: JvmAccessorSide,
    ) -> bool {
        is_local(ir, class) && !self.accessors.contains(&(class, property, side))
    }
}

/// Which accessors of a referenced property keep their source names, as their declarations do.
#[derive(Clone, Copy, Default)]
pub(super) struct ReferencedAccessors {
    pub(super) getter: bool,
    pub(super) setter: bool,
}

/// The decision for each property reference class of this file.
pub(super) fn referenced_accessors(
    ir: &IrFile,
    realizations: &PropertyReferenceRealizations,
) -> HashMap<TypeName, ReferencedAccessors> {
    let local = LocalMembers::of(ir);
    let functions = local.functions_keeping_source_names(ir);
    ir.classes
        .iter()
        .filter_map(|class| {
            let realization = realizations.get(class.fq_name)?;
            let keeps = |function: Option<FunId>, side| match realization.declared_member {
                Some((class, property)) => {
                    local.accessor_keeps_source_name(ir, class, property, side)
                }
                // A member extension property has accessor functions and no property slot.
                None => function.is_some_and(|function| functions.contains(&function)),
            };
            let accessors = ReferencedAccessors {
                getter: keeps(realization.getter_function, JvmAccessorSide::Getter),
                setter: keeps(realization.setter_function, JvmAccessorSide::Setter),
            };
            Some((class.fq_name, accessors))
        })
        .collect()
}

/// A declared function as naming sees it: its declared signature and the facts that pick its name.
pub(super) struct DeclaredFunction<'a> {
    pub(super) name: &'a str,
    pub(super) parameters: &'a [Ty],
    pub(super) result: &'a Ty,
    /// A property accessor already named from its declared signature, before it gained the carrier.
    pub(super) accessor: bool,
    /// Realized as a static method over a value class's carrier.
    pub(super) over_carrier: bool,
    pub(super) keeps_source_name: bool,
    pub(super) is_file_class: bool,
    pub(super) suspend: bool,
}

impl DeclaredFunction<'_> {
    pub(super) fn jvm_name(&self, under: &(impl ValueClassNames + ?Sized)) -> String {
        if self.accessor {
            self.name.to_owned()
        } else if self.over_carrier {
            vc_member_impl_name(self.name, self.parameters, self.result, under, self.suspend)
        } else if self.keeps_source_name {
            self.name.to_string()
        } else {
            vc_mangle(
                self.name,
                self.parameters,
                self.result,
                under,
                self.is_file_class,
                self.suspend,
            )
        }
    }
}

/// A class the source declares in executable code. A generated lambda or reference class is local
/// too, but its members implement an interface and record no override edge.
fn is_local(ir: &IrFile, class: ClassId) -> bool {
    let class = &ir.classes[class as usize];
    class.is_source_declared && krusty::metadata::local_classifiers::is_local(ir, class)
}
