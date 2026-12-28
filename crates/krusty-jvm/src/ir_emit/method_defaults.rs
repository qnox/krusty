//! JVM realization of default-valued function and method parameters.

use super::*;
use crate::default_parameter_representation::{primitive_unbox_method, primitive_wrapper};

/// kotlinc opens an inheritable member's `$default` synthetic with a guard on the trailing marker:
/// a `super.m()` call carrying defaults cannot dispatch through the virtual forwarding stub.
fn emit_default_super_guard(
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
    marker_slot: u16,
    method_name: &str,
) {
    code.aload(marker_slot);
    let ok = code.new_label();
    code.ifnull(ok);
    let cls = cw.class_ref("java/lang/UnsupportedOperationException");
    code.new_obj(cls);
    code.dup();
    code.push_string(
        &format!(
            "Super calls with default arguments not supported in this target, function: {method_name}"
        ),
        cw,
    );
    let ctor = cw.methodref(
        "java/lang/UnsupportedOperationException",
        "<init>",
        "(Ljava/lang/String;)V",
    );
    code.invokespecial(ctor, 1, 0);
    code.athrow();
    code.bind(ok);
}

/// Whether a class can be inherited from, and therefore needs the member-default super-call guard.
fn owner_is_inheritable(ir: &IrFile, owner: &str) -> bool {
    ir.classes.iter().any(|class| {
        class.fq_name_matches(owner)
            && !class.is_object
            && (class.is_open || class.is_abstract || class.is_sealed || class.is_enum)
    })
}

/// Emit an instance method's mask-expanding `$default` synthetic.
/// The function a `$default` stub is emitted for, and its parameters' default expressions.
#[derive(Clone, Copy)]
pub(super) struct DefaultStubSource<'a> {
    pub ir: &'a IrFile,
    pub fid: u32,
    pub defaults: &'a [Option<u32>],
}

pub(super) fn emit_default_stub(
    source: DefaultStubSource<'_>,
    static_owner: Option<StaticOwner>,
    owner: &str,
    facade: &str,
    cw: &mut ClassWriter,
    env: &EmitEnv,
    is_interface: bool,
) {
    let DefaultStubSource { ir, fid, defaults } = source;
    let function = &ir.functions[fid as usize];
    let method_name = function.name.clone();
    let real_params = jvm_function_params(ir, fid);
    let boxed = default_stub_boxed_parameters(ir, fid);
    let stub_param_tys: Vec<Ty> = real_params
        .iter()
        .enumerate()
        .map(|(index, ty)| stub_parameter_type(ir, fid, index, *ty))
        .collect();
    let receiver_offset = usize::from(ir.extension_receiver_fns.contains(&fid));
    let logical_param_count = real_params
        .len()
        .checked_sub(receiver_offset)
        .expect("an extension receiver is a leading physical parameter");
    let ret = jvm_declared_ty(&function.ret);
    let owner_ty = Ty::obj(owner);
    // The `$DefaultImpls` copy of a PRIVATE member's stub (`static_owner.is_none()` distinguishes
    // it from the interface-side stub): `disable` publishes no interface-side declaration for a
    // private member, so kotlinc's holder stub invokes the holder's own receiver-first static and
    // is itself `public static synthetic` (measured on 2.4.20), not the private member's access.
    let holder_private_dispatch =
        is_interface && static_owner.is_none() && ir.method_visibility(fid).is_private();
    // A named object's `@JvmStatic` member is static, and so is its stub: neither takes the
    // receiver, whose value the stub's defaults read from the singleton instance instead.
    let singleton = super::jvm_static_members::singleton_static_owner(ir, fid);
    let stub_parameters = default_stub_params(ir, fid, owner_ty);
    let stub_parameters = &stub_parameters[usize::from(singleton.is_some())..];
    let stub_name = format!("{method_name}$default");
    let stub_desc = method_descriptor(stub_parameters, ret);
    cw.reserve_method_name(&stub_name);
    cw.reserve_descriptor(&stub_desc);
    let mut emitter = Emitter::new(
        ir,
        cw,
        env,
        EmitterOwner {
            static_owner,
            owner,
            facade,
        },
        ret,
        default_stub_roots(ir, fid, defaults),
    );
    // Default expressions are source code: an inline call among them opens the same frame, with
    // its marker store and variable-table entries, as it does in any other body.
    emitter.record_locals = true;
    emitter.regeneration_site = Some(super::bytecode_inline_call::RegenerationSite::default_stub(
        ir,
        fid,
        &stub_name,
        &stub_desc,
        env.signature_symbols,
    ));
    publish_exported_private_access(&mut emitter, fid);
    if singleton.is_none() {
        let receiver = emitter.frame.enter(FrameKey::Receiver, owner_ty);
        emitter.slots.insert(0, (receiver, owner_ty));
    }
    emitter.singleton_receiver = singleton;
    let mut param_slots = Vec::new();
    for (index, ty) in stub_param_tys.iter().enumerate() {
        let value = index as u32 + 1;
        let slot = emitter.frame.enter(FrameKey::Value(value), *ty);
        emitter.slots.insert(value, (slot, *ty));
        param_slots.push((slot, *ty));
    }
    let mask_count = default_mask_count(logical_param_count);
    let mask_slots = (0..mask_count)
        .map(|mask| {
            let slot = emitter.frame.enter(
                FrameKey::Parameter((stub_param_tys.len() + mask) as u16),
                Ty::Int,
            );
            let _ = emitter.lease_temporary(slot, Ty::Int);
            slot
        })
        .collect::<Vec<_>>();
    let marker_slot = emitter.frame.enter(
        FrameKey::Parameter((stub_param_tys.len() + mask_count) as u16),
        Ty::obj("java/lang/Object"),
    );
    let _ = emitter.lease_temporary(marker_slot, Ty::obj("java/lang/Object"));

    let mut code = CodeBuilder::new(emitter.frame.size());
    // kotlinc's stub stands on the signature line, except while a default expression runs on its
    // own lines; the call that follows the defaults returns to the signature.
    let signature_line = signature_line(ir, fid);
    if let Some(line) = signature_line {
        code.mark_line(line);
    }
    if is_interface || owner_is_inheritable(ir, owner) {
        emit_default_super_guard(emitter.cw, &mut code, marker_slot, &method_name);
    }
    emit_default_param_overwrites(
        &mut emitter,
        &mut code,
        &defaults[receiver_offset..],
        receiver_offset,
        &param_slots,
        &mask_slots,
        signature_line,
    );
    if let Some(copied) = copied_inline_body(ir, fid) {
        emit_copied_inline_body(
            &mut emitter,
            &mut code,
            env,
            CopiedInlineBody {
                fid,
                body: copied,
                parameters: &real_params,
                stub_parameter_count: stub_param_tys.len(),
                mask_count,
                signature_line,
                receiver_value: true,
                receiver: singleton.is_none().then_some(owner_ty),
            },
        );
    } else {
        if let Some(line) = signature_line {
            code.mark_line(line);
        }
        // A protected `@JvmStatic` companion member's stub, like kotlinc's, ends in a call of the
        // outer class's static proxy rather than of the companion's own method.
        let companion_proxy = super::jvm_static_members::protected_companion_static_proxy(ir, fid);
        if singleton.is_none() && companion_proxy.is_none() {
            code.aload(0);
        }
        for (index, &(slot, ty)) in param_slots.iter().enumerate() {
            load(ty, slot, &mut code);
            emit_adapted_unbox(
                ir,
                emitter.cw,
                &boxed,
                index,
                real_params[index],
                ty,
                &mut code,
            );
        }
        let argument_words: i32 = real_params.iter().map(|ty| slot_words(*ty) as i32).sum();
        let descriptor = method_descriptor(&real_params, ret);
        if holder_private_dispatch {
            let holder = format!("{owner}$DefaultImpls");
            let mut holder_params = vec![owner_ty];
            holder_params.extend_from_slice(&real_params);
            let holder_descriptor = method_descriptor(&holder_params, ret);
            let method = emitter
                .cw
                .methodref(&holder, &method_name, &holder_descriptor);
            // The receiver was loaded first, so the static target's arguments are already in order.
            code.invokestatic(method, argument_words + 1, slot_words(ret) as i32);
        } else if let Some(outer) = companion_proxy {
            let method = emitter
                .cw
                .methodref(&outer.render(), &method_name, &descriptor);
            code.invokestatic(method, argument_words, slot_words(ret) as i32);
        } else {
            let method = if is_interface {
                emitter
                    .cw
                    .interface_methodref(owner, &method_name, &descriptor)
            } else {
                emitter.cw.methodref(owner, &method_name, &descriptor)
            };
            if is_interface {
                code.invokeinterface(method, argument_words, slot_words(ret) as i32);
            } else if singleton.is_some() {
                code.invokestatic(method, argument_words, slot_words(ret) as i32);
            } else if ir.method_visibility(fid).is_private() {
                code.invokespecial(method, argument_words, slot_words(ret) as i32);
            } else {
                code.invokevirtual(method, argument_words, slot_words(ret) as i32);
            }
        }
        emit_return(ret, &mut code);
    }
    code.ensure_locals(emitter.frame.max());
    code.link();
    if emitter.run.emission_failed() {
        return;
    }
    // kotlinc's holder stub for a private member is `public static synthetic` (the private member
    // itself has no interface-side declaration, so nothing restricts the stub's reach).
    let access = if holder_private_dispatch {
        0x1009
    } else {
        default_stub_access(ir, fid)
    };
    if env
        .run
        .add_method(emitter.cw, access, &stub_name, &stub_desc, &code)
    {
        mark_stub_deprecated(ir, fid, emitter.cw, &stub_name, &stub_desc);
    }
}

/// kotlinc repeats the classic `Deprecated` attribute of a `@Deprecated` function on its
/// `$default` synthetic.
fn mark_stub_deprecated(ir: &IrFile, fid: u32, cw: &mut ClassWriter, name: &str, descriptor: &str) {
    if ir
        .function_annotations
        .get(&fid)
        .is_some_and(|annotations| annotations.deprecated())
    {
        cw.mark_method_deprecated(name, descriptor);
    }
}

/// Physical parameters of an instance method's `$default` synthetic.
pub(super) fn default_stub_params(ir: &IrFile, fid: u32, owner_ty: Ty) -> Vec<Ty> {
    let real_params = jvm_function_params(ir, fid);
    let receiver_offset = usize::from(ir.extension_receiver_fns.contains(&fid));
    let logical_param_count = real_params
        .len()
        .checked_sub(receiver_offset)
        .expect("an extension receiver is a leading physical parameter");
    let mut parameters = vec![owner_ty];
    parameters.extend(
        real_params
            .iter()
            .enumerate()
            .map(|(index, ty)| stub_parameter_type(ir, fid, index, *ty)),
    );
    parameters.extend(std::iter::repeat_n(
        Ty::Int,
        default_mask_count(logical_param_count),
    ));
    parameters.push(Ty::obj("java/lang/Object"));
    parameters
}

pub(super) fn default_stub_boxed_parameters(ir: &IrFile, fid: u32) -> HashMap<usize, Ty> {
    ir.default_stub_boxed_params
        .get(&fid)
        .map(|parameters| parameters.iter().copied().collect())
        .unwrap_or_default()
}

pub(super) fn stub_parameter_type(ir: &IrFile, fid: u32, index: usize, physical: Ty) -> Ty {
    default_stub_boxed_parameters(ir, fid)
        .get(&index)
        .copied()
        .unwrap_or(physical)
}

pub(super) fn emit_primitive_value_of(cw: &mut ClassWriter, primitive: Ty, code: &mut CodeBuilder) {
    let Some(wrapper) = primitive_wrapper(primitive) else {
        return;
    };
    let owner = wrapper
        .obj_internal()
        .expect("a primitive wrapper names its class")
        .render();
    let method = cw.methodref(
        &owner,
        "valueOf",
        &format!(
            "({}){}",
            type_descriptor(primitive),
            type_descriptor(wrapper)
        ),
    );
    code.invokestatic(method, slot_words(primitive) as i32, 1);
}

pub(super) fn emit_primitive_box_if_needed(
    cw: &mut ClassWriter,
    produced: Ty,
    slot: Ty,
    code: &mut CodeBuilder,
) {
    if primitive_wrapper(produced) == Some(slot) {
        emit_primitive_value_of(cw, produced, code);
    }
}

/// Whether `expr` already ends in a value-class `box-impl` (or its null-safe wrapper).
/// kotlinc treats boxing an unboxed value class into a reference supertype default slot as
/// the coercion itself and emits no trailing `checkcast` before storing the slot.
pub(crate) fn is_value_class_box_result(ir: &IrFile, expr: ExprId) -> bool {
    match ir.expr(expr) {
        IrExpr::Call { callee, .. } => match callee.as_ref() {
            Callee::ValueClassAdapter {
                adapter: krusty::ir::ValueClassAdapter::Box,
                ..
            } => true,
            Callee::Static { name, .. } => name == "box-impl",
            _ => false,
        },
        IrExpr::Block {
            value: Some(value), ..
        } => is_value_class_box_result(ir, *value),
        IrExpr::When { branches, .. } => {
            ir.jvm_value_class_null_guards.contains(&expr) || is_when_box_result(ir, branches)
        }
        _ => false,
    }
}

fn is_when_box_result(ir: &IrFile, branches: &[(Option<ExprId>, ExprId)]) -> bool {
    let mut has_box = false;
    for &(_, value) in branches {
        if matches!(ir.expr(value), IrExpr::Const(krusty::ir::IrConst::Null)) {
            continue;
        }
        if !is_value_class_box_result(ir, value) {
            return false;
        }
        has_box = true;
    }
    has_box
}

/// Narrow a default value to its parameter slot when the value's class is a proper subtype.
fn emit_default_store_narrowing(
    cw: &mut ClassWriter,
    produced: Ty,
    slot: Ty,
    code: &mut CodeBuilder,
) {
    if produced == Ty::Null || !produced.is_reference() || !slot.is_reference() {
        return;
    }
    if krusty::jvm::names::same_type_descriptor(produced, slot) {
        return;
    }
    let Some(internal) = super::checkcast_internal(slot) else {
        return;
    };
    let class = cw.class_ref(&internal);
    code.checkcast(class);
}

pub(super) fn emit_omitted_default_placeholder(
    ir: &IrFile,
    cw: &mut ClassWriter,
    real: Ty,
    stub: Ty,
    code: &mut CodeBuilder,
) {
    if crate::default_parameter_representation::scalar_stub_value_class(ir, real, stub).is_some() {
        push_zero(real, code, cw);
        emit_box_impl(ir, cw, &stub, code);
        return;
    }
    if primitive_wrapper(real) == Some(stub) {
        push_zero(real, code, cw);
        emit_primitive_value_of(cw, real, code);
        return;
    }
    push_zero(stub, code, cw);
}

pub(super) fn emit_adapted_unbox(
    ir: &IrFile,
    cw: &mut ClassWriter,
    boxed: &HashMap<usize, Ty>,
    index: usize,
    real: Ty,
    stub: Ty,
    code: &mut CodeBuilder,
) {
    if primitive_wrapper(real) == Some(stub) {
        let owner = stub
            .obj_internal()
            .expect("a primitive wrapper names its class")
            .render();
        let method = primitive_unbox_method(real).expect("a JVM primitive has an unbox method");
        let unbox = cw.methodref(&owner, method, &format!("(){}", type_descriptor(real)));
        code.invokevirtual(unbox, 0, slot_words(real) as i32);
        return;
    }
    if let Some(value_class) = boxed.get(&index) {
        emit_unbox_impl(ir, cw, value_class, code);
    }
}

/// A static `$default` stub's trailing marker is constructor-specific only for a value-class
/// `constructor-impl`; every function stub uses plain `Object`.
pub(super) fn static_default_stub_marker(ir: &IrFile, fid: u32) -> Ty {
    if ir.jvm_value_class_constructor_impls.contains_key(&fid) {
        Ty::obj("kotlin/jvm/internal/DefaultConstructorMarker")
    } else {
        Ty::obj("java/lang/Object")
    }
}

pub(super) fn static_default_stub_params(ir: &IrFile, fid: u32) -> Vec<Ty> {
    let marker = static_default_stub_marker(ir, fid);
    let function = &ir.functions[fid as usize];
    let mut parameters = jvm_function_params(ir, fid);
    for (index, parameter) in parameters.iter_mut().enumerate() {
        *parameter = stub_parameter_type(ir, fid, index, *parameter);
    }
    let receiver_prefix = usize::from(function.is_static && function.dispatch_receiver.is_some())
        + usize::from(ir.extension_receiver_fns.contains(&fid));
    let logical_parameter_count = parameters
        .len()
        .checked_sub(receiver_prefix)
        .expect("callable receivers are leading physical parameters");
    parameters.extend(std::iter::repeat_n(
        Ty::Int,
        default_mask_count(logical_parameter_count),
    ));
    parameters.push(marker);
    parameters
}

pub(super) fn default_stub_access(ir: &IrFile, fid: u32) -> u16 {
    let visibility = match ir.method_visibility(fid) {
        krusty::types::Visibility::Private | krusty::types::Visibility::PackagePrivate => 0x0000,
        // Generated nested and lambda classes invoke this helper directly; kotlinc therefore
        // exposes a protected declaration's `$default` stub publicly.
        krusty::types::Visibility::Protected
        | krusty::types::Visibility::Internal
        | krusty::types::Visibility::Public => 0x0001,
    };
    visibility | 0x1008
}

/// The declaration's signature line, where a default stub's own instructions stand. An accessor
/// records only its declaration line, which is its header's.
pub(super) fn signature_line(ir: &IrFile, fid: u32) -> Option<u32> {
    ir.function_position(fid).header_line()
}

/// Whether `expression` is, beneath the coercions and bottom value that carry it, a call of an
/// inline function whose compiled body the backend splices.
fn is_spliced_inline_call(ir: &IrFile, mut expression: ExprId) -> bool {
    loop {
        match ir.expr(expression) {
            IrExpr::TypeOp {
                op: krusty::ir::IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => expression = *arg,
            IrExpr::BottomValue { producer, .. } => expression = *producer,
            IrExpr::Call { callee, .. } => {
                return matches!(
                    **callee,
                    krusty::ir::Callee::Static { inline, .. }
                        if inline != krusty::libraries::InlineKind::None
                );
            }
            _ => return false,
        }
    }
}

pub(super) fn emit_default_param_overwrites(
    emitter: &mut Emitter<'_>,
    code: &mut CodeBuilder,
    defaults: &[Option<u32>],
    receiver_offset: usize,
    param_slots: &[(u16, Ty)],
    mask_slots: &[u16],
    signature_line: Option<u32>,
) {
    let logical_param_count = param_slots
        .len()
        .checked_sub(receiver_offset)
        .expect("an extension receiver is a leading physical parameter");
    for (index, default) in defaults.iter().enumerate().take(logical_param_count) {
        if let Some(expression) = default {
            let (slot, ty) = param_slots[index + receiver_offset];
            // Each mask test stands on the signature line, which a preceding default's own line
            // no longer is.
            if let Some(line) = signature_line {
                code.mark_line(line);
            }
            code.iload(mask_slots[index / 32]);
            code.push_int(default_mask_bit(index), emitter.cw);
            code.iand();
            let skip = code.new_label();
            code.ifeq(skip);
            mark_default_fill(emitter, *expression, code);
            let produced = emitter.with_parameter_default(|emitter| {
                emitter.emit_value(*expression, code);
                ir_ty_to_jvm(&emitter.value_ty(*expression))
            });
            let boxed_value_class =
                crate::default_parameter_representation::scalar_stub_value_class(
                    emitter.ir, produced, ty,
                )
                .is_some();
            if boxed_value_class {
                emit_box_impl(emitter.ir, emitter.cw, &ty, code);
            } else {
                emit_primitive_box_if_needed(emitter.cw, produced, ty, code);
            }
            // A lambda class, or a `String` stored into `CharSequence`, is narrower than the
            // slot. kotlinc `checkcast`s to the slot's class; `Object` needs none, `null`
            // is already that type, and a value-class `box-impl` directly coerces into its
            // reference supertype slot without a trailing `checkcast`.
            if !boxed_value_class && !is_value_class_box_result(emitter.ir, *expression) {
                emit_default_store_narrowing(emitter.cw, produced, ty, code);
            }
            store(ty, slot, code);
            code.bind(skip);
            // kotlinc forgets its last line after an inlined body (`markLineNumberAfterInlineIfNeeded`),
            // so the stub's next mark is written even on the line the inlined default ran under.
            if is_spliced_inline_call(emitter.ir, *expression) {
                code.forget_line();
            }
        }
    }
}

/// kotlinc stores a masked default into its parameter as a statement at the default expression's
/// position, so the fill opens on that expression's first line before the value's own code marks
/// any line. The value's first operand may mark another line at that same offset (a call whose
/// argument starts on the next line); kotlinc's table keeps both entries.
pub(super) fn mark_default_fill(
    emitter: &mut Emitter<'_>,
    default: ExprId,
    code: &mut CodeBuilder,
) {
    emitter.mark_line_before_operands(default, code);
}

pub(crate) fn body_has_reified_markers(ir: &IrFile, expression: krusty::ir::ExprId) -> bool {
    if matches!(
        ir.expr(expression),
        IrExpr::ReifiedClassMarker { .. } | IrExpr::ReifiedTypeOp { .. }
    ) || ir.reified_markers.arrays.contains_key(&expression)
        || ir
            .reified_markers
            .catches
            .get(&expression)
            .is_some_and(|markers| markers.iter().any(Option::is_some))
    {
        return true;
    }
    let mut found = false;
    krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| {
        found |= body_has_reified_markers(ir, child);
    });
    found
}

/// The stub evaluates default expressions, and an inline stub re-emits the body. Both use the
/// same private-access accessors as the method the splicer copies.
pub(super) fn publish_exported_private_access(emitter: &mut Emitter<'_>, fid: u32) {
    let exports = super::static_accessors::method_exports_private_calls(
        emitter.ir,
        &emitter.run.static_accessor_plan.borrow(),
        fid,
    );
    emitter.method_exports_private_access = exports;
    emitter.export_private_calls = exports;
}

/// The receivers a `$default` stub takes ahead of its logical parameters.
fn default_stub_receiver_prefix(ir: &IrFile, fid: u32) -> usize {
    let function = &ir.functions[fid as usize];
    usize::from(function.is_static && function.dispatch_receiver.is_some())
        + usize::from(ir.extension_receiver_fns.contains(&fid))
}

/// How many `$default` mask words the stub of `fid` takes.
pub(crate) fn default_stub_mask_count(ir: &IrFile, fid: u32) -> usize {
    let logical_param_count = jvm_function_params(ir, fid)
        .len()
        .checked_sub(default_stub_receiver_prefix(ir, fid))
        .expect("callable receivers are leading physical parameters");
    default_mask_count(logical_param_count)
}

/// The descriptor of a static function's `$default` stub: its parameters as the stub stores them,
/// the mask words, then the `marker`.
pub(crate) fn default_stub_descriptor(ir: &IrFile, fid: u32, marker: Ty) -> String {
    let stub_param_tys = jvm_function_params(ir, fid)
        .iter()
        .enumerate()
        .map(|(index, parameter)| stub_parameter_type(ir, fid, index, *parameter))
        .collect::<Vec<_>>();
    method_descriptor(
        &stub_param_tys
            .iter()
            .copied()
            .chain(std::iter::repeat_n(
                Ty::Int,
                default_stub_mask_count(ir, fid),
            ))
            .chain(std::iter::once(marker))
            .collect::<Vec<_>>(),
        jvm_declared_ty(&ir.functions[fid as usize].ret),
    )
}

/// Emit a facade-style static function `$default` synthetic.
pub(super) fn emit_facade_default_stub(
    source: DefaultStubSource<'_>,
    static_owner: StaticOwner,
    facade: &str,
    cw: &mut ClassWriter,
    env: &EmitEnv,
    marker: Ty,
) {
    let DefaultStubSource { ir, fid, defaults } = source;
    let function = &ir.functions[fid as usize];
    let method_name = function.name.clone();
    let real_params = jvm_function_params(ir, fid);
    let boxed = default_stub_boxed_parameters(ir, fid);
    let stub_param_tys = real_params
        .iter()
        .enumerate()
        .map(|(index, parameter)| stub_parameter_type(ir, fid, index, *parameter))
        .collect::<Vec<_>>();
    let ret = jvm_declared_ty(&function.ret);
    let receiver_prefix = default_stub_receiver_prefix(ir, fid);
    let extension_prefix = usize::from(ir.extension_receiver_fns.contains(&fid));
    let logical_param_count = real_params
        .len()
        .checked_sub(receiver_prefix)
        .expect("callable receivers are leading physical parameters");
    let stub_name = format!("{method_name}$default");
    let stub_desc = default_stub_descriptor(ir, fid, marker);
    cw.seed_utf8(&stub_name);
    cw.seed_utf8(&stub_desc);
    let mut emitter = Emitter::new(
        ir,
        cw,
        env,
        EmitterOwner {
            static_owner: Some(static_owner),
            owner: facade,
            facade,
        },
        ret,
        default_stub_roots(ir, fid, defaults),
    );
    // Default expressions are source code: an inline call among them opens the same frame, with
    // its marker store and variable-table entries, as it does in any other body.
    emitter.record_locals = true;
    emitter.regeneration_site = Some(super::bytecode_inline_call::RegenerationSite::default_stub(
        ir,
        fid,
        &stub_name,
        &stub_desc,
        env.signature_symbols,
    ));
    publish_exported_private_access(&mut emitter, fid);
    let mut param_slots = Vec::new();
    for (index, ty) in stub_param_tys.iter().enumerate() {
        let slot = emitter.frame.enter(FrameKey::Value(index as u32), *ty);
        emitter.slots.insert(index as u32, (slot, *ty));
        param_slots.push((slot, *ty));
    }
    let mask_count = default_mask_count(logical_param_count);
    let mask_slots = (0..mask_count)
        .map(|mask| {
            let slot = emitter.frame.enter(
                FrameKey::Parameter((stub_param_tys.len() + mask) as u16),
                Ty::Int,
            );
            let _ = emitter.lease_temporary(slot, Ty::Int);
            slot
        })
        .collect::<Vec<_>>();
    let marker_slot = emitter.frame.enter(
        FrameKey::Parameter((stub_param_tys.len() + mask_count) as u16),
        marker,
    );
    let _ = emitter.lease_temporary(marker_slot, marker);
    let mut code = CodeBuilder::new(emitter.frame.size());
    // The stub's first line is the signature. The function method itself does not record that
    // line: its table opens on the body, after the inline-depth marker.
    let signature_line = signature_line(ir, fid);
    if let Some(line) = signature_line {
        code.mark_line(line);
    }
    emit_default_param_overwrites(
        &mut emitter,
        &mut code,
        &defaults[extension_prefix..],
        receiver_prefix,
        &param_slots,
        &mask_slots,
        signature_line,
    );
    if let Some(body) = copied_inline_body(ir, fid) {
        emit_copied_inline_body(
            &mut emitter,
            &mut code,
            env,
            CopiedInlineBody {
                fid,
                body,
                parameters: &real_params,
                stub_parameter_count: stub_param_tys.len(),
                mask_count,
                signature_line,
                receiver_value: false,
                receiver: None,
            },
        );
    } else {
        if let Some(line) = signature_line {
            code.mark_line(line);
        }
        for (index, &(slot, ty)) in param_slots.iter().enumerate() {
            load(ty, slot, &mut code);
            emit_adapted_unbox(
                ir,
                emitter.cw,
                &boxed,
                index,
                real_params[index],
                ty,
                &mut code,
            );
        }
        let argument_words = real_params.iter().map(|ty| slot_words(*ty) as i32).sum();
        let descriptor = method_descriptor(&real_params, ret);
        let owner = if static_owner == StaticOwner::Facade {
            emitter.file_function_owner(fid)
        } else {
            facade.to_string()
        };
        let method = emitter.cw.methodref(&owner, &method_name, &descriptor);
        code.invokestatic(method, argument_words, slot_words(ret) as i32);
        emit_return(ret, &mut code);
    }
    code.ensure_locals(emitter.frame.max());
    code.link();
    let mut stub_params = stub_param_tys;
    stub_params.extend(std::iter::repeat_n(
        Ty::Int,
        default_mask_count(logical_param_count),
    ));
    stub_params.push(marker);
    let descriptor = method_descriptor(&stub_params, ret);
    if env.run.add_method(
        emitter.cw,
        default_stub_access(ir, fid),
        &stub_name,
        &descriptor,
        &code,
    ) {
        mark_stub_deprecated(ir, fid, emitter.cw, &stub_name, &descriptor);
    }
}

/// The JVM name of a call to `bridge_name` (`foo$default`). A non-private inline body publishes
/// `access$` plus that selected bridge; every other caller keeps the bridge name and descriptor.
pub(super) fn default_call_name(
    ir: &IrFile,
    export_private: bool,
    function: u32,
    bridge_name: &str,
) -> String {
    if super::static_accessors::inline_exports_private_call(ir, export_private, function) {
        format!("access${bridge_name}")
    } else {
        bridge_name.to_owned()
    }
}

/// Return the frame cursor to the first mask slot.
///
/// The default prefix has used the mask, and kotlinc's inlined body allocates its first local in
/// that slot. The temporary leases stay: stack maps at the prefix still describe the entry locals.
fn unbox_stub_parameters(
    emitter: &mut Emitter<'_>,
    code: &mut CodeBuilder,
    copied: &CopiedInlineBody<'_>,
) {
    let ir = emitter.ir;
    let boxed = default_stub_boxed_parameters(ir, copied.fid);
    let mut indices = boxed.keys().copied().collect::<Vec<_>>();
    indices.sort_unstable();
    // A member stub's values follow its receiver in the slot map; a facade stub's lead it.
    let receiver = usize::from(copied.receiver_value);
    for index in indices {
        let (Some(real), Some(&(slot, stub))) = (
            copied.parameters.get(index),
            emitter.slots.get(&((index + receiver) as u32)),
        ) else {
            panic!(
                "a stub's boxed parameter {index} of function {} has no parameter slot",
                copied.fid
            );
        };
        let real = krusty::jvm::physical_type::ir_ty_to_jvm(real);
        if real == stub {
            continue;
        }
        load(stub, slot, code);
        emit_adapted_unbox(ir, emitter.cw, &boxed, index, real, stub, code);
        let target = emitter
            .frame
            .enter_temp(super::frame_map::TempRole::InlineArgument, real)
            .slot();
        store(real, target, code);
        emitter
            .slots
            .insert((index + receiver) as u32, (target, real));
    }
}

fn release_default_stub_suffix(
    emitter: &mut Emitter<'_>,
    parameter_count: usize,
    mask_count: usize,
) {
    emitter
        .frame
        .leave(FrameKey::Parameter((parameter_count + mask_count) as u16));
    for mask in (0..mask_count).rev() {
        emitter
            .frame
            .leave(FrameKey::Parameter((parameter_count + mask) as u16));
    }
    // The body starts in the first mask slot, so the leases over the mask and marker slots no
    // longer bound where it is laid out.
    let first = emitter.frame.size();
    emitter.temporaries.hand_back_from(first);
}

/// Expression roots emitted inside a `$default` stub: the default-parameter initializers,
/// together with any copied inline function body emitted directly in the stub tail.
fn default_stub_roots<'a>(
    ir: &'a IrFile,
    fid: u32,
    defaults: &'a [Option<u32>],
) -> impl Iterator<Item = ExprId> + 'a {
    defaults
        .iter()
        .flatten()
        .copied()
        .chain(copied_inline_body(ir, fid))
}

/// The body an inline function's `$default` stub carries. kotlinc's stub calls the function
/// after applying the defaults, and its inliner then copies the body over that call, for every
/// emitted inline function, whatever its owner, visibility, reified or suspend shape.
fn copied_inline_body(ir: &IrFile, fid: u32) -> Option<ExprId> {
    ir.functions[fid as usize]
        .body
        .filter(|_| ir.inline_fns.contains(&fid))
}

/// The stub facts a copied inline body is emitted against.
struct CopiedInlineBody<'a> {
    fid: u32,
    body: ExprId,
    /// The function's own physical parameters, which the stub's parameters hold.
    parameters: &'a [Ty],
    stub_parameter_count: usize,
    mask_count: usize,
    signature_line: Option<u32>,
    /// Whether common IR numbers a receiver as value 0, so the parameters start at value 1. A
    /// member's stub always does, a `@JvmStatic` singleton member's included, although that stub
    /// takes no physical receiver.
    receiver_value: bool,
    /// The stub's leading physical receiver, in slot 0 and its LocalVariableTable; a static stub
    /// has none.
    receiver: Option<Ty>,
}

/// Emit an inline function's body after the stub's default prefix, as kotlinc's inliner leaves it
/// in place of the call: the call's arguments are the stub's own parameters, so the body reads
/// them in place. The function's parameter guards run first, then its `$i$f$` marker, which
/// overwrites the first mask slot.
fn emit_copied_inline_body(
    emitter: &mut Emitter<'_>,
    code: &mut CodeBuilder,
    env: &EmitEnv,
    copied: CopiedInlineBody<'_>,
) {
    let ir = emitter.ir;
    let fid = copied.fid;
    let receiver_value = copied.receiver_value;
    // The mask and marker parameters sit in the slots the body reuses. The default prefix has
    // already recorded its stack map against the method's entry locals, so the frame cursor can
    // return to the first of those slots.
    // A parameter the stub takes boxed (a value class, or a primitive-bounded type parameter with
    // a default) is unboxed into a fresh local the body reads, as kotlinc's inlined call binds its
    // argument.
    unbox_stub_parameters(emitter, code, &copied);
    release_default_stub_suffix(emitter, copied.stub_parameter_count, copied.mask_count);
    // A default expression may have moved the current line into its own body. The ordinary
    // method-entry checks resume at the declaration signature; `mark_line` naturally deduplicates
    // this when the default and signature share one line.
    if let Some(line) = copied.signature_line {
        code.mark_line(line);
    }
    super::method_entry::emit(
        fid,
        copied.parameters,
        receiver_value,
        None,
        env,
        emitter,
        code,
    );
    let inline_marker =
        super::function_debug::opens_with_inline_depth_marker(ir, fid, receiver_value).then(|| {
            let slot = emitter
                .frame
                .enter_temp(super::frame_map::TempRole::InlineDepthMarker, Ty::Int)
                .slot();
            code.push_int(0, emitter.cw);
            store(Ty::Int, slot, code);
            (slot, code.bytes.len() as u16)
        });
    // The signature line is already in effect at pc 0. The body restates that same line on the
    // expression after the inline-depth marker.
    code.forget_line();
    // From here on the stub writes the function's own body, as its method does: its locals are
    // described and its `finally` copies marked.
    emitter.function = Some(fid);
    emitter.finally_markers = true;
    let transformed = env.emit_time_machines.transformed(fid);
    emitter.record_locals =
        super::function_debug::body_records_locals(ir, fid, transformed.is_some());
    // A `suspend inline` body is copied as its inlining callers take it, the `$$forInline` shape:
    // its suspension points pass the stub's `$completion` between their inline markers.
    if let Some(machine) = transformed {
        let completion = copied
            .parameters
            .len()
            .checked_sub(1)
            .and_then(|index| u32::try_from(index).ok())
            .expect("a transformed suspend function has a physical completion parameter")
            + u32::from(receiver_value);
        emitter.arm_transformed_machine(machine, Some(completion));
        emitter.leave_inlined_invokes_unmarked(
            crate::suspend_inline_functions::inlined_invokes(
                ir,
                fid,
                crate::suspend_inline_functions::for_inline_copy(ir, fid),
                env.emit_time_machines,
                machine,
            ),
            machine,
        );
    }
    emitter.emit(copied.body, code);
    if jvm_declared_ty(&ir.functions[fid as usize].ret) == Ty::Unit
        && !emitter.discarding_diverges(copied.body)
    {
        // As in the function's own method, the implicit `return` stands on the closing brace.
        if let Some(close) = ir.function_position(fid).close_line {
            code.mark_line(close);
        }
        code.ret_void();
    }
    if let Some((slot, start)) = inline_marker {
        let marker_name = format!("$i$f${}", ir.name_before_part_suffix(fid));
        code.add_local_entry(start, None, slot, &marker_name, "I");
    }
    // The body's locals still in scope at its end precede the parameters, as in the method.
    if emitter.record_locals {
        let locals = std::mem::take(&mut emitter.open_locals);
        emitter.record_open_locals(locals, |_| None, code);
    }
    record_stub_parameter_locals(ir, fid, copied.parameters, copied.receiver, code);
}

/// The receiver and real parameters of an inline `$default` stub, covering the whole method. The
/// mask and marker are not named.
fn record_stub_parameter_locals(
    ir: &IrFile,
    fid: u32,
    param_tys: &[Ty],
    receiver: Option<Ty>,
    code: &mut CodeBuilder,
) {
    let local_names =
        crate::parameter_names::default_stub_locals(ir, fid, param_tys, receiver.is_some());
    let mut slot = 0;
    if let Some(receiver) = receiver {
        code.add_local_entry(
            0,
            None,
            0,
            "$this",
            &krusty::jvm::names::type_descriptor(receiver),
        );
        slot = 1;
    }
    for (index, ty) in param_tys.iter().enumerate() {
        let name = local_names
            .as_ref()
            .and_then(|names| names.get(index))
            .cloned()
            .expect("a debug-published parameter needs its canonical source identity");
        if let Some(name) = name {
            code.add_local_entry(
                0,
                None,
                slot,
                &name,
                &krusty::jvm::names::type_descriptor(*ty),
            );
        }
        slot += slot_words(*ty);
    }
}

impl Emitter<'_> {
    /// Emit the operands a call of `fid` passes its `$default` stub after any receiver: each
    /// supplied argument (or a zero placeholder for an omitted one, with its mask bit set), the
    /// masks, then a null marker. Returns those operands' stub parameter types.
    ///
    /// A nullable-underlying value-class parameter is BOXED in the stub signature (matching
    /// `emit_default_stub`), so a supplied argument is `box-impl`d and the placeholder uses the
    /// boxed type. A non-null type parameter bounded by a JVM primitive is likewise the JDK wrapper
    /// on the stub: the placeholder is `valueOf` of the primitive zero, and a supplied primitive is
    /// boxed the same way.
    pub(super) fn emit_default_call_arguments(
        &mut self,
        e: ExprId,
        fid: u32,
        args: &[Option<ExprId>],
        param_tys: &[Ty],
        code: &mut CodeBuilder,
    ) -> Vec<Ty> {
        let boxed = default_stub_boxed_parameters(self.ir, fid);
        let mut stub_params: Vec<Ty> = param_tys
            .iter()
            .enumerate()
            .map(|(i, t)| stub_parameter_type(self.ir, fid, i, *t))
            .collect();
        // Mask bits are LOGICAL (kotlinc numbers them over the declared value parameters) — a
        // member EXTENSION's physical receiver at params[0] does not shift them, and is never
        // omitted.
        let recv_offset = usize::from(self.ir.extension_receiver_fns.contains(&fid));
        let logical_param_count = param_tys
            .len()
            .checked_sub(recv_offset)
            .expect("an extension receiver is a leading physical parameter");
        let mut masks = vec![0i32; default_mask_count(logical_param_count)];
        // Every operand the CALL synthesizes — a placeholder standing in for an omitted argument,
        // and the trailing mask/marker group — carries the call's own line, so an argument
        // supplied between two of them puts its own line in effect and the next group restores
        // the call's. A call that omits nothing synthesizes nothing, which is why an ordinary
        // call's dispatch mark sits at its invoke.
        for (i, arg) in args.iter().enumerate() {
            match arg {
                Some(a) => {
                    let source = self.emit_operand_at_slot(*a, stub_params[i], code);
                    // kotlinc converts each supplied reference argument to the stub parameter's
                    // class, so a value of a narrower class is cast to it.
                    if !boxed.contains_key(&i)
                        && source.is_reference()
                        && stub_params[i].is_reference()
                    {
                        self.coerce_reference_on_stack(source, stub_params[i], code);
                    }
                    if let Some(vc) = boxed.get(&i) {
                        emit_box_impl(self.ir, self.cw, vc, code);
                    }
                    emit_primitive_box_if_needed(
                        self.cw,
                        ir_ty_to_jvm(&source),
                        stub_params[i],
                        code,
                    );
                }
                None => {
                    self.mark_dispatch_line(e, code);
                    emit_omitted_default_placeholder(
                        self.ir,
                        self.cw,
                        param_tys[i],
                        stub_params[i],
                        code,
                    );
                    let li = i
                        .checked_sub(recv_offset)
                        .expect("an extension receiver cannot be omitted");
                    masks[li / 32] |= default_mask_bit(li);
                }
            }
        }
        self.mark_dispatch_line(e, code);
        stub_params.extend(std::iter::repeat_n(Ty::Int, masks.len()));
        for mask in masks {
            code.push_int(mask, self.cw);
        }
        code.aconst_null();
        stub_params.push(Ty::obj("java/lang/Object"));
        stub_params
    }
}

#[cfg(test)]
mod catch_marker_tests {
    use super::body_has_reified_markers;
    use krusty::ir::{IrExpr, IrFile};
    use krusty::types::{type_name, Ty};

    #[test]
    fn a_recorded_reified_catch_marks_its_try() {
        let mut ir = IrFile::default();
        let handler = ir.add_expr(IrExpr::UnitInstance);
        let thrown = ir.add_expr(IrExpr::UnitInstance);
        let expression = ir.add_expr(IrExpr::Try {
            body: thrown,
            catches: vec![krusty::ir::IrCatch::generated(
                0,
                type_name("kotlin/Throwable"),
                handler,
            )],
            finally: None,
            result: Ty::Unit,
        });
        assert!(!body_has_reified_markers(&ir, expression));
        ir.reified_markers
            .catches
            .insert(expression, vec![Some("E".to_owned())]);
        assert!(body_has_reified_markers(&ir, expression));
        let wrapper = ir.add_expr(IrExpr::Block {
            stmts: vec![expression],
            value: None,
        });
        assert!(body_has_reified_markers(&ir, wrapper));
    }
}

#[cfg(test)]
mod default_store_tests {
    use super::is_value_class_box_result;
    use krusty::ir::{
        Callee, IrConst, IrExpr, IrFile, IrWhenOrigin, NullCheck, NullCheckSite, ValueClassAdapter,
    };
    use krusty::libraries::InlineKind;
    use krusty::types::type_name;

    #[test]
    fn recognizes_value_class_box_results_and_skips_other_expressions() {
        let mut ir = IrFile::default();
        let owner = type_name("Z");
        let unit = ir.add_expr(IrExpr::UnitInstance);
        let null = ir.add_expr(IrExpr::Const(IrConst::Null));

        let box_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::ValueClassAdapter {
                adapter: ValueClassAdapter::Box,
                owner,
            }),
            dispatch_receiver: None,
            args: vec![unit],
        });
        assert!(is_value_class_box_result(&ir, box_call));

        let realized_box_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner,
                name: "box-impl".to_string(),
                descriptor: "(I)LZ;".to_string(),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![unit],
        });
        assert!(is_value_class_box_result(&ir, realized_box_call));

        let other_static_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner,
                name: "other".to_string(),
                descriptor: "(I)LZ;".to_string(),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![unit],
        });
        assert!(!is_value_class_box_result(&ir, other_static_call));

        let null_guard = ir.add_expr(IrExpr::When {
            branches: vec![(None, null)],
            origin: IrWhenOrigin::Synthesized,
        });
        ir.jvm_value_class_null_guards.insert(null_guard);
        let null_guard_block = ir.add_expr(IrExpr::Block {
            stmts: vec![unit],
            value: Some(null_guard),
        });
        assert!(is_value_class_box_result(&ir, null_guard_block));

        let unbox_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::ValueClassAdapter {
                adapter: ValueClassAdapter::Unbox,
                owner,
            }),
            dispatch_receiver: Some(unit),
            args: Vec::new(),
        });
        assert!(!is_value_class_box_result(&ir, unbox_call));

        let plain_when = ir.add_expr(IrExpr::When {
            branches: vec![(None, null)],
            origin: IrWhenOrigin::Synthesized,
        });
        assert!(!is_value_class_box_result(&ir, plain_when));

        let when_all_box = ir.add_expr(IrExpr::When {
            branches: vec![(Some(unit), box_call), (None, realized_box_call)],
            origin: IrWhenOrigin::Synthesized,
        });
        assert!(is_value_class_box_result(&ir, when_all_box));

        let when_box_or_null = ir.add_expr(IrExpr::When {
            branches: vec![(Some(unit), box_call), (None, null)],
            origin: IrWhenOrigin::Synthesized,
        });
        assert!(is_value_class_box_result(&ir, when_box_or_null));

        let when_mixed_non_box = ir.add_expr(IrExpr::When {
            branches: vec![(Some(unit), box_call), (None, other_static_call)],
            origin: IrWhenOrigin::Synthesized,
        });
        assert!(!is_value_class_box_result(&ir, when_mixed_non_box));

        let not_null = ir.add_expr(IrExpr::NotNullAssert {
            operand: unit,
            check: NullCheck::Named {
                message: "v!!".to_string(),
                line: None,
                kotlin_property: None,
                site: NullCheckSite::Value,
            },
        });
        assert!(!is_value_class_box_result(&ir, not_null));
    }
}
