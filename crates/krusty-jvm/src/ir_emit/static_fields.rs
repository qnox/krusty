//! The facade's and each class's STATIC fields, and the `<clinit>` that initializes them.
//!
//! A `const val` whose initializer is a compile-time literal carries a `ConstantValue` attribute and
//! is not assigned at run time at all; everything else is stored by `<clinit>` in declaration order.
//! Field flags are decided here too, and they are not uniform: a `const val`'s field takes its
//! DECLARATION's visibility, while a plain `val`/`var` is private whatever the source said, because
//! every reader outside the facade goes through the generated accessor. A `lateinit var` is the
//! exception: its field follows the setter's visibility, and the default getter throws while that
//! field is null.

use super::field_visibility::annotated_field_modifiers;
use super::null_assertions::PropertyReadRealization;
use super::*;

/// The visibility of a hoisted `lateinit` property's one physical outer field. Kotlin exposes
/// reads through the getter and writes through the setter, but the field itself follows the
/// setter; every bytecode route must therefore make its bridge decision from this single fact.
pub(super) fn hoisted_lateinit_field_visibility(
    ir: &IrFile,
    index: u32,
) -> Option<krusty::types::Visibility> {
    ir.statics[index as usize]
        .is_lateinit
        .then(|| {
            ir.jvm_companion_static_declaration(index)
                .map(|(_, property)| property.setter_visibility)
        })
        .flatten()
}

fn static_visibility_access(visibility: krusty::types::Visibility) -> u16 {
    match visibility {
        krusty::types::Visibility::Private => 0x0002,
        krusty::types::Visibility::Protected => 0x0004,
        _ => 0x0001,
    }
}

/// The `ConstantValue` payload of a compile-time literal, excluding `null` (JVMS 4.7.2 has no
/// constant for it). The field-table visit interns it; callers must not intern it earlier.
pub(super) fn constant_value(ir: &IrFile, init: krusty::ir::ExprId) -> Option<krusty::ir::IrConst> {
    match ir.expr(init) {
        krusty::ir::IrExpr::Const(value) if !matches!(value, krusty::ir::IrConst::Null) => {
            Some(value.clone())
        }
        _ => None,
    }
}

/// Whether `init` is a `ConstantValue`-eligible literal. The field-table visit interns the payload;
/// this only decides that `<clinit>` must not store the same value.
pub(super) fn const_value_idx_peek(ir: &IrFile, init: krusty::ir::ExprId) -> bool {
    matches!(
        ir.expr(init),
        krusty::ir::IrExpr::Const(value) if !matches!(value, krusty::ir::IrConst::Null)
    )
}

/// The initializer `<clinit>` runs for static `s`: its source initializer, unless a `const val`
/// folds it into a `ConstantValue`. `None` for a static with no initializer (`lateinit var`).
pub(super) fn clinit_initializer(
    ir: &IrFile,
    s: &krusty::ir::IrStatic,
) -> Option<krusty::ir::ExprId> {
    s.init
        .filter(|&init| !(s.is_const && const_value_idx_peek(ir, init)))
}

/// The store `<clinit>` emits for static `s`: [`clinit_initializer`], unless that initializer is
/// the field's JVM default (`var count: Int = 0`), which kotlinc's `visitSetField` drops from a
/// class initializer as the same elision instance fields get from `elide_default_property_stores`.
pub(super) fn stored_clinit_initializer(
    ir: &IrFile,
    s: &krusty::ir::IrStatic,
) -> Option<krusty::ir::ExprId> {
    clinit_initializer(ir, s)
        .filter(|&init| !crate::fresh_storage::holds_fresh_value(ir, s.ty, init))
}

pub(super) fn emit_statics(ir: &IrFile, facade: &str, cw: &mut ClassWriter, env: &EmitEnv) {
    // Statics OWNED by a specific class (a companion `const val`) are emitted on that class, not the
    // facade — see `emit_owned_consts`.
    let signature_formatter = JvmSignatureFormatter::new(ir, env);
    let facade_statics: Vec<(u32, &krusty::ir::IrStatic)> = ir
        .statics
        .iter()
        .enumerate()
        .filter(|(_, property)| property.is_facade_owned())
        .map(|(index, property)| (index as u32, property))
        .collect();
    if facade_statics.is_empty() && !delegated_property_array::exists(env, env.facade_class) {
        return;
    }
    delegated_property_array::declare(env, env.facade_class, cw);
    let mut facade_constants = Vec::new();
    for &(static_index, s) in &facade_statics {
        // A delegate evaluated in place has no storage.
        if ir.is_retired_jvm_delegate_static(static_index) {
            continue;
        }
        // kotlinc: `const val` → `static final` at the DECLARATION's visibility; a plain `val` →
        // `private static final`; a `var` → `private static` (mutated through the synthesized
        // setter). The private field is read/written directly only from within the facade; other
        // classes go through the get/set accessors.
        //
        // A `const val` is the one shape whose field visibility follows the source: measured against
        // kotlinc 2.4.10, `private const val` is `private static final` (0x001A) while `internal`
        // and `public` are both `public static final` (0x0019) — `internal` is a Kotlin-only
        // boundary with no JVM spelling. Publishing a private one as public leaks a declaration the
        // source hid, and it is the whole difference on a facade that otherwise matches.
        let acc = if ir.is_jvm_field_static(static_index) {
            0x0009 | if s.is_var { 0 } else { 0x0010 } // PUBLIC | STATIC [| FINAL]
        } else if s.is_const {
            let visibility = if s.visibility.is_private() {
                0x0002
            } else {
                0x0001
            };
            visibility | 0x0018 // [PRIVATE | PUBLIC] | STATIC | FINAL
        } else if s.is_var {
            // A public or internal `lateinit var` with a setter method is `public static`; every
            // plain `var` stays private.
            if crate::private_static_access::lateinit_field_is_public(ir, static_index) {
                0x0009 // PUBLIC | STATIC
            } else {
                0x000A // PRIVATE | STATIC
            }
        } else {
            0x001A // PRIVATE | STATIC | FINAL
        } | annotated_field_modifiers(ir.static_declaration_annotations(static_index));
        let desc = ir_type_desc(&s.ty);
        // A PARAMETERIZED type (`val xs: List<String>`) carries its full generic `Signature`, exactly
        // as the same property declared inside a class does — the facade's field table is a different
        // emitter, and without this a top-level property's element type was lost to erasure.
        let signature = signature_formatter
            .for_static(static_index)
            .field_signature(&s.ty, None, s.is_var);
        // A reference-typed facade static carries kotlinc's nullability annotation like any other
        // backing field, except a `lateinit` one, which holds null until assigned.
        let field_ann = (!s.is_lateinit)
            .then(|| super::declared_static_annotation(ir, s))
            .flatten();
        // A `const val` initialized by a compile-time literal carries a `ConstantValue` attribute (the
        // JVM initializes the field; its `<clinit>` store is omitted below) — byte-identical to kotlinc.
        // LATE adds: kotlinc visits the facade's fields AFTER its methods, so a backing field's name
        // first interns at its accessor body and the const payload lands after the `<clinit>` window.
        let cv = s
            .init
            .filter(|_| s.is_const)
            .and_then(|init| constant_value(ir, init));
        // A multifile part's visible `const val` is a field of its facade alone.
        if env.multifile_facade.is_some() && s.is_const && !s.visibility.is_private() {
            facade_constants.push(super::multifile_facades::FacadeConstant {
                access: acc,
                name: ir.static_field_jvm_name(static_index).to_string(),
                desc,
                signature: signature.filter(|_| !s.property_delegate),
                value: cv,
                annotation: field_ann.map(str::to_string),
            });
            continue;
        }
        cw.add_field_late_sig(
            acc,
            ir.static_field_jvm_name(static_index),
            &desc,
            signature.as_deref().filter(|_| !s.property_delegate),
            cv,
            field_ann,
        );
        if let Some(annotations) = ir.package_static_field_annotations(static_index) {
            cw.set_last_late_field_annotations(annotations);
        }
    }
    env.run.multifile_part.record_constants(facade_constants);
    // kotlinc visits `<clinit>` (name + descriptor) before the initializer constants its body
    // interns. Every initializer that is not folded into a `ConstantValue` gives the facade a
    // `<clinit>`, even when its store is elided above (`var x = 0` leaves a lone `return`); a
    // file of only `const val`s and `lateinit var`s has none.
    if !facade_statics
        .iter()
        .any(|(_, property)| clinit_initializer(ir, property).is_some())
        && !delegated_property_array::exists(env, env.facade_class)
    {
        return;
    }
    cw.reserve_method_name("<clinit>");
    cw.seed_utf8("()V");
    let mut e = Emitter::new(
        ir,
        cw,
        env,
        EmitterOwner {
            static_owner: Some(StaticOwner::Facade),
            owner: facade,
            facade,
        },
        Ty::Unit,
        facade_statics
            .iter()
            .filter_map(|(_, property)| property.init),
    );
    e.enter_class_initializer(env.signature_symbols);
    let mut code = CodeBuilder::new(0);
    e.emit_delegated_property_array(env, env.facade_class, facade, &mut code);
    if delegated_property_array::exists(env, env.facade_class) {
        e.cw.omit_method_lines("<clinit>", "()V");
    }
    // Each store opens on its initializer's line, and the lines the initializer marks inside
    // itself (an argument on a line of its own at the same offset, an inlined body) stay.
    // `add_method` drops a `<clinit>`'s marks, so collect them and set them after.
    let first_mark = code.line_marks().len();
    for &(index, s) in &facade_statics {
        // A singleton delegate evaluated in place is still read where its storage was initialized;
        // a constant one kept no initializer.
        if ir.is_retired_jvm_delegate_static(index) {
            if let Some(init) = s.init {
                e.emit_discarding(init, &mut code);
            }
            continue;
        }
        let Some(init) = stored_clinit_initializer(ir, s) else {
            continue;
        };
        e.emit_clinit_static_store(facade, index, init, &mut code);
    }
    code.ret_void();
    let clinit_lines: Vec<(u16, u32)> = code.line_marks()[first_mark..]
        .iter()
        .map(|&(pc, line)| (pc, u32::from(line)))
        .collect();
    if env
        .run
        .finish_code::<0x0008>(e.cw, "<clinit>", "()V", &mut code, e.frame.max())
        && !clinit_lines.is_empty()
    {
        e.cw.set_method_lines("<clinit>", "()V", &clinit_lines);
    }
}

/// The line a static's `<clinit>` store opens on: its initializer's own line, which kotlinc gives the
/// field store. An explicit backing field's `field = …` and a `val x =` whose initializer starts on
/// the next line both differ from the declaration line; generated storage has only the latter.
pub(super) fn initializer_line(ir: &IrFile, s: &krusty::ir::IrStatic, init: ExprId) -> u32 {
    ir.initializer_store_line(init).unwrap_or(s.line)
}

/// The HOISTED outer-class static backing a companion property of `c` (a companion class), if any:
/// the companion has no field for it, so field-driven attribute passes need this lookup instead.
pub(super) fn hoisted_static_for<'a>(
    ir: &'a IrFile,
    c: &krusty::ir::IrClass,
    property: usize,
) -> Option<&'a krusty::ir::IrStatic> {
    hoisted_static_declaration_for(ir, c, property).map(|(_, storage)| storage)
}

/// The indexed HOISTED declaration. Metadata publication needs the index because physical field
/// naming is owned by the static-realization table rather than the semantic `IrStatic::name`.
pub(super) fn hoisted_static_declaration_for<'a>(
    ir: &'a IrFile,
    c: &krusty::ir::IrClass,
    property: usize,
) -> Option<(u32, &'a krusty::ir::IrStatic)> {
    if !c.is_companion {
        return None;
    }
    let static_id = ir.jvm_companion_property_static(c.fq_name_id(), property as u32)?;
    ir.statics
        .get(static_id as usize)
        .map(|storage| (static_id, storage))
}

/// The HOISTED outer-class static holding the `x$delegate` of delegated companion property
/// `property` of `c`, if any.
pub(super) fn hoisted_delegate_static_for(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    property: usize,
) -> Option<u32> {
    if !c.is_companion {
        return None;
    }
    ir.jvm_companion_delegate_static(c.fq_name_id(), property as u32)
}

/// Whether this companion property's hoisted static is the `@JvmField` realization — a public owner
/// field with NO companion accessors, so accessor-shaped emission must skip it entirely.
pub(super) fn jvm_field_static_for(ir: &IrFile, c: &krusty::ir::IrClass, property: usize) -> bool {
    c.is_companion
        && ir
            .jvm_companion_property_static(c.fq_name_id(), property as u32)
            .is_some_and(|static_id| ir.is_jvm_field_static(static_id))
}

/// One of a static property's two accessors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StaticAccessor {
    Getter,
    Setter,
}

/// The exact compiler-default accessor one static property claims. Collision planning calls the
/// same operation as emission so a diagnostic cannot drift from the method the class writer will
/// publish after value-class storage erasure or setter-name mangling.
pub(crate) fn declared_default_static_accessor_signature(
    ir: &IrFile,
    static_index: u32,
    side: PropertyAccessorSide,
) -> Option<super::declared_property_accessor::EmittedAccessorSignature> {
    let present = match side {
        PropertyAccessorSide::Getter => ir.has_jvm_default_static_getter(static_index),
        PropertyAccessorSide::Setter => ir.has_jvm_default_static_setter(static_index),
    };
    if !present {
        return None;
    }
    let storage = &ir.statics[static_index as usize];
    let descriptor = type_descriptor(jvm_declared_ty(&storage.ty));
    let (name, descriptor) = match side {
        PropertyAccessorSide::Getter => (
            ir.jvm_static_getter_name(static_index),
            format!("(){descriptor}"),
        ),
        PropertyAccessorSide::Setter => (
            ir.jvm_static_setter_name(static_index),
            format!("({descriptor})V"),
        ),
    };
    Some(super::declared_property_accessor::EmittedAccessorSignature { name, descriptor })
}

/// The compiler-default public `getX` or `setX` of one static property stored on `owner`, emitted
/// at the property's place among its owner's declared members: kotlinc's JvmPropertiesLowering
/// replaces each property with its accessors in place. The owner is the file facade for a top-level
/// property and the declaring class for a `companion { … }` block property. A `const val`, a
/// `@JvmField` and a private property (reached only through `access$…$p` bridges or its field)
/// publish none, and an accessor source declared is an ordinary function; the other one is still
/// the default.
pub(super) fn emit_default_static_accessor(
    ir: &IrFile,
    owner: &str,
    cw: &mut ClassWriter,
    env: &EmitEnv,
    param_assertions: bool,
    static_index: u32,
    accessor: StaticAccessor,
) {
    let side = match accessor {
        StaticAccessor::Getter => PropertyAccessorSide::Getter,
        StaticAccessor::Setter => PropertyAccessorSide::Setter,
    };
    let Some(accessor_signature) =
        declared_default_static_accessor_signature(ir, static_index, side)
    else {
        return;
    };
    let s = &ir.statics[static_index as usize];
    let lateinit_end = (s.is_lateinit && s.line != 0 && s.accessor_lines.declaration_end > s.line)
        .then_some(s.accessor_lines.declaration_end);
    let signature_formatter = JvmSignatureFormatter::new(ir, env);
    let jt = jvm_declared_ty(&s.ty);
    let desc = type_descriptor(jt);
    // kotlinc visits the accessor's name, descriptor, and nullability annotation BEFORE its
    // body's field cluster; the accessor maps to the property's declaration line.
    //
    // An accessor's nullability is the PROPERTY's, which for a value-class-typed static whose
    // storage was erased is no longer readable off `s.ty` — that holds the carrier now. Reading
    // it there published a non-null `String` setter for a `var x: Label?` and refused the null
    // the property accepts, so the declaration's own recorded type answers instead.
    let accessor_ty = s.erased_declared_ty.unwrap_or(s.ty);
    let acc_ann = crate::declared_type_nullability::declared_annotation(ir, accessor_ty, jt);
    // The accessors erase the property's type arguments in their descriptors, so each carries the
    // same generic `Signature` its backing field does — kotlinc signs `getXs()` as
    // `()Ljava/util/List<Ljava/lang/String;>;` and `setXs(List)` as `(Ljava/util/List<…>;)V`.
    let signatures = property_jvm_signatures(&signature_formatter, &s.ty, None);
    let declared = ir.static_accessor_annotations(static_index);
    let storage_class = companion_blocks::storage_class(ir, static_index, owner);
    let access = companion_blocks::default_accessor_access(ir, static_index, side);
    if accessor == StaticAccessor::Setter {
        emit_default_static_setter(
            cw,
            &storage_class,
            s,
            ir.static_field_jvm_name(static_index),
            access,
            DefaultSetterHeader {
                name: &accessor_signature.name,
                descriptor: &accessor_signature.descriptor,
                signature: signatures.setter.as_deref(),
                nullability: acc_ann,
                annotations: declared.map(|declared| &declared.setter),
                java_parameters: env.java_parameters,
                parameter_annotations: declared.map(|declared| &declared.setter_parameter),
            },
            // The guard checks the stored value: a non-null `N` over a `String?` carrier admits
            // null there, so kotlinc emits none.
            param_assertions
                && crate::declared_type_nullability::declared_reference_nullability(
                    ir,
                    accessor_ty,
                ) == 1
                && field_nullability_kind(ir, s.ty) == 1,
        );
        return;
    }
    let field_name = ir.static_field_jvm_name(static_index);
    // kotlinc interns an accessor's `Signature` between its descriptor and its annotations (the
    // declared ones, then nullability), BEFORE the body's field cluster.
    let annotations = declared.map(|declared| &declared.getter);
    reserve_default_accessor_pool(
        cw,
        &accessor_signature.name,
        &accessor_signature.descriptor,
        signatures.getter.as_deref(),
        acc_ann,
        annotations,
    );
    let mut g = CodeBuilder::new(0);
    let getter_line = if s.accessor_lines.getter != 0 {
        s.accessor_lines.getter
    } else {
        s.line
    };
    if getter_line != 0 {
        g.mark_line(getter_line);
    }
    let fref = cw.fieldref(&storage_class, field_name, &desc);
    g.getstatic(fref, slot_words(jt) as i32);
    // kotlinc emits no guard in the getter of a property another class probes with
    // `isInitialized`: that getter returns the raw field.
    let guarded = s.is_lateinit
        && !env
            .run
            .static_accessor_plan
            .borrow()
            .probed_from_another_class(static_index);
    if guarded {
        // kotlinc's getter: return the value, or throw and then return the coerced `Unit` result
        // (`aconst_null`, or `Unit.INSTANCE` for an `Object` slot) so the path has a reference.
        g.dup();
        let missing = g.new_label();
        g.ifnull(missing);
        emit_return(jt, &mut g);
        g.bind(missing);
        g.pop();
        g.push_string(&s.name, cw);
        let throw = cw.methodref(
            "kotlin/jvm/internal/Intrinsics",
            "throwUninitializedPropertyAccessException",
            "(Ljava/lang/String;)V",
        );
        g.invokestatic(throw, 1, 0);
        if let Some(end) = lateinit_end {
            g.mark_line(end);
        }
        super::field_read::push_uninitialized_lateinit_result(&type_descriptor(jt), &mut g, cw);
    }
    emit_return(jt, &mut g);
    g.link();
    cw.add_method_sig(
        access | super::method_access::annotated_method_modifiers(annotations),
        &accessor_signature.name,
        &accessor_signature.descriptor,
        &g,
        signatures.getter.as_deref(),
    );
    cw.set_method_nullability(
        &accessor_signature.name,
        &accessor_signature.descriptor,
        acc_ann,
        &[None],
    );
    if let Some(annotations) = annotations {
        super::function_annotations::emit_declared(
            cw,
            annotations,
            &accessor_signature.name,
            &accessor_signature.descriptor,
        );
    }
}

/// Intern a default accessor's header as kotlinc visits it: name, descriptor, `Signature`, the
/// declared annotations, then the nullability annotation.
fn reserve_default_accessor_pool(
    cw: &mut ClassWriter,
    name: &str,
    descriptor: &str,
    signature: Option<&str>,
    nullability: Option<&str>,
    annotations: Option<&krusty::ir::DeclarationAnnotations>,
) {
    cw.reserve_method_name(name);
    cw.reserve_method_pool_with_annotations(
        name,
        descriptor,
        signature,
        &nullability.into_iter().collect::<Vec<_>>(),
        annotations.unwrap_or(&krusty::ir::DeclarationAnnotations::default()),
        &[],
    );
}

/// What a default static setter's header carries besides its name and descriptor.
struct DefaultSetterHeader<'a> {
    name: &'a str,
    descriptor: &'a str,
    signature: Option<&'a str>,
    nullability: Option<&'a str>,
    annotations: Option<&'a krusty::ir::DeclarationAnnotations>,
    java_parameters: bool,
    parameter_annotations: Option<&'a krusty::ir::DeclarationAnnotations>,
}

/// A static property's compiler-default `setX`; see [`emit_default_static_accessor`].
fn emit_default_static_setter(
    cw: &mut ClassWriter,
    storage_class: &str,
    s: &krusty::ir::IrStatic,
    field_name: &str,
    access: u16,
    header: DefaultSetterHeader<'_>,
    checks_parameter: bool,
) {
    let DefaultSetterHeader {
        name,
        descriptor,
        signature,
        nullability: acc_ann,
        annotations,
        java_parameters,
        parameter_annotations,
    } = header;
    let jt = jvm_declared_ty(&s.ty);
    let field_descriptor = type_descriptor(jt);
    let access = access | super::method_access::annotated_method_modifiers(annotations);
    let reflected =
        crate::method_parameters::default_property_setter(name, access, java_parameters);
    let unannotated = krusty::ir::DeclarationAnnotations::default();
    cw.reserve_method_pool_with_annotations(
        name,
        descriptor,
        signature,
        &[],
        annotations.unwrap_or(&unannotated),
        reflected.as_slice(),
    );
    let parameter_annotations = std::slice::from_ref(parameter_annotations.unwrap_or(&unannotated));
    cw.reserve_method_parameter_annotation_pool(None, parameter_annotations, &[acc_ann], true);
    let words = slot_words(jt);
    let mut st = CodeBuilder::new(words);
    // kotlinc guards a non-null reference setter parameter with checkNotNullParameter("<set-?>").
    // `-Xno-param-assertions` removes it, like every other parameter guard.
    if checks_parameter && jt.is_reference() {
        st.aload(0);
        st.push_string("<set-?>", cw);
        let m = cw.methodref(
            "kotlin/jvm/internal/Intrinsics",
            "checkNotNullParameter",
            "(Ljava/lang/Object;Ljava/lang/String;)V",
        );
        st.invokestatic(m, 2, 0);
    }
    // A written setter starts at its annotation/modifier prefix; an implicit one starts at the
    // property. The store maps to that line at the POST-GUARD pc (kotlinc's shape).
    let setter_line = if s.accessor_lines.setter != 0 {
        s.accessor_lines.setter
    } else {
        s.line
    };
    if setter_line != 0 {
        st.mark_line(setter_line);
    }
    load(jt, 0, &mut st);
    let fref = cw.fieldref(storage_class, field_name, &field_descriptor);
    st.putstatic(fref, slot_words(jt) as i32);
    let setter_end = if s.is_lateinit && s.line != 0 && s.accessor_lines.declaration_end > s.line {
        s.accessor_lines.declaration_end
    } else {
        s.accessor_lines.setter_end
    };
    if setter_end != 0 {
        st.mark_line(setter_end);
    }
    st.ret_void();
    // kotlinc writes the setter's `LocalVariableTable` as it finishes the method, so the
    // `<set-?>` name joins the pool right after the body's constants.
    cw.seed_utf8("<set-?>");
    st.ensure_locals(words);
    st.link();
    cw.add_method_sig(access, name, descriptor, &st, signature);
    cw.set_method_parameters(name, descriptor, reflected.as_slice());
    cw.set_method_nullability(name, descriptor, None, &[acc_ann]);
    cw.set_method_param_annotations(name, descriptor, parameter_annotations);
    if let Some(annotations) = annotations {
        super::function_annotations::emit_declared(cw, annotations, name, descriptor);
    }
    // The setter's value parameter is kotlinc's synthetic `<set-?>`, live for the body.
    cw.set_method_debug(
        name,
        descriptor,
        None,
        &[("<set-?>".to_string(), field_descriptor, 0)],
    );
}

/// Declare class-owned static storage in field-table order: a named object's backing fields and
/// its other statics interleaved in source order, as kotlinc visits the declarations. A `companion object`'s `const val`s live on the outer class as
/// `public static final` + `ConstantValue`; source lines and declaration order restore the ordering
/// that common lowering's separate shape passes cannot retain. This ordering is deliberately not
/// reused for `<clinit>`: kotlinc gives block initialization its own precedence.
/// Where a class with a companion object declares its `Companion` field and its statics.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CompanionStatics {
    /// The `Companion` field leads the field table and the statics follow the instance fields.
    AfterInstanceFields,
    /// Every field stands in program order ([`super::field_table`]); the class's static fields
    /// are already declared when [`declare`] runs.
    InProgramOrder,
}

/// The statics `c` owns, in field-table order.
pub(super) fn owner_statics<'ir>(
    ir: &'ir IrFile,
    c: &IrClass,
    fq_name: &str,
) -> Vec<(u32, &'ir krusty::ir::IrStatic)> {
    let mut owner_statics: Vec<(u32, &krusty::ir::IrStatic)> = ir
        .statics
        .iter()
        .enumerate()
        .filter(|(_, property)| property.owner_matches(fq_name))
        // An interface companion emits its const fields beside its instance fields, in source
        // order. The interface keeps a separate copy of each public or internal const.
        .filter(|(_, property)| !(property.is_const && companion_of_interface(ir, c)))
        .map(|(index, property)| (index as u32, property))
        .filter(|&(index, _)| !ir.static_leads_owner_declarations(index))
        .collect();
    // Block properties are the class's own statics, declared before the statics its companion
    // object hoists onto it.
    owner_statics.sort_by_key(|(index, property)| {
        (
            !ir.companion_blocks.is_storage(*index),
            property.line,
            property.source_order,
            *index,
        )
    });
    owner_statics
}

pub(super) fn declare(
    ir: &IrFile,
    run: &EmitRun,
    c: &IrClass,
    fq_name: &str,
    companion_statics: CompanionStatics,
    signature_formatter: &JvmSignatureFormatter<'_>,
    cw: &mut ClassWriter,
) {
    let mut object_fields = object_static_initialization::declared_fields(ir, c)
        .into_iter()
        .peekable();
    let owner_statics = match companion_statics {
        CompanionStatics::AfterInstanceFields => owner_statics(ir, c, fq_name),
        CompanionStatics::InProgramOrder => Vec::new(),
    };
    // On a named object, generated storage (a `$cachedSerializer$delegate`) follows every declared
    // field.
    let (generated, declared): (Vec<_>, Vec<_>) =
        owner_statics.into_iter().partition(|&(index, _)| {
            object_fields.peek().is_some() && ir.is_compiler_generated_static(index)
        });
    for (static_index, s) in declared {
        while let Some((_, field_index)) =
            object_fields.next_if(|&(position, _)| position < s.source_order)
        {
            object_static_initialization::add_late_member_field(
                ir,
                run,
                c,
                signature_formatter,
                fq_name,
                cw,
                field_index,
            );
        }
        declare_static(ir, c, signature_formatter, cw, static_index, s);
    }
    for (_, field_index) in object_fields {
        object_static_initialization::add_late_member_field(
            ir,
            run,
            c,
            signature_formatter,
            fq_name,
            cw,
            field_index,
        );
    }
    for (static_index, s) in generated {
        declare_static(ir, c, signature_formatter, cw, static_index, s);
    }
}

/// Declare the statics generated as the first declarations of class `c`: their fields lead the
/// field table, ahead of the companion's and the instance fields, in the order they were made.
pub(super) fn declare_leading(
    ir: &IrFile,
    c: &IrClass,
    fq_name: &str,
    signature_formatter: &JvmSignatureFormatter<'_>,
    cw: &mut ClassWriter,
) {
    for (index, s) in ir.statics.iter().enumerate() {
        let index = index as u32;
        if s.owner_matches(fq_name) && ir.static_leads_owner_declarations(index) {
            declare_static(ir, c, signature_formatter, cw, index, s);
            cw.lead_last_late_field();
        }
    }
}

/// Declare one class-owned static for the field-table visit.
pub(super) fn declare_static(
    ir: &IrFile,
    c: &IrClass,
    signature_formatter: &JvmSignatureFormatter<'_>,
    cw: &mut ClassWriter,
    static_index: u32,
    s: &krusty::ir::IrStatic,
) {
    // A `private const val`/`private val` on an object/companion keeps its declared visibility
    // (kotlinc: PRIVATE static final; const reads are inlined so no cross-class getstatic needs it).
    // A HOISTED companion property's field is PRIVATE regardless of the property's declared
    // visibility (kotlinc: every access goes through the accessors/bridges, never the field) —
    // EXCEPT under `@JvmField`, where the field IS the property's whole JVM surface and takes the
    // declaration's visibility (public for an `internal` one, protected for a `protected` one),
    // with no accessors at all.
    let hoisted = ir.is_jvm_companion_hoisted_static(static_index);
    let jvm_field = ir.is_jvm_field_static(static_index);
    let block_storage = companion_blocks::storage_is_private(ir, static_index);
    let block_lateinit_setter_visibility = if s.is_lateinit {
        ir.companion_blocks
            .property_for_storage(static_index)
            .map(|property| property.setter_visibility)
    } else {
        None
    };
    let visibility = if let Some(visibility) = block_lateinit_setter_visibility
        .or_else(|| hoisted_lateinit_field_visibility(ir, static_index))
    {
        static_visibility_access(visibility)
    } else if jvm_field || (s.is_const && !hoisted) {
        // A `const val`'s field, like a `@JvmField`'s, takes its declaration's visibility.
        static_visibility_access(s.visibility)
    } else if s.visibility.is_private() || hoisted || block_storage {
        krusty::jvm::classfile::ACC_PRIVATE
    } else {
        krusty::jvm::classfile::ACC_PUBLIC
    };
    declare_static_field(ir, c, signature_formatter, cw, static_index, visibility);
}

/// Declare the storage of one of interface `interface`'s `companion { … }` block properties on
/// its synthetic private-fields class. The field is package-private, so the interface's accessors
/// reach it, and otherwise carries every fact the property's own field would: its modifiers,
/// generic signature, nullability and FIELD-targeted annotations.
pub(super) fn declare_interface_block_static(
    ir: &IrFile,
    interface: &IrClass,
    signature_formatter: &JvmSignatureFormatter<'_>,
    cw: &mut ClassWriter,
    static_index: u32,
) {
    declare_static_field(ir, interface, signature_formatter, cw, static_index, 0);
}

/// Declare static `static_index`, owned by `c`, as a field with the JVM `visibility` access bits.
fn declare_static_field(
    ir: &IrFile,
    c: &IrClass,
    signature_formatter: &JvmSignatureFormatter<'_>,
    cw: &mut ClassWriter,
    static_index: u32,
    visibility: u16,
) {
    let s = &ir.statics[static_index as usize];
    let desc = ir_type_desc(&s.ty);
    let hoisted = ir.is_jvm_companion_hoisted_static(static_index);
    // A `var` is reassignable, so it must NOT carry ACC_FINAL — a `putstatic` on a final field
    // outside `<clinit>` is an IllegalAccessError.
    let final_flag = if s.is_var { 0x0000 } else { 0x0010 };
    let acc = krusty::jvm::classfile::ACC_STATIC
        | visibility
        | final_flag
        | annotated_field_modifiers(ir.static_declaration_annotations(static_index));
    // `ConstantValue` is only meaningful on a FINAL field (JVMS 4.7.2 ignores it otherwise), and a
    // `var` is initialized by the `<clinit>` store anyway. A HOISTED companion property never
    // folds either — kotlinc initializes it in `<clinit>` (only `const val` gets the attribute).
    // LATE adds: kotlinc's field-table visit runs after the methods, so a hoisted static's name
    // first interns at its `access$…$cp` bridge and a folded const's name + `ConstantValue`
    // land after the `<clinit>` window.
    let fold = s.is_const && !s.is_var && !hoisted;
    let cv = s
        .init
        .filter(|_| fold)
        .and_then(|init| constant_value(ir, init));
    // Generated storage with no declaration of its own is ACC_SYNTHETIC and unannotated.
    let synthetic = ir.is_compiler_generated_static(static_index);
    let acc = if synthetic { acc | 0x1000 } else { acc };
    // Reference-typed statics, including private hoisted fields, carry nullability annotations,
    // except a `lateinit` one, which holds null until assigned.
    let ann = (!synthetic && !s.is_lateinit)
        .then(|| super::declared_static_annotation(ir, s))
        .flatten();
    let signature = signature_formatter
        .for_static(static_index)
        .field_signature(&s.ty, None, s.is_var)
        .filter(|_| !s.property_delegate);
    cw.add_field_late_sig(
        acc,
        ir.static_field_jvm_name(static_index),
        &desc,
        signature.as_deref(),
        cv,
        ann,
    );
    // A field carries its FIELD-targeted annotations as `RuntimeInvisibleAnnotations`, BEFORE
    // the nullability entry — kotlinc's attribute order.
    //
    // They come from wherever the field's DECLARATION lives: every hoisted companion property
    // records them on the COMPANION, while a static this class owns outright — one a compiler
    // plugin generated, say — records them on the class itself. `@JvmField` changes the
    // property's JVM surface, not the ownership of its backing-field annotations.
    if let Some(annotations) = static_field_annotations(ir, c, static_index) {
        cw.set_last_late_field_annotations(annotations);
    }
    // A non-private field that leaks a private companion's property onto the outer class is
    // deprecated for Java, as kotlinc's companion-field lowering marks it.
    if acc & krusty::jvm::classfile::ACC_PRIVATE == 0
        && moved_from_private_companion(ir, c, static_index)
    {
        cw.deprecate_last_late_field();
    }
}

/// Whether static `static_index` of `owner` is the storage of a property its
/// `private companion object` declares: a `const val` or a hoisted property.
fn moved_from_private_companion(ir: &IrFile, owner: &IrClass, static_index: u32) -> bool {
    let Some(companion) = owner.companion_class else {
        return false;
    };
    ir.class_visibilities.get(&companion) == Some(&krusty::types::Visibility::Private)
        && (ir
            .declared_class_statics
            .get(&companion)
            .is_some_and(|statics| statics.contains(&static_index))
            || ir
                .jvm_companion_static_declaration(static_index)
                .is_some_and(|(declaring, _)| declaring.fq_name == companion))
}

fn static_field_annotations<'a>(
    ir: &'a IrFile,
    owner: &'a IrClass,
    static_index: u32,
) -> Option<&'a krusty::ir::DeclarationAnnotations> {
    if let Some(property) = ir.companion_blocks.property_for_storage(static_index) {
        return property
            .field_annotations
            .declares_annotations()
            .then_some(&property.field_annotations);
    }
    if let Some((companion, property)) = ir.jvm_companion_static_declaration(static_index) {
        return companion
            .field_annotations
            .iter()
            .find(|annotations| annotations.field == property.name)
            .map(|annotations| &annotations.annotations)
            .or_else(|| {
                // Enum metadata currently records a companion field annotation on the physical
                // enum inventory. It can belong to this exact companion declaration only when the
                // enum declares no same-named property of its own.
                owner
                    .properties
                    .iter()
                    .all(|declaration| declaration.name != property.name)
                    .then(|| {
                        owner
                            .field_annotations
                            .iter()
                            .find(|annotations| annotations.field == property.name)
                            .map(|annotations| &annotations.annotations)
                    })
                    .flatten()
            });
    }
    let field = &ir.statics[static_index as usize].name;
    owner
        .field_annotations
        .iter()
        .find(|annotations| annotations.field == *field)
        .map(|annotations| &annotations.annotations)
}

/// An enum class's own statics, after its property fields and before its entry constants: a
/// `@Serializable enum`'s `$cachedSerializer$delegate` (`Companion, value,
/// $cachedSerializer$delegate, <entries>`), its companion's hoisted properties, and its
/// `companion { … }` block properties' storage. Each is declared in declaration order exactly as
/// an ordinary class declares it (see [`declare_static`]).
pub(super) fn emit_enum_static_fields(
    ir: &IrFile,
    c: &IrClass,
    fq: &str,
    signature_formatter: &JvmSignatureFormatter<'_>,
    cw: &mut ClassWriter,
) {
    let mut owner_statics: Vec<_> = (ir.statics.iter().enumerate())
        .filter(|(_, s)| s.owner_matches(fq))
        .map(|(index, s)| (index as u32, s))
        .filter(|&(index, _)| !ir.static_leads_owner_declarations(index))
        .collect();
    owner_statics
        .sort_by_key(|(index, declaration)| (declaration.line, declaration.source_order, *index));
    for (index, s) in owner_statics {
        declare_static(ir, c, signature_formatter, cw, index, s);
    }
}

/// Whether the outer `<clinit>` must bind value 0 before running a moved companion initializer.
///
/// A hoisted companion property is a static field of this class. Emission does not evaluate a
/// bare local used only as that property's receiver, so storing the instance for it becomes
/// `getstatic`/`pop`. A member call, a capture, or any other use of the local does load it.
fn companion_initializer_loads_instance(ir: &IrFile, body: krusty::ir::ExprId) -> bool {
    fn walk(ir: &IrFile, expr: krusty::ir::ExprId) -> bool {
        if matches!(ir.expr(expr), krusty::ir::IrExpr::GetValue(0)) {
            return true;
        }
        let dropped_receiver = match ir.expr(expr) {
            krusty::ir::IrExpr::PropertyRead {
                receiver,
                owner,
                name,
                ..
            } => receiver.filter(|receiver| {
                krusty::ir::expr_runs_no_code(ir, *receiver)
                    && hoisted_companion_field(ir, *owner, name, false)
            }),
            krusty::ir::IrExpr::PropertyWrite {
                receiver,
                owner,
                name,
                ..
            } => receiver.filter(|receiver| {
                krusty::ir::expr_runs_no_code(ir, *receiver)
                    && hoisted_companion_field(ir, *owner, name, true)
            }),
            _ => None,
        };
        if let krusty::ir::IrExpr::Lambda { captures, .. } = ir.expr(expr) {
            // The lambda's `inline_body` numbers its own values; only its captures read ours.
            return captures.iter().any(|&capture| walk(ir, capture));
        }
        let mut found = false;
        krusty::ir::for_each_child(&ir.exprs, expr, &mut |child| {
            if dropped_receiver == Some(child) {
                return;
            }
            if walk(ir, child) {
                found = true;
            }
        });
        found
    }
    walk(ir, body)
}

/// A companion property whose storage was moved onto the outer class and whose access from
/// `<clinit>` is the field itself, so its receiver is not an instance load.
///
/// A declared getter or setter is called instead. That call needs the companion instance.
fn hoisted_companion_field(
    ir: &IrFile,
    owner: krusty::types::TypeName,
    name: &str,
    write: bool,
) -> bool {
    let Some(class) = ir.classes.iter().find(|class| class.fq_name == owner) else {
        return false;
    };
    let Some(index) = class
        .properties
        .iter()
        .position(|property| property.name == name)
    else {
        return false;
    };
    let property = &class.properties[index];
    let calls_accessor = if write {
        property.modifiers.declared_setter
    } else {
        property.modifiers.declared_getter
    };
    if calls_accessor {
        return false;
    }
    ir.jvm_companion_property_static(owner, index as u32)
        .is_some()
}

/// The line facts the stores of a class initializer accumulate.
struct ClinitStores<'a> {
    fq_name: &'a str,
    lines: &'a mut Vec<(u16, u32)>,
    closing_line: &'a mut Option<u32>,
}

impl<'a> Emitter<'a> {
    /// Store one static's initializer in `<clinit>`, opening the store on its initializer's line.
    fn emit_clinit_static_step(
        &mut self,
        static_index: u32,
        s: &krusty::ir::IrStatic,
        clinit: &mut CodeBuilder,
        stores: &mut ClinitStores<'_>,
    ) {
        let Some(init) = stored_clinit_initializer(self.ir, s) else {
            return;
        };
        self.emit_source_clinit_store(stores.fq_name, static_index, init, clinit, stores.lines);
        *stores.closing_line = (s.source_order == u32::MAX)
            .then_some(s.accessor_lines.declaration_end)
            .filter(|&end| end != 0);
    }
}

/// A class with a `companion object` gets its `<clinit>` LAST among the methods (kotlinc's
/// order): the `Companion` instance store, then each non-const owner static's initializer (a
/// hoisted companion property, or a companion `const val` whose initializer isn't a compile-time
/// literal — the `ConstantValue` path covers only folded consts). One shared `<clinit>`.
/// A singleton object's storage is [`object_static_initialization`]'s, not this.
pub(super) fn emit_class_static_initializer(
    ir: &IrFile,
    c: &IrClass,
    facade: &str,
    env: &EmitEnv,
    fq_name: &str,
    byte_parity: bool,
    cw: &mut ClassWriter,
) {
    let mut clinit_statics: Vec<(u32, &krusty::ir::IrStatic, krusty::ir::ExprId)> = ir
        .statics
        .iter()
        .enumerate()
        .filter(|(_, s)| s.owner_matches(fq_name))
        .filter_map(|(index, s)| Some((index as u32, s, clinit_initializer(ir, s)?)))
        .collect();
    // Generated statics (no source position) initialize after the declared ones, whatever order
    // the passes created them in.
    clinit_statics.sort_by_key(|&(_, s, _)| s.source_order == u32::MAX);
    if c.companion_class.is_some()
        || !clinit_statics.is_empty()
        || delegated_property_array::exists(env, c.fq_name)
    {
        // kotlinc visits `<clinit>` (name + descriptor) before its body's companion
        // construction and hoisted-initializer constants.
        cw.reserve_method_name("<clinit>");
        cw.seed_utf8("()V");
        let companion_initializer = ir.companion_clinit_body(c.fq_name);
        let mut e = Emitter::new(
            ir,
            cw,
            env,
            EmitterOwner {
                static_owner: Some(StaticOwner::Class(c.fq_name)),
                owner: fq_name,
                facade,
            },
            Ty::Unit,
            clinit_statics
                .iter()
                .map(|&(_, _, init)| init)
                .chain(companion_initializer),
        );
        e.enter_class_initializer(env.signature_symbols);
        let has_delegated_array = delegated_property_array::exists(env, c.fq_name);
        let canonical_delegated_array = has_delegated_array
            && env
                .property_reference_realizations
                .delegated_arrays
                .field_name(c.fq_name)
                == crate::property_references::delegated_arrays::FIELD;
        let mut clinit = CodeBuilder::new(0);
        e.emit_delegated_property_array(env, c.fq_name, fq_name, &mut clinit);
        if canonical_delegated_array {
            e.cw.omit_method_lines("<clinit>", "()V");
        }
        // PropertyReferenceLowering suppresses the whole class-initializer line table while its
        // generated array keeps the canonical spelling. If a public source field displaces that
        // array to `$N`, kotlinc instead retains the delegated property's element mark and the
        // following source initializer marks.
        let mut clinit_lines: Vec<(u16, u32)> = if has_delegated_array && !canonical_delegated_array
        {
            clinit
                .line_marks()
                .iter()
                .map(|&(pc, line)| (pc, u32::from(line)))
                .collect()
        } else {
            Vec::new()
        };
        // The `Companion` construction itself has no entry. Each store opens on its initializer's
        // line and keeps the lines its value marks inside itself, as a file facade's do.
        // A generated static that ends the initializer returns on its declaration's last line.
        let mut closing_line = None;
        let mut stores = ClinitStores {
            fq_name,
            lines: &mut clinit_lines,
            closing_line: &mut closing_line,
        };
        for step in class_initializer_steps(ir, &clinit_statics) {
            let terminal = step.diverges(&e, companion_initializer);
            match step {
                ClassInitializerStep::Store(static_index, s) => {
                    e.emit_clinit_static_step(static_index, s, &mut clinit, &mut stores);
                }
                ClassInitializerStep::ConstructCompanion => {
                    emit_companion_init(e.cw, &mut clinit, fq_name, c);
                }
                ClassInitializerStep::CompanionBody => {
                    if let Some(body) = companion_initializer {
                        e.emit_companion_clinit_body(c, fq_name, body, &mut clinit, stores.lines);
                        *stores.closing_line = None;
                    }
                }
            }
            if terminal {
                break;
            }
        }
        if let Some(end) =
            closing_line.filter(|&end| clinit_lines.last().is_some_and(|&(_, last)| last != end))
        {
            clinit_lines.push((clinit.bytes.len() as u16, end));
        }
        clinit.ret_void();
        clinit.ensure_locals(e.frame.max());
        clinit.link();
        if env.run.add_method(e.cw, 0x0008, "<clinit>", "()V", &clinit)
            && byte_parity
            && !canonical_delegated_array
            && !clinit_lines.is_empty()
        {
            e.cw.set_method_lines("<clinit>", "()V", &clinit_lines);
        }
    }
}

/// One step of a class's `<clinit>`.
pub(super) enum ClassInitializerStep<'ir> {
    /// Store a class-owned static's initializer.
    Store(u32, &'ir krusty::ir::IrStatic),
    /// Construct the `Companion` instance and store it.
    ConstructCompanion,
    /// Run the companion's initializer body, if it has one.
    CompanionBody,
}

impl ClassInitializerStep<'_> {
    /// Whether this step cannot complete normally. The writer must not visit later stores or
    /// companion construction, whose unused constants would otherwise enter the class file.
    pub(super) fn diverges(
        &self,
        emitter: &Emitter<'_>,
        companion: Option<krusty::ir::ExprId>,
    ) -> bool {
        let expression = match self {
            Self::Store(_, property) => stored_clinit_initializer(emitter.ir, property),
            Self::ConstructCompanion => None,
            Self::CompanionBody => companion,
        };
        expression.is_some_and(|expression| emitter.diverges(expression))
    }
}

/// Enum entries are initialized separately. The remaining statics follow declaration order
/// when the JVM reference profile uses that order. The earlier enum convention constructs the
/// companion before its statics, including compiler-generated readers of that companion.
fn enum_initializer_steps<'ir>(
    ir: &IrFile,
    statics: &[(u32, &'ir krusty::ir::IrStatic, krusty::ir::ExprId)],
) -> Vec<ClassInitializerStep<'ir>> {
    use krusty::kotlin_version::{KotlincPlatform, Quirk};
    if !ir.reference.has_on(
        Quirk::ClassStaticsInitializeBeforeCompanionBody,
        KotlincPlatform::Jvm,
    ) {
        return class_initializer_steps(ir, statics);
    }
    let mut steps = Vec::with_capacity(statics.len() + 2);
    steps.push(ClassInitializerStep::ConstructCompanion);
    steps.extend(
        statics
            .iter()
            .map(|&(index, property, _)| ClassInitializerStep::Store(index, property)),
    );
    steps.push(ClassInitializerStep::CompanionBody);
    steps
}

impl Emitter<'_> {
    /// Emit the stores after the entries and retain the enum's line-table rules.
    /// Whether a generated store stepped away from the entries' line determines the return line.
    pub(super) fn emit_enum_static_initializers(
        &mut self,
        class: &IrClass,
        owner: &str,
        statics: &[(u32, &krusty::ir::IrStatic, krusty::ir::ExprId)],
        clinit: &mut CodeBuilder,
        lines: &mut Vec<(u16, u32)>,
    ) -> bool {
        let ir = self.ir;
        let mut stepped_away = false;
        let companion_initializer = ir.companion_clinit_body(class.fq_name);
        for step in enum_initializer_steps(ir, statics) {
            let terminal = step.diverges(self, companion_initializer);
            match step {
                ClassInitializerStep::Store(index, property) => {
                    let init = stored_clinit_initializer(ir, property)
                        .expect("an enum initializer step stores an initialized static");
                    if ir.companion_blocks.is_storage(index) {
                        self.emit_source_clinit_store(owner, index, init, clinit, lines);
                    } else {
                        if property.line != 0
                            && lines.last().map(|&(_, line)| line) != Some(property.line)
                        {
                            lines.push((clinit.bytes.len() as u16, property.line));
                            // A source companion initializer leaves the return on its own line.
                            stepped_away |= !ir.is_jvm_companion_hoisted_static(index);
                        }
                        self.emit_static_initializer_store(owner, index, init, clinit);
                    }
                }
                ClassInitializerStep::ConstructCompanion => {
                    emit_companion_init(self.cw, clinit, owner, class);
                }
                ClassInitializerStep::CompanionBody => {
                    if let Some(body) = companion_initializer {
                        self.emit_companion_clinit_body(class, owner, body, clinit, lines);
                    }
                }
            }
            if terminal {
                break;
            }
        }
        stepped_away
    }
}

/// The steps of a class's `<clinit>`: the `Companion`'s construction and initialization among the
/// stores of the class's own statics.
///
/// kotlinc 2.5 initializes a class's static state in program order: a `companion { … }` block
/// property written before the `companion object` is stored before the companion is constructed,
/// and one written after it is stored after the companion's whole initialization. Earlier releases
/// construct the companion first and store every class-owned static before the companion's
/// initializer body.
pub(super) fn class_initializer_steps<'ir>(
    ir: &IrFile,
    statics: &[(u32, &'ir krusty::ir::IrStatic, krusty::ir::ExprId)],
) -> Vec<ClassInitializerStep<'ir>> {
    let store = |&(index, s, _): &(u32, &'ir krusty::ir::IrStatic, krusty::ir::ExprId)| {
        ClassInitializerStep::Store(index, s)
    };
    let mut steps = Vec::with_capacity(statics.len() + 2);
    // A static generated as the class's first declaration initializes before the companion object
    // is constructed.
    let (leading, statics): (Vec<_>, Vec<_>) = statics
        .iter()
        .partition(|&&(index, _, _)| ir.static_leads_owner_declarations(index));
    steps.extend(leading.into_iter().map(store));
    // The statics the class owns, generated ones included, come before the ones its companion
    // object hoists onto it, which are part of the companion's own initialization.
    let (hoisted, own): (Vec<_>, Vec<_>) = statics
        .into_iter()
        .partition(|&&(index, _, _)| ir.is_jvm_companion_hoisted_static(index));
    let phase = |wanted| {
        own.iter()
            .copied()
            .filter(move |&&(index, _, _)| ir.statics[index as usize].phase.jvm == wanted)
    };
    steps.extend(phase(krusty::ir::IrStaticPhase::BeforeCompanion).map(store));
    steps.push(ClassInitializerStep::ConstructCompanion);
    steps.extend(phase(krusty::ir::IrStaticPhase::WithCompanion).map(store));
    steps.extend(hoisted.into_iter().map(store));
    steps.push(ClassInitializerStep::CompanionBody);
    steps.extend(phase(krusty::ir::IrStaticPhase::AfterCompanion).map(store));
    steps
}

impl<'a> Emitter<'a> {
    /// Enter the implicit callable body of a synthetic class initializer. Its expressions then
    /// own nested lexical scopes, as expressions inside a declared method body do.
    pub(super) fn enter_class_initializer(&mut self, symbols: &'a dyn BackendClassifierSource) {
        self.regeneration_site = Some(bytecode_inline_call::RegenerationSite::class_initializer(
            symbols,
        ));
        self.record_locals = true;
        self.block_depth = 1;
    }

    /// Emit a class companion's initializer body in the outer `<clinit>`, after the `Companion`
    /// instance store, recording its line marks in `clinit_lines`.
    pub(super) fn emit_companion_clinit_body(
        &mut self,
        c: &IrClass,
        fq_name: &str,
        body: krusty::ir::ExprId,
        clinit: &mut CodeBuilder,
        clinit_lines: &mut Vec<(u16, u32)>,
    ) {
        let ir = self.ir;
        // The companion constructor no longer runs this body. Value 0 is the companion
        // instance, which `<clinit>` has already stored. Bind it only when emission loads
        // that value. A property receiver that is a bare local is not loaded once the
        // property is a static field, and storing it anyway becomes `getstatic`/`pop`.
        if companion_initializer_loads_instance(ir, body) {
            let companion = c
                .companion_class
                .expect("a companion initializer belongs to a class that declares one");
            let companion_name = companion.render();
            let descriptor = format!("L{companion_name};");
            let field = self.cw.fieldref(
                fq_name,
                crate::companion_storage::field_name(c.fq_name, companion),
                &descriptor,
            );
            clinit.getstatic(field, 1);
            let receiver_ty = Ty::obj_name(companion);
            let existing = self.slots.get(&0).map(|(slot, _)| *slot);
            let receiver = match existing {
                Some(slot) => slot,
                None => self
                    .frame
                    .enter(super::frame_map::FrameKey::Receiver, receiver_ty),
            };
            store(receiver_ty, receiver, clinit);
            self.slots.insert(0, (receiver, receiver_ty));
        }
        let first = clinit.line_marks().len();
        self.render_initializer_boundaries = true;
        self.emit(body, clinit);
        self.render_initializer_boundaries = false;
        let marks = clinit.line_marks()[first..]
            .iter()
            .map(|&(pc, line)| (pc, u32::from(line)));
        clinit_lines.extend(marks);
        clinit_lines.dedup();
    }
}

/// Whether `function` is the compiler-default companion getter synthesized over hoisted `static_`.
/// The identity is recorded on the property; no accessor name is reconstructed here.
fn is_hoisted_default_getter(ir: &IrFile, function: u32, static_: u32) -> bool {
    ir.classes.iter().any(|class| {
        class
            .properties
            .iter()
            .enumerate()
            .any(|(property, declaration)| {
                !declaration.modifiers.declared_getter
                    && declaration.getter == Some(function)
                    && ir.jvm_companion_property_static(class.fq_name, property as u32)
                        == Some(static_)
            })
    })
}

/// kotlinc gives a compiler-default `lateinit` getter an early-return shape: the initialized path
/// returns immediately, while the missing path leaves `null` for the getter's enclosing IR return.
fn emit_lateinit_getter_guard(
    name: &str,
    ty: Ty,
    null_tail_line: Option<u32>,
    code: &mut CodeBuilder,
    cw: &mut ClassWriter,
) {
    code.dup();
    let missing = code.new_label();
    code.ifnull(missing);
    emit_return(ty, code);
    code.bind(missing);
    code.pop();
    code.push_string(name, cw);
    let throw = cw.methodref(
        "kotlin/jvm/internal/Intrinsics",
        "throwUninitializedPropertyAccessException",
        "(Ljava/lang/String;)V",
    );
    code.invokestatic(throw, 1, 0);
    if let Some(line) = null_tail_line {
        code.mark_line(line);
    }
    super::field_read::push_uninitialized_lateinit_result(&type_descriptor(ty), code, cw);
}

#[derive(Clone, Copy)]
enum StaticReadTarget {
    PrivateBridge(crate::private_static_access::BridgedStorage),
    CompanionBlockGetter(TypeName),
    DirectOwnerField(TypeName),
    CompanionHoistedBridge(TypeName),
    DirectFacadeField,
    FacadeGetter,
}

impl StaticReadTarget {
    fn invokes_accessor(self) -> bool {
        matches!(
            self,
            Self::PrivateBridge(_)
                | Self::CompanionBlockGetter(_)
                | Self::CompanionHoistedBridge(_)
                | Self::FacadeGetter
        )
    }
}

impl Emitter<'_> {
    /// Straight-line expressions, except a raw `lateinit` read that inlines its guard.
    pub(super) fn static_expr_branches(&self, expr: u32, node: &krusty::ir::IrExpr) -> bool {
        let krusty::ir::IrExpr::GetStatic(index) = node else {
            return false;
        };
        self.static_lateinit_read_branches(*index, expr)
    }

    /// Whether this `GetStatic` inlines the uninitialized guard. A public getter hides the branch;
    /// a private read, including the one after `access$get<X>$p`, does not. An initialization probe
    /// loads the field and does not branch here.
    pub(super) fn static_lateinit_read_branches(&self, index: u32, expr: u32) -> bool {
        let declaration = &self.ir.statics[index as usize];
        if !declaration.is_lateinit || self.ir.lateinit_initialization_probes.contains(&expr) {
            return false;
        }
        !companion_blocks::getter_owned(self.ir, index)
            && (declaration.owner.is_some() || !self.ir.has_jvm_default_static_getter(index))
    }

    fn static_read_target(&self, i: u32, expr: u32) -> StaticReadTarget {
        let s = &self.ir.statics[i as usize];
        let is_const = s.is_const;
        let is_lateinit = s.is_lateinit;
        let is_private = s.visibility.is_private();
        let probe = self.ir.lateinit_initialization_probes.contains(&expr);
        let calls_getter = is_lateinit && !probe && self.ir.has_jvm_default_static_getter(i);
        // A PRIVATE property's field, or the backing field of a source-declared getter, read from
        // another class, goes through its owner's accessor. Calling the declared getter would
        // re-enter it: the read is inside that getter.
        if let Some(storage) = crate::private_static_access::bridged_getter_read(self.ir, i, expr)
            .or_else(|| crate::private_static_access::declared_backing_getter(self.ir, i))
            .filter(|&storage| {
                static_accessors::routes_through_field_accessor(
                    self.ir,
                    storage,
                    self.static_owner,
                    self.export_private_calls,
                )
            })
        {
            return StaticReadTarget::PrivateBridge(storage);
        }
        // A static declaring an OWNER lives on that class, not the facade. Within the owner
        // read the (private) field directly; from any other class — the companion's
        // delegating accessors — go through the owner's PUBLIC synthetic `access$get<X>$cp`
        // bridge, kotlinc's hoisted-companion-property access shape. A `@JvmField` static
        // is a PUBLIC field with no bridges: every reader goes `getstatic` directly.
        if let Some(owner) = s.owner {
            let emitted_by_owner = self.static_owner == Some(StaticOwner::Class(owner));
            // A block property's default lateinit getter owns the initialization check even
            // inside the class. An interface also uses the getter to read from its storage class.
            // The initialization probe still reads the field.
            if !probe
                && (!emitted_by_owner
                    || is_lateinit
                    || companion_blocks::in_interface_storage_class(self.ir, i))
                && companion_blocks::getter_owned(self.ir, i)
            {
                return StaticReadTarget::CompanionBlockGetter(owner);
            }
            if emitted_by_owner
                || !self.ir.is_jvm_companion_hoisted_static(i)
                || self.ir.is_jvm_field_static(i)
                || hoisted_lateinit_field_visibility(self.ir, i).is_some_and(|visibility| {
                    matches!(
                        visibility,
                        krusty::types::Visibility::Public
                            | krusty::types::Visibility::Internal
                            | krusty::types::Visibility::Protected
                    )
                })
            {
                return StaticReadTarget::DirectOwnerField(owner);
            }
            return StaticReadTarget::CompanionHoistedBridge(owner);
        }
        // Within the facade (or a `const val`, which is public) read the field directly; from
        // another class a plain top-level property is private, so go through `getX()` — kotlinc's
        // cross-file property-access compilation. A public `lateinit` calls `getX()` even from the
        // facade, so the throw lives in the getter. `isInitialized` still `getstatic`s the public
        // field. A private `lateinit` inlines the guard on the raw read. A body a caller may splice
        // into another class reads a non-private property through `getX()` even in the facade.
        if (self.facade_field_reachable(i) || is_const || (probe && !is_private)) && !calls_getter {
            StaticReadTarget::DirectFacadeField
        } else {
            StaticReadTarget::FacadeGetter
        }
    }

    pub(super) fn static_read_invokes_accessor(&self, i: u32, expr: u32) -> bool {
        self.static_read_target(i, expr).invokes_accessor()
    }

    /// Read static `index` from wherever its storage lives, as seen from the class being emitted.
    pub(super) fn emit_get_static(&mut self, i: u32, expr: u32, code: &mut CodeBuilder) {
        let s = &self.ir.statics[i as usize];
        let semantic_ty = s.ty;
        let jt = jvm_declared_ty(&s.ty);
        let name = s.name.clone();
        let is_lateinit = s.is_lateinit;
        let facade = self.facade.clone();
        let probe = self.ir.lateinit_initialization_probes.contains(&expr);
        let target = self.static_read_target(i, expr);
        let baseline = code.stack_height();
        let mut emit_hoisted_lateinit_guard = false;
        let mut emit_use_lateinit_guard = false;
        match target {
            StaticReadTarget::PrivateBridge(storage) => {
                let m = static_accessors::static_methodref(
                    self.cw,
                    self.ir,
                    &facade,
                    storage.owner,
                    &format!("access${}$p", property_getter_name(&name)),
                    &format!("(){}", type_descriptor(jt)),
                );
                code.invokestatic(m, 0, slot_words(jt) as i32);
                // `access$get<X>$p` is a raw `getstatic`. The use site throws; `isInitialized` does not.
                emit_use_lateinit_guard = is_lateinit && !probe;
            }
            StaticReadTarget::CompanionBlockGetter(owner) => {
                let owner_name = owner.render();
                let m = companion_blocks::accessor_methodref(
                    self.ir,
                    self.cw,
                    i,
                    &owner_name,
                    &self.ir.jvm_static_getter_name(i),
                    &format!("(){}", type_descriptor(jt)),
                );
                code.invokestatic(m, 0, slot_words(jt) as i32);
            }
            StaticReadTarget::DirectOwnerField(owner) => {
                let owner_name = owner.render();
                let fref = self.cw.fieldref(
                    &companion_blocks::storage_class(self.ir, i, &owner_name),
                    self.ir.static_field_jvm_name(i),
                    &type_descriptor(jt),
                );
                code.getstatic(fref, slot_words(jt) as i32);
                self.record_property_read_realization(
                    expr,
                    PropertyReadRealization::Named(name.clone()),
                );
                emit_hoisted_lateinit_guard = is_lateinit && !probe;
            }
            StaticReadTarget::CompanionHoistedBridge(owner) => {
                let m = static_accessors::static_methodref(
                    self.cw,
                    self.ir,
                    &facade,
                    StaticOwner::Class(owner),
                    &format!("access${}$cp", property_getter_name(&name)),
                    &format!("(){}", type_descriptor(jt)),
                );
                code.invokestatic(m, 0, slot_words(jt) as i32);
                emit_hoisted_lateinit_guard = is_lateinit && !probe;
            }
            StaticReadTarget::DirectFacadeField => {
                let fref = self.cw.fieldref(
                    &facade,
                    self.ir.static_field_jvm_name(i),
                    &type_descriptor(jt),
                );
                code.getstatic(fref, slot_words(jt) as i32);
                self.record_property_read_realization(
                    expr,
                    PropertyReadRealization::Named(name.clone()),
                );
                emit_use_lateinit_guard = is_lateinit && !probe;
            }
            StaticReadTarget::FacadeGetter => {
                let m = self.cw.methodref(
                    &facade,
                    &self.ir.jvm_static_getter_name(i),
                    &format!("(){}", type_descriptor(jt)),
                );
                code.invokestatic(m, 0, slot_words(jt) as i32);
            }
        }
        if target.invokes_accessor()
            && !probe
            && super::bottom_values::is_non_null_nothing(semantic_ty)
            && self.completes_bottom_value(expr)
        {
            super::bottom_values::finish(self.cw, code, baseline, true);
            return;
        }
        if emit_hoisted_lateinit_guard {
            if self
                .function
                .is_some_and(|function| is_hoisted_default_getter(self.ir, function, i))
            {
                let null_tail_line = self
                    .ir
                    .jvm_companion_static_declaration(i)
                    .map(|(_, property)| property)
                    // A visibility-only setter keeps the default implementation, but its
                    // written header extends the property declaration: the getter's null tail
                    // sits on that declaration's last line. The source header plus the
                    // declaration-owned body flag identify that exact shape.
                    .filter(|property| {
                        property.accessor_lines.setter != 0
                            && !property.modifiers.declared_setter
                            && property.accessor_lines.setter != property.decl_line
                    })
                    .map(|property| property.accessor_lines.declaration_end);
                emit_lateinit_getter_guard(&name, jt, null_tail_line, code, self.cw);
            } else {
                self.emit_lateinit_use_guard(&name, &type_descriptor(jt), code);
            }
        } else if emit_use_lateinit_guard {
            self.emit_lateinit_use_guard(&name, &type_descriptor(jt), code);
        }
    }

    /// Store `value` into static `index`, through the storage boundary visible from this class.
    pub(super) fn emit_set_static(
        &mut self,
        statement: krusty::ir::ExprId,
        index: u32,
        value: krusty::ir::ExprId,
        code: &mut CodeBuilder,
    ) {
        let s = &self.ir.statics[index as usize];
        let statement_line = self.ir.statement_line(statement);
        let initializer_line = self
            .ir
            .property_initializer_stores
            .contains(&statement)
            .then_some(statement_line)
            .flatten();
        let jt = jvm_declared_ty(&s.ty);
        let value = self.stored_operand(value, jt);
        let name = s.name.clone();
        let directly_writable_lateinit = matches!(
            hoisted_lateinit_field_visibility(self.ir, index),
            Some(krusty::types::Visibility::Public | krusty::types::Visibility::Internal)
        );
        let facade = self.facade.clone();
        enum StaticWriteTarget {
            CompanionInitializer {
                companion_name: String,
                companion_field_name: String,
                setter_name: String,
            },
            PrivateBridge(StaticOwner),
            CompanionSetter(TypeName),
            CompanionAccessBridge(TypeName),
            Field(Option<TypeName>),
            FacadeSetter,
        }
        // A source assignment retained in the companion initializer still dispatches through the
        // public/internal companion setter. Ordinary writes may use the public field directly;
        // this declaration-owned initializer preserves kotlinc's receiver and setter boundary.
        let initializer_setter = (self.render_initializer_boundaries && directly_writable_lateinit)
            .then(|| {
                let (companion, property) = self.ir.jvm_companion_static_declaration(index)?;
                let setter = property.setter?;
                let companion_name = companion.fq_name();
                let (companion_id, property_index) =
                    self.ir.jvm_companion_static_property(index)?;
                let setter_name = self
                    .ir
                    .jvm_property_accessor_name(
                        companion_id,
                        property_index,
                        krusty::ir::JvmAccessorSide::Setter,
                    )
                    .map_or_else(
                        || self.ir.functions[setter as usize].name.clone(),
                        str::to_owned,
                    );
                Some(StaticWriteTarget::CompanionInitializer {
                    companion_name,
                    companion_field_name: crate::companion_storage::field_name(
                        s.owner
                            .expect("a hoisted companion static has an outer owner"),
                        companion.fq_name,
                    )
                    .to_string(),
                    setter_name,
                })
            })
            .flatten();
        let target = if let Some(target) = initializer_setter {
            target
        } else if let Some(storage) = crate::private_static_access::bridged_setter(self.ir, index)
            .or_else(|| crate::private_static_access::declared_backing_setter(self.ir, index))
            .filter(|&storage| {
                static_accessors::routes_through_field_accessor(
                    self.ir,
                    storage,
                    self.static_owner,
                    self.export_private_calls,
                )
            })
        {
            StaticWriteTarget::PrivateBridge(storage.owner)
        } else if let Some(owner) = s.owner {
            let emitted_by_owner = self.static_owner == Some(StaticOwner::Class(owner));
            if (!emitted_by_owner || s.is_lateinit)
                && companion_blocks::setter_owned(self.ir, index)
            {
                StaticWriteTarget::CompanionSetter(owner)
            } else if emitted_by_owner
                || !self.ir.is_jvm_companion_hoisted_static(index)
                || self.ir.is_jvm_field_static(index)
                || directly_writable_lateinit
                || hoisted_lateinit_field_visibility(self.ir, index)
                    == Some(krusty::types::Visibility::Protected)
            {
                StaticWriteTarget::Field(Some(owner))
            } else {
                StaticWriteTarget::CompanionAccessBridge(owner)
            }
        } else if (self.facade_field_reachable(index) || s.is_const)
            && !self.calls_facade_lateinit_setter(index)
        {
            StaticWriteTarget::Field(None)
        } else {
            StaticWriteTarget::FacadeSetter
        };
        if matches!(
            target,
            StaticWriteTarget::CompanionInitializer { .. } | StaticWriteTarget::Field(_)
        ) {
            // kotlinc's `visitFieldAccess` marks a static field store before evaluating `value`;
            // a static setter call marks its dispatch right before `invokestatic`.
            self.mark_expression_start(statement, code);
        }
        if let StaticWriteTarget::CompanionInitializer {
            companion_name,
            companion_field_name,
            ..
        } = &target
        {
            let outer_name = s
                .owner
                .expect("a hoisted companion static has an outer owner")
                .render();
            let companion_field = self.cw.fieldref(
                &outer_name,
                companion_field_name,
                &format!("L{companion_name};"),
            );
            code.getstatic(companion_field, 1);
        }
        // A smart cast is kotlinc's implicit cast, which the stored slot materializes at its own
        // declared type.
        let stored = (jt.is_reference()
            && !krusty::jvm::names::same_type_descriptor(self.value_ty(value), jt))
        .then(|| self.uncast_for_declared_consumer(value))
        .flatten()
        .unwrap_or(value);
        self.emit_value(stored, code);
        if self.diverges(value) {
            return;
        }
        self.coerce_reference_on_stack(self.value_ty(stored), jt, code);
        super::debug_lines::restore_initializer_store_line(initializer_line, code);
        let words = slot_words(jt) as i32;
        match &target {
            StaticWriteTarget::CompanionInitializer { .. } => {}
            StaticWriteTarget::Field(_) => {
                // An inlined value leaves its own line in effect; kotlinc marks the statement's line
                // again at the store, as an instance field store does.
                if self.ir.source_line(value).is_some() {
                    if let Some(line) = statement_line {
                        self.mark_expression_line(statement, line, code);
                    }
                }
            }
            _ => {
                if self.ir.source_line(statement).is_some()
                    || self.ir.dispatch_line(statement).is_some()
                {
                    self.mark_dispatch_line(statement, code);
                } else if let Some(line) = statement_line {
                    self.mark_expression_line(statement, line, code);
                }
            }
        }
        let setter_desc = format!("({})V", type_descriptor(jt));
        let method = match target {
            StaticWriteTarget::CompanionInitializer {
                companion_name,
                setter_name,
                ..
            } => {
                let method = self
                    .cw
                    .methodref(&companion_name, &setter_name, &setter_desc);
                code.invokevirtual(method, words, 0);
                return;
            }
            StaticWriteTarget::Field(owner) => {
                let field_owner = owner.map_or(facade, |owner| {
                    companion_blocks::storage_class(self.ir, index, &owner.render())
                });
                let fref = self.cw.fieldref(
                    &field_owner,
                    self.ir.static_field_jvm_name(index),
                    &type_descriptor(jt),
                );
                code.putstatic(fref, words);
                return;
            }
            StaticWriteTarget::PrivateBridge(bridge_owner) => static_accessors::static_methodref(
                self.cw,
                self.ir,
                &facade,
                bridge_owner,
                &format!("access${}$p", property_setter_name(&name)),
                &setter_desc,
            ),
            StaticWriteTarget::CompanionSetter(owner) => companion_blocks::accessor_methodref(
                self.ir,
                self.cw,
                index,
                &owner.render(),
                &self.ir.jvm_static_setter_name(index),
                &setter_desc,
            ),
            StaticWriteTarget::CompanionAccessBridge(owner) => static_accessors::static_methodref(
                self.cw,
                self.ir,
                &facade,
                StaticOwner::Class(owner),
                &format!("access${}$cp", property_setter_name(&name)),
                &setter_desc,
            ),
            StaticWriteTarget::FacadeSetter => self.cw.methodref(
                &facade,
                &self.ir.jvm_static_setter_name(index),
                &setter_desc,
            ),
        };
        code.invokestatic(method, words, 0);
    }

    /// Whether the code being emitted may name top-level property `index`'s facade field. A
    /// `@JvmField` property's field is its public surface, so every class of the file names it.
    /// Otherwise it is the facade's own code, and not a body a caller may splice into another
    /// class: such a body (a non-private inline function, or code copied from one) reaches a
    /// non-private property through its accessors, as kotlinc does in a public inline scope; a
    /// private property has none and keeps its field.
    fn facade_field_reachable(&self, index: u32) -> bool {
        self.ir.is_jvm_field_static(index)
            || (self.static_owner == Some(StaticOwner::Facade)
                && (!self.export_private_calls
                    || self.ir.statics[index as usize].visibility.is_private()))
    }

    /// kotlinc keeps a `lateinit` property's default accessors even inside the facade that owns
    /// its field (`JvmPropertiesLowering` never replaces them with field access), so a write in
    /// that facade calls `setX` just as a read calls `getX`.
    fn calls_facade_lateinit_setter(&self, index: u32) -> bool {
        self.ir.statics[index as usize].is_lateinit && self.ir.has_jvm_default_static_setter(index)
    }

    /// Emit one checked static initializer through its declared JVM storage boundary. Facade,
    /// class/object, interface, and enum `<clinit>` paths share this operation so boxing and carrier
    /// selection cannot diverge by owner shape.
    /// Emit the `<clinit>` store of static `static_index` as kotlinc's `InitializersLowering`
    /// places it: the field store takes its initializer expression's offsets, so it opens on the
    /// initializer's own line (not the declaration's), and the lines its value marks inside
    /// itself follow. `add_method` drops a `<clinit>`'s marks, so callers collect them from `code`.
    pub(super) fn emit_clinit_static_store(
        &mut self,
        owner: &str,
        static_index: u32,
        init: krusty::ir::ExprId,
        code: &mut CodeBuilder,
    ) {
        let field = &self.ir.statics[static_index as usize];
        // A generated static with no position (Compose's `$stable`) marks nothing.
        let line = initializer_line(self.ir, field, init);
        if line != 0 {
            code.mark_line(line);
        }
        self.emit_static_initializer_store(owner, static_index, init, code);
    }

    /// Keep a source static's initializer line and the line marks emitted by its value.
    fn emit_source_clinit_store(
        &mut self,
        owner: &str,
        static_index: u32,
        init: krusty::ir::ExprId,
        code: &mut CodeBuilder,
        lines: &mut Vec<(u16, u32)>,
    ) {
        let first = code.line_marks().len();
        self.emit_clinit_static_store(owner, static_index, init, code);
        lines.extend(
            code.line_marks()[first..]
                .iter()
                .map(|&(pc, line)| (pc, u32::from(line))),
        );
        lines.dedup();
    }

    /// Store interface `c`'s static `static_index` in its `<clinit>`, collecting its line entries
    /// into `lines`. A hoisted companion property opens on its declaration's line in the
    /// companion. A `companion { … }` block property is the interface's own static, placed as a
    /// class's is: its store opens on its initializer's line, followed by the lines its value
    /// marks.
    pub(super) fn emit_interface_clinit_store(
        &mut self,
        c: &IrClass,
        static_index: u32,
        init: krusty::ir::ExprId,
        code: &mut CodeBuilder,
        lines: &mut Vec<(u16, u32)>,
    ) {
        let owner = c.fq_name();
        if self.ir.companion_blocks.is_storage(static_index) {
            self.emit_source_clinit_store(&owner, static_index, init, code, lines);
            return;
        }
        let name = &self.ir.statics[static_index as usize].name;
        let line = c
            .companion_class
            .and_then(|companion| self.ir.prop_decl_lines.get(&(companion, name.clone())))
            .copied()
            .filter(|&line| line != 0);
        if let Some(line) = line {
            lines.push((code.bytes.len() as u16, line));
        }
        self.emit_static_initializer_store(&owner, static_index, init, code);
    }

    pub(super) fn emit_static_initializer_store(
        &mut self,
        owner: &str,
        static_index: u32,
        init: krusty::ir::ExprId,
        code: &mut CodeBuilder,
    ) {
        let field = &self.ir.statics[static_index as usize];
        self.emit_value(init, code);
        if self.diverges(init) {
            return;
        }
        let physical = jvm_value_ty(&field.ty);
        self.adapt_physical_operand_for(init, self.value_ty(init), physical, code);
        // Static storage is identified by its place in the file's static table.
        let reference = self.cw.fieldref(
            owner,
            self.ir.static_field_jvm_name(static_index),
            &type_descriptor(physical),
        );
        // An inlined initializer resets the caller's line. The store owns its source boundary,
        // just as an instance initializer's putfield does after evaluating its value.
        super::debug_lines::restore_initializer_store_line(
            Some(initializer_line(self.ir, field, init)),
            code,
        );
        code.putstatic(reference, slot_words(physical) as i32);
    }
}

/// Declare an interface's static fields: its companion's constants, then each hoisted `@JvmField`
/// property. `<clinit>` already interned `Companion`; these follow it in the field table.
pub(super) fn declare_interface_statics(
    ir: &IrFile,
    c: &IrClass,
    env: &EmitEnv,
    cw: &mut ClassWriter,
) {
    let fq_name = c.fq_name();
    let signature_formatter = JvmSignatureFormatter::new(ir, env);
    // `<clinit>` already interned `Companion`. These constants follow it in the field table, and
    // their names, descriptors, and `ConstantValue` payloads intern together at the field visit —
    // after that alias store, before `@Metadata`. A hoisted `@JvmField` property is visited later
    // because kotlinc places it after both.
    for (static_index, property) in ir.statics.iter().enumerate().filter(|(index, property)| {
        property.owner_matches(&fq_name)
            && !ir.is_jvm_field_static(*index as u32)
            && !companion_blocks::in_interface_storage_class(ir, *index as u32)
    }) {
        let jt = jvm_declared_ty(&property.ty);
        let descriptor = type_descriptor(jt);
        let value = property.init.and_then(|init| constant_value(ir, init));
        let signature = signature_formatter
            .for_static(static_index as u32)
            .field_signature(&property.ty, None, property.is_var)
            .filter(|_| !property.property_delegate);
        let nullability =
            crate::declared_type_nullability::declared_annotation(ir, property.ty, jt);
        // An interface field is public, static, and final. A companion-block property still
        // publishes its accessor; this field is what that accessor reads, under the same
        // physical name. A private field is not a legal interface member. Companion constants
        // keep the name this visit already published.
        let name = if ir.companion_blocks.is_storage(static_index as u32) {
            ir.static_field_jvm_name(static_index as u32)
        } else {
            property.name.as_str()
        };
        // A release that keeps the block property's field in the interface declares it private,
        // which the JVM refuses to load.
        let access = if ir.companion_blocks.is_storage(static_index as u32)
            && !property.is_const
            && companion_blocks::field_stays_in_interface(ir)
        {
            krusty::jvm::classfile::ACC_PRIVATE
                | krusty::jvm::classfile::ACC_STATIC
                | if property.is_var {
                    0
                } else {
                    krusty::jvm::classfile::ACC_FINAL
                }
        } else {
            0x0019
        };
        cw.add_field_late_sig(
            access,
            name,
            &descriptor,
            signature.as_deref(),
            value,
            nullability,
        );
        deprecate_moved_interface_field(ir, c, static_index, cw);
    }

    // A hoisted `@JvmField` property is the public static field itself. Its declaration annotations
    // remain owned by the companion in common IR and are copied onto this target field here; a
    // `companion { … }` block property's travel with its block record.
    for (static_index, s) in ir
        .statics
        .iter()
        .enumerate()
        .filter(|(index, s)| s.owner_matches(&fq_name) && ir.is_jvm_field_static(*index as u32))
    {
        let jt = jvm_declared_ty(&s.ty);
        let descriptor = type_descriptor(jt);
        let signature = signature_formatter
            .for_static(static_index as u32)
            .field_signature(&s.ty, None, s.is_var)
            .filter(|_| !s.property_delegate);
        let nullability = crate::declared_type_nullability::declared_annotation(ir, s.ty, jt);
        cw.add_field_late_sig(
            0x0019,
            &s.name,
            &descriptor,
            signature.as_deref(),
            None,
            nullability,
        );
        deprecate_moved_interface_field(ir, c, static_index, cw);
        let static_index =
            u32::try_from(static_index).expect("too many statics for a packed index");
        if let Some(annotations) = static_field_annotations(ir, c, static_index) {
            cw.set_last_late_field_annotations(annotations);
        }
    }
}

/// An interface's fields are public, so each one its private companion moves out is deprecated
/// for Java, as on a class.
fn deprecate_moved_interface_field(
    ir: &IrFile,
    interface: &IrClass,
    static_index: usize,
    cw: &mut ClassWriter,
) {
    let static_index = u32::try_from(static_index).expect("too many statics for a packed index");
    if moved_from_private_companion(ir, interface, static_index) {
        cw.deprecate_last_late_field();
    }
}
