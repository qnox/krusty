//! The continuation class of a named suspend function's state machine: a `ContinuationImpl` with
//! the `result` and `label` every machine keeps, its spill fields, and `invokeSuspend`, which
//! re-enters the function with the continuation.

use super::spill_layout::SpillLayout;
use super::value_class_results::completion_box;
use super::{continuation_ty, int_ty, object_ty, zero_value, CONTINUATION_IMPL, I32_MIN};
use super::{SuspendedResultReturn, SuspendedResultReturns};
use krusty::ir::{
    Callee, ClassId, ExprId, IrBinOp, IrClass, IrConst, IrCtorArg, IrExpr, IrFile, IrFunction,
    IrTypeOp,
};
use krusty::types::{type_name, Ty, TypeName};

/// Physical JVM type of one suspend declaration parameter. Shared mutable captures remain their
/// source element type in common IR and carry a sparse marker; every coroutine layout consumer must
/// apply that marker identically so pre-normalization scope snapshots and final spill fields agree.
pub(super) fn suspend_parameter_ty(
    ir: &IrFile,
    function: u32,
    parameter: usize,
    semantic: Ty,
) -> Ty {
    ir.shared_capture_parameters
        .get(&(function, parameter as u32))
        .map(crate::shared_captures::holder_ty)
        .unwrap_or(semantic)
}

/// The physical types of `function`'s leading `semantic` parameters: a shared mutable capture is
/// its `Ref` cell. The continuation's re-entry arguments, the member descriptor it calls, and its
/// enclosing-method descriptor all take these, as the emitted method and its `access$` bridge do.
pub(super) fn physical_parameters(ir: &IrFile, function: u32, semantic: &[Ty]) -> Vec<Ty> {
    semantic
        .iter()
        .enumerate()
        .map(|(parameter, ty)| suspend_parameter_ty(ir, function, parameter, *ty))
        .collect()
}

/// The instance receiver captured by a continuation and the exact class owner used to re-enter a
/// class-owned static function. A function has exactly one of these physical receiver routes. A
/// named object's `@JvmStatic` member is re-entered as the static it is.
pub(super) fn reentry_owners(ir: &IrFile, function: u32) -> (Option<TypeName>, Option<TypeName>) {
    let semantic_owner = ir.functions[function as usize].dispatch_receiver;
    let jvm_static =
        crate::ir_emit::jvm_static_members::singleton_static_owner(ir, function).is_some();
    if !ir.functions[function as usize].is_static && !jvm_static {
        return (semantic_owner, None);
    }
    let static_owner =
        semantic_owner.or_else(|| ir.class_static_local_functions.get(&function).copied());
    (None, static_owner)
}

/// The suspend function a continuation class belongs to: its id, its dispatch receiver, the
/// static owner of its body, and its declared parameters.
pub(super) struct ContinuationOwner<'a> {
    pub(super) function: u32,
    pub(super) receiver: Option<TypeName>,
    pub(super) static_owner: Option<TypeName>,
    pub(super) params: &'a [Ty],
}

/// The self type of a realized lambda class over a generic functional interface: the class
/// applied to the interface's own type parameters it declares, as its `this$0` field and
/// constructor sign it. The class records only its bare identity as a declaration.
fn lambda_class_self_type(ir: &IrFile, owner: TypeName) -> Option<Ty> {
    let class = ir.class_id_by_name(owner)?;
    let target = ir.classes[class as usize].lambda.as_ref()?.sam.as_ref()?;
    (!target.type_parameters.is_empty()).then(|| {
        Ty::obj_args_name(
            owner,
            &target
                .type_parameters
                .iter()
                .map(|parameter| {
                    Ty::ty_param(
                        &parameter.name,
                        parameter
                            .bounds
                            .first()
                            .map_or(Ty::nullable(Ty::obj("kotlin/Any")), |(bound, _)| *bound),
                    )
                })
                .collect::<Vec<_>>(),
        )
    })
}

pub(super) fn build_continuation_class(
    ir: &mut IrFile,
    internal: &str,
    layout: &SpillLayout,
    suspended_result_returns: &mut SuspendedResultReturns,
    owner: ContinuationOwner<'_>,
) -> Option<ClassId> {
    let ContinuationOwner {
        function: outer_fid,
        receiver,
        static_owner,
        params,
    } = owner;
    // The receiver is the member's class applied to its own and its enclosing classes' type
    // parameters (`Outer<A>.Inner<B>`), which is what its `this$0` field and the constructor sign.
    // The member has a body here, so its class is compiled here and records its self type.
    let receiver = match receiver {
        Some(owner) => {
            let Some(self_type) = ir.declared_class_self_type(owner) else {
                krusty::trace_compiler!(
                    "suspend",
                    "continuation of fid={outer_fid}: class {} records no self type",
                    owner.render()
                );
                return None;
            };
            Some((
                owner,
                lambda_class_self_type(ir, owner).unwrap_or(self_type),
            ))
        }
        None => None,
    };
    let class_id = ir.classes.len() as ClassId;
    let layout_fields = layout.fields();
    // result(0), label(1), spill slots(2..), and — for a member — the captured receiver `this$0` last.
    let recv_field_idx = 2 + layout_fields.len() as u32;

    // invokeSuspend(Object result): this.result = result; this.label |= MIN_VALUE; re-enter the outer
    // function. For a top-level fn that's `outer(this)`; for a member it's `this.this$0.m(this)`.
    let this0 = ir.add_expr(IrExpr::GetValue(0));
    let arg1 = ir.add_expr(IrExpr::GetValue(1));
    let set_result = ir.add_expr(IrExpr::SetField {
        receiver: this0,
        class: class_id,
        index: 0,
        value: arg1,
    });
    let this_lbl_recv = ir.add_expr(IrExpr::GetValue(0));
    let old_lbl = ir.add_expr(IrExpr::GetField {
        receiver: this_lbl_recv,
        class: class_id,
        index: 1,
    });
    let min = ir.add_expr(IrExpr::Const(IrConst::Int(I32_MIN)));
    let or_lbl = ir.add_arithmetic(IrBinOp::BitOr, old_lbl, min, Ty::Int);
    let this_set_lbl = ir.add_expr(IrExpr::GetValue(0));
    let set_label = ir.add_expr(IrExpr::SetField {
        receiver: this_set_lbl,
        class: class_id,
        index: 1,
        value: or_lbl,
    });
    let this_call = ir.add_expr(IrExpr::GetValue(0));
    let this_as_cont = ir.add_expr(IrExpr::type_op(
        IrTypeOp::Cast,
        this_call,
        continuation_ty(),
    ));
    // The outer fn now takes its real value parameters before the continuation. On re-entry the values
    // are irrelevant (the loop-top restore overwrites them from the captured fields), so pass type-
    // correct placeholders, exactly as kotlinc passes `iconst_0`/`aconst_null`.
    let mut reentry_args: Vec<ExprId> = params.iter().map(|t| zero_value(ir, t)).collect();
    reentry_args.push(this_as_cont);
    let reentry_type_arguments = ir.declared_type_arguments(outer_fid);
    let call_outer = match (receiver.map(|(owner, _)| owner), static_owner) {
        (None, Some(owner)) => ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::ClassStatic {
                owner,
                function: outer_fid,
            }),
            dispatch_receiver: None,
            args: reentry_args,
        }),
        (None, None) => ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: outer_fid,
                type_arguments: reentry_type_arguments,
            }),
            dispatch_receiver: None,
            args: reentry_args,
        }),
        (Some(owner), None) => {
            // `((C)this.this$0).m(<params…>, (Continuation)this)` — invokevirtual the member on the receiver.
            let cont_this = ir.add_expr(IrExpr::GetValue(0));
            let recv = ir.add_expr(IrExpr::GetField {
                receiver: cont_this,
                class: class_id,
                index: recv_field_idx,
            });
            let name = ir.functions[outer_fid as usize].name.clone();
            // Build the member's CPS descriptor: its value params, then the trailing `Continuation`.
            let mut p_jvm: Vec<krusty::types::Ty> = params
                .iter()
                .map(krusty::jvm::physical_type::ir_ty_to_jvm)
                .collect();
            p_jvm.push(krusty::jvm::physical_type::ir_ty_to_jvm(&continuation_ty()));
            let descriptor = krusty::jvm::names::method_descriptor(
                &p_jvm,
                krusty::jvm::physical_type::ir_ty_to_jvm(&object_ty()),
            );
            let owner_cid = ir.classes.iter().position(|c| c.fq_name == owner);
            let owner_midx = owner_cid
                .and_then(|cid| ir.classes[cid].methods.iter().position(|&m| m == outer_fid));
            if crate::suspend_impls::moves_to_suspend_impl(ir, outer_fid) {
                // The machine lives in the member's `$suspendImpl`: re-enter the static with the
                // captured receiver first, never the member, which an override may replace.
                let mut args = vec![recv];
                args.extend(reentry_args);
                ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::ClassStatic {
                        owner,
                        function: outer_fid,
                    }),
                    dispatch_receiver: None,
                    args,
                })
            } else if let (true, Some(cid), Some(midx)) = (
                ir.method_visibility(outer_fid).is_private(),
                owner_cid,
                owner_midx,
            ) {
                // A PRIVATE member is called as itself; the continuation class is another class,
                // so the call goes through the owner's `access$<name>` bridge like any other.
                ir.add_expr(IrExpr::MethodCall {
                    class: cid as u32,
                    index: midx as u32,
                    receiver: recv,
                    args: reentry_args.into_iter().map(Some).collect(),
                    type_arguments: reentry_type_arguments,
                })
            } else {
                // A suspend DEFAULT method lives on an interface: the re-entry call must be an
                // `invokeinterface` — an `invokevirtual` on an interface methodref fails linkage
                // with `IncompatibleClassChangeError` (coroutines/suspendDefaultImpl).
                let interface = owner_cid.is_some_and(|cid| ir.classes[cid].is_interface);
                ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::realized_virtual(
                        owner, name, descriptor, None, interface,
                    )),
                    dispatch_receiver: Some(recv),
                    args: reentry_args,
                })
            }
        }
        (Some(_), Some(_)) => unreachable!("a static re-entry has no instance receiver"),
    };
    let ret = ir.add_expr(IrExpr::Return(Some(call_outer)));
    // The function returns a value class's carrier where kotlinc's value-class ABI says so; its
    // completion takes the value as `Any?`, so the carrier goes on as its box.
    if let Some((classifier, carrier, nullable)) = completion_box(ir, outer_fid) {
        suspended_result_returns.insert(
            ret,
            SuspendedResultReturn::ValueClassBox {
                classifier,
                carrier,
                nullable,
            },
        );
    }
    let inv_body = ir.add_expr(IrExpr::Block {
        stmts: vec![set_result, set_label, ret],
        value: None,
    });
    let inv_fid = ir.add_fun(IrFunction {
        name: "invokeSuspend".to_string(),
        params: vec![Ty::obj("kotlin/Any")],
        ret: object_ty(),
        body: Some(inv_body),
        is_static: false,
        dispatch_receiver: Some(type_name(internal)),
        param_checks: vec![None],
    });
    ir.facts_mut(inv_fid).params = Some(krusty::ir::FnParamInfo::identities(vec![
        krusty::ir::IrParameterIdentity::generated(
            krusty::ir::IrGeneratedParameterRole::ContinuationResult,
            None,
        ),
    ]));

    // State-machine fields: `result`/`label`/`L$i` are mutable and non-private (read/written
    // cross-class by the resume machinery).
    let mut fields = vec![
        krusty::ir::IrField::new("result".to_string(), object_ty()).with_is_private(false),
        krusty::ir::IrField::new("label".to_string(), int_ty()).with_is_private(false),
    ];
    for (name, field_ty) in &layout_fields {
        fields.push(krusty::ir::IrField::new(name.clone(), *field_ty).with_is_private(false));
    }

    // Constructor value-indices: `this`=0, then (member) the receiver, then each captured value
    // parameter, then the completion `Continuation`. Store the receiver to `this$0` and each captured
    // param to its `L$i` field, then `super(completion)`. A top-level fn with no live params is just
    // `<init>(Continuation)`.
    let mut ctor_args: Vec<IrCtorArg> = Vec::new();
    let mut pre_super_param_fields = Vec::new();
    let mut arg_idx = 1u32; // value-index of the next ctor argument (`this` is 0)
    if let Some((_, recv_ty)) = receiver {
        let receiver_field = fields.len() as u32;
        fields.push(
            krusty::ir::IrField::new("this$0".to_string(), recv_ty)
                .with_is_final(true)
                .with_is_private(false),
        );
        // The continuation ABI stores its member receiver before `ContinuationImpl.<init>`, but the
        // receiver field follows result/label/spills and is not a primary-constructor property. Carry
        // the exact parameter/field edge so emission needs neither a field-name rule nor a leading-field
        // assumption. This is independent of language-level inner/static nesting.
        pre_super_param_fields.push((0, receiver_field));
        ctor_args.push(IrCtorArg {
            name: None,
            context_kind: krusty::types::ContextParameterKind::None,
            ty: recv_ty,
            declared_ty: None,
            is_field: false,
            field_index: None,
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            provenance: krusty::ir::IrCtorParameterProvenance::ContinuationDispatchReceiver,
            capture_identity: None,
        });
        arg_idx += 1;
    }
    ctor_args.push(IrCtorArg {
        name: None,
        context_kind: krusty::types::ContextParameterKind::None,
        ty: continuation_ty(),
        declared_ty: None,
        is_field: false,
        field_index: None,
        has_default: false,
        is_vararg: false,
        type_param: None,
        check: None,
        anonymous_super_forward: None,
        capture: None,
        provenance: krusty::ir::IrCtorParameterProvenance::Continuation,
        capture_identity: None,
    });
    let super_completion_idx = arg_idx;

    let super_arg = ir.add_expr(IrExpr::GetValue(super_completion_idx));
    let class = IrClass {
        declaration_context: None,
        declaration_name: None,
        fq_name: krusty::types::type_name(internal),
        is_source_declared: false,
        is_compiler_generated: false,
        ownership: krusty::ir::ClassOwnership::ThisUnit,
        is_anonymous_object: false,
        site_name: None,
        enclosure: None,
        is_inner_class: false,
        is_local_class: false,
        is_value: false,
        is_full_value: false,
        is_data: false,
        is_script: false,
        decl_line: 0,
        decl_start_line: 0,
        decl_end_line: 0,
        primary_ctor_lines: krusty::ir::IrPrimaryCtorLines::default(),
        type_param_bounds: vec![],
        type_params: Vec::new(),
        captured_type_params: Vec::new(),
        supertypes: vec![],
        interfaces_before_superclass: 0,
        properties: Vec::new(),
        fields,
        ctor_param_count: 0,
        constructor_prefix_count: 0,
        ctor_args,
        ctor_param_annotations: Vec::new(),
        init_body: None,
        pre_super_param_fields,
        explicit_param_stores: false,
        methods: vec![inv_fid],
        installed_interface_overrides: Vec::new(),
        is_interface: false,
        is_fun_interface: false,
        is_annotation: false,
        annotation_impl_of: None,
        annotation_impl_is_member: false,
        is_sealed: false,
        sealed_subclasses: Default::default(),
        is_abstract: false,
        has_unimplemented_abstract_members: false,
        is_open: false,
        superclass: krusty::types::type_name(CONTINUATION_IMPL),
        super_arg_prelude: Vec::new(),
        super_args: vec![super_arg],
        // The generated class delegates to `ContinuationImpl(Continuation)`. This field is now the
        // backend's exact selected-constructor contract, so it must describe the target parameter,
        // not the continuation class's `label: Int` storage field.
        super_ctor_params: vec![continuation_ty()],
        super_ctor: krusty::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
        is_enum: false,
        enum_entries: vec![],
        is_enum_entry: false,
        prop_ref: None,
        func_ref: None,
        lambda: None,
        sam_wrapper: None,
        bridges: vec![],
        interfaces: Default::default(),
        is_object: false,
        is_companion: false,
        companion_class: None,
        activation: Default::default(),
        published_nested_classifiers: Vec::new(),
        secondary_ctors: vec![],
        has_primary_ctor: true,
        applied_annotations: krusty::ir::DeclarationAnnotations::default(),
        primary_ctor_annotations: krusty::ir::DeclarationAnnotations::default(),
        primary_ctor_spellings: None,
        field_annotations: Vec::new(),
        property_annotations: Vec::new(),
        annotation_retention: None,
    };
    let class = ir.add_class(class);
    ir.jvm_continuation_functions.insert(class, outer_fid);
    // kotlinc copies the suspend function's own type parameters onto its continuation class, which
    // therefore carries a generic `Signature` over the `ContinuationImpl` superclass.
    if let Some(function) = ir.signatures.get(&outer_fid) {
        let type_params = function.type_params.clone();
        if !type_params.is_empty() {
            ir.insert_lowered_class_signature(
                krusty::types::type_name(internal),
                krusty::ir::IrGenericSig {
                    type_params,
                    params: Vec::new(),
                    ret: None,
                    supers: vec![Ty::obj(CONTINUATION_IMPL)],
                },
            );
        }
    }
    Some(class)
}

/// Give suspend function `fid` its CPS signature: a trailing `Continuation` parameter and an erased
/// `Object` return. Returns the continuation parameter's value-index (`params + (this ? 1 : 0)`).
pub(super) fn adopt_cps_signature(ir: &mut IrFile, fid: u32) -> u32 {
    // Keep the declared signature before it is consumed — the class's `@Metadata` and the method's
    // generic `Signature` both describe the function as Kotlin declared it.
    {
        let f = &ir.functions[fid as usize];
        let declared = (f.params.clone(), f.ret);
        ir.suspend_declared_sigs.insert(fid, declared);
    }
    // CPS signature: append the continuation parameter, erase the return to Object.
    let f = &mut ir.functions[fid as usize];
    f.params.push(continuation_ty());
    f.param_checks.push(None);
    f.ret = object_ty();
    // Preserve the synthesized continuation's ROLE in the physical parameter contract. The JVM
    // debug boundary formats it `$completion`; Kotlin metadata describes the declared function
    // and therefore reads only the leading declaration identities.
    if let Some(info) = ir.function_facts.get_mut(fid).params.as_mut() {
        info.identities
            .push(krusty::ir::IrParameterIdentity::generated(
                krusty::ir::IrGeneratedParameterRole::Continuation,
                None,
            ));
    }
    // kotlinc emits NO `checkNotNullParameter` on a suspend fn: the state-machine RE-ENTRY call
    // (`foo(null, continuation)`) passes null for every value parameter (the real values live in
    // the continuation's spill fields), so an entry null-check would throw on resume.
    for chk in f.param_checks.iter_mut() {
        *chk = None;
    }
    let f = &ir.functions[fid as usize];
    f.params.len() as u32 - 1 + u32::from(!f.is_static)
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrFunction, IrGenericSig, IrTypeParameter};
    use krusty::types::{type_name, TypeVariance, Visibility};

    fn type_param(semantic_name: &str) -> IrTypeParameter {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        IrTypeParameter {
            name: "T".to_owned(),
            semantic_name: semantic_name.to_owned(),
            bounds: vec![(any, false)],
            variance: TypeVariance::Invariant,
            reified: false,
            captured_from_enclosing: false,
            erased_upper_bound: Some(any),
        }
    }

    fn contains_local_reentry(ir: &IrFile, target: u32, expected: Ty) -> bool {
        ir.exprs.iter().any(|expr| {
            matches!(
                expr,
                IrExpr::Call { callee, .. }
                    if matches!(&**callee, Callee::Local { function, type_arguments }
                        if *function == target && type_arguments.as_ref() == [expected])
            )
        })
    }

    fn contains_member_reentry(ir: &IrFile, expected: Ty) -> bool {
        ir.exprs.iter().any(|expr| {
            matches!(
                expr,
                IrExpr::MethodCall { type_arguments, .. } if type_arguments.as_ref() == [expected]
            )
        })
    }

    #[test]
    fn generic_continuation_reentries_record_declared_type_arguments() {
        let mut ir = IrFile::default();
        let top_param = type_param("top::T");
        let top_formal = top_param.ty();
        let top = ir.add_fun(IrFunction {
            name: "suspendTop".to_owned(),
            params: vec![top_formal, continuation_ty()],
            ret: object_ty(),
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.signatures.insert(
            top,
            IrGenericSig {
                type_params: vec![top_param],
                params: vec![top_formal],
                ret: Some(Ty::Unit),
                supers: Vec::new(),
            },
        );
        let mut suspended_top = SuspendedResultReturns::default();
        assert!(build_continuation_class(
            &mut ir,
            "SampleKt$suspendTop$1",
            &SpillLayout::default(),
            &mut suspended_top,
            ContinuationOwner {
                function: top,
                receiver: None,
                static_owner: None,
                params: &[top_formal],
            },
        )
        .is_some());
        assert!(contains_local_reentry(&ir, top, top_formal));

        let owner = type_name("sample/SuspendHost");
        let member_param = type_param("Host.priv::T");
        let member_formal = member_param.ty();
        let member = ir.add_fun(IrFunction {
            name: "suspendPrivate".to_owned(),
            params: vec![member_formal, continuation_ty()],
            ret: object_ty(),
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner),
            param_checks: Vec::new(),
        });
        ir.set_method_visibility(member, Visibility::Private);
        ir.signatures.insert(
            member,
            IrGenericSig {
                type_params: vec![member_param],
                params: vec![member_formal],
                ret: Some(Ty::Unit),
                supers: Vec::new(),
            },
        );
        let mut class = krusty::ir::test_support::blank_class("sample/SuspendHost");
        class.methods.push(member);
        let class_id = ir.add_generated_class(class);
        ir.note_class_method(class_id, member);
        let mut suspended_member = SuspendedResultReturns::default();
        assert!(build_continuation_class(
            &mut ir,
            "sample/SuspendHost$suspendPrivate$1",
            &SpillLayout::default(),
            &mut suspended_member,
            ContinuationOwner {
                function: member,
                receiver: Some(owner),
                static_owner: None,
                params: &[member_formal],
            },
        )
        .is_some());
        assert!(contains_member_reentry(&ir, member_formal));
        assert_eq!(ir.validate_semantic_contracts(), Ok(()));
    }
}
