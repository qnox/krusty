//! The subclass an enum entry with a body becomes.
//!
//! `Enum$ENTRY extends Enum`: a package-private `final` class whose one constructor takes the
//! constant's name and ordinal and calls the enum's constructor with the constant's arguments,
//! plus the entry's overriding methods.

use super::bridge_emission::emit_bridges;
use super::frame_map::FrameKey;
use super::synth_debug_tables::{attach_synth_debug_tables, PrimaryConstructorDebug};
use super::*;

#[cfg(test)]
mod tests;

/// Emit a synthesized enum-entry subclass (`Enum$ENTRY extends Enum`) for an entry with a body: a
/// package-private `final` class with one constructor `(String name, int ordinal)V` that evaluates
/// the constant's arguments and calls the enum's constructor with them, plus the entry's overriding
/// methods.
pub(super) fn emit_enum_entry_subclass(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    facade: &str,
    env: &EmitEnv,
    opts: &EmitOptions,
) -> Vec<u8> {
    let superclass = c.superclass();
    let fq_name = c.fq_name();
    let signature_formatter = JvmSignatureFormatter::new(ir, env);
    let mut cw = new_registered_writer(env, &fq_name, &superclass, opts);
    cw.set_access(0x0010 | 0x0020); // FINAL | SUPER (package-private)

    delegated_property_array::declare(env, c.fq_name, &mut cw);
    // Entry-body PROPERTIES are private backing fields (read via synthesized getters, like kotlinc).
    for (field_index, field) in c.fields.iter().enumerate() {
        let acc = 0x0002 | if field.is_final() { 0x0010 } else { 0 };
        let type_parameter = ir
            .field_signatures(&fq_name)
            .and_then(|signatures| signatures.iter().find(|(name, _)| *name == field.name))
            .map(|(_, parameter)| parameter.as_str())
            .or(field.type_param.as_deref());
        let signature = signature_formatter
            .for_field(c, &field.name)
            .field_signature(
                &field.ty,
                type_parameter,
                field_visibility::backs_var_property(c, field_index),
            )
            .filter(|_| !field.is_property_delegate());
        let field_ann = field_visibility::publishes_field_nullability(c, field_index)
            .then(|| declared_field_annotation(ir, c, field_index))
            .flatten();
        cw.add_field_late_sig(
            acc,
            &field.name,
            &ir_type_desc(&field.ty),
            signature.as_deref(),
            None,
            field_ann,
        );
        if let Some(annotations) = c.field_annotations.iter().find(|a| a.field == field.name) {
            cw.set_last_late_field_annotations(&annotations.annotations);
        }
    }

    // Constructor: `(String, int)V` → `super(name, ordinal, <the constant's arguments>)`, then the
    // property initializers (`this.<prop> = <init>`, from `init_body`). The enum's constructors
    // are private, so the call goes through its `$default` overload when the constant omits an
    // argument and through the marker accessor otherwise, as any subclass's `super(…)` does.
    let enum_prefix = [Ty::String, Ty::Int];
    let ctor_desc = method_descriptor(&enum_prefix, Ty::Unit);
    let prefix_words: u16 = enum_prefix.iter().map(|ty| slot_words(*ty)).sum();
    // kotlinc visits the name, descriptor and signature before the body's constants.
    cw.reserve_method_name("<init>");
    cw.reserve_descriptor(&ctor_desc);
    // Its only parameters are the enum's synthetic `(name, ordinal)` prefix, so the generic
    // `Signature` has no source parameters.
    let ctor_signature = super::constructor_signatures::enum_entry_constructor_signature(
        &signature_formatter,
        &[],
        &[],
    );
    if let Some(signature) = &ctor_signature {
        cw.reserve_descriptor(signature);
    }
    // The constructor maps to its entry's line: the superclass call is a constructor call at the
    // entry's offsets, so, as for any constructor call, its arguments mark their own lines and the
    // entry's line goes back into effect for the default-argument operands and the call itself.
    let entry_line = ir
        .class_id_by_name(c.superclass)
        .and_then(|enum_class| {
            ir.classes[enum_class as usize]
                .enum_entries
                .iter()
                .find(|entry| entry.subclass == Some(c.fq_name))
        })
        .map_or(0, |entry| entry.decl_line);
    let mark_entry = |code: &mut CodeBuilder| {
        if entry_line != 0 {
            code.mark_line(entry_line);
        }
    };
    let mut ctor = CodeBuilder::new(1 + prefix_words);
    let mut store_lines = initializer_lines::ConstructorInitializerLines::default();
    // Where the initializers write a line again after an inlined body, which the table keeps.
    let mut restored_lines = Vec::new();
    mark_entry(&mut ctor);
    let ctor_max = {
        let mut e = Emitter::new(
            ir,
            &mut cw,
            env,
            EmitterOwner {
                static_owner: Some(StaticOwner::Class(c.fq_name)),
                owner: &fq_name,
                facade,
            },
            Ty::Unit,
            c.super_arg_prelude
                .iter()
                .chain(&c.super_args)
                .copied()
                .chain(c.init_body),
        );
        e.this_uninitialized = true;
        e.regeneration_site = Some(super::bytecode_inline_call::RegenerationSite::constructor(
            &ctor_desc,
            super::metadata_policy::in_public_inline_scope(ir, c.enclosure),
            env.signature_symbols,
        ));
        // Inline code in the constructor declares its locals in it, as in any method.
        e.record_locals = true;
        let receiver = e.frame.enter(FrameKey::Receiver, Ty::obj_name(c.fq_name));
        e.slots.insert(0, (receiver, Ty::obj_name(c.fq_name))); // `this`
        for (index, &ty) in enum_prefix.iter().enumerate() {
            e.frame.enter(FrameKey::Parameter(index as u16), ty);
        }
        e.with_implicit_callable_scope(|e| {
            for &statement in &c.super_arg_prelude {
                e.emit(statement, &mut ctor);
            }
            e.emit_constructor_delegation_arguments(
                &c.super_args,
                &c.super_ctor_params,
                &enum_prefix,
                None,
                &mut ctor,
            );
        });
        let mut super_params = enum_prefix.to_vec();
        super_params.extend(jvm_tys(&c.super_ctor_params));
        let super_defaults = ir
            .super_constructor_default_arguments
            .get(&c.fq_name_id())
            .map(Vec::as_slice)
            .unwrap_or_default();
        let marker = Ty::obj("kotlin/jvm/internal/DefaultConstructorMarker");
        if !super_defaults.is_empty() {
            mark_entry(&mut ctor);
            for mask in constructor_default_masks(super_defaults, c.super_ctor_params.len(), 0) {
                ctor.push_int(mask, e.cw);
                super_params.push(Ty::Int);
            }
            ctor.aconst_null();
            super_params.push(marker);
            // The entry takes a nullable value class it defaults as the box.
            super::constructor_defaults::box_entry_parameters(
                ir,
                (c.superclass, c.super_ctor.ordinal),
                enum_prefix.len(),
                &mut super_params[..enum_prefix.len() + c.super_ctor_params.len()],
            );
        } else if super::constructor_accessors::reached_through_accessor(
            c.super_ctor,
            Some(c.fq_name_id()),
            c.superclass,
        ) {
            ctor.aconst_null();
            super_params.push(marker);
        }
        let super_init = e.cw.methodref(
            &superclass,
            "<init>",
            &method_descriptor(&super_params, Ty::Unit),
        );
        let argw: i32 = super_params.iter().map(|t| slot_words(*t) as i32).sum();
        mark_entry(&mut ctor);
        ctor.invokespecial(super_init, argw, 0);
        e.this_uninitialized = false;
        if let Some(init_body) = c.init_body {
            e.constructor_initializer_class = ir.class_id_by_name(c.fq_name);
            e.render_initializer_boundaries = true;
            let marks_before = ctor.line_marks().len();
            e.emit_constructor_init_body(c, init_body, &mut ctor, &mut store_lines);
            e.render_initializer_boundaries = false;
            initializer_lines::record_initializer_lines(
                &ctor,
                marks_before,
                (&mut Vec::new(), &mut restored_lines),
            );
            mark_entry(&mut ctor);
        }
        e.frame.max()
    };
    let mut ctor_lines: Vec<(u16, u32)> = ctor
        .line_marks()
        .iter()
        .map(|&(pc, line)| (pc, u32::from(line)))
        .collect();
    // A property's store opens on its line ahead of its receiver.
    ctor_lines.extend_from_slice(store_lines.entries());
    ctor_lines.sort_by_key(|&(pc, _)| pc);
    // The caller's line written again after an inlined body stays beside an equal entry.
    let restored = ctor
        .inlined_line_marks()
        .map(|(pc, line)| (pc, u32::from(line)))
        .collect::<Vec<_>>();
    ctor_lines.dedup_by(|next, prev| {
        next == prev
            || next.1 == prev.1 && !restored.contains(next) && !restored_lines.contains(&next.0)
    });
    ctor.ret_void();
    ctor.ensure_locals(ctor_max);
    ctor.link();
    if !env.run.add_method_sig(
        &mut cw,
        0x0000,
        "<init>",
        &ctor_desc,
        &ctor,
        ctor_signature.as_deref(),
    ) {
        return env.run.finish_class(cw);
    }
    // The constructor maps to its entry's line and lists the receiver and the enum prefix.
    let locals = [
        ("this".to_string(), format!("L{fq_name};"), 0),
        (
            "$enum$name".to_string(),
            "Ljava/lang/String;".to_string(),
            1,
        ),
        ("$enum$ordinal".to_string(), "I".to_string(), 2),
    ];
    let body_locals = constructor_initialization::sized_local_entries(&ctor);
    cw.reserve_ranged_local_names(&body_locals);
    cw.set_method_debug("<init>", &ctor_desc, None, &locals);
    cw.prepend_ranged_locals("<init>", &ctor_desc, &body_locals);
    cw.set_method_lines("<init>", &ctor_desc, &ctor_lines);

    // Source properties own both their default and custom accessors, so neither can overtake
    // another declaration. Use the same member schedule and emitter as ordinary classes.
    let markers = member_schedule::property_annotation_marker_fids(ir, c);
    let members = ScheduledMemberEmission {
        ir,
        class: c,
        fq_name: &fq_name,
        facade,
        signature_formatter: &signature_formatter,
        param_assertions: opts.param_assertions,
        env,
        markers: &markers,
        byte_parity: true,
        owner_prefix: &OwnerConstructorPrefix::none(),
    };
    for member in source_ordered_members(ir, c, None, Some(env.super_accessors)) {
        emit_scheduled_member(&members, member, &mut cw);
    }
    // Entry-body override edges are checked and frozen in Pass 1 like ordinary class overrides.
    // Their anonymous subclass still needs the JVM descriptor adapters derived from those edges
    // (for example `apply(Object)` forwarding to `apply(String)`).
    emit_bridges(ir, c, &mut cw, env);
    static_accessors::emit(
        ir,
        env.run,
        &env.run.static_accessor_plan.borrow(),
        StaticOwner::Class(c.fq_name),
        facade,
        static_accessors::class_declaration_line(c),
        &mut cw,
    );
    delegated_property_array::add_initializer(ir, env, c, &fq_name, facade, &mut cw);
    attach_synth_debug_tables(
        ir,
        env.override_results,
        c,
        &mut cw,
        opts.param_assertions,
        PrimaryConstructorDebug::default(),
    );
    function_debug::attach_declared_method_debug(ir, env.override_results, c, &mut cw);
    if let Some(m) = opts
        .emit_class_metadata
        .then(|| build_class_metadata(ir, c, opts, env))
        .flatten()
    {
        cw.set_kotlin_metadata(m.k, m.stamp, m.xi, &m.d1, &m.d2);
    }
    env.run.finish_class(cw)
}
