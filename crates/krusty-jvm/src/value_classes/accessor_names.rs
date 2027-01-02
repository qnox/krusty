//! JVM names of synthesized value-class property accessors.
//!
//! A property the backend synthesizes (`getter` absent, backing field present) has no callable
//! of its own. Its JVM spelling is a fact of that property. A call is renamed only when an
//! earlier pass bound that exact call to the property; a missing expression or a callee that is
//! not that virtual accessor is a broken binding. A representation rewrite that replaces the
//! call retires the binding with it. A property-accessor bridge is retargeted only when its
//! selected implementation is this property. Function bridges and a same-spelled accessor of
//! another declaration keep their targets.

use super::local_members::LocalMembers;
use super::member_names::{accessor_type_is_value_class, vc_mangle};
use super::{desc, erase, repr_of_ty, Repr, Under};
use krusty::ir::{
    BridgeAccessorRole, BridgeKind, Callee, ExprId, IrExpr, IrFile, IrLocalPropertyLayout,
    IrStaticAccessor, JvmAccessorSide,
};
use krusty::jvm::names::property_getter_name;
use krusty::names::property_setter_name;
use krusty::types::Ty;

/// Drop the accessor binding on `call`. The representation pass replaced that call, so the
/// virtual accessor it named no longer exists.
pub(super) fn retire_replaced_accessor_call(ir: &mut IrFile, call: ExprId) {
    ir.synthesized_accessor_calls.remove(&call);
}

/// A backed property whose accessors the compiler writes, with any `@JvmName` written on them.
struct DefaultAccessors {
    index: usize,
    name: String,
    ty: Ty,
    written_getter: Option<String>,
    written_setter: Option<String>,
}

pub(super) fn stamp_synthesized(ir: &mut IrFile, under: &Under) {
    let local = LocalMembers::of(ir);
    for class_index in 0..ir.classes.len() {
        let class = ir.classes[class_index].fq_name;
        let properties: Vec<DefaultAccessors> = ir.classes[class_index]
            .properties
            .iter()
            .enumerate()
            .filter(|(_, property)| property.getter.is_none() && property.backing_field.is_some())
            .map(|(index, property)| DefaultAccessors {
                index,
                name: property.name.clone(),
                ty: property.ty,
                // Module realization already gave a default accessor its written `@JvmName`.
                written_getter: ir
                    .jvm_property_accessor_name(class, index as u32, JvmAccessorSide::Getter)
                    .map(str::to_owned),
                written_setter: ir
                    .jvm_property_accessor_name(class, index as u32, JvmAccessorSide::Setter)
                    .map(str::to_owned),
            })
            .collect();
        for DefaultAccessors {
            index,
            name,
            ty,
            written_getter,
            written_setter,
        } in properties
        {
            // The property's own accessor is mangled only when its own type -- through its erased
            // upper bound, so `val z: T` with `T : Z?` counts -- is a value class. When it merely
            // overrides a value-class property (`override val p: Nothing?`), the own accessor
            // keeps the plain spelling and its bridge carries the supertype's name.
            if !accessor_type_is_value_class(&ty, under) {
                continue;
            }
            // A written `@JvmName` is the accessor's whole JVM name: kotlinc does not mangle it.
            let keeps =
                |side| local.accessor_keeps_source_name(ir, class_index as u32, index as u32, side);
            let getter = written_getter.unwrap_or_else(|| {
                let plain = property_getter_name(&name);
                if keeps(JvmAccessorSide::Getter) {
                    return plain;
                }
                vc_mangle(&plain, &[], &ty, under, false, false)
            });
            let setter = written_setter.unwrap_or_else(|| {
                let plain = property_setter_name(&name);
                if keeps(JvmAccessorSide::Setter) {
                    return plain;
                }
                vc_mangle(
                    &plain,
                    std::slice::from_ref(&ty),
                    &Ty::Unit,
                    under,
                    false,
                    false,
                )
            });
            // The mangled getter returns the carrier, so a call bound to it is described by the
            // carrier too: a descriptor spelling the value class would name a method that does
            // not exist, and would read its result as the box.
            let result = match repr_of_ty(&ty, under) {
                Repr::Unboxed(_) => Some(format!("(){}", desc(&erase(&ty, under)))),
                _ => None,
            };
            rename_bound_calls(
                ir,
                class_index as u32,
                index as u32,
                &getter,
                result.as_deref(),
            );
            retarget_property_bridges(ir, class_index, index as u32, &getter, &setter);
            let class = ir.classes[class_index].fq_name;
            let index = index as u32;
            ir.set_jvm_property_accessor_name(class, index, JvmAccessorSide::Getter, getter);
            ir.set_jvm_property_accessor_name(class, index, JvmAccessorSide::Setter, setter);
        }
    }
    retarget_inherited_getter_bridges(ir);
}

/// A getter bridge whose implementation is another class's member (a superclass property, or an
/// interface's default) calls the name that declaration's getter was realized under. A bridge
/// targeting one of this class's own methods (e.g. an interface-delegated getter) keeps its own
/// realized target name.
fn retarget_inherited_getter_bridges(ir: &mut IrFile) {
    let mut targets = Vec::new();
    for (class_index, class) in ir.classes.iter().enumerate() {
        for (bridge_index, bridge) in class.bridges.iter().enumerate() {
            if bridge.kind != BridgeKind::PropertyGetter
                || bridge.target_function.is_some()
                || bridge.forwarded_member.is_some()
            {
                continue;
            }
            let Some(implementation) = bridge.property_implementation else {
                continue;
            };
            let Some(IrLocalPropertyLayout::Member {
                class: declaring,
                property,
                getter,
                ..
            }) = ir.local_property_layouts.get(&implementation.property)
            else {
                continue;
            };
            if *declaring as usize == class_index {
                continue;
            }
            let realized = match getter {
                Some(getter) => Some(ir.functions[*getter as usize].name.as_str()),
                None => ir.jvm_property_accessor_name(
                    ir.classes[*declaring as usize].fq_name,
                    *property,
                    JvmAccessorSide::Getter,
                ),
            };
            if let Some(realized) = realized {
                targets.push((class_index, bridge_index, realized.to_owned()));
            }
        }
    }
    for (class, bridge, target) in targets {
        ir.classes[class].bridges[bridge].target_name = Some(target);
    }
}

fn rename_bound_calls(
    ir: &mut IrFile,
    class: u32,
    property: u32,
    getter: &str,
    descriptor_of_carrier: Option<&str>,
) {
    let calls = ir
        .synthesized_accessor_calls
        .iter()
        .filter(|(_, binding)| binding.class == class && binding.property == property)
        .map(|(call, _)| *call)
        .collect::<Vec<_>>();
    for call in calls {
        let Some(expression) = ir.exprs.get_mut(call as usize) else {
            panic!("synthesized accessor binding {call} does not name an expression");
        };
        let IrExpr::Call {
            callee: call_callee,
            ..
        } = expression
        else {
            panic!("synthesized accessor binding {call} is not a virtual call");
        };
        let Callee::Virtual {
            name, descriptor, ..
        } = &mut **call_callee
        else {
            panic!("synthesized accessor binding {call} is not a virtual call");
        };
        *name = getter.to_string();
        if let Some(carrier) = descriptor_of_carrier {
            *descriptor = carrier.to_string();
        }
    }
}

fn retarget_property_bridges(
    ir: &mut IrFile,
    class_index: usize,
    property_index: u32,
    getter: &str,
    setter: &str,
) {
    for owner in &mut ir.classes {
        for bridge in &mut owner.bridges {
            let Some(implementation) = bridge.property_implementation else {
                continue;
            };
            // An identity this file did not lay out is not this member. Spelling is not a substitute.
            let Some(layout) = ir.local_property_layouts.get(&implementation.property) else {
                continue;
            };
            let IrLocalPropertyLayout::Member {
                class, property, ..
            } = layout
            else {
                panic!(
                    "a property-accessor bridge delegates to a property that is not a class member"
                );
            };
            if *class as usize != class_index || *property != property_index {
                continue;
            }
            let mangled = match (bridge.kind, implementation.accessor) {
                (BridgeKind::PropertyGetter, BridgeAccessorRole::Getter) => getter,
                (BridgeKind::PropertySetter, BridgeAccessorRole::Setter) => setter,
                _ => panic!(
                    "property bridge kind {:?} does not match accessor {:?}",
                    bridge.kind, implementation.accessor
                ),
            };
            bridge.target_name = Some(mangled.to_string());
        }
    }
}

/// A facade-owned value-class `var`'s default setter name. The SETTER's name is decided by its
/// parameter, not by the storage: a value-class parameter always contributes to the hash, whether
/// the field behind it holds the carrier or the box. `var nullableScalar: Crate?` keeps a boxed
/// field AND takes `setNullableScalar-<hash>(Crate)`, which tying the two decisions together left
/// unmangled. (The getter keeps its plain name: a value-class RESULT alone contributes no hash
/// inside a file class.)
pub(super) fn stamp_facade_setter(ir: &mut IrFile, storage: u32, declared: Ty, under: &Under) {
    let property = &ir.statics[storage as usize];
    if !property.is_var
        || !property.is_facade_owned()
        || property.accessors.setter != IrStaticAccessor::Default
        || !accessor_type_is_value_class(&declared, under)
        || ir
            .jvm_static_accessor_name(storage, JvmAccessorSide::Setter)
            .is_some()
    {
        return;
    }
    let plain = property_setter_name(&property.name);
    let setter = vc_mangle(
        &plain,
        std::slice::from_ref(&declared),
        &Ty::Unit,
        under,
        false,
        false,
    );
    if setter != plain {
        ir.set_jvm_static_accessor_name(storage, JvmAccessorSide::Setter, setter);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        rename_bound_calls, retarget_property_bridges, retire_replaced_accessor_call,
        stamp_facade_setter, stamp_synthesized, Under,
    };
    use krusty::fir::PropertyId;
    use krusty::ir::{
        Bridge, BridgeAccessorRole, BridgeKind, BridgePropertyImplementation, Callee,
        IrAccessorLines, IrClass, IrExpr, IrFile, IrLocalPropertyLayout, IrStatic,
        IrStaticAccessor, IrStaticAccessors, IrStaticPhases, JvmAccessorSide,
        SynthesizedAccessorCall,
    };
    use krusty::types::{type_name, Ty, Visibility};

    fn unsigned_under() -> Under {
        let mut under = Under::default();
        for semantic in [Ty::UByte, Ty::UShort, Ty::UInt, Ty::ULong] {
            under.insert(
                semantic.kotlin_class_internal().unwrap(),
                semantic.scalar_value_repr().unwrap(),
            );
        }
        under
    }

    fn facade_var(name: &str, ty: Ty, accessors: IrStaticAccessors) -> IrStatic {
        IrStatic {
            name: name.to_string(),
            ty,
            init: None,
            is_var: true,
            is_const: false,
            is_lateinit: false,
            owner: None,
            visibility: Visibility::Public,
            erased_declared_ty: None,
            accessors,
            line: 1,
            accessor_lines: IrAccessorLines::default(),
            source_order: 0,
            property_delegate: false,
            deferred: false,
            phase: IrStaticPhases::default(),
        }
    }

    fn implementation(
        property: PropertyId,
        accessor: BridgeAccessorRole,
    ) -> BridgePropertyImplementation {
        BridgePropertyImplementation { property, accessor }
    }

    fn accessor_bridge(
        kind: BridgeKind,
        property_implementation: Option<BridgePropertyImplementation>,
        name: &str,
    ) -> Bridge {
        Bridge {
            kind,
            target_function: None,
            overridden_owner: None,
            collection_barrier: None,
            parameters: Vec::new(),
            name: name.to_string(),
            erased_params: Vec::new(),
            erased_ret: Ty::obj("kotlin/Any"),
            concrete_params: Vec::new(),
            concrete_ret: Ty::obj("kotlin/Result"),
            target_ret: None,
            barrier_plan: None,
            special: false,
            module_name_bridge: false,
            target_name: None,
            property_implementation,
            suspends: false,
            forwarded_member: None,
        }
    }

    fn member(class: u32, property: u32) -> IrLocalPropertyLayout {
        IrLocalPropertyLayout::Member {
            class,
            owner: type_name("sample/Foo"),
            backing_field: Some(0),
            getter: None,
            setter: None,
            interface: false,
            name: "result".to_string(),
            ty: Ty::obj("kotlin/Result"),
            mutable: false,
            private: false,
            context_parameters: Vec::new(),
            property,
        }
    }

    #[test]
    fn a_property_bridge_retargets_only_its_selected_implementation() {
        let selected = PropertyId::from_raw(1);
        let other = PropertyId::from_raw(2);
        let mut ir = IrFile::default();
        let class = ir.add_class(IrClass::synthetic(type_name("sample/Foo")));
        let unlaid = PropertyId::from_raw(3);
        ir.local_property_layouts.insert(selected, member(class, 0));
        ir.local_property_layouts.insert(other, member(class, 1));
        ir.classes[class as usize].bridges.extend([
            accessor_bridge(
                BridgeKind::PropertyGetter,
                Some(implementation(selected, BridgeAccessorRole::Getter)),
                "getResult",
            ),
            accessor_bridge(
                BridgeKind::PropertyGetter,
                Some(implementation(other, BridgeAccessorRole::Getter)),
                "getResult",
            ),
            accessor_bridge(BridgeKind::PropertyGetter, None, "getResult"),
            accessor_bridge(
                BridgeKind::PropertyGetter,
                Some(implementation(unlaid, BridgeAccessorRole::Getter)),
                "getResult",
            ),
            accessor_bridge(
                BridgeKind::PropertySetter,
                Some(implementation(selected, BridgeAccessorRole::Setter)),
                "setResult",
            ),
        ]);
        retarget_property_bridges(
            &mut ir,
            class as usize,
            0,
            "getResult-impl",
            "setResult-impl",
        );
        let bridges = &ir.classes[class as usize].bridges;
        assert_eq!(bridges[0].target_name.as_deref(), Some("getResult-impl"));
        assert_eq!(bridges[1].target_name, None);
        assert_eq!(bridges[2].target_name, None);
        assert_eq!(bridges[3].target_name, None);
        assert_eq!(bridges[4].target_name.as_deref(), Some("setResult-impl"));
    }

    #[test]
    #[should_panic(expected = "does not match accessor")]
    fn a_property_bridge_whose_role_disagrees_with_its_kind_is_not_retargeted_by_spelling() {
        let selected = PropertyId::from_raw(1);
        let mut ir = IrFile::default();
        let class = ir.add_class(IrClass::synthetic(type_name("sample/Foo")));
        ir.local_property_layouts.insert(selected, member(class, 0));
        ir.classes[class as usize].bridges.push(accessor_bridge(
            BridgeKind::PropertyGetter,
            Some(implementation(selected, BridgeAccessorRole::Setter)),
            "getResult",
        ));
        retarget_property_bridges(
            &mut ir,
            class as usize,
            0,
            "getResult-impl",
            "setResult-impl",
        );
    }

    fn virtual_getter(name: &str) -> IrExpr {
        IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: type_name("sample/Foo"),
                name: name.to_string(),
                descriptor: "()Ljava/lang/Object;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: None,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        }
    }

    #[test]
    fn a_bound_virtual_call_takes_the_property_accessor_name() {
        let mut ir = IrFile::default();
        let call = ir.add_expr(virtual_getter("getResult"));
        ir.synthesized_accessor_calls.insert(
            call,
            SynthesizedAccessorCall {
                class: 0,
                property: 0,
            },
        );
        rename_bound_calls(&mut ir, 0, 0, "getResult-impl", None);
        let IrExpr::Call {
            callee: call_callee,
            ..
        } = &ir.exprs[call as usize]
        else {
            panic!("the bound call stayed virtual");
        };
        let Callee::Virtual { name, .. } = &**call_callee else {
            panic!("the bound call stayed virtual");
        };
        assert_eq!(name, "getResult-impl");
    }

    #[test]
    #[should_panic(expected = "does not name an expression")]
    fn a_missing_bound_call_is_not_ignored() {
        let mut ir = IrFile::default();
        ir.synthesized_accessor_calls.insert(
            4,
            SynthesizedAccessorCall {
                class: 0,
                property: 0,
            },
        );
        rename_bound_calls(&mut ir, 0, 0, "getResult-impl", None);
    }

    #[test]
    fn a_replaced_accessor_call_retires_its_binding() {
        let mut ir = IrFile::default();
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(0)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        ir.synthesized_accessor_calls.insert(
            call,
            SynthesizedAccessorCall {
                class: 0,
                property: 0,
            },
        );
        retire_replaced_accessor_call(&mut ir, call);
        rename_bound_calls(&mut ir, 0, 0, "getResult-impl", None);
        assert!(
            matches!(
                &ir.exprs[call as usize],
                IrExpr::Call {
                    callee: call_callee,
                    ..
                } if matches!(&**call_callee, Callee::Local { function: 0, .. })
            ),
            "a retired binding is not renamed"
        );
    }

    #[test]
    #[should_panic(expected = "is not a virtual call")]
    fn a_bound_call_that_is_not_virtual_is_not_left_plain() {
        let mut ir = IrFile::default();
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(0)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        ir.synthesized_accessor_calls.insert(
            call,
            SynthesizedAccessorCall {
                class: 0,
                property: 0,
            },
        );
        rename_bound_calls(&mut ir, 0, 0, "getResult-impl", None);
    }

    #[test]
    fn facade_setter_mangles_unsigned_and_custom_getter_default_setters() {
        let under = unsigned_under();
        let mut ir = IrFile::default();
        ir.statics
            .push(facade_var("gb", Ty::UByte, IrStaticAccessors::DEFAULT));
        ir.statics.push(facade_var(
            "gbn",
            Ty::nullable(Ty::UByte),
            IrStaticAccessors::DEFAULT,
        ));
        ir.statics
            .push(facade_var("gi", Ty::UInt, IrStaticAccessors::DEFAULT));
        ir.statics.push(facade_var(
            "gk",
            Ty::UInt,
            IrStaticAccessors {
                getter: IrStaticAccessor::Declared,
                setter: IrStaticAccessor::Default,
            },
        ));
        ir.statics.push(facade_var(
            "gl",
            Ty::UInt,
            IrStaticAccessors {
                getter: IrStaticAccessor::Default,
                setter: IrStaticAccessor::Declared,
            },
        ));
        ir.statics
            .push(facade_var("gj", Ty::UInt, IrStaticAccessors::DEFAULT));
        ir.set_jvm_static_accessor_name(5, JvmAccessorSide::Setter, "customSet".to_string());
        ir.statics.push(facade_var(
            "res",
            Ty::obj("kotlin/Result"),
            IrStaticAccessors::DEFAULT,
        ));
        let mut result_under = under.clone();
        result_under.insert(type_name("kotlin/Result"), Ty::obj("kotlin/Any"));

        for si in 0..ir.statics.len() {
            let declared = ir.statics[si].ty;
            stamp_facade_setter(&mut ir, si as u32, declared, &result_under);
        }

        assert_eq!(
            ir.jvm_static_accessor_name(0, JvmAccessorSide::Setter),
            Some("setGb-7apg3OU")
        );
        assert_eq!(
            ir.jvm_static_accessor_name(1, JvmAccessorSide::Setter),
            Some("setGbn-3swpYEE")
        );
        assert_eq!(
            ir.jvm_static_accessor_name(2, JvmAccessorSide::Setter),
            Some("setGi-WZ4Q5Ns")
        );
        assert_eq!(
            ir.jvm_static_accessor_name(3, JvmAccessorSide::Setter),
            Some("setGk-WZ4Q5Ns")
        );
        assert_eq!(
            ir.jvm_static_accessor_name(4, JvmAccessorSide::Setter),
            None
        );
        assert_eq!(
            ir.jvm_static_accessor_name(5, JvmAccessorSide::Setter),
            Some("customSet")
        );
        assert_eq!(
            ir.jvm_static_accessor_name(6, JvmAccessorSide::Setter),
            None
        );
    }

    #[test]
    fn inherited_getter_bridge_keeps_own_delegated_target_function() {
        let mut ir = IrFile::default();
        let owner = ir.add_class(IrClass::synthetic(type_name("sample/Owner")));
        let inherited = ir.add_class(IrClass::synthetic(type_name("sample/Inherited")));
        let delegated = ir.add_class(IrClass::synthetic(type_name("sample/Delegated")));
        let property = PropertyId::from_raw(1);
        ir.local_property_layouts.insert(
            property,
            IrLocalPropertyLayout::Member {
                class: owner,
                owner: type_name("sample/Owner"),
                backing_field: Some(0),
                getter: None,
                setter: None,
                interface: false,
                name: "p".to_string(),
                ty: Ty::obj("kotlin/Result"),
                mutable: false,
                private: false,
                context_parameters: Vec::new(),
                property: 0,
            },
        );
        ir.set_jvm_property_accessor_name(
            type_name("sample/Owner"),
            0,
            JvmAccessorSide::Getter,
            "getP-owner".to_string(),
        );
        ir.classes[inherited as usize].bridges.push(accessor_bridge(
            BridgeKind::PropertyGetter,
            Some(implementation(property, BridgeAccessorRole::Getter)),
            "getP",
        ));
        let mut delegated_bridge = accessor_bridge(
            BridgeKind::PropertyGetter,
            Some(implementation(property, BridgeAccessorRole::Getter)),
            "getP",
        );
        delegated_bridge.target_function = Some(0);
        delegated_bridge.target_name = Some("getP-delegated".to_string());
        ir.classes[delegated as usize]
            .bridges
            .push(delegated_bridge);

        stamp_synthesized(&mut ir, &Under::default());

        assert_eq!(
            ir.classes[inherited as usize].bridges[0]
                .target_name
                .as_deref(),
            Some("getP-owner")
        );
        assert_eq!(
            ir.classes[delegated as usize].bridges[0]
                .target_name
                .as_deref(),
            Some("getP-delegated")
        );
    }
}
