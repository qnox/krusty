//! JVM realization of checked instance-field reads.

use super::null_assertions::PropertyReadRealization;
use super::{
    field_in_static_storage, instance_field_jvm_name, jvm_value_ty, slot_words, static_accessors,
    type_descriptor, Emitter,
};
use krusty::ir::{ClassId, IrCtorParameterProvenance, IrExpr};
use krusty::jvm::classfile::{ClassWriter, CodeBuilder};

impl Emitter<'_> {
    fn constructor_capture_slot(
        &self,
        receiver: u32,
        class: ClassId,
        index: u32,
    ) -> Option<(u16, krusty::types::Ty)> {
        if self.constructor_initializer_class != Some(class)
            || !matches!(self.ir.expr(receiver), IrExpr::GetValue(0))
        {
            return None;
        }
        let class_decl = &self.ir.classes[class as usize];
        let capture = class_decl.ctor_args.iter().position(|argument| {
            argument.provenance == IrCtorParameterProvenance::Capture
                && argument.field_index == Some(index)
        })?;
        self.slots.get(&(capture as u32 + 1)).copied()
    }

    pub(super) fn field_read_invokes_accessor(
        &self,
        receiver: u32,
        class: ClassId,
        index: u32,
    ) -> bool {
        if self
            .constructor_capture_slot(receiver, class, index)
            .is_some()
        {
            return false;
        }
        let reader = (!self.export_private_calls)
            .then_some(self.static_owner)
            .flatten();
        let planned = self.run.static_accessor_plan.borrow();
        static_accessors::cross_class_backing_field_accessor_shape(
            self.ir,
            self.run,
            &planned,
            reader,
            static_accessors::BackingFieldAccess {
                class,
                field: index,
                write: false,
            },
        )
        .is_some()
    }

    pub(super) fn emit_get_field(
        &mut self,
        expression: u32,
        receiver: u32,
        class: ClassId,
        index: u32,
        code: &mut CodeBuilder,
    ) {
        // The constructor still owns the original captured value when an initializer constructs
        // another closure or local class. Reads of this receiver's capture use that parameter
        // even when a member also needs the same value stored in the field.
        if let Some((slot, ty)) = self.constructor_capture_slot(receiver, class, index) {
            super::load(ty, slot, code);
            return;
        }
        let class_decl = &self.ir.classes[class as usize];
        let field = &class_decl.fields[index as usize];
        let field_semantic_ty = field.ty;
        let source_name = field.name.clone();
        let name = instance_field_jvm_name(self.ir, self.run, class_decl, index as usize);
        let field_ty = jvm_value_ty(&field.ty);
        let owner = class_decl.fq_name();
        let is_lateinit = field.is_lateinit();
        let reader = (!self.export_private_calls)
            .then_some(self.static_owner)
            .flatten();
        let accessor = {
            let planned = self.run.static_accessor_plan.borrow();
            static_accessors::cross_class_backing_field_accessor_shape(
                self.ir,
                self.run,
                &planned,
                reader,
                static_accessors::BackingFieldAccess {
                    class,
                    field: index,
                    write: false,
                },
            )
        };
        if let Some((accessor_owner, shape)) = accessor {
            let baseline = code.stack_height();
            // A named object's bridge takes no instance, so its receiver runs only for effects.
            let receiver_words = u16::from(!shape.is_static);
            if !shape.is_static {
                self.emit_value(receiver, code);
            } else if !self.reads_local_value(receiver)
                && !self.reads_singleton_receiver(receiver)
                && !self.reads_own_singleton_instance(receiver, class_decl.fq_name)
            {
                self.emit_value(receiver, code);
                code.pop();
            }
            // Named where it is invoked, as kotlinc names it after the receiver's own constants.
            let method = static_accessors::static_methodref(
                self.cw,
                self.ir,
                &self.facade,
                accessor_owner,
                &shape.name,
                &shape.descriptor,
            );
            code.invokestatic(method, receiver_words.into(), slot_words(field_ty) as i32);
            self.record_property_read_realization(
                expression,
                PropertyReadRealization::SyntheticAccessor,
            );
            if super::bottom_values::is_non_null_nothing(field_semantic_ty)
                && self.completes_bottom_value(expression)
            {
                super::bottom_values::finish(self.cw, code, baseline, true);
                return;
            }
        } else if field_in_static_storage(self.ir, class_decl, index as usize) {
            // A static-storage object field has no instance operand. Evaluate a non-trivial
            // receiver only for its effects.
            if !self.reads_local_value(receiver)
                && !self.reads_singleton_receiver(receiver)
                && !self.reads_own_singleton_instance(receiver, class_decl.fq_name)
            {
                self.emit_value(receiver, code);
                code.pop();
            }
            let field_ref = self.cw.fieldref(&owner, &name, &type_descriptor(field_ty));
            code.getstatic(field_ref, slot_words(field_ty) as i32);
            self.record_property_read_realization(
                expression,
                PropertyReadRealization::Named(source_name.clone()),
            );
        } else {
            self.emit_value(receiver, code);
            let field_ref = self.cw.fieldref(&owner, &name, &type_descriptor(field_ty));
            code.getfield(field_ref, slot_words(field_ty) as i32);
            self.record_property_read_realization(
                expression,
                PropertyReadRealization::Named(source_name.clone()),
            );
        }
        // A `lateinit var` read throws while the field is still null. The bridge above performs a
        // raw field read, so the use site keeps the same guard as a direct read.
        if is_lateinit {
            self.emit_lateinit_use_guard(&source_name, &type_descriptor(field_ty), code);
        }
    }

    /// The guard kotlinc puts on a `lateinit` read that loads the field (or a raw field bridge)
    /// rather than calling the getter: the value is on the stack, and a null one is replaced by the
    /// throw, whose result is the value [`push_uninitialized_lateinit_result`] leaves for the join.
    /// A private `lateinit` module property read through its owner's `access$get<X>$p` yields the
    /// raw field, so the use site throws while it is unset, as it does after its own class's read.
    pub(super) fn guard_private_lateinit_read(
        &mut self,
        expression: u32,
        method_descriptor: &str,
        code: &mut CodeBuilder,
    ) {
        let Some(krusty::ir::IrModuleMemberAccess::Property {
            target,
            write: false,
            ..
        }) = self.ir.module_member_accesses.get(&expression)
        else {
            return;
        };
        let Some(property) = self.ir.referenced_module_properties.get(target) else {
            return;
        };
        if property.visibility.is_private()
            && property.flags.has(krusty::fir::DeclarationFlags::LATEINIT)
        {
            let name = property.name.clone();
            self.emit_lateinit_use_guard(&name, returned_descriptor(method_descriptor), code);
        }
    }

    fn emit_throw_uninitialized_property(&mut self, name: &str, code: &mut CodeBuilder) {
        code.push_string(name, self.cw);
        let throw = self.cw.methodref(
            "kotlin/jvm/internal/Intrinsics",
            "throwUninitializedPropertyAccessException",
            "(Ljava/lang/String;)V",
        );
        code.invokestatic(throw, 1, 0);
    }

    /// The guard on a raw `lateinit` read of a `descriptor`-typed value already on the stack.
    pub(super) fn emit_lateinit_use_guard(
        &mut self,
        name: &str,
        descriptor: &str,
        code: &mut CodeBuilder,
    ) {
        code.dup();
        let initialized = code.new_label();
        code.ifnonnull(initialized);
        code.pop();
        self.emit_throw_uninitialized_property(name, code);
        push_uninitialized_lateinit_result(descriptor, code, self.cw);
        self.bind(initialized, code);
    }

    /// Emit a checked local `lateinit var` read (`IrExpr::LateinitCheck`), matching kotlinc's
    /// `LateinitLowering`:
    /// - Captured `Ref$ObjectRef` shared cells (`IrExpr::RefGet`) test the raw `element` field
    ///   before narrowing (`if (ref.element == null) { throw...; [coerced Unit] } else { ref.element as T }`).
    /// - Plain locals reuse [`Self::emit_lateinit_use_guard`] (`dup; ifnonnull L; pop; throw...;
    ///   [coerced Unit]; L:`).
    pub(super) fn emit_lateinit_local_read(
        &mut self,
        operand: u32,
        name: &str,
        discarded: bool,
        code: &mut CodeBuilder,
    ) {
        if let IrExpr::RefGet { holder, elem } = *self.ir.expr(operand) {
            let elem_jvm = super::ir_ty_to_jvm(&elem);
            if elem_jvm.is_reference() {
                let initialized = code.new_label();
                let done = code.new_label();
                self.emit_shared_cell_read(holder, elem, false, code);
                code.ifnonnull(initialized);
                self.emit_throw_uninitialized_property(name, code);
                if !discarded {
                    let desc = type_descriptor(elem_jvm);
                    push_uninitialized_lateinit_result(&desc, code, self.cw);
                }
                code.goto(done);
                self.bind(initialized, code);
                self.emit_shared_cell_read(holder, elem, true, code);
                if discarded {
                    code.pop();
                }
                self.bind(done, code);
                return;
            }
        }
        self.emit_value(operand, code);
        let desc = type_descriptor(self.value_ty(operand));
        self.emit_lateinit_use_guard(name, &desc, code);
        if discarded {
            code.pop();
        }
    }
}

/// The returned type of a JVM method descriptor: what a bridge such as `access$get<X>$p` loads.
pub(super) fn returned_descriptor(method_descriptor: &str) -> &str {
    method_descriptor
        .rsplit_once(')')
        .map_or(method_descriptor, |(_, returned)| returned)
}

/// The value an uninitialized `lateinit` read leaves after its throw, for the join or the
/// getter's return. kotlinc coerces the throw call's `Unit` result to the read's JVM type: an
/// `Object` slot gets `Unit.INSTANCE`, and any narrower reference gets `null`.
pub(super) fn push_uninitialized_lateinit_result(
    descriptor: &str,
    code: &mut CodeBuilder,
    cw: &mut ClassWriter,
) {
    if descriptor == "Ljava/lang/Object;" {
        let unit = cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
        code.getstatic(unit, 1);
    } else {
        code.aconst_null();
    }
}
