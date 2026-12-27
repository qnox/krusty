//! The nullability of a type parameter read from all of its declared bounds.

use super::Ty;

impl Ty {
    /// Whether a type parameter declared with `bounds` is nullable at run time, as kotlinc's IR
    /// reads it (`IrType.isNullable`): when any bound is, in any order. `where T : Marker, T : Any?`
    /// and `where T : Any?, T : Marker` both leave a `T` value unchecked, so a generated member
    /// guards it. An empty list is the implicit `Any?`.
    pub fn any_declared_bound_admits_null(bounds: impl IntoIterator<Item = Ty>) -> bool {
        let mut bounds = bounds.into_iter().peekable();
        bounds.peek().is_none() || bounds.any(Ty::upper_bound_admits_null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_is_nullable_at_run_time_when_any_declared_bound_is_in_either_order() {
        let nullable_any = Ty::nullable(Ty::obj("kotlin/Any"));
        let marker = Ty::obj("test/Marker");

        assert!(Ty::any_declared_bound_admits_null([]));
        assert!(Ty::any_declared_bound_admits_null([nullable_any]));
        assert!(Ty::any_declared_bound_admits_null([marker, nullable_any]));
        assert!(Ty::any_declared_bound_admits_null([nullable_any, marker]));
        assert!(!Ty::any_declared_bound_admits_null([marker]));
    }
}
