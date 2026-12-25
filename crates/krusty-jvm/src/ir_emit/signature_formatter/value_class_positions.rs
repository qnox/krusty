//! A value-class type in a method `Signature` position, mapped as kotlinc's `AbstractTypeMapper`
//! maps it: through `computeExpandedTypeForInlineClass` to the type the method actually carries.
//!
//! The expansion substitutes the type's arguments into the declared underlying type (`G<String>`
//! over `Comparable<T>` signs `Comparable<String>`), except that an underlying type parameter, or an
//! array of one, becomes its upper bound (`Arr<Int>` over `Array<T : Int>` signs `[Integer`). It
//! continues through nested value classes. A nullable value class keeps its box when the expansion
//! is carried as an unboxed JVM scalar or is itself nullable, and otherwise makes the expansion
//! nullable.
//!
//! The wildcard mode follows `getOptimalModeForSignaturePart`: a value class without type arguments
//! is mapped in `TypeMappingMode.DEFAULT`, whose arguments write every declaration-site wildcard
//! (`ICmp` over `Comparable<Int>` signs `Comparable<-Integer>` even as a return), while a generic
//! one takes the position's mode over its expansion.

use super::{JvmSignatureFormatter, Wildcards};
use krusty::fx_hash::{HashMap, HashSet};
use krusty::types::{Ty, TyKind};

/// One classifier visited while expanding, so a cyclic chain stops as kotlinc's does.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Visited {
    Parameter(&'static str),
    Class(krusty::types::TypeName),
    Unsigned(Ty),
}

impl JvmSignatureFormatter<'_> {
    /// The expansion of a top-level value-class `ty` and the mode its signature element takes, or
    /// `None` when `ty` is not a value class the expansion changes.
    pub(super) fn value_class_position(
        &self,
        ty: Ty,
        wildcards: Wildcards,
    ) -> Option<(Ty, Wildcards)> {
        let semantic = ty.non_null();
        if !matches!(semantic.kind(), TyKind::Obj(..)) || self.underlying(semantic).is_none() {
            return None;
        }
        let expanded = self.expanded(ty, &mut HashSet::default())?;
        if expanded == ty {
            return None;
        }
        let mode = if semantic.type_args().is_empty() {
            Wildcards::Generic
        } else {
            wildcards
        };
        Some((expanded, mode))
    }

    /// Upgrade `Wildcards::Declared` to `Wildcards::DeclaredBoxedValueClass` when a top-level
    /// parameter or `var` field has a generic value-class type that stays boxed after expansion, so
    /// its invariant arguments unbox inner value classes like kotlinc's
    /// `getOptimalModeForSignaturePart`.
    pub(super) fn boxed_generic_value_class_mode(&self, ty: Ty, wildcards: Wildcards) -> Wildcards {
        if wildcards != Wildcards::Declared {
            return wildcards;
        }
        let semantic = ty.non_null();
        let TyKind::Obj(_, arguments) = semantic.kind() else {
            return wildcards;
        };
        if !arguments.is_empty()
            && self.underlying(semantic).is_some()
            && self.expanded(ty, &mut HashSet::default()) == Some(ty)
        {
            Wildcards::DeclaredBoxedValueClass
        } else {
            wildcards
        }
    }

    /// Expand a value-class argument appearing in an unboxed generic argument position while
    /// leaving type parameters (`TyParam`) unexpanded.
    pub(super) fn unboxed_value_class_argument(&self, ty: Ty) -> Option<Ty> {
        self.underlying(ty.non_null())?;
        self.expanded(ty, &mut HashSet::default())
    }

    /// `computeExpandedTypeInner`.
    fn expanded(&self, ty: Ty, visited: &mut HashSet<Visited>) -> Option<Ty> {
        let semantic = ty.non_null();
        let parameter = match semantic.kind() {
            TyKind::TyParam(name, bound) => Some((name, bound)),
            TyKind::DefinitelyNotNull(inner) => match inner.kind() {
                TyKind::TyParam(name, bound) => Some((name, bound.definitely_non_null())),
                _ => {
                    let expanded = self.expanded(inner.definitely_non_null(), visited)?;
                    return Some(if is_nullable_type(ty) {
                        Ty::nullable(expanded)
                    } else {
                        expanded
                    });
                }
            },
            _ => None,
        };
        if let Some((name, upper)) = parameter {
            if !visited.insert(Visited::Parameter(name.as_str())) {
                return None;
            }
            let expanded = self.expanded(upper, visited)?;
            let upper_is_scalar_or_value =
                is_unboxed_jvm_scalar(upper) || self.underlying(upper.non_null()).is_some();
            return Some(
                if is_unboxed_jvm_scalar(expanded)
                    && is_nullable_type(ty)
                    && upper_is_scalar_or_value
                {
                    Ty::nullable(upper)
                } else if is_nullable_type(expanded) || !ty.is_nullable() {
                    expanded
                } else {
                    Ty::nullable(expanded)
                },
            );
        }
        let Some(underlying) = self.underlying(semantic) else {
            return Some(ty);
        };
        let key = match semantic.kind() {
            TyKind::Obj(classifier, _) => Visited::Class(classifier),
            _ => Visited::Unsigned(semantic),
        };
        if !visited.insert(key) {
            return None;
        }
        let expanded = self.expanded(underlying, visited)?;
        Some(if !is_nullable_type(ty) {
            expanded
        } else if is_nullable_type(expanded) || is_unboxed_jvm_scalar(expanded) {
            ty
        } else {
            Ty::nullable(expanded)
        })
    }

    /// `getSubstitutedUnderlyingType` of a non-null value-class type: its declared underlying type
    /// with the type's arguments substituted. `None` when `ty` is no value class.
    fn underlying(&self, ty: Ty) -> Option<Ty> {
        if ty.is_unsigned() {
            return ty.scalar_value_repr();
        }
        let TyKind::Obj(classifier, arguments) = ty.kind() else {
            return None;
        };
        let (declared, parameters) = match self.current_class(classifier) {
            Some(class) => (
                class.fields.first().filter(|_| class.is_value)?.ty,
                self.ir
                    .class_signature_name(classifier)
                    .map(|signature| {
                        signature
                            .type_params
                            .iter()
                            .map(krusty::ir::IrTypeParameter::ty)
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            None => {
                self.ir.external_value_class_name(classifier)?;
                let Some(declaration) = self.ir.external_value_class_declaration(classifier) else {
                    self.run.set_emit_error(format!(
                        "internal: value class '{}' has no published declaration",
                        classifier.render()
                    ));
                    return None;
                };
                (declaration.underlying, declaration.type_parameters.to_vec())
            }
        };
        Some(substituted_underlying(
            declared,
            &parameters,
            arguments.as_slice(),
        ))
    }
}

/// `declared` with each of the declaration's `parameters` replaced by the matching argument (its
/// upper bound for a star), by the parameter's semantic identity. An underlying type parameter, or
/// an array of one, becomes its upper bound.
fn substituted_underlying(declared: Ty, parameters: &[Ty], arguments: &[Ty]) -> Ty {
    let bindings = parameters
        .iter()
        .zip(arguments)
        .map(|(parameter, argument)| {
            let TyKind::TyParam(identity, bound) = parameter.kind() else {
                panic!("a declared type parameter is a type-parameter type");
            };
            let argument = match argument.kind() {
                TyKind::StarProjection(_) => bound,
                _ => argument.projection_inner().unwrap_or(*argument),
            };
            (identity.to_string(), argument)
        })
        .collect::<HashMap<_, _>>();
    match type_parameter_or_array_thereof(declared) {
        Some(parameter) => substitute_upper_bound(declared, parameter.substitute_erased(&bindings)),
        None => declared.substitute_erased(&bindings),
    }
}

/// The upper bound of the type parameter `ty` is, or is an array (of arrays) of.
fn type_parameter_or_array_thereof(ty: Ty) -> Option<Ty> {
    {
        let array = ty.non_null();
        match array.kind() {
            TyKind::TyParam(_, bound) => Some(bound),
            TyKind::DefinitelyNotNull(inner) => {
                type_parameter_or_array_thereof(inner).map(Ty::definitely_non_null)
            }
            _ if array.is_reference_array() => {
                type_parameter_or_array_thereof(array.array_elem()?.projection_read_ty())
            }
            _ => None,
        }
    }
}

/// `substituteUpperBound`: the type parameter in `ty` replaced by `upper`, keeping each array and
/// `?` around it. An `in`-projected element can only be read as `Any?`.
fn substitute_upper_bound(ty: Ty, upper: Ty) -> Ty {
    let replaced = {
        let array = ty.non_null();
        match array.kind() {
            TyKind::TyParam(..) | TyKind::DefinitelyNotNull(_) => upper,
            _ => {
                let element = {
                    let element = array.array_elem().expect("an array of a type parameter");
                    match element.kind() {
                        TyKind::InProjection(_) => Ty::nullable(Ty::obj("kotlin/Any")),
                        _ => substitute_upper_bound(element.projection_read_ty(), upper),
                    }
                };
                Ty::obj_args_name(krusty::types::wk::array(), &[element])
            }
        }
    };
    if is_nullable_type(ty) {
        Ty::nullable(replaced)
    } else {
        replaced
    }
}

/// Whether `ty` is carried as an unboxed JVM scalar (`I`, `J`, `Z`…) when it is not null; kotlinc
/// asks `isPrimitiveType`. An unsigned type is a value class here, expanded through its own carrier.
fn is_unboxed_jvm_scalar(ty: Ty) -> bool {
    ty.is_jvm_scalar() && !ty.is_unsigned()
}

/// kotlinc's `isNullableType`: marked nullable, or a type parameter whose bound admits `null`.
fn is_nullable_type(ty: Ty) -> bool {
    ty.admits_null() || ty.upper_bound_admits_null()
}

#[cfg(test)]
mod tests {
    use super::substituted_underlying;
    use krusty::types::{declaration_type_parameter, Ty};

    /// Two declarations that both spell their parameter `T` own two identities. An application of
    /// one binds only its own parameter, never the other declaration's same-spelled one.
    #[test]
    fn same_spelled_parameters_of_different_declarations_never_cross() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let first = Ty::ty_param(declaration_type_parameter(0, 0, 10, 0, "T"), any);
        let second = Ty::ty_param(declaration_type_parameter(0, 0, 20, 0, "T"), any);
        let label = Ty::obj("fixture/Label");
        let sink = |argument: Ty| Ty::obj_args("fixture/Sink", &[argument]);
        assert_eq!(
            substituted_underlying(sink(first), &[first], &[label]),
            sink(label)
        );
        // The first declaration's `T` stays unbound and erases to its bound.
        assert_eq!(
            substituted_underlying(sink(first), &[second], &[label]),
            sink(Ty::obj("kotlin/Any"))
        );
    }
}
