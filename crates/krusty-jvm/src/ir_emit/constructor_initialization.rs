//! JVM ordering of primary-constructor initialization work.
//!
//! Interface-delegate expressions run before constructor-property stores, while property
//! initializers and init blocks run after them. Common IR retains the checked field identities;
//! this backend boundary schedules their physical stores without reconstructing source semantics.

use super::*;

fn interface_delegation_storage(ir: &IrFile, class: krusty::ir::ClassId) -> HashSet<u32> {
    ir.checked_classifier_classes
        .iter()
        .filter(|(_, &id)| id == class)
        .flat_map(|(declaration, _)| {
            ir.checked_interface_delegation_fields
                .iter()
                .filter(move |((owner, _), _)| owner == declaration)
                .map(|(_, &field)| field)
        })
        .collect()
}

/// Pull interface-delegation stores out of an initializer. They run before constructor-property
/// stores; everything else keeps its relative order and runs after those stores.
fn partition_interface_delegation(
    ir: &IrFile,
    class: krusty::ir::ClassId,
    fields: &HashSet<u32>,
    expression: krusty::ir::ExprId,
    delegation: &mut Vec<krusty::ir::ExprId>,
    rest: &mut Vec<krusty::ir::ExprId>,
) {
    match ir.expr(expression) {
        IrExpr::Block { stmts, value: None } => {
            let mut inner_delegation = Vec::new();
            let mut inner_rest = Vec::new();
            for &statement in stmts {
                partition_interface_delegation(
                    ir,
                    class,
                    fields,
                    statement,
                    &mut inner_delegation,
                    &mut inner_rest,
                );
            }
            if inner_rest.is_empty() {
                delegation.extend(inner_delegation);
            } else if inner_delegation.is_empty() {
                rest.push(expression);
            } else {
                delegation.extend(inner_delegation);
                rest.extend(inner_rest);
            }
        }
        IrExpr::SetField {
            class: owner,
            index,
            ..
        } if *owner == class && fields.contains(index) => {
            delegation.push(expression);
        }
        _ => rest.push(expression),
    }
}

/// The initializer statements a named object runs in `<clinit>`. Its interface-delegation stores
/// run in the constructor instead, because the delegate is a per-instance field.
pub(super) fn object_static_initializers(
    ir: &IrFile,
    class: krusty::ir::ClassId,
    init_body: krusty::ir::ExprId,
) -> Vec<krusty::ir::ExprId> {
    let fields = interface_delegation_storage(ir, class);
    if fields.is_empty() {
        return vec![init_body];
    }
    let mut delegation = Vec::new();
    let mut rest = Vec::new();
    partition_interface_delegation(ir, class, &fields, init_body, &mut delegation, &mut rest);
    rest
}

impl Emitter<'_> {
    /// Store each primary-constructor parameter that backs a field, unless its store ran before
    /// `super(…)`. kotlinc maps each store to the parameter's own source line, so the pc where it
    /// starts is recorded.
    pub(super) fn store_parameter_fields(
        &mut self,
        class: &krusty::ir::IrClass,
        owner: &str,
        parameter_fields: &[Option<usize>],
        value_tys: &[Ty],
        (code, lines): (&mut CodeBuilder, &mut Vec<(u16, u32)>),
        run: &EmitRun,
    ) {
        for (i, t) in value_tys.iter().enumerate() {
            let Some(field_i) = parameter_fields.get(i).copied().flatten() else {
                continue;
            };
            // The cutoff is semantic constructor metadata, independent of physical ABI names.
            if class
                .pre_super_param_fields
                .iter()
                .any(|&(_, pre_super_field)| pre_super_field as usize == field_i)
            {
                continue;
            }
            let pc = code.bytes.len() as u16;
            if let Some(line) = property_line(self.ir, class, field_i as u32) {
                lines.push((pc, line));
            }
            code.aload(0);
            load(*t, self.slots[&(i as u32 + 1)].0, code);
            let physical_name = instance_field_jvm_name(self.ir, run, class, field_i);
            let fref = self
                .cw
                .fieldref(owner, &physical_name, &type_descriptor(*t));
            code.putfield(fref, slot_words(*t) as i32);
        }
    }

    /// Store the constructor fields marked pre-super: an inner class's enclosing instance and a
    /// local class's captured values, which a superclass argument may read. Keeping this as
    /// ordering metadata avoids interpreting a JVM field name as source semantics. A `putfield` of
    /// the current class's own field on the still-uninitialized `this` is legal per JVMS 4.10.2.4.
    ///
    /// Returns the offset the constructor's first line starts at. Debug metadata consumes the
    /// position emission actually reached: reconstructing it later from constructor parameters,
    /// constant-pool widths, or assertion policy makes a semantic description masquerade as
    /// bytecode layout and can point inside an opcode.
    /// Store the constructor fields marked pre-super (`this$0` for inner classes, captured
    /// values for local classes) and emit the `super(…)` delegation, returning `(debug_start,
    /// ctor_lines)`. Keeping prologue emission together preserves exact bytecode offsets without
    /// growing `ir_emit`.
    pub(super) fn ctor_prologue(
        &mut self,
        class: &krusty::ir::IrClass,
        superclass: &str,
        param_tys: &[Ty],
        code: &mut CodeBuilder,
        (ctor_lines, ctor_restored_lines): (&mut Vec<(u16, u32)>, &mut Vec<u16>),
    ) -> u16 {
        let owner = self.owner.to_string();
        let (debug_start, pre_super_lines) =
            self.emit_pre_super_field_stores(class, &owner, param_tys, code);
        ctor_lines.extend(pre_super_lines);
        self.emit_primary_super_call(class, superclass, code, ctor_lines, ctor_restored_lines);
        u16::try_from(debug_start).expect("a JVM method body fits in u16")
    }

    pub(super) fn emit_pre_super_field_stores(
        &mut self,
        class: &krusty::ir::IrClass,
        owner: &str,
        param_tys: &[Ty],
        code: &mut CodeBuilder,
    ) -> (usize, Vec<(u16, u32)>) {
        let mut debug_start = code.bytes.len();
        let marks_before = code.line_marks().len();
        // Stored in the order the constructor takes them, a local class's captures physically.
        let mut stores = class.pre_super_param_fields.clone();
        stores.sort_by_key(|&(param_i, _)| super::capture_order::position(self.ir, class, param_i));
        for (param_i, field_i) in stores {
            let param_i = param_i as usize;
            let provenance = class
                .ctor_args
                .get(param_i)
                .map(|argument| argument.provenance);
            // An inner class's enclosing-instance store carries the primary constructor's own
            // line ahead of `super(…)` (which sits on the declaration's start line, annotations
            // included); a local class's captured values are stored without a line.
            if provenance == Some(krusty::ir::IrCtorParameterProvenance::EnclosingInstance) {
                let store_line = super::primary_constructor_line(self.ir, class);
                if store_line != 0 {
                    code.mark_line(store_line);
                }
            }
            let field = &class.fields[field_i as usize];
            // The parameter's slot is where the constructor entered it, in its physical position.
            let param_slot = self.slots[&(param_i as u32 + 1)].0;
            code.aload(0);
            load(param_tys[param_i], param_slot, code);
            let physical_name = instance_field_jvm_name(self.ir, self.run, class, field_i as usize);
            let field_ref = self.cw.fieldref(
                owner,
                &physical_name,
                &type_descriptor(jvm_value_ty(&field.ty)),
            );
            code.putfield(field_ref, slot_words(field.ty) as i32);
            if class.is_local_class
                && provenance != Some(krusty::ir::IrCtorParameterProvenance::EnclosingInstance)
            {
                debug_start = code.bytes.len();
            }
        }
        let lines = code.line_marks()[marks_before..]
            .iter()
            .map(|&(pc, line)| (pc, u32::from(line)))
            .collect();
        (debug_start, lines)
    }

    /// Emit interface-delegation stores and return the initializer statements that still run after
    /// constructor-property parameters are stored.
    pub(super) fn emit_interface_delegation_initializers(
        &mut self,
        class: krusty::ir::ClassId,
        code: &mut CodeBuilder,
        (lines, restored_lines): (&mut Vec<(u16, u32)>, &mut Vec<u16>),
    ) -> Vec<krusty::ir::ExprId> {
        let ir_class = &self.ir.classes[class as usize];
        let Some(init_body) = ir_class.init_body else {
            return Vec::new();
        };
        let is_static_storage = static_storage(self.ir, ir_class);
        let fields = interface_delegation_storage(self.ir, class);
        if fields.is_empty() {
            return if is_static_storage {
                Vec::new()
            } else {
                vec![init_body]
            };
        }
        let mut delegation = Vec::new();
        let mut rest = Vec::new();
        partition_interface_delegation(
            self.ir,
            class,
            &fields,
            init_body,
            &mut delegation,
            &mut rest,
        );
        let marks_before = code.line_marks().len();
        self.with_implicit_callable_scope(|emitter| {
            for statement in delegation {
                emitter.emit(statement, code);
            }
        });
        super::initializer_lines::record_initializer_lines(
            code,
            marks_before,
            (lines, restored_lines),
        );
        if is_static_storage {
            rest.clear();
        }
        rest
    }

    /// Emit initializer statements left after interface delegation. Source lines are the marks
    /// emission writes; the constructor copies those into its curated line table.
    pub(super) fn emit_initializer_statements(
        &mut self,
        statements: &[krusty::ir::ExprId],
        code: &mut CodeBuilder,
    ) {
        for &statement in statements {
            self.emit(statement, code);
        }
    }
}

/// The named locals of `code` that have a length, as the constructor's debug table lists them.
pub(super) fn sized_local_entries(code: &CodeBuilder) -> Vec<(u16, u16, u16, String, String)> {
    code.named_local_entries()
        .iter()
        .filter_map(|&(start, length, slot, ref name, ref desc)| {
            length.map(|length| (start, length, slot, name.clone(), desc.clone()))
        })
        .collect()
}
