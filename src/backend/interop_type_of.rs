//! `kotlinx.cinterop.typeOf<T>()` on a target whose runtime reads it as the companion of `T`.
//!
//! The call stays an ordinary dependency call through checking, lowering and inline
//! specialization, which binds its type argument like any other call's. kotlinc's interop
//! lowering replaces it with the companion object of `T`, the `CVariable.Type` that
//! `sizeOf<T>()`, `alignOf<T>()` and `alloc<T>()` read. A target that asks for this
//! ([`super::CommonIrPreparation::interop_type_of`]) replaces each emitted call of that exact
//! declaration in place, so the dependency inventory roots the companion like any other object a
//! body reads. A use whose type argument is still a reified parameter of an inline template stays
//! for its call site's specialization.

use super::BackendClassifierSource;
use crate::fx_hash::HashSet;
use crate::ir::{Callee, IrExpr, IrFile};
use crate::libraries::SemanticPlatform;
use crate::types::TypeName;

/// One emitted call of `typeOf`: the expression, its result type and its type argument.
struct TypeOfCall {
    expression: crate::ir::ExprId,
    ret: crate::types::Ty,
    argument: crate::types::Ty,
}

fn type_of_calls(ir: &IrFile, provider: &dyn SemanticPlatform) -> Vec<TypeOfCall> {
    let mut seen = HashSet::default();
    let mut roots = crate::ir::emitted_body_roots(ir);
    roots.extend(super::enums::emitted_use_roots(ir));
    let mut calls = Vec::new();
    for root in roots {
        for expression in crate::ir::value_namespace_expressions(ir, root) {
            if !seen.insert(expression) {
                continue;
            }
            let IrExpr::Call { callee, .. } = ir.expr(expression) else {
                continue;
            };
            let Callee::External {
                target,
                substitutions,
                ret,
                ..
            } = &**callee
            else {
                continue;
            };
            let [substitution] = substitutions.as_slice() else {
                continue;
            };
            if !provider
                .external_callable(*target)
                .is_some_and(|realization| {
                    realization.declaration_owner.is_some_and(|owner| {
                        super::DependencyCallableSignature {
                            owner,
                            name: &realization.callable.name,
                            kind: realization.kind,
                            parameters: &realization.callable.params,
                            result: realization.callable.ret,
                            declaration: realization.declaration_signature.as_ref(),
                        }
                        .is_cvariable_type_of()
                    })
                })
            {
                continue;
            }
            let argument = substitution.value;
            // A reified parameter of an inline template waits for its call site.
            if argument.non_null().is_ty_param() {
                continue;
            }
            calls.push(TypeOfCall {
                expression,
                ret: *ret,
                argument,
            });
        }
    }
    calls
}

const STRUCT_TYPE: &str = "kotlinx/cinterop/CStructVar$Type";

/// What reading `typeOf<T>()` yields: the companion object of a class whose body the library
/// declares, or the value its provider's `@CStruct.VarType` describes for an interop struct, whose
/// generated companion has no body. Kotlin/Native builds that companion at link time as
/// `CStructVar.Type(size, align)`; this is the same construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TypeValue {
    Companion(TypeName),
    StructType { size: i64, align: i32 },
}

/// A declaration a bound `typeOf` makes a dependency root of its unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoundRoot {
    /// A companion object the call reads.
    Object(TypeName),
    /// The class whose primary constructor the call invokes.
    Constructor(TypeName),
}

fn type_value(
    classifiers: &dyn BackendClassifierSource,
    argument: crate::types::Ty,
) -> Result<TypeValue, String> {
    let class = argument.non_null();
    let Some(companion) = class
        .obj_internal()
        .and_then(|name| classifiers.classifier(name))
        .and_then(|fact| {
            fact.companion
                .as_ref()
                .map(|(_field, companion)| *companion)
        })
    else {
        return Err(format!(
            "`typeOf<{}>()` has no companion object to read as its `CVariable.Type`",
            class
                .obj_internal()
                .map_or_else(String::new, |name| name.render())
        ));
    };
    let var_type = crate::types::type_name("kotlinx/cinterop/internal/CStruct$VarType");
    let annotations = classifiers
        .classifier(companion)
        .map(|fact| fact.annotations.clone())
        .unwrap_or_default();
    let mut described = annotations
        .iter()
        .filter(|annotation| annotation.annotation == var_type);
    let Some(annotation) = described.next() else {
        return Ok(TypeValue::Companion(companion));
    };
    match (described.next(), annotation.arguments.as_slice()) {
        (
            None,
            [(size, crate::types::AnnotationValue::Long(size_value)), (align, crate::types::AnnotationValue::Int(align_value))],
        ) if size == "size" && align == "align" => Ok(TypeValue::StructType {
            size: *size_value,
            align: *align_value,
        }),
        _ => Err(format!(
            "the `@CStruct.VarType` of `{}` does not carry exactly a size and an alignment",
            companion.render()
        )),
    }
}

/// The declarations the bound `typeOf` calls of `ir` need as roots of their unit.
pub fn bound_roots(
    ir: &IrFile,
    provider: &dyn SemanticPlatform,
    classifiers: &dyn BackendClassifierSource,
) -> Vec<BoundRoot> {
    let mut roots = Vec::new();
    for call in type_of_calls(ir, provider) {
        let root = match type_value(classifiers, call.argument) {
            Ok(TypeValue::Companion(companion)) => BoundRoot::Object(companion),
            Ok(TypeValue::StructType { .. }) => {
                BoundRoot::Constructor(crate::types::type_name(STRUCT_TYPE))
            }
            Err(_) => continue,
        };
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

/// Replace each call of `typeOf` whose type argument is a class with a companion object by what
/// it reads. A class without a companion is a diagnostic: the stdlib body only throws.
pub fn realize(
    ir: &mut IrFile,
    provider: &dyn SemanticPlatform,
    classifiers: &dyn BackendClassifierSource,
) -> Result<(), String> {
    for call in type_of_calls(ir, provider) {
        match type_value(classifiers, call.argument)? {
            TypeValue::Companion(companion) => {
                ir.exprs[call.expression as usize] = IrExpr::SingletonValue {
                    classifier: companion,
                };
            }
            TypeValue::StructType { size, align } => {
                let class = crate::types::type_name(STRUCT_TYPE);
                let constructor = provider
                    .klib_body_class_contract(class)
                    .and_then(|contract| contract.primary_constructor_dependency())
                    .and_then(|identity| provider.external_callable_by_dependency(&identity))
                    .map(|(target, _realization)| target)
                    .ok_or_else(|| {
                        "the library declares no `CStructVar.Type` to build an interop struct's type"
                            .to_owned()
                    })?;
                let size = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Long(size)));
                ir.set_logical_type(size, crate::types::Ty::Long);
                let align = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(align)));
                ir.set_logical_type(align, crate::types::Ty::Int);
                let parameters = vec![crate::types::Ty::Long, crate::types::Ty::Int];
                ir.exprs[call.expression as usize] = IrExpr::New {
                    internal: class,
                    args: vec![size, align],
                    ctor_params: Some(parameters.clone()),
                    declared_params: Some(parameters.into_boxed_slice()),
                    ctor_desc: None,
                    external_target: Some(constructor),
                    defaults: Box::new([]),
                    default_prefix_count: 0,
                };
            }
        }
        ir.set_logical_type(call.expression, call.ret);
    }
    Ok(())
}
