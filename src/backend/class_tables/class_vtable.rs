//! One class's dispatch table: its superclass's, with overridden slots replaced and newly declared
//! members appended.

use crate::fx_hash::HashMap;

use crate::fir::{ResolvedFunctionOverrideTarget, ResolvedPropertyOverrideTarget};
use crate::ir::{FunId, IrClass, IrFile, IrFunction, IrPropertyImplementation};
use crate::types::{Ty, TyKind};

use super::forwarded_members::{
    replaced_accessor_forwarders, replaced_forwarders, ForwardedSlot, ForwardedSlots,
    ForwarderAccessorBridge, ImplementedAccessor,
};
use super::members::{
    any_slot, function_key, implements_an_interface, local_property_target, overridden_functions,
    overridden_properties, overridden_property_slot, property_accessor_key, property_type,
};
use super::module_interfaces::ModuleInterfaces;
use super::module_slots::PlanKey;
use super::AccessorRole;
use super::{
    any_vtable, throwable_vtable, ClassTable, FunctionInvoke, LaidOutSuperclass, Representation,
    Slot, SlotKey, TabledClass, ThrowableMember, Unsupported,
};

/// A property accessor whose slot needs a bridge: the slot, the declared and implemented
/// property types, the leading operands (declared, implemented) and whether it is the setter.
type BridgedAccessor = (u32, Ty, Ty, Vec<(Ty, Ty)>, bool);

/// Build the table of `tabled`, whose superclass in this file (already tabled) is its `parent`.
///
/// A local class extending a superclass another file laid out starts from that file's table, each
/// number [`Slot::Inherited`], and replaces the members it overrides by their identities there
/// ([`LaidOutSuperclass::members`]).
pub(super) fn class_table(
    representation: &dyn Representation,
    ir: &IrFile,
    tabled: TabledClass<'_>,
    numbered: &ModuleInterfaces,
) -> Result<ClassTable, Unsupported> {
    let TabledClass {
        id,
        superclass,
        parent,
        laid_out,
        mut forwarded,
    } = tabled;
    let class = &ir.classes[id as usize];
    // Bridges against an INTERFACE's member numbers, which are placed program-wide rather than in
    // this table. Filled below wherever an implementation and the interface's declaration disagree
    // about representation, and read where the interface region is laid out.
    // Inherited, because a subclass's vtable inherits the slot the bridge forwards through and
    // would otherwise take the raw implementation at the interface's number.
    let mut interface_bridges: HashMap<SlotKey, Slot> = parent
        .map(|parent| parent.interface_bridges.clone())
        .unwrap_or_default();
    // A root class starts from `kotlin.Any`'s table. What fills those three slots for a base the
    // target's runtime owns — a `Throwable` renders as `qualified.Name: message` rather than by
    // identity — is the target's to say; here they are `kotlin.Any`'s members, by role.
    let (mut vtable, mut slots) = match (parent, laid_out) {
        (Some(parent), _) => (parent.vtable.clone(), parent.slots.clone()),
        (None, Some((_, superclass))) => inherited_vtable(superclass),
        (None, None) if representation.runtime_exception_base(class.superclass) => {
            throwable_vtable()
        }
        (None, None) => any_vtable(),
    };
    // The function types this class implements, with the slot each one's bridge stands in:
    // its superclass's, then its own below.
    let mut function_invokes: Vec<FunctionInvoke> = match (parent, laid_out) {
        (Some(parent), _) => parent.function_invokes.clone(),
        (None, Some((_, superclass))) => superclass.function_invokes.clone(),
        (None, None) => Vec::new(),
    };

    // A class implementing MORE THAN ONE function type has more `invoke`s than one. A call through
    // a function type is keyed by its physical operand count, so `object Test : () -> Unit,
    // (Boolean) -> Unit` answers each where the callers of its own function type look. Two of the
    // types carrying the same number of physical operands (`suspend (Int) -> Unit` beside `(Int,
    // Continuation) -> Unit`) share a key, and whichever took it would be reached by a call
    // through the other type (`intersectionTypeToFun` answered `KK` for `OK`). Decline rather
    // than pick.
    {
        let invokes = ir
            .function_overrides
            .get(&class.fq_name_id())
            .into_iter()
            .flatten()
            .filter(|edge| {
                edge.overridden_semantic_role
                    == Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
                    && matches!(edge.overridden, ResolvedFunctionOverrideTarget::External(_))
            })
            .map(|edge| {
                let operands = edge
                    .implementation_function
                    .or_else(|| match &edge.implementation {
                        ResolvedFunctionOverrideTarget::Module(callable) => {
                            ir.checked_callable_functions.get(callable).copied()
                        }
                        ResolvedFunctionOverrideTarget::External(_) => None,
                    })
                    .map(|function| ir.functions[function as usize].params.len());
                (edge.overridden_owner, operands)
            })
            .collect::<crate::fx_hash::HashSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let distinct_operands = invokes
            .iter()
            .map(|&(_, operands)| operands)
            .collect::<crate::fx_hash::HashSet<_>>();
        if invokes.len() > 1 && distinct_operands.len() != invokes.len() {
            return Err(format!(
                "a class implementing {} function types at once (`{}`)",
                invokes.len(),
                class.fq_name()
            ));
        }
    }

    // A class naming a function type of more than 22 parameters among its supertypes. Kotlin
    // declares `invoke` on `Function0` through `Function22` only, so a wider arity has no declaration
    // for an override edge to reach: nothing says which method is the function's body, the function
    // slot stays abstract, and every call through the type would reach it. Decline rather than pick
    // a method by its name.
    if let Some(arity) = class
        .supertypes
        .iter()
        .filter_map(|supertype| match supertype.non_null().kind() {
            TyKind::Fun(signature) => Some(signature.params.len()),
            _ => None,
        })
        .find(|&arity| arity > 22)
    {
        return Err(format!(
            "a class implementing a function type of {arity} parameters (`{}`)",
            class.fq_name()
        ));
    }

    // Which methods are property accessors, so their slots are keyed by the property. Common
    // lowering records bodyless abstract accessors too, so this boundary consumes exact function
    // identities and never reconstructs a property relationship from an accessor spelling.
    //
    // Only where the property has no STORAGE of its own. A property with a field is read through
    // that field — the accessor for it is synthesized below — so a method that happens to spell
    // the accessor's name is a method and not that accessor. `class Bottom(val data: Int) : Top {
    // override fun getData(): Int = data }` declares both, which is legal Kotlin and not even
    // unusual; keying the method as the property's getter took it out of the method numbering
    // entirely, so the base's slot kept the base's body and a call through the base jumped into
    // whatever stood there.
    let accessor_keys: HashMap<FunId, SlotKey> = class
        .methods
        .iter()
        .filter_map(|&function| property_accessor_key(ir, id, function).map(|key| (function, key)))
        .collect();
    let overridden_functions = overridden_functions(ir, class, numbered, laid_out.is_some())?;
    let overridden_properties = overridden_properties(ir, id, class)?;
    // A runtime exception's `message` and `cause` are numbered by role, not by a class's header,
    // so an override edge to one finds its slot by the declaration's authenticated identity.
    for overridden in overridden_properties.values().flatten() {
        if let ResolvedPropertyOverrideTarget::External(getter) = overridden.target {
            if let Some(member) = representation
                .dependency_callable(getter)
                .and_then(ThrowableMember::of_declaration)
            {
                if (member.slot() as usize) < vtable.len() {
                    slots.insert(SlotKey::Getter(overridden.target), member.slot());
                }
            }
        }
    }

    let mut direct_methods = crate::fx_hash::HashSet::default();
    for &fid in &class.methods {
        let function = &ir.functions[fid as usize];
        if function.dispatch_receiver.is_none() || function.is_static {
            continue;
        }
        // An earlier unit owns the class's table, which holds none of the members this unit adds
        // to its final class: they are called directly.
        if super::members::is_added_to_a_final_earlier_unit_class(class) {
            direct_methods.insert(fid);
            continue;
        }
        let entry = if ir.has_implementation(fid) {
            Slot::Function(fid)
        } else {
            Slot::Abstract
        };
        let own_key = accessor_keys
            .get(&fid)
            .cloned()
            .unwrap_or(SlotKey::Function(fid));

        let mut override_edges = ir
            .function_overrides
            .get(&class.fq_name_id())
            .into_iter()
            .flatten()
            .filter(|edge| ir.edge_implements(edge, fid));
        let generated_any_replaces = [
            (crate::ir::IrDataClassMemberRole::Equals, 0),
            (crate::ir::IrDataClassMemberRole::HashCode, 1),
            (crate::ir::IrDataClassMemberRole::ToString, 2),
        ]
        .into_iter()
        .find_map(|(role, slot)| {
            (ir.data_class_member(class.fq_name_id(), role) == Some(fid)).then_some(slot)
        });
        let override_any_replaces = override_edges
            .clone()
            .find_map(|edge| any_slot(&edge.name, &edge.declared_parameters, edge.declared_result));
        if let (Some(generated), Some(overridden)) = (generated_any_replaces, override_any_replaces)
        {
            assert_eq!(
                generated, overridden,
                "a synthesized data-class role and its override edge must name the same Any slot"
            );
        }
        let any_replaces = generated_any_replaces.or(override_any_replaces);
        // The edge by which this method overrides a function classifier's `invoke`, if it does.
        // Before the search below consumes them.
        let edges = override_edges.clone();
        let has_override_edge = edges.clone().next().is_some();
        let invoke_edge = override_edges.find(|edge| {
            edge.overridden_semantic_role
                == Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
        });
        let replaces = any_replaces;
        // What this method overrides, split by what each target owns: a class base owns a slot in
        // this vtable to replace, while an interface base owns a number in the program-wide
        // interface region, which is pointed at this method's slot once that slot is known.
        // The interface bases this method satisfies, each with the declaration a BRIDGE against
        // that number would wear — `None` where the representations already agree.
        let interface_keys =
            interface_keys(representation, ir, function, &overridden_functions, fid)?;
        let mut class_replaces = None;
        // A base whose signature has a different REPRESENTATION keeps its own slot and gets a
        // bridge placed in it once this method's slot is known. A class base can always take one;
        // an interface base's number is program-wide rather than this vtable's, so one there is
        // still declined.
        let mut bridged: Vec<(u32, FunId)> = Vec::new();
        // The same, for a property accessor whose base declares a different representation. It is
        // kept apart because neither end need be a source accessor, so the entry carries the two
        // property TYPES rather than two declaration ids.
        let mut accessor_bridged: Vec<BridgedAccessor> = Vec::new();
        for &overridden in overridden_functions.get(&fid).into_iter().flatten() {
            let matches =
                same_representation(representation, function, &ir.functions[overridden as usize]);
            let owner = ir.functions[overridden as usize]
                .dispatch_receiver
                .and_then(|owner| ir.class_id_by_name(owner))
                .ok_or_else(|| {
                    format!(
                        "an override of a method declared outside this file (`{}`)",
                        function.name
                    )
                })?;
            if ir.classes[owner as usize].is_interface {
                continue;
            }
            let key = function_key(ir, owner, overridden);
            let slot = slots.get(&key).copied().ok_or_else(|| {
                format!("an override with no slot to replace (`{}`)", function.name)
            })?;
            if matches {
                class_replaces = Some(slot);
            } else {
                bridged.push((slot, overridden));
            }
        }
        if class_replaces.is_none() {
            if let Some((_, superclass)) = laid_out {
                class_replaces = laid_out_override(representation, edges.clone(), superclass)?;
            }
        }
        // An override of an interface member also overrides a superclass's forwarder of it, and so
        // does a forwarder of this class.
        let is_forwarder = ir.interface_delegation_forwarders.contains(&fid);
        let realized = if own_key.property_implementation().is_none() || is_forwarder {
            realized_members(ir, class, fid, edges)
        } else {
            Vec::new()
        };
        let forwarders = replaced_forwarders(
            representation,
            &forwarded,
            realized.iter().copied(),
            (&function.params, function.ret),
            replaces.or(class_replaces),
            &|slot| bridged.iter().any(|&(bridged, _)| bridged == slot),
        );
        let mut forwarder_slot = forwarders.replaced;
        let mut bridged_accessors = Vec::new();
        let replaces = match replaces {
            Some(slot) => Some(slot),
            None => match class_replaces {
                Some(slot) => Some(slot),
                None => match own_key.property_implementation() {
                    Some((target, setter)) => {
                        let implemented = property_type(ir, class, target, &overridden_properties)
                            .ok_or_else(|| {
                                format!(
                                    "a property accessor without a recorded semantic type (`{}.{}`)",
                                    class.fq_name(),
                                    function.name
                                )
                            })?;
                        match overridden_property_slot(
                            ir,
                            &overridden_properties,
                            &slots,
                            target,
                            setter,
                            &class.fq_name(),
                        )? {
                            // The base declares the property with a different REPRESENTATION, so
                            // its slot cannot hold this accessor. This one takes a slot of its own
                            // and the base's gets a bridge, exactly as a method's does.
                            Some((slot, declared, operands))
                                if !representation.same(declared, implemented)
                                    || operands.iter().any(|&(declared, implemented)| {
                                        !representation.same(declared, implemented)
                                    }) =>
                            {
                                accessor_bridged.push((
                                    slot,
                                    declared,
                                    implemented,
                                    operands,
                                    setter,
                                ));
                                None
                            }
                            Some((slot, _, _)) => Some(slot),
                            None if is_forwarder => None,
                            None => {
                                (forwarder_slot, bridged_accessors) = accessor_forwarders(
                                    representation,
                                    ir,
                                    class,
                                    &forwarded,
                                    (target, setter),
                                );
                                None
                            }
                        }
                    }
                    _ => None,
                },
            },
        };
        // The first method to implement a function type's `invoke` is answered through a bridge of
        // its own, which a call through the function type reaches by its operand count and which
        // forwards by dispatch, so a subclass overriding the method is reached too. A method
        // replacing a class member's slot is already behind that member's bridge.
        let function_bridge = match (replaces, invoke_edge) {
            (None, Some(_)) => Some(function.params.len()),
            _ => None,
        };
        // A value class's own member that overrides nothing is called directly: no table slot
        // carries it, so every unit that emits some of the class's members lays its table out as
        // the others do. A recorded override edge is an override too, a dependency interface's
        // member (`Collection.iterator` under `UIntArray`) among them.
        if class.is_value
            && !has_override_edge
            && replaces.is_none()
            && interface_keys.is_empty()
            && bridged.is_empty()
            && accessor_bridged.is_empty()
            && function_bridge.is_none()
            && matches!(own_key, SlotKey::Function(_))
        {
            continue;
        }
        let slot = match replaces.or(forwarder_slot) {
            Some(slot) => {
                vtable[slot as usize] = entry;
                slot
            }
            None => {
                vtable.push(entry);
                (vtable.len() - 1) as u32
            }
        };
        slots.insert(own_key, slot);
        if let Some(arity) = function_bridge {
            vtable.push(Slot::FunctionBridge {
                arity,
                target_slot: slot,
                target: fid,
            });
            function_invokes.push(FunctionInvoke {
                operands: arity,
                slot: (vtable.len() - 1) as u32,
            });
        }
        register_interface_keys(
            class,
            fid,
            slot,
            interface_keys,
            &mut slots,
            &mut interface_bridges,
        );
        // The base keeps its own slot and its own signature; what changes is only what stands in
        // it. Forwarding by DISPATCH rather than to this method by id is what keeps a further
        // subclass's override reachable through the same base.
        for (base_slot, declared) in bridged {
            vtable[base_slot as usize] = Slot::Bridge {
                declared,
                target_slot: Some(slot),
                target: fid,
            };
        }
        for forwarder in forwarders.bridged {
            vtable[forwarder.slot as usize] = Slot::DeclaredBridge {
                parameters: forwarder.parameters,
                result: forwarder.result,
                target_slot: Some(slot),
                target: fid,
            };
        }
        for bridge in bridged_accessors {
            let base_slot = bridge.slot as usize;
            vtable[base_slot] = bridge.entry(slot);
        }
        if is_forwarder {
            forwarded.extend(realized.into_iter().map(|member| {
                let at = ForwardedSlot {
                    slot,
                    parameters: function.params.clone().into_boxed_slice(),
                    result: function.ret,
                };
                (member, at)
            }));
        }
        for (base_slot, declared, implemented, operands, setter) in accessor_bridged {
            vtable[base_slot as usize] = Slot::AccessorBridge {
                declared,
                implemented,
                operands,
                setter,
                target_slot: slot,
            };
        }
    }

    // A property the checker recorded as dispatching, or one that fills a slot a base or an
    // interface numbers, takes a slot even with no source accessor: synthesize the field access
    // as that slot. Only the first is a reason for an access through this class to dispatch
    // ([`super::member_property_access`]); the others are what a caller naming the base or the
    // interface reaches.
    for (property_index, property) in class.properties.iter().enumerate() {
        let target = local_property_target(ir, id, property_index);
        let overrides = target.is_some_and(|target| overridden_properties.contains_key(&target));
        // A property a SUBCLASS hands to an interface is dispatched through as well, whether or
        // not it is `open` here: `class B : C, A<Int>()` implements `C.size` with the `size` that
        // `A` declares plainly, and the interface's number has to reach it. Kotlin needs no
        // `open` for that — B overrides nothing — so the declaration alone cannot say it.
        if !property.dispatched
            && !overrides
            && !target.is_some_and(|target| implements_an_interface(ir, target))
        {
            continue;
        }
        let target = target.ok_or_else(|| {
            format!(
                "a virtual property without a stable declaration identity (`{}.{}`)",
                class.fq_name(),
                property.name
            )
        })?;
        let accessors = [
            (false, property.getter.is_none()),
            (true, property.is_var && property.setter.is_none()),
        ];
        for (setter, needed) in accessors {
            if !needed {
                continue;
            }
            let entry = match property.backing_field {
                Some(field) if setter => Slot::FieldSetter { class: id, field },
                Some(field) => Slot::FieldGetter { class: id, field },
                None => Slot::Abstract,
            };
            let key = if setter {
                AccessorRole::Setter.key(target)
            } else {
                AccessorRole::Getter.key(target)
            };
            let replaces = overridden_property_slot(
                ir,
                &overridden_properties,
                &slots,
                target,
                setter,
                &class.fq_name(),
            )?;
            // A base declaring a different REPRESENTATION keeps its slot and takes a bridge, as
            // above: a synthesized field access is exactly as unusable through the base's carrier
            // as a source accessor would be.
            let (replaced, bridged) = match replaces {
                Some((slot, declared, operands))
                    if !representation.same(declared, property.ty)
                        || operands.iter().any(|&(declared, implemented)| {
                            !representation.same(declared, implemented)
                        }) =>
                {
                    (None, Some((slot, declared, operands)))
                }
                Some((slot, _, _)) => (Some(slot), None),
                None => (None, None),
            };
            let (forwarder_slot, bridged_forwarders) = match (replaced, &bridged) {
                (None, None) => {
                    accessor_forwarders(representation, ir, class, &forwarded, (target, setter))
                }
                _ => (None, Vec::new()),
            };
            let slot = match replaced.or(forwarder_slot) {
                Some(slot) => {
                    vtable[slot as usize] = entry;
                    slot
                }
                None => {
                    vtable.push(entry);
                    (vtable.len() - 1) as u32
                }
            };
            for bridge in bridged_forwarders {
                let base_slot = bridge.slot as usize;
                vtable[base_slot] = bridge.entry(slot);
            }
            if let Some((base_slot, declared, operands)) = bridged {
                vtable[base_slot as usize] = Slot::AccessorBridge {
                    declared,
                    implemented: property.ty,
                    operands,
                    setter,
                    target_slot: slot,
                };
            }
            slots.insert(key, slot);
            for overridden in overridden_properties.get(&target).into_iter().flatten() {
                if !overridden.interface {
                    continue;
                }
                let key = if setter {
                    SlotKey::Setter(overridden.target)
                } else {
                    SlotKey::Getter(overridden.target)
                };
                slots.insert(key, slot);
            }
        }
    }

    register_inherited_interface_members(
        representation,
        ir,
        class,
        &mut slots,
        &mut interface_bridges,
    )?;

    Ok(ClassTable {
        superclass,
        laid_out_superclass: laid_out.map(|(name, _)| name),
        first_field: parent.map_or(0, |parent| {
            let parent_class = superclass.expect("a parent table is a superclass's");
            parent.first_field + ir.classes[parent_class as usize].fields.len() as u32
        }),
        vtable,
        slots,
        interface_bridges,
        direct_methods,
        function_invokes,
        forwarded,
    })
}

/// The interface members method `fid` of `class` implements: the ones its override `edges` name,
/// and, for a forwarder of a delegated property's accessor, the accessor of the property it names.
fn realized_members<'e>(
    ir: &IrFile,
    class: &IrClass,
    fid: FunId,
    edges: impl Iterator<Item = &'e crate::ir::IrFunctionOverride>,
) -> Vec<PlanKey> {
    let functions = edges
        .filter(|edge| edge.overridden_is_interface)
        .map(|edge| PlanKey::function(edge.overridden));
    let accessors = ir
        .property_overrides
        .get(&class.fq_name_id())
        .into_iter()
        .flatten()
        .filter(|edge| edge.overridden_is_interface)
        .filter_map(|edge| {
            let setter = edge.implementation_setter == Some(fid);
            (setter || edge.implementation_getter == Some(fid))
                .then(|| PlanKey::accessor(edge.overridden, setter))
        });
    functions.chain(accessors).collect()
}

/// What the accessor of `class`'s property `implementation` does with the forwarders of its
/// superclasses that realize the interface property it overrides.
fn accessor_forwarders(
    representation: &dyn Representation,
    ir: &IrFile,
    class: &IrClass,
    forwarded: &ForwardedSlots,
    (implementation, setter): (IrPropertyImplementation, bool),
) -> (Option<u32>, Vec<ForwarderAccessorBridge>) {
    let edges = ir
        .property_overrides
        .get(&class.fq_name_id())
        .into_iter()
        .flatten()
        .filter(|edge| {
            edge.overridden_is_interface
                && edge.implementation == implementation
                && edge.implementation_forwarder.is_none()
        });
    let Some(edge) = edges.clone().next() else {
        return (None, Vec::new());
    };
    replaced_accessor_forwarders(
        representation,
        forwarded,
        edges.map(|edge| PlanKey::accessor(edge.overridden, setter)),
        &ImplementedAccessor {
            operands: edge
                .implementation_contexts
                .iter()
                .copied()
                .chain(edge.implementation_receiver)
                .collect(),
            value: edge.implementation_type,
            setter,
        },
        None,
    )
}

/// The table of a superclass another file laid out, as a class extending it begins: every number
/// that file's, and the members it declares there reachable by identity only.
fn inherited_vtable(superclass: &LaidOutSuperclass) -> (Vec<Slot>, HashMap<SlotKey, u32>) {
    let (_, mut slots) = any_vtable();
    for (member, &slot) in &superclass.members {
        let key = match *member {
            PlanKey::Getter(property) => {
                SlotKey::Getter(ResolvedPropertyOverrideTarget::Module(property))
            }
            PlanKey::Setter(property) => {
                SlotKey::Setter(ResolvedPropertyOverrideTarget::Module(property))
            }
            // A function of another file has no id here; an override finds it by its identity.
            _ => continue,
        };
        slots.insert(key, slot);
    }
    let vtable = (0..superclass.slots)
        .map(|slot| Slot::Inherited { slot })
        .collect();
    (vtable, slots)
}

/// The slot of the member of the superclass another file laid out that a method overrides through
/// one of `edges`, which must carry it alike: a bridge would need that member's own declaration.
fn laid_out_override<'e>(
    representation: &dyn Representation,
    mut edges: impl Iterator<Item = &'e crate::ir::IrFunctionOverride>,
    superclass: &LaidOutSuperclass,
) -> Result<Option<u32>, Unsupported> {
    let Some((edge, slot)) = edges.find_map(|edge| {
        (!edge.overridden_is_interface)
            .then(|| superclass.members.get(&PlanKey::function(edge.overridden)))
            .flatten()
            .map(|&slot| (edge, slot))
    }) else {
        return Ok(None);
    };
    let alike = edge.declared_parameters.len() == edge.implementation_parameters.len()
        && edge
            .declared_parameters
            .iter()
            .zip(&edge.implementation_parameters)
            .all(|(&declared, &implemented)| representation.same(declared, implemented))
        && representation.same(edge.declared_result, edge.implementation_result);
    if !alike {
        return Err(format!(
            "an override carried differently from the member of another file it overrides (`{}`)",
            edge.name
        ));
    }
    Ok(Some(slot))
}

/// Point an interface's member numbers at implementations this class INHERITS rather than declares.
///
/// Kotlin calls this a fake override: `class B : A(), I` satisfies `I.foo` with `A.foo`, and `A`
/// knows nothing about `I`. `A.foo` already occupies a slot in this class's table — inherited with
/// the rest of `A`'s — so what is missing is only the interface's number pointing at that slot,
/// which nothing in the loop over the class's OWN members could have added. The frontend records
/// the edge on the class that brings the two together, which is this one.
pub(super) fn register_inherited_interface_members(
    representation: &dyn Representation,
    ir: &IrFile,
    class: &IrClass,
    slots: &mut HashMap<SlotKey, u32>,
    interface_bridges: &mut HashMap<SlotKey, Slot>,
) -> Result<(), Unsupported> {
    let module_function = |target: &ResolvedFunctionOverrideTarget| match target {
        ResolvedFunctionOverrideTarget::Module(callable) => {
            ir.checked_callable_functions.get(callable).copied()
        }
        ResolvedFunctionOverrideTarget::External(_) => None,
    };
    for edge in ir
        .function_overrides
        .get(&class.fq_name_id())
        .into_iter()
        .flatten()
    {
        if !edge.overridden_is_interface {
            continue;
        }
        let implementation = edge
            .implementation_function
            .or_else(|| module_function(&edge.implementation));
        let (Some(implementation), Some(overridden)) =
            (implementation, module_function(&edge.overridden))
        else {
            continue;
        };
        let (Some(owner), Some(interface)) = (
            ir.class_id_by_name(edge.implementation_owner),
            ir.class_id_by_name(edge.overridden_owner),
        ) else {
            continue;
        };
        let Some(&slot) = slots.get(&function_key(ir, owner, implementation)) else {
            continue;
        };
        // The inherited method has to be CALLABLE through the interface's signature. `class F5 :
        // F3, D4()` where `D4.foo(): Int` is what `D1.foo(): Any` gets is the case that says why:
        // one returns an unboxed machine integer, the other a reference, and pointing the
        // interface's number straight at it would have a caller read an integer as a pointer. The
        // number takes a bridge wearing the interface's carrier instead — the same answer the
        // property path below gives, and the same one the JVM gives by emitting a bridge method.
        let key = function_key(ir, interface, overridden);
        if !same_representation(
            representation,
            &ir.functions[implementation as usize],
            &ir.functions[overridden as usize],
        ) {
            interface_bridges
                .entry(key.clone())
                .or_insert(Slot::Bridge {
                    declared: overridden,
                    target_slot: Some(slot),
                    target: implementation,
                });
        }
        slots.entry(key).or_insert(slot);
    }
    for edge in ir
        .property_overrides
        .get(&class.fq_name_id())
        .into_iter()
        .flatten()
    {
        if !edge.overridden_is_interface {
            continue;
        }
        // The same representation question the METHOD path above asks, for the same reason.
        // `interface C<T> { var size: T }` implemented by `class B : C<Int>, A()` where `A`
        // declares `var size: Int` erases the interface's accessors to a REFERENCE while the
        // inherited ones are an unboxed machine integer. Aliasing the interface's number onto them
        // would have a caller read that integer as a pointer; the number takes a bridge wearing
        // the interface's carrier instead. A property is what `bridges/test7.kt` is about, which
        // is why the method check did not catch it.
        // A member extension's receiver is an operand like any other, and crosses the same way.
        let operands = super::accessor_operands(
            &edge.declared_contexts,
            &edge.implementation_contexts,
            edge.declared_receiver.zip(edge.implementation_receiver),
        );
        let bridged = !representation.same(edge.implementation_type, edge.declared_type)
            || operands
                .iter()
                .any(|&(declared, implemented)| !representation.same(declared, implemented));
        for setter in [false, true] {
            let (from, to) = if setter {
                (
                    AccessorRole::Setter.key(edge.implementation),
                    SlotKey::Setter(edge.overridden),
                )
            } else {
                (
                    AccessorRole::Getter.key(edge.implementation),
                    SlotKey::Getter(edge.overridden),
                )
            };
            if let Some(&slot) = slots.get(&from) {
                if bridged {
                    interface_bridges
                        .entry(to.clone())
                        .or_insert(Slot::AccessorBridge {
                            declared: edge.declared_type,
                            implemented: edge.implementation_type,
                            operands: operands.clone(),
                            setter,
                            target_slot: slot,
                        });
                }
                slots.entry(to).or_insert(slot);
            }
        }
    }
    Ok(())
}

/// The interface members `fid` implements, by the interface's own key, each with the declaration
/// a bridge against that number has to wear: `None` where the representations already agree.
///
/// The interface's number is placed program-wide rather than in a class's vtable, so there is no
/// entry in the class's table to put a bridge in. The bridge is recorded against the interface's
/// own key instead, and read where that number is filled — which is the arrangement a property
/// accessor's interface bridge already uses.
pub(super) fn interface_keys(
    representation: &dyn Representation,
    ir: &IrFile,
    function: &IrFunction,
    overridden_functions: &HashMap<FunId, Vec<FunId>>,
    fid: FunId,
) -> Result<Vec<(SlotKey, Option<FunId>)>, Unsupported> {
    let mut keys = Vec::new();
    for &overridden in overridden_functions.get(&fid).into_iter().flatten() {
        let owner = ir.functions[overridden as usize]
            .dispatch_receiver
            .and_then(|owner| ir.class_id_by_name(owner))
            .ok_or_else(|| {
                format!(
                    "an override of a method declared outside this file (`{}`)",
                    function.name
                )
            })?;
        if !ir.classes[owner as usize].is_interface {
            continue;
        }
        let matches =
            same_representation(representation, function, &ir.functions[overridden as usize]);
        keys.push((
            function_key(ir, owner, overridden),
            (!matches).then_some(overridden),
        ));
    }
    Ok(keys)
}

/// Point each interface key `fid` implements at `slot`, its own entry in `class`'s table.
pub(super) fn register_interface_keys(
    class: &IrClass,
    fid: FunId,
    slot: u32,
    keys: Vec<(SlotKey, Option<FunId>)>,
    slots: &mut HashMap<SlotKey, u32>,
    interface_bridges: &mut HashMap<SlotKey, Slot>,
) {
    for (key, bridge) in keys {
        // The number wears the INTERFACE's signature and converts; the slot map still points at
        // this method, because everything else that reads the map wants the implementation.
        // Which of the two a caller gets is decided where the number is filled, and it prefers
        // the bridge.
        if let Some(declared) = bridge {
            interface_bridges
                .entry(key.clone())
                .or_insert(Slot::Bridge {
                    declared,
                    // An INTERFACE's entry is a default an implementor inherits, and this slot is
                    // the interface's own table index — not that implementor's.
                    target_slot: (!class.is_interface).then_some(slot),
                    target: fid,
                });
        }
        slots.insert(key, slot);
    }
}

/// Whether an override is callable through the overridden slot's signature as it stands.
///
/// Kotlin permits a covariant return (`A` → `B`, both references), which changes nothing here, and
/// generic specialization (`T` → `Int`), which changes the machine representation. The second needs
/// a [`Slot::Bridge`] in the base's slot; this is the question that says which.
pub(super) fn same_representation(
    representation: &dyn Representation,
    implementation: &IrFunction,
    overridden: &IrFunction,
) -> bool {
    implementation.params.len() == overridden.params.len()
        && implementation
            .params
            .iter()
            .zip(&overridden.params)
            .all(|(a, b)| representation.same(*a, *b))
        && representation.same(implementation.ret, overridden.ret)
}
