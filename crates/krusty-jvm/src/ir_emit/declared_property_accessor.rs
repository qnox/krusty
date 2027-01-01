//! A declared property's synthesized accessors: its default getter and setter.

use super::*;
use crate::declared_type_nullability::declared_annotation;

/// The class whose property accessors are emitted, with what their bodies and signatures need.
pub(super) struct AccessorOwner<'a> {
    pub(super) ir: &'a IrFile,
    pub(super) class: &'a krusty::ir::IrClass,
    pub(super) fq_name: &'a str,
    pub(super) formatter: &'a JvmSignatureFormatter<'a>,
    pub(super) param_assertions: bool,
    pub(super) env: &'a EmitEnv<'a>,
}

pub(crate) struct EmittedAccessorSignature {
    pub(crate) name: String,
    pub(crate) descriptor: String,
}

/// The exact default accessor the property declaration claims for `property` on `side`.
///
/// A source-written accessor already occupies its method slot and is represented by its IR
/// function instead. The declaration still claims this physical slot when another generated
/// method already occupies it: declaration-clash validation must diagnose that collision before
/// emission suppresses a duplicate classfile method.
pub(crate) fn declared_signature(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    property: &krusty::ir::IrProperty,
    side: PropertyAccessorSide,
    override_results: &crate::override_results::OverrideResults,
) -> Option<EmittedAccessorSignature> {
    if property.is_private
        || is_hidden_underlying(class, property)
        || is_jvm_field(class, &property.name)
        || (matches!(side, PropertyAccessorSide::Setter) && property.has_private_default_setter())
    {
        return None;
    }
    let field = class.fields.get(property.backing_field? as usize)?;
    let property_index = class
        .properties
        .iter()
        .position(|declared| std::ptr::eq(declared, property))?;
    let property_index = u32::try_from(property_index).expect("too many class properties");
    let accessor_jt = declared_property_accessor_jvm(ir, class, property_index, field);
    let realized = ir.jvm_property_accessor_names(class.fq_name, property_index);
    let (name, descriptor) = match side {
        PropertyAccessorSide::Getter => {
            let getter_jt = if override_results.boxes_member_property(class.fq_name, property_index)
            {
                jvm_declared_ty(&Ty::nullable(property.ty))
            } else {
                accessor_jt
            };
            (
                realized
                    .getter
                    .unwrap_or_else(|| krusty::names::property_getter_name(&property.name)),
                format!("(){}", type_descriptor(getter_jt)),
            )
        }
        PropertyAccessorSide::Setter if property.is_var => (
            realized
                .setter
                .unwrap_or_else(|| krusty::names::property_setter_name(&property.name)),
            format!("({})V", type_descriptor(accessor_jt)),
        ),
        PropertyAccessorSide::Setter => return None,
    };
    Some(EmittedAccessorSignature { name, descriptor })
}

/// A value class's underlying property that is not public. Every read of it reaches the carrier
/// (`unbox-impl` on a box), so kotlinc declares no getter for it.
pub(super) fn is_hidden_underlying(
    class: &krusty::ir::IrClass,
    property: &krusty::ir::IrProperty,
) -> bool {
    class.is_value
        && property.backing_field == Some(0)
        && property.visibility == krusty::types::Visibility::Internal
}

/// The default accessor the class writer can emit without duplicating an existing method slot.
fn emitted_signature(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    property: &krusty::ir::IrProperty,
    side: PropertyAccessorSide,
    override_results: &crate::override_results::OverrideResults,
) -> Option<EmittedAccessorSignature> {
    let written_accessor = match side {
        PropertyAccessorSide::Getter => property.getter,
        PropertyAccessorSide::Setter => property.setter,
    };
    if written_accessor.is_some() {
        return None;
    }
    let signature = declared_signature(ir, class, property, side, override_results)?;
    let occupied = class.methods.iter().any(|&fid| {
        let function = &ir.functions[fid as usize];
        function.name == signature.name
            && function_descriptor(ir, override_results, fid) == signature.descriptor
    });
    (!occupied).then_some(signature)
}

/// Emit `property`'s synthesized accessor on `side`, unless the class declares that accessor itself.
pub(super) fn emit(
    owner: &AccessorOwner<'_>,
    property: &krusty::ir::IrProperty,
    side: PropertyAccessorSide,
    cw: &mut ClassWriter,
) {
    let AccessorOwner {
        ir,
        class: c,
        fq_name,
        formatter,
        param_assertions,
        env,
    } = *owner;
    let Some(planned) = emitted_signature(ir, c, property, side, env.override_results) else {
        return;
    };
    let field_index = property
        .backing_field
        .expect("a planned declared property accessor has backing storage");
    let Some(field) = c.fields.get(field_index as usize) else {
        return;
    };
    let signatures = accessor_generic_signatures(ir, c, field, formatter);
    let lateinit_end = lateinit_end_line(property, field);
    let field_jt = jvm_value_ty(&field.ty);
    let field_desc = type_descriptor(field_jt);
    let Some(property_index) = c
        .properties
        .iter()
        .position(|declared| std::ptr::eq(declared, property))
    else {
        return;
    };
    let property_index = u32::try_from(property_index).expect("too many class properties");
    let accessor_jt = declared_property_accessor_jvm(ir, c, property_index, field);
    // A scalar getter result over a reference-returning overridden getter is the wrapper; the
    // setter keeps taking the scalar (see `jvm::override_results`).
    let boxed_getter = env
        .override_results
        .boxes_member_property(c.fq_name, property_index);
    let getter_jt = if boxed_getter {
        jvm_declared_ty(&Ty::nullable(property.ty))
    } else {
        accessor_jt
    };
    // Only an `open`/`override` PROPERTY's accessor is overridable — a plain `val` on an open
    // class keeps its FINAL accessor (kotlinc: `open class Engine(val name: String)` emits
    // `public final getName()`); Kotlin rejects overriding a non-open property, so the flag is
    // safe. Interface accessors stay non-final (their default bodies dispatch virtually).
    let overridable = property.is_open || c.is_interface;
    // A named object's `@JvmStatic` accessor is a `static` method of the object: no receiver
    // occupies slot 0, and the value parameter of a setter takes it.
    let jvm_static = super::jvm_static_members::singleton_static_accessor(c, property, side);
    let receiver_slots = u16::from(!jvm_static);
    let static_flag = if jvm_static {
        krusty::jvm::classfile::ACC_STATIC
    } else {
        0
    };
    if matches!(side, PropertyAccessorSide::Getter) {
        let getter = &planned.name;
        let getter_desc = &planned.descriptor;
        // Visit the method header before constructing its code. This is especially observable for a
        // setter guard (`<set-?>`) and for a generic accessor Signature.
        let sig = &signatures.getter;
        // The header interns the declared type's annotation, so a bare type-parameter property
        // classifies by that occurrence exactly as its field does (`T : Cargo` and `T & Any` are
        // `@NotNull`, `T?` is `@Nullable`, a nullable-bounded `T` is unannotated).
        let getter_ann = declared_annotation(ir, property.ty, getter_jt);
        let annotations = &property.accessor_annotations.getter;
        cw.reserve_method_pool_with_annotations(
            getter,
            getter_desc,
            sig.as_deref(),
            &getter_ann.into_iter().collect::<Vec<_>>(),
            annotations,
            &[],
        );
        let mut g = CodeBuilder::new(receiver_slots);
        if let Some((_, start)) = lateinit_end {
            g.mark_line(own_accessor_line(property.accessor_lines.getter, start));
        }
        let physical_name = instance_field_jvm_name(ir, env.run, c, field_index as usize);
        let fref = cw.fieldref(fq_name, &physical_name, &field_desc);
        if static_storage(ir, c) {
            g.getstatic(fref, slot_words(field_jt) as i32);
        } else {
            g.aload(0);
            g.getfield(fref, slot_words(field_jt) as i32);
        }
        // kotlinc's `LateinitLowering` getter: return the value, or throw and then return the
        // throw's coerced `Unit` result (`aconst_null`, or `Unit.INSTANCE` for an `Object` slot).
        // That return sits on the declaration's last line, so a multi-line declaration gives the
        // getter two.
        if field.is_lateinit() {
            g.dup();
            let missing = g.new_label();
            g.ifnull(missing);
            emit_backing_field_read_adaptation(ir, cw, &mut g, property, field_jt, getter_jt);
            emit_return(getter_jt, &mut g);
            g.bind(missing);
            g.pop();
            g.push_string(&field.name, cw);
            let m = cw.methodref(
                "kotlin/jvm/internal/Intrinsics",
                "throwUninitializedPropertyAccessException",
                "(Ljava/lang/String;)V",
            );
            g.invokestatic(m, 1, 0);
            if let Some((end, _)) = lateinit_end {
                g.mark_line(end);
            }
            super::field_read::push_uninitialized_lateinit_result(
                &type_descriptor(getter_jt),
                &mut g,
                cw,
            );
            emit_return(getter_jt, &mut g);
        } else {
            emit_backing_field_read_adaptation(ir, cw, &mut g, property, field_jt, getter_jt);
            emit_return(getter_jt, &mut g);
        }
        g.ensure_locals(receiver_slots);
        g.link();
        let access = default_accessor_access(property.visibility, overridable)
            | static_flag
            | super::method_access::annotated_method_modifiers(Some(annotations));
        cw.add_method_sig(access, getter, getter_desc, &g, sig.as_deref());
        super::function_annotations::emit_declared(cw, annotations, getter, getter_desc);
        cw.set_method_nullability(getter, getter_desc, getter_ann, &[]);
        seed_accessor_locals(c, fq_name, cw);
    }
    if matches!(side, PropertyAccessorSide::Setter) && property.is_var {
        let setter = &planned.name;
        let setter_desc = &planned.descriptor;
        {
            let sig = &signatures.setter;
            let setter_ann = declared_annotation(ir, property.ty, accessor_jt);
            let annotations = &property.accessor_annotations.setter;
            let parameter_annotations =
                std::slice::from_ref(&property.accessor_annotations.setter_parameter);
            let (visible, invisible) =
                krusty::jvm::classfile::split_declaration_annotations(&parameter_annotations[0]);
            let parameter_types = visible
                .iter()
                .chain(&invisible)
                .map(|annotation| format!("L{};", annotation.internal))
                .collect::<Vec<_>>();
            let pool_types = parameter_types
                .iter()
                .map(String::as_str)
                .chain(setter_ann)
                .collect::<Vec<_>>();
            let access = default_accessor_access(property.setter_visibility, overridable)
                | static_flag
                | super::method_access::annotated_method_modifiers(Some(annotations));
            let reflected = crate::method_parameters::default_property_setter(
                setter,
                access,
                env.java_parameters,
            );
            cw.reserve_method_pool_with_annotations(
                setter,
                setter_desc,
                sig.as_deref(),
                &pool_types,
                annotations,
                reflected.as_slice(),
            );
            // `<set-?>` is the setter value parameter's JVM debug name even when no non-null guard
            // uses it as a String constant. Its UTF8 belongs to this method's header/debug window,
            // before the following declared member.
            cw.seed_utf8("<set-?>");
            let words = slot_words(accessor_jt);
            let mut st = CodeBuilder::new(receiver_slots + words);
            // kotlinc guards a non-null REFERENCE setter parameter, naming it `<set-?>`. A primitive
            // cannot be null, and neither is a type parameter that admits null (an unbounded `<T>` is
            // `Any?`); a NON-null-bounded one (`<T : Cargo>`) is guarded like any other reference.
            let guarded = param_assertions
                && accessor_jt.is_reference()
                && !property.ty.is_nullable()
                && is_nonnull_reference_field(ir, field.ty);
            if guarded {
                st.aload(receiver_slots);
                st.push_string("<set-?>", cw);
                let m = cw.methodref(
                    "kotlin/jvm/internal/Intrinsics",
                    "checkNotNullParameter",
                    "(Ljava/lang/Object;Ljava/lang/String;)V",
                );
                st.invokestatic(m, 2, 0);
            }
            // A written setter begins at its annotation/modifier prefix. A multiline bodyless
            // setter returns on its `set` header; a lateinit setter returns on the whole property's
            // last line, matching kotlinc's LateinitLowering.
            let setter_start = if property.accessor_lines.setter != 0 {
                Some(property.accessor_lines.setter)
            } else {
                lateinit_end.map(|(_, start)| start)
            };
            if let Some(start) = setter_start {
                st.mark_line(start);
            }
            let statics_storage = static_storage(ir, c);
            if !statics_storage {
                st.aload(0);
            }
            load(accessor_jt, receiver_slots, &mut st);
            emit_backing_field_write_adaptation(ir, cw, &mut st, property, accessor_jt, field_jt);
            let physical_name = instance_field_jvm_name(ir, env.run, c, field_index as usize);
            let fref = cw.fieldref(fq_name, &physical_name, &field_desc);
            if statics_storage {
                st.putstatic(fref, slot_words(field_jt) as i32);
            } else {
                st.putfield(fref, slot_words(field_jt) as i32);
            }
            let setter_end = lateinit_end.map(|(end, _)| end).or((property
                .accessor_lines
                .setter_end
                != 0)
                .then_some(property.accessor_lines.setter_end));
            if let Some(end) = setter_end {
                st.mark_line(end);
            }
            st.ret_void();
            st.ensure_locals(receiver_slots + words);
            st.link();
            cw.add_method_sig(access, setter, setter_desc, &st, sig.as_deref());
            cw.set_method_parameters(setter, setter_desc, reflected.as_slice());
            cw.set_method_nullability(setter, setter_desc, None, &[setter_ann]);
            cw.set_method_param_annotations(setter, setter_desc, parameter_annotations);
            super::function_annotations::emit_declared(cw, annotations, setter, setter_desc);
            seed_accessor_locals(c, fq_name, cw);
        }
    }
}

/// The generic `Signature`s of the accessors of the property stored in `field` of `class`.
pub(super) fn accessor_generic_signatures(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    field: &krusty::ir::IrField,
    formatter: &JvmSignatureFormatter<'_>,
) -> JvmPropertySignatures {
    let type_parameter = ir
        .field_signatures(&class.fq_name())
        .and_then(|signatures| {
            signatures
                .iter()
                .find(|(name, _)| *name == field.name)
                .map(|(_, parameter)| parameter.as_str())
        })
        .or(field.type_param.as_deref());
    property_jvm_signatures(&formatter.for_class(class), &field.ty, type_parameter)
}

/// The last line of a lateinit declaration that spans more than its first line, with that first
/// line: the generated accessors' throw path and setter return sit on the last one.
fn lateinit_end_line(
    property: &krusty::ir::IrProperty,
    field: &krusty::ir::IrField,
) -> Option<(u32, u32)> {
    let end = property.accessor_lines.declaration_end;
    (field.is_lateinit() && property.decl_line != 0 && end > property.decl_line)
        .then_some((end, property.decl_line))
}

/// A written accessor's own line, else the property's.
fn own_accessor_line(written: u32, property: u32) -> u32 {
    if written != 0 {
        written
    } else {
        property
    }
}

/// JVM type exposed by a synthesized property accessor. The value-class pass stamps the exact
/// mangled getter only when this property's own type uses its erased field carrier. Consume that
/// decision directly; emission must not repeat classifier/value-class lookup. An explicit backing
/// field with a narrower type does not otherwise change the property's public descriptor.
pub(super) fn declared_property_accessor_jvm(
    ir: &IrFile,
    class: &krusty::ir::IrClass,
    property: u32,
    field: &krusty::ir::IrField,
) -> Ty {
    let realized =
        ir.jvm_property_accessor_name(class.fq_name, property, krusty::ir::JvmAccessorSide::Getter);
    let property = &class.properties[property as usize];
    let semantic = if realized.is_some() {
        field.ty
    } else {
        stored_value_ty(property.ty)
    };
    jvm_value_ty(&semantic)
}

/// Adapt the physical backing-field value already on the stack to the property's declared return.
/// Resolution has already chosen both types; this is only their JVM representation boundary.
pub(super) fn emit_backing_field_read_adaptation(
    ir: &IrFile,
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    property: &krusty::ir::IrProperty,
    field_jvm: Ty,
    accessor_jvm: Ty,
) {
    if field_jvm == accessor_jvm {
        return;
    }
    if field_jvm.is_reference() && accessor_jvm.is_jvm_scalar() {
        unbox_prim_from(cw, code, field_jvm, accessor_jvm);
    } else if accessor_jvm.is_reference() {
        if let Some(storage) = property
            .storage_ty
            .and_then(|ty| ty.non_null().obj_internal())
        {
            if crate::value_classes::is_boxed_value_class(ir, storage) && field_jvm.is_jvm_scalar()
            {
                emit_box_impl(ir, cw, &Ty::obj_name(storage), code);
                return;
            }
        }
        if field_jvm.is_jvm_scalar() {
            box_prim_free(cw, code, field_jvm);
        } else {
            let internal = krusty::jvm::names::instanceof_internal_name(accessor_jvm);
            if internal != "java/lang/Object" {
                let class = cw.class_ref(&internal);
                code.checkcast(class);
            }
        }
    }
}

/// Adapt a synthesized setter's declared argument to the physical backing-field representation.
pub(super) fn emit_backing_field_write_adaptation(
    ir: &IrFile,
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    property: &krusty::ir::IrProperty,
    accessor_jvm: Ty,
    field_jvm: Ty,
) {
    if accessor_jvm == field_jvm {
        return;
    }
    if accessor_jvm.is_reference() && field_jvm.is_jvm_scalar() {
        if let Some(storage) = property
            .storage_ty
            .and_then(|ty| ty.non_null().obj_internal())
        {
            if crate::value_classes::is_boxed_value_class(ir, storage) {
                let class = cw.class_ref(&storage.render());
                code.checkcast(class);
                emit_unbox_impl(ir, cw, &Ty::obj_name(storage), code);
                return;
            }
        }
        unbox_prim_from(cw, code, accessor_jvm, field_jvm);
    } else if accessor_jvm.is_jvm_scalar() && field_jvm.is_reference() {
        box_prim_free(cw, code, accessor_jvm);
    } else if accessor_jvm.is_reference() && field_jvm.is_reference() {
        let internal = krusty::jvm::names::instanceof_internal_name(field_jvm);
        if internal != "java/lang/Object" {
            let class = cw.class_ref(&internal);
            code.checkcast(class);
        }
    }
}

/// The JVM accessor spellings a class's synthesized property accessors are emitted under: the value-class
/// pass's stamp when the plain convention is not the physical ABI (`val k: K` → `getK-XLNMDGE`), else the
/// convention itself. The constant-pool seeder, the debug tables (`LineNumberTable`/`LocalVariableTable`)
/// and the `@Metadata` record all key on the accessor by NAME, so they must ask the same question the
/// emission does — a seeded/annotated `getK` beside an emitted `getK-XLNMDGE` interns a constant nothing
/// uses, drops the accessor's debug info, and (in the record) advertises a method that does not exist.
/// The convention itself is [`krusty::names::property_getter_name`] — the same helper the accessor
/// EMISSION uses, so a Kotlin `is`-prefixed property (`val isOpen`, whose accessor keeps the source
/// name rather than becoming `getIsOpen`) is spelled one way everywhere.
pub(super) fn accessor_jvm_names(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    field_name: &str,
) -> (String, String) {
    let realized = (0u32..)
        .zip(&c.properties)
        .find(|(_, p)| p.name == field_name)
        .map(|(index, _)| ir.jvm_property_accessor_names(c.fq_name, index))
        .unwrap_or_default();
    (
        realized
            .getter
            .unwrap_or_else(|| krusty::names::property_getter_name(field_name)),
        realized
            .setter
            .unwrap_or_else(|| krusty::names::property_setter_name(field_name)),
    )
}
