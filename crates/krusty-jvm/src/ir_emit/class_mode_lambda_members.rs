//! Remaining members of a class-mode lambda after its erased invoke plan is selected.

use super::*;

/// Take the lambda classes recorded while emitting the class just finished, and write them.
/// Draining per class keeps a synthetic next to its enclosing class in the output order.
pub(super) fn drain_lambda_classes(env: &EmitEnv, opts: &EmitOptions) -> Vec<(String, Vec<u8>)> {
    if env.run.emission_failed() {
        env.run.lambda_classes.borrow_mut().clear();
        return Vec::new();
    }
    let plans: Vec<LambdaClassPlan> = env.run.lambda_classes.borrow_mut().drain(..).collect();
    let mut written = env.run.lambda_classes_written.borrow_mut();
    let mut out = Vec::new();
    for plan in plans {
        // A body can be EMITTED more than once (a class property initializer is emitted into every
        // constructor) while still being one source lambda, and two plans must never resolve to the
        // same class name — the output is a plain list, so a duplicate would silently overwrite the
        // other on disk.
        if !written.insert((plan.impl_owner.clone(), plan.identity)) {
            continue;
        }
        out.push(build_lambda_class(&plan, opts));
    }
    out
}

/// Write one synthetic class for a SAM conversion that cannot use `invokedynamic`.
///
/// Kotlin function lambdas selected for class mode have already become IR classes. Keeping this
/// path SAM-only makes a missed realization an emission error instead of a second implementation.
fn build_lambda_class(plan: &LambdaClassPlan, opts: &EmitOptions) -> (String, Vec<u8>) {
    const OBJECT: &str = "java/lang/Object";
    let mut cw = new_writer_generic(&plan.internal, None, OBJECT, opts);
    cw.set_access(0x0030); // ACC_FINAL | ACC_SUPER
    cw.add_interface(&plan.iface);
    if plan.function_adapter {
        cw.add_interface("kotlin/jvm/internal/FunctionAdapter");
    }

    let field_descs: Vec<String> = plan.captures.iter().map(|t| type_descriptor(*t)).collect();
    for (index, desc) in field_descs.iter().enumerate() {
        // Captured values never change after construction.
        cw.add_field(0x0012, &format!("$captured${index}"), desc); // ACC_PRIVATE | ACC_FINAL
    }

    // <init>: store captures, then delegate to the superclass. `this` plus every capture must be
    // covered by `max_locals`, or the class fails verification before any of it runs.
    let capture_words: u16 = plan.captures.iter().map(|t| slot_words(*t)).sum();
    let mut ctor = CodeBuilder::new(1 + capture_words);
    let mut slot: u16 = 1;
    let mut capture_slots = Vec::new();
    for ty in &plan.captures {
        capture_slots.push(slot);
        slot += slot_words(*ty);
    }
    ctor.aload(0);
    let sup = cw.methodref(OBJECT, "<init>", "()V");
    ctor.invokespecial(sup, 0, 0);
    for (index, ty) in plan.captures.iter().enumerate() {
        ctor.aload(0);
        load_slot(&mut ctor, capture_slots[index], *ty);
        let field = cw.fieldref(
            &plan.internal,
            &format!("$captured${index}"),
            &field_descs[index],
        );
        ctor.putfield(field, slot_words(*ty) as i32 + 1);
    }
    ctor.ret_void();
    let ctor_desc = format!("({})V", field_descs.concat());
    cw.add_method(0x0000, "<init>", &ctor_desc, &ctor);

    // `invoke` at the interface's erased descriptor — the slot the JVM dispatches through. Captures
    // come off the fields, the arguments off the frame, and both are converted into the physical
    // types the implementation method declares.
    let (sam_params, sam_ret) = krusty::jvm::names::parse_method_descriptor(&plan.sam_desc)
        .unwrap_or_else(|| (Vec::new(), "V"));
    let (impl_params, impl_ret) =
        parse_physical_method_desc(&plan.impl_desc).unwrap_or_else(|| (Vec::new(), Ty::Unit));
    let own_params = impl_params
        .get(plan.captures.len()..)
        .unwrap_or(&[])
        .to_vec();
    let mut invoke_locals: u16 = 1;
    let mut arg_slots = Vec::new();
    for param in &sam_params {
        arg_slots.push(invoke_locals);
        invoke_locals += if *param == "J" || *param == "D" { 2 } else { 1 };
    }
    let mut invoke = CodeBuilder::new(invoke_locals);
    for (index, ty) in plan.captures.iter().enumerate() {
        invoke.aload(0);
        let field = cw.fieldref(
            &plan.internal,
            &format!("$captured${index}"),
            &field_descs[index],
        );
        invoke.getfield(field, slot_words(*ty) as i32);
    }
    for (index, physical) in sam_params.iter().enumerate() {
        let want = own_params.get(index).copied().unwrap_or(Ty::Unit);
        if *physical == "J" {
            invoke.lload(arg_slots[index]);
        } else if *physical == "D" {
            invoke.dload(arg_slots[index]);
        } else if *physical == "F" {
            invoke.fload(arg_slots[index]);
        } else if descriptor_is_reference(physical) {
            invoke.aload(arg_slots[index]);
            let wanted = type_descriptor(want);
            if !matches!(want, Ty::Unit) && !descriptor_is_reference(&wanted) {
                // The erased slot carries a wrapper wherever the body wants a scalar.
                unbox_prim_from_descriptor(&mut cw, &mut invoke, physical, want);
            } else if wanted != *physical {
                // The implementation may have a more specific reference type than the SAM slot.
                let internal = wanted
                    .strip_prefix('L')
                    .and_then(|rest| rest.strip_suffix(';'))
                    .map(str::to_owned)
                    .unwrap_or(wanted);
                let target = cw.class_ref(&internal);
                invoke.checkcast(target);
            }
        } else {
            invoke.iload(arg_slots[index]);
        }
    }
    let impl_words: i32 = impl_params.iter().map(|t| slot_words(*t) as i32).sum();
    let impl_ref = if plan.owner_is_interface {
        cw.interface_methodref(&plan.impl_owner, &plan.impl_name, &plan.impl_desc)
    } else {
        cw.methodref(&plan.impl_owner, &plan.impl_name, &plan.impl_desc)
    };
    invoke.invokestatic(impl_ref, impl_words, slot_words(impl_ret) as i32);
    if descriptor_is_reference(sam_ret) && !descriptor_is_reference(&type_descriptor(impl_ret)) {
        box_prim_free(&mut cw, &mut invoke, impl_ret);
    }
    if sam_ret == "V" {
        match slot_words(impl_ret) {
            1 => invoke.pop(),
            2 => invoke.pop2(),
            _ => {}
        }
        invoke.ret_void();
    } else if descriptor_is_reference(sam_ret) {
        invoke.areturn();
    } else {
        return_primitive(&mut invoke, impl_ret);
    }
    // ACC_PUBLIC | ACC_FINAL: the interface slot, implemented once.
    cw.add_method(0x0011, &plan.sam_method, &plan.sam_desc, &invoke);
    finish_lambda_class(cw, plan, &field_descs)
}

/// Load a value of `ty` from a local slot — the constructor's capture parameters, which arrive in the
/// implementation's physical types rather than all as references.
fn load_slot(code: &mut CodeBuilder, slot: u16, ty: Ty) {
    match ty {
        Ty::Long => code.lload(slot),
        Ty::Double => code.dload(slot),
        Ty::Float => code.fload(slot),
        Ty::Int | Ty::Short | Ty::Byte | Ty::Char | Ty::Boolean => code.iload(slot),
        _ => code.aload(slot),
    }
}

/// Return a primitive result of `ty` (the non-reference SAM return case).
fn return_primitive(code: &mut CodeBuilder, ty: Ty) {
    match ty {
        Ty::Long => code.lreturn(),
        Ty::Double => code.dreturn(),
        Ty::Float => code.freturn(),
        Ty::Unit => code.ret_void(),
        _ => code.ireturn(),
    }
}

/// The members after the SAM slot: a fun-interface adapter's delegate and equality, and the
/// singleton `INSTANCE`.
pub(super) fn finish_lambda_class(
    mut cw: ClassWriter,
    plan: &LambdaClassPlan,
    field_descs: &[String],
) -> (String, Vec<u8>) {
    if plan.function_adapter {
        assert_eq!(
            plan.captures.len(),
            1,
            "a FunctionAdapter SAM captures exactly its callable reference"
        );
        let delegate_field = cw.fieldref(&plan.internal, "$captured$0", &field_descs[0]);

        let mut delegate = CodeBuilder::new(1);
        delegate.aload(0);
        delegate.getfield(delegate_field, 1);
        delegate.areturn();
        cw.add_method(
            0x0011,
            "getFunctionDelegate",
            "()Lkotlin/Function;",
            &delegate,
        );

        let mut equals = CodeBuilder::new(2);
        let not_same = equals.new_label();
        let adapter = equals.new_label();
        equals.aload(0);
        equals.aload(1);
        equals.if_acmpne(not_same);
        equals.push_int(1, &mut cw);
        equals.ireturn();
        equals.bind(not_same);
        equals.aload(1);
        let function_adapter = cw.class_ref("kotlin/jvm/internal/FunctionAdapter");
        equals.instance_of(function_adapter);
        equals.ifne(adapter);
        equals.push_int(0, &mut cw);
        equals.ireturn();
        equals.bind(adapter);
        equals.aload(0);
        equals.getfield(delegate_field, 1);
        equals.aload(1);
        equals.checkcast(function_adapter);
        let get_delegate = cw.interface_methodref(
            "kotlin/jvm/internal/FunctionAdapter",
            "getFunctionDelegate",
            "()Lkotlin/Function;",
        );
        equals.invokeinterface(get_delegate, 0, 1);
        let object_equals = cw.methodref("java/lang/Object", "equals", "(Ljava/lang/Object;)Z");
        equals.invokevirtual(object_equals, 1, 1);
        equals.ireturn();
        equals.link();
        cw.add_method(0x0011, "equals", "(Ljava/lang/Object;)Z", &equals);

        let mut hash_code = CodeBuilder::new(1);
        hash_code.aload(0);
        hash_code.getfield(delegate_field, 1);
        let object_hash = cw.methodref("java/lang/Object", "hashCode", "()I");
        hash_code.invokevirtual(object_hash, 0, 1);
        hash_code.ireturn();
        cw.add_method(0x0011, "hashCode", "()I", &hash_code);
    }

    if plan.captures.is_empty() {
        let instance_desc = format!("L{};", plan.internal);
        cw.add_field(0x0019, "INSTANCE", &instance_desc); // ACC_PUBLIC | ACC_STATIC | ACC_FINAL
        let mut clinit = CodeBuilder::new(0);
        let class_index = cw.class_ref(&plan.internal);
        clinit.new_obj(class_index);
        clinit.dup();
        let ctor_ref = cw.methodref(&plan.internal, "<init>", "()V");
        clinit.invokespecial(ctor_ref, 0, 0);
        let field = cw.fieldref(&plan.internal, "INSTANCE", &instance_desc);
        clinit.putstatic(field, 1);
        clinit.ret_void();
        cw.add_method(0x0008, "<clinit>", "()V", &clinit); // ACC_STATIC
    }
    (plan.internal.clone(), cw.finish())
}
