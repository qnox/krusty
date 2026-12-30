//! Range constructions on a target that does not lay out the range class.
//!
//! Checked IR keeps `start..end` as a range construction beside the declaration selected for it
//! (`Int.rangeTo`), so a target that lays out the range classes itself builds the range directly.
//! A target that does not builds it as kotlinc does: by calling that declaration, whose library
//! body constructs the range. The call is an ordinary dependency call from here on, so support
//! emission selects its body and the target calls it like any other.

use super::CheckedBackendCallables;
use crate::ir::{Callee, IrCheckedOperation, IrExpr, IrFile};
use crate::libraries::ExternalCallableKind;
use crate::types::TypeName;

/// Turn every range construction whose class `represents` rejects into a call of its declaration.
pub(crate) fn realize(
    ir: &mut IrFile,
    callables: &CheckedBackendCallables,
    represents: &dyn Fn(TypeName) -> bool,
) -> Result<(), String> {
    for expression in 0..ir.exprs.len() {
        let IrExpr::Checked(operation) = &ir.exprs[expression] else {
            continue;
        };
        let IrCheckedOperation::RangeConstruction {
            start,
            end,
            result,
            declaration,
            ..
        } = **operation
        else {
            continue;
        };
        let Some(class) = result.kotlin_class_internal() else {
            continue;
        };
        if represents(class) {
            continue;
        }
        let target =
            declaration.ok_or("a range construction has no declaration building its range")?;
        let callable = callables
            .callable(target)
            .ok_or("a range construction's declaration has no frozen fact")?;
        let (params, dispatch_receiver, args) = match callable.kind {
            ExternalCallableKind::Member => {
                if callable.params.len() != 1 {
                    return Err(
                        "a member range construction's declaration does not take one parameter"
                            .into(),
                    );
                }
                (callable.params.clone(), Some(start), vec![end])
            }
            ExternalCallableKind::Extension => {
                if callable.params.len() != 2 {
                    return Err(
                        "an extension range construction's declaration does not take two parameters"
                            .into(),
                    );
                }
                (callable.params.clone(), None, vec![start, end])
            }
            _ => {
                return Err(
                    "a range construction's declaration is not a member or extension".into(),
                )
            }
        };
        ir.exprs[expression] = IrExpr::Call {
            callee: Box::new(Callee::External {
                delegated_forwarder: None,
                target,
                default_provider: None,
                params,
                ret: result,
                substitutions: Vec::new(),
                defaults: Vec::new(),
                extension_receiver_parameter: None,
                operator: None,
            }),
            dispatch_receiver,
            args,
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir::{ExternalCallableId, FirRangeOperation};
    use crate::ir::IrConst;
    use crate::libraries::{ExternalCallableRealization, LibraryCallable};
    use crate::symbol_source::SymbolSource;
    use crate::types::{type_name, Ty};

    struct RangeUntilMember(ExternalCallableId);

    impl SymbolSource for RangeUntilMember {
        fn external_callable(
            &self,
            identity: ExternalCallableId,
        ) -> Option<ExternalCallableRealization> {
            (identity == self.0).then(|| ExternalCallableRealization {
                callable: LibraryCallable::library(
                    type_name("kotlin/Byte"),
                    "rangeUntil",
                    vec![Ty::Byte],
                    Ty::obj("kotlin/ranges/IntRange"),
                    Ty::obj("kotlin/ranges/IntRange"),
                    "(B)Lkotlin/ranges/IntRange;",
                ),
                kind: ExternalCallableKind::Member,
                declaration_owner: None,
                parameter_identities: Box::new([]),
                declaration_signature: None,
                dependency_callable: None,
                direct_c_function: None,
                struct_member: None,
                klib_body_companion_receiver: None,
                klib_body_type_parameters: Box::new([]),
                klib_body_declaration_modifiers: None,
                klib_body_class_contract: None,
                klib_body_accessor: None,
                klib_body_vararg_index: None,
                klib_body_parameter_defaults: None,
                declares_parameter_defaults: false,
                default_parameters: Default::default(),
                composable_parameters: Default::default(),
                synthetic_parameters: Default::default(),
                klib_compiled_function_parameters: None,
                target_scheme: None,
                companion_extension: false,
            })
        }
    }

    #[test]
    fn realization_preserves_declaration_parameter_types_for_bounded_operands() {
        let mut ir = IrFile::default();
        let target = ExternalCallableId::from_raw(7);
        let start = ir.add_expr(IrExpr::Const(IrConst::Byte(1)));
        let end = ir.add_expr(IrExpr::Const(IrConst::Byte(5)));
        let bounded = Ty::ty_param("T", Ty::Byte);
        let result = Ty::obj("kotlin/ranges/IntRange");
        let range = ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::RangeConstruction {
                operation: FirRangeOperation::OpenEnd,
                start,
                start_type: bounded,
                end,
                end_type: bounded,
                result,
                declaration: Some(target),
            },
        )));
        let body = ir.add_expr(IrExpr::Return(Some(range)));
        ir.functions.push(crate::ir::IrFunction {
            name: "boundedByteOpen".to_string(),
            param_checks: Vec::new(),
            params: vec![bounded, bounded],
            ret: result,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
        });

        let callables =
            CheckedBackendCallables::freeze(&ir, &RangeUntilMember(target)).expect("frozen fact");
        realize(&mut ir, &callables, &|_| false).expect("realize range");

        let IrExpr::Call {
            callee,
            dispatch_receiver,
            args,
        } = ir.expr(range)
        else {
            panic!("expected external call");
        };
        let Callee::External { params, .. } = &**callee else {
            panic!("expected Callee::External");
        };
        assert_eq!(params, &[Ty::Byte]);
        assert_eq!(*dispatch_receiver, Some(start));
        assert_eq!(args, &[end]);
    }
}
