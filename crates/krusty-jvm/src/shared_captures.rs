//! JVM realization of shared mutable capture cells.
//!
//! Checked FIR and common IR keep the captured element's Kotlin type. A sparse identity edge marks
//! declaration slots that physically carry the shared cell; this pass realizes class fields and
//! constructor parameters as `kotlin.jvm.internal.Ref` holders without making that JVM choice part
//! of frontend semantics.

use krusty::fx_hash::HashMap;

use krusty::ir::{ClassId, IrExpr, IrFile};
use krusty::types::{Ty, TyKind, TypeName};

const OBJECT_REF: &str = "kotlin/jvm/internal/Ref$ObjectRef";

/// Whether `name` is the generic object cell. kotlinc builds the `Ref` classes itself, so the
/// cell's shape (one invariant type parameter, no enclosing class, final) is the backend's own
/// knowledge and no classpath has to carry the class.
pub(super) fn is_object_cell(name: TypeName) -> bool {
    name.matches(OBJECT_REF)
}

/// The JVM holder class and its `element` field descriptor for one captured element type.
pub(crate) fn holder_class(elem: &Ty) -> (&'static str, &'static str) {
    use krusty::ir::shared_cell_aliases::holders::ElementCell;
    match ElementCell::of(elem) {
        ElementCell::Int => ("kotlin/jvm/internal/Ref$IntRef", "I"),
        ElementCell::Long => ("kotlin/jvm/internal/Ref$LongRef", "J"),
        ElementCell::Float => ("kotlin/jvm/internal/Ref$FloatRef", "F"),
        ElementCell::Double => ("kotlin/jvm/internal/Ref$DoubleRef", "D"),
        ElementCell::Boolean => ("kotlin/jvm/internal/Ref$BooleanRef", "Z"),
        ElementCell::Char => ("kotlin/jvm/internal/Ref$CharRef", "C"),
        ElementCell::Byte => ("kotlin/jvm/internal/Ref$ByteRef", "B"),
        ElementCell::Short => ("kotlin/jvm/internal/Ref$ShortRef", "S"),
        ElementCell::Object => ("kotlin/jvm/internal/Ref$ObjectRef", "Ljava/lang/Object;"),
    }
}

/// The holder's type. kotlinc types an object cell as `Ref.ObjectRef<T>` over the element, so its
/// generic `Signature` names the element (`Ref$ObjectRef<Ljava/lang/String;>`); a primitive cell
/// is not generic.
pub(super) fn holder_ty(elem: &Ty) -> Ty {
    match holder_class(elem) {
        (holder, _) if holder == OBJECT_REF => Ty::obj_args(holder, &[*elem]),
        (holder, _) => Ty::obj(holder),
    }
}

/// Replace only backend declaration slots. The marker map remains logical so metadata, diagnostics,
/// and non-JVM backends never observe `Ref$*Ref` as the captured source value's type.
pub(super) fn lower_class_capture_slots(ir: &mut IrFile) {
    // Each cell is an optional field and the constructor-prefix parameter that fills or carries it.
    // A local class can keep a capture in its parameter alone, so `field` may be `None`.
    let mut physical = HashMap::<ClassId, Vec<(Option<usize>, usize, Ty)>>::default();
    for (class_index, declaration) in ir.classes.iter().enumerate() {
        let class = class_index as ClassId;
        for (parameter, argument) in declaration.ctor_args.iter().enumerate() {
            let shared_element = ir
                .constructor_shared_cell_element(class, parameter)
                .map(|element| (argument.field_index.map(|field| field as usize), element));
            if let Some((field, element)) = shared_element {
                physical
                    .entry(class)
                    .or_default()
                    .push((field, parameter, holder_ty(&element)));
            }
        }
    }
    for slots in physical.values_mut() {
        slots.sort_unstable_by_key(|&(field, parameter, _)| (field, parameter));
    }

    for (&class, slots) in &physical {
        let declaration = &mut ir.classes[class as usize];
        for &(field, parameter, holder) in slots {
            if let Some(field) = field {
                declaration.fields[field].ty = holder;
            }
            let argument = &mut declaration.ctor_args[parameter];
            argument.ty = holder;
            argument.check = None;
            for constructor in &mut declaration.secondary_ctors {
                constructor.prefix_params[parameter] = holder;
            }
        }
    }

    for (&(class, parameter), &element) in &ir.shared_super_capture_parameters {
        ir.classes[class as usize].super_ctor_params[parameter as usize] = holder_ty(&element);
    }
    for (&(class, secondary, parameter), &element) in &ir.shared_secondary_super_capture_parameters
    {
        let krusty::ir::CtorDelegateTarget::Super { target_params, .. } =
            &mut ir.classes[class as usize].secondary_ctors[secondary as usize].delegate
        else {
            unreachable!(
                "secondary superclass capture ({class}, {secondary}, {parameter}) is not a super delegation"
            );
        };
        target_params[parameter as usize] = holder_ty(&element);
    }

    let class_names = physical
        .iter()
        .map(|(&class, slots)| (ir.classes[class as usize].fq_name_id(), slots.clone()))
        .collect::<HashMap<_, _>>();
    for expression in &mut ir.exprs {
        let IrExpr::New {
            internal,
            ctor_params: Some(parameters),
            ..
        } = expression
        else {
            continue;
        };
        let Some(slots) = class_names.get(internal) else {
            continue;
        };
        for &(_, parameter, holder) in slots {
            parameters[parameter] = holder;
        }
    }
}

/// The JVM's holder of each shared cell: one `Ref` class per primitive and the object cell.
fn jvm_holders() -> krusty::ir::shared_cell_aliases::holders::CellHolders<'static> {
    krusty::ir::shared_cell_aliases::holders::CellHolders {
        holder: &|element| holder_class(element).0,
        erased: OBJECT_REF,
        constructor_cell: &erased_cell_element,
    }
}

/// Put a specialized shared cell back on the holder an uncloned escaping lambda still takes; see
/// [`krusty::ir::shared_cell_aliases::holders`].
pub(crate) fn restore_erased_escaping_capture_holders(ir: &mut IrFile) {
    krusty::ir::shared_cell_aliases::holders::restore_erased_escaping_capture_holders(
        ir,
        &jvm_holders(),
    );
}

/// Reconcile a lambda class's captured parameters with their exact shared-cell contracts before
/// class realization consumes the parameter ordinals.
pub(super) fn realize_lambda_capture_parameters(ir: &mut IrFile, function: u32, captured: usize) {
    krusty::ir::shared_cell_aliases::holders::realize_lambda_capture_parameters(
        ir,
        function,
        captured,
        &jvm_holders(),
    );
}

/// The element a constructor parameter of the erased `Ref$ObjectRef<T>` holder carries.
fn erased_cell_element(parameter: Ty) -> Option<Ty> {
    let TyKind::Obj(holder, arguments) = parameter.non_null().kind() else {
        return None;
    };
    if !holder.matches(OBJECT_REF) {
        return None;
    }
    arguments.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrClass, IrCtorArg, IrField, IrTypeOp};

    #[test]
    fn realizes_only_marked_class_capture_slots() {
        // A local class's constructor prefix: an unstored capture kept in its parameter alone,
        // then the shared and the plain stored captures, so field and parameter positions differ.
        let capture = |field_index: Option<u32>| IrCtorArg {
            name: None,
            context_kind: krusty::types::ContextParameterKind::None,
            ty: Ty::String,
            declared_ty: None,
            is_field: field_index.is_some(),
            field_index,
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            provenance: krusty::ir::IrCtorParameterProvenance::Capture,
            capture_identity: None,
        };
        let mut ir = IrFile::default();
        let mut class = IrClass::synthetic(krusty::types::type_name("Captured"));
        class.fields = vec![
            IrField::new("shared".to_string(), Ty::String),
            IrField::new("plain".to_string(), Ty::String),
        ];
        class.ctor_args = vec![capture(None), capture(Some(0)), capture(Some(1))];
        class.constructor_prefix_count = 3;
        let class = ir.add_class(class);
        ir.shared_class_capture_fields
            .insert((class, 0), Ty::String);

        lower_class_capture_slots(&mut ir);

        let holder = Ty::obj_args(OBJECT_REF, &[Ty::String]);
        let lowered = &ir.classes[class as usize];
        assert_eq!(
            lowered
                .fields
                .iter()
                .map(|field| field.ty)
                .collect::<Vec<_>>(),
            [holder, Ty::String]
        );
        assert_eq!(
            lowered
                .ctor_args
                .iter()
                .map(|argument| argument.ty)
                .collect::<Vec<_>>(),
            [Ty::String, holder, Ty::String]
        );
        assert_eq!(
            ir.shared_class_capture_fields.get(&(class, 0)),
            Some(&Ty::String)
        );
    }

    #[test]
    fn nullable_primitive_uses_object_holder() {
        assert_eq!(
            holder_class(&Ty::nullable(Ty::Int)).0,
            "kotlin/jvm/internal/Ref$ObjectRef"
        );
    }

    #[test]
    fn realizes_only_the_exact_shared_super_capture_parameter() {
        let mut ir = IrFile::default();
        let mut class = IrClass::synthetic(krusty::types::type_name("Derived"));
        class.super_ctor_params = vec![Ty::String, Ty::String];
        let class = ir.add_class(class);
        ir.shared_super_capture_parameters
            .insert((class, 0), Ty::String);

        lower_class_capture_slots(&mut ir);

        assert_eq!(
            ir.classes[class as usize].super_ctor_params,
            [Ty::obj_args(OBJECT_REF, &[Ty::String]), Ty::String]
        );
    }

    fn function(name: &str) -> krusty::ir::IrFunction {
        krusty::ir::IrFunction {
            name: name.to_string(),
            params: Vec::new(),
            ret: Ty::Int,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        }
    }

    #[test]
    fn specialized_cell_captured_by_an_erased_lambda_keeps_the_erased_holder() {
        let mut ir = IrFile::default();
        let lambda = ir.add_fun(function("read"));
        let initial = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(1)));
        let operand = ir.add_expr(IrExpr::Variable {
            index: 1,
            ty: Ty::Int,
            init: Some(initial),
            named: true,
        });
        let operand_read = ir.add_expr(IrExpr::GetValue(1));
        let cell = ir.add_expr(IrExpr::RefNew {
            elem: Ty::Int,
            init: Some(operand_read),
        });
        let declaration = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::Int,
            init: Some(cell),
            named: true,
        });
        let holder = ir.add_expr(IrExpr::GetValue(0));
        let read = ir.add_expr(IrExpr::RefGet {
            holder,
            elem: Ty::Int,
        });
        let written = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(2)));
        let write_holder = ir.add_expr(IrExpr::GetValue(0));
        let write = ir.add_expr(IrExpr::RefSet {
            holder: write_holder,
            elem: Ty::Int,
            value: written,
        });
        let capture = ir.add_expr(IrExpr::GetValue(0));
        let inner_holder = ir.add_expr(IrExpr::GetValue(0));
        let inner = ir.add_expr(IrExpr::RefGet {
            holder: inner_holder,
            elem: Ty::Int,
        });
        let lambda_expr = ir.add_expr(IrExpr::Lambda {
            impl_fn: lambda,
            arity: 0,
            captures: vec![capture],
            sam: None,
            inline_body: Some(inner),
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![operand, declaration, write, lambda_expr],
            value: Some(read),
        });
        let caller = ir.add_fun(function("box"));
        ir.functions[caller as usize].body = Some(body);
        ir.functions[lambda as usize].params = vec![Ty::ty_param("R", Ty::obj("kotlin/Any"))];
        ir.shared_capture_parameters
            .insert((lambda, 0), Ty::ty_param("R", Ty::obj("kotlin/Any")));
        ir.call_operand_bindings.insert(operand);
        ir.record_inline_declared_type(operand, Ty::ty_param("R", Ty::obj("kotlin/Any")));

        restore_erased_escaping_capture_holders(&mut ir);

        assert!(matches!(
            ir.expr(operand),
            IrExpr::Variable {
                ty,
                ..
            } if ty.ty_param_name() == Some("R")
        ));

        let IrExpr::RefNew {
            elem,
            init: Some(init),
        } = ir.expr(cell)
        else {
            panic!("cell");
        };
        assert!(matches!(elem.kind(), TyKind::TyParam(name, _) if &*name == "R"));
        assert!(matches!(
            ir.expr(*init),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == operand_read
        ));
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: moved,
            type_operand,
            ..
        } = ir.expr(read)
        else {
            panic!("read");
        };
        assert_eq!(*type_operand, Ty::Int);
        assert!(matches!(
            ir.expr(*moved),
            IrExpr::RefGet { elem, .. } if matches!(elem.kind(), TyKind::TyParam(name, _) if &*name == "R")
        ));
        let IrExpr::RefSet { elem, value, .. } = ir.expr(write) else {
            panic!("write");
        };
        assert!(matches!(elem.kind(), TyKind::TyParam(name, _) if &*name == "R"));
        assert!(matches!(
            ir.expr(*value),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } if *arg == written
        ));
        assert!(matches!(
            ir.expr(inner),
            IrExpr::RefGet { elem: Ty::Int, .. }
        ));
    }

    #[test]
    fn primitive_capture_on_the_same_holder_stays_primitive() {
        let mut ir = IrFile::default();
        let lambda = ir.add_fun(function("bump"));
        let cell = ir.add_expr(IrExpr::RefNew {
            elem: Ty::Int,
            init: None,
        });
        let declaration = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::Int,
            init: Some(cell),
            named: true,
        });
        let capture = ir.add_expr(IrExpr::GetValue(0));
        let lambda_expr = ir.add_expr(IrExpr::Lambda {
            impl_fn: lambda,
            arity: 0,
            captures: vec![capture],
            sam: None,
            inline_body: None,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration, lambda_expr],
            value: None,
        });
        let caller = ir.add_fun(function("box"));
        ir.functions[caller as usize].body = Some(body);
        ir.functions[lambda as usize].params = vec![Ty::Int];
        ir.shared_capture_parameters.insert((lambda, 0), Ty::Int);

        restore_erased_escaping_capture_holders(&mut ir);

        assert!(matches!(
            ir.expr(cell),
            IrExpr::RefNew { elem: Ty::Int, .. }
        ));
    }

    #[test]
    fn copied_generic_temporary_is_not_retyped_as_an_inline_operand() {
        let mut ir = IrFile::default();
        let lambda = ir.add_fun(function("read"));
        ir.functions[lambda as usize].params = vec![Ty::ty_param("R", Ty::obj("kotlin/Any"))];
        let initial = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(1)));
        let temporary = ir.add_expr(IrExpr::Variable {
            index: 1,
            ty: Ty::Int,
            init: Some(initial),
            named: false,
        });
        ir.record_inline_declared_type(temporary, Ty::ty_param("R", Ty::obj("kotlin/Any")));
        let temporary_read = ir.add_expr(IrExpr::GetValue(1));
        let cell = ir.add_expr(IrExpr::RefNew {
            elem: Ty::Int,
            init: Some(temporary_read),
        });
        let cell_declaration = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::Int,
            init: Some(cell),
            named: true,
        });
        let capture = ir.add_expr(IrExpr::GetValue(0));
        let lambda_expr = ir.add_expr(IrExpr::Lambda {
            impl_fn: lambda,
            arity: 0,
            captures: vec![capture],
            sam: None,
            inline_body: None,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![temporary, cell_declaration, lambda_expr],
            value: None,
        });
        let caller = ir.add_fun(function("box"));
        ir.functions[caller as usize].body = Some(body);
        ir.shared_capture_parameters
            .insert((lambda, 0), Ty::ty_param("R", Ty::obj("kotlin/Any")));

        restore_erased_escaping_capture_holders(&mut ir);

        assert!(matches!(
            ir.expr(temporary),
            IrExpr::Variable { ty: Ty::Int, .. }
        ));
        assert!(matches!(
            ir.expr(cell),
            IrExpr::RefNew {
                elem,
                ..
            } if elem.ty_param_name() == Some("R")
        ));
    }

    #[test]
    fn value_class_capture_keeps_the_specialized_holder() {
        let mut ir = IrFile::default();
        let lambda = ir.add_fun(function("write"));
        ir.functions[lambda as usize].params = vec![Ty::Int];
        let cell = ir.add_expr(IrExpr::RefNew {
            elem: Ty::Int,
            init: None,
        });
        let declaration = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::Int,
            init: Some(cell),
            named: true,
        });
        let capture = ir.add_expr(IrExpr::GetValue(0));
        let lambda_expr = ir.add_expr(IrExpr::Lambda {
            impl_fn: lambda,
            arity: 0,
            captures: vec![capture],
            sam: None,
            inline_body: None,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration, lambda_expr],
            value: None,
        });
        let caller = ir.add_fun(function("box"));
        ir.functions[caller as usize].body = Some(body);
        // The capture record still names the value class. The implementation parameter was
        // specialized with the cell, and that parameter is the holder.
        ir.shared_capture_parameters
            .insert((lambda, 0), Ty::obj("demo/Z"));

        restore_erased_escaping_capture_holders(&mut ir);

        assert!(matches!(
            ir.expr(cell),
            IrExpr::RefNew { elem: Ty::Int, .. }
        ));
    }

    #[test]
    fn disagreeing_implementations_share_the_erased_holder() {
        let mut ir = IrFile::default();
        let erased = ir.add_fun(function("erased"));
        ir.functions[erased as usize].params = vec![Ty::ty_param("R", Ty::obj("kotlin/Any"))];
        let specialized = ir.add_fun(function("specialized"));
        ir.functions[specialized as usize].params = vec![Ty::Int];
        let specialized_holder = ir.add_expr(IrExpr::GetValue(0));
        let specialized_read = ir.add_expr(IrExpr::RefGet {
            holder: specialized_holder,
            elem: Ty::Int,
        });
        ir.functions[specialized as usize].body = Some(specialized_read);
        let cell = ir.add_expr(IrExpr::RefNew {
            elem: Ty::Int,
            init: None,
        });
        let declaration = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::Int,
            init: Some(cell),
            named: true,
        });
        let erased_capture = ir.add_expr(IrExpr::GetValue(0));
        let erased_lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: erased,
            arity: 0,
            captures: vec![erased_capture],
            sam: None,
            inline_body: None,
        });
        let specialized_capture = ir.add_expr(IrExpr::GetValue(0));
        let specialized_lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: specialized,
            arity: 0,
            captures: vec![specialized_capture],
            sam: None,
            inline_body: None,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration, erased_lambda, specialized_lambda],
            value: None,
        });
        let caller = ir.add_fun(function("box"));
        ir.functions[caller as usize].body = Some(body);
        ir.shared_capture_parameters
            .insert((erased, 0), Ty::ty_param("R", Ty::obj("kotlin/Any")));
        ir.shared_capture_parameters
            .insert((specialized, 0), Ty::Int);

        restore_erased_escaping_capture_holders(&mut ir);

        assert!(matches!(
            ir.expr(cell),
            IrExpr::RefNew {
                elem,
                ..
            } if elem.ty_param_name() == Some("R")
        ));
        assert!(matches!(
            ir.functions[specialized as usize].params.as_slice(),
            [parameter] if parameter.ty_param_name() == Some("R")
        ));
        assert!(matches!(
            ir.shared_capture_parameters.get(&(specialized, 0)).map(|ty| ty.kind()),
            Some(TyKind::TyParam(name, _)) if &*name == "R"
        ));
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: moved,
            type_operand: Ty::Int,
            ..
        } = ir.expr(specialized_read)
        else {
            panic!("specialized read");
        };
        assert!(matches!(
            ir.expr(*moved),
            IrExpr::RefGet {
                elem,
                ..
            } if elem.ty_param_name() == Some("R")
        ));
    }

    #[test]
    fn lambda_class_reconciles_shared_accesses_before_consuming_capture_ordinals() {
        let mut ir = IrFile::default();
        let lambda = ir.add_fun(function("specialized"));
        ir.functions[lambda as usize].params = vec![Ty::Int];
        let read_holder = ir.add_expr(IrExpr::GetValue(0));
        let read = ir.add_expr(IrExpr::RefGet {
            holder: read_holder,
            elem: Ty::Int,
        });
        let written = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(2)));
        let write_holder = ir.add_expr(IrExpr::GetValue(0));
        let write = ir.add_expr(IrExpr::RefSet {
            holder: write_holder,
            elem: Ty::Int,
            value: written,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![write],
            value: Some(read),
        });
        ir.functions[lambda as usize].body = Some(body);
        let erased = Ty::ty_param("R", Ty::obj("kotlin/Any"));
        ir.shared_capture_parameters.insert((lambda, 0), erased);

        realize_lambda_capture_parameters(&mut ir, lambda, 1);

        assert_eq!(ir.functions[lambda as usize].params, [erased]);
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: moved,
            type_operand: Ty::Int,
            ..
        } = ir.expr(read)
        else {
            panic!("specialized read");
        };
        assert!(matches!(
            ir.expr(*moved),
            IrExpr::RefGet { elem, .. } if *elem == erased
        ));
        let IrExpr::RefSet { elem, value, .. } = ir.expr(write) else {
            panic!("specialized write");
        };
        assert_eq!(*elem, erased);
        assert!(matches!(
            ir.expr(*value),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand, .. } if *arg == written && *type_operand == erased
        ));
    }

    #[test]
    fn specialized_copy_returns_to_the_declaration_owned_erased_holder() {
        let mut ir = IrFile::default();
        let copy = ir.add_fun(function("specialized_copy"));
        ir.functions[copy as usize].params = vec![Ty::Long];
        let holder = ir.add_expr(IrExpr::GetValue(0));
        let read = ir.add_expr(IrExpr::RefGet {
            holder,
            elem: Ty::Long,
        });
        ir.functions[copy as usize].body = Some(read);
        let erased = Ty::ty_param("R", Ty::obj("kotlin/Any"));
        ir.shared_capture_parameters.insert((copy, 0), erased);

        restore_erased_escaping_capture_holders(&mut ir);

        assert_eq!(ir.functions[copy as usize].params, [erased]);
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: moved,
            type_operand: Ty::Long,
            ..
        } = ir.expr(read)
        else {
            panic!("the specialized read unboxes from the erased holder");
        };
        assert!(matches!(
            ir.expr(*moved),
            IrExpr::RefGet { elem, .. } if *elem == erased
        ));
    }

    #[test]
    fn fieldless_shared_cell_prefix_parameter_uses_holder_type() {
        let mut ir = IrFile::default();
        let name = krusty::types::type_name("sample/Anonymous");
        let mut class = krusty::ir::IrClass::synthetic(name);
        class.constructor_prefix_count = 1;
        class.ctor_args.push(krusty::ir::IrCtorArg {
            name: None,
            context_kind: krusty::types::ContextParameterKind::None,
            ty: Ty::Int,
            declared_ty: None,
            is_field: false,
            field_index: None,
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: Some(krusty::ir::IrConstructorCapture {
                source_name: "count".into(),
                receiver: None,
                crossinline_parameter: None,
                inlined: false,
                shared_cell: true,
            }),
            provenance: krusty::ir::IrCtorParameterProvenance::Capture,
            capture_identity: None,
        });
        let class_id = ir.add_class(class);
        let site = ir.add_expr(IrExpr::New {
            internal: name,
            args: vec![0],
            ctor_params: Some(vec![Ty::Int]),
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        });

        lower_class_capture_slots(&mut ir);

        let expected = Ty::obj("kotlin/jvm/internal/Ref$IntRef");
        assert!(ir.classes[class_id as usize].fields.is_empty());
        assert_eq!(ir.classes[class_id as usize].ctor_args[0].ty, expected);
        assert!(matches!(
            ir.expr(site),
            IrExpr::New { ctor_params: Some(params), .. } if params.as_slice() == [expected]
        ));
    }
}
