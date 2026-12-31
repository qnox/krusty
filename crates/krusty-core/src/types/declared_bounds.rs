//! What a type parameter's declared bounds say about a value of it: its nullability, and the
//! builtin scalar it is read as.

use super::{Ty, TyKind};
use crate::fx_hash::HashSet;

impl Ty {
    /// Whether a value of this occurrence can be `null` at run time, as kotlinc's IR reads it
    /// (`IrType.isNullable`). `parameter` names the type parameter the occurrence stands for, and
    /// `declared` answers a parameter's declared bounds in declaration order.
    ///
    /// The occurrence itself decides first. A type parameter is then nullable when any declared
    /// bound is, in any order (`where T : Marker, T : Any?`), read through the parameters those
    /// bounds name, unless the occurrence tightened it: a definitely-non-null `T & Any` is a
    /// non-null occurrence of a parameter whose first bound admits `null`.
    pub fn declared_occurrence_admits_null(
        self,
        parameter: Option<&str>,
        declared: &dyn Fn(&str) -> Vec<Ty>,
    ) -> bool {
        self.occurrence_admits_null(parameter, declared, &mut HashSet::default())
    }

    fn occurrence_admits_null(
        self,
        parameter: Option<&str>,
        declared: &dyn Fn(&str) -> Vec<Ty>,
        seen: &mut HashSet<String>,
    ) -> bool {
        if self.upper_bound_admits_null() {
            return true;
        }
        let Some(parameter) = parameter.filter(|name| seen.insert((*name).to_string())) else {
            return false;
        };
        let bounds = declared(parameter);
        if bounds
            .first()
            .is_none_or(|first| first.upper_bound_admits_null())
        {
            return false;
        }
        bounds.into_iter().any(|bound| {
            let parameter = match bound.kind() {
                TyKind::TyParam(name, _) => Some(name.as_str()),
                _ => None,
            };
            bound.occurrence_admits_null(parameter, declared, seen)
        })
    }
}

impl Ty {
    /// The builtin scalar a type parameter's bounds lead to (`T : Int`, or `U : T`), which is how
    /// an operator reads a value of that parameter. Every other type is itself.
    pub fn through_scalar_bound(self) -> Ty {
        if self.ty_param_bound().is_none() {
            return self;
        }
        let bound = self.range_operand_bound().canonical_semantic();
        if bound.is_builtin_scalar() {
            bound
        } else {
            self
        }
    }

    /// [`Self::through_scalar_bound`] of a value that may be `null` as well: `T?` is read as the
    /// nullable scalar.
    pub fn through_nullable_scalar_bound(self) -> Ty {
        match self.kind() {
            TyKind::Nullable(value) if value.through_scalar_bound() != value => {
                Ty::nullable(value.through_scalar_bound())
            }
            _ => self.through_scalar_bound(),
        }
    }

    /// Whether this is a type parameter bounded by an unsigned type. Its values travel as the
    /// unsigned carrier but are compared and appended as the unsigned values they are.
    pub fn is_unsigned_bounded_type_parameter(self) -> bool {
        self.ty_param_bound().is_some() && self.through_scalar_bound().is_unsigned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admits(occurrence: Ty, bounds: &[Ty]) -> bool {
        occurrence.declared_occurrence_admits_null(Some("T"), &|_| bounds.to_vec())
    }

    #[test]
    fn a_parameter_is_nullable_at_run_time_when_any_declared_bound_is_in_either_order() {
        let nullable_any = Ty::nullable(Ty::obj("kotlin/Any"));
        let marker = Ty::obj("test/Marker");

        assert!(admits(nullable_any, &[nullable_any]));
        assert!(admits(marker, &[marker, nullable_any]));
        assert!(!admits(marker, &[marker]));
        // `T & Any`: the first declared bound admits null and the occurrence does not.
        assert!(!admits(marker, &[nullable_any, marker]));
    }
}
