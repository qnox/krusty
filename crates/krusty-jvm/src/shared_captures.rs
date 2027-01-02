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
    if elem.is_nullable() {
        return ("kotlin/jvm/internal/Ref$ObjectRef", "Ljava/lang/Object;");
    }
    match elem.non_null().kind() {
        TyKind::INT | TyKind::UINT => ("kotlin/jvm/internal/Ref$IntRef", "I"),
        TyKind::LONG | TyKind::ULONG => ("kotlin/jvm/internal/Ref$LongRef", "J"),
        TyKind::FLOAT => ("kotlin/jvm/internal/Ref$FloatRef", "F"),
        TyKind::DOUBLE => ("kotlin/jvm/internal/Ref$DoubleRef", "D"),
        TyKind::BOOLEAN => ("kotlin/jvm/internal/Ref$BooleanRef", "Z"),
        TyKind::CHAR => ("kotlin/jvm/internal/Ref$CharRef", "C"),
        TyKind::BYTE | TyKind::UBYTE => ("kotlin/jvm/internal/Ref$ByteRef", "B"),
        TyKind::SHORT | TyKind::USHORT => ("kotlin/jvm/internal/Ref$ShortRef", "S"),
        TyKind::Obj(name, _) if name.matches("kotlin/Int") || name.matches("kotlin/UInt") => {
            ("kotlin/jvm/internal/Ref$IntRef", "I")
        }
        TyKind::Obj(name, _) if name.matches("kotlin/Long") || name.matches("kotlin/ULong") => {
            ("kotlin/jvm/internal/Ref$LongRef", "J")
        }
        TyKind::Obj(name, _) if name.matches("kotlin/Float") => {
            ("kotlin/jvm/internal/Ref$FloatRef", "F")
        }
        TyKind::Obj(name, _) if name.matches("kotlin/Double") => {
            ("kotlin/jvm/internal/Ref$DoubleRef", "D")
        }
        TyKind::Obj(name, _) if name.matches("kotlin/Boolean") => {
            ("kotlin/jvm/internal/Ref$BooleanRef", "Z")
        }
        TyKind::Obj(name, _) if name.matches("kotlin/Char") => {
            ("kotlin/jvm/internal/Ref$CharRef", "C")
        }
        TyKind::Obj(name, _) if name.matches("kotlin/Byte") || name.matches("kotlin/UByte") => {
            ("kotlin/jvm/internal/Ref$ByteRef", "B")
        }
        TyKind::Obj(name, _) if name.matches("kotlin/Short") || name.matches("kotlin/UShort") => {
            ("kotlin/jvm/internal/Ref$ShortRef", "S")
        }
        _ => ("kotlin/jvm/internal/Ref$ObjectRef", "Ljava/lang/Object;"),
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

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrClass, IrCtorArg, IrField};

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
