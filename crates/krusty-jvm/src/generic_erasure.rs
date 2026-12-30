//! JVM erasure of common-IR function type parameters.
//!
//! Checked FIR and common IR retain a type parameter as its semantic identity plus the declaration's
//! complete intersection of upper bounds. A JVM method descriptor instead needs one physical bound:
//! the concrete class bound when present, otherwise the first interface bound, otherwise `Object`.
//! A method type parameter may be bounded by a type parameter of an enclosing declaration. Common
//! IR records the exact non-local declarations its bounds reference; the backend does not
//! reconstruct an owner from a JVM name. Keeping the conversion here prevents common lowering from
//! committing a backend representation.

use super::default_parameter_representation::primitive_wrapper;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{
    primary_bound, EqualityMode, ExprId, IrBinOp, IrExpr, IrFile, IrTypeOp, IrTypeParameter,
};
use krusty::types::{wk, Ty, TyKind};

pub(super) fn declared_primary_bound(parameter: &IrTypeParameter) -> Option<Ty> {
    primary_bound(&parameter.bounds).map(|index| parameter.bounds[index].0)
}

fn parameter_named<'a>(
    name: &str,
    parameters: &'a [IrTypeParameter],
    referenced: &'a [IrTypeParameter],
) -> Option<&'a IrTypeParameter> {
    parameters
        .iter()
        .chain(referenced)
        .find(|parameter| parameter.semantic_name == name)
}

fn resolve_primary_bound(
    name: &str,
    parameters: &[IrTypeParameter],
    referenced: &[IrTypeParameter],
    resolved: &mut HashMap<String, Ty>,
    visiting: &mut HashSet<String>,
) -> Ty {
    if let Some(bound) = resolved.get(name) {
        return *bound;
    }
    if !visiting.insert(name.to_owned()) {
        return Ty::obj_name(wk::any());
    }
    let bound = parameter_named(name, parameters, referenced)
        .and_then(declared_primary_bound)
        .map(|bound| {
            let concrete = bound.non_null();
            match concrete.kind() {
                TyKind::TyParam(other, _) => resolve_primary_bound(
                    other.as_str(),
                    parameters,
                    referenced,
                    resolved,
                    visiting,
                ),
                _ => krusty::types::stored_value_ty(concrete.erased_recv()),
            }
        })
        .unwrap_or_else(|| Ty::obj_name(wk::any()));
    visiting.remove(name);
    resolved.insert(name.to_owned(), bound);
    bound
}

/// A type-parameter occurrence erases to its primary bound. kotlinc's type mapper keeps the
/// occurrence's nullability on that bound (`T : Int?` maps as `Int?`, so `Integer`, not `int`; and
/// `T : IC?` maps as the nullable value class), and a bare `T` is nullable when a bound along its
/// chain is. A reference bound erases to the same class either way. A non-null occurrence bounded
/// by a JVM primitive stays the type parameter: its descriptor is already the primitive, and its
/// `$default` stub takes the JDK wrapper instead. An unsigned or other value-class bound is not a
/// JVM primitive and erases like any other bound.
fn physical_type(ty: Ty, erasures: &HashMap<String, Ty>) -> Ty {
    match ty.kind() {
        TyKind::TyParam(name, _) => match erasures.get(name.as_str()).copied() {
            Some(_) if primitive_bound(ty) => ty,
            Some(erasure) if ty.upper_bound_admits_null() => Ty::nullable(erasure),
            Some(erasure) => erasure,
            None => ty,
        },
        TyKind::Nullable(inner) if inner.is_ty_param() => {
            Ty::nullable(physical_type(inner, erasures))
        }
        TyKind::PlatformNullable(inner) if inner.is_ty_param() => {
            Ty::platform_nullable(physical_type(inner, erasures))
        }
        _ => ty,
    }
}

/// Whether `ty` is a non-null type-parameter occurrence whose bound is itself a JVM primitive.
fn primitive_bound(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::TyParam(_, bound) if primitive_wrapper(bound).is_some())
}

/// JVM primary erasure for each declaration-owned type parameter. Reified-operation realization
/// consumes the same map before descriptors erase their occurrences, so marker placeholders and
/// method signatures cannot disagree about an intersection's physical class bound.
/// Erase `parameters` with the same primary class bound `lower_function_type_parameters` writes
/// onto a same-file function. A copied signature — a same-module call — uses this so its physical
/// parameter vector is that function's vector.
pub(super) fn erased_parameters(parameters: &[Ty], type_parameters: &[IrTypeParameter]) -> Vec<Ty> {
    erase_with(parameters, &parameter_erasures(type_parameters))
}

/// Same erasure as [`erased_parameters`] for a referenced module callable, which copies the
/// semantic name and bounds without the declaration's variance or reified flag.
pub(super) fn erased_callable_parameters(
    parameters: &[Ty],
    type_parameters: &[krusty::ir::IrCallableTypeParameter],
) -> Vec<Ty> {
    let type_parameters = type_parameters
        .iter()
        .map(|parameter| IrTypeParameter {
            name: parameter.semantic_name.clone(),
            semantic_name: parameter.semantic_name.clone(),
            erased_upper_bound: krusty::ir::erased_upper_bound(&parameter.bounds),
            bounds: parameter.bounds.to_vec(),
            variance: krusty::types::TypeVariance::Invariant,
            reified: false,
            captured_from_enclosing: false,
        })
        .collect::<Vec<_>>();
    erased_parameters(parameters, &type_parameters)
}

fn erase_with(parameters: &[Ty], erasures: &HashMap<String, Ty>) -> Vec<Ty> {
    parameters
        .iter()
        .copied()
        .map(|parameter| physical_type(parameter, erasures))
        .collect()
}

pub(super) fn parameter_erasures(parameters: &[IrTypeParameter]) -> HashMap<String, Ty> {
    parameter_erasures_with(parameters, &[])
}

/// Erase `parameters` the way [`parameter_erasures`] does, also consulting the exact non-local
/// declarations common lowering recorded from their bounds.
pub(super) fn parameter_erasures_with(
    parameters: &[IrTypeParameter],
    referenced: &[IrTypeParameter],
) -> HashMap<String, Ty> {
    let mut erasures = HashMap::default();
    for parameter in parameters {
        resolve_primary_bound(
            &parameter.semantic_name,
            parameters,
            referenced,
            &mut erasures,
            &mut HashSet::default(),
        );
    }
    erasures
}

/// `types` as `function`'s own descriptor erases them: each of its type parameters becomes its
/// primary bound.
pub(super) fn erased_for_function(ir: &IrFile, function: u32, types: &[Ty]) -> Vec<Ty> {
    let Some(signature) = ir.signatures.get(&function) else {
        return types.to_vec();
    };
    let erasures =
        parameter_erasures_with(&signature.type_params, &bound_type_parameters(ir, function));
    erase_with(types, &erasures)
}

/// Exact non-local type-parameter declarations referenced by `function`'s own bounds.
pub(super) fn bound_type_parameters(ir: &IrFile, function: u32) -> Vec<IrTypeParameter> {
    ir.callable_bound_type_parameters
        .get(&function)
        .cloned()
        .unwrap_or_default()
}

/// Spell `T & Any` again where `T` is bounded by a nullable value that JVM represents differently
/// from its non-null form: the occurrence keeps the representation of `T`.
pub(super) fn restore_definitely_non_null(ir: &mut IrFile) {
    let declared: HashMap<String, Ty> = ir
        .signatures
        .values()
        .chain(ir.class_signatures().map(|(_, signature)| signature))
        .flat_map(|signature| &signature.type_params)
        .filter_map(|parameter| {
            let bound = declared_primary_bound(parameter)?;
            (bound.upper_bound_admits_null() && primitive_wrapper(bound.non_null()).is_some())
                .then(|| (parameter.semantic_name.clone(), bound))
        })
        .collect();
    if !declared.is_empty() {
        ir.restore_definitely_non_null(&declared);
        compare_boxes(ir, &declared);
    }
}

/// Equality reads a restored `T & Any` operand as the box it is held in, as kotlinc does: the
/// scalar coercions checking put around it belong to arithmetic and ordering only, and with a box
/// on either side the comparison is `equals`, not IEEE 754.
fn compare_boxes(ir: &mut IrFile, declared: &HashMap<String, Ty>) {
    for index in 0..ir.exprs.len() {
        let (lhs, rhs) = match &ir.exprs[index] {
            IrExpr::Equality { lhs, rhs, .. } => (*lhs, *rhs),
            IrExpr::PrimitiveBinOp {
                op: IrBinOp::Eq | IrBinOp::Ne,
                lhs,
                rhs,
                ..
            } => (*lhs, *rhs),
            _ => continue,
        };
        let Some((boxed_lhs, boxed_rhs)) = boxed_operands(ir, declared, lhs, rhs) else {
            continue;
        };
        match &mut ir.exprs[index] {
            IrExpr::Equality { lhs, rhs, mode, .. } => {
                (*lhs, *rhs) = (boxed_lhs, boxed_rhs);
                *mode = EqualityMode::Structural;
            }
            IrExpr::PrimitiveBinOp { lhs, rhs, .. } => (*lhs, *rhs) = (boxed_lhs, boxed_rhs),
            _ => unreachable!("only equality operations reach this rewrite"),
        }
    }
}

/// A restored `T & Any` value found under the coercions that read it as its scalar.
struct BoxedOperand {
    value: ExprId,
    /// The scalar the declared bound names.
    scalar: Ty,
    /// The scalar the comparison then widened both operands to (`Byte` compares as `Int`).
    widened: Option<Ty>,
}

fn coercion(ir: &IrFile, expression: ExprId) -> Option<(ExprId, Ty)> {
    match &ir.exprs[expression as usize] {
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } => Some((*arg, *type_operand)),
        _ => None,
    }
}

fn boxed_operand(
    ir: &IrFile,
    declared: &HashMap<String, Ty>,
    operand: ExprId,
) -> Option<BoxedOperand> {
    let (mut value, outer) = coercion(ir, operand)?;
    let mut inner = outer;
    if let Some((arg, target)) = coercion(ir, value) {
        (value, inner) = (arg, target);
    }
    let TyKind::DefinitelyNotNull(parameter) = ir.logical_type(value)?.kind() else {
        return None;
    };
    let TyKind::TyParam(name, _) = parameter.kind() else {
        return None;
    };
    let scalar = declared.get(name.as_str())?.non_null();
    (inner == scalar).then_some(BoxedOperand {
        value,
        scalar,
        widened: (outer != scalar).then_some(outer),
    })
}

/// The operands of an equality with each restored `T & Any` read as its box, or `None` when
/// neither is one. A widening the comparison applied to both sides comes off both.
fn boxed_operands(
    ir: &IrFile,
    declared: &HashMap<String, Ty>,
    lhs: ExprId,
    rhs: ExprId,
) -> Option<(ExprId, ExprId)> {
    let left = boxed_operand(ir, declared, lhs);
    let right = boxed_operand(ir, declared, rhs);
    let unwidened = |other: ExprId, boxed: &BoxedOperand| {
        let Some(widened) = boxed.widened else {
            return Some(other);
        };
        let (value, target) = coercion(ir, other)?;
        (target == widened && ir.logical_type(value) == Some(boxed.scalar)).then_some(value)
    };
    match (left, right) {
        (Some(left), Some(right)) => Some((left.value, right.value)),
        (Some(left), None) => Some((left.value, unwidened(rhs, &left)?)),
        (None, Some(right)) => Some((unwidened(lhs, &right)?, right.value)),
        (None, None) => None,
    }
}

pub(super) fn lower_function_type_parameters(ir: &mut IrFile) {
    let signatures = ir
        .signatures
        .iter()
        .map(|(&function, signature)| (function, signature.type_params.clone()))
        .collect::<Vec<_>>();
    let signatures = signatures
        .into_iter()
        .map(|(function, parameters)| {
            let referenced = bound_type_parameters(ir, function);
            (function, parameters, referenced)
        })
        .collect::<Vec<_>>();
    for (function, parameters, referenced) in signatures {
        if parameters.is_empty() {
            continue;
        }
        let erasures = parameter_erasures_with(&parameters, &referenced);
        let Some(function) = ir.functions.get_mut(function as usize) else {
            continue;
        };
        for parameter in &mut function.params {
            *parameter = physical_type(*parameter, &erasures);
        }
        function.ret = physical_type(function.ret, &erasures);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::types::TypeVariance;

    fn parameter(source_name: &str, semantic_name: &str, bound: Ty) -> IrTypeParameter {
        IrTypeParameter {
            name: source_name.to_owned(),
            semantic_name: semantic_name.to_owned(),
            erased_upper_bound: krusty::ir::erased_upper_bound(&[(bound, false)]),
            bounds: vec![(bound, false)],
            variance: TypeVariance::Invariant,
            reified: false,
            captured_from_enclosing: false,
        }
    }

    #[test]
    fn a_method_parameter_erases_through_an_enclosing_class_parameter() {
        let class_parameter = parameter("S", "classifier#S", Ty::obj("sample/Entity"));
        let method_parameter = parameter(
            "T",
            "callable#T",
            Ty::ty_param("classifier#S", Ty::obj("sample/Entity")),
        );

        let erasures = parameter_erasures_with(&[method_parameter], &[class_parameter]);

        assert_eq!(
            erasures.get("callable#T").copied(),
            Some(Ty::obj("sample/Entity"))
        );
    }

    #[test]
    fn a_method_parameter_shadows_an_enclosing_parameter_with_the_same_source_spelling() {
        let class_parameter = parameter("T", "classifier#T", Ty::obj("sample/Entity"));
        let method_parameter = parameter("T", "callable#T", Ty::obj("sample/Text"));

        let erasures = parameter_erasures_with(&[method_parameter], &[class_parameter]);

        assert_eq!(
            erasures.get("callable#T").copied(),
            Some(Ty::obj("sample/Text"))
        );
    }

    #[test]
    fn a_unit_bounded_method_parameter_erases_to_unit_object() {
        let method_parameter = parameter("T", "callable#T", Ty::Unit);
        let erasures = parameter_erasures(&[method_parameter]);
        let unit_param = Ty::ty_param("callable#T", Ty::Unit);
        let expected = Ty::obj("kotlin/Unit");

        assert_eq!(erasures.get("callable#T").copied(), Some(expected));
        assert_eq!(physical_type(unit_param, &erasures), expected);
    }
}
