//! Which member a method or property accessor is, and what it overrides, read off the checked
//! override edges common lowering recorded — never matched by name.

use crate::fx_hash::HashMap;

use crate::fir::{ResolvedFunctionOverrideTarget, ResolvedPropertyOverrideTarget};
use crate::ir::{ClassId, FunId, IrClass, IrFile, IrPropertyImplementation};
use crate::types::{any_member::AnyMember, Ty};

use super::module_interfaces::ModuleInterfaces;
use super::{AccessorRole, SlotKey, Unsupported};

/// Whether a member this unit adds to a class an earlier unit laid out is called directly, by its
/// own symbol. The earlier unit's table holds none of the members added here, so only a member no
/// subclass can override may skip it: the members of a final class. An open or abstract class's
/// added member keeps the ordinary slot path, which a call through a subclass's override needs.
pub(crate) fn is_added_to_a_final_earlier_unit_class(class: &IrClass) -> bool {
    class.ownership == crate::ir::ClassOwnership::EarlierUnit
        && !class.is_open
        && !class.is_abstract
        && !class.is_interface
        && !class.is_sealed
}

/// The fixed `kotlin.Any` slot an override edge's overridden declaration occupies, read from
/// the declaration's own signature rather than from a role copied onto the edge.
pub(crate) fn any_slot(name: &str, parameters: &[Ty], result: Ty) -> Option<u32> {
    AnyMember::declared_by_any(name, None, parameters, result).map(AnyMember::slot)
}

pub(crate) fn property_name(ir: &IrFile, target: impl Into<IrPropertyImplementation>) -> String {
    use IrPropertyImplementation::{Checked, Lexical};
    match target.into() {
        Checked(ResolvedPropertyOverrideTarget::Module(property)) => ir
            .checked_properties
            .get(&property)
            .map(|property| property.name.clone())
            .unwrap_or_else(|| format!("property#{}", property.raw())),
        Checked(ResolvedPropertyOverrideTarget::External(property)) => {
            format!("external-property#{}", property.raw())
        }
        Lexical { owner, property } => lexical_property(ir, owner, property)
            .map(|property| property.name.clone())
            .unwrap_or_else(|| format!("lexical-property#{property}")),
    }
}

fn lexical_property(
    ir: &IrFile,
    owner: crate::types::TypeName,
    property: u32,
) -> Option<&crate::ir::IrProperty> {
    let class = ir.class_id_by_name(owner)?;
    ir.classes[class as usize].properties.get(property as usize)
}

/// Whether any class in this file hands this exact property to an interface it implements.
/// Such a property is reached through the interface's number and so has to dispatch, even where
/// the declaration is neither `open` nor an override — the class that implements the interface
/// declares nothing of its own.
pub(crate) fn implements_an_interface(ir: &IrFile, target: IrPropertyImplementation) -> bool {
    ir.property_overrides
        .values()
        .flatten()
        .any(|edge| edge.overridden_is_interface && edge.implementation == target)
}

/// The stable property identity attached to one class-property coordinate by common lowering.
pub fn local_property_target(
    ir: &IrFile,
    owner: ClassId,
    property: usize,
) -> Option<IrPropertyImplementation> {
    // The copy retains the declaration's PropertyId; the common projection authenticates its
    // source chain and property ordinal, then supplies this copy's storage/accessor coordinate.
    if let Some(target) = ir.local_property_layouts.keys().find_map(|identity| {
        match ir
            .property_layout_for_class(*identity, owner)
            .ok()
            .flatten()
        {
            Some(crate::ir::IrLocalPropertyLayout::Member {
                class,
                property: index,
                ..
            }) if class == owner
                && usize::try_from(index).expect("a property index fits usize") == property =>
            {
                Some(ResolvedPropertyOverrideTarget::Module(*identity).into())
            }
            _ => None,
        }
    }) {
        return Some(target);
    }

    // Interface delegation generates an accessor body and an `IrProperty`, but no new source
    // property declaration: its exact declaration identity is the interface target carried by
    // the override edge. Bind the generated property back through those accessor identities. A
    // name is deliberately insufficient here — unrelated interfaces may declare the same one.
    let declaration = ir.classes.get(owner as usize)?.properties.get(property)?;
    let owner = ir.classes[owner as usize].fq_name_id();
    let mut found = None;
    for edge in ir.property_overrides.get(&owner).into_iter().flatten() {
        let realizes_getter = declaration
            .getter
            .is_some_and(|getter| edge.implementation_getter == Some(getter));
        let realizes_setter = declaration
            .setter
            .is_some_and(|setter| edge.implementation_setter == Some(setter));
        if !realizes_getter && !realizes_setter {
            continue;
        }
        if let IrPropertyImplementation::Lexical {
            owner: declaring,
            property: ordinal,
        } = edge.implementation
        {
            assert_eq!((declaring, ordinal as usize), (owner, property));
        }
        assert!(
            found.is_none_or(|target| target == edge.implementation),
            "one generated property cannot realize two property declarations"
        );
        found = Some(edge.implementation);
    }
    found
}

/// The exact property accessor realized by one common-IR function, if any.
pub(crate) fn property_accessor_key(
    ir: &IrFile,
    owner: ClassId,
    function: FunId,
) -> Option<SlotKey> {
    let owner_name = ir.classes[owner as usize].fq_name_id();
    let mut found = None;
    let mut record = |key: SlotKey| {
        if let Some(existing) = &found {
            assert_eq!(
                existing, &key,
                "one common-IR function cannot realize two property declarations"
            );
        } else {
            found = Some(key);
        }
    };
    for (identity, layout) in &ir.local_property_layouts {
        let accessors = match layout {
            crate::ir::IrLocalPropertyLayout::Member { .. } => {
                match ir
                    .property_layout_for_class(*identity, owner)
                    .ok()
                    .flatten()
                {
                    Some(crate::ir::IrLocalPropertyLayout::Member {
                        class,
                        getter,
                        setter,
                        ..
                    }) if class == owner => Some((getter, setter)),
                    _ => None,
                }
            }
            crate::ir::IrLocalPropertyLayout::MemberExtension {
                owner,
                getter,
                setter,
                ..
            } if *owner == owner_name => Some((Some(*getter), *setter)),
            _ => None,
        };
        let Some((getter, setter)) = accessors else {
            continue;
        };
        if getter == Some(function) {
            record(SlotKey::Getter(ResolvedPropertyOverrideTarget::Module(
                *identity,
            )));
        }
        if setter == Some(function) {
            record(SlotKey::Setter(ResolvedPropertyOverrideTarget::Module(
                *identity,
            )));
        }
    }
    for edge in ir.property_overrides.get(&owner_name).into_iter().flatten() {
        if edge.implementation_getter == Some(function) {
            record(AccessorRole::Getter.key(edge.implementation));
        }
        if edge.implementation_setter == Some(function) {
            record(AccessorRole::Setter.key(edge.implementation));
        }
    }
    found
}

/// The slot key of a method of `owner`: a property accessor is keyed by its property.
pub fn function_key(ir: &IrFile, owner: ClassId, fid: FunId) -> SlotKey {
    property_accessor_key(ir, owner, fid).unwrap_or(SlotKey::Function(fid))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PropertyOverrideSlot {
    pub(crate) target: ResolvedPropertyOverrideTarget,
    pub(crate) declared: Ty,
    pub(crate) implemented: Ty,
    /// The operands between the dispatch receiver and the value, as the base declares them and as
    /// the override takes them: the context parameters, then a member extension's receiver.
    pub(crate) operands: Vec<(Ty, Ty)>,
    pub(crate) interface: bool,
}

/// The slot an overridden class property owns, the type its base declares, and the operands the
/// base's accessors take, each as the base declares it and as the override takes it.
pub(crate) type OverriddenPropertySlot = (u32, Ty, Vec<(Ty, Ty)>);

pub(crate) type PropertyOverrideSlots =
    HashMap<IrPropertyImplementation, Vec<PropertyOverrideSlot>>;

pub(crate) fn property_type(
    ir: &IrFile,
    owner: &IrClass,
    target: IrPropertyImplementation,
    overrides: &PropertyOverrideSlots,
) -> Option<Ty> {
    if let IrPropertyImplementation::Lexical { owner, property } = target {
        return lexical_property(ir, owner, property).map(|declaration| declaration.ty);
    }
    overrides
        .get(&target)
        .and_then(|targets| targets.first())
        .map(|edge| edge.implemented)
        .or_else(|| match target.checked() {
            Some(ResolvedPropertyOverrideTarget::Module(property)) => ir
                .checked_properties
                .get(&property)
                .map(|property| property.ty),
            // A property lowered from a dependency body has no checked declaration: the class's
            // override edge records the type its accessors implement.
            _ => ir
                .property_overrides
                .get(&owner.fq_name_id())?
                .iter()
                .find(|edge| edge.implementation == target)
                .map(|edge| edge.implementation_type),
        })
}

/// The slot an overriding property accessor replaces, found through the overridden property's
/// declaring class.
pub(crate) fn overridden_property_slot(
    ir: &IrFile,
    overridden: &PropertyOverrideSlots,
    slots: &HashMap<SlotKey, u32>,
    implementation: IrPropertyImplementation,
    setter: bool,
    class_name: &str,
) -> Result<Option<OverriddenPropertySlot>, Unsupported> {
    // Only a CLASS base owns a slot to replace. An interface base owns a number in the program-wide
    // interface region instead, and that is pointed at this property afterwards rather than
    // replaced here.
    let Some(overridden) = overridden
        .get(&implementation)
        .and_then(|targets| targets.iter().find(|target| !target.interface))
    else {
        return Ok(None);
    };
    let key = if setter {
        SlotKey::Setter(overridden.target)
    } else {
        SlotKey::Getter(overridden.target)
    };
    // A `val` overridden by a `var` adds a setter the base never had: a new slot, not an override.
    if setter && !slots.contains_key(&key) {
        return Ok(None);
    }
    // The base's declared type travels on the exact override edge, because whether the slot can simply be
    // REPLACED depends on it: a base declaring `var size: T` carries a reference where an
    // overriding `var size: Int` carries a machine integer, and replacing then has a caller
    // reading the base's slot read that integer as a pointer.
    if matches!(
        overridden.target,
        ResolvedPropertyOverrideTarget::External(_)
    ) && !slots.contains_key(&key)
    {
        return Ok(None);
    }
    slots
        .get(&key)
        .copied()
        .map(|slot| (slot, overridden.declared, overridden.operands.clone()))
        .map(Some)
        .ok_or_else(|| {
            format!(
                "a property override with no slot to replace (`{class_name}.{}`)",
                property_name(ir, implementation)
            )
        })
}

/// Implementation method → the method it overrides, for the methods `class` declares. Both ends
/// must be functions of this file, except an override of an interface member another file
/// declares, which `numbered` gives a module-wide number: its interface table entry is filled from
/// the override edge itself ([`super::planned_itable`]); and, where `class` extends a superclass
/// another file laid out (`laid_out`), an override of a class member of another file, whose number
/// the module plan already gave the override.
pub(crate) fn overridden_functions(
    ir: &IrFile,
    class: &IrClass,
    numbered: &ModuleInterfaces,
    laid_out: bool,
) -> Result<HashMap<FunId, Vec<FunId>>, Unsupported> {
    let mut map: HashMap<FunId, Vec<FunId>> = HashMap::default();
    for edge in ir
        .function_overrides
        .get(&class.fq_name_id())
        .into_iter()
        .flatten()
    {
        let implementation = match (&edge.implementation, edge.implementation_function) {
            (_, Some(fid)) => Some(fid),
            (ResolvedFunctionOverrideTarget::Module(callable), None) => {
                ir.checked_callable_functions.get(callable).copied()
            }
            (ResolvedFunctionOverrideTarget::External(_), None) => None,
        };
        let Some(implementation) = implementation else {
            continue;
        };
        let function = &ir.functions[implementation as usize];
        match &edge.overridden {
            ResolvedFunctionOverrideTarget::Module(callable) => {
                match ir.checked_callable_functions.get(callable) {
                    Some(&overridden) => {
                        // EVERY target, not just the nearest: one method can override its
                        // superclass's and an interface's at once, and the two want different
                        // things — one slot replaced, one interface number pointed here.
                        let targets = map.entry(implementation).or_default();
                        if !targets.contains(&overridden) {
                            targets.push(overridden);
                        }
                    }
                    // A redeclared `kotlin.Any` member has no number: the override takes the
                    // fixed slot through its own edge to `kotlin.Any`.
                    None if edge.overridden_is_interface
                        && (numbered
                            .number(super::module_slots::PlanKey::Callable(*callable))
                            .is_some()
                            || numbered.fixed_slot(*callable).is_some()) => {}
                    None if laid_out && !edge.overridden_is_interface => {}
                    None => {
                        return Err(format!(
                            "an override of a method declared in another file (`{}.{}`)",
                            class.fq_name(),
                            function.name
                        ))
                    }
                }
            }
            // An override of a dependency member this file emits as a method of a class it
            // materializes replaces that method's slot, as an override of any method here does.
            ResolvedFunctionOverrideTarget::External(target)
                if let Some(&overridden) = ir.dependency_methods.get(target) =>
            {
                let targets = map.entry(implementation).or_default();
                if !targets.contains(&overridden) {
                    targets.push(overridden);
                }
            }
            ResolvedFunctionOverrideTarget::External(_) => {
                // An override of a DEPENDENCY method takes a slot of its own, like any method
                // this class declares freshly: a caller naming the class reaches it, and a caller
                // naming the dependency type declines at the call site, where the type it named
                // is still in sight.
                //
                // `invoke` over a function type is no exception to that, and a caller through the
                // function type reaches it through a `Slot::FunctionBridge` placed after the
                // method's own slot, listed in `ClassTable::function_invokes`; nothing is recorded
                // here.
            }
        }
    }
    // A method overriding a method of a superclass a KLIB lowering unit installed in this file
    // replaces that method's slot. An interface member is numbered by the interface table.
    for edge in &class.installed_interface_overrides {
        let declares_a_superclass_method = ir.functions[edge.overridden as usize]
            .dispatch_receiver
            .and_then(|owner| ir.class_id_by_name(owner))
            .is_some_and(|owner| !ir.classes[owner as usize].is_interface);
        if !declares_a_superclass_method {
            continue;
        }
        let targets = map.entry(edge.implementation).or_default();
        if !targets.contains(&edge.overridden) {
            targets.push(edge.overridden);
        }
    }
    Ok(map)
}

/// Exact implementation property → the declarations it overrides in this file.
pub(crate) fn overridden_properties(
    ir: &IrFile,
    id: ClassId,
    class: &IrClass,
) -> Result<PropertyOverrideSlots, Unsupported> {
    let mut map: PropertyOverrideSlots = HashMap::default();
    let Some(overrides) = ir.property_overrides.get(&class.fq_name_id()) else {
        return Ok(map);
    };
    for edge in overrides {
        let implemented_here = edge.implementation_getter.is_some()
            || edge.implementation_setter.is_some()
            || match edge.implementation.checked() {
                Some(ResolvedPropertyOverrideTarget::Module(property)) => matches!(
                    ir.property_layout_for_class(property, id).ok().flatten(),
                    Some(crate::ir::IrLocalPropertyLayout::Member { class, .. }) if class == id
                ),
                _ => false,
            };
        if !implemented_here {
            continue;
        }
        // An override of a property declared OUTSIDE this file takes a slot of its own, like any
        // property this class declares freshly: a caller naming the class reaches it, and a caller
        // naming the dependency type declines at the call site, where the type it named is still
        // in sight. There is no base slot here to replace, and nothing in this file numbers one.
        // A superclass another file laid out numbers its dependency property, and the override
        // then replaces that slot ([`overridden_property_slot`] finds none otherwise).
        if matches!(edge.overridden, ResolvedPropertyOverrideTarget::External(_))
            && edge.overridden_is_interface
        {
            continue;
        }
        // Every target: a property can override a superclass's and an interface's at once, and
        // the direct base's edge (depth 1) is the one whose slot is replaced, so it goes first.
        let overridden = PropertyOverrideSlot {
            target: edge.overridden,
            declared: edge.declared_type,
            implemented: edge.implementation_type,
            operands: super::accessor_operands(
                &edge.declared_contexts,
                &edge.implementation_contexts,
                edge.declared_receiver.zip(edge.implementation_receiver),
            ),
            interface: edge.overridden_is_interface,
        };
        let targets = map.entry(edge.implementation).or_default();
        if !targets.contains(&overridden) {
            if edge.depth == 1 {
                targets.insert(0, overridden);
            } else {
                targets.push(overridden);
            }
        }
    }
    Ok(map)
}
