//! JVM realization of checked string-concatenation parts.
//!
//! This boundary selects `String.valueOf`, `StringBuilder`, or `invokedynamic` shapes and adapts
//! semantic values to the physical reference slots those shapes consume.

use super::*;
use crate::value_classes::aggregate_boundaries::is_type_parameter_value;
use krusty::kt_string::KtString;
use krusty::types::TyKind;

/// How many parts kotlinc appends to a `StringBuilder` in one chain. A concatenation of at least
/// this many parts keeps its builder in a local and appends in chains of this many.
const APPEND_CHUNK: usize = 23;

impl Emitter<'_> {
    pub(super) fn emit_string_concat(
        &mut self,
        concat: u32,
        parts: &[u32],
        code: &mut CodeBuilder,
    ) {
        // A boxed inlined value is appended as the box its slot holds: kotlinc's inlined body
        // renders the parameter's erased slot as an `Object`.
        let reads = parts
            .iter()
            .filter_map(|&part| self.boxed_scalar_value_read(part))
            .collect::<Vec<_>>();
        let boxed_reads = reads
            .into_iter()
            .filter(|&read| self.boxed_scalar_reads.insert(read))
            .collect::<Vec<_>>();
        self.emit_string_concat_parts(concat, parts, code);
        for read in boxed_reads {
            self.boxed_scalar_reads.remove(&read);
        }
    }

    fn emit_string_concat_parts(&mut self, concat: u32, parts: &[u32], code: &mut CodeBuilder) {
        if parts.len() == 1 {
            let part = parts[0];
            if matches!(self.ir.expr(part), IrExpr::Const(IrConst::String(_))) {
                // A lone string constant is already a `String`.
                self.emit_value(part, code);
                return;
            }

            if self.emit_unsigned_text(concat, part, code) {
                return;
            }

            // A single interpolation `"$x"` → `String.valueOf(x)` (kotlinc's form). A `Unit`
            // value instead materializes `Unit.INSTANCE` and calls its `toString`.
            let ty = self.value_ty(part);
            if ty == Ty::Unit {
                self.emit_value_as(part, Ty::obj("kotlin/Unit"), code);
                let method = self
                    .cw
                    .methodref("kotlin/Unit", "toString", "()Ljava/lang/String;");
                // The conversion is a call at the template's offsets, so it marks them before its
                // invoke, after an inlined operand made the mapper forget the line.
                self.mark_expression_start(concat, code);
                code.invokevirtual(method, 0, 1);
            } else {
                // A reference is passed to `valueOf(Object)`, which a smart cast reaches uncast.
                let ty = if self.emit_unsigned_type_parameter_box(part, code).is_some() {
                    Ty::obj("java/lang/Object")
                } else {
                    self.emit_template_part(part, code);
                    ty
                };
                // A value class is rendered by its `toString-impl`, which already answers the
                // `String` the template is.
                if !self.rendered_by_value_class_to_string(part) {
                    let method = self
                        .cw
                        .methodref("java/lang/String", "valueOf", valueof_desc(ty));
                    self.mark_expression_start(concat, code);
                    code.invokestatic(method, slot_words(ty) as i32, 1);
                }
            }
            return;
        }

        if self.try_emit_indy_concat(concat, parts, code) {
            return;
        }

        let builder = self.cw.class_ref("java/lang/StringBuilder");
        let constructor = self
            .cw
            .methodref("java/lang/StringBuilder", "<init>", "()V");
        // A part that cannot carry the operand stack (e.g. a suspension or branching inline call)
        // is spilled with every other part to a temp first, then the builder is built.
        if parts.iter().any(|&part| self.spills_operand_prefix(part)) {
            let temps = parts
                .iter()
                .map(|&part| self.spill_string_part(concat, part, code))
                .collect::<Vec<_>>();
            // Spilling the parts leaves the last part's line in effect. The builder is the
            // concatenation, so it opens on the concatenation's line.
            self.mark_expression_start(concat, code);
            code.new_obj(builder);
            code.dup();
            code.invokespecial(constructor, 0, 0);
            for &(slot, ty, _) in &temps {
                load(ty, slot, code);
                self.mark_expression_start(concat, code);
                self.append_top(ty, code);
            }
            self.release_operand_spills(&temps);
        } else {
            // The builder is the concatenation, so it opens on the concatenation's line. An
            // `invokedynamic` concatenation has no constructor and leaves the line to its operands.
            self.mark_expression_start(concat, code);
            code.new_obj(builder);
            code.dup();
            code.invokespecial(constructor, 0, 0);
            if parts.len() < APPEND_CHUNK {
                for &part in parts {
                    self.append_part(concat, part, code);
                }
            } else {
                // kotlinc keeps a long concatenation's builder in a local and appends to it in
                // chunks, each one a statement whose result it drops, rather than in one chain.
                let builder_ty = Ty::obj("java/lang/StringBuilder");
                let temp = self.frame.enter_temp(TempRole::StringBuilder, builder_ty);
                let slot = temp.slot();
                store(builder_ty, slot, code);
                let lease = self.lease_frame_temporary(temp, builder_ty);
                for chunk in parts.chunks(APPEND_CHUNK) {
                    load(builder_ty, slot, code);
                    for &part in chunk {
                        self.append_part(concat, part, code);
                    }
                    code.pop();
                }
                load(builder_ty, slot, code);
                self.release_temporary(lease);
            }
        }
        let to_string = self.cw.methodref(
            "java/lang/StringBuilder",
            "toString",
            "()Ljava/lang/String;",
        );
        code.invokevirtual(to_string, 0, 1);
    }

    /// Evaluate one concatenation part into a spill slot. A `Unit` part leaves nothing, so the
    /// slot holds `kotlin/Unit.INSTANCE`, the value kotlinc appends.
    fn spill_string_part(
        &mut self,
        concat: u32,
        part: u32,
        code: &mut CodeBuilder,
    ) -> (u16, Ty, backend_temporaries::TemporaryLease) {
        let ty = if self.value_ty(part) == Ty::Unit {
            let unit = Ty::obj("kotlin/Unit");
            self.emit_value_as(part, unit, code);
            unit
        } else if self.emit_unsigned_text(concat, part, code) {
            Ty::String
        } else if self.emit_unsigned_type_parameter_box(part, code).is_some() {
            Ty::obj("java/lang/Object")
        } else if let Some(part_ty) = self.emit_sub_int_template_unbox(part, code) {
            part_ty
        } else {
            self.emit_value(part, code);
            self.value_ty(part)
        };
        self.spill_operand(part, ty, code)
    }

    /// Whether template `part` is a non-null value class whose rendering through its
    /// `toString-impl` leaves a `String` on the stack.
    fn rendered_by_value_class_to_string(&self, part: u32) -> bool {
        let ty = self.value_ty(part);
        let semantic = self.ir.logical_type(part).unwrap_or(ty);
        // A part the value-class pass boxed is the box itself, which `String.valueOf` renders.
        let boxed = self
            .ir
            .physical_type(part)
            .is_some_and(|physical| self.is_value_class_ty(&physical));
        !boxed
            && !semantic.is_nullable()
            && !is_type_parameter_value(semantic)
            && self.is_value_class_ty(&semantic)
    }

    /// The unsigned value template `part` renders, with its type: the operand of the conversion the
    /// checker wrote around it, or the part itself.
    fn unsigned_part(&self, part: u32) -> Option<(Ty, u32)> {
        if let IrExpr::Call {
            callee,
            dispatch_receiver: Some(value),
            ..
        } = self.ir.expr(part)
        {
            if let Callee::Intrinsic {
                operation: krusty::ir::IrIntrinsic::UnsignedToString { source },
                ..
            } = &**callee
            {
                return Some((*source, *value));
            }
        }
        self.ir
            .logical_type(part)
            .filter(|ty| !ty.is_nullable() && ty.is_unsigned())
            .map(|ty| (ty, part))
    }

    /// The unsigned class bounding the type parameter template `part` has as its type. kotlinc
    /// renders such a value through its box, as it does any other type parameter's.
    fn unsigned_type_parameter_part(&self, part: u32) -> Option<Ty> {
        let mut ty = self.ir.logical_type(part)?;
        let mut is_type_parameter = false;
        loop {
            ty = match ty.kind() {
                TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => {
                    is_type_parameter = true;
                    bound
                }
                TyKind::DefinitelyNotNull(inner) => inner,
                TyKind::Nullable(inner) if is_type_parameter => inner,
                _ => break,
            };
        }
        (is_type_parameter && ty.is_unsigned()).then_some(ty)
    }

    /// The bare value of the class that bounds the type parameter template `part` has as its type,
    /// when the part holds it unboxed.
    fn type_parameter_carrier(&self, part: u32) -> Option<u32> {
        if self
            .ir
            .logical_type(part)
            .is_some_and(is_type_parameter_value)
        {
            if let Some(carrier) = boxed_carrier(self.ir, part) {
                return Some(carrier);
            }
        }
        self.unsigned_type_parameter_part(part)?;
        let unboxes = matches!(
            *self.ir.expr(part),
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if self.value_ty(arg).is_reference()
        );
        (!unboxes && self.value_ty(part).is_jvm_scalar()).then_some(part)
    }

    /// Leave template `part` on the stack as the box of the unsigned class that bounds its type
    /// parameter, and answer the static type it has there if it was such a part. A part read out of
    /// a reference slot is that box already, of the slot's type.
    fn emit_unsigned_type_parameter_box(
        &mut self,
        part: u32,
        code: &mut CodeBuilder,
    ) -> Option<Ty> {
        let class = self.unsigned_type_parameter_part(part)?;
        if let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = *self.ir.expr(part)
        {
            let slot = self.value_ty(arg);
            if slot.is_reference() {
                self.emit_consumed_operand(arg, code);
                return Some(slot);
            }
        }
        self.emit_value(part, code);
        let ty = self.value_ty(part);
        if ty.is_jvm_scalar() {
            self.box_scalar_operand(class, code);
            return Some(Ty::obj("java/lang/Object"));
        }
        Some(ty)
    }

    /// Leave the text of an unsigned template `part` on the stack and answer whether it was one.
    /// Its `toString-impl` call is built at the offsets of the concatenation `concat`, like that
    /// of any other value class.
    fn emit_unsigned_text(&mut self, concat: u32, part: u32, code: &mut CodeBuilder) -> bool {
        let Some((source, value)) = self.unsigned_part(part) else {
            return false;
        };
        self.emit_unsigned_to_string(source, value, concat, code);
        true
    }

    /// `toString-impl` of the unsigned class `source` over `value`, called at the line of
    /// `position`.
    pub(super) fn emit_unsigned_to_string(
        &mut self,
        source: Ty,
        value: u32,
        position: u32,
        code: &mut CodeBuilder,
    ) {
        let (owner, carrier) = native_unsigned_impl_target(source)
            .expect("checked unsigned conversion carries unsigned type");
        self.emit_value(value, code);
        let descriptor = method_descriptor(&[carrier], Ty::String);
        let method = self
            .cw
            .methodref(&owner.render(), "toString-impl", &descriptor);
        self.mark_expression_start(position, code);
        code.invokestatic(method, slot_words(carrier) as i32, 1);
    }

    fn append(&mut self, concat: u32, expression: u32, code: &mut CodeBuilder) {
        let ty = self.value_ty(expression);
        let semantic = self.ir.logical_type(expression).unwrap_or(ty);
        // A variable read keeps its declared type where it is appended: a lambda parameter whose
        // implementation takes the erased `Object` is cast back to the declared `String` and
        // appended as one (kotlinc's `checkcast String; append(String)`), unlike a generic call's
        // result, which is appended as the erased value it is.
        let ty = if matches!(self.ir.expr(expression), IrExpr::GetValue(_))
            && jvm_is_erased_top(ir_ty_to_jvm(&ty))
            && !jvm_is_erased_top(ir_ty_to_jvm(&semantic))
            && !self.is_value_class_ty(&semantic)
            && ir_ty_to_jvm(&semantic).is_reference()
        {
            semantic
        } else {
            ty
        };
        if ty == Ty::Unit {
            let unit = Ty::obj("kotlin/Unit");
            self.emit_value_as(expression, unit, code);
            self.mark_expression_start(concat, code);
            self.append_top(unit, code);
            return;
        }
        // Either text is appended at the value class's static type, which selects `append(Object)`
        // as kotlinc does.
        if self.emit_unsigned_text(concat, expression, code)
            || self
                .emit_unsigned_type_parameter_box(expression, code)
                .is_some()
        {
            self.mark_expression_start(concat, code);
            self.append_top(Ty::obj("java/lang/Object"), code);
            return;
        }
        let source = self.emit_template_part(expression, code);
        if !semantic.is_nullable() && self.is_value_class_ty(&semantic) {
            self.mark_expression_start(concat, code);
            self.append_top(Ty::obj("java/lang/Object"), code);
            return;
        }
        // A smart cast is materialized at the `append` overload its type selects: `String`, or
        // `Object`, which takes it uncast.
        if source != ty {
            self.coerce_reference_on_stack(source, string_builder_slot(ty), code);
        }
        self.mark_expression_start(concat, code);
        self.append_top(ty, code);
    }

    /// `StringBuilder.append` and `String.valueOf` take `(I)` for `Byte` and `Short`.
    /// When a template part is an implicit unboxing coercion to `Byte` or `Short` over a
    /// reference operand (not a conditional distributing into branches), unbox directly to `int`
    /// (`Number.intValue()I` for erased `Object`/`Number`, or `Byte.byteValue()B` /
    /// `Short.shortValue()S` for a concrete wrapper), matching kotlinc.
    fn emit_sub_int_template_unbox(&mut self, part: u32, code: &mut CodeBuilder) -> Option<Ty> {
        let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(part)
        else {
            return None;
        };
        if !matches!(*type_operand, Ty::Byte | Ty::Short)
            || self.ir.jvm_storage_coercions.contains(&part)
        {
            return None;
        }
        if !self.value_ty(*arg).is_reference() {
            return None;
        }
        if self
            .conditional_distributing_to(*arg, *type_operand)
            .is_some()
        {
            return None;
        }
        let arg = *arg;
        let part_ty = *type_operand;
        self.emit_type_operation(
            part,
            krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            Ty::Int,
            code,
        );
        Some(part_ty)
    }

    /// Emit a template part for the slot that consumes it. A smart cast is kotlinc's
    /// `IMPLICIT_CAST`, and a generic result keeps its declaration's erased slot, so either part
    /// reaches that slot unnarrowed and the slot casts it if it must: `append(String)` does,
    /// `valueOf(Object)`, `append(Object)` and an `invokedynamic` argument do not. Answers the
    /// stack type left.
    fn emit_template_part(&mut self, part: u32, code: &mut CodeBuilder) -> Ty {
        if let Some(part_ty) = self.emit_sub_int_template_unbox(part, code) {
            return part_ty;
        }
        if let Some(operand) = self.consumed_implicit_cast_operand(part) {
            return self.emit_consumed_operand(operand, code);
        }
        if self.erased_reference_result(part).is_some() {
            return self.emit_consumed_operand(part, code);
        }
        if let Some(producer) = self.erased_value_class_box(part) {
            self.emit_value(producer, code);
            return Ty::obj("java/lang/Object");
        }
        self.emit_value(part, code);
        self.value_ty(part)
    }

    /// A generic result read as a nullable value class that stays boxed (`KProperty0<I?>.get()`,
    /// `List<I?>[0]` for `I(val v: Int)`) is already the object a template renders: the box's
    /// `toString` or `null`. kotlinc appends the erased result as it is, so the coercion's
    /// `checkcast` to the box class is dropped. A class whose nullable form is its carrier
    /// (`Z(val v: String)` as `Z?`) is unboxed by the coercion and keeps it.
    fn erased_value_class_box(&self, part: u32) -> Option<u32> {
        let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.ir.expr(part)
        else {
            return None;
        };
        let boxed = type_operand.non_null();
        let slot = self.ir.physical_type(*arg)?;
        (type_operand.is_nullable()
            && self.is_value_class_ty(&boxed)
            && self.value_ty(part) == boxed
            && jvm_is_erased_top(slot)
            && slot.array_elem().is_none())
        .then_some(*arg)
    }

    /// Emit one `invokedynamic` argument, answering the type the recipe takes it at. The bootstrap
    /// takes a reference argument in the slot that produced it: a suspension point's result stays
    /// the erased `Object` the call returns, and a captured `var` its `ObjectRef.element`. The
    /// `StringBuilder` form instead narrows both to the `append` overload of the declared type.
    fn emit_indy_concat_operand(&mut self, concat: u32, part: u32, code: &mut CodeBuilder) -> Ty {
        if self.emit_unsigned_text(concat, part, code) {
            return Ty::String;
        }
        if self
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::JvmIndyTemplateRendersCarrierOfTypeParameter)
        {
            if let Some(carrier) = self.type_parameter_carrier(part) {
                self.emit_value(carrier, code);
                return self.value_ty(carrier);
            }
        }
        let object = Ty::obj("java/lang/Object");
        if let Some(ty) = self.emit_unsigned_type_parameter_box(part, code) {
            return ty;
        }
        let ty = self.value_ty(part);
        if !ty.is_reference() {
            // A generic declaration's result read as a primitive reaches the bootstrap as the box
            // the declaration returns, as kotlinc passes it, with no cast or unboxing.
            if let Some((result, slot)) = self.erased_scalar_result(part) {
                self.emit_value(result, code);
                return slot;
            }
            self.emit_value(part, code);
            return ty;
        }
        if self.emit_erased_suspension_result(part, object, code) {
            return object;
        }
        match *self.ir.expr(part) {
            IrExpr::RefGet { holder, elem } if !self.is_value_class_ty(&elem) => {
                self.emit_shared_cell_read(holder, elem, false, code)
            }
            _ => self.emit_template_part(part, code),
        }
    }

    /// kotlinc compiles a multi-part string template (and a synthesized `toString`) to
    /// `invokedynamic makeConcatWithConstants` when targeting JVM 9+ — a `StringConcatFactory`
    /// bootstrap with a recipe string, `\u{1}` marking each dynamic argument and literal text
    /// inline — or, under `-Xstring-concat=indy`, to `makeConcat` with every part an argument.
    /// Below JVM 9 (and for a part that spills the operand stack, or a recipe that would overflow a
    /// constant) returns `false` so the caller keeps the `StringBuilder` form.
    fn try_emit_indy_concat(&mut self, concat: u32, parts: &[u32], code: &mut CodeBuilder) -> bool {
        const TAG_ARG: char = '\u{1}';
        const TAG_CONST: char = '\u{2}';
        // The reference generator closes a chunk after it reaches 199 slots. Its last operand
        // can take two slots, so a call can use the bootstrap's full 200-slot limit.
        const CHUNK_FLUSH_SLOTS: i32 = 199;
        // JVM 9 = major 53; kotlinc's `-Xstring-concat` default flips to `indy-with-constants` there,
        // unless the invocation selects `inline`.
        let mode = self.expression_modes.string_concat;
        if self.cw.major() < 53 || mode == StringConcatMode::Inline {
            return false;
        }
        let with_constants = mode == StringConcatMode::IndyWithConstants;
        // A branchy part (`v == null ? "null" : …`) and `try`/`catch` expressions merge with the
        // earlier arguments on the stack. One that cannot carry the stack at all (e.g. a suspension
        // or branching spliced inline) is spilled first, which only the `StringBuilder` form models.
        if parts.iter().any(|&part| self.spills_operand_prefix(part)) {
            return false;
        }
        // A `Unit` part is `Unit.INSTANCE` appended as an object. kotlinc builds that with
        // `StringBuilder`, not an `invokedynamic` whose argument descriptor would be `V`.
        if parts.iter().any(|&part| self.value_ty(part) == Ty::Unit) {
            return false;
        }
        // The recipe is itself a string CONSTANT, so it carries whatever code units the literal
        // parts hold — including an unpaired surrogate, which no Rust `String` can spell. A literal
        // carrying a recipe tag would have to move to the constants array — rare; fall back rather
        // than encode it wrong. Literal text too long for one constant keeps the `StringBuilder`
        // form, whose operands are separate literals, as kotlinc's does (KT-47917).
        let mut recipe_bytes = 0usize;
        for &part in parts {
            if let IrExpr::Const(IrConst::String(string)) = self.ir.expr(part) {
                if with_constants {
                    if string
                        .units()
                        .any(|unit| unit == TAG_ARG as u16 || unit == TAG_CONST as u16)
                    {
                        return false;
                    }
                    recipe_bytes += string.units().map(modified_utf8_len).sum::<usize>();
                }
            } else {
                recipe_bytes += 1;
            }
        }
        if recipe_bytes > usize::from(u16::MAX) {
            return false;
        }
        // kotlinc interns constants in instruction order: the operands' entries first, then the
        // call site's, with the recipe (the bootstrap's static argument) before the bootstrap
        // method handle. A template of more than 200 argument slots is built in chunks, each
        // chunk's string leading the next.
        let mut recipe = KtStringBuf::new();
        let mut arg_descs = String::new();
        let mut arg_words = 0i32;
        let mut just_flushed = false;
        for &part in parts {
            just_flushed = false;
            let ty = if let IrExpr::Const(IrConst::String(string)) = self.ir.expr(part) {
                if with_constants {
                    recipe.push_kt(string);
                    continue;
                }
                // Constants enter the generator directly, without visiting their expression line.
                krusty::jvm::string_constant::push_string(string, code, self.cw);
                Ty::String
            } else {
                self.emit_indy_concat_operand(concat, part, code)
            };
            recipe.push(TAG_ARG);
            arg_descs.push_str(&type_descriptor(ty));
            arg_words += slot_words(ty) as i32;
            if arg_words >= CHUNK_FLUSH_SLOTS {
                self.emit_indy_concat_call(mode, &recipe.finish(), &arg_descs, arg_words, code);
                recipe = KtStringBuf::new();
                recipe.push(TAG_ARG);
                arg_descs = "Ljava/lang/String;".to_string();
                arg_words = 1;
                just_flushed = true;
            }
        }
        if !just_flushed {
            self.emit_indy_concat_call(mode, &recipe.finish(), &arg_descs, arg_words, code);
        }
        true
    }

    /// One `invokedynamic` string concatenation over the `arg_words` slots of arguments already on
    /// the stack, typed `arg_descs`.
    fn emit_indy_concat_call(
        &mut self,
        mode: StringConcatMode,
        recipe: &KtString,
        arg_descs: &str,
        arg_words: i32,
        code: &mut CodeBuilder,
    ) {
        let descriptor = format!("({arg_descs})Ljava/lang/String;");
        let (name, bootstrap) = if mode == StringConcatMode::IndyWithConstants {
            let recipe_const = self.cw.const_string_kt(recipe);
            let method_handle = self.cw.method_handle_static(
                "java/lang/invoke/StringConcatFactory",
                "makeConcatWithConstants",
                "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;\
                 Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/invoke/CallSite;",
            );
            (
                "makeConcatWithConstants",
                self.cw.add_bootstrap(method_handle, vec![recipe_const]),
            )
        } else {
            let method_handle = self.cw.method_handle_static(
                "java/lang/invoke/StringConcatFactory",
                "makeConcat",
                "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)\
                 Ljava/lang/invoke/CallSite;",
            );
            (
                "makeConcat",
                self.cw.add_bootstrap(method_handle, Vec::new()),
            )
        };
        let invocation = self.cw.invoke_dynamic(bootstrap, name, &descriptor);
        code.invokedynamic(invocation, arg_words, 1);
    }

    /// Append one string-template part to the `StringBuilder` beneath it. A single-character string
    /// constant appends as a `char` (kotlinc emits `append(C)` with the char constant, not `append(String)`).
    fn append_part(&mut self, concat: u32, part: u32, code: &mut CodeBuilder) {
        // "single character" is one UTF-16 code UNIT — the width of a `Char` — so a supplementary
        // character (two units) stays on the `append(String)` path, as it must.
        let single_unit = if let IrExpr::Const(IrConst::String(string)) = self.ir.expr(part) {
            string.single_unit()
        } else {
            None
        };
        if let Some(unit) = single_unit {
            // A one-unit literal does not open its own line. It stays on the concatenation's
            // line, including when the literal itself is written on a later line.
            code.push_int(unit as i32, self.cw);
            self.mark_expression_start(concat, code);
            self.append_top(Ty::Char, code);
        } else {
            self.append(concat, part, code);
        }
    }

    /// Append a value already on the operand stack (of type `ty`) to a `StringBuilder` beneath it.
    fn append_top(&mut self, ty: Ty, code: &mut CodeBuilder) {
        // A `String` value reaches here either as `Ty::String` or as `Ty::Obj("java/lang/String")` —
        // the latter when its type was parsed from a method-return descriptor (e.g. a classpath call
        // or the data-class `Arrays.toString(field)` wrapper). Both must pick the `append(String)`
        // overload kotlinc uses, not the less-specific `append(Object)`.
        let descriptor = match ty {
            _ if is_string(ty) => "(Ljava/lang/String;)Ljava/lang/StringBuilder;",
            Ty::Int | Ty::Short | Ty::Byte => "(I)Ljava/lang/StringBuilder;",
            Ty::Long => "(J)Ljava/lang/StringBuilder;",
            Ty::Boolean => "(Z)Ljava/lang/StringBuilder;",
            Ty::Char => "(C)Ljava/lang/StringBuilder;",
            Ty::Double => "(D)Ljava/lang/StringBuilder;",
            Ty::Float => "(F)Ljava/lang/StringBuilder;",
            _ => "(Ljava/lang/Object;)Ljava/lang/StringBuilder;",
        };
        let method = self
            .cw
            .methodref("java/lang/StringBuilder", "append", descriptor);
        code.invokevirtual(method, slot_words(ty) as i32, 1);
    }
}

/// The value the value-class pass boxed at `part`: the operand of its `box-impl` call, or of the
/// null-preserving form of one.
fn boxed_carrier(ir: &IrFile, part: u32) -> Option<u32> {
    match ir.expr(part) {
        IrExpr::Call { callee, args, .. } => match (&**callee, args.as_slice()) {
            (Callee::Static { name, .. }, &[carrier]) if name == "box-impl" => Some(carrier),
            _ => None,
        },
        IrExpr::Block {
            stmts,
            value: Some(guard),
        } if ir.jvm_value_class_null_guards.contains(guard) => {
            match (ir.expr(*stmts.first()?), ir.expr(*guard)) {
                (
                    IrExpr::Variable {
                        init: Some(carrier),
                        ..
                    },
                    IrExpr::When { branches, .. },
                ) if branches
                    .last()
                    .is_some_and(|&(_, boxed)| boxed_carrier(ir, boxed).is_some()) =>
                {
                    Some(*carrier)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The parameter type of the `StringBuilder.append` overload [`Emitter::append_top`] selects for a
/// reference of type `ty`.
fn string_builder_slot(ty: Ty) -> Ty {
    if is_string(ty) {
        Ty::String
    } else {
        Ty::obj("java/lang/Object")
    }
}

fn is_string(ty: Ty) -> bool {
    matches!(ty, Ty::String)
        || matches!(ty.kind(), TyKind::Obj(name, _) if name == "java/lang/String" || name == "kotlin/String")
}

/// The `String.valueOf` overload descriptor for a single interpolated value's type (`"$x"`).
fn valueof_desc(ty: Ty) -> &'static str {
    match ty {
        Ty::Int | Ty::Short | Ty::Byte => "(I)Ljava/lang/String;",
        Ty::Long => "(J)Ljava/lang/String;",
        Ty::Float => "(F)Ljava/lang/String;",
        Ty::Double => "(D)Ljava/lang/String;",
        Ty::Boolean => "(Z)Ljava/lang/String;",
        Ty::Char => "(C)Ljava/lang/String;",
        _ => "(Ljava/lang/Object;)Ljava/lang/String;",
    }
}

/// The bytes one UTF-16 code unit takes in a class file's modified UTF-8.
fn modified_utf8_len(unit: u16) -> usize {
    match unit {
        1..=0x7f => 1,
        0 | 0x80..=0x7ff => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use crate::ir_emit::invariant_tests::emit_for_test;
    use crate::ir_emit::EmitRun;
    use krusty::ir::{IrConcatForm, IrConst, IrExpr, IrFile, IrFunction, IrTypeOp};
    use krusty::jvm::classreader::{read_method_code, MethodCode, C};
    use krusty::types::Ty;

    fn template_with_unbox(
        source: Ty,
        op: IrTypeOp,
        target: Ty,
        prefix: bool,
        storage_coercion: bool,
    ) -> IrFile {
        let mut ir = IrFile::default();
        let value = ir.add_expr(IrExpr::GetValue(0));
        let coerced = ir.add_expr(IrExpr::type_op(op, value, target));
        if storage_coercion {
            ir.jvm_storage_coercions.insert(coerced);
        }
        let parts = if prefix {
            let label = ir.add_expr(IrExpr::Const(IrConst::String("x=".into())));
            vec![label, coerced]
        } else {
            vec![coerced]
        };
        let concat = ir.add_expr(IrExpr::StringConcat(parts, IrConcatForm::Template));
        let returned = ir.add_expr(IrExpr::Return(Some(concat)));
        ir.add_fun(IrFunction {
            name: "render".into(),
            params: vec![source],
            ret: Ty::String,
            body: Some(returned),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        ir
    }

    fn invoked_methods(code: &MethodCode) -> Vec<(String, String, String)> {
        let cp = &code.source_cp;
        let utf8 = |index: u16| match cp.get(index as usize) {
            Some(C::Utf8(text)) => Some(text.clone()),
            _ => None,
        };
        let mut methods = Vec::new();
        for window in code.code.windows(3) {
            if matches!(window[0], 0xb6..=0xb9) {
                let index = u16::from_be_bytes([window[1], window[2]]) as usize;
                if let Some(&C::Methodref(class_idx, nat_idx)) = cp.get(index) {
                    if let (Some(&C::Class(name_idx)), Some(&C::NameAndType(m_idx, d_idx))) =
                        (cp.get(class_idx as usize), cp.get(nat_idx as usize))
                    {
                        if let (Some(owner), Some(name), Some(desc)) =
                            (utf8(name_idx), utf8(m_idx), utf8(d_idx))
                        {
                            methods.push((owner, name, desc));
                        }
                    }
                }
            }
        }
        methods
    }

    fn render_invoked_methods(
        source: Ty,
        op: IrTypeOp,
        target: Ty,
        prefix: bool,
        storage_coercion: bool,
        param_desc: &str,
    ) -> Vec<(String, String, String)> {
        let ir = template_with_unbox(source, op, target, prefix, storage_coercion);
        let run = EmitRun::default();
        let classes = emit_for_test(&ir, "TestKt", &run).expect("emitted class");
        let (_, bytes) = classes
            .iter()
            .find(|(name, _)| name == "TestKt")
            .expect("facade class");
        let desc = format!("({param_desc})Ljava/lang/String;");
        let code = read_method_code(bytes, "render", &desc).expect("render code");
        invoked_methods(&code)
    }

    #[test]
    fn sub_int_implicit_unbox_in_string_template_uses_number_int_value() {
        for (target, prefix) in [
            (Ty::Byte, false),
            (Ty::Short, false),
            (Ty::Byte, true),
            (Ty::Short, true),
        ] {
            let methods = render_invoked_methods(
                Ty::obj("java/lang/Object"),
                IrTypeOp::ImplicitCoercion,
                target,
                prefix,
                false,
                "Ljava/lang/Object;",
            );
            let expected = if prefix {
                vec![
                    (
                        "java/lang/StringBuilder".to_string(),
                        "<init>".to_string(),
                        "()V".to_string(),
                    ),
                    (
                        "java/lang/StringBuilder".to_string(),
                        "append".to_string(),
                        "(Ljava/lang/String;)Ljava/lang/StringBuilder;".to_string(),
                    ),
                    (
                        "java/lang/Number".to_string(),
                        "intValue".to_string(),
                        "()I".to_string(),
                    ),
                    (
                        "java/lang/StringBuilder".to_string(),
                        "append".to_string(),
                        "(I)Ljava/lang/StringBuilder;".to_string(),
                    ),
                    (
                        "java/lang/StringBuilder".to_string(),
                        "toString".to_string(),
                        "()Ljava/lang/String;".to_string(),
                    ),
                ]
            } else {
                vec![
                    (
                        "java/lang/Number".to_string(),
                        "intValue".to_string(),
                        "()I".to_string(),
                    ),
                    (
                        "java/lang/String".to_string(),
                        "valueOf".to_string(),
                        "(I)Ljava/lang/String;".to_string(),
                    ),
                ]
            };
            assert_eq!(methods, expected, "{target:?} prefix={prefix}");
        }
    }

    #[test]
    fn wrapper_cast_non_null_and_storage_coercion_keep_byte_or_short_unbox() {
        assert_eq!(
            render_invoked_methods(
                Ty::obj("java/lang/Byte"),
                IrTypeOp::ImplicitCoercion,
                Ty::Byte,
                true,
                false,
                "Ljava/lang/Byte;",
            ),
            vec![
                (
                    "java/lang/StringBuilder".to_string(),
                    "<init>".to_string(),
                    "()V".to_string(),
                ),
                (
                    "java/lang/StringBuilder".to_string(),
                    "append".to_string(),
                    "(Ljava/lang/String;)Ljava/lang/StringBuilder;".to_string(),
                ),
                (
                    "java/lang/Byte".to_string(),
                    "byteValue".to_string(),
                    "()B".to_string(),
                ),
                (
                    "java/lang/StringBuilder".to_string(),
                    "append".to_string(),
                    "(I)Ljava/lang/StringBuilder;".to_string(),
                ),
                (
                    "java/lang/StringBuilder".to_string(),
                    "toString".to_string(),
                    "()Ljava/lang/String;".to_string(),
                ),
            ],
            "concrete Byte wrapper should keep Byte.byteValue:()B",
        );

        assert_eq!(
            render_invoked_methods(
                Ty::obj("java/lang/Object"),
                IrTypeOp::CastNonNull,
                Ty::Byte,
                true,
                false,
                "Ljava/lang/Object;",
            ),
            vec![
                (
                    "java/lang/StringBuilder".to_string(),
                    "<init>".to_string(),
                    "()V".to_string(),
                ),
                (
                    "java/lang/StringBuilder".to_string(),
                    "append".to_string(),
                    "(Ljava/lang/String;)Ljava/lang/StringBuilder;".to_string(),
                ),
                (
                    "kotlin/jvm/internal/Intrinsics".to_string(),
                    "checkNotNull".to_string(),
                    "(Ljava/lang/Object;Ljava/lang/String;)V".to_string(),
                ),
                (
                    "java/lang/Byte".to_string(),
                    "byteValue".to_string(),
                    "()B".to_string(),
                ),
                (
                    "java/lang/StringBuilder".to_string(),
                    "append".to_string(),
                    "(I)Ljava/lang/StringBuilder;".to_string(),
                ),
                (
                    "java/lang/StringBuilder".to_string(),
                    "toString".to_string(),
                    "()Ljava/lang/String;".to_string(),
                ),
            ],
            "non-null cast should keep Byte.byteValue:()B",
        );

        assert_eq!(
            render_invoked_methods(
                Ty::obj("java/lang/Object"),
                IrTypeOp::ImplicitCoercion,
                Ty::Short,
                false,
                true,
                "Ljava/lang/Object;",
            ),
            vec![
                (
                    "java/lang/Number".to_string(),
                    "shortValue".to_string(),
                    "()S".to_string(),
                ),
                (
                    "java/lang/String".to_string(),
                    "valueOf".to_string(),
                    "(I)Ljava/lang/String;".to_string(),
                ),
            ],
            "storage coercion should keep Number.shortValue:()S",
        );
    }
}
