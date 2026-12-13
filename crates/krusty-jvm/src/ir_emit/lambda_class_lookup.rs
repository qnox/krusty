//! JVM class-method selection for surviving lambda expressions.

use krusty::fx_hash::HashMap;
use krusty::ir::{ExprId, FunId, IrExpr, IrFile};

use super::{is_high_arity_function, LambdaMode, LambdaModes};
use crate::override_results::boxes_sam_result;

/// How the closure of a lambda (or a conversion to `sam`) of `arity` parameters is realized under
/// `modes`. A callable-reference adapter, a high-arity function, and a SAM method with a boxed
/// result are classes under any mode, as kotlinc writes them. Surviving suspend lambdas (those not
/// realized as `SuspendLambda` subclasses) never become synchronous `kotlin.jvm.internal.Lambda`
/// classes, so unless high-arity they remain on `LambdaMode::Indy` even under `-Xlambdas=class`.
pub(super) fn lambda_mode_for(
    modes: LambdaModes,
    sam: Option<&krusty::ir::IrSamTarget>,
    arity: u8,
    suspend: bool,
) -> LambdaMode {
    match sam {
        Some(target) if target.function_adapter || boxes_sam_result(target) => LambdaMode::Class,
        Some(_) => modes.sam_conversions,
        None if is_high_arity_function(arity) => LambdaMode::Class,
        None if suspend => LambdaMode::Indy,
        None => modes.lambdas,
    }
}

/// The first class-eligible closure expression for each implementation in the final JVM IR.
pub(crate) struct ClassLambdaMethods(HashMap<FunId, ExprId>);

impl ClassLambdaMethods {
    pub(crate) fn new(ir: &IrFile, modes: LambdaModes) -> Self {
        let mut methods = HashMap::default();
        for (index, expression) in ir.exprs.iter().enumerate() {
            let IrExpr::Lambda { impl_fn, .. } = expression else {
                continue;
            };
            if !methods.contains_key(impl_fn)
                && class_lambda_method(ir, expression, modes).is_some()
            {
                methods.insert(*impl_fn, index as ExprId);
            }
        }
        Self(methods)
    }
}

/// Naming during lowering uses the current mutable IR snapshot. Final emission shares an index
/// across class naming, access flags, and inner-class tables.
#[derive(Clone, Copy)]
pub(crate) enum LambdaClassLookup<'a> {
    Lowering(LambdaModes),
    Finalized(&'a ClassLambdaMethods),
}

impl LambdaClassLookup<'_> {
    pub(super) fn method(self, ir: &IrFile, function: u32) -> Option<&str> {
        match self {
            Self::Lowering(modes) => ir.exprs.iter().find_map(|expression| {
                if matches!(expression, IrExpr::Lambda { impl_fn, .. } if *impl_fn == function) {
                    class_lambda_method(ir, expression, modes)
                } else {
                    None
                }
            }),
            Self::Finalized(methods) => {
                let &expression = methods.0.get(&function)?;
                let IrExpr::Lambda { sam, .. } = ir.expr(expression) else {
                    unreachable!("a lambda method is indexed by its lambda expression");
                };
                Some(
                    sam.as_ref()
                        .map_or("invoke", |target| target.method.as_str()),
                )
            }
        }
    }
}

fn class_lambda_method<'ir>(
    ir: &IrFile,
    expression: &'ir IrExpr,
    modes: LambdaModes,
) -> Option<&'ir str> {
    let IrExpr::Lambda {
        impl_fn,
        arity,
        captures,
        sam,
        ..
    } = expression
    else {
        return None;
    };
    (ir.runtime_reified_lambda_implementations.contains(impl_fn)
        || ir.inline_anonymous_lambdas.contains(impl_fn)
        || lambda_mode_for(
            modes,
            sam.as_deref(),
            *arity,
            ir.suspend_funs.contains(impl_fn),
        ) == LambdaMode::Class
        || sam.as_ref().is_some_and(|target| {
            super::lambda_class::bounded_erasure_needs_class(ir, *impl_fn, target, captures.len())
        }))
    .then_some(
        sam.as_ref()
            .map_or("invoke", |target| target.method.as_str()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_sam_target(method: &str, id: u32, suspend: bool) -> Box<krusty::ir::IrSamTarget> {
        use krusty::ir::{IrSamMethod, IrSamPlacement, IrSamTarget};
        use krusty::types::{type_name, Ty};

        Box::new(IrSamTarget {
            classifier: type_name("Callback"),
            method: method.into(),
            method_target: IrSamMethod::Module(krusty::fir::CallableId::from_raw(id)),
            parameters: Vec::new(),
            contravariant_parameters: Vec::new(),
            result: Ty::Unit,
            declared_parameters: Vec::new(),
            declared_result: Ty::Unit,
            interface_parameters: Vec::new(),
            interface_result: Ty::Unit,
            context_count: 0,
            has_receiver: false,
            suspend,
            source_suspend: suspend,
            requires_object_dispatch: false,
            class_realization: false,
            overridden_results: Vec::new(),
            dispatch_methods: Vec::new(),
            default_methods: Vec::new(),
            function_adapter: false,
            wraps_function_value: false,
            nullable: false,
            kotlin_interface: true,
            parameter_identities: Vec::new(),
            type_parameters: Vec::new(),
            placement: IrSamPlacement::ThisFile,
        })
    }

    #[test]
    fn class_lambda_lookup_keeps_the_first_eligible_expression() {
        use krusty::ir::IrFunction;
        use krusty::types::Ty;

        let mut ir = IrFile::default();
        ir.functions.push(IrFunction {
            name: "implementation".into(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        for sam in [
            Some(test_sam_target("first", 0, false)),
            None,
            Some(test_sam_target("last", 1, false)),
        ] {
            ir.add_expr(IrExpr::Lambda {
                impl_fn: 0,
                arity: 0,
                captures: Vec::new(),
                sam,
                inline_body: None,
            });
        }
        let plain_class = LambdaModes {
            lambdas: LambdaMode::Class,
            sam_conversions: LambdaMode::Indy,
        };
        let sam_class = LambdaModes {
            lambdas: LambdaMode::Indy,
            sam_conversions: LambdaMode::Class,
        };
        for (modes, expected) in [
            (plain_class, Some("invoke")),
            (sam_class, Some("first")),
            (LambdaModes::default(), None),
        ] {
            let methods = ClassLambdaMethods::new(&ir, modes);
            let indexed = LambdaClassLookup::Finalized(&methods);
            assert_eq!(indexed.method(&ir, 0), expected);
            assert_eq!(indexed.method(&ir, 1), None);
            assert_eq!(
                indexed.method(&ir, 0),
                LambdaClassLookup::Lowering(modes).method(&ir, 0)
            );
        }
    }

    #[test]
    fn surviving_suspend_lambda_never_claims_a_kotlin_lambda_class() {
        use krusty::ir::IrFunction;
        use krusty::types::Ty;

        let mut ir = IrFile::default();
        ir.functions.push(IrFunction {
            name: "implementation".into(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.suspend_funs.push(0);
        for sam in [None, Some(test_sam_target("first", 0, true))] {
            ir.add_expr(IrExpr::Lambda {
                impl_fn: 0,
                arity: 0,
                captures: Vec::new(),
                sam,
                inline_body: None,
            });
        }

        let plain_class = LambdaModes {
            lambdas: LambdaMode::Class,
            sam_conversions: LambdaMode::Indy,
        };
        let sam_class = LambdaModes {
            lambdas: LambdaMode::Indy,
            sam_conversions: LambdaMode::Class,
        };
        let both_class = LambdaModes {
            lambdas: LambdaMode::Class,
            sam_conversions: LambdaMode::Class,
        };
        for (modes, expected) in [
            (plain_class, None),
            (sam_class, Some("first")),
            (both_class, Some("first")),
            (LambdaModes::default(), None),
        ] {
            let methods = ClassLambdaMethods::new(&ir, modes);
            let indexed = LambdaClassLookup::Finalized(&methods);
            assert_eq!(indexed.method(&ir, 0), expected);
            assert_eq!(
                indexed.method(&ir, 0),
                LambdaClassLookup::Lowering(modes).method(&ir, 0)
            );
        }
    }
}
