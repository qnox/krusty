//! Emitting one already-selected realization of a property read, and the field store that mirrors it.
//!
//! WHICH realization a property read takes is decided elsewhere, from the owner's own class file or
//! from the convention kotlinc follows for a class this compilation is still emitting. What is left
//! is physical: push the receiver the realization wants, load the field or call the accessor, and
//! bridge the physical result to the property's Kotlin type. Keeping it apart is what lets the
//! selection be read without the emission underneath it.

use super::null_assertions::PropertyReadRealization;
use super::*;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum PropertyReceiverUse {
    Read,
    Write,
    /// A read through the static proxy the companion's outer class declares for a protected
    /// `@JvmStatic` accessor: a call, whose receiver kotlinc keeps as a statement.
    ProxyRead,
}

/// Exact field selected for a property declared in this compilation.
///
/// A capture spliced ahead of a source property can share its IR spelling (`x` beside the capture
/// the JVM names `$x`). The property records its own backing-field index; a declaration with no
/// backing field is reached through its accessor. External fallback access has no local declaration
/// identity and retains the classfile-name lookup used at that boundary.
pub(super) fn declared_property_field<'a>(
    class: &'a krusty::ir::IrClass,
    declared: Option<&krusty::ir::IrProperty>,
    name: &str,
) -> Option<(usize, &'a krusty::ir::IrField)> {
    match declared {
        Some(property) => property.backing_field.and_then(|index| {
            class
                .fields
                .get(index as usize)
                .map(|field| (index as usize, field))
        }),
        None => class
            .fields
            .iter()
            .enumerate()
            .find(|(_, field)| field.name == name),
    }
}

/// The class a property access is looked up on and the class whose member physically serves it.
/// They differ for a companion property stored on its outer class.
#[derive(Clone, Copy)]
pub(super) struct PropertyOwners {
    pub(super) lookup: TypeName,
    pub(super) access: TypeName,
}

/// How `emit_static_field_receiver` handles the source receiver of a property read or write
/// realized as a direct static field (`PropertyAccess::Field { is_static: true, .. }`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StaticFieldReceiverRule {
    /// Direct backing-field read (`private` property, `@JvmField`, companion property, or external
    /// static field): the receiver is a pure qualifier and is never evaluated.
    DropQualifier,
    /// Direct backing-field write (`private` property, `private set` write, deferred `val` init
    /// write, `@JvmField` write, companion property write, or external static field write): drop
    /// pure locals and in-class singleton qualifiers; evaluate and discard any other receiver.
    DirectFieldWrite,
    /// Inlined `@JvmStatic` property accessor on a named object: drop pure locals and in-class
    /// singleton qualifiers; evaluate and discard effectful receivers.
    InlinedStaticAccessor,
    /// Inlined non-private default instance getter or setter on a non-companion named object:
    /// emit and discard any non-local receiver (including `O.INSTANCE` inside `<clinit>` /
    /// `@JvmStatic` / inline lambdas, and effectful receivers).
    InlinedInstanceAccessor,
}

impl Emitter<'_> {
    fn singleton_owner_matches(&self, classifier: TypeName, access_owner: TypeName) -> bool {
        singleton_instance_load::published_singleton(
            self.ir,
            classifier,
            crate::singleton_storage::of(self.classifiers, classifier),
        )
        .is_some_and(|published| {
            let (loaded_owner, _) = singleton_instance_load::loaded_instance(
                self.self_companion,
                classifier,
                published,
            );
            loaded_owner == access_owner
        })
    }

    /// Whether `receiver` loads `access_owner`'s own published singleton instance (either through
    /// `<clinit>`/`@JvmStatic`'s unbound singleton receiver value or through a singleton/static
    /// expression).
    fn reads_published_singleton_of(
        &self,
        receiver: krusty::ir::ExprId,
        access_owner: TypeName,
    ) -> bool {
        match self.ir.expr(receiver) {
            IrExpr::GetValue(value) => self
                .singleton_receiver_value(*value)
                .is_some_and(|classifier| self.singleton_owner_matches(classifier, access_owner)),
            IrExpr::SingletonValue { classifier } => {
                self.singleton_owner_matches(*classifier, access_owner)
            }
            IrExpr::ExternalStaticField { owner, .. } => *owner == access_owner,
            IrExpr::ExternalStaticInstance { owner, ty, .. } => {
                *owner == access_owner
                    || self
                        .self_companion
                        .is_some_and(|companion| companion == *ty && companion == access_owner)
            }
            IrExpr::StaticInstance { owner, ty, .. } => {
                self.ir
                    .classes
                    .get(*owner as usize)
                    .is_some_and(|class| class.fq_name == access_owner)
                    || self.ir.classes.get(*ty as usize).is_some_and(|class| {
                        self.self_companion.is_some_and(|companion| {
                            companion == class.fq_name && companion == access_owner
                        })
                    })
            }
            _ => false,
        }
    }

    /// Select the kotlinc receiver-evaluation rule for a property operation realized as a direct
    /// static field (`PropertyAccess::Field { is_static: true, .. }`).
    pub(super) fn static_field_receiver_rule(
        &self,
        operation: &PropertyOperation<'_>,
        write: bool,
    ) -> StaticFieldReceiverRule {
        let local_target = match self.property_realizations.get(operation.expression) {
            Some(crate::property_realizations::PropertyRealization::Local(property_id)) => {
                let layout = self
                    .ir
                    .property_layout_at(operation.expression, *property_id)
                    .expect("a realized property retains its checked specialization");
                match layout.as_ref() {
                    Some(krusty::ir::IrLocalPropertyLayout::Member {
                        class, property, ..
                    }) => {
                        let class_decl = &self.ir.classes[*class as usize];
                        Some((class_decl, class_decl.properties.get(*property as usize)))
                    }
                    _ => None,
                }
            }
            Some(crate::property_realizations::PropertyRealization::Physical(_)) => None,
            None => self
                .ir
                .classes
                .iter()
                .find(|class| class.fq_name == operation.owner)
                .map(|class| {
                    let declared = class
                        .properties
                        .iter()
                        .find(|property| property.name == operation.name);
                    (class, declared)
                }),
        };
        let fallback = if write {
            StaticFieldReceiverRule::DirectFieldWrite
        } else {
            StaticFieldReceiverRule::DropQualifier
        };
        let Some((class_decl, declared)) = local_target else {
            return fallback;
        };
        if class_decl.is_companion {
            return fallback;
        }
        let Some(declared) = declared else {
            return fallback;
        };
        if is_jvm_field(class_decl, &declared.name) {
            return fallback;
        }
        let side = if write {
            PropertyAccessorSide::Setter
        } else {
            PropertyAccessorSide::Getter
        };
        if jvm_static_members::singleton_static_accessor(class_decl, declared, side) {
            return StaticFieldReceiverRule::InlinedStaticAccessor;
        }
        if !declared.is_private
            && (!write || (declared.is_var && !declared.has_private_default_setter()))
        {
            return StaticFieldReceiverRule::InlinedInstanceAccessor;
        }
        fallback
    }

    /// Emit and discard (or elide) the source receiver of a property operation realized as a direct
    /// static field (`getstatic` / `putstatic`) according to `rule`.
    pub(super) fn emit_static_field_receiver(
        &mut self,
        receiver: krusty::ir::ExprId,
        access_owner: TypeName,
        rule: StaticFieldReceiverRule,
        code: &mut CodeBuilder,
    ) {
        match rule {
            StaticFieldReceiverRule::DropQualifier => {}
            StaticFieldReceiverRule::DirectFieldWrite
            | StaticFieldReceiverRule::InlinedStaticAccessor => {
                let inside_owner = matches!(
                    self.static_owner,
                    Some(crate::private_static_access::StaticOwner::Class(owner))
                        if owner == access_owner
                );
                if self.operand_runs_no_code(receiver)
                    || (inside_owner && self.reads_published_singleton_of(receiver, access_owner))
                {
                    // kotlinc pushes and pops the object receiver of a private-setter store, and
                    // its pop propagation leaves a `nop` where they stood.
                    if matches!(rule, StaticFieldReceiverRule::DirectFieldWrite) {
                        code.nop();
                    }
                    return;
                }
                self.emit_value(receiver, code);
                code.pop();
            }
            StaticFieldReceiverRule::InlinedInstanceAccessor => {
                if !self.operand_runs_no_code(receiver) {
                    self.emit_value(receiver, code);
                    code.pop();
                }
            }
        }
    }

    /// Emit the source receiver according to an already-selected property realization. Instance
    /// accessors/fields consume it; an ordinary static realization still evaluates and drops an
    /// effectful receiver. A companion `@JvmField` has distinct read/write rules at its call sites:
    /// reads treat the receiver as a qualifier, while writes evaluate and pop it before `putstatic`.
    pub(super) fn emit_property_receiver(
        &mut self,
        receiver: krusty::ir::ExprId,
        PropertyOwners {
            lookup: lookup_owner,
            access: access_owner,
        }: PropertyOwners,
        takes_receiver: bool,
        expected: &Ty,
        use_: PropertyReceiverUse,
        code: &mut CodeBuilder,
    ) {
        if takes_receiver {
            self.emit_value(receiver, code);
            let receiver_ty = self.value_ty(receiver);
            let enum_entry_receiver = receiver_ty
                .non_null()
                .obj_internal()
                .and_then(|name| self.ir.class_id_by_name(name))
                .is_some_and(|class| self.ir.classes[class as usize].is_enum_entry);
            let bound_slot = expected
                .non_null()
                .obj_internal()
                .and_then(|owner| self.bound_receiver_slot(receiver, owner));
            match bound_slot {
                Some(slot) => self.coerce_reference_on_stack(receiver_ty, slot, code),
                None if enum_entry_receiver => {
                    self.coerce_reference_on_stack(receiver_ty, *expected, code)
                }
                None => self.narrow_on_stack(receiver_ty, *expected, code),
            }
            return;
        }
        // A companion property is looked up on the companion but physically stored on its outer
        // class. A read drops that lookup coordinate. A write preserves a receiver that runs code
        // (for example `Outer.Companion` or `self()`), then discards its value before the
        // receiverless outer-field bridge; an implicit `this` runs no code and remains omitted.
        if lookup_owner != access_owner {
            if use_ == PropertyReceiverUse::ProxyRead {
                self.emit_companion_property_receiver(receiver, access_owner, code);
                return;
            }
            if use_ == PropertyReceiverUse::Write
                && !krusty::ir::expr_runs_no_code(self.ir, receiver)
            {
                self.emit_value(receiver, code);
                code.pop();
            }
            return;
        }
        // A receiverless realization does not make the receiver expression disappear. Elide only
        // an expression that runs no code, or a singleton/static read of the very owner whose
        // static access initializes it anyway; every other receiver is evaluated and popped.
        let initializes_owner = self.reads_published_singleton_of(receiver, access_owner);
        // Inside the owner the instance is already published, so naming it is not initializing it.
        let inside_owner = matches!(
            self.static_owner,
            Some(crate::private_static_access::StaticOwner::Class(owner)) if owner == access_owner
        );
        if !self.operand_runs_no_code(receiver) && (!initializes_owner || inside_owner) {
            self.emit_value(receiver, code);
            code.pop();
        }
    }

    /// Select the property-read realization available from declarations emitted by this compilation.
    /// `None` deliberately means the external bytecode-provider path must decide.
    fn selected_local_property_read_access(
        &self,
        owner: TypeName,
        name: &str,
        receiver: Option<TypeName>,
    ) -> Option<krusty::jvm::inline::PropertyAccess> {
        self.declared_property_read_access(owner, name, None, None, false, receiver)
    }

    /// Is this exact physical field a `lateinit` backing field of a declaration THIS compilation is
    /// emitting? Hoisted companion storage lives in `IrFile::statics`, not in the companion's
    /// compacted field table. Both inventories therefore participate at this JVM boundary, keyed by
    /// the complete classfile field identity rather than source spelling. Read emission and
    /// [`Self::emits_control_flow`] must answer this one question the same way — a disagreement is a
    /// `VerifyError` at link time.
    fn is_lateinit_field(&self, owner: TypeName, name: &str, descriptor: &str) -> bool {
        let instance = self
            .ir
            .classes
            .iter()
            .find(|class| class.fq_name == owner)
            .is_some_and(|class| {
                class.fields.iter().enumerate().any(|(index, field)| {
                    field.is_lateinit()
                        && instance_field_jvm_name(self.ir, self.run, class, index) == name
                        && type_descriptor(jvm_value_ty(&field.ty)) == descriptor
                })
            });
        instance
            || self.ir.statics.iter().enumerate().any(|(index, field)| {
                field.is_lateinit
                    && field.owner == Some(owner)
                    && self.ir.static_field_jvm_name(index as u32) == name
                    && type_descriptor(jvm_declared_ty(&field.ty)) == descriptor
            })
    }

    /// Whether this property read emits the uninitialized guard inline. A direct field load does.
    /// So does a synthetic `access$get<X>$p` bridge: that bridge is a raw field load, not a getter
    /// body, so the guard is not hiding inside an accessor. A real getter still owns its own guard.
    pub(super) fn lateinit_read_guards_inline(
        &self,
        operation: krusty::ir::ExprId,
        owner: TypeName,
        name: &str,
    ) -> bool {
        use krusty::jvm::inline::PropertyAccess;
        let receiver = self.ir.member_dispatch.classes.get(&operation).copied();
        let Some(access) = self.selected_local_property_read_access(owner, name, receiver) else {
            return false;
        };
        match access {
            PropertyAccess::Field {
                owner,
                name,
                descriptor,
                ..
            } => self.is_lateinit_field(owner, &name, &descriptor),
            PropertyAccess::AccessBridge {
                inline_uninitialized_guard,
                ..
            } => inline_uninitialized_guard.is_some(),
            PropertyAccess::Accessor { .. } => false,
        }
    }

    pub(super) fn select_property_read_access(
        &self,
        operation: &PropertyOperation<'_>,
    ) -> krusty::jvm::inline::PropertyAccess {
        use krusty::jvm::inline::PropertyAccess;
        let receiver_class = self
            .ir
            .member_dispatch
            .classes
            .get(&operation.expression)
            .copied();
        let selected = self
            .ir
            .property_selected_accessors
            .get(&operation.expression);
        let stamped = self
            .ir
            .property_accessor_jvm_realizations
            .get(&operation.expression);
        let physical = stamped
            .map(|(_, physical)| physical)
            .or_else(|| selected.map(|(_, physical)| physical))
            .or_else(|| {
                self.ir
                    .property_declaration_types
                    .get(&operation.expression)
            });
        if let Some(realization) = self.property_realizations.get(operation.expression) {
            let selected_accessor = selected.map(|(name, _)| name.as_str());
            if let Some(mut access) =
                self.realized_property_read_access(operation, realization, selected_accessor)
            {
                self.retarget_explicit_backing_read(operation, &mut access);
                return access;
            }
        }
        if let Some(access) = self
            .ir
            .property_external_accessors
            .get(&operation.expression)
            .and_then(|accessor| self.bodies.external_property_access(*accessor))
        {
            return access;
        }
        if let Some(mut access) = self.declared_property_read_access(
            operation.owner,
            operation.name,
            operation
                .declaration
                .map(|declaration| declaration as usize),
            selected.map(|(name, _)| name.as_str()),
            operation.interface,
            receiver_class,
        ) {
            self.retarget_explicit_backing_read(operation, &mut access);
            return access;
        }
        if let Some(access) = self
            .bodies
            .property_read_access(operation.owner, operation.name)
        {
            return access;
        }
        PropertyAccess::Accessor {
            is_private: false,
            owner: operation.owner,
            name: stamped
                .map(|(name, _)| name.clone())
                .or_else(|| selected.map(|(name, _)| name.clone()))
                .unwrap_or_else(|| krusty::names::property_getter_name(operation.name)),
            descriptor: method_descriptor(
                &[],
                ir_ty_to_jvm(&crate::annotation_kclass::annotation_member_read_type(
                    self.classifiers,
                    operation.owner,
                    stored_value_ty(*physical.unwrap_or(operation.ty)),
                )),
            ),
            is_static: false,
            is_interface: operation.interface
                || self.bodies.owner_is_interface_name(operation.owner),
            static_receiver: None,
        }
    }

    /// Emit one already-chosen realization of a property read: push the receiver (or drop it, when the
    /// realization takes none), perform the field load or accessor call, and bridge the physical result to
    /// the property read's Kotlin type.
    pub(super) fn emit_realized_property_read(
        &mut self,
        operation: &PropertyOperation<'_>,
        access: krusty::jvm::inline::PropertyAccess,
        code: &mut CodeBuilder,
    ) {
        use krusty::jvm::inline::PropertyAccess;
        let access =
            access_bridges::protected_property_access(self.run, operation.expression, access);
        let (access, retarget_result_narrow) =
            self.planned_overridden_read_realization(operation, access);
        let Some(access) = self.checked_dispatched_accessor(operation.expression, access) else {
            return;
        };
        let (access, library_proxy) = self.library_companion_proxy_access(access);
        let receiver = operation.receiver;
        let ty = operation.ty;
        let exact_field = matches!(&access, PropertyAccess::Field { .. });
        let reads_static_field = matches!(
            &access,
            PropertyAccess::Field {
                is_static: true,
                ..
            }
        );
        let access_owner = match &access {
            PropertyAccess::Field { owner, .. }
            | PropertyAccess::Accessor { owner, .. }
            | PropertyAccess::AccessBridge { owner, .. } => *owner,
        };
        let takes_receiver = accessor_takes_receiver(&access);
        let receiver_ty = accessor_receiver_ty(&access, access_owner);
        let proxy_read = library_proxy
            || matches!(
                &access,
                PropertyAccess::Accessor {
                    is_static: true,
                    ..
                }
            ) && self.ir.classes.iter().any(|class| {
                class.fq_name == access_owner && class.companion_class == Some(operation.owner)
            });
        if exact_field {
            self.mark_expression_start(operation.expression, code);
        }
        if let Some(receiver) = receiver {
            if reads_static_field {
                let rule = self.static_field_receiver_rule(operation, false);
                self.emit_static_field_receiver(receiver, access_owner, rule, code);
            } else {
                self.emit_property_receiver(
                    receiver,
                    PropertyOwners {
                        lookup: operation.owner,
                        access: access_owner,
                    },
                    takes_receiver,
                    &receiver_ty,
                    if proxy_read {
                        PropertyReceiverUse::ProxyRead
                    } else {
                        PropertyReceiverUse::Read
                    },
                    code,
                );
            }
        } else if takes_receiver {
            self.run.set_emit_error(format!(
                "receiver-less property realization requires an instance receiver: {}",
                access_owner.render()
            ));
            return;
        }
        let physical = match access {
            PropertyAccess::Field {
                owner,
                name,
                descriptor,
                is_static,
            } => {
                let slot = krusty::jvm::physical_type::field_slot(&descriptor);
                let lateinit = self.is_lateinit_field(owner, &name, &descriptor);
                let exported = (!is_static)
                    .then(|| self.exporting_instance_field_method(operation.expression, false))
                    .flatten();
                let owner = owner.render();
                if let Some(method) = exported {
                    code.invokestatic(method, 1, slot.words());
                } else {
                    self.record_property_read_realization(
                        operation.expression,
                        PropertyReadRealization::Named(name.clone()),
                    );
                    let fref = self.cw.fieldref(&owner, &name, &descriptor);
                    if is_static {
                        code.getstatic(fref, slot.words());
                    } else {
                        code.getfield(fref, slot.words());
                    }
                }
                // A `lateinit var` read throws while the field is still null, wherever it is read from.
                if lateinit {
                    self.emit_lateinit_use_guard(&name, &descriptor, code);
                }
                (slot.ty, slot.reference)
            }
            PropertyAccess::Accessor {
                owner,
                name,
                descriptor,
                is_static,
                is_interface,
                static_receiver: _,
                is_private,
            } => {
                let owner = owner.render();
                // A `void` accessor (a `Unit` property) leaves NOTHING on the stack. The descriptor's
                // own slot width is the authority: `V` is zero words, and a class descriptor is one
                // reference word even when its classifier is an unsigned scalar.
                let slot = krusty::jvm::physical_type::method_return_slot(&descriptor);
                let words = slot.words();
                let m = if is_interface {
                    self.cw.interface_methodref(&owner, &name, &descriptor)
                } else {
                    self.cw.methodref(&owner, &name, &descriptor)
                };
                // A read through an ACCESSOR is a dispatch, so the read's own line returns here,
                // after the receiver chain has marked its. A read realized as a FIELD is not one,
                // and deliberately marks nothing — the receiver's line stays in effect through the
                // `getfield`, exactly as kotlinc records it.
                self.mark_dispatch_line(operation.expression, code);
                if is_static {
                    let arguments = krusty::jvm::names::parse_method_descriptor(&descriptor)
                        .expect("a planned property accessor has a valid JVM descriptor")
                        .0
                        .iter()
                        .map(|parameter| krusty::jvm::physical_type::field_slot(parameter).words())
                        .sum();
                    code.invokestatic(m, arguments, words);
                } else {
                    AccessorInvoke::of(false, is_private, is_interface).emit(code, m, 0, words);
                }
                let (slot_ty, reference) = if let Some(narrow) = retarget_result_narrow {
                    let internal = krusty::jvm::names::instanceof_internal_name(narrow);
                    let class = self.cw.class_ref(&internal);
                    code.checkcast(class);
                    (narrow, true)
                } else {
                    (slot.ty, slot.reference)
                };
                if words == 0 {
                    return;
                }
                (slot_ty, reference)
            }
            PropertyAccess::AccessBridge {
                owner,
                name,
                descriptor,
                inline_uninitialized_guard,
                ..
            } => {
                // The bridge's arguments are already on the stack: the receiver when it takes one,
                // and nothing when the field is a named object's static.
                let owner = owner.render();
                let slot = krusty::jvm::physical_type::method_return_slot(&descriptor);
                let words = slot.words();
                let (parameters, _) = krusty::jvm::names::parse_method_descriptor(&descriptor)
                    .expect("a planned property access bridge has a valid JVM descriptor");
                let arguments = parameters
                    .iter()
                    .map(|parameter| krusty::jvm::physical_type::field_slot(parameter).words())
                    .sum();
                let m = self.cw.methodref(&owner, &name, &descriptor);
                self.mark_dispatch_line(operation.expression, code);
                code.invokestatic(m, arguments, words);
                self.record_property_read_realization(
                    operation.expression,
                    PropertyReadRealization::Named(format!("{name}(...)")),
                );
                if words == 0 {
                    return;
                }
                // `access$get<X>$p` is a raw field load. A `lateinit` getter is not synthesized for
                // a private property, so the uninitialized guard has to sit at this read, the same
                // place a direct field load puts it.
                if let Some(property) = inline_uninitialized_guard {
                    self.emit_lateinit_use_guard(
                        &property,
                        super::field_read::returned_descriptor(&descriptor),
                        code,
                    );
                }
                (slot.ty, slot.reference)
            }
        };
        // The realization's result is the PHYSICAL one — erased to `Object` for a type parameter, a bare
        // primitive for an `Int` property. The node's `ty` is the logical Kotlin type the read has at this
        // site (`Int?` in a safe-call chain). `reference_slot` is the descriptor category, so a class
        // descriptor is not boxed again just because its classifier is also a semantic scalar.
        let (physical, reference_slot) = physical;
        // An annotation member declared `KClass` is returned as `java.lang.Class`. The Kotlin
        // value is the rebuilt `KClass` (`Int::class` equals `Integer::class`).
        let physical = if reference_slot {
            crate::annotation_kclass::adapt_read_kclass(self.cw, code, *ty, physical)
        } else {
            physical
        };
        let logical = ir_ty_to_jvm(&stored_value_ty(*ty));
        let value_class = self.is_value_class_ty(ty) || self.is_value_class_ty(&logical);
        if !value_class && !reference_slot && logical.is_reference() && !logical.is_jvm_scalar() {
            box_prim_free(self.cw, code, semantic_scalar_adapter(*ty, physical));
        } else if !value_class && reference_slot && logical.is_jvm_scalar() {
            // `ty` is the substituted semantic result and `logical` its JVM carrier. Choosing the
            // adapter from `logical` alone turns `UInt` into `Integer`; retain the semantic type until
            // after the `Object` boundary has been bridged.
            unbox_prim_from(
                self.cw,
                code,
                physical,
                semantic_scalar_adapter(*ty, logical),
            );
        } else if exact_field
            && physical.is_reference()
            && logical.is_reference()
            && !krusty::jvm::names::same_type_descriptor(physical, logical)
            && !value_class
        {
            // A generic Java field's descriptor erases to its formal bound (`CharSequence` for
            // `T : CharSequence`), while this applied read may be `String`. Preserve the selected
            // field descriptor for `getfield`, then narrow its result to the logical binding.
            let internal = krusty::jvm::names::instanceof_internal_name(logical);
            if internal != "java/lang/Object" {
                let class = self.cw.class_ref(&internal);
                code.checkcast(class);
            }
        } else if !value_class && !self.erased_results.contains(&operation.expression) {
            // A value class has no runtime type of its own — its values ARE the erased underlying — so
            // narrowing to one would `checkcast` to a class the value is not an instance of.
            self.narrow_on_stack(physical, *ty, code);
        }
    }

    /// A compiled companion's protected `@JvmStatic` accessor, read through the outer class's
    /// static proxy as kotlinc does; `true` when `access` was retargeted.
    fn library_companion_proxy_access(
        &self,
        access: krusty::jvm::inline::PropertyAccess,
    ) -> (krusty::jvm::inline::PropertyAccess, bool) {
        use krusty::jvm::inline::PropertyAccess;
        let PropertyAccess::Accessor {
            owner,
            name,
            descriptor,
            is_static: false,
            is_interface: false,
            static_receiver: None,
            is_private: false,
        } = &access
        else {
            return (access, false);
        };
        let Some(outer) = self.bodies.companion_static_proxy(*owner, name, descriptor) else {
            return (access, false);
        };
        (
            PropertyAccess::Accessor {
                is_private: false,
                owner: outer,
                name: name.clone(),
                descriptor: descriptor.clone(),
                is_static: true,
                is_interface: false,
                static_receiver: None,
            },
            true,
        )
    }

    /// Apply the exact inherited-call plan selected before emission. A field read or access bridge
    /// is not an ordinary virtual call and deliberately ignores the plan.
    fn planned_overridden_read_realization(
        &self,
        operation: &PropertyOperation<'_>,
        access: krusty::jvm::inline::PropertyAccess,
    ) -> (krusty::jvm::inline::PropertyAccess, Option<Ty>) {
        use krusty::jvm::inline::PropertyAccess;
        let Some(realization) = self
            .ir
            .jvm_overridden_call_realizations
            .get(&operation.expression)
        else {
            return (access, None);
        };
        match access {
            PropertyAccess::Accessor {
                owner,
                descriptor,
                is_static: false,
                is_interface,
                static_receiver: None,
                ..
            } => {
                let declared_ret = ty_from_descriptor_ret(&descriptor);
                let widened_ret = ty_from_descriptor_ret(&realization.descriptor);
                let scalar_logical = ir_ty_to_jvm(&stored_value_ty(*operation.ty)).is_jvm_scalar();
                // A boxed getter (`getSize()Integer`) realized through a scalar slot
                // (`Collection.size()I`) reads the scalar itself: there is nothing to narrow.
                let narrow = (declared_ret != widened_ret
                    && declared_ret.is_reference()
                    && widened_ret.is_reference()
                    && !scalar_logical
                    && !self.erased_results.contains(&operation.expression))
                .then_some(declared_ret);
                (
                    PropertyAccess::Accessor {
                        is_private: false,
                        owner,
                        name: realization.physical_name.clone(),
                        descriptor: realization.descriptor.clone(),
                        is_static: false,
                        is_interface,
                        static_receiver: None,
                    },
                    narrow,
                )
            }
            access => (access, None),
        }
    }

    pub(super) fn planned_overridden_write_realization(
        &self,
        operation: &PropertyOperation<'_>,
        access: krusty::jvm::inline::PropertyAccess,
    ) -> krusty::jvm::inline::PropertyAccess {
        use krusty::jvm::inline::PropertyAccess;
        let Some(realization) = self
            .ir
            .jvm_overridden_call_realizations
            .get(&operation.expression)
        else {
            return access;
        };
        match access {
            PropertyAccess::Accessor {
                owner,
                is_static: false,
                is_interface,
                static_receiver: None,
                is_private: false,
                ..
            } => PropertyAccess::Accessor {
                is_private: false,
                owner,
                name: realization.physical_name.clone(),
                descriptor: realization.descriptor.clone(),
                is_static: false,
                is_interface,
                static_receiver: None,
            },
            access => access,
        }
    }

    /// An instance accessor call names the class its dispatch receiver statically has, as any
    /// virtual call does (`Leaf.getBase`, not `Base.getBase`). An instance field access does too:
    /// kotlinc reaches an inherited field (`@JvmField`, a Java field) through its fake override in
    /// the receiver's class (`Leaf.count`). A backing field read directly is only ever selected
    /// through its declaring class's own receiver, so that rule leaves it on the declaring class.
    pub(super) fn dispatched_accessor(
        &self,
        operation: krusty::ir::ExprId,
        access: krusty::jvm::inline::PropertyAccess,
    ) -> Result<krusty::jvm::inline::PropertyAccess, crate::member_dispatch::MissingClassifier>
    {
        use krusty::jvm::inline::PropertyAccess;
        match access {
            // A private accessor is non-virtual: its declaring class is the only owner it has.
            PropertyAccess::Accessor {
                is_private: true, ..
            } => Ok(access),
            PropertyAccess::Accessor {
                owner,
                name,
                descriptor,
                is_static: false,
                is_interface,
                static_receiver,
                is_private: false,
            } => {
                let (owner, is_interface) = crate::member_dispatch::call_owner(
                    self.dispatch_classifiers.as_ref(),
                    owner,
                    is_interface,
                    self.ir.member_dispatch.classes.get(&operation).copied(),
                )?;
                Ok(PropertyAccess::Accessor {
                    is_private: false,
                    owner,
                    name,
                    descriptor,
                    is_static: false,
                    is_interface,
                    static_receiver,
                })
            }
            PropertyAccess::Field {
                owner,
                name,
                descriptor,
                is_static: false,
            } => {
                let (owner, _) = crate::member_dispatch::call_owner(
                    self.dispatch_classifiers.as_ref(),
                    owner,
                    false,
                    self.ir.member_dispatch.classes.get(&operation).copied(),
                )?;
                Ok(PropertyAccess::Field {
                    owner,
                    name,
                    descriptor,
                    is_static: false,
                })
            }
            access => Ok(access),
        }
    }

    fn exporting_instance_field_accessor_shape(
        &self,
        operation: krusty::ir::ExprId,
        write: bool,
    ) -> Option<(
        crate::private_static_access::StaticOwner,
        static_accessors::FieldAccessorShape,
    )> {
        if !self.export_private_calls {
            return None;
        }
        let crate::property_realizations::PropertyRealization::Local(property) =
            self.property_realizations.get(operation)?
        else {
            return None;
        };
        let layout = self
            .ir
            .property_layout_at(operation, *property)
            .expect("a realized property retains its checked specialization")?;
        let krusty::ir::IrLocalPropertyLayout::Member {
            class,
            backing_field: Some(field),
            ..
        } = &layout
        else {
            return None;
        };
        let planned = self.run.static_accessor_plan.borrow();
        if static_storage(self.ir, self.ir.classes.get(*class as usize)?) {
            return None;
        }
        static_accessors::cross_class_backing_field_accessor_shape(
            self.ir,
            self.run,
            &planned,
            None,
            static_accessors::BackingFieldAccess {
                class: *class,
                field: *field,
                write,
            },
        )
    }

    pub(super) fn has_exporting_instance_field_method(
        &self,
        operation: krusty::ir::ExprId,
        write: bool,
    ) -> bool {
        self.exporting_instance_field_accessor_shape(operation, write)
            .is_some()
    }

    /// `access$get<X>$p` / `access$set<X>$p` for the exact local property this inline template
    /// must not name. The checked operation identity reaches its declaration layout directly;
    /// emitted owner and field spellings remain classfile output facts, never lookup keys.
    pub(super) fn exporting_instance_field_method(
        &mut self,
        operation: krusty::ir::ExprId,
        write: bool,
    ) -> Option<u16> {
        let (owner, shape) = self.exporting_instance_field_accessor_shape(operation, write)?;
        Some(static_accessors::static_methodref(
            self.cw,
            self.ir,
            &self.facade,
            owner,
            &shape.name,
            &shape.descriptor,
        ))
    }

    /// Store into an already-selected field. An exported inline template calls `access$set<X>$p`
    /// instead of naming its own private instance field.
    pub(super) fn emit_realized_field_store(
        &mut self,
        expression: u32,
        owner: TypeName,
        name: &str,
        descriptor: &str,
        is_static: bool,
        code: &mut CodeBuilder,
    ) {
        let words = krusty::jvm::physical_type::field_slot(descriptor).words();
        let exported = (!is_static)
            .then(|| self.exporting_instance_field_method(expression, true))
            .flatten();
        // kotlinc's `visitSetField` marks the assignment's line at the store, so the line
        // returns after a value that ran on another line or under an inlined body.
        self.mark_dispatch_line(expression, code);
        if let Some(method) = exported {
            code.invokestatic(method, words + 1, 0);
        } else {
            let owner = owner.render();
            let fref = self.cw.fieldref(&owner, name, descriptor);
            if is_static {
                code.putstatic(fref, words);
            } else {
                code.putfield(fref, words);
            }
        }
    }
}

/// The instruction that invokes a selected property accessor.
#[derive(Clone, Copy)]
pub(super) enum AccessorInvoke {
    Static,
    /// A private accessor is non-virtual: kotlinc calls it from its own class with `invokespecial`.
    Special,
    Interface,
    Virtual,
}

impl AccessorInvoke {
    pub(super) fn of(is_static: bool, is_private: bool, is_interface: bool) -> Self {
        match (is_static, is_private, is_interface) {
            (true, _, _) => Self::Static,
            (false, true, _) => Self::Special,
            (false, false, true) => Self::Interface,
            (false, false, false) => Self::Virtual,
        }
    }

    pub(super) fn emit(self, code: &mut CodeBuilder, method: u16, words: i32, ret_words: i32) {
        match self {
            Self::Static => code.invokestatic(method, words, ret_words),
            Self::Special => code.invokespecial(method, words, ret_words),
            Self::Interface => code.invokeinterface(method, words, ret_words),
            Self::Virtual => code.invokevirtual(method, words, ret_words),
        }
    }
}

/// Whether a realized property accessor consumes the receiver as an operand. An instance accessor
/// always does. A static one does only when its provider/declaration recorded the physical carrier
/// parameter explicitly; an ordinary `@JvmStatic` accessor consumes no receiver.
pub(super) fn accessor_takes_receiver(access: &krusty::jvm::inline::PropertyAccess) -> bool {
    use krusty::jvm::inline::PropertyAccess;
    match access {
        PropertyAccess::Field { is_static, .. } => !is_static,
        PropertyAccess::Accessor {
            is_static,
            static_receiver,
            ..
        } => !is_static || static_receiver.is_some(),
        // An instance bridge takes the receiver; a named object's static field bridge does not.
        PropertyAccess::AccessBridge { takes_receiver, .. } => *takes_receiver,
    }
}

/// The type the receiver must hold ON THE STACK for `access`, given the property's `owner`.
///
/// Normally the owner itself. A static value-class accessor records its erased carrier explicitly;
/// narrowing that operand to the semantic owner would emit a `checkcast` no unboxed carrier can pass.
pub(super) fn accessor_receiver_ty(
    access: &krusty::jvm::inline::PropertyAccess,
    owner: TypeName,
) -> Ty {
    use krusty::jvm::inline::PropertyAccess;
    if let PropertyAccess::Accessor {
        static_receiver: Some(receiver),
        ..
    } = access
    {
        return *receiver;
    }
    Ty::obj_name(owner)
}

/// Physical type a property write stores. A class descriptor is a reference slot even when its
/// classifier is a semantic scalar; the checked property type supplies that reference.
pub(super) fn property_store_slot(access: &krusty::jvm::inline::PropertyAccess, checked: Ty) -> Ty {
    use krusty::jvm::inline::PropertyAccess;
    let descriptor = match access {
        PropertyAccess::Field { descriptor, .. } => Some(descriptor.as_str()),
        PropertyAccess::Accessor {
            descriptor,
            static_receiver,
            ..
        } => krusty::jvm::names::parse_method_descriptor(descriptor).and_then(|(parameters, _)| {
            if static_receiver.is_some() {
                parameters.last().copied()
            } else {
                parameters.first().copied()
            }
        }),
        PropertyAccess::AccessBridge { descriptor, .. } => {
            krusty::jvm::names::parse_method_descriptor(descriptor)
                .and_then(|(params, _)| params.last().copied())
        }
    };
    descriptor
        .map(|descriptor| krusty::jvm::physical_type::operand_slot_ty(descriptor, Some(checked)))
        .unwrap_or_else(|| ir_ty_to_jvm(&checked))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_accessor_receiver_is_an_explicit_realization_fact() {
        let owner = krusty::types::type_name("review/OwnedValue");
        let same_spelling = krusty::jvm::inline::PropertyAccess::Accessor {
            owner,
            name: "owned-impl".to_string(),
            descriptor: "(I)I".to_string(),
            is_static: true,
            is_interface: false,
            static_receiver: None,
            is_private: false,
        };
        assert!(!accessor_takes_receiver(&same_spelling));
        assert_eq!(
            accessor_receiver_ty(&same_spelling, owner),
            Ty::obj_name(owner)
        );

        let recorded = krusty::jvm::inline::PropertyAccess::Accessor {
            owner,
            name: "owned-impl".to_string(),
            descriptor: "(I)I".to_string(),
            is_static: true,
            is_interface: false,
            static_receiver: Some(Ty::Int),
            is_private: false,
        };
        assert!(accessor_takes_receiver(&recorded));
        assert_eq!(accessor_receiver_ty(&recorded, owner), Ty::Int);
    }

    #[test]
    fn static_field_receiver_rules_cover_object_and_companion_property_kinds() {
        use crate::ir_emit::invariant_tests::emit_for_test;
        use crate::ir_emit::EmitRun;
        use krusty::ir::{
            AnnoRetention, AppliedAnnotation, DeclarationAnnotations, IrClass, IrConst, IrField,
            IrFile, IrProperty, IrPropertyModifiers, IrPropertyOrigin, RetainedAnnotation,
        };
        use krusty::jvm::classreader::{read_method_code, C};
        use krusty::types::{
            type_name, AnnotationSemanticFacts, ClassifierDeclarationName, Visibility,
        };

        let mut ir = IrFile::default();
        let owner = type_name("TestObj");
        let mut class = IrClass::synthetic(owner);
        class.declaration_name = Some(ClassifierDeclarationName::TopLevel {
            package: type_name(""),
            name: "TestObj".into(),
        });
        class.is_object = true;
        class.is_source_declared = true;

        let jvm_static_annotations = || {
            DeclarationAnnotations::new(vec![RetainedAnnotation {
                retention: AnnoRetention::Runtime,
                annotation: AppliedAnnotation {
                    internal: type_name("kotlin/jvm/JvmStatic"),
                    values: Vec::new(),
                    written_order: None,
                },
                facts: AnnotationSemanticFacts::default(),
            }])
        };

        let mut add_prop = |name: &str,
                            is_var: bool,
                            is_private: bool,
                            setter_visibility: Visibility,
                            is_jvm_field: bool,
                            is_jvm_static: bool| {
            let field_idx = class.fields.len() as u32;
            let mut field = IrField::new(name.into(), Ty::obj("java/lang/String"));
            field.flags = field.flags.with_is_final(!is_var);
            class.fields.push(field);
            let mut property = IrProperty {
                name: name.into(),
                origin: IrPropertyOrigin::Declaration,
                declaration_span: None,
                diagnostic_span: None,
                getter_diagnostic_span: None,
                setter_diagnostic_span: None,
                context_params: Vec::new(),
                source_order: field_idx,
                decl_line: 0,
                accessor_lines: Default::default(),
                ty: Ty::obj("java/lang/String"),
                type_params: Vec::new(),
                visibility: if is_private {
                    Visibility::Private
                } else {
                    Visibility::Public
                },
                return_value_status: Default::default(),
                annotations: if is_jvm_field {
                    vec![type_name("kotlin/jvm/JvmField")].into_boxed_slice()
                } else {
                    Box::new([])
                },
                initializer: None,
                has_constant_initializer: false,
                storage_ty: None,
                backing_field: Some(field_idx),
                is_var,
                is_open: false,
                dispatched: false,
                modifiers: IrPropertyModifiers::default(),
                delegate_field: None,
                is_private,
                setter_visibility,
                getter: None,
                setter: None,
                needs_access_bridge: false,
                accessor_annotations: Default::default(),
            };
            if is_jvm_static {
                property.accessor_annotations.getter = jvm_static_annotations();
                if is_var {
                    property.accessor_annotations.setter = jvm_static_annotations();
                }
            }
            class.properties.push(property);
        };

        add_prop("privVal", false, true, Visibility::Private, false, false);
        add_prop("pubVal", false, false, Visibility::Public, false, false);
        add_prop("pubPrivSet", true, false, Visibility::Private, false, false);
        add_prop("jfVar", true, false, Visibility::Public, true, false);
        add_prop("jsVar", true, false, Visibility::Public, false, true);

        let mut stmts = Vec::new();
        for prop_name in ["privVal", "pubVal", "pubPrivSet", "jfVar", "jsVar"] {
            let r = ir.add_expr(IrExpr::SingletonValue { classifier: owner });
            stmts.push(ir.add_expr(IrExpr::PropertyRead {
                receiver: Some(r),
                owner,
                name: prop_name.into(),
                ty: Ty::obj("java/lang/String"),
                interface: false,
                operation: None,
                declaration: None,
            }));
        }
        for prop_name in ["pubPrivSet", "jfVar", "jsVar"] {
            let r = ir.add_expr(IrExpr::SingletonValue { classifier: owner });
            let v = ir.add_expr(IrExpr::Const(IrConst::String("x".into())));
            stmts.push(ir.add_expr(IrExpr::PropertyWrite {
                receiver: Some(r),
                owner,
                name: prop_name.into(),
                value: v,
                ty: Ty::obj("java/lang/String"),
                interface: false,
                operation: None,
            }));
        }
        let body = ir.add_expr(IrExpr::Block { stmts, value: None });
        class.init_body = Some(body);
        ir.add_class(class);
        krusty::metadata::class_declarations::record_all(&mut ir);

        let run = EmitRun::default();
        let classes = emit_for_test(&ir, "TestObjKt", &run)
            .unwrap_or_else(|| panic!("emitted classes: {:?}", run.emit_error()));
        let (_, obj_bytes) = classes
            .iter()
            .find(|(name, _)| name == "TestObj")
            .expect("emits TestObj class");
        let clinit_code =
            read_method_code(obj_bytes, "<clinit>", "()V").expect("TestObj.<clinit> present");
        let bytes = &clinit_code.code;
        let mut instance_loads = 0usize;
        let mut pc = 0usize;
        while pc < bytes.len() {
            let op = bytes[pc];
            match op {
                0x01..=0x11 | 0x57 | 0x59 | 0xb1 => pc += 1,
                0x12 => pc += 2,
                0xbb | 0xb7 | 0xb3 => pc += 3,
                0xb2 => {
                    let cp_index = u16::from_be_bytes([bytes[pc + 1], bytes[pc + 2]]) as usize;
                    if let Some(&C::Fieldref(_, nat_index)) = clinit_code.source_cp.get(cp_index) {
                        if let Some(&C::NameAndType(name_index, _)) =
                            clinit_code.source_cp.get(nat_index as usize)
                        {
                            if let Some(C::Utf8(field_name)) =
                                clinit_code.source_cp.get(name_index as usize)
                            {
                                if field_name == "INSTANCE" {
                                    instance_loads += 1;
                                }
                            }
                        }
                    }
                    pc += 3;
                }
                other => panic!("unexpected opcode 0x{other:02x} at pc {pc}: {bytes:?}"),
            }
        }
        assert_eq!(
            instance_loads, 2,
            "expected exactly 2 `getstatic INSTANCE` loads (for `pubVal` and `pubPrivSet` reads), got {instance_loads}"
        );
    }
}
