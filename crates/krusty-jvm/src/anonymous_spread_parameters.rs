//! The JVM type of an anonymous object's forwarded lone-spread vararg.
//!
//! A sole spread of an existing reference array is `Arrays.copyOf`, whose erased result is
//! `Object[]`. kotlinc gives the forwarded constructor parameter that type and narrows it where the
//! constructor hands it to the superclass.

use krusty::ir::{IrExpr, IrFile, IrTypeOp};
use krusty::types::Ty;

pub(crate) fn erase_forwarded_spreads(ir: &mut IrFile) {
    let constructions = (0..ir.exprs.len() as u32)
        .filter_map(|id| match ir.expr(id) {
            IrExpr::Block {
                stmts,
                value: Some(value),
            } => match ir.expr(*value) {
                IrExpr::New { internal, args, .. } => {
                    Some((*value, *internal, args.clone(), stmts.clone()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    for (construction, classifier, args, prelude) in constructions {
        let Some(class) = ir
            .classes
            .iter()
            .position(|class| class.fq_name == classifier && class.is_anonymous_object)
        else {
            continue;
        };
        for (position, argument) in args.into_iter().enumerate() {
            let forwarded = ir.classes[class]
                .ctor_args
                .get(position)
                .is_some_and(|parameter| parameter.anonymous_super_forward.is_some());
            let IrExpr::GetValue(temporary) = *ir.expr(argument) else {
                continue;
            };
            if !forwarded {
                continue;
            }
            let Some((declaration, spread)) = lone_reference_spread(ir, &prelude, temporary) else {
                continue;
            };
            erase(ir, class, position, construction, declaration, spread);
        }
    }
}

/// The declaration of `temporary` and its initializer, when that is one copied reference array.
fn lone_reference_spread(ir: &IrFile, prelude: &[u32], temporary: u32) -> Option<(u32, u32)> {
    prelude.iter().find_map(|&statement| {
        let IrExpr::Variable {
            index,
            init: Some(init),
            ..
        } = ir.expr(statement)
        else {
            return None;
        };
        let IrExpr::Vararg {
            array_type,
            elements,
            spreads,
            ..
        } = ir.expr(*init)
        else {
            return None;
        };
        let copied = *index == temporary
            && elements.len() == 1
            && spreads.as_slice() == [true]
            && crate::ir_emit::produces_erased_reference_spread(ir, array_type, elements, spreads);
        copied.then_some((statement, *init))
    })
}

fn erase(
    ir: &mut IrFile,
    class: usize,
    position: usize,
    construction: u32,
    declaration: u32,
    spread: u32,
) {
    let erased = Ty::obj_args("kotlin/Array", &[Ty::nullable(Ty::obj("kotlin/Any"))]);
    let declared = std::mem::replace(&mut ir.classes[class].ctor_args[position].ty, erased);
    if let IrExpr::Vararg { array_type, .. } = &mut ir.exprs[spread as usize] {
        *array_type = erased;
    }
    if let IrExpr::Variable { ty, .. } = &mut ir.exprs[declaration as usize] {
        *ty = erased;
    }
    if let IrExpr::New {
        ctor_params: Some(parameters),
        ..
    } = &mut ir.exprs[construction as usize]
    {
        parameters[position] = erased;
    }
    // Parameter 0 is `this`.
    let parameter = position as u32 + 1;
    for index in 0..ir.classes[class].super_args.len() {
        let argument = ir.classes[class].super_args[index];
        if matches!(ir.expr(argument), IrExpr::GetValue(value) if *value == parameter) {
            let narrowed = ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                argument,
                declared,
            ));
            ir.classes[class].super_args[index] = narrowed;
        }
    }
}
