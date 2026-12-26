//! A captured mutable local's `Ref$XxxRef` holder. A declaration takes kotlinc's
//! `SharedVariablesLowering` shape: the local stores a fresh holder, and a separate statement then
//! sets its `element` to the initial value, which a declaration without an initializer omits. The
//! holder's debug range opens at its store, before the element is set.
//!
//! kotlinc boxes only a local that a closure it does not inline captures; a lambda it inlines
//! writes the caller's local directly. krusty still boxes that local, and the captured-vars
//! pass turns the holder back into a plain local. The declaration stores the holder before
//! setting its element — the same shape as a closure that keeps the box. Once the pass removes
//! the box, the local's range opens on the real initializer and a default store precedes it.

use super::*;
use krusty::ir::{ExprId, IrExpr};

/// The local-variable descriptor of a source `Nothing` or `Nothing?` declaration.
///
/// `ir_ty_to_jvm` erases nullable `Nothing` to `Any` in a value slot. kotlinc's
/// `LocalVariableTable` still names the declaration `java.lang.Void`.
fn nothing_declaration_debug_type(ir: &IrFile, declaration: ExprId) -> Option<Ty> {
    let IrExpr::Variable { ty, .. } = *ir.expr(declaration) else {
        return None;
    };
    super::declaration_types::void_declaration_ty(&ty)
}

/// A holder's element type and the initial value its declaration sets, if any.
pub(super) type SharedCell = (Ty, Option<ExprId>);

impl Emitter<'_> {
    /// The holder a declaration's `RefNew` initializer creates, when the declaration stores it
    /// before setting its element. An initial value that cannot carry the loaded holder on the
    /// operand stack (see `spills_operand_prefix`) is set on the holder before the store instead.
    pub(super) fn stored_shared_cell(&self, initializer: ExprId) -> Option<SharedCell> {
        match *self.ir.expr(initializer) {
            IrExpr::RefNew { elem, init }
                if !init.is_some_and(|value| self.spills_operand_prefix(value)) =>
            {
                Some((elem, self.holder_initial_value(elem, init)))
            }
            _ => None,
        }
    }

    /// The initial value a new holder's `element` is set to. A constant equal to the field's JVM
    /// default (zero bits, `false`, `null`) is left unset, as kotlinc's `SharedVariablesManager`
    /// leaves it: the fresh holder already holds it. kotlinc stores an unsigned zero, whose
    /// constant it does not read as a default.
    pub(super) fn holder_initial_value(&self, elem: Ty, init: Option<ExprId>) -> Option<ExprId> {
        use krusty::ir::IrConst;
        let value = init?;
        let IrExpr::Const(constant) = self.ir.expr(value) else {
            return Some(value);
        };
        // An `ObjectRef` holds a reference, whose default is `null` whatever value it boxes.
        if ref_class(&elem).1 == "Ljava/lang/Object;" {
            return (!matches!(constant, IrConst::Null)).then_some(value);
        }
        let default = match constant {
            IrConst::Boolean(value) => !value,
            IrConst::Byte(value) => *value == 0,
            IrConst::Short(value) => *value == 0,
            IrConst::Int(value) => *value == 0,
            IrConst::Long(value) => *value == 0,
            IrConst::Float(value) => value.to_bits() == 0,
            IrConst::Double(value) => value.to_bits() == 0,
            IrConst::Char(value) => *value == 0,
            _ => false,
        };
        (!default).then_some(value)
    }

    /// Store a new holder in `slot`, then set its `element` to the initial value, if any.
    pub(super) fn emit_shared_cell_declaration(
        &mut self,
        declaration: ExprId,
        slot: u16,
        (elem, value): SharedCell,
        code: &mut CodeBuilder,
    ) {
        let (class, _) = ref_class(&elem);
        // kotlinc's shared-variable lowering declares the holder at the declaration's offsets: its
        // constructor call marks the declaration's line before the `new`, and the variable marks it
        // again before the store.
        self.mark_expression_start(declaration, code);
        self.emit_new_holder(class, code);
        self.mark_expression_start(declaration, code);
        let holder = Ty::obj(class);
        store(holder, slot, code);
        self.mark_suspend_lambda_parameter_read(declaration, code);
        self.open_declared_local(declaration, slot, holder, code);
        if let Some(value) = value {
            // The element store is the declaration's statement (kotlinc's `visitFieldAccess` of
            // the shared holder's `element`): its value marks its own lines, and the `putfield`
            // returns to the declaration's.
            load(holder, slot, code);
            self.emit_element_value(elem, value, code);
            self.mark_expression_start(declaration, code);
            self.put_element(&elem, code);
        }
    }

    /// Leave a new holder with its element set to `init`, if any, on the operand stack. An `init`
    /// that cannot carry the operand stack is spilled first, so it runs with nothing of the
    /// holder's on the stack; other branching values run with the holder in place, as kotlinc's do.
    pub(super) fn emit_shared_cell(
        &mut self,
        elem: Ty,
        init: Option<ExprId>,
        code: &mut CodeBuilder,
    ) {
        let (class, _) = ref_class(&elem);
        let Some(init) = self.holder_initial_value(elem, init) else {
            self.emit_new_holder(class, code);
            return;
        };
        let init = self.object_cell_stored_reference(init);
        if self.spills_operand_prefix(init) {
            let temps = self.spill_to_temps(&[init], code);
            self.emit_new_holder(class, code);
            code.dup();
            for &(slot, ty, _) in &temps {
                load(ty, slot, code);
            }
            self.release_operand_spills(&temps);
        } else {
            self.emit_new_holder(class, code);
            code.dup();
            self.emit_element_value(elem, init, code);
        }
        self.put_element(&elem, code);
    }

    /// Emit a value stored into a holder's `element`. An `ObjectRef` stores `Object`, so a
    /// suspension point's erased result is stored as it is, without the narrowing kotlinc writes
    /// only for a consumer that needs it.
    pub(super) fn emit_element_value(&mut self, elem: Ty, value: ExprId, code: &mut CodeBuilder) {
        let object = Ty::obj("java/lang/Object");
        if ir_ty_to_jvm(&elem).is_reference()
            && self.emit_erased_suspension_result(value, object, code)
        {
            return;
        }
        if ir_ty_to_jvm(&elem).is_reference() {
            // The holder's `element` is `Object`, so a generic call's erased result is stored as it
            // is: kotlinc narrows it only for a consumer that needs the narrower type.
            let value = self.object_cell_stored_reference(value);
            self.emit_consumed_operand(value, code);
            return;
        }
        self.emit_value(value, code);
    }

    /// The reference an `ObjectRef` stores.
    ///
    /// kotlinc writes the operand into `element` without a plain `checkcast` to the variable's
    /// class. The use site keeps that cast. After the captured-vars pass turns the box back into a
    /// local, the local has the operand's class, so the use-site `checkcast` stays. Coercing at
    /// the store would make the local the variable's class and the use-site cast would be deleted.
    ///
    /// Only that plain cast is skipped. An annotation getter's `java.lang.Class` is rebuilt as a
    /// `KClass` here, and a `Unit` call's erased reference is replaced by `Unit.INSTANCE`. Neither
    /// is a cast the use site repeats.
    pub(super) fn object_cell_stored_reference(&self, mut value: ExprId) -> ExprId {
        // A generic result narrowed to the variable's class can sit under several coercions
        // (`T` to `Int`, then `Int` to `Int?`): each is the same narrowing the use site repeats.
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = *self.ir.expr(value)
        {
            if let Some(reference) = self.unbox_then_box_again(arg, type_operand) {
                value = reference;
            } else if self.unboxes_reference(arg, type_operand) {
                // The holder's `element` is a reference, so the cell boxes the unboxed value again.
                value = arg;
            } else if self.implicit_coercion_is_plain_reference_cast(arg, type_operand) {
                value = arg;
            } else {
                break;
            }
        }
        value
    }

    /// Whether this coercion only unboxes the reference `arg` to a scalar `type_operand`.
    fn unboxes_reference(&self, arg: ExprId, type_operand: Ty) -> bool {
        type_operand.is_jvm_scalar()
            && !type_operand.is_nullable()
            && ir_ty_to_jvm(
                &self
                    .ir
                    .physical_type(arg)
                    .unwrap_or_else(|| self.value_ty(arg)),
            )
            .is_reference()
    }

    /// The reference `arg` unboxes when `type_operand` boxes it again as the same wrapper: an
    /// `Int` coercion of a reference under `Int?`. The pair is the identity on a reference that
    /// is not null, and kotlinc stores the reference itself.
    fn unbox_then_box_again(&self, arg: ExprId, type_operand: Ty) -> Option<ExprId> {
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: reference,
            type_operand: unboxed,
            ..
        } = *self.ir.expr(arg)
        else {
            return None;
        };
        let same_wrapper = type_operand.is_nullable()
            && !unboxed.is_nullable()
            && unboxed.is_jvm_scalar()
            && type_operand.non_null() == unboxed;
        let reference_source = ir_ty_to_jvm(
            &self
                .ir
                .physical_type(reference)
                .unwrap_or_else(|| self.value_ty(reference)),
        )
        .is_reference();
        (same_wrapper && reference_source).then_some(reference)
    }

    /// Whether this implicit coercion only `checkcast`s one reference to another.
    ///
    /// `emit_implicit_coercion` also rebuilds an annotation `KClass` from `java.lang.Class` and
    /// replaces a `Unit` call's reference result with `Unit.INSTANCE`. Those stay on the store.
    fn implicit_coercion_is_plain_reference_cast(&self, arg: ExprId, type_operand: Ty) -> bool {
        let source = ir_ty_to_jvm(
            &self
                .ir
                .physical_type(arg)
                .unwrap_or_else(|| self.value_ty(arg)),
        );
        let target = ir_ty_to_jvm(&stored_value_ty(type_operand));
        if !source.is_reference() || !target.is_reference() {
            return false;
        }
        if crate::annotation_kclass::is_kclass_storage_read(type_operand, source) {
            return false;
        }
        if type_operand == Ty::Unit && matches!(self.ir.expr(arg), IrExpr::Call { .. }) {
            return false;
        }
        true
    }

    fn emit_new_holder(&mut self, class: &str, code: &mut CodeBuilder) {
        let class_ref = self.cw.class_ref(class);
        code.new_obj(class_ref);
        code.dup();
        let constructor = self.cw.methodref(class, "<init>", "()V");
        code.invokespecial(constructor, 0, 0);
    }

    fn put_element(&mut self, elem: &Ty, code: &mut CodeBuilder) {
        let (class, descriptor) = ref_class(elem);
        let element = self.cw.fieldref(class, "element", descriptor);
        code.putfield(element, slot_words(ir_ty_to_jvm(elem)) as i32);
    }

    /// Open a source local's debug range at the current offset, once its slot holds a value (or,
    /// for an uninitialized declaration, at its declaration).
    pub(super) fn open_declared_local(
        &mut self,
        declaration: ExprId,
        slot: u16,
        ty: Ty,
        code: &CodeBuilder,
    ) -> Option<u64> {
        let name = self
            .record_locals
            .then(|| super::super::debug_local_names::declared_name(self.ir, declaration))
            .flatten()?;
        if code.bytes.len() > u16::MAX as usize {
            return None;
        }
        let provenance = self.ir.debug_local_provenance(declaration);
        let marker = provenance.is_some_and(krusty::ir::IrDebugLocalProvenance::is_inline_marker);
        let precedes_recorded_locals = matches!(
            provenance,
            Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker { .. })
        );
        let inline_operand = match provenance {
            Some(krusty::ir::IrDebugLocalProvenance::InlineValue { .. }) => {
                self.ir.call_operand_bindings.contains(&declaration)
            }
            Some(krusty::ir::IrDebugLocalProvenance::InlineLambdaReceiver { .. })
            | Some(krusty::ir::IrDebugLocalProvenance::InlineLambdaParameter { .. })
            | Some(krusty::ir::IrDebugLocalProvenance::InlineLambdaContextParameter { .. })
            | Some(krusty::ir::IrDebugLocalProvenance::InlineLambdaContinuation { .. })
            | Some(krusty::ir::IrDebugLocalProvenance::InlineCallableReferenceParameter {
                ..
            }) => true,
            _ => false,
        };
        let default_lambda_parameter = matches!(
            provenance,
            Some(krusty::ir::IrDebugLocalProvenance::DefaultLambdaParameter { .. })
        );
        let inline_frame = if marker {
            let frame = self.next_inline_frame_identity;
            self.next_inline_frame_identity = self.next_inline_frame_identity.wrapping_add(1);
            Some(frame)
        } else if inline_operand {
            None
        } else {
            self.active_inline_frame_identity()
        };
        // The LocalVariableTable retains an inline parameter declaration's erased type. Keep that
        // debug representation independent of whether the verifier slot uses the erased bound, a
        // call-site primitive, or a call-site reference for an erased-top parameter.
        // A value position erases `Nothing?` to `Any`; the local-variable table names the
        // declaration, recording an explicit or inferred `Nothing?` local as `java.lang.Void`.
        let debug_ty = match self.ir.inline_declared_type(declaration) {
            Some(declared) => super::declaration_types::void_declaration_ty(&declared)
                .unwrap_or_else(|| ir_ty_to_jvm(&stored_value_ty(declared))),
            None => nothing_declaration_debug_type(self.ir, declaration).unwrap_or(ty),
        };
        let descriptor = local_variable_desc(debug_ty);
        if matches!(
            provenance,
            Some(krusty::ir::IrDebugLocalProvenance::InlineLambdaParameter { .. })
        ) {
            self.cw.declare_inline_lambda_parameter_type(&descriptor);
        } else {
            self.cw.declare_local_type(&descriptor);
        }
        let local = super::block_scope::OpenLocal {
            depth: self.block_depth,
            slot,
            start: code.bytes.len() as u16,
            name,
            descriptor,
            inline_operand,
            parameter_order: matches!(
                provenance,
                Some(krusty::ir::IrDebugLocalProvenance::InlineValue { .. })
            ) && inline_operand,
            inline_frame,
            opens_inline_frame: marker,
            precedes_recorded_locals,
            precedes_marker: default_lambda_parameter,
            destructured_parameter_component: matches!(
                provenance,
                Some(krusty::ir::IrDebugLocalProvenance::DestructuredParameterComponent { .. })
            ),
            destructured_lambda: match provenance {
                Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker {
                    implementation,
                    ..
                }) => crate::debug_local_names::destructures_parameter(self.ir, implementation),
                _ => false,
            },
            explicit_end: None,
            lambda_outermost: false,
            finally: super::try_emission::FinallyLocalState::new(&self.return_finalizers),
        };
        // kotlinc lists an inline frame's marker ahead of the locals binding that frame's operands,
        // which are declared before it in the same block: the inlined body's own table puts its
        // parameters last.
        let position = if marker {
            self.open_locals
                .iter()
                .position(|open| open.depth >= self.block_depth)
                .unwrap_or(self.open_locals.len())
        } else if let Some(frame) = inline_frame.filter(|_| default_lambda_parameter) {
            // kotlinc lists a default lambda's own parameter, a local of the frame, ahead of the
            // marker that opened it.
            self.open_locals
                .iter()
                .position(|open| open.opens_inline_frame && open.inline_frame == Some(frame))
                .unwrap_or(self.open_locals.len())
        } else if let Some(frame) = inline_frame.filter(|_| !inline_operand) {
            // The copied declaration's own locals are visited before the parameters that bind its
            // call-site operands. Those operands opened before the marker, so keep them at the end
            // of this frame without sorting unrelated or nested-frame locals.
            self.open_locals
                .iter()
                .position(|open| open.inline_operand && open.inline_frame == Some(frame))
                .unwrap_or(self.open_locals.len())
        } else {
            self.open_locals.len()
        };
        self.open_locals.insert(position, local);
        inline_frame
    }
}
