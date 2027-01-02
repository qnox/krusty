//! JVM emission of a primary constructor's `super(…)` delegation.
//!
//! kotlinc builds the primary constructor's delegating call at the declaration's start, annotations
//! included, so its operands mark their own lines and the call itself is back on that line. The
//! placeholders of omitted defaults, the mask words and their marker belong to the call as well;
//! the marker of a private constructor's accessor has no position of its own.

use super::*;

impl Emitter<'_> {
    /// Push the delegation's prelude and operands and call the superclass constructor, recording
    /// its line entries (including restored inlined lines) for the primary constructor's table.
    pub(super) fn emit_primary_super_call(
        &mut self,
        c: &IrClass,
        superclass: &str,
        ctor: &mut CodeBuilder,
        ctor_lines: &mut Vec<(u16, u32)>,
        ctor_restored_lines: &mut Vec<u16>,
    ) {
        let marks_before = ctor.line_marks().len();
        // The table already opens on the delegation's line; an operand on that line adds no entry.
        let delegation_line = c.primary_delegation_line();
        if let Some(line) = delegation_line {
            ctor.mark_line(line);
        }
        // A base whose primary ctor takes a value-class param — or a SEALED base — has a PRIVATE
        // primary. The checker records whether this exact selection is that primary; only then
        // must a subclass `super(…)` reach it through the PUBLIC|SYNTHETIC
        // `(…args, DefaultConstructorMarker)` accessor rather than the inaccessible declaration.
        let (mut super_param_tys, super_accessor) = super_ctor_jvm_tys(self.ir, c);
        // A local superclass takes its captures in its own physical order.
        let super_ctor_params =
            capture_order::physical_for(self.ir, c.superclass, c.super_ctor_params.clone());
        let super_args = capture_order::physical_for(self.ir, c.superclass, c.super_args.clone());
        // kotlinc places a script's delegation operands, but not the call, where the script starts.
        // A script whose template is not on the classpath passes none, so it has no such line.
        let operand_line = (c.is_script && c.decl_start_line != 0 && !super_args.is_empty())
            .then_some(c.decl_start_line);
        self.with_implicit_callable_scope(|emitter| {
            for &statement in &c.super_arg_prelude {
                emitter.emit(statement, ctor);
            }
            emitter.emit_constructor_delegation_arguments(
                &super_args,
                &super_ctor_params,
                &[],
                operand_line,
                ctor,
            );
        });
        // The call is back on the delegation's line after an operand on another, at its first
        // default mask when it has one. The marker an accessor call appends carries no position,
        // so without masks the line returns at the call itself.
        let super_defaults = self
            .ir
            .super_constructor_default_arguments
            .get(&c.fq_name_id())
            .map(Vec::as_slice)
            .unwrap_or_default();
        if let Some(line) = delegation_line.filter(|_| !super_defaults.is_empty()) {
            ctor.mark_line(line);
        }
        if !super_defaults.is_empty() {
            super_param_tys = jvm_tys(&super_ctor_params);
            let super_prefix_count = self.ir.class_id_by_name(c.superclass).map_or(0, |id| {
                self.ir.classes[id as usize].constructor_prefix_count as usize
            });
            let super_source_count = super_ctor_params
                .len()
                .checked_sub(super_prefix_count)
                .unwrap_or(super_ctor_params.len());
            let mask_shift = super::constructor_defaults::superclass_default_mask_shift(
                self.ir,
                c.fq_name_id(),
                c.superclass,
            );
            for mask in constructor_default_masks(super_defaults, super_source_count, mask_shift) {
                ctor.push_int(mask, self.cw);
                super_param_tys.push(Ty::Int);
            }
            ctor.aconst_null();
            super_param_tys.push(Ty::obj("kotlin/jvm/internal/DefaultConstructorMarker"));
        } else if super_accessor {
            ctor.aconst_null();
        }
        if let Some(line) = delegation_line.filter(|_| super_defaults.is_empty()) {
            ctor.mark_line(line);
        }
        let aw: i32 = super_param_tys.iter().map(|t| slot_words(*t) as i32).sum();
        let super_descriptor = self
            .ir
            .external_super_constructors
            .get(&c.fq_name_id())
            .and_then(|target| target.descriptor.as_deref())
            .map(
                |descriptor| match super_accessor && super_defaults.is_empty() {
                    true => constructor_accessors::accessor_descriptor(descriptor),
                    false => descriptor.to_owned(),
                },
            )
            .unwrap_or_else(|| method_descriptor(&super_param_tys, Ty::Unit));
        let super_init = self.cw.methodref(superclass, "<init>", &super_descriptor);
        ctor.invokespecial(super_init, aw, 0);
        super::initializer_lines::record_initializer_lines(
            ctor,
            marks_before,
            (ctor_lines, ctor_restored_lines),
        );
    }
}

const MARKER_RETURNING_VOID: &str = "Lkotlin/jvm/internal/DefaultConstructorMarker;)V";

/// Whether a dependency superclass constructor delegation targets its `DefaultConstructorMarker`
/// overload without default-argument masks.
pub(super) fn uses_dependency_marker(
    target: Option<&krusty::ir::IrExternalConstructorTarget>,
) -> bool {
    target.is_some_and(|target| {
        !target.default_entry
            && target
                .descriptor
                .as_deref()
                .is_some_and(|descriptor| descriptor.ends_with(MARKER_RETURNING_VOID))
    })
}

fn super_ctor_jvm_tys(ir: &IrFile, c: &IrClass) -> (Vec<Ty>, bool) {
    let mut params = jvm_tys(&capture_order::physical_for(
        ir,
        c.superclass,
        c.super_ctor_params.clone(),
    ));
    let uses_accessor = ir.has_value_class_parameter_delegation(c.fq_name_id(), None)
        || constructor_accessors::reached_through_accessor(
            c.super_ctor,
            Some(c.fq_name_id()),
            c.superclass,
        );
    // A dependency's constructor hidden behind the marker overload is reached the same way: its
    // selected descriptor names the marker.
    let dependency_marker =
        uses_dependency_marker(ir.external_super_constructors.get(&c.fq_name_id()));
    let uses_accessor = uses_accessor || dependency_marker;
    if uses_accessor {
        params.push(Ty::obj("kotlin/jvm/internal/DefaultConstructorMarker"));
    }
    (params, uses_accessor)
}
