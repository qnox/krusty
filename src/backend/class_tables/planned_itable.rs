//! Each class's interface table: the module-wide interface member numbers, filled from the
//! declaring file's IR.
//!
//! [`super::module_interfaces`] numbers every interface member of the module from the headers, so
//! a caller in any file reads the same number. This file has the class's IR and its class table,
//! so it says what each number the class implements holds: the class slot of the member that
//! implements it (found through the exact override edges common lowering recorded, never by name),
//! a bridge where that member carries values differently, or the body the interface supplies. A
//! table is indexed by the number directly and ends after the highest number the class implements.

use crate::fx_hash::{HashMap, HashSet};

use crate::fir::{
    CallableId, PropertyId, ResolvedFunctionOverrideTarget, ResolvedPropertyOverrideTarget,
};
use crate::ir::{ClassId, FunId, IrFile, IrLocalPropertyLayout};
use crate::types::{Ty, TypeName};

use super::class_vtable::same_representation;
use super::members::function_key;
use super::module_interfaces::{MemberDeclaration, ModuleInterfaces};
use super::module_slots::PlanKey;
use super::AccessorRole;
use super::{ClassTable, LaidOutSuperclass, Representation, Slot, ThrowableMember, Unsupported};

/// What one interface table entry holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InterfaceEntry {
    /// An entry of this file: a class slot's contents, a bridge, or an interface's own body.
    Slot(Slot),
    /// The body an interface another file of the module declares, which that file defines under
    /// the member's module symbol.
    ModuleFunction(CallableId),
    /// The body of a property accessor an interface another file of the module declares, which
    /// that file defines under the accessor's module symbol.
    ModuleAccessor { property: PropertyId, setter: bool },
    /// What the interface table of the class's superclass laid out by another file holds at this
    /// number, where that is no class slot's member: an interface default, or a bridge.
    Inherited,
}

/// The interface tables of every class of a file, indexed by `ClassId`.
#[derive(Debug)]
pub struct InterfaceTables {
    /// Indexed by member number; an interface's own is what an implementor supplying nothing
    /// would hold, which is where an object a lambda becomes starts.
    pub tables: Vec<Vec<InterfaceEntry>>,
    /// The module interfaces each class implements (an interface: extends, itself first), in a
    /// deterministic order.
    pub implemented: Vec<Vec<TypeName>>,
    /// Each number a class's table fills with a member of the class rather than an interface's
    /// default, with the class slot the member stands at, or `None` for a bridge: what a class of
    /// another file extending it reads ([`super::LaidOutSuperclass::interface_entries`]).
    pub members: Vec<HashMap<u32, Option<u32>>>,
}

/// How a class implements one numbered spelling.
#[derive(Clone)]
enum Implementation {
    /// The class's own table holds the member at this slot.
    Slot(u32),
    /// A bridge wearing the interface's carriers stands for it.
    Bridged(Slot),
}

/// Fill the interface table of every class of `ir`, whose class tables `tables` already holds.
/// `laid_out` holds every superclass another file laid out that a class of `ir` extends.
pub(super) fn interface_tables(
    representation: &dyn Representation,
    ir: &IrFile,
    numbers: &ModuleInterfaces,
    order: &[ClassId],
    tables: &[ClassTable],
    laid_out: &HashMap<TypeName, LaidOutSuperclass>,
) -> Result<InterfaceTables, Unsupported> {
    let mut implemented: Vec<Vec<TypeName>> = vec![Vec::new(); ir.classes.len()];
    for &id in order {
        let class = &ir.classes[id as usize];
        let mut set = match tables[id as usize].superclass {
            Some(parent) => implemented[parent as usize].clone(),
            None => laid_out
                .get(&class.superclass)
                .map(|superclass| superclass.interfaces.clone())
                .unwrap_or_default(),
        };
        let direct = class
            .is_interface
            .then_some(class.fq_name)
            .into_iter()
            .chain(class.interfaces.iter())
            .chain(
                class
                    .supertypes
                    .iter()
                    .copied()
                    .filter_map(Ty::obj_internal),
            );
        for name in direct {
            match numbers.interface(name) {
                Some(Ok(numbered)) => {
                    for &interface in &numbered.closure {
                        if !set.contains(&interface) {
                            set.push(interface);
                        }
                    }
                }
                Some(Err(reason)) => {
                    return Err(format!(
                        "an interface with no module-wide numbering (`{}` implements `{}`): \
                         {reason}",
                        class.fq_name(),
                        name.render().replace('/', ".")
                    ))
                }
                None if class.is_interface && name == class.fq_name => {
                    return Err(format!(
                        "an interface with no module-wide numbering (`{}`)",
                        class.fq_name()
                    ))
                }
                None => {}
            }
        }
        implemented[id as usize] = set;
    }
    let mut filled = vec![Vec::new(); ir.classes.len()];
    let mut members = vec![HashMap::default(); ir.classes.len()];
    for &id in order {
        (filled[id as usize], members[id as usize]) = Filler {
            representation,
            ir,
            numbers,
            tables,
            implemented: &implemented,
            laid_out,
        }
        .table(id)?;
    }
    Ok(InterfaceTables {
        tables: filled,
        implemented,
        members,
    })
}

struct Filler<'a> {
    representation: &'a dyn Representation,
    ir: &'a IrFile,
    numbers: &'a ModuleInterfaces,
    tables: &'a [ClassTable],
    implemented: &'a [Vec<TypeName>],
    laid_out: &'a HashMap<TypeName, LaidOutSuperclass>,
}

/// A class's interface table, and the numbers in it that members of the class fill
/// ([`InterfaceTables::members`]).
type FilledTable = (Vec<InterfaceEntry>, HashMap<u32, Option<u32>>);

impl Filler<'_> {
    fn table(&self, id: ClassId) -> Result<FilledTable, Unsupported> {
        let class = &self.ir.classes[id as usize];
        let implemented = &self.implemented[id as usize];
        let numbered = self
            .numbers
            .numbers_of(&implemented.iter().copied().collect::<HashSet<_>>());
        let Some(&last) = numbered.last() else {
            return Ok((Vec::new(), HashMap::default()));
        };
        let (implementations, elsewhere) = if class.is_interface {
            (HashMap::default(), HashSet::default())
        } else {
            self.implementations(id)?
        };
        let laid_out = self.tables[id as usize]
            .laid_out_superclass
            .map(|name| &self.laid_out[&name]);
        // An object of this class can be made, so every number it implements has to reach a body.
        // A class whose every enum entry has a body is not instantiable as itself: each entry is a
        // subclass with a table of its own.
        let entries_carry_it = class.superclass == crate::types::wk::kotlin_enum()
            && !class.enum_entries.is_empty()
            && class
                .enum_entries
                .iter()
                .all(|entry| entry.subclass.is_some());
        let instantiable = !class.is_interface && !class.is_abstract && !entries_carry_it;
        let vtable = &self.tables[id as usize].vtable;
        let mut table = vec![InterfaceEntry::Slot(Slot::Abstract); last as usize + 1];
        let mut members = HashMap::default();
        for number in numbered {
            let member = self.numbers.member(number);
            let mut spellings = std::iter::once(&member.key).chain(&member.aliases);
            let own = spellings
                .clone()
                .find_map(|key| implementations.get(key))
                .cloned();
            // What the superclass another file laid out put at this number: the member at one of
            // its slots, which this class's table holds at the same number, or a body no slot holds.
            let inherited =
                laid_out.and_then(|superclass| superclass.interface_entries.get(&number).copied());
            let entry = match (own, inherited) {
                (Some(Implementation::Slot(slot)), _) | (None, Some(Some(slot))) => {
                    members.insert(number, Some(slot));
                    InterfaceEntry::Slot(vtable[slot as usize].clone())
                }
                (Some(Implementation::Bridged(bridge)), _) => {
                    members.insert(number, None);
                    InterfaceEntry::Slot(bridge)
                }
                (None, Some(None)) => {
                    members.insert(number, None);
                    InterfaceEntry::Inherited
                }
                (None, None) if spellings.any(|key| elsewhere.contains(key)) => {
                    return Err(format!(
                        "an interface member implemented by a member of a superclass of another \
                         file (number {number} in `{}`)",
                        class.fq_name()
                    ))
                }
                (None, None) => supplied(
                    self.ir,
                    self.numbers,
                    implemented,
                    number,
                    instantiable,
                    class.is_interface,
                )?,
            };
            if instantiable && entry == InterfaceEntry::Slot(Slot::Abstract) {
                return Err(format!(
                    "an interface member with no implementation found (number {number} in `{}`)",
                    class.fq_name()
                ));
            }
            table[number as usize] = entry;
        }
        Ok((table, members))
    }

    /// How the superclass another file laid out implements the interface member `key` with the
    /// member `edge` names: at the slot its table holds it at when that member carries what the
    /// interface's number expects, else through a bridge that converts between the two and
    /// forwards through that slot. `None` where the superclass's table does not hold the member.
    fn laid_out_function(
        &self,
        superclass: &LaidOutSuperclass,
        edge: &crate::ir::IrFunctionOverride,
        key: PlanKey,
    ) -> Option<Implementation> {
        let slot = *superclass
            .members
            .get(&PlanKey::function(edge.implementation))?;
        let (parameters, result) = self.numbers.function_carriers(key)?;
        let (implemented, implemented_result) = super::module_slots::carried(
            &edge.implementation_parameters,
            edge.implementation_result,
            edge.suspend,
        );
        let same = parameters.len() == implemented.len()
            && parameters
                .iter()
                .zip(implemented.iter())
                .all(|(a, b)| self.representation.same(*a, *b))
            && self.representation.same(result, implemented_result);
        Some(if same {
            Implementation::Slot(slot)
        } else {
            Implementation::Bridged(Slot::LaidOutBridge {
                declared: parameters.into(),
                declared_result: result,
                implemented,
                implemented_result,
                target_slot: slot,
            })
        })
    }

    /// How class `id` implements each numbered spelling: through its own override edges and
    /// those of its superclasses in this file, nearest last so an override replaces what a base
    /// recorded. Beside them, the spellings an edge implements with a member of the superclass
    /// another file laid out, which has no slot this file can name.
    fn implementations(
        &self,
        id: ClassId,
    ) -> Result<(HashMap<PlanKey, Implementation>, HashSet<PlanKey>), Unsupported> {
        let ir = self.ir;
        let table = &self.tables[id as usize];
        let mut elsewhere = HashSet::default();
        let mut chain = vec![id];
        while let Some(parent) = self.tables[*chain.last().expect("non-empty") as usize].superclass
        {
            chain.push(parent);
        }
        let module_function = |target: &ResolvedFunctionOverrideTarget| match target {
            ResolvedFunctionOverrideTarget::Module(callable) => {
                ir.checked_callable_functions.get(callable).copied()
            }
            ResolvedFunctionOverrideTarget::External(_) => None,
        };
        let mut found: HashMap<PlanKey, Implementation> = HashMap::default();
        for &class in chain.iter().rev() {
            let owner = ir.classes[class as usize].fq_name;
            // A member the class declares itself replaces what a base recorded; a member it only
            // inherits (`class B : A(), I` satisfying `I.f` with `A.f`) fills what nothing else
            // did.
            for own in [true, false] {
                for edge in ir
                    .function_overrides
                    .get(&ir.classes[class as usize].fq_name_id())
                    .into_iter()
                    .flatten()
                    .filter(|edge| edge.overridden_is_interface)
                    .filter(|edge| (edge.implementation_owner == owner) == own)
                {
                    let ResolvedFunctionOverrideTarget::Module(overridden) = edge.overridden else {
                        continue;
                    };
                    let key = PlanKey::Callable(overridden);
                    if self.numbers.number(key).is_none() {
                        continue;
                    }
                    // An implementation an interface supplies is a default, which `supplied`
                    // finds; any other has to be a slot of this class, or the entry would be left
                    // to a body that does not implement it.
                    let implementation_owner = ir.class_id_by_name(edge.implementation_owner);
                    if self.numbers.interface(edge.implementation_owner).is_some()
                        || implementation_owner
                            .is_some_and(|owner| ir.classes[owner as usize].is_interface)
                    {
                        continue;
                    }
                    let slot = edge
                        .implementation_function
                        .or_else(|| module_function(&edge.implementation))
                        .zip(implementation_owner)
                        .and_then(|(implementation, owner)| {
                            let key = function_key(ir, owner, implementation);
                            table.slots.get(&key).map(|&slot| (implementation, slot))
                        });
                    if implementation_owner.is_none() {
                        if let Some(superclass) = table.laid_out_superclass {
                            match self.laid_out_function(&self.laid_out[&superclass], edge, key) {
                                Some(entry) => {
                                    if own {
                                        found.insert(key, entry);
                                    } else {
                                        found.entry(key).or_insert(entry);
                                    }
                                }
                                None => {
                                    elsewhere.insert(key);
                                }
                            }
                            continue;
                        }
                    }
                    let Some((implementation, slot)) = slot else {
                        return Err(format!(
                            "an interface member implemented by a declaration with no slot in \
                             this file (`{}` from `{}`)",
                            ir.classes[id as usize].fq_name(),
                            edge.implementation_owner.render().replace('/', ".")
                        ));
                    };
                    let function = &ir.functions[implementation as usize];
                    let entry = match ir.checked_callable_functions.get(&overridden) {
                        Some(&declared) => {
                            if same_representation(
                                self.representation,
                                function,
                                &ir.functions[declared as usize],
                            ) {
                                Implementation::Slot(slot)
                            } else {
                                Implementation::Bridged(Slot::Bridge {
                                    declared,
                                    target_slot: Some(slot),
                                    target: implementation,
                                })
                            }
                        }
                        None => {
                            let (parameters, result) = self
                                .numbers
                                .function_carriers(key)
                                .ok_or("a numbered interface member with no carriers")?;
                            let same = parameters.len() == function.params.len()
                                && parameters
                                    .iter()
                                    .zip(&function.params)
                                    .all(|(a, b)| self.representation.same(*a, *b))
                                && self.representation.same(result, function.ret);
                            if !same {
                                return Err(format!(
                                    "an implementation of an interface member of another file \
                                     that carries values differently (`{}.{}`)",
                                    ir.classes[id as usize].fq_name(),
                                    function.name
                                ));
                            }
                            Implementation::Slot(slot)
                        }
                    };
                    if own {
                        found.insert(key, entry);
                    } else {
                        found.entry(key).or_insert(entry);
                    }
                }
                for edge in ir
                    .property_overrides
                    .get(&ir.classes[class as usize].fq_name_id())
                    .into_iter()
                    .flatten()
                    .filter(|edge| edge.overridden_is_interface)
                    .filter(|edge| (edge.implementation_owner == owner) == own)
                {
                    let ResolvedPropertyOverrideTarget::Module(overridden) = edge.overridden else {
                        continue;
                    };
                    let operands = super::accessor_operands(
                        &edge.declared_contexts,
                        &edge.implementation_contexts,
                        edge.declared_receiver.zip(edge.implementation_receiver),
                    );
                    let bridged = !self
                        .representation
                        .same(edge.implementation_type, edge.declared_type)
                        || operands.iter().any(|&(declared, implemented)| {
                            !self.representation.same(declared, implemented)
                        });
                    for setter in [false, true] {
                        let (from, to) = if setter {
                            (
                                AccessorRole::Setter.key(edge.implementation),
                                PlanKey::Setter(overridden),
                            )
                        } else {
                            (
                                AccessorRole::Getter.key(edge.implementation),
                                PlanKey::Getter(overridden),
                            )
                        };
                        if self.numbers.number(to).is_none() {
                            continue;
                        }
                        let slot = match table.slots.get(&from) {
                            Some(&slot) => slot,
                            None => {
                                // A member of the superclass another file laid out: its table
                                // already holds it, at the slot that file recorded. One of a
                                // runtime exception's own (`message`, `cause`) stands at the slot
                                // every such table shares.
                                let Some(slot) = table
                                    .laid_out_superclass
                                    .filter(|_| {
                                        ir.class_id_by_name(edge.implementation_owner).is_none()
                                    })
                                    .and_then(|superclass| {
                                        self.laid_out[&superclass]
                                            .members
                                            .get(&PlanKey::accessor(
                                                edge.implementation.checked()?,
                                                setter,
                                            ))
                                            .copied()
                                    })
                                    .or_else(|| {
                                        if setter {
                                            return None;
                                        }
                                        let Some(ResolvedPropertyOverrideTarget::External(getter)) =
                                            edge.implementation.checked()
                                        else {
                                            return None;
                                        };
                                        let member = self
                                            .representation
                                            .dependency_callable(getter)
                                            .and_then(ThrowableMember::of_declaration)?;
                                        ((member.slot() as usize) < table.vtable.len())
                                            .then_some(member.slot())
                                    })
                                else {
                                    continue;
                                };
                                slot
                            }
                        };
                        let entry = if bridged {
                            Implementation::Bridged(Slot::AccessorBridge {
                                declared: edge.declared_type,
                                implemented: edge.implementation_type,
                                operands: operands.clone(),
                                setter,
                                target_slot: slot,
                            })
                        } else {
                            Implementation::Slot(slot)
                        };
                        if own {
                            found.insert(to, entry);
                        } else {
                            found.entry(to).or_insert(entry);
                        }
                    }
                }
                // A member of an interface a KLIB unit installed is implemented by the method
                // that the class declaring it records, at that method's slot.
                if own {
                    for edge in &ir.classes[class as usize].installed_interface_overrides {
                        let key = PlanKey::Installed(edge.overridden);
                        if self.numbers.number(key).is_none() {
                            return Err(format!(
                                "an override of an installed interface member with no number \
                                 (`{}`)",
                                ir.classes[id as usize].fq_name()
                            ));
                        }
                        let slot_key = function_key(ir, class, edge.implementation);
                        let Some(&slot) = table.slots.get(&slot_key) else {
                            return Err(format!(
                                "an installed interface member implemented by a method with no \
                                 slot (`{}`)",
                                ir.classes[id as usize].fq_name()
                            ));
                        };
                        // A covariant return of references carries values alike; a specialized
                        // member (`T` to `Int`) enters through a bridge in the interface's slot.
                        let entry = if same_representation(
                            self.representation,
                            &ir.functions[edge.implementation as usize],
                            &ir.functions[edge.overridden as usize],
                        ) {
                            Implementation::Slot(slot)
                        } else {
                            Implementation::Bridged(Slot::Bridge {
                                declared: edge.overridden,
                                target_slot: Some(slot),
                                target: edge.implementation,
                            })
                        };
                        found.insert(key, entry);
                    }
                }
            }
        }
        Ok((found, elsewhere))
    }
}

/// The body the most derived interface of `implemented` (an implementor's module interfaces)
/// declaring `number` supplies, or the
/// abstract trap. A function body another file declares is named rather than left abstract
/// where an object can carry this table: one of exactly this class (`instantiable`), which
/// compiled without implementing the member, so its interface supplies one, or one a lambda
/// becomes, which starts from its interface's `template`. Any other body of another file is
/// refused where the class is instantiable and left abstract in a template, which the lambda
/// conversion refuses in turn.
pub(super) fn supplied(
    ir: &IrFile,
    numbers: &ModuleInterfaces,
    implemented: &[TypeName],
    number: u32,
    instantiable: bool,
    template: bool,
) -> Result<InterfaceEntry, Unsupported> {
    let candidates = numbers
        .member(number)
        .declarations
        .iter()
        .filter(|declaration| implemented.contains(&declaration.interface))
        .collect::<Vec<_>>();
    let extends = |from: TypeName, to: TypeName| {
        from != to
            && numbers
                .interface(from)
                .and_then(Result::ok)
                .is_some_and(|numbered| numbered.closure.contains(&to))
    };
    let Some(declaration) = candidates.iter().find(|candidate| {
        !candidates
            .iter()
            .any(|other| extends(other.interface, candidate.interface))
    }) else {
        return Ok(InterfaceEntry::Slot(Slot::Abstract));
    };
    match declaration.member {
        PlanKey::Callable(callable) => {
            let elsewhere = !ir.checked_callable_functions.contains_key(&callable);
            if (instantiable || template) && elsewhere && declaration.bridged_from.is_none() {
                return Ok(InterfaceEntry::ModuleFunction(callable));
            }
        }
        PlanKey::Getter(property) | PlanKey::Setter(property) => {
            let elsewhere = !ir.local_property_layouts.contains_key(&property);
            if (instantiable || template) && elsewhere && declaration.bridged_from.is_none() {
                return Ok(InterfaceEntry::ModuleAccessor {
                    property,
                    setter: matches!(declaration.member, PlanKey::Setter(_)),
                });
            }
        }
        _ => {}
    }
    declared_body(ir, numbers, declaration, instantiable).map(InterfaceEntry::Slot)
}

fn declared_body(
    ir: &IrFile,
    numbers: &ModuleInterfaces,
    declaration: &MemberDeclaration,
    reaches: bool,
) -> Result<Slot, Unsupported> {
    let interface = || declaration.interface.render().replace('/', ".");
    let method = |fid: FunId| {
        if ir.has_implementation(fid) {
            Slot::Function(fid)
        } else {
            Slot::Abstract
        }
    };
    match declaration.member {
        PlanKey::Forwarder { .. } => Err(format!(
            "an interface member realized by a class's forwarder (`{}`)",
            interface()
        )),
        PlanKey::Callable(callable) => {
            let Some(&fid) = ir.checked_callable_functions.get(&callable) else {
                if !reaches {
                    return Ok(Slot::Abstract);
                }
                return Err(format!(
                    "an interface default reached through a bridge, declared in another file \
                     (`{}`)",
                    interface()
                ));
            };
            let body = method(fid);
            match declaration.bridged_from {
                None => Ok(body),
                Some(_) if body == Slot::Abstract => Ok(Slot::Abstract),
                Some(PlanKey::Callable(declared)) => {
                    let declared =
                        ir.checked_callable_functions
                            .get(&declared)
                            .ok_or_else(|| {
                                format!(
                                    "an interface default bridged to a member of another file \
                                 (`{}`)",
                                    interface()
                                )
                            })?;
                    Ok(Slot::Bridge {
                        declared: *declared,
                        target_slot: None,
                        target: fid,
                    })
                }
                Some(_) => unreachable!("a function is bridged from a function"),
            }
        }
        PlanKey::DependencyCallable(_)
        | PlanKey::DependencyGetter(_)
        | PlanKey::DependencySetter(_) => {
            Err("a dependency member numbered as a member of a module interface".to_owned())
        }
        PlanKey::Installed(fid) => Ok(method(fid)),
        PlanKey::Getter(property) | PlanKey::Setter(property) => {
            let setter = matches!(declaration.member, PlanKey::Setter(_));
            let accessor = match ir.local_property_layouts.get(&property) {
                Some(IrLocalPropertyLayout::Member {
                    getter,
                    setter: setter_function,
                    ..
                }) => {
                    if setter {
                        *setter_function
                    } else {
                        *getter
                    }
                }
                Some(IrLocalPropertyLayout::MemberExtension {
                    getter,
                    setter: setter_function,
                    ..
                }) => {
                    if setter {
                        *setter_function
                    } else {
                        Some(*getter)
                    }
                }
                _ if !reaches => return Ok(Slot::Abstract),
                _ => {
                    return Err(format!(
                        "an interface property default declared in another file (`{}`)",
                        interface()
                    ))
                }
            };
            let body = accessor.map_or(Slot::Abstract, method);
            match (body, declaration.bridged_from) {
                (Slot::Function(fid), Some(bridged_from)) => {
                    let (operands, value) = numbers
                        .property_carriers(bridged_from)
                        .ok_or_else(|| {
                            format!(
                                "an interface property default bridged to a member with no carriers \
                                 (`{}`)",
                                interface()
                            )
                        })?;
                    let (parameters, result) = if setter {
                        (
                            operands
                                .iter()
                                .copied()
                                .chain(std::iter::once(value))
                                .collect::<Vec<_>>()
                                .into_boxed_slice(),
                            Ty::Unit,
                        )
                    } else {
                        (operands.to_vec().into_boxed_slice(), value)
                    };
                    Ok(Slot::DeclaredBridge {
                        parameters,
                        result,
                        target_slot: None,
                        target: fid,
                    })
                }
                (body, _) => Ok(body),
            }
        }
    }
}

/// Every accessor body of an interface property this file declares, with the property and
/// whether the function is its setter: the defaults another file's class reaches through
/// [`InterfaceEntry::ModuleAccessor`], which this file defines under the accessor's module
/// identity. Ordered by property, getter first.
pub fn interface_accessor_bodies(ir: &IrFile) -> Vec<(FunId, PropertyId, bool)> {
    let mut bodies = Vec::new();
    for (&property, layout) in &ir.local_property_layouts {
        let (getter, setter) = match layout {
            IrLocalPropertyLayout::Member {
                interface: true,
                getter,
                setter,
                ..
            } => (*getter, *setter),
            IrLocalPropertyLayout::MemberExtension {
                interface: true,
                getter,
                setter,
                ..
            } => (Some(*getter), *setter),
            _ => continue,
        };
        for (function, is_setter) in getter
            .map(|getter| (getter, false))
            .into_iter()
            .chain(setter.map(|setter| (setter, true)))
        {
            if ir.functions[function as usize].body.is_some() {
                bodies.push((function, property, is_setter));
            }
        }
    }
    bodies.sort_by_key(|&(_, property, setter)| (property.raw(), setter));
    bodies
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{add_method, function};
    use super::super::module_classes::{
        ModuleClasses, ModuleInterface, ModuleInterfaceMember, ModulePropertyOverride,
    };
    use super::*;
    use crate::fir::{PropertyId, ResolvedPropertyOverrideTarget};
    use crate::ir::IrClass;
    use crate::types::{type_name, Ty};

    struct ReferencesOnlyDistinctFromString;

    impl Representation for ReferencesOnlyDistinctFromString {
        fn same(&self, left: Ty, right: Ty) -> bool {
            left == right
        }

        fn owns_base(&self, _: TypeName) -> bool {
            false
        }
    }

    #[test]
    fn bridged_interface_property_default_lowers_to_direct_declared_bridge() {
        let base_iface = type_name("ValBase");
        let sub_iface = type_name("VarOverVal");
        let base_prop = PropertyId::from_raw(10);
        let sub_prop = PropertyId::from_raw(11);
        let any_ty = Ty::obj("kotlin/Any");

        let mut ir = IrFile::default();
        let mut base_ir = IrClass::synthetic(base_iface);
        base_ir.is_interface = true;
        ir.add_class(base_ir);

        let mut sub_ir = IrClass::synthetic(sub_iface);
        sub_ir.is_interface = true;
        let sub_class_id = ir.add_class(sub_ir);

        let getter = add_method(
            &mut ir,
            sub_class_id,
            function("getXv", "VarOverVal", vec![], Ty::String, false),
        );
        let setter = add_method(
            &mut ir,
            sub_class_id,
            function("setXv", "VarOverVal", vec![Ty::String], Ty::Unit, false),
        );
        ir.local_property_layouts.insert(
            sub_prop,
            IrLocalPropertyLayout::Member {
                class: sub_class_id,
                owner: sub_iface,
                backing_field: None,
                getter: Some(getter),
                setter: Some(setter),
                interface: true,
                name: "xv".to_string(),
                ty: Ty::String,
                mutable: true,
                private: false,
                context_parameters: Vec::new(),
                property: sub_prop.raw(),
            },
        );

        let mut classes = ModuleClasses::default();
        classes.insert_interface_for_test(
            base_iface,
            ModuleInterface {
                interfaces: Box::new([]),
                members: Box::new([ModuleInterfaceMember::Property {
                    property: base_prop,
                    mutable: true,
                    accessor_parameters: Box::new([]),
                    value: any_ty,
                }]),
                function_overrides: Box::default(),
                property_overrides: Box::default(),
            },
        );
        classes.insert_interface_for_test(
            sub_iface,
            ModuleInterface {
                interfaces: Box::new([base_iface]),
                members: Box::new([ModuleInterfaceMember::Property {
                    property: sub_prop,
                    mutable: true,
                    accessor_parameters: Box::new([]),
                    value: Ty::String,
                }]),
                function_overrides: Box::default(),
                property_overrides: Box::new([ModulePropertyOverride {
                    implementation: ResolvedPropertyOverrideTarget::Module(sub_prop),
                    overridden: ResolvedPropertyOverrideTarget::Module(base_prop),
                    overridden_is_interface: true,
                    declared_type: any_ty,
                    implementation_type: Ty::String,
                    declared_receiver: None,
                    implementation_receiver: None,
                    declared_contexts: Vec::new(),
                    implementation_contexts: Vec::new(),
                    depth: 1,
                }]),
            },
        );

        let numbers = ModuleInterfaces::build(&classes, &ReferencesOnlyDistinctFromString);
        let implemented = [sub_iface, base_iface];

        let base_getter = numbers
            .number(PlanKey::Getter(base_prop))
            .expect("base getter number");
        let getter_entry = supplied(&ir, &numbers, &implemented, base_getter, true, false)
            .expect("bridged property getter default must build a direct declared bridge");
        assert_eq!(
            getter_entry,
            InterfaceEntry::Slot(Slot::DeclaredBridge {
                parameters: Box::new([]),
                result: any_ty,
                target_slot: None,
                target: getter,
            })
        );

        let base_setter = numbers
            .number(PlanKey::Setter(base_prop))
            .expect("base setter number");
        let setter_entry = supplied(&ir, &numbers, &implemented, base_setter, true, false)
            .expect("bridged property setter default must build a direct declared bridge");
        assert_eq!(
            setter_entry,
            InterfaceEntry::Slot(Slot::DeclaredBridge {
                parameters: Box::new([any_ty]),
                result: Ty::Unit,
                target_slot: None,
                target: setter,
            })
        );
    }
}
