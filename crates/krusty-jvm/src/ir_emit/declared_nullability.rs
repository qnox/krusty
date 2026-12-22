//! kotlinc's synthesized `@NotNull`/`@Nullable` on a declared function's result and parameters.
//!
//! A reference result or parameter is annotated with its declared nullability, classified by
//! `declared_type_nullability`. A value-class member's static replacement leaves its carrier
//! unannotated, and so does every position whose type is a bare type parameter with a nullable bound.
//! A value class's `constructor-impl` declares the class's own constructor parameters and returns the
//! class type, so its result is always `@NotNull` whatever the carrier. The value-class interface entry, which stands in
//! for that member on the box, carries the same annotations less the carrier. A suspend
//! function's result is its CPS `Object`, always `@Nullable`.

use super::body_has_reified_markers;
use crate::declared_type_nullability::{declared_annotation, is_unannotated_type_parameter};
use krusty::ir::IrFile;
use krusty::types::{Ty, TyKind};

/// The nullability annotation type descriptors of one function, in physical parameter order.
pub(super) struct DeclaredNullability {
    pub(super) result: Option<&'static str>,
    pub(super) parameters: Vec<Option<&'static str>>,
}

pub(super) fn declared_nullability(ir: &IrFile, fid: u32) -> DeclaredNullability {
    let f = &ir.functions[fid as usize];
    let ann_of = |physical: Ty, semantic: Ty| declared_annotation(semantic, physical);
    // A bare type parameter whose upper-bound chain admits null has no fixed nullability
    // annotation. A non-null bound (`T : Any`) or `T & Any` is different: kotlinc publishes
    // `@NotNull` on that occurrence.
    let gsig = ir.signatures.get(&fid);
    let member_sem = ir.member_semantic_sigs.get(&fid);
    let unannotated_type_parameter = is_unannotated_type_parameter;
    let value_class_declaration = ir.vc_declared_sigs.get(&fid);
    // A synthesized value-class `constructor-impl` has already been rewritten to its carrier in
    // `f.params`, but its recorded representation signature still owns the source parameters. A
    // non-null `N` whose carrier is `String?` is therefore `@NotNull`, not `@Nullable`, at the
    // constructor boundary. Physical carrier nullability must not replace that semantic fact.
    let value_class_constructor = ir
        .jvm_value_class_constructor_impls
        .contains_key(&fid)
        .then(|| ir.jvm_value_class_member_signatures.get(&fid))
        .flatten();
    let value_class_parameters = value_class_declaration
        .map(|(_, parameters, _)| parameters.as_slice())
        .or_else(|| value_class_constructor.map(|signature| signature.params.as_slice()));
    // A LAMBDA IMPL (`<fn>$lambda$N`) is a synthetic realization — kotlinc gives it debug tables
    // but NO nullability annotations.
    let lambda_impl = ir.lambda_own_params_from.contains_key(&fid);
    let reified_body = f
        .body
        .is_some_and(|body| body_has_reified_markers(ir, body));
    // A suspend function returns its result or `COROUTINE_SUSPENDED` through the CPS `Object`,
    // which kotlinc annotates `@Nullable` whatever the declared result.
    let suspend =
        ir.suspend_funs.contains(&fid) || crate::suspend_impls::is_suspend_trampoline(ir, fid);
    // An inferred Java result retains its flexible declaration type and therefore commits to
    // neither nullability face.
    let flexible_result = ir
        .facts(fid)
        .declared_spellings
        .as_ref()
        .is_some_and(|spellings| spellings.ret.flexible_upper_bound.is_some())
        || matches!(
            gsig.and_then(|signature| signature.ret)
                .or(member_sem.map(|(_, result)| *result))
                .unwrap_or(f.ret)
                .kind(),
            TyKind::PlatformNullable(_)
        );
    let ret_ann = (!lambda_impl
        && !reified_body
        && (suspend
            || (!flexible_result
                && gsig.is_none_or(|g| !g.ret.is_some_and(unannotated_type_parameter))
                && member_sem.is_none_or(|(_, r)| !unannotated_type_parameter(*r)))))
    .then(|| {
        if suspend {
            return ann_of(f.ret, Ty::nullable(f.ret));
        }
        // `constructor-impl` returns the value class itself, never null whatever its carrier.
        let semantic = value_class_declaration
            .map(|(_, _, result)| *result)
            .or_else(|| value_class_constructor.and_then(|signature| signature.ret))
            .or_else(|| member_sem.map(|(_, result)| *result))
            .or_else(|| gsig.and_then(|signature| signature.ret))
            .unwrap_or(f.ret);
        ann_of(f.ret, semantic)
    })
    .flatten();
    // A parameter's declared `?` lives in a side-table (not in `f.params`, which stays non-null for the
    // mangle); consult it so a nullable reference parameter is annotated `@Nullable`, not `@NotNull`.
    let declared = ir.declared_parameters(fid);
    // A value-class member's static `-impl` has one backend-generated carrier before its source
    // parameters. Declaration-side facts never acquire that physical prefix.
    let value_class_receiver_prefix = usize::from(ir.jvm_value_class_receiver_impls.contains(&fid));
    let param_anns: Vec<Option<&'static str>> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let source_index = i.checked_sub(value_class_receiver_prefix);
            let is_unannotated_tparam = source_index.is_some_and(|index| {
                gsig.and_then(|g| g.params.get(index))
                    .copied()
                    .is_some_and(unannotated_type_parameter)
                    || member_sem
                        .and_then(|(ps, _)| ps.get(index))
                        .copied()
                        .is_some_and(unannotated_type_parameter)
                    || value_class_parameters
                        .and_then(|parameters| parameters.get(index))
                        .copied()
                        .is_some_and(unannotated_type_parameter)
            });
            let carrier_receiver = i == 0 && ir.jvm_value_class_receiver_impls.contains(&fid);
            if lambda_impl || reified_body || is_unannotated_tparam || carrier_receiver {
                None
            } else {
                let semantic = source_index
                    .and_then(|index| {
                        value_class_parameters.and_then(|parameters| parameters.get(index))
                    })
                    .copied()
                    .unwrap_or(*t);
                let nullable = if value_class_parameters.is_some() {
                    semantic.is_nullable()
                } else {
                    source_index.is_some_and(|index| declared.is_nullable(index))
                };
                // A parameter is a value slot: a `Unit` one is the `kotlin.Unit` reference.
                let physical = krusty::jvm::method_descriptors::jvm_value_ty(t);
                if nullable {
                    ann_of(physical, Ty::nullable(semantic))
                } else {
                    ann_of(physical, semantic)
                }
            }
        })
        .collect();
    DeclaredNullability {
        result: ret_ann,
        parameters: param_anns,
    }
}

#[cfg(test)]
mod tests {
    use crate::ir_emit::invariant_tests::emit_for_test;
    use crate::ir_emit::EmitRun;
    use krusty::ir::{
        IrAccessorLines, IrConst, IrExpr, IrFile, IrStatic, IrStaticAccessors, IrStaticPhases,
    };
    use krusty::jvm::classreader::{parse_class, JavaNullability};
    use krusty::types::{type_name, Ty, Visibility};

    fn facade_erased_static(
        name: &str,
        ty: Ty,
        erased_declared_ty: Ty,
        init: u32,
        line: u32,
    ) -> IrStatic {
        IrStatic {
            name: name.into(),
            ty,
            init: Some(init),
            is_var: true,
            is_const: false,
            is_lateinit: false,
            owner: None,
            visibility: Visibility::Public,
            erased_declared_ty: Some(erased_declared_ty),
            accessors: IrStaticAccessors::DEFAULT,
            line,
            accessor_lines: IrAccessorLines::default(),
            source_order: 0,
            property_delegate: false,
            deferred: false,
            phase: IrStaticPhases::default(),
        }
    }

    #[test]
    fn primitive_erased_value_class_static_accessors_omit_nullability_annotations() {
        let mut ir = IrFile::default();
        let value_ty = Ty::obj_name(type_name("demo/UIntBox"));
        let ref_ty = Ty::obj_name(type_name("demo/LabelBox"));

        let prim_init = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        ir.statics.push(facade_erased_static(
            "prim",
            Ty::Int,
            value_ty,
            prim_init,
            3,
        ));

        let ref_init = ir.add_expr(IrExpr::Const(IrConst::String("ok".into())));
        ir.statics.push(facade_erased_static(
            "text",
            Ty::String,
            ref_ty,
            ref_init,
            4,
        ));

        let null_ref_init = ir.add_expr(IrExpr::Const(IrConst::Null));
        ir.statics.push(facade_erased_static(
            "opt",
            Ty::nullable(Ty::String),
            Ty::nullable(ref_ty),
            null_ref_init,
            5,
        ));

        let run = EmitRun::default();
        let classes = emit_for_test(&ir, "StaticNullabilityFixtureKt", &run)
            .unwrap_or_else(|| panic!("emitted classes: {:?}", run.emit_error()));
        let bytes = &classes
            .iter()
            .find(|(name, _)| name == "StaticNullabilityFixtureKt")
            .expect("facade class")
            .1;
        let info = parse_class(bytes).expect("readable facade class");

        for (name, desc) in [("getPrim", "()I"), ("setPrim", "(I)V")] {
            let method = info
                .methods
                .iter()
                .find(|m| m.name == name && m.descriptor == desc)
                .unwrap_or_else(|| panic!("missing {name}{desc}"));
            assert_eq!(
                method.return_nullability, None,
                "{name}{desc} must carry no return nullability annotation"
            );
            assert!(
                method.parameter_nullability.iter().all(Option::is_none),
                "{name}{desc} must carry no parameter nullability annotation: {:?}",
                method.parameter_nullability
            );
        }

        let get_text = info
            .methods
            .iter()
            .find(|m| m.name == "getText")
            .expect("getText");
        assert_eq!(get_text.return_nullability, Some(JavaNullability::NotNull));
        let set_text = info
            .methods
            .iter()
            .find(|m| m.name == "setText")
            .expect("setText");
        assert_eq!(
            set_text.parameter_nullability,
            vec![Some(JavaNullability::NotNull)]
        );

        let get_opt = info
            .methods
            .iter()
            .find(|m| m.name == "getOpt")
            .expect("getOpt");
        assert_eq!(get_opt.return_nullability, Some(JavaNullability::Nullable));
        let set_opt = info
            .methods
            .iter()
            .find(|m| m.name == "setOpt")
            .expect("setOpt");
        assert_eq!(
            set_opt.parameter_nullability,
            vec![Some(JavaNullability::Nullable)]
        );
    }
}
