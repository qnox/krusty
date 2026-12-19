//! Inheritance deduplication for JVM bridge methods.
//!
//! kotlinc's `BridgeLowering` does not re-emit a bridge on a subclass when a non-interface
//! superclass already provides a bridge with the same JVM `(name, descriptor)` — unless the
//! subclass itself declares an overriding implementation (in which case only `final` special
//! collection bridges are inherited).

use super::{BridgeTargetClass, DerivedBridgeMeta, OverrideBridgeFacts, SuperclassSources};
use crate::backend::SkipReason;
use krusty::backend::SourceClassMembers;
use krusty::fir::ResolvedDelegatedMember;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{Bridge, BridgeKind, IrFile, IrFunctionOverride, IrPropertyOverride};
use krusty::jvm::bridge_erasure::bridge_erasure;
use krusty::jvm::classreader::MethodSig;
use krusty::jvm::names::method_descriptor;
use krusty::types::{Ty, TypeName};
use std::collections::hash_map::Entry;

type BridgeSignature = (String, String);

struct SuperclassBridgeInventory {
    specials: Vec<BridgeSignature>,
    bridges: Vec<BridgeSignature>,
}

/// Finalize `IrClass::bridges` across inheritance:
/// 1. Mark `BRIDGE_SPECIAL` on non-interface type-safe collection bridges.
/// 2. Drop any `BRIDGE_SPECIAL` already present on a non-interface superclass chain.
/// 3. Drop any inherited-implementation (fake-override) bridge whose physical JVM
///    `(name, descriptor)` is already provided by a non-interface superclass bridge.
pub(super) fn finalize_inherited_bridges(
    ir: &mut IrFile,
    facts: &OverrideBridgeFacts<'_>,
    superclasses: &SuperclassSources<'_>,
    meta_by_class: &[Vec<DerivedBridgeMeta>],
) -> Result<(), SkipReason> {
    for class in &mut ir.classes {
        mark_class_special_bridges(class.is_interface, &mut class.bridges);
    }

    let file_class_index: HashMap<TypeName, usize> = ir
        .classes
        .iter()
        .enumerate()
        .map(|(cid, class)| (class.fq_name, cid))
        .collect();

    let file_specials: HashMap<TypeName, Vec<BridgeSignature>> = ir
        .classes
        .iter()
        .map(|class| {
            let methods = class
                .bridges
                .iter()
                .filter(|bridge| bridge.special)
                .map(published_special_signature)
                .chain(
                    superclasses
                        .abstract_overrides
                        .final_bridges(class.fq_name_id()),
                )
                .collect::<Vec<_>>();
            (class.fq_name, methods)
        })
        .collect();

    let file_bridges: HashMap<TypeName, Vec<BridgeSignature>> = ir
        .classes
        .iter()
        .enumerate()
        .map(|(cid, class)| {
            let meta = &meta_by_class[cid];
            assert_eq!(
                class.bridges.len(),
                meta.len(),
                "bridge metadata must stay aligned with derived bridges"
            );
            let methods = class
                .bridges
                .iter()
                .zip(meta.iter().copied())
                .map(|(bridge, bridge_meta)| {
                    physical_bridge_signature(ir, bridge, bridge_meta, superclasses.module_name)
                })
                .chain(
                    superclasses
                        .abstract_overrides
                        .final_bridges(class.fq_name_id()),
                )
                .collect::<Vec<_>>();
            (class.fq_name, methods)
        })
        .collect();

    let mut other_file_cache: HashMap<TypeName, SuperclassBridgeInventory> = HashMap::default();
    let mut retain_masks = Vec::with_capacity(ir.classes.len());
    for (class, meta) in ir.classes.iter().zip(meta_by_class) {
        let mut inherited_special = HashSet::default();
        let mut inherited_bridges = HashSet::default();
        for &superclass in ir.superclass_chain(class.fq_name) {
            if file_class_index.contains_key(&superclass) {
                if let Some(methods) = file_specials.get(&superclass) {
                    inherited_special.extend(methods.iter().cloned());
                }
                if let Some(methods) = file_bridges.get(&superclass) {
                    inherited_bridges.extend(methods.iter().cloned());
                }
                continue;
            }
            if let Some(members) = superclasses.module.source_class_members(superclass) {
                let inventory = match other_file_cache.entry(superclass) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(slot) => slot.insert(other_file_class_bridges(
                        ir,
                        facts,
                        superclasses,
                        superclass,
                        members,
                    )?),
                };
                inherited_special.extend(inventory.specials.iter().cloned());
                inherited_bridges.extend(inventory.bridges.iter().cloned());
                continue;
            }
            let Some(info) = superclasses.classpath.find_name(superclass) else {
                continue;
            };
            let is_kotlin = info.meta.class_kind.is_some();
            for method in &info.methods {
                if is_kotlin && is_inherited_special_bridge(method) {
                    inherited_special.insert((method.name.clone(), method.descriptor.clone()));
                }
                if is_inherited_bridge(method) {
                    inherited_bridges.insert((method.name.clone(), method.descriptor.clone()));
                }
            }
        }

        let mut visited_interfaces = HashSet::default();
        let mut interface_work: Vec<TypeName> = if class.is_interface {
            class.interfaces.iter().collect()
        } else {
            Vec::new()
        };
        while let Some(superinterface) = interface_work.pop() {
            if !visited_interfaces.insert(superinterface) {
                continue;
            }
            if let Some(&iface_cid) = file_class_index.get(&superinterface) {
                if let Some(methods) = file_bridges.get(&superinterface) {
                    inherited_bridges.extend(methods.iter().cloned());
                }
                interface_work.extend(ir.classes[iface_cid].interfaces.iter());
                continue;
            }
            if let Some(members) = superclasses.module.source_class_members(superinterface) {
                let inventory = match other_file_cache.entry(superinterface) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(slot) => slot.insert(other_file_class_bridges(
                        ir,
                        facts,
                        superclasses,
                        superinterface,
                        members,
                    )?),
                };
                inherited_bridges.extend(inventory.bridges.iter().cloned());
                if let Some(classifier) = superclasses.module.classifier(superinterface) {
                    interface_work.extend(classifier.supertypes.iter());
                }
                continue;
            }
            if let Some(info) = superclasses.classpath.find_name(superinterface) {
                for method in &info.methods {
                    if is_inherited_bridge(method) {
                        inherited_bridges.insert((method.name.clone(), method.descriptor.clone()));
                    }
                }
                interface_work.extend(info.interfaces.iter());
            }
        }

        // A superclass already published the final renamed bridge at a different result
        // (`final int remove(int)` over this bridge's erased `Object remove(int)`): this class
        // keeps only the ordinary erased bridge.
        let clear_special = class
            .bridges
            .iter()
            .map(|bridge| {
                !class.is_interface
                    && narrower_renamed_special(bridge)
                    && inherited_special.iter().any(|(name, descriptor)| {
                        *name == bridge.name
                            && jvm_parameters(descriptor)
                                == jvm_parameters(&method_descriptor(
                                    &bridge.erased_params,
                                    bridge.erased_ret,
                                ))
                            && *descriptor != published_special_signature(bridge).1
                            && *descriptor
                                != method_descriptor(&bridge.erased_params, bridge.erased_ret)
                    })
            })
            .collect::<Vec<_>>();
        // A superclass already made the erased descriptor final (`final Set keySet()`): this class
        // keeps only its final method at the narrower result, with no ordinary erased bridge.
        let collapse_erased = class
            .bridges
            .iter()
            .zip(clear_special.iter().copied())
            .map(|(bridge, clear)| {
                !clear
                    && narrower_renamed_special(bridge)
                    && inherited_special.contains(&(
                        bridge.name.clone(),
                        method_descriptor(&bridge.erased_params, bridge.erased_ret),
                    ))
            })
            .collect::<Vec<_>>();
        let keep = class
            .bridges
            .iter()
            .zip(meta.iter().copied())
            .zip(clear_special.iter().copied())
            .map(|((bridge, bridge_meta), clear)| {
                if !clear && inherited_special.contains(&published_special_signature(bridge)) {
                    return false;
                }
                if bridge_meta.declared_here {
                    return true;
                }
                let sig =
                    physical_bridge_signature(ir, bridge, bridge_meta, superclasses.module_name);
                !inherited_bridges.contains(&sig)
            })
            .collect::<Vec<_>>();
        retain_masks.push((keep, clear_special, collapse_erased));
    }

    for (class, (keep, clear_special, collapse_erased)) in ir.classes.iter_mut().zip(retain_masks) {
        for ((bridge, clear), collapse) in class
            .bridges
            .iter_mut()
            .zip(clear_special)
            .zip(collapse_erased)
        {
            if clear {
                bridge.special = false;
            } else if collapse {
                bridge.erased_ret = bridge.concrete_ret;
            }
        }
        let mut keep = keep.into_iter();
        class
            .bridges
            .retain(|_| keep.next().expect("one verdict per bridge"));
    }
    Ok(())
}

/// Plan the bridge inventory of a named source superclass declared in another file using the same
/// [`super::plan_class_bridges`] decision path used for active-file emission.
fn other_file_class_bridges(
    ir: &IrFile,
    facts: &OverrideBridgeFacts<'_>,
    superclasses: &SuperclassSources<'_>,
    superclass: TypeName,
    members: &SourceClassMembers,
) -> Result<SuperclassBridgeInventory, SkipReason> {
    let classifier = superclasses
        .module
        .classifier(superclass)
        .ok_or(SkipReason::Bridges)?;
    let is_interface = matches!(
        classifier.kind,
        krusty::libraries::TypeKind::Interface | krusty::libraries::TypeKind::Annotation
    );
    let is_value = classifier.value_underlying.is_some();
    let jvm_default = crate::declared_jvm_default::of_annotations(
        classifier.annotations.iter().map(|app| app.annotation),
        facts.jvm_default,
    );

    let mut function_overrides: Vec<IrFunctionOverride> = members
        .function_overrides
        .iter()
        .map(IrFunctionOverride::from_resolved)
        .collect();
    let mut property_overrides: Vec<IrPropertyOverride> = members
        .property_overrides
        .iter()
        .map(IrPropertyOverride::from_resolved)
        .collect();
    for delegation in &members.interface_delegations {
        for member in &delegation.members {
            match member {
                ResolvedDelegatedMember::Function(function) => {
                    function_overrides.extend(IrFunctionOverride::from_delegated_function(
                        superclass, function, None,
                    ));
                }
                ResolvedDelegatedMember::Property(property) => {
                    property_overrides.extend(IrPropertyOverride::from_delegated_property(
                        superclass, property, None, None,
                    ));
                }
            }
        }
    }

    let target = BridgeTargetClass {
        fq_name: superclass,
        superclass_chain: &members.superclass_chain,
        is_interface,
        is_value,
        jvm_default,
        active_cid: None,
        function_overrides: &function_overrides,
        property_overrides: &property_overrides,
        inherited_defaults: &members.inherited_defaults,
    };
    let mut bridges = Vec::new();
    let mut meta = Vec::new();
    super::plan_class_bridges(
        ir,
        &target,
        facts,
        superclasses,
        None,
        &mut bridges,
        &mut meta,
    )?;
    mark_class_special_bridges(is_interface, &mut bridges);

    let specials = bridges
        .iter()
        .filter(|bridge| bridge.special)
        .map(published_special_signature)
        .chain(superclasses.abstract_overrides.final_bridges(superclass))
        .collect();
    let all_bridges = bridges
        .iter()
        .zip(meta.iter().copied())
        .map(|(bridge, bridge_meta)| {
            physical_bridge_signature(ir, bridge, bridge_meta, superclasses.module_name)
        })
        .chain(superclasses.abstract_overrides.final_bridges(superclass))
        .collect();
    Ok(SuperclassBridgeInventory {
        specials,
        bridges: all_bridges,
    })
}

fn mark_class_special_bridges(is_interface: bool, bridges: &mut [Bridge]) {
    if is_interface {
        return;
    }
    for bridge in bridges {
        // A source interface's type-safe bridge stays abstract/overridable. The JVM forbids
        // `final` interface methods, so only a class-owned bridge takes BRIDGE_SPECIAL.
        if bridge.kind == BridgeKind::Function && bridge.collection_barrier.is_some() {
            bridge.special = true;
        }
    }
}

/// The `(name, descriptor)` a special bridge makes final. A renamed member with a narrower
/// reference result finalizes that result (`final String remove(int)`); every other special
/// bridge finalizes the erased descriptor.
fn published_special_signature(bridge: &Bridge) -> BridgeSignature {
    let result = if narrower_renamed_special(bridge) {
        krusty::jvm::physical_type::ir_ty_to_jvm(&bridge.concrete_ret)
    } else {
        bridge.erased_ret
    };
    (
        bridge.name.clone(),
        method_descriptor(&bridge.erased_params, result),
    )
}

/// The emitter splits this bridge into a final method at the implementation result and an
/// ordinary erased bridge, so the final method is not at the erased return recorded on it.
fn narrower_renamed_special(bridge: &Bridge) -> bool {
    if !bridge.special || bridge.target_ret.is_some() || bridge.collection_barrier.is_some() {
        return false;
    }
    if !matches!(
        bridge.kind,
        BridgeKind::Function | BridgeKind::PropertyGetter
    ) {
        return false;
    }
    let concrete = krusty::jvm::physical_type::ir_ty_to_jvm(&bridge.concrete_ret);
    let erased = krusty::jvm::physical_type::ir_ty_to_jvm(&bridge.erased_ret);
    concrete.is_reference() && erased.is_reference() && concrete != erased
}

fn jvm_parameters(descriptor: &str) -> &str {
    descriptor
        .split_once(')')
        .map_or(descriptor, |(parameters, _)| parameters)
}

/// kotlinc's `BridgeLowering` blacklists the special bridge of every overridden declaration in a
/// Kotlin superclass: a Kotlin class that first takes `size` from a collection already carries the
/// final `size()` bridge to its `getSize()`, including through an inherited fake override, so a
/// subclass must not declare it again (`IncompatibleClassChangeError: overrides final method`).
pub(super) fn inherits_final_special_bridge(
    ir: &IrFile,
    superclass_chain: &[TypeName],
    superclasses: &SuperclassSources<'_>,
    name: &str,
    descriptor: &str,
) -> bool {
    for &superclass in superclass_chain {
        if ir.classes.iter().any(|class| class.fq_name == superclass) {
            continue;
        }
        if superclasses
            .module
            .source_class_members(superclass)
            .is_some()
        {
            if superclasses
                .abstract_overrides
                .final_bridges(superclass)
                .iter()
                .any(|(bridge, bridge_descriptor)| {
                    bridge == name && bridge_descriptor == descriptor
                })
            {
                return true;
            }
            continue;
        }
        let Some(info) = superclasses.classpath.find_name(superclass) else {
            continue;
        };
        if info.meta.class_kind.is_some()
            && info.methods.iter().any(|method| {
                method.name == name
                    && method.descriptor == descriptor
                    && is_inherited_special_bridge(method)
            })
        {
            return true;
        }
    }
    false
}

/// A superclass method that is a concrete/non-abstract `ACC_BRIDGE` instance method inherited by
/// subclasses across packages.
fn is_inherited_bridge(method: &MethodSig) -> bool {
    method.is_bridge()
        && !method.is_abstract()
        && !method.is_static()
        && !method.is_private()
        && (method.is_public() || method.is_protected())
}

/// A superclass method that IS the special bridge a subclass inherits: a final `ACC_BRIDGE`
/// instance method.
fn is_inherited_special_bridge(method: &MethodSig) -> bool {
    method.is_final() && is_inherited_bridge(method)
}

/// Physical JVM `(name, descriptor)` a derived `bridge` carries once value-class mangling,
/// carrier erasure, suspend CPS lowering, and internal module suffixes have run.
fn physical_bridge_signature(
    ir: &IrFile,
    bridge: &Bridge,
    meta: DerivedBridgeMeta,
    module_name: &str,
) -> BridgeSignature {
    let erased_params: Vec<Ty> = bridge
        .erased_params
        .iter()
        .copied()
        .map(bridge_erasure)
        .collect();
    let erased_ret = bridge_erasure(bridge.erased_ret);
    let mut jvm_name = if meta.physical_name || bridge.kind == BridgeKind::ValueClassInterfaceEntry
    {
        bridge.name.clone()
    } else {
        crate::value_classes::module_member_jvm_name(
            ir,
            &bridge.name,
            &erased_params,
            &erased_ret,
            bridge.suspends,
        )
    };
    if meta.module_internal_overridden {
        jvm_name.push_str(&crate::internal_names::module_suffix(module_name));
    }
    let mut carrier_params: Vec<Ty> = erased_params
        .iter()
        .copied()
        .map(|ty| crate::value_classes::module_member_carrier(ir, ty))
        .collect();
    let carrier_ret = if bridge.suspends {
        carrier_params.push(Ty::obj("kotlin/coroutines/Continuation"));
        Ty::nullable(Ty::obj("kotlin/Any"))
    } else {
        crate::value_classes::module_member_carrier(ir, erased_ret)
    };
    (jvm_name, method_descriptor(&carrier_params, carrier_ret))
}
