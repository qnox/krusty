//! The synthetic implementation class of a Kotlin annotation instantiation (`A(args)`), with the
//! `java.lang.annotation.Annotation` contract: accessors, `annotationType()`, `equals`, `hashCode`
//! and `toString`.

use super::metadata_policy::finish_local_synthetic_class;
use super::signature_formatter::Wildcards;
use super::{
    constructor_defaults, emit_return, jvm_declared_ty, load, new_registered_writer_generic,
    slot_words, EmitEnv, EmitOptions, EmitRun, JvmSignatureFormatter,
};
use krusty::backend::annotation_members::{
    AnnotationInstancePlan, AnnotationValueComparison, ANNOTATION_MEMBER_HASH_MULTIPLIER,
};
use krusty::ir::IrFile;
use krusty::jvm::classfile::{ClassWriter, CodeBuilder};
use krusty::jvm::names::type_descriptor;
use krusty::types::{Ty, TypeName};

/// Descriptor and generic signature of one annotation-interface member.
///
/// A `KClass` member's descriptor is `()Ljava/lang/Class;` (or `[Ljava/lang/Class;` for an array).
/// The signature keeps the type argument (`()Ljava/lang/Class<*>;`, `()Ljava/lang/Class<Ljava/lang/String;>;`).
/// kotlinc maps an annotation member's result with every declaration-site variance written, even a
/// redundant one (`Two<String, List<+Ljava/lang/String;>>`).
pub(super) fn annotation_interface_member(
    formatter: &JvmSignatureFormatter<'_>,
    ty: Ty,
) -> (String, Option<String>) {
    let stored = crate::annotation_kclass::annotation_member_jvm_type(jvm_declared_ty(&ty));
    let descriptor = format!("(){}", type_descriptor(stored));
    let signature = annotation_kclass_signature(formatter, ty).or_else(|| {
        let result = formatter.method_ty(&ty, Wildcards::Generic)?;
        (result != type_descriptor(stored)).then(|| format!("(){result}"))
    });
    (descriptor, signature)
}

/// Generic `Signature` of the impl constructor, when a parameter carries a type argument the
/// descriptor erases. It is an ordinary parameter list (`(Lv/One<Ljava/lang/Integer;>;)V`,
/// `(Lkotlin/reflect/KClass<*>;)V`), so it takes the parameter wildcard mode.
fn annotation_impl_constructor_signature(
    formatter: &JvmSignatureFormatter<'_>,
    members: &[Ty],
    descriptor: &str,
) -> Option<String> {
    let mut signature = String::from("(");
    for ty in members {
        signature.push_str(&formatter.method_ty(ty, Wildcards::Declared)?);
    }
    signature.push_str(")V");
    (signature != descriptor).then_some(signature)
}

/// The generic `Signature` of the field that stores one member, when its type has arguments the
/// descriptor erases. The accessor of the implementation class carries none.
fn annotation_impl_field_signature(
    formatter: &JvmSignatureFormatter<'_>,
    declared: Ty,
    stored: Ty,
) -> Option<String> {
    if let Some(signature) = stored_kclass_field_signature(declared) {
        return Some(signature.to_string());
    }
    let signature = formatter.method_ty(&declared, Wildcards::Suppressed)?;
    (signature != type_descriptor(stored)).then_some(signature)
}

/// The implementation class of a generic annotation implements that interface applied to its own
/// parameters, which the class itself does not declare (`Ljava/lang/Object;Lv/Two<TK;TV;>;`).
fn annotation_impl_class_signature(env: &EmitEnv<'_>, interface: TypeName) -> Option<String> {
    let classifier = env.signature_symbols.classifier(interface)?;
    let parameters = &classifier.own_type_parameter_names;
    if parameters.is_empty() {
        return None;
    }
    let arguments: String = parameters
        .iter()
        .map(|parameter| format!("T{parameter};"))
        .collect();
    Some(format!(
        "Ljava/lang/Object;L{}<{arguments}>;",
        interface.render()
    ))
}

/// The generic `Signature` of the field that stores a `KClass` member: `Class<*>` (`Class<*>[]` for
/// an array of them), whatever projection the member declares. The accessor keeps the declared
/// argument ([`annotation_kclass_signature`]); the stored field never does.
fn stored_kclass_field_signature(declared: Ty) -> Option<&'static str> {
    use crate::annotation_kclass::{is_annotation_kclass, is_annotation_kclass_array};
    if is_annotation_kclass(declared) {
        Some("Ljava/lang/Class<*>;")
    } else if is_annotation_kclass_array(declared) {
        Some("[Ljava/lang/Class<*>;")
    } else {
        None
    }
}

fn annotation_kclass_signature(formatter: &JvmSignatureFormatter<'_>, ty: Ty) -> Option<String> {
    use crate::annotation_kclass::{
        is_annotation_kclass, is_annotation_kclass_array, kclass_argument, KClassArgument,
    };
    let (prefix, argument_owner) = if is_annotation_kclass(ty) {
        ("()Ljava/lang/Class<", ty)
    } else if is_annotation_kclass_array(ty) {
        ("()[Ljava/lang/Class<", ty.non_null().array_elem()?)
    } else {
        return None;
    };
    let rendered = match kclass_argument(argument_owner)? {
        KClassArgument::Star => "*".to_string(),
        KClassArgument::Projected(argument) => formatter.ty_at(&argument, Wildcards::Generic)?,
    };
    Some(format!("{prefix}{rendered}>;"))
}

/// The `-impl` owner and JVM carrier of a member declared as an unsigned value class (`UInt`, an
/// unsigned array). kotlinc renders and hashes such a member through that class's `toString-impl`
/// and `hashCode-impl` over the stored carrier, not through the carrier's own signed rendering.
fn unsigned_member_impl(declared: Ty, stored: Ty) -> Option<(String, Ty)> {
    if let Some((owner, carrier)) = super::scalar_coercion::native_unsigned_impl_target(declared) {
        return Some((owner.render(), carrier));
    }
    let declared = declared.non_null();
    declared
        .is_unsigned_array()
        .then(|| declared.obj_internal())
        .flatten()
        .map(|owner| (owner.render(), stored))
}

/// The declared type of each annotation member, before the value-class pass erased it to a
/// carrier. The pass records the constructor parameters only for a class whose primary constructor
/// has a value-class parameter; without a record no member is a value class, so the stored types
/// are already the declared ones. A record that disagrees with the stored members in length is an
/// invalid intermediate state, never a reason to render a member through its carrier.
fn declared_member_types(ir: &IrFile, c: &krusty::ir::IrClass, stored: &[Ty]) -> Vec<Ty> {
    match ir.vc_ctor_declared_params(c.fq_name_id()) {
        None => stored.to_vec(),
        Some(declared) => {
            assert_eq!(
                declared.len(),
                stored.len(),
                "annotation implementation {}: the value-class pass recorded {} constructor \
                 parameters for {} stored members",
                c.fq_name_id().render(),
                declared.len(),
                stored.len()
            );
            declared.to_vec()
        }
    }
}

/// The boxed-wrapper internal name + a static `hashCode` helper descriptor for a primitive `Ty`, used by
/// the annotation impl's `hashCode`. Returns `(wrapper_internal, hashCode_arg_descriptor)`.
fn prim_wrapper(t: Ty) -> Option<(&'static str, &'static str)> {
    Some(match t {
        Ty::Boolean => ("java/lang/Boolean", "Z"),
        Ty::Byte => ("java/lang/Byte", "B"),
        Ty::Short => ("java/lang/Short", "S"),
        Ty::Char => ("java/lang/Character", "C"),
        Ty::Int => ("java/lang/Integer", "I"),
        Ty::Long => ("java/lang/Long", "J"),
        Ty::Float => ("java/lang/Float", "F"),
        Ty::Double => ("java/lang/Double", "D"),
        _ => return None,
    })
}

/// Emit the synthetic IMPLEMENTATION class for a Kotlin annotation instantiation (`A(args)`): a final
/// class implementing the annotation interface `iface` and the full `java.lang.annotation.Annotation`
/// contract — private final fields, a constructor, per-member accessors (`x()`/`s()`), `annotationType()`,
/// and content-correct `equals`/`hashCode`/`toString` (arrays via `java.util.Arrays`, `float`/`double` via
/// their wrappers' `equals`/`hashCode` for NaN/`-0.0` semantics). `c.fields` are the members in order.
pub(super) fn emit_annotation_impl_class(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    iface_name: TypeName,
    facade: &str,
    env: &EmitEnv,
    opts: &EmitOptions,
) -> Vec<u8> {
    let iface = iface_name.render();
    let iface = iface.as_str();
    let fq = c.fq_name();
    // Semantic member types. A `KClass` member stays `KClass` here: the constructor receives that
    // value. The field and the accessor store `java.lang.Class` instead.
    let plan = AnnotationInstancePlan::of(c);
    // The JVM mapping below drops type arguments, which only the generic signatures keep.
    let applied: Vec<Ty> = plan.members.iter().map(|member| member.ty).collect();
    let formatter = JvmSignatureFormatter::new(ir, env);
    let members: Vec<(String, Ty)> = plan
        .members
        .iter()
        .map(|member| (member.name.to_owned(), jvm_declared_ty(&member.ty)))
        .collect();
    let stored: Vec<Ty> = members
        .iter()
        .map(|(_, ty)| crate::annotation_kclass::annotation_member_jvm_type(*ty))
        .collect();
    let hides_constructor = ir.has_value_param_ctor_of(c.fq_name_id());
    let class_signature = annotation_impl_class_signature(env, iface_name);
    let mut cw = new_registered_writer_generic(
        env,
        &fq,
        class_signature.as_deref(),
        "java/lang/Object",
        opts,
    );
    if let Some(signature) = &class_signature {
        cw.set_signature(signature);
    }
    cw.set_access(0x0001 | 0x0010 | 0x0020 | 0x1000); // PUBLIC | FINAL | SUPER | SYNTHETIC
    cw.add_interface(iface);
    // A member `Impl` is declared by its annotation class and records no enclosure.
    if !c.annotation_impl_is_member {
        let (owner, method) = env
            .inner_classes
            .enclosure_of(c)
            .expect("an annotation implementation has an owner");
        assert!(
            method.is_none(),
            "an annotation implementation is enclosed by its owner as a whole"
        );
        cw.set_enclosure(owner, None);
    }
    for (((name, _), declared), jt) in members.iter().zip(&applied).zip(&stored) {
        // SYNTHETIC: nothing in source declares these — the class is generated for an annotation
        // instantiation, and kotlinc marks its fields and member accessors so tooling skips them.
        // The constructor and the `Object` overrides are NOT marked, which is kotlinc's split.
        // Like any field, kotlinc interns them when it visits the field table, after the methods.
        let access = 0x0002 | 0x0010 | 0x1000; // PRIVATE|FINAL|SYNTHETIC
        cw.add_field_late_sig(
            access,
            name,
            &type_descriptor(*jt),
            // kotlinc writes the member `Impl`'s `Class` fields raw.
            (!c.annotation_impl_is_member)
                .then(|| annotation_impl_field_signature(&formatter, *declared, *jt))
                .flatten()
                .as_deref(),
            None,
            None,
        );
    }

    // <init>(members…): super(); store each arg to its field. kotlinc visits each method's header
    // before its code, so its name and descriptor precede every constant the body introduces.
    {
        let params_words: u16 = members.iter().map(|(_, jt)| slot_words(*jt)).sum();
        let desc = format!(
            "({})V",
            members
                .iter()
                .map(|(_, jt)| type_descriptor(*jt))
                .collect::<String>()
        );
        let signature = annotation_impl_constructor_signature(&formatter, &applied, &desc);
        // The member `Impl` states its parameters' nullability, as a declared class does, unless
        // a value-class member makes its constructor private.
        let parameter_nullability = members
            .iter()
            .map(|(_, jt)| {
                (c.annotation_impl_is_member && !hides_constructor && jt.is_reference())
                    .then_some("Lorg/jetbrains/annotations/NotNull;")
            })
            .collect::<Vec<_>>();
        let annotation_types = parameter_nullability
            .iter()
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        cw.reserve_method_pool("<init>", &desc, signature.as_deref(), &annotation_types);
        let mut ctor = CodeBuilder::new(1 + params_words);
        // Every REFERENCE member is guarded at entry, before `super()` — kotlinc's shape, and the
        // same `Intrinsics.checkNotNullParameter` any non-null parameter gets. An annotation member
        // is never nullable (the JVM annotation format has no null), so every non-primitive one
        // takes the guard, in declaration order.
        let mut guard_slot = 1u16;
        for (name, jt) in &members {
            if jt.is_reference() {
                ctor.aload(guard_slot);
                ctor.push_string(name, &mut cw);
                let check = cw.methodref(
                    "kotlin/jvm/internal/Intrinsics",
                    "checkNotNullParameter",
                    "(Ljava/lang/Object;Ljava/lang/String;)V",
                );
                ctor.invokestatic(check, 2, 0);
            }
            guard_slot += slot_words(*jt);
        }
        ctor.aload(0);
        let obj_init = cw.methodref("java/lang/Object", "<init>", "()V");
        ctor.invokespecial(obj_init, 0, 0);
        let converts_kclass_array = members
            .iter()
            .any(|(_, ty)| crate::annotation_kclass::is_annotation_kclass_array(*ty));
        let kclass_loop =
            crate::annotation_kclass::KClassArrayLoopLocals::from_base(1 + params_words);
        let mut slot = 1u16;
        for ((name, param_ty), field_ty) in members.iter().zip(&stored) {
            ctor.aload(0);
            if crate::annotation_kclass::is_annotation_kclass_array(*param_ty) {
                crate::annotation_kclass::emit_kclass_array_to_class_array(
                    &mut cw,
                    &mut ctor,
                    slot,
                    kclass_loop,
                );
            } else {
                load(*param_ty, slot, &mut ctor);
                if crate::annotation_kclass::is_annotation_kclass(*param_ty) {
                    crate::annotation_kclass::emit_kclass_to_class(&mut cw, &mut ctor);
                }
            }
            let fref = cw.fieldref(&fq, name, &type_descriptor(*field_ty));
            ctor.putfield(fref, slot_words(*field_ty) as i32);
            slot += slot_words(*param_ty);
        }
        ctor.ret_void();
        let ctor_locals = if converts_kclass_array {
            kclass_loop.end()
        } else {
            1 + params_words
        };
        let mut locals = vec![("this".to_string(), format!("L{fq};"), 0)];
        let mut debug_slot = 1u16;
        for (name, jt) in &members {
            locals.push((name.clone(), type_descriptor(*jt), debug_slot));
            debug_slot += slot_words(*jt);
        }
        // Before the method, so the local names precede the class constants the frame computation
        // interns — kotlinc's writer visits the locals first.
        cw.reserve_method_lvt(&locals);
        // A member typed as a value class hides the constructor like any other constructor taking
        // one: private here, with the `DefaultConstructorMarker` overload emitted after the members.
        if hides_constructor {
            env.run.finish_code_sig::<0x0002>(
                &mut cw,
                "<init>",
                &desc,
                &mut ctor,
                ctor_locals,
                signature.as_deref(),
            );
        } else {
            env.run.finish_code_sig::<0x0001>(
                &mut cw,
                "<init>",
                &desc,
                &mut ctor,
                ctor_locals,
                signature.as_deref(),
            );
        }
        cw.set_method_debug("<init>", &desc, None, &locals);
        cw.set_method_nullability("<init>", &desc, None, &parameter_nullability);
        // A default on any annotation member (`annotation class C(val i: Int = 1)`) → the same synthetic
        // `<init>(members…, int mask, DefaultConstructorMarker)` overload an ordinary class gets. The impl
        // class is what `C()` actually constructs, so without it a call omitting a default targets a
        // constructor nothing emits (`NoSuchMethodError`). kotlinc emits it on the impl class too.
        if let Some(defaults) = crate::default_wrappers::primary_constructor(ir, c) {
            let param_tys: Vec<Ty> = members.iter().map(|(_, jt)| *jt).collect();
            // An annotation class's members carry no declaration annotations of their own.
            constructor_defaults::emit_ctor_default_stub_with_prefix(
                ir,
                constructor_defaults::ConstructorDefaultStub {
                    owner: &fq,
                    constructor: (c.fq_name, 0),
                    facade,
                    prefix: &[],
                    logical_prefix_count: 0,
                    real_params: &param_tys,
                    defaults,
                    secondary_lines: None,
                    target_uses_marker_accessor: hides_constructor,
                    deprecated: false,
                    access: 0x1001,
                },
                &mut cw,
                env,
            );
        }
    }

    // Per-member accessor `x()T`: return this.x. A `KClass` member returns `java.lang.Class`.
    for ((name, _), jt) in members.iter().zip(&stored) {
        let accessor_desc = format!("(){}", type_descriptor(*jt));
        cw.reserve_method_pool(name, &accessor_desc, None, &[]);
        let mut g = CodeBuilder::new(1);
        g.aload(0);
        let fref = cw.fieldref(&fq, name, &type_descriptor(*jt));
        g.getfield(fref, slot_words(*jt) as i32);
        emit_return(*jt, &mut g);
        // PUBLIC | FINAL | SYNTHETIC — see the field flags above.
        env.run
            .finish_code::<0x1011>(&mut cw, name, &accessor_desc, &mut g, 1);
        // kotlinc names `this` in every member's `LocalVariableTable`, generated class or not.
        cw.set_method_debug(
            name,
            &accessor_desc,
            None,
            &[("this".to_string(), format!("L{fq};"), 0)],
        );
    }

    if !c.annotation_impl_is_member {
        emit_annotation_equals(env, &mut cw, &fq, iface, &members, &stored, &plan);
        let declared = declared_member_types(ir, c, &stored);
        emit_annotation_hashcode(ir, env, &mut cw, &fq, &stored, &declared, &plan);
        emit_annotation_tostring(env.run, &mut cw, &fq, &stored, &declared, &plan);
        // annotationType(): return <iface>.class. LAST, after the `Object` overrides — kotlinc's member
        // order, and the method table is part of the class file, so emitting it beside the member
        // accessors diverged from the reference on every annotation that is instantiated.
        {
            cw.reserve_method_pool("annotationType", "()Ljava/lang/Class;", None, &[]);
            let mut m = CodeBuilder::new(1);
            m.ldc_class(iface, &mut cw);
            m.areturn();
            // SYNTHETIC like the accessors: `annotationType()` is the `Annotation` contract, not a
            // source declaration.
            env.run.finish_code::<0x1011>(
                &mut cw,
                "annotationType",
                "()Ljava/lang/Class;",
                &mut m,
                1,
            );
            cw.set_method_debug(
                "annotationType",
                "()Ljava/lang/Class;",
                None,
                &[("this".to_string(), format!("L{fq};"), 0)],
            );
        }
    }
    if hides_constructor {
        let parameters: Vec<Ty> = members.iter().map(|(_, ty)| *ty).collect();
        let identities: Vec<Option<String>> =
            members.iter().map(|(name, _)| Some(name.clone())).collect();
        constructor_defaults::emit_ctor_marker_accessor(
            &fq,
            &parameters,
            &identities,
            None,
            &mut cw,
        );
    }
    // Part of the public ABI when created in a public inline function's body.
    if ir
        .public_abi_annotation_implementations
        .contains(&c.fq_name_id())
    {
        cw.set_kotlin_metadata(
            3,
            env.metadata_stamp,
            super::metadata_policy::synthetic_class_xi(super::metadata_policy::SYNTHETIC_LOCAL)
                | super::metadata_policy::METADATA_PUBLIC_ABI_FLAG,
            &[],
            &[],
        );
        return env.run.finish_class(cw);
    }
    if c.annotation_impl_is_member {
        cw.set_kotlin_metadata(
            3,
            env.metadata_stamp,
            super::metadata_policy::synthetic_class_xi(super::metadata_policy::SYNTHETIC_PUBLIC),
            &[],
            &[],
        );
        return env.run.finish_class(cw);
    }
    finish_local_synthetic_class(cw, env)
}

/// `equals(Object)Z` for an annotation impl: `o` must be an instance of the annotation interface and every
/// member must be equal (arrays compared by content via `Arrays.equals`; `float`/`double` via their
/// wrappers' `equals` so `NaN`==`NaN` and `-0.0`!=`0.0` per the annotation contract; other references via
/// `Object.equals`). One `false` exit label.
fn emit_annotation_equals(
    env: &EmitEnv,
    cw: &mut ClassWriter,
    fq: &str,
    iface: &str,
    members: &[(String, Ty)],
    stored: &[Ty],
    plan: &AnnotationInstancePlan<'_>,
) {
    // kotlinc's shape. Three things differ from the obvious encoding, all visible in the class file:
    //
    // - Every check returns EARLY (`ifne L; iconst_0; ireturn; L:`) instead of branching to one
    //   shared exit label, so the body carries one frame per member.
    // - BOTH sides are read through the annotation INTERFACE (`aload_0; checkcast I;
    //   invokeinterface I.m()`), this object's own side included — never `getfield`. An annotation's
    //   contract is its interface, which a proxy or another implementation satisfies too.
    // - The comparison is per type: `if_icmpeq` for the int-likes, `lcmp`, `Float`/`Double.compare`
    //   (not the wrapper's `equals`), `if_acmpeq` for an ENUM member, `Arrays.equals` for an array,
    //   and `Intrinsics.areEqual` for every other reference.
    cw.reserve_method_pool("equals", "(Ljava/lang/Object;)Z", None, &[]);
    let mut cb = CodeBuilder::new(2); // this=0, o=1
    cb.ensure_locals(3); // +o-as-iface at local 2
    let icls = cw.class_ref(iface);

    let typed = cb.new_label();
    cb.aload(1);
    cb.instance_of(icls);
    cb.ifne(typed);
    cb.push_int(0, cw);
    cb.ireturn();
    cb.bind(typed);
    cb.aload(1);
    cb.checkcast(icls);
    cb.astore(2);
    for (index, ((name, semantic), stored_ty)) in members.iter().zip(stored).enumerate() {
        let aref =
            cw.interface_methodref(iface, name, &format!("(){}", type_descriptor(*stored_ty)));
        let next = cb.new_label();
        let restore_kclass = |cb: &mut CodeBuilder, cw: &mut ClassWriter| {
            if crate::annotation_kclass::is_annotation_kclass(*semantic) {
                crate::annotation_kclass::emit_class_to_kclass(cw, cb);
            } else if crate::annotation_kclass::is_annotation_kclass_array(*semantic) {
                crate::annotation_kclass::emit_classes_to_kclasses(cw, cb);
            }
        };
        cb.aload(0);
        cb.checkcast(icls);
        cb.invokeinterface(aref, 0, slot_words(*stored_ty) as i32);
        restore_kclass(&mut cb, cw);
        cb.aload(2);
        cb.invokeinterface(aref, 0, slot_words(*stored_ty) as i32);
        restore_kclass(&mut cb, cw);
        match *semantic {
            Ty::Int | Ty::Short | Ty::Byte | Ty::Char | Ty::Boolean => cb.if_icmpeq(next),
            Ty::Long => {
                cb.lcmp();
                cb.ifeq(next);
            }
            _ if plan.members[index].comparison == AnnotationValueComparison::FloatBits => {
                let (wrap, pd) = prim_wrapper(*semantic).unwrap();
                let compare = cw.methodref(wrap, "compare", &format!("({pd}{pd})I"));
                cb.invokestatic(compare, 2 * slot_words(*semantic) as i32, 1);
                cb.ifeq(next);
            }
            _ if plan.members[index].comparison == AnnotationValueComparison::ArrayContents => {
                let arr_desc = arrays_param_desc(*semantic);
                let eq = cw.methodref(
                    "java/util/Arrays",
                    "equals",
                    &format!("({arr_desc}{arr_desc})Z"),
                );
                cb.invokestatic(eq, 2, 1);
                cb.ifne(next);
            }
            // An ENUM constant is a singleton, so kotlinc compares one by IDENTITY. Asked of the
            // symbol source rather than of this file's classes, so a classpath enum answers the same
            // as a source-declared one.
            other
                if other.obj_internal().is_some_and(|internal| {
                    env.signature_symbols
                        .classifier(internal)
                        .is_some_and(|classifier| classifier.is_enum())
                }) =>
            {
                cb.if_acmpeq(next)
            }
            _ => {
                let eq = cw.methodref(
                    "kotlin/jvm/internal/Intrinsics",
                    "areEqual",
                    "(Ljava/lang/Object;Ljava/lang/Object;)Z",
                );
                cb.invokestatic(eq, 2, 1);
                cb.ifne(next);
            }
        }
        cb.push_int(0, cw);
        cb.ireturn();
        cb.bind(next);
    }
    cb.push_int(1, cw);
    cb.ireturn();
    cb.link();
    let locals = [
        ("this".to_string(), format!("L{fq};"), 0u16),
        ("other".to_string(), "Ljava/lang/Object;".to_string(), 1),
    ];
    // Before the method, so the local names precede the class constants the frame computation
    // interns — kotlinc's writer visits the locals first. See `reserve_method_lvt`.
    cw.reserve_method_lvt(&locals);
    cw.add_method(0x0011, "equals", "(Ljava/lang/Object;)Z", &cb);
    cw.set_method_debug("equals", "(Ljava/lang/Object;)Z", None, &locals);
}

/// `hashCode()I` for an annotation impl: the contract sum of `(127 * memberName.hashCode()) ^
/// memberValue.hashCode()` over members (arrays via `Arrays.hashCode`, primitives via their wrappers'
/// static `hashCode`). Straight-line (no frames).
fn emit_annotation_hashcode(
    ir: &IrFile,
    env: &EmitEnv,
    cw: &mut ClassWriter,
    fq: &str,
    stored: &[Ty],
    declared: &[Ty],
    plan: &AnnotationInstancePlan<'_>,
) {
    // kotlinc's shape, instruction for instruction. Two things are deliberate rather than
    // incidental, because both are visible in the class file even though neither changes the value:
    //
    // - The member-name weight is COMPUTED (`ldc "v"; String.hashCode(); bipush 127; imul`), not
    //   folded into a constant. Folding it produced the same number and a different method body.
    // - Every PRIMITIVE goes through its wrapper's static `hashCode` — including `int`, whose value
    //   already IS its hash. kotlinc emits `Integer.hashCode(I)` there regardless.
    //
    // The accumulator lives in local 1: each member xors its weighted name hash with its value hash,
    // adds that into the accumulator (from the second member on) and stores it back. kotlinc names
    // that temporary `result` and gives it a debug row from its first store to the return, which is
    // also what keeps its stores and loads in the method body.
    let accumulates = plan.members.len() > 1;
    let mut result_start = None;
    cw.reserve_method_pool("hashCode", "()I", None, &[]);
    let mut cb = CodeBuilder::new(if accumulates { 2 } else { 1 });
    for (index, (member, jt)) in plan.members.iter().zip(stored).enumerate() {
        let name = member.name;
        cb.push_string(name, cw);
        let string_hash = cw.methodref("java/lang/String", "hashCode", "()I");
        cb.invokevirtual(string_hash, 0, 1);
        cb.push_int(ANNOTATION_MEMBER_HASH_MULTIPLIER, cw);
        cb.imul();
        let fref = cw.fieldref(fq, name, &type_descriptor(*jt));
        cb.aload(0);
        cb.getfield(fref, slot_words(*jt) as i32);
        match (unsigned_member_impl(declared[index], *jt), *jt) {
            (Some((owner, carrier)), _) => {
                let hc = cw.methodref(
                    &owner,
                    "hashCode-impl",
                    &format!("({})I", type_descriptor(carrier)),
                );
                cb.invokestatic(hc, slot_words(carrier) as i32, 1);
            }
            (None, array) if member.comparison == AnnotationValueComparison::ArrayContents => {
                let ad = arrays_param_desc(array);
                let hc = cw.methodref("java/util/Arrays", "hashCode", &format!("({ad})I"));
                cb.invokestatic(hc, 1, 1);
            }
            (None, other) => match prim_wrapper(other) {
                Some((wrap, pd)) => {
                    let hc = cw.methodref(wrap, "hashCode", &format!("({pd})I"));
                    cb.invokestatic(hc, slot_words(other) as i32, 1);
                }
                None => {
                    // The DECLARED class owns the call (`E.hashCode`, `String.hashCode`). An
                    // interface (a nested annotation, including one from the classpath) and
                    // `java.lang.Class` (a stored `KClass`, which declares no `hashCode`) use
                    // `Object.hashCode`.
                    let owner = crate::annotation_kclass::annotation_hash_owner(
                        ir,
                        env.signature_symbols,
                        other,
                    );
                    let hc = cw.methodref(&owner, "hashCode", "()I");
                    cb.invokevirtual(hc, 0, 1);
                }
            },
        }
        cb.ixor();
        if index > 0 {
            cb.iadd();
        }
        // The accumulator local exists only when there is something to accumulate: a SINGLE-member
        // annotation leaves its one value on the stack and returns it, which is kotlinc's shape.
        if accumulates {
            cb.istore(1);
            result_start.get_or_insert(cb.bytes.len() as u16);
            cb.iload(1);
        }
    }
    // An annotation with no members hashes to 0.
    if plan.members.is_empty() {
        cb.push_int(0, cw);
    }
    cb.ireturn();
    let result_local: Vec<(u16, u16, u16, String, String)> = result_start
        .map(|start| {
            let length = cb.bytes.len() as u16 - start;
            (start, length, 1, "result".to_string(), "I".to_string())
        })
        .into_iter()
        .collect();
    let max_locals = if accumulates { 2 } else { 1 };
    env.run
        .finish_code::<0x0011>(cw, "hashCode", "()I", &mut cb, max_locals);
    cw.reserve_ranged_local_names(&result_local);
    cw.set_method_debug(
        "hashCode",
        "()I",
        None,
        &[("this".to_string(), format!("L{fq};"), 0)],
    );
    cw.prepend_ranged_locals("hashCode", "()I", &result_local);
}

/// `toString()` for an annotation impl: `@<fqName>(m1=v1, m2=v2, …)` built with a `StringBuilder` (arrays
/// rendered via `Arrays.toString`). Straight-line (no frames).
fn emit_annotation_tostring(
    run: &EmitRun,
    cw: &mut ClassWriter,
    fq: &str,
    stored: &[Ty],
    declared: &[Ty],
    plan: &AnnotationInstancePlan<'_>,
) {
    const APPEND_CHUNK: usize = 23;
    const BUILDER_SLOT: u16 = 1;
    cw.reserve_method_pool("toString", "()Ljava/lang/String;", None, &[]);
    let total_parts = plan.members.len() * 2 + 1;
    let chunked = total_parts >= APPEND_CHUNK;
    let max_locals = if chunked { 2 } else { 1 };
    let mut cb = CodeBuilder::new(max_locals);
    // A MEMBERLESS annotation renders to a constant, so kotlinc emits no `StringBuilder` at all.
    if plan.members.is_empty() {
        cb.push_string(&format!("{})", plan.prefix), cw);
        cb.areturn();
        finish_annotation_tostring(run, cw, fq, &mut cb, 1);
        return;
    }
    let sb = "java/lang/StringBuilder";
    let sb_cls = cw.class_ref(sb);
    cb.new_obj(sb_cls);
    cb.dup();
    let sb_init = cw.methodref(sb, "<init>", "()V");
    cb.invokespecial(sb_init, 0, 0);
    if chunked {
        cb.astore(BUILDER_SLOT);
    }
    // Each `append` is interned where its call is emitted, after the operand it takes: kotlinc
    // interns an instruction's constants in instruction order.
    let append_str = |cw: &mut ClassWriter| {
        cw.methodref(
            sb,
            "append",
            "(Ljava/lang/String;)Ljava/lang/StringBuilder;",
        )
    };
    let begin_append = |cb: &mut CodeBuilder, part_index: usize| {
        if chunked && part_index.is_multiple_of(APPEND_CHUNK) {
            cb.aload(BUILDER_SLOT);
        }
    };
    let end_append = |cb: &mut CodeBuilder, part_index: &mut usize| {
        *part_index += 1;
        if chunked && ((*part_index).is_multiple_of(APPEND_CHUNK) || *part_index == total_parts) {
            cb.pop();
        }
    };
    let mut part_index = 0usize;
    for (i, (member, jt)) in plan.members.iter().zip(stored).enumerate() {
        let name = member.name;
        // Adjacent literals are ONE `ldc`: the class prefix runs into the first member's name
        // (`"@Mk(v="`), and each later member's separator into its own (`", s="`). kotlinc builds the
        // constant that way, so emitting `"@Mk("` and `"v="` as two appends diverged on every
        // annotation that is instantiated.
        let label = plan.label(i);
        begin_append(&mut cb, part_index);
        if i == 0 {
            cb.push_string(&format!("{}{label}", plan.prefix), cw);
        } else {
            cb.push_string(&label, cw);
        }
        cb.invokevirtual(append_str(cw), 1, 1);
        end_append(&mut cb, &mut part_index);
        begin_append(&mut cb, part_index);
        let fref = cw.fieldref(fq, name, &type_descriptor(*jt));
        match (unsigned_member_impl(declared[i], *jt), *jt) {
            (Some((owner, carrier)), _) => {
                cb.aload(0);
                cb.getfield(fref, slot_words(carrier) as i32);
                let to_string = cw.methodref(
                    &owner,
                    "toString-impl",
                    &format!("({})Ljava/lang/String;", type_descriptor(carrier)),
                );
                cb.invokestatic(to_string, slot_words(carrier) as i32, 1);
                let ap = cw.methodref(
                    sb,
                    "append",
                    "(Ljava/lang/Object;)Ljava/lang/StringBuilder;",
                );
                cb.invokevirtual(ap, 1, 1);
            }
            (None, array) if member.comparison == AnnotationValueComparison::ArrayContents => {
                cb.aload(0);
                cb.getfield(fref, 1);
                let ad = arrays_param_desc(array);
                let ats = cw.methodref(
                    "java/util/Arrays",
                    "toString",
                    &format!("({ad})Ljava/lang/String;"),
                );
                cb.invokestatic(ats, 1, 1);
                cb.invokevirtual(append_str(cw), 1, 1);
            }
            (None, Ty::Int | Ty::Short | Ty::Byte) => {
                cb.aload(0);
                cb.getfield(fref, 1);
                let ap = cw.methodref(sb, "append", "(I)Ljava/lang/StringBuilder;");
                cb.invokevirtual(ap, 1, 1);
            }
            (None, Ty::Char) => {
                cb.aload(0);
                cb.getfield(fref, 1);
                let ap = cw.methodref(sb, "append", "(C)Ljava/lang/StringBuilder;");
                cb.invokevirtual(ap, 1, 1);
            }
            (None, Ty::Boolean) => {
                cb.aload(0);
                cb.getfield(fref, 1);
                let ap = cw.methodref(sb, "append", "(Z)Ljava/lang/StringBuilder;");
                cb.invokevirtual(ap, 1, 1);
            }
            (None, Ty::Long) => {
                cb.aload(0);
                cb.getfield(fref, 2);
                let ap = cw.methodref(sb, "append", "(J)Ljava/lang/StringBuilder;");
                cb.invokevirtual(ap, 2, 1);
            }
            (None, Ty::Float) => {
                cb.aload(0);
                cb.getfield(fref, 1);
                let ap = cw.methodref(sb, "append", "(F)Ljava/lang/StringBuilder;");
                cb.invokevirtual(ap, 1, 1);
            }
            (None, Ty::Double) => {
                cb.aload(0);
                cb.getfield(fref, 2);
                let ap = cw.methodref(sb, "append", "(D)Ljava/lang/StringBuilder;");
                cb.invokevirtual(ap, 2, 1);
            }
            (None, Ty::String) => {
                cb.aload(0);
                cb.getfield(fref, 1);
                cb.invokevirtual(append_str(cw), 1, 1);
            }
            (None, _) => {
                cb.aload(0);
                cb.getfield(fref, 1);
                let ap = cw.methodref(
                    sb,
                    "append",
                    "(Ljava/lang/Object;)Ljava/lang/StringBuilder;",
                );
                cb.invokevirtual(ap, 1, 1);
            }
        }
        end_append(&mut cb, &mut part_index);
    }
    // The closing paren is a CHAR append, not a one-character String: kotlinc emits
    // `bipush 41; append(C)`.
    begin_append(&mut cb, part_index);
    cb.push_int(b')' as i32, cw);
    let append_char = cw.methodref(sb, "append", "(C)Ljava/lang/StringBuilder;");
    cb.invokevirtual(append_char, 1, 1);
    end_append(&mut cb, &mut part_index);
    if chunked {
        cb.aload(BUILDER_SLOT);
    }
    let to_str = cw.methodref(sb, "toString", "()Ljava/lang/String;");
    cb.invokevirtual(to_str, 0, 1);
    cb.areturn();
    finish_annotation_tostring(run, cw, fq, &mut cb, max_locals);
}

fn finish_annotation_tostring(
    run: &EmitRun,
    cw: &mut ClassWriter,
    fq: &str,
    code: &mut CodeBuilder,
    max_locals: u16,
) {
    run.finish_code::<0x0011>(cw, "toString", "()Ljava/lang/String;", code, max_locals);
    cw.set_method_debug(
        "toString",
        "()Ljava/lang/String;",
        None,
        &[("this".to_string(), format!("L{fq};"), 0)],
    );
}

/// `Arrays.equals`/`Arrays.hashCode`/`Arrays.toString` parameter descriptor for an array member: a
/// primitive specialized array has its own overload (`[I`), a reference `Array<T>` uses
/// `[Ljava/lang/Object;` (array covariance lets a `String[]`/`Enum[]` flow in). Keyed off the array
/// KIND (its class), not the element — `Array<Int>` is a reference `Integer[]`, not `[I`.
fn arrays_param_desc(array: Ty) -> String {
    if array.is_reference_array() {
        "[Ljava/lang/Object;".to_string()
    } else {
        type_descriptor(array)
    }
}
