//! JVM realization of checked instance-field writes.

use super::property_access::{accessor_receiver_ty, accessor_takes_receiver, AccessorInvoke};
use super::{
    box_prim_free, descriptor_ret_words, emit_num_conv, field_in_static_storage,
    instance_field_jvm_name, jvm_value_ty, load, property_access, semantic_scalar_adapter,
    slot_words, type_descriptor, unbox_prim_from, Emitter, PropertyOperation,
};
use crate::constructor_debug::property_store_line;
use krusty::ir::{ClassId, ExprId, IrBinOp, IrExpr};
use krusty::jvm::classfile::CodeBuilder;
use krusty::jvm::inline::PropertyAccess;
use krusty::types::Ty;

struct StoredConstructorProperty {
    class_name: String,
    field_name: String,
    ty: Ty,
}

impl Emitter<'_> {
    /// A constructor-property parameter keeps its source value slot in common IR. After that
    /// parameter has been stored, an initializer reads the field, which is what the JVM verifier
    /// and kotlinc both see. Plain parameters and reads before the store stay on the local slot.
    pub(super) fn load_constructor_value(
        &mut self,
        index: u32,
        ty: Ty,
        slot: u16,
        code: &mut CodeBuilder,
    ) {
        let Some(stored) = self.stored_constructor_property(index) else {
            super::load(ty, slot, code);
            return;
        };
        // A JVM instance constructor's receiver is the mandated physical slot 0. The active
        // constructor-class identity above proves this is not a generated static holder.
        code.aload(0);
        let descriptor = type_descriptor(stored.ty);
        let field = self
            .cw
            .fieldref(&stored.class_name, &stored.field_name, &descriptor);
        code.getfield(field, slot_words(stored.ty) as i32);
    }

    fn stored_constructor_property(&self, index: u32) -> Option<StoredConstructorProperty> {
        let class_id = self.constructor_initializer_class?;
        if index == 0 {
            return None;
        }
        let class = self.ir.classes.get(class_id as usize)?;
        let argument = class.ctor_args.get(index as usize - 1)?;
        // A capture, or a script's implicit receiver, read in constructor code reads its
        // parameter, as kotlinc does, even when later code also needs the field.
        if !argument.is_field
            || matches!(
                argument.provenance,
                krusty::ir::IrCtorParameterProvenance::Capture
                    | krusty::ir::IrCtorParameterProvenance::ScriptReceiver { .. }
            )
        {
            return None;
        }
        let field_index = argument.field_index?;
        let field = class.fields.get(field_index as usize)?;
        Some(StoredConstructorProperty {
            class_name: class.fq_name(),
            field_name: instance_field_jvm_name(self.ir, self.run, class, field_index as usize),
            ty: field.ty,
        })
    }

    /// kotlinc's `visitFieldAccess` marks a field store's line before its receiver and value.
    fn mark_field_store_start(&mut self, statement: u32, code: &mut CodeBuilder) {
        self.mark_expression_start(statement, code);
    }

    /// Emit a resolved property write after accessor lookup and override planning.
    pub(super) fn emit_realized_property_write(
        &mut self,
        operation: &PropertyOperation<'_>,
        access: PropertyAccess,
        value: ExprId,
        code: &mut CodeBuilder,
    ) {
        let access_owner = match &access {
            PropertyAccess::Field { owner, .. }
            | PropertyAccess::Accessor { owner, .. }
            | PropertyAccess::AccessBridge { owner, .. } => *owner,
        };
        let takes_receiver = accessor_takes_receiver(&access);
        let writes_static_field = matches!(
            &access,
            PropertyAccess::Field {
                is_static: true,
                ..
            }
        );
        // A value that cannot carry the operand stack (a handler, suspension, or loop transfer)
        // spills BOTH operands in source order (receiver, then value), then reloads them. Spilling
        // only the value would reverse observable side effects. An ordinary branchy value keeps the
        // receiver on the stack, as kotlinc does.
        let spilled = if takes_receiver && self.spills_operand_prefix(value) {
            Some(
                self.spill_to_temps(
                    &[
                        operation
                            .receiver
                            .expect("instance property writes have a dispatch receiver"),
                        value,
                    ],
                    code,
                ),
            )
        } else {
            None
        };
        if writes_static_field {
            self.mark_field_store_start(operation.expression, code);
        }
        if let Some(temps) = &spilled {
            let (slot, receiver_ty, _) = temps[0];
            load(receiver_ty, slot, code);
            self.narrow_on_stack(
                receiver_ty,
                accessor_receiver_ty(&access, access_owner),
                code,
            );
        } else if let Some(receiver) = operation.receiver {
            if writes_static_field {
                let rule = self.static_field_receiver_rule(operation, true);
                self.emit_static_field_receiver(receiver, access_owner, rule, code);
            } else {
                let receiver_ty = accessor_receiver_ty(&access, access_owner);
                self.emit_property_receiver(
                    receiver,
                    property_access::PropertyOwners {
                        lookup: operation.owner,
                        access: access_owner,
                    },
                    takes_receiver,
                    &receiver_ty,
                    property_access::PropertyReceiverUse::Write,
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
        // The assigned value is bridged to what the realization stores, the mirror of the read's bridge.
        let target = property_access::property_store_slot(&access, *operation.ty);
        if let Some(temps) = &spilled {
            let (slot, value_ty, _) = temps[1];
            load(value_ty, slot, code);
            self.release_operand_spills(temps);
        } else {
            self.emit_value(value, code);
        }
        let source = self.value_ty(value);
        if source.is_jvm_scalar() && !target.is_jvm_scalar() && target.is_reference() {
            // The property operation retains the substituted Kotlin type even when the selected
            // field/accessor descriptor is erased. Use it to choose the wrapper before the carrier
            // loses unsigned identity (`UInt` must enter an `Object` slot as `kotlin/UInt`).
            box_prim_free(
                self.cw,
                code,
                semantic_scalar_adapter(*operation.ty, source),
            );
        } else if !source.is_jvm_scalar() && target.is_jvm_scalar() {
            unbox_prim_from(
                self.cw,
                code,
                source,
                semantic_scalar_adapter(*operation.ty, target),
            );
        } else {
            self.coerce_reference_on_stack(source, target, code);
        }
        match access {
            PropertyAccess::Field {
                owner,
                name,
                descriptor,
                is_static,
            } => self.emit_realized_field_store(
                operation.expression,
                owner,
                &name,
                &descriptor,
                is_static,
                code,
            ),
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
                let words = krusty::jvm::names::parse_method_descriptor(&descriptor)
                    .map(|(params, _)| {
                        params
                            .iter()
                            .map(|parameter| {
                                krusty::jvm::physical_type::field_slot(parameter).words()
                            })
                            .sum()
                    })
                    .unwrap_or_else(|| slot_words(target) as i32);
                // A property assignment is `Unit`. A Java bean setter may return the receiver or
                // any other value; that result is discarded, the same way a statement-position
                // call drops its value. Kotlin setters are `void`, so they leave nothing to pop.
                let ret_words = descriptor_ret_words(&descriptor);
                let m = if is_interface {
                    self.cw.interface_methodref(&owner, &name, &descriptor)
                } else {
                    self.cw.methodref(&owner, &name, &descriptor)
                };
                // The write through an ACCESSOR is a dispatch, so the assignment's own line returns
                // here, after the value expression has marked its.
                self.mark_dispatch_line(operation.expression, code);
                AccessorInvoke::of(is_static, is_private, is_interface)
                    .emit(code, m, words, ret_words);
                if ret_words == 2 {
                    code.pop2();
                } else if ret_words == 1 {
                    code.pop();
                }
            }
            PropertyAccess::AccessBridge {
                owner,
                name,
                descriptor,
                ..
            } => {
                // The bridge's arguments are already on the stack.
                let (parameters, _) = krusty::jvm::names::parse_method_descriptor(&descriptor)
                    .expect("a planned property access bridge has a valid JVM descriptor");
                let words = parameters
                    .iter()
                    .map(|parameter| krusty::jvm::physical_type::field_slot(parameter).words())
                    .sum();
                let owner = owner.render();
                let m = self.cw.methodref(&owner, &name, &descriptor);
                self.mark_dispatch_line(operation.expression, code);
                code.invokestatic(m, words, 0);
            }
        }
    }

    pub(super) fn emit_set_field(
        &mut self,
        statement: u32,
        receiver: u32,
        class: ClassId,
        index: u32,
        value: u32,
        code: &mut CodeBuilder,
    ) {
        self.mark_field_store_start(statement, code);
        if self.diverges(receiver) {
            self.emit_value(receiver, code);
            return;
        }
        let initializer_line = self
            .constructor_initializer_class
            .is_some()
            .then(|| {
                self.ir
                    .classes
                    .get(class as usize)
                    .and_then(|class| property_store_line(self.ir, class, index, statement))
            })
            .flatten();
        let class_decl = &self.ir.classes[class as usize];
        let field = &class_decl.fields[index as usize];
        let name = instance_field_jvm_name(self.ir, self.run, class_decl, index as usize);
        let field_ty = jvm_value_ty(&field.ty);
        let owner = class_decl.fq_name();
        let reader = (!self.export_private_calls)
            .then_some(self.static_owner)
            .flatten();
        let cross_class_accessor = {
            let planned = self.run.static_accessor_plan.borrow();
            super::static_accessors::cross_class_backing_field_accessor_shape(
                self.ir,
                self.run,
                &planned,
                reader,
                super::static_accessors::BackingFieldAccess {
                    class,
                    field: index,
                    write: true,
                },
            )
        };
        if field_in_static_storage(self.ir, class_decl, index as usize) {
            let store = (statement, receiver, value);
            let target = StaticFieldTarget {
                class,
                owner,
                name,
                field_ty,
                accessor: cross_class_accessor,
            };
            self.emit_static_storage_field(store, target, code);
            return;
        }
        if cross_class_accessor.is_none()
            && self.emit_int_self_sub(receiver, class, index, value, code)
        {
            return;
        }
        if self.diverges(value) {
            // Kotlin still evaluates the receiver before the RHS. A divergent RHS that cannot
            // carry the operand stack must start from a clean one, so preserve an effectful
            // receiver through a temporary before emitting the non-returning value.
            if self.spills_operand_prefix(value) {
                let temps = self.spill_to_temps(&[receiver], code);
                self.emit_value(value, code);
                self.release_temporary(temps[0].2);
            } else {
                self.emit_value(receiver, code);
                self.emit_value(value, code);
            }
            return;
        }
        if let Some(line) = initializer_line {
            code.mark_line(line);
        }
        // Receiver, then value, as Kotlin evaluates them. A value that cannot carry the operand
        // stack has both evaluated into temporaries in that order and reloaded; every other value,
        // branchy or not, runs with the receiver left on the stack, as kotlinc does.
        self.emit_operands(&[receiver, value], code);
        self.coerce_reference_on_stack(self.value_ty(value), field_ty, code);
        // kotlinc's `visitFieldAccess` marks the store's line again at the `putfield`, so a value
        // that ran on another line hands the line back to the statement.
        // A property initializer whose value was inlined forgot the line in effect
        // (`markLineNumberAfterInlineIfNeeded`), so its `putfield` writes that line again: an
        // entry of the inlined call's, which the constructor's curated table keeps. A delegate's
        // store is on its property's line, which its `x$delegate` field records.
        if self.ir.property_initializer_stores.contains(&statement) {
            super::debug_lines::restore_initializer_store_line(
                initializer_line.or_else(|| self.ir.statement_line(statement)),
                code,
            );
        }
        // ... and again before the `putfield`, after a value that marked lines of its own.
        self.mark_expression_start(statement, code);
        if let Some((accessor_owner, shape)) = cross_class_accessor {
            // Named where it is invoked, as kotlinc names it after the value's own constants.
            let method = super::static_accessors::static_methodref(
                self.cw,
                self.ir,
                &self.facade,
                accessor_owner,
                &shape.name,
                &shape.descriptor,
            );
            code.invokestatic(method, (1 + slot_words(field_ty)) as i32, 0);
        } else {
            let field_ref = self.cw.fieldref(&owner, &name, &type_descriptor(field_ty));
            code.putfield(field_ref, slot_words(field_ty) as i32);
        }
    }

    fn emit_static_storage_field(
        &mut self,
        (statement, receiver, value): (u32, u32, u32),
        StaticFieldTarget {
            class,
            owner,
            name,
            field_ty,
            accessor,
        }: StaticFieldTarget,
        code: &mut CodeBuilder,
    ) {
        // A static-storage object field has no instance operand. Evaluate a non-trivial receiver only
        // for its effects; the value then runs on a clean stack. A property's own initializer store
        // has no receiver in kotlinc, so its `this` loads nothing.
        let owner_name = self.ir.classes[class as usize].fq_name;
        if !self.reads_local_value(receiver)
            && !self.reads_singleton_receiver(receiver)
            && !self.reads_own_singleton_instance(receiver, owner_name)
            && !self.ir.property_initializer_stores.contains(&statement)
        {
            self.emit_value(receiver, code);
            code.pop();
        }
        // An object initializer's store opens on its line (`visitFieldAccess`), before its value.
        if self.render_initializer_boundaries {
            if let Some(line) = self.ir.statement_line(statement) {
                code.mark_line(line);
            }
        }
        self.emit_value(value, code);
        if self.diverges(value) {
            return;
        }
        self.coerce_reference_on_stack(self.value_ty(value), field_ty, code);
        if let Some((accessor_owner, shape)) = accessor {
            let method = super::static_accessors::static_methodref(
                self.cw,
                self.ir,
                &self.facade,
                accessor_owner,
                &shape.name,
                &shape.descriptor,
            );
            code.invokestatic(method, slot_words(field_ty) as i32, 0);
            return;
        }
        let field_ref = self.cw.fieldref(&owner, &name, &type_descriptor(field_ty));
        if self.ir.property_initializer_stores.contains(&statement) {
            super::debug_lines::restore_initializer_store_line(
                self.ir.statement_line(statement),
                code,
            );
        }
        code.putstatic(field_ref, slot_words(field_ty) as i32);
    }

    /// Emit `receiver.field = receiver.field - rhs` with one receiver load when both receivers are
    /// the same pure local. `dup` is a JVM representation choice over already-checked IR; common IR
    /// does not need a target-stack operation.
    fn emit_int_self_sub(
        &mut self,
        receiver: u32,
        class: ClassId,
        index: u32,
        value: u32,
        code: &mut CodeBuilder,
    ) -> bool {
        let rhs = match self.ir.expr(value) {
            IrExpr::PrimitiveBinOp {
                op: IrBinOp::Sub,
                lhs,
                rhs,
                ..
            } => match (self.ir.expr(receiver), self.ir.expr(*lhs)) {
                (
                    IrExpr::GetValue(write_receiver),
                    IrExpr::GetField {
                        receiver: read,
                        class: read_class,
                        index: read_index,
                    },
                ) if *read_class == class
                    && *read_index == index
                    && matches!(self.ir.expr(*read), IrExpr::GetValue(read_receiver) if read_receiver == write_receiver) =>
                {
                    *rhs
                }
                _ => return false,
            },
            _ => return false,
        };
        let class_decl = &self.ir.classes[class as usize];
        let field = &class_decl.fields[index as usize];
        let field_ty = jvm_value_ty(&field.ty);
        if field_ty != Ty::Int || self.emits_control_flow(rhs) || self.must_spill_across(rhs) {
            return false;
        }
        let owner = class_decl.fq_name();
        let name = instance_field_jvm_name(self.ir, self.run, class_decl, index as usize);

        self.emit_value(receiver, code);
        code.dup();
        let field_ref = self.cw.fieldref(&owner, &name, &type_descriptor(field_ty));
        code.getfield(field_ref, 1);
        self.emit_value(rhs, code);
        emit_num_conv(self.value_ty(rhs), Ty::Int, code);
        code.isub();
        code.putfield(field_ref, 1);
        true
    }
}

/// A field in static storage and the bridge another class writes it through.
struct StaticFieldTarget {
    class: ClassId,
    owner: String,
    name: String,
    field_ty: Ty,
    accessor: Option<(
        crate::private_static_access::StaticOwner,
        super::static_accessors::FieldAccessorShape,
    )>,
}

/// Source lowering binds an effectful field-write receiver to a temporary before the write, so a
/// `SetField` whose receiver is itself a call is built directly here. The receiver still runs before
/// a value that needs a clean operand stack: its call sits ahead of the value's guarded range.
#[cfg(test)]
mod tests {
    use crate::ir_emit::invariant_tests::emit_for_test;
    use crate::ir_emit::EmitRun;
    use krusty::ir::test_support::blank_class;
    use krusty::ir::{Callee, IrCatch, IrConst, IrExpr, IrField, IrFile, IrFunction};
    use krusty::jvm::classreader::read_method_code;
    use krusty::types::{type_name, Ty};

    #[test]
    fn an_effectful_receiver_runs_before_a_value_that_spills() {
        let mut ir = IrFile::default();
        let mut node = blank_class("demo/Node");
        node.declaration_name = Some(krusty::types::ClassifierDeclarationName::TopLevel {
            package: type_name("demo"),
            name: "Node".into(),
        });
        node.fields.push(IrField::new("count".into(), Ty::Int));
        let class = ir.add_class(node);
        let node_ty = Ty::obj("demo/Node");

        let read = ir.add_expr(IrExpr::GetValue(0));
        let passed = ir.add_expr(IrExpr::Return(Some(read)));
        let pass = ir.add_fun(IrFunction {
            name: "pass".into(),
            params: vec![node_ty],
            ret: node_ty,
            body: Some(passed),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });

        let argument = ir.add_expr(IrExpr::GetValue(0));
        let receiver = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(pass)),
            dispatch_receiver: None,
            args: vec![argument],
        });
        let attempt = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let recovered = ir.add_expr(IrExpr::Const(IrConst::Int(2)));
        let value = ir.add_expr(IrExpr::Try {
            body: attempt,
            catches: vec![IrCatch::generated(
                1,
                type_name("java/lang/Throwable"),
                recovered,
            )],
            finally: None,
            result: Ty::Int,
        });
        let write = ir.add_expr(IrExpr::SetField {
            receiver,
            class,
            index: 0,
            value,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![write],
            value: None,
        });
        ir.add_fun(IrFunction {
            name: "bump".into(),
            params: vec![node_ty],
            ret: Ty::Unit,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });
        // The handoff records the class's declarations before the JVM lowers it.
        krusty::metadata::class_declarations::record_all(&mut ir);

        let run = EmitRun::default();
        let classes = emit_for_test(&ir, "demo/FacadeKt", &run)
            .unwrap_or_else(|| panic!("emission bailed: {:?}", run.inline_bail()));
        let (_, facade) = classes
            .iter()
            .find(|(name, _)| name == "demo/FacadeKt")
            .expect("the facade class is emitted");
        let bump = read_method_code(facade, "bump", "(Ldemo/Node;)V").expect("bump has a body");
        const INVOKESTATIC: u8 = 0xb8;
        let receiver_call = bump
            .code
            .iter()
            .position(|&op| op == INVOKESTATIC)
            .expect("the receiver call is emitted");
        let guarded = bump.handlers.first().expect("the value keeps its handler");
        assert!(
            receiver_call < guarded.start_pc as usize,
            "receiver call at {receiver_call}, value guarded from {}",
            guarded.start_pc
        );
    }
}
