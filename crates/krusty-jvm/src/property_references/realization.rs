//! What the JVM found at the other end of each synthesized property reference.
//!
//! The common-IR [`krusty::ir::PropRef`] says which property a reference names and what its
//! `KProperty` surface is. THIS table says what the JVM selected for it: the accessor names the
//! declaration carries, the exact module functions those accessors are, the physical return the
//! selected getter declares, which realization shape the selection landed on, and whether the
//! property is a value class's own storage. None of that is a Kotlin declaration fact, so none of
//! it belongs on the common record — and every one of them is an answer a later representation
//! pass would otherwise have to rebuild from a spelling or read back out of a rendered descriptor,
//! which is how this area produced references to methods that are declared nowhere.
//!
//! The key is the synthesized reference class's own internal name. It is minted exactly once, by
//! [`super::realize`], at the moment the reference is realized; nothing else can produce another
//! with it, and it survives every later pass because the class it names does.

use krusty::fx_hash::HashMap;

use krusty::ir::{ExprId, FunId, IrConst, IrExpr};
use krusty::types::{Ty, TypeName};

/// The physical accessor a property reference calls.
///
/// This is a JVM realization shape, not a Kotlin declaration kind: `Extension` and `AccessBridge`
/// are both static accessors taking their receiver first, and only the selection that made them
/// knows which is which. A pass that reads a neighbouring `Some`/`None` instead rebuilds an
/// extension's hash-mangled name for a member whose declaration is `-impl`-suffixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PropertyAccessorRole {
    /// An instance accessor on the owner (`Z.getXx()`), or a static one on the file facade for a
    /// top-level property.
    Member,
    /// A static accessor on the declaring file's facade, taking the extension receiver first.
    Extension,
    /// A synthetic `access$…` on the owner, selected because the property (or its setter) is
    /// private and the reference is built outside it.
    AccessBridge,
}

/// The named object each accessor of a referenced `@JvmStatic` property is a static of; each side
/// is independent because the annotation may sit on one accessor alone.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ObjectStaticAccessors {
    pub getter: Option<TypeName>,
    pub setter: Option<TypeName>,
}

/// The JVM's answer for one property reference.
#[derive(Clone, Debug)]
pub(crate) struct PropertyReferenceRealization {
    /// The accessor names the DECLARATION carries, before any `access$…` bridge is put in front of
    /// them and before any value-class mangling.
    ///
    /// Selection already resolved these — a `@get:JvmName("readY")` accessor is named `readY`
    /// here, whatever the property is spelled. A later pass that rebuilds them from the property's
    /// name discards that answer and names a method the declaration does not have.
    pub declared_getter_name: String,
    pub declared_setter_name: Option<String>,
    /// The semantic parameters the selected source accessors declare ahead of a setter's value:
    /// the context parameters, then the extension receiver. The value-class pass mangles the
    /// accessor names over exactly these, as the declaration side does; a dependency's names are
    /// already physical and record none.
    pub declared_accessor_parameters: Vec<Ty>,
    pub accessor_role: PropertyAccessorRole,
    /// The PRIVATE static storage whose synthetic `access$…$p` bridges on its static owner the
    /// getter and setter are, each side on its own; the reference still reflects the declared
    /// accessor names.
    pub bridged_getter: Option<crate::private_static_access::BridgedStorage>,
    pub bridged_setter: Option<crate::private_static_access::BridgedStorage>,
    /// The reflected owner is a package (a file facade), which kotlinc flags as top-level. A
    /// companion-block property is a static member of its declaring class instead.
    pub package_owner: bool,
    /// The accessors are written on this module's file facade: a top-level property, an extension
    /// property included, and not a member whose placement merely has no dispatch owner. kotlinc
    /// exempts a value-class RESULT from the mangling hash only there.
    pub declared_on_file_facade: bool,
    /// The exact module functions the selected accessors ARE, when this module declares them.
    ///
    /// This is the accessor's identity. The `access$…` bridge a private member is reached through
    /// exists for one exact method, and naming it by rebuilding a mangled spelling and looking for
    /// a method that answers to it makes a spelling the authority over a declaration.
    /// The class and property the reference selected, when a class of this file declares it.
    pub declared_member: Option<(krusty::ir::ClassId, u32)>,
    pub getter_function: Option<FunId>,
    pub setter_function: Option<FunId>,
    /// The selected module declaration requires the module suffix on this accessor. These facts
    /// are recorded while the property identity is still available; the late JVM naming pass
    /// must not rediscover them from an owner and spelling.
    pub module_suffix_getter: bool,
    pub module_suffix_setter: bool,
    /// The PHYSICAL return the selected getter declares, whenever the declaration publishes one.
    ///
    /// A specialized generic property (`Pair<UInt, _>::first`) has semantic type `UInt` while its
    /// declaration still exposes `getFirst(): Object` — that object IS the box, and no value-class
    /// realization applies to it. Recording the declared return here is what lets a later pass
    /// tell the two apart without parsing the answer back out of a descriptor it rendered.
    ///
    /// The value-class pass updates this in step whenever it realizes the accessor over a carrier,
    /// so a reader always sees the return of the accessor the reference currently names.
    pub physical_getter_ret: Option<Ty>,
    /// The PHYSICAL value type the selected setter declares, recorded and kept in step exactly as
    /// [`Self::physical_getter_ret`] is.
    pub physical_setter_value: Option<Ty>,
    /// Exact semantic payload of a selected compile-time constant property. The carrier returns
    /// this value directly, as kotlinc does, instead of inventing a getter or reading storage.
    pub getter_constant: Option<krusty::ir::IrConst>,
    /// The line the constant's declaration is on in this file, or 0: kotlinc marks the constant
    /// there, ahead of the reference's own line at the return.
    pub getter_constant_line: u32,
    /// The storage the reference reads and writes directly, when the selected declaration is
    /// realized as a field (`@JvmField`, a dependency's field-backed property) rather than through
    /// accessors. Decided where the declaration was selected, from its own realization; nothing
    /// later looks a field up by owner and spelling.
    pub getter_field: Option<PropertyFieldAccess>,
    pub setter_field: Option<PropertyFieldAccess>,
    /// The selected property IS the underlying storage of the value class that declares it.
    ///
    /// Reading it is the unbox itself: the reference reports its getter (`Z.getX()I`) and reads
    /// the box with `unbox-impl`, never a static realization over the carrier. A value class's
    /// underlying property has no distinguishing spelling, so this is taken from the declaration's
    /// own storage position — the class's sole field — or, for a dependency, from the underlying
    /// property its `@Metadata` publishes.
    pub declares_value_class_storage: bool,
    /// The accessor spellings are already the final JVM names published by a dependency provider.
    /// Source declarations carry pre-realization names and let the value-class pass materialize
    /// their suffix/hash; a physical name must never be mangled a second time.
    pub accessor_names_are_physical: bool,
    /// The selected accessor exchanges this value class's erased carrier, while the erased
    /// `KProperty` surface exchanges its boxed object through `Object`.
    pub boxed_value_class: Option<TypeName>,
    /// The reference receiver is this value class's boxed object while the selected static
    /// accessor consumes its erased carrier.
    pub unboxed_receiver_value_class: Option<TypeName>,
    /// For each context argument the carrier binds, the value class whose carrier the selected
    /// accessor takes in its place, read out of `boundContextArguments` as the boxed object.
    pub unboxed_context_value_classes: Vec<Option<(TypeName, Ty)>>,
    /// Per-accessor static call owners selected for cross-package protected bridges. These stay
    /// separate because a public getter may be paired with a protected setter.
    pub getter_bridge_owner: Option<TypeName>,
    pub setter_bridge_owner: Option<TypeName>,
    /// The named object whose static `@JvmStatic` accessor each side of the reference calls. Such
    /// an accessor takes the contexts and the value but no receiver, so the carrier neither loads
    /// the receiver it captured for reflection nor dispatches on it.
    pub object_static: ObjectStaticAccessors,
    /// The selected declaration's getter signature reported to Kotlin reflection when the
    /// physical call is redirected through a bridge.
    ///
    /// A bridge is an invocation detail, not a new property identity. Keeping the declaration
    /// signature here makes immutable and mutable views of the same property compare equal even
    /// when only the mutable carrier needs an access bridge for a private setter.
    pub reflection_getter: Option<(String, String)>,
    /// A protected accessor referenced from a subclass in another package needs a static bridge on
    /// that subclass: the generated reference carrier is not itself a subclass and therefore
    /// cannot issue the protected call. Getter and setter are independent because Kotlin permits a
    /// public property with a protected setter.
    pub protected_bridge: Option<ProtectedReferenceBridgeIntent>,
    /// The bridges the carrier calls in place of the protected getter and setter, which the bridge
    /// owner declares in its synthetic-accessor plan.
    pub protected_getter_bridge: Option<ProtectedReferenceBridgeMethod>,
    pub protected_setter_bridge: Option<ProtectedReferenceBridgeMethod>,
    /// The private member property whose owner's `access$get<X>$p`/`access$set<X>$p` the carrier
    /// calls, which that owner declares in its synthetic-accessor plan.
    pub member_access_bridge: Option<krusty::fir::PropertyId>,
    /// The hoisted companion field whose outer class's `access$get<X>$cp` the carrier calls when
    /// the source did not declare a getter. A declared getter stays a call to that accessor.
    pub hoisted_companion_getter: Option<u32>,
    /// The hoisted companion field whose outer class's `access$set<X>$cp` the carrier calls when
    /// the source did not declare a setter. A declared setter stays a call to that accessor.
    pub hoisted_companion_setter: Option<u32>,
}

#[derive(Clone, Debug)]
pub(crate) struct ProtectedReferenceBridgeIntent {
    pub bridge_owner: TypeName,
    pub target_owner: TypeName,
    pub target_owner_is_interface: bool,
    pub getter: bool,
    pub setter: bool,
    /// The local-variable name of the setter's value parameter, as its declaration names it.
    pub setter_value_name: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProtectedReferenceBridgeMethod {
    pub owner: TypeName,
    pub name: String,
    pub descriptor: String,
    pub target_owner: TypeName,
    pub target_name: String,
    pub target_descriptor: String,
    pub target_owner_is_interface: bool,
    /// The local-variable names of the target's parameters.
    pub target_parameter_names: Vec<Option<String>>,
}

/// A field a property reference accesses directly.
#[derive(Clone, Debug)]
pub(crate) struct PropertyFieldAccess {
    pub owner: TypeName,
    pub name: String,
    /// The field's physical type.
    pub ty: Ty,
    pub is_static: bool,
}

/// Every property reference this file synthesized, by the reference class's internal name.
#[derive(Default)]
pub(crate) struct PropertyReferenceRealizations {
    by_reference: HashMap<TypeName, PropertyReferenceRealization>,
    /// Each class's `$$delegatedProperties`, for the delegated-property operands that read it.
    pub(crate) delegated_arrays: super::DelegatedPropertyArrays,
    /// The local delegated properties Kotlin metadata lists for each class and facade.
    pub(crate) local_delegated: super::local_delegated_properties::LocalDelegatedProperties,
    /// The operands found by `realize`, until `place_delegated_arrays` gives them their slots.
    pub(super) pending_delegated: Vec<super::delegated_arrays::DelegatedOperand>,
    /// The string operand that reflects each declared delegated property's getter, paired with
    /// the exact accessor declaration whose final JVM name and descriptor it must publish.
    delegated_getter_signatures: Vec<(ExprId, FunId)>,
    /// Reflected getter signatures of internal members with no accessor in this file, whose JVM
    /// names take the module suffix when internal members are renamed.
    module_suffixed_signatures: Vec<ExprId>,
}

impl PropertyReferenceRealizations {
    pub(super) fn record_delegated_getter_signature(&mut self, signature: ExprId, getter: FunId) {
        self.delegated_getter_signatures.push((signature, getter));
    }

    pub(super) fn record_module_suffixed_signature(&mut self, signature: ExprId) {
        self.module_suffixed_signatures.push(signature);
    }

    /// Give each recorded reflected signature's getter name the module suffix the internal getter
    /// itself takes (`getX$<module>()…`).
    pub(crate) fn suffix_reflected_signatures(&self, ir: &mut krusty::ir::IrFile, suffix: &str) {
        for &signature in &self.module_suffixed_signatures {
            let IrExpr::Const(IrConst::String(value)) = &mut ir.exprs[signature as usize] else {
                panic!("a reflected getter signature remains a string constant");
            };
            let (name, descriptor) = value
                .as_str()
                .and_then(|value| value.split_once('('))
                .expect("a reflected getter signature carries a descriptor");
            *value = format!("{name}{suffix}({descriptor}").into();
        }
    }

    /// Publish the physical getter signature after every declaration-naming pass has run. The
    /// lowering-generated reference retains the accessor's stable identity rather than trying to
    /// rediscover a value-class- or module-mangled method from its source spelling.
    pub(crate) fn finalize_delegated_getter_signatures(
        &self,
        ir: &mut krusty::ir::IrFile,
        override_results: &crate::override_results::OverrideResults,
    ) {
        for &(signature, getter_id) in &self.delegated_getter_signatures {
            let getter = &ir.functions[getter_id as usize];
            let physical_ret = override_results.physical_result(ir, getter_id);
            let physical = format!(
                "{}{}",
                getter.name,
                krusty::jvm::method_descriptors::ir_method_desc(&getter.params, &physical_ret)
            );
            let IrExpr::Const(IrConst::String(value)) = &mut ir.exprs[signature as usize] else {
                panic!("a delegated getter signature remains a string constant");
            };
            *value = physical.into();
        }
    }

    pub(crate) fn remap_delegated_owners(
        &mut self,
        names: &krusty::fx_hash::HashMap<TypeName, TypeName>,
    ) {
        self.delegated_arrays.remap_owners(names);
    }

    pub(crate) fn record(
        &mut self,
        reference: TypeName,
        realization: PropertyReferenceRealization,
    ) {
        let previous = self.by_reference.insert(reference, realization);
        debug_assert!(
            previous.is_none(),
            "a property reference class is minted once, so it has one realization",
        );
    }

    pub(crate) fn get_mut(
        &mut self,
        reference: TypeName,
    ) -> Option<&mut PropertyReferenceRealization> {
        self.by_reference.get_mut(&reference)
    }

    pub(crate) fn get(&self, reference: TypeName) -> Option<&PropertyReferenceRealization> {
        self.by_reference.get(&reference)
    }

    /// Every module accessor any reference selected. A reader borrowing `ir.classes` mutably uses
    /// this to read those functions' spellings up front, by identity rather than by name.
    pub(crate) fn accessor_functions(&self) -> impl Iterator<Item = FunId> + '_ {
        self.by_reference
            .values()
            .flat_map(|realization| [realization.getter_function, realization.setter_function])
            .flatten()
    }

    /// Freeze cross-package protected-reference bridges after value-class realization has fixed
    /// every target accessor name and descriptor. The intent was recorded at selection time; this
    /// step only chooses the JVM call shape and never searches for a declaration by spelling.
    pub(crate) fn finalize_protected_bridges(&mut self, ir: &mut krusty::ir::IrFile) {
        for class in &mut ir.classes {
            let Some(reference) = class.prop_ref.as_mut() else {
                continue;
            };
            let Some(realization) = self.by_reference.get_mut(&class.fq_name) else {
                continue;
            };
            let Some(intent) = realization.protected_bridge.take() else {
                continue;
            };
            let target_owner = reference
                .call_owner_internal
                .expect("a protected member reference has a selected call owner");
            debug_assert_eq!(target_owner, intent.target_owner);

            // Reflection and ordinary inherited calls name the subclass on which the reference was
            // written. A bridge body still calls the exact declaring owner recorded above.
            reference.owner_internal = Some(intent.bridge_owner);
            reference.call_owner_internal = Some(intent.bridge_owner);
            reference.owner_is_interface = false;

            if intent.getter {
                let target_name = reference.getter_name.clone();
                let target_descriptor = reference.getter_descriptor.clone().unwrap_or_else(|| {
                    let ret = realization.physical_getter_ret.unwrap_or(reference.prop_ty);
                    krusty::jvm::names::method_descriptor(&[], ret)
                });
                let bridge_name = format!("access${target_name}");
                let bridge_descriptor = prepend_receiver(&target_descriptor, intent.bridge_owner);
                let bridge = ProtectedReferenceBridgeMethod {
                    owner: intent.bridge_owner,
                    name: bridge_name.clone(),
                    descriptor: bridge_descriptor.clone(),
                    target_owner,
                    target_name: target_name.clone(),
                    target_descriptor: target_descriptor.clone(),
                    target_owner_is_interface: intent.target_owner_is_interface,
                    target_parameter_names: Vec::new(),
                };
                realization.protected_getter_bridge = Some(bridge);
                reference.getter_name = bridge_name;
                reference.getter_descriptor = Some(bridge_descriptor);
                realization.getter_bridge_owner = Some(intent.bridge_owner);
                realization.reflection_getter = Some((target_name, target_descriptor));
            }
            if intent.setter {
                let Some(target_name) = reference.setter_name.clone() else {
                    continue;
                };
                let target_descriptor = reference.setter_descriptor.clone().unwrap_or_else(|| {
                    let value = realization
                        .physical_setter_value
                        .unwrap_or(reference.prop_ty);
                    krusty::jvm::names::method_descriptor(&[value], Ty::Unit)
                });
                let bridge_name = format!("access${target_name}");
                let bridge_descriptor = prepend_receiver(&target_descriptor, intent.bridge_owner);
                let bridge = ProtectedReferenceBridgeMethod {
                    owner: intent.bridge_owner,
                    name: bridge_name.clone(),
                    descriptor: bridge_descriptor.clone(),
                    target_owner,
                    target_name,
                    target_descriptor,
                    target_owner_is_interface: intent.target_owner_is_interface,
                    target_parameter_names: vec![intent.setter_value_name.clone()],
                };
                realization.protected_setter_bridge = Some(bridge);
                reference.setter_name = Some(bridge_name);
                reference.setter_descriptor = Some(bridge_descriptor);
                realization.setter_bridge_owner = Some(intent.bridge_owner);
            }
        }
    }
}

fn prepend_receiver(descriptor: &str, receiver: TypeName) -> String {
    let parameters = descriptor
        .strip_prefix('(')
        .expect("a selected accessor has a method descriptor");
    format!("(L{};{parameters}", receiver.render())
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::fir::SourceFileId;
    use krusty::ir::{
        IrClass, IrExpr, IrFile, IrModuleProperty, IrModuleSource, IrSamWrapperClass,
        IrStaticPlacement,
    };
    use krusty::types::{type_name, Ty, Visibility};

    fn int_getter(owner: TypeName, name: &str) -> krusty::ir::IrFunction {
        krusty::ir::IrFunction {
            name: name.to_owned(),
            params: Vec::new(),
            ret: Ty::Int,
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner),
            param_checks: Vec::new(),
        }
    }

    fn string_const(ir: &IrFile, expr: ExprId) -> Option<&str> {
        match ir.expr(expr) {
            IrExpr::Const(IrConst::String(value)) => value.as_str(),
            _ => None,
        }
    }

    fn module_property_with_overrides(name: &str, overridden_types: &[Ty]) -> IrModuleProperty {
        IrModuleProperty {
            source: IrModuleSource {
                source: SourceFileId::from_raw(0),
                package: type_name("fixture"),
            },
            name: name.to_owned(),
            ty: Ty::Int,
            context_parameters: Vec::new(),
            extension_receiver: None,
            mutable: true,
            owner: Some(type_name("fixture/Impl")),
            owner_kind: Some(krusty::ir::IrClassifierKind::Class),
            companion_associated: false,
            companion_owner: None,
            visibility: Visibility::Public,
            setter_visibility: Visibility::Public,
            setter_parameter: None,
            annotations: Box::new([]),
            property_annotations: Box::new([]),
            getter_annotations: Box::new([]),
            setter_annotations: Box::new([]),
            flags: Default::default(),
            actualized_expect: false,
            placement: IrStaticPlacement::Package,
            compile_time_constant: None,
            overridden_types: overridden_types.into(),
            overridden_declarations: Box::new([]),
            type_parameters: Box::new([]),
            owner_type_parameters: Box::new([]),
        }
    }

    #[test]
    fn finalize_delegated_getter_signatures_boxes_scalar_override_results() {
        let mut ir = IrFile::default();
        let owner = type_name("fixture/Impl");
        let boxed_getter_id = ir.add_fun(int_getter(owner, "getDel"));
        let plain_getter_id = ir.add_fun(int_getter(owner, "getPlain"));

        let mut class = IrClass::synthetic(owner);
        class.methods = vec![boxed_getter_id, plain_getter_id];
        class.sam_wrapper = Some(IrSamWrapperClass {
            interface: type_name("fixture/Generic"),
            method: boxed_getter_id,
            boxes_primitive_result: true,
            suspend_arity: None,
            public_inline: false,
            function_adapter: false,
        });
        ir.add_class(class);

        let override_results = crate::override_results::box_scalar_override_results(
            &ir,
            &krusty::backend::CheckedBackendCallables::default(),
            &crate::property_realizations::PropertyRealizations::default(),
        )
        .expect("override results");

        let boxed_sig = ir.add_expr(IrExpr::Const(IrConst::String("stale".into())));
        let plain_sig = ir.add_expr(IrExpr::Const(IrConst::String("stale".into())));
        let mut realizations = PropertyReferenceRealizations::default();
        realizations.record_delegated_getter_signature(boxed_sig, boxed_getter_id);
        realizations.record_delegated_getter_signature(plain_sig, plain_getter_id);
        realizations.finalize_delegated_getter_signatures(&mut ir, &override_results);

        assert_eq!(
            string_const(&ir, boxed_sig),
            Some("getDel()Ljava/lang/Integer;")
        );
        assert_eq!(string_const(&ir, plain_sig), Some("getPlain()I"));
    }

    #[test]
    fn single_pass_module_property_boxes_override_getter_descriptor_and_in_place_signature() {
        let mut ir = IrFile::default();
        let callables = krusty::backend::CheckedBackendCallables::default();
        let boxed_prop = krusty::fir::PropertyId::from_raw(1);
        let plain_prop = krusty::fir::PropertyId::from_raw(2);
        let erased_slot = Ty::ty_param("T", Ty::obj("java/lang/Object"));
        ir.referenced_module_properties.insert(
            boxed_prop,
            module_property_with_overrides("del", &[erased_slot]),
        );
        ir.referenced_module_properties
            .insert(plain_prop, module_property_with_overrides("plain", &[]));

        let boxed_ret =
            crate::override_results::boxed_property_override_result(&ir, &callables, boxed_prop)
                .expect("boxed override lookup")
                .map(Ty::nullable);
        let plain_ret =
            crate::override_results::boxed_property_override_result(&ir, &callables, plain_prop)
                .expect("plain override lookup")
                .map(Ty::nullable);
        assert_eq!(boxed_ret, Some(Ty::nullable(Ty::Int)));
        assert_eq!(plain_ret, None);

        let file_classes = crate::file_facades::FileClasses {
            containers: vec![crate::file_facades::FacadeClass::in_source_package(
                "FixtureKt".to_owned(),
            )]
            .into(),
        };
        let (boxed_ref, boxed_realization) = super::super::module_property(
            &ir.referenced_module_properties[&boxed_prop],
            &file_classes,
            boxed_prop,
            true,
            Default::default(),
            ("getDel", Some("setDel")),
            super::super::ModulePropertySite {
                caller: None,
                dispatch: None,
                object_static: Default::default(),
                boxed_getter_return: boxed_ret,
            },
        )
        .expect("boxed module_property");
        assert_eq!(
            boxed_ref.getter_descriptor.as_deref(),
            Some("()Ljava/lang/Integer;")
        );
        assert_eq!(boxed_ref.setter_descriptor, None);
        assert_eq!(
            boxed_realization.physical_getter_ret,
            Some(Ty::nullable(Ty::Int))
        );

        let (plain_ref, plain_realization) = super::super::module_property(
            &ir.referenced_module_properties[&plain_prop],
            &file_classes,
            plain_prop,
            true,
            Default::default(),
            ("getPlain", Some("setPlain")),
            super::super::ModulePropertySite {
                caller: None,
                dispatch: None,
                object_static: Default::default(),
                boxed_getter_return: plain_ret,
            },
        )
        .expect("plain module_property");
        assert_eq!(plain_ref.getter_descriptor, None);
        assert_eq!(plain_realization.physical_getter_ret, None);

        let facades = &file_classes.containers[..];
        let receiver = ir.add_expr(IrExpr::Const(IrConst::Null));
        let boxed_decl = ir.referenced_module_properties[&boxed_prop].clone();
        let plain_decl = ir.referenced_module_properties[&plain_prop].clone();
        let (_, _, boxed_sig) = super::super::synthesize_delegated(
            &mut ir,
            facades,
            boxed_prop,
            &boxed_decl,
            boxed_ref,
            true,
            super::super::DelegateSite::InPlace {
                bound: Some(receiver),
            },
        )
        .expect("boxed in-place delegate");
        let (_, _, plain_sig) = super::super::synthesize_delegated(
            &mut ir,
            facades,
            plain_prop,
            &plain_decl,
            plain_ref,
            true,
            super::super::DelegateSite::InPlace {
                bound: Some(receiver),
            },
        )
        .expect("plain in-place delegate");
        assert_eq!(
            string_const(&ir, boxed_sig),
            Some("getDel()Ljava/lang/Integer;")
        );
        assert_eq!(string_const(&ir, plain_sig), Some("getPlain()I"));
    }
}
