//! Kotlin metadata fields and versioned synthetic-class annotation policy.

/// A built `@kotlin.Metadata` annotation for a file facade: the `k`/`mv`/`xi` ints and the `d1`
/// (encoded protobuf, one byte per `char`) / `d2` (string table) arrays.
#[derive(Clone)]
pub struct KotlinMetadata {
    pub k: i32,
    pub stamp: krusty::jvm::classfile::MetadataStamp,
    pub xi: i32,
    pub d1: Vec<String>,
    pub d2: Vec<String>,
}

/// `ProtoBuf.Visibility` numbers kotlinc writes for a synthetic class.
pub(super) const SYNTHETIC_INTERNAL: i32 = 0;
pub(super) const SYNTHETIC_PRIVATE: i32 = 1;
pub(super) const SYNTHETIC_PROTECTED: i32 = 2;
pub(super) const SYNTHETIC_PUBLIC: i32 = 3;
pub(super) const SYNTHETIC_LOCAL: i32 = 5;

/// `JvmAnnotationNames.METADATA_PUBLIC_ABI_FLAG`. A class generated for a non-private `inline`
/// function is part of that function's ABI.
pub(super) const METADATA_PUBLIC_ABI_FLAG: i32 = 1 << 7;

/// `@Metadata.xi` of a class with its own `k=1` record. kotlinc sets
/// [`METADATA_PUBLIC_ABI_FLAG`] on a class declared, at any depth, in the body of an `inline`
/// function other code can inline: one that is not private and not a member of a private class.
/// Only the function's own class counts: a public class nested in a private one still marks its
/// inline members' objects.
/// A script's class also sets `METADATA_SCRIPT_FLAG`.
pub(super) fn class_xi(ir: &krusty::ir::IrFile, class: &krusty::ir::IrClass) -> i32 {
    const JVM_IR_AND_STABLE_ABI: i32 = 48;
    const METADATA_SCRIPT_FLAG: i32 = 4;
    let xi = if class.is_script {
        JVM_IR_AND_STABLE_ABI | METADATA_SCRIPT_FLAG
    } else {
        JVM_IR_AND_STABLE_ABI
    };
    if in_public_inline_scope(ir, class.enclosure) {
        xi | METADATA_PUBLIC_ABI_FLAG
    } else {
        xi
    }
}

/// `@Metadata.xi` of a lambda's `k=3` class declared at `enclosure`. One written in an `inline`
/// function's body is public, since a caller in another package constructs it, and part of the
/// public ABI when that function is ([`METADATA_PUBLIC_ABI_FLAG`]); any other is local.
pub(super) fn lambda_class_xi(
    ir: &krusty::ir::IrFile,
    enclosure: Option<krusty::ir::IrEnclosure>,
) -> i32 {
    let in_inline_function = super::enclosure::enclosing_functions_with_literal_code(ir, enclosure)
        .any(|(function, _)| ir.inline_fns.contains(&function));
    if !in_inline_function {
        synthetic_class_xi(SYNTHETIC_LOCAL)
    } else if in_public_inline_scope(ir, enclosure) {
        synthetic_class_xi(SYNTHETIC_PUBLIC) | METADATA_PUBLIC_ABI_FLAG
    } else if inline_class_is_public(ir, enclosure, in_inline_function) {
        synthetic_class_xi(SYNTHETIC_PUBLIC)
    } else {
        synthetic_class_xi(SYNTHETIC_LOCAL)
    }
}

/// Whether an inline-reachable class needs public class access. A regenerated class can
/// retain inline reachability outside an inline declaration's scope.
pub(crate) fn inline_class_is_public(
    ir: &krusty::ir::IrFile,
    enclosure: Option<krusty::ir::IrEnclosure>,
    inline_reachable: bool,
) -> bool {
    inline_reachable
        && (ir
            .reference
            .has(krusty::kotlin_version::Quirk::JvmPrivateInlineScopePublishesGeneratedClass)
            || in_public_inline_scope(ir, enclosure)
            || !super::enclosure::enclosing_functions_with_literal_code(ir, enclosure)
                .any(|(function, _)| ir.inline_fns.contains(&function)))
}

/// `@Metadata.xi` of continuation class `class`: public when a method's `$$forInline` copy
/// constructs it, local when it serves a lifted local suspend function or a member of a local,
/// anonymous, lambda, or callable-reference class (enum-entry bodies remain protected), and
/// package-private otherwise; marked part of the public ABI when in a public inline function's
/// scope.
pub(super) fn continuation_class_xi(ir: &krusty::ir::IrFile, class: &krusty::ir::IrClass) -> i32 {
    let class_id = ir
        .class_id_by_name(class.fq_name_id())
        .expect("a written continuation class is in the file");
    let function = ir.jvm_continuation_functions.get(&class_id).copied();
    let visibility = if crate::suspend_inline_functions::constructed_by_method_copy(ir, class_id) {
        SYNTHETIC_PUBLIC
    } else if function.is_some_and(|function| is_local_continuation(ir, class, function)) {
        SYNTHETIC_LOCAL
    } else {
        SYNTHETIC_PROTECTED
    };
    let enclosure = function.map(krusty::ir::IrEnclosure::Function);
    if enclosure.is_some() && in_public_inline_scope(ir, enclosure) {
        synthetic_class_xi(visibility) | METADATA_PUBLIC_ABI_FLAG
    } else {
        synthetic_class_xi(visibility)
    }
}

fn is_local_continuation(
    ir: &krusty::ir::IrFile,
    class: &krusty::ir::IrClass,
    function: krusty::ir::FunId,
) -> bool {
    if ir.lifted_functions.contains_key(&function) || ir.lambda_origins.contains_key(&function) {
        return true;
    }
    let mut owners = class.fq_name_id().existing_nested_owners().into_iter();
    owners
        .find_map(|owner| ir.class_id_by_name(owner))
        .is_some_and(|owner_id| {
            let owner = &ir.classes[owner_id as usize];
            !owner.is_enum_entry
                && (owner.is_local_class
                    || owner.is_anonymous_object
                    || owner.func_ref.is_some()
                    || owner.prop_ref.is_some()
                    || owner.lambda.is_some()
                    || is_local_continuation(ir, owner, function))
        })
}

/// Whether code at `enclosure` is in the scope of an `inline` function other code can inline: one
/// that is not private and not a member of a private class.
pub(super) fn in_public_inline_scope(
    ir: &krusty::ir::IrFile,
    enclosure: Option<krusty::ir::IrEnclosure>,
) -> bool {
    super::enclosure::enclosing_functions_with_literal_code(ir, enclosure).any(
        |(function, owner)| {
            ir.inline_fns.contains(&function)
                && !ir.method_visibility(function).is_private()
                && owner.is_none_or(|owner| {
                    !ir.class_visibilities
                        .get(&owner)
                        .is_some_and(|visibility| visibility.is_private())
                })
        },
    )
}

/// `@Metadata.xi` of a `k=3` synthetic class: the IR flags with the class's normalized visibility
/// in bits 8–10.
pub(super) fn synthetic_class_xi(visibility: i32) -> i32 {
    const JVM_IR_AND_STABLE_ABI: i32 = 48;
    JVM_IR_AND_STABLE_ABI | (visibility << 8)
}

/// Finish a class kotlinc generates for an expression in the scope it was written in: a callable
/// reference or an annotation instantiation. It carries the `k=3` synthetic-class record with LOCAL
/// visibility, as kotlinc 2.4.20 writes it.
///
/// A suspend-conversion or suspend-reference carrier's `invoke` is a suspend function kotlinc's
/// transformer rewrites, so the class is finished through the run that keeps what it found.
pub(super) fn finish_local_synthetic_class(
    cw: krusty::jvm::classfile::ClassWriter,
    env: &super::EmitEnv,
) -> Vec<u8> {
    finish_local_synthetic_class_in_abi(cw, env, false)
}

/// The same, for a class that is part of a public inline function's ABI when `public_abi` is set
/// ([`METADATA_PUBLIC_ABI_FLAG`]).
pub(super) fn finish_local_synthetic_class_in_abi(
    mut cw: krusty::jvm::classfile::ClassWriter,
    env: &super::EmitEnv,
    public_abi: bool,
) -> Vec<u8> {
    let xi = synthetic_class_xi(SYNTHETIC_LOCAL);
    let xi = if public_abi {
        xi | METADATA_PUBLIC_ABI_FLAG
    } else {
        xi
    };
    cw.set_kotlin_metadata(3, env.metadata_stamp, xi, &[], &[]);
    env.run.finish_class(cw)
}

/// Finish a callable reference's class: a `k=3` synthetic-class record whose visibility and
/// public-ABI flag follow the scope it is written in, as a lambda's class does
/// ([`lambda_class_xi`]).
pub(super) fn finish_reference_class(
    mut cw: krusty::jvm::classfile::ClassWriter,
    env: &super::EmitEnv,
    ir: &krusty::ir::IrFile,
    class: &krusty::ir::IrClass,
) -> Vec<u8> {
    cw.set_kotlin_metadata(
        3,
        env.metadata_stamp,
        lambda_class_xi(ir, class.enclosure),
        &[],
        &[],
    );
    env.run.finish_class(cw)
}

/// Finish a synthetic class kotlinc generates for a whole file or class, such as the
/// `$EntriesIntrinsicMappings` holder: the `k=3` synthetic-class record with PUBLIC visibility.
pub(super) fn finish_public_synthetic_class(
    mut cw: krusty::jvm::classfile::ClassWriter,
    env: &super::EmitEnv,
) -> Vec<u8> {
    cw.set_kotlin_metadata(
        3,
        env.metadata_stamp,
        synthetic_class_xi(SYNTHETIC_PUBLIC),
        &[],
        &[],
    );
    env.run.finish_class(cw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::fir::{FirLiftingSite, FirLiftingStep, SourceFileId};
    use krusty::ir::{FrDispatch, FuncRef, IrClass, IrFile, IrFunction, IrLiftingSequence};
    use krusty::lifting_provenance::LiftingCallableKind;
    use krusty::types::{type_name, Ty, Visibility};

    fn suspend_fn(ir: &mut IrFile, name: &str, inline: bool) -> krusty::ir::FunId {
        let fid = ir.add_fun(IrFunction {
            name: name.to_string(),
            params: Vec::new(),
            ret: Ty::String,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.suspend_funs.push(fid);
        ir.set_method_visibility(fid, Visibility::Public);
        if inline {
            ir.inline_fns.insert(fid);
        }
        fid
    }

    #[test]
    fn continuation_xi_distinguishes_top_level_local_enum_entry_and_public_inline_scopes() {
        let mut ir = IrFile::default();
        let top_fn = suspend_fn(&mut ir, "topSuspend", false);
        let top_cont = ir.add_class(IrClass::synthetic(type_name("demo/TestKt$topSuspend$1")));
        ir.jvm_continuation_functions.insert(top_cont, top_fn);
        assert_eq!(
            continuation_class_xi(&ir, &ir.classes[top_cont as usize]),
            560
        );

        let local_fn = suspend_fn(&mut ir, "box$localSuspend", false);
        let sequence = IrLiftingSequence {
            source: SourceFileId::from_raw(0),
            owner: krusty::lifting_provenance::LiftingOwner::Class("demo/TestKt".into()),
            container: "box".into(),
        };
        ir.lifted_functions.insert(
            local_fn,
            (
                sequence.clone(),
                FirLiftingSite {
                    owner: sequence.owner.clone(),
                    container: sequence.container.clone(),
                    path: vec![FirLiftingStep {
                        kind: LiftingCallableKind::LocalFunction,
                        name: Some("localSuspend".into()),
                        position: 0,
                    }]
                    .into_boxed_slice(),
                    lifted: true,
                    in_parameter_default: false,
                    member_start: 0,
                },
            ),
        );
        let local_cont = ir.add_class(IrClass::synthetic(type_name(
            "demo/TestKt$box$localSuspend$1",
        )));
        ir.jvm_continuation_functions.insert(local_cont, local_fn);
        assert_eq!(
            continuation_class_xi(&ir, &ir.classes[local_cont as usize]),
            1328
        );

        let mut ref_class = IrClass::synthetic(type_name("demo/TestKt$box$1$1"));
        ref_class.func_ref = Some(FuncRef {
            adapted: false,
            fun_interface_constructor: false,
            bound: false,
            bound_contexts: 0,
            field_capture_count: 0,
            capture_fields: Vec::new(),
            capture_parameters: Vec::new(),
            arity: 1,
            is_suspend: true,
            declaration_suspend: true,
            module_target: None,
            local_target: None,
            owner_class: None,
            fn_name: "ok".into(),
            flags: 0,
            dispatch: FrDispatch::Static,
            call_owner: None,
            call_name: "ok".into(),
            reflection_name: None,
            reflection_receiver_parameter: false,
            reflection_target_ret_ty: None,
            reflection_target_param_tys: None,
            call_interface: false,
            param_tys: vec![Ty::Unit],
            ret_ty: Ty::String,
            target_param_tys: Vec::new(),
            target_ret_ty: Ty::String,
            unbox_params: Vec::new(),
            unbox_param_nullable: Vec::new(),
            box_ret: None,
            staticbound_recv_unbox: None,
            bound_context_unbox: Vec::new(),
            invoke: None,
            function_type: Ty::String,
            reflection_signature: None,
            reflected: krusty::ir::ReflectedCallable::Source,
            reflected_function: None,
            invoke_renamed: false,
        });
        ir.add_class(ref_class);
        let ref_fn = suspend_fn(&mut ir, "invoke", false);
        let ref_cont = ir.add_class(IrClass::synthetic(type_name(
            "demo/TestKt$box$1$1$invoke$1",
        )));
        ir.jvm_continuation_functions.insert(ref_cont, ref_fn);
        assert_eq!(
            continuation_class_xi(&ir, &ir.classes[ref_cont as usize]),
            1328
        );

        let mut enum_entry = IrClass::synthetic(type_name("demo/E$A"));
        enum_entry.is_anonymous_object = true;
        enum_entry.is_enum_entry = true;
        ir.add_class(enum_entry);
        let enum_fn = suspend_fn(&mut ir, "enumSuspend", false);
        let enum_cont = ir.add_class(IrClass::synthetic(type_name("demo/E$A$enumSuspend$1")));
        ir.jvm_continuation_functions.insert(enum_cont, enum_fn);
        assert_eq!(
            continuation_class_xi(&ir, &ir.classes[enum_cont as usize]),
            560
        );

        let pub_inline = suspend_fn(&mut ir, "pubInline", true);
        let mut anon = IrClass::synthetic(type_name("demo/TestKt$pubInline$1"));
        anon.is_anonymous_object = true;
        anon.enclosure = Some(krusty::ir::IrEnclosure::Function(pub_inline));
        ir.add_class(anon);
        let in_pub_inline_fn = suspend_fn(&mut ir, "inPubInline", false);
        ir.classes.push({
            let mut cont = IrClass::synthetic(type_name("demo/TestKt$pubInline$1$inPubInline$1"));
            cont.enclosure = None;
            cont
        });
        let in_pub_inline_cont = (ir.classes.len() - 1) as krusty::ir::ClassId;
        ir.functions[in_pub_inline_fn as usize].dispatch_receiver =
            Some(type_name("demo/TestKt$pubInline$1"));
        ir.jvm_continuation_functions
            .insert(in_pub_inline_cont, in_pub_inline_fn);
        assert_eq!(
            continuation_class_xi(&ir, &ir.classes[in_pub_inline_cont as usize]),
            1456
        );
    }
}
