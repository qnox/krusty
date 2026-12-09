//! `@IntroducedAt` version wrappers: the deprecated overloads kotlinc's JVM backend publishes for
//! the releases before a parameter was introduced.
//!
//! The common plan (`krusty::ir::version_overloads`) says which parameters each wrapper keeps. A
//! wrapper is emitted like a `@JvmOverloads` overload: it forwards to the declaration's
//! default-argument wrapper with a placeholder for each omitted parameter. It is a real function of
//! its own, so when it keeps a parameter with a default it also has its own `$default` stub, which
//! fills the masked defaults and calls the wrapper. Both carry `@kotlin.Deprecated(ERROR)`, whose
//! message names the release.

use super::super::method_defaults::{
    default_stub_access, default_stub_boxed_parameters, emit_adapted_unbox,
    emit_default_param_overwrites, signature_line, static_default_stub_marker, stub_parameter_type,
};
use super::super::*;
use super::{inherited_version_defaults::DefaultStub, FunctionOverloads};
use krusty::ir::version_overloads::{plan, VersionOverload};

const INTRODUCED_AT: &str = "kotlin/IntroducedAt";
const DEPRECATED: &str = "kotlin/Deprecated";
const DEPRECATION_LEVEL: &str = "kotlin/DeprecationLevel";

/// The version each physical parameter of `fid` was introduced at, `None` for one nothing
/// introduced.
pub(super) fn parameter_versions(ir: &IrFile, fid: u32) -> Vec<Option<String>> {
    let declared = ir.declared_parameters(fid);
    (0..jvm_function_params(ir, fid).len())
        .map(|parameter| {
            declared
                .annotations_of(parameter)
                .and_then(parameter_version)
        })
        .collect()
}

pub(super) fn parameter_version(
    annotations: &krusty::ir::DeclarationAnnotations,
) -> Option<String> {
    let annotation = annotations
        .applications()
        .find(|annotation| annotation.internal.matches(INTRODUCED_AT))?;
    annotation
        .values
        .iter()
        .find_map(|(name, value)| match (name.as_str(), value) {
            ("version", krusty::ir::AnnoValue::Const(krusty::ir::IrConst::String(text))) => {
                text.as_str().map(str::to_string)
            }
            _ => None,
        })
}

/// The annotations of the wrapper for `version`: the declaration's, then the deprecation that hides
/// it from Kotlin callers.
pub(super) fn wrapper_annotations(
    declared: &krusty::ir::DeclarationAnnotations,
    version: Option<&str>,
) -> krusty::ir::DeclarationAnnotations {
    let corresponds = match version {
        Some(version) => format!("version {version}"),
        None => "the initial version".to_string(),
    };
    let message = format!(
        "This method is kept for binary compatibility purposes, please use the main overload. \
         This overload corresponds to {corresponds}."
    );
    let mut annotations = declared.clone();
    annotations.push_metadata_visible(krusty::ir::RetainedAnnotation {
        retention: krusty::types::AnnotationRetention::Runtime,
        annotation: krusty::ir::AppliedAnnotation {
            internal: krusty::types::type_name(DEPRECATED),
            values: vec![
                (
                    "message".to_string(),
                    krusty::ir::AnnoValue::Const(krusty::ir::IrConst::String(
                        message.as_str().into(),
                    )),
                ),
                (
                    "level".to_string(),
                    krusty::ir::AnnoValue::enum_entry(
                        krusty::types::type_name(DEPRECATION_LEVEL),
                        "ERROR".to_string(),
                    ),
                ),
            ],
            written_order: None,
        },
        facts: krusty::types::AnnotationSemanticFacts {
            deprecated_error: true,
            ..Default::default()
        },
    });
    annotations
}

/// Emit every wrapper of `overloads`' function whose parameters `versions` introduces, newest first,
/// each followed by its `$default` stub when it keeps a defaulted parameter.
pub(super) fn emit(
    overloads: &FunctionOverloads<'_>,
    versions: &[Option<String>],
    defaults: &[Option<u32>],
    inherited: Option<&DefaultStub>,
    cw: &mut ClassWriter,
) {
    let spelled = versions.iter().map(Option::as_deref).collect::<Vec<_>>();
    let wrap_continuation = overloads.ir.wraps_tail_call_continuations
        && overloads.ir.suspend_funs.contains(&overloads.fid);
    for VersionOverload { version, kept } in plan(&spelled) {
        let annotations = wrapper_annotations(overloads.annotations, version.as_deref());
        overloads.emit(
            &kept,
            &annotations,
            inherited,
            wrap_continuation,
            inherited.is_none().then_some(defaults),
            cw,
        );
        if kept
            .iter()
            .any(|&parameter| defaults.get(parameter).is_some_and(Option::is_some))
        {
            emit_default_stub(overloads, &kept, defaults, cw);
        }
    }
}

/// A parameterless inline version wrapper with scalar literal defaults can copy the checked
/// expression body directly. Its synthetic wrapper frame contains the inlined declaration's
/// defaulted parameter locals and its own inline-depth marker.
pub(super) fn emit_short_inline_body(
    overloads: &FunctionOverloads<'_>,
    wrapper_name: &str,
    kept: &[usize],
    defaults: &[Option<ExprId>],
    ret: Ty,
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
) -> bool {
    let FunctionOverloads {
        ir,
        fid,
        owner,
        facade,
        static_owner,
        file_class,
        params,
        env,
        ..
    } = *overloads;
    if !file_class
        || !kept.is_empty()
        || !ir.inline_fns.contains(&fid)
        || ir.suspend_funs.contains(&fid)
        || !ret.is_jvm_scalar()
        || !params.iter().all(|parameter| parameter.is_jvm_scalar())
        || ir
            .signatures
            .get(&fid)
            .is_some_and(|signature| !signature.type_params.is_empty())
    {
        return false;
    }
    let Some(body) = ir.functions[fid as usize].body else {
        return false;
    };
    if !is_simple_inline_return(ir, body) {
        return false;
    }
    let Some(defaults) = defaults
        .iter()
        .take(params.len())
        .copied()
        .map(|default| default.filter(|&value| matches!(ir.expr(value), IrExpr::Const(_))))
        .collect::<Option<Vec<_>>>()
        .filter(|defaults| defaults.len() == params.len())
    else {
        return false;
    };
    let Some(names) = crate::parameter_names::function_locals(ir, fid, params) else {
        return false;
    };

    let mut emitter = Emitter::new(
        ir,
        cw,
        env,
        EmitterOwner {
            static_owner: Some(static_owner),
            owner,
            facade,
        },
        ret,
        defaults.iter().copied().chain(std::iter::once(body)),
    );
    super::super::method_defaults::publish_exported_private_access(&mut emitter, fid);
    emitter.function = Some(fid);
    let declaration_name = ir.name_before_part_suffix(fid);
    let inner_marker_name = format!("$i$f${declaration_name}");
    let outer = emit_inline_depth(&mut emitter, code);
    let mut parameter_locals = Vec::with_capacity(params.len());
    for (index, ((&ty, &value), name)) in params.iter().zip(&defaults).zip(&names).enumerate() {
        let parameter = index as u32;
        let slot = emitter.frame.enter(FrameKey::Value(parameter), ty);
        emitter.emit_value(value, code);
        store(ty, slot, code);
        emitter.slots.insert(parameter, (slot, ty));
        if let Some(name) = name {
            parameter_locals.push((slot, ty, code.bytes.len() as u16, format!("{name}$iv")));
        }
    }
    let inner = emit_inline_depth(&mut emitter, code);
    emitter.emit(body, code);
    let end = code.bytes.len() as u16 - 1;
    code.add_local_entry(
        inner.1,
        Some(end - inner.1),
        inner.0,
        &inner_marker_name,
        "I",
    );
    for (slot, ty, start, name) in parameter_locals {
        code.add_local_entry(start, Some(end - start), slot, &name, &type_descriptor(ty));
    }
    // The wrapper has its own value-class mangle, while a private multifile part's JVM suffix
    // stays out of inline marker names.
    let outer_name = if ir.value_class_renamed_functions.contains(&fid) {
        wrapper_name
    } else {
        declaration_name
    };
    let outer_marker_name = format!("$i$f${outer_name}");
    code.add_local_entry(outer.1, None, outer.0, &outer_marker_name, "I");
    code.ensure_locals(emitter.frame.max());
    true
}

fn emit_inline_depth(emitter: &mut Emitter<'_>, code: &mut CodeBuilder) -> (u16, u16) {
    let slot = emitter
        .frame
        .enter_temp(TempRole::InlineDepthMarker, Ty::Int)
        .slot();
    code.push_int(0, emitter.cw);
    store(Ty::Int, slot, code);
    (slot, code.bytes.len() as u16)
}

fn is_simple_inline_return(ir: &IrFile, mut body: ExprId) -> bool {
    while let IrExpr::Block { stmts, value: None } = ir.expr(body) {
        let [statement] = stmts.as_slice() else {
            return false;
        };
        body = *statement;
    }
    let IrExpr::Return(Some(value)) = ir.expr(body) else {
        return false;
    };
    krusty::ir::value_namespace_expressions(ir, *value)
        .into_iter()
        .all(|expression| match ir.expr(expression) {
            IrExpr::Const(_) | IrExpr::GetValue(_) => true,
            IrExpr::Call {
                callee,
                dispatch_receiver: None,
                ..
            } => {
                matches!(**callee, Callee::Local(function) if !ir.inline_fns.contains(&function))
            }
            _ => false,
        })
}

/// The `$default` stub of the wrapper keeping `kept`: for each masked parameter it evaluates the
/// parameter's default, then calls the wrapper.
fn emit_default_stub(
    overloads: &FunctionOverloads<'_>,
    kept: &[usize],
    defaults: &[Option<u32>],
    cw: &mut ClassWriter,
) {
    let FunctionOverloads {
        ir,
        fid,
        owner,
        facade,
        static_owner,
        instance,
        file_class,
        params,
        env,
        ..
    } = *overloads;
    let singleton = jvm_static_members::singleton_static_owner(ir, fid);
    let name = crate::value_classes::member_names::overload_name(ir, fid, kept, file_class);
    let stub_name = format!("{name}$default");
    let boxed = default_stub_boxed_parameters(ir, fid);
    let kept_tys = kept.iter().map(|&p| params[p]).collect::<Vec<_>>();
    let stub_tys = kept
        .iter()
        .map(|&p| stub_parameter_type(ir, fid, p, params[p]))
        .collect::<Vec<_>>();
    let ret = jvm_declared_ty(&env.override_results.physical_result(ir, fid));
    let marker = if file_class || instance {
        Ty::obj("java/lang/Object")
    } else {
        static_default_stub_marker(ir, fid)
    };
    let receiver_offset = usize::from(ir.extension_receiver_fns.contains(&fid));
    let logical = kept.len() - receiver_offset;
    let owner_ty = Ty::obj(owner);
    let mut stub_parameters = Vec::new();
    if instance {
        stub_parameters.push(owner_ty);
    }
    stub_parameters.extend(stub_tys.iter().copied());
    stub_parameters.extend(std::iter::repeat_n(Ty::Int, default_mask_count(logical)));
    stub_parameters.push(marker);
    let stub_descriptor = method_descriptor(&stub_parameters, ret);
    cw.reserve_method_name(&stub_name);
    cw.reserve_descriptor(&stub_descriptor);

    let kept_defaults = kept
        .iter()
        .map(|&p| defaults.get(p).copied().flatten())
        .collect::<Vec<_>>();
    let mut emitter = Emitter::new(
        ir,
        cw,
        env,
        EmitterOwner {
            static_owner: Some(static_owner),
            owner,
            facade,
        },
        ret,
        kept_defaults.iter().flatten().copied(),
    );
    emitter.record_locals = true;
    emitter.singleton_receiver = singleton;
    if instance {
        let receiver = emitter.frame.enter(FrameKey::Receiver, owner_ty);
        emitter.slots.insert(0, (receiver, owner_ty));
    }
    // The default expressions name the declaration's parameters; each kept one reads the slot the
    // wrapper's stub gives it.
    let value_base = u32::from(instance || singleton.is_some());
    let mut param_slots = Vec::new();
    for (position, &parameter) in kept.iter().enumerate() {
        let value = parameter as u32 + value_base;
        let slot = emitter
            .frame
            .enter(FrameKey::Value(value), stub_tys[position]);
        emitter.slots.insert(value, (slot, stub_tys[position]));
        param_slots.push((slot, stub_tys[position]));
    }
    let mask_count = default_mask_count(logical);
    let mask_slots = (0..mask_count)
        .map(|mask| {
            let slot = emitter
                .frame
                .enter(FrameKey::Parameter((stub_tys.len() + mask) as u16), Ty::Int);
            let _ = emitter.lease_temporary(slot, Ty::Int);
            slot
        })
        .collect::<Vec<_>>();
    let marker_slot = emitter.frame.enter(
        FrameKey::Parameter((stub_tys.len() + mask_count) as u16),
        marker,
    );
    let _ = emitter.lease_temporary(marker_slot, marker);

    let mut code = CodeBuilder::new(emitter.frame.size());
    let signature_line = signature_line(ir, fid);
    if let Some(line) = signature_line {
        code.mark_line(line);
    }
    emit_default_param_overwrites(
        &mut emitter,
        &mut code,
        &kept_defaults[receiver_offset..],
        receiver_offset,
        &param_slots,
        &mask_slots,
        signature_line,
    );
    if let Some(line) = signature_line {
        code.mark_line(line);
    }
    if instance {
        code.aload(0);
    }
    for (position, &(slot, ty)) in param_slots.iter().enumerate() {
        load(ty, slot, &mut code);
        emit_adapted_unbox(
            ir,
            emitter.cw,
            &boxed,
            kept[position],
            kept_tys[position],
            ty,
            &mut code,
        );
    }
    let argument_words = kept_tys.iter().map(|ty| i32::from(slot_words(*ty))).sum();
    let descriptor = method_descriptor(&kept_tys, ret);
    let method = emitter.cw.methodref(owner, &name, &descriptor);
    let result_words = i32::from(slot_words(ret));
    if !instance {
        code.invokestatic(method, argument_words, result_words);
    } else if ir.method_visibility(fid).is_private() {
        code.invokespecial(method, argument_words, result_words);
    } else {
        code.invokevirtual(method, argument_words, result_words);
    }
    emit_return(ret, &mut code);
    code.ensure_locals(emitter.frame.max());
    code.link();
    emitter.cw.add_method(
        default_stub_access(ir, fid),
        &stub_name,
        &stub_descriptor,
        &code,
    );
    // The wrapper is deprecated, and so is the stub that stands in for it.
    emitter
        .cw
        .mark_method_deprecated(&stub_name, &stub_descriptor);
}
