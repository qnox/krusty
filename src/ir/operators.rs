//! The operators of the primitive binary and type-operator expression nodes.

use crate::libraries::ZeroDivisorCheck;

/// Built-in binary operators carried by `IrExpr::PrimitiveBinOp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrBinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    /// Referential identity (`===`/`!==`): a JVM `if_acmp*` on two reference operands, never the
    /// structural `Intrinsics.areEqual` that `==`/`!=` (`Eq`/`Ne`) uses for references.
    RefEq,
    RefNe,
    And,
    Or,
    /// Bitwise/shift on `Int`/`Long` (Kotlin's `and`/`or`/`xor`/`shl`/`shr`/`ushr` infix functions).
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Ushr,
}

impl super::IrExpr {
    /// A primitive binary operation of `op` on `lhs` and `rhs`. Every producer builds it here, so
    /// a fact the operation gains later is added at this one place.
    pub fn primitive_bin_op(op: IrBinOp, lhs: super::ExprId, rhs: super::ExprId) -> Self {
        Self::primitive_bin_op_with_check(op, lhs, rhs, None, false)
    }

    pub(super) fn primitive_bin_op_with_check(
        op: IrBinOp,
        lhs: super::ExprId,
        rhs: super::ExprId,
        zero_divisor: Option<ZeroDivisorCheck>,
        source_operator: bool,
    ) -> Self {
        Self::PrimitiveBinOp {
            op,
            lhs,
            rhs,
            zero_divisor,
            source_operator,
        }
    }

    /// This primitive binary operation with its operands replaced, every other part of its payload
    /// kept. A pass that rebuilds the operation over rewritten operands copies it through here, so
    /// a fact the operation records survives the rewrite.
    pub fn with_operands(mut self, new_lhs: super::ExprId, new_rhs: super::ExprId) -> Self {
        if let Self::PrimitiveBinOp { lhs, rhs, .. } = &mut self {
            *lhs = new_lhs;
            *rhs = new_rhs;
        }
        self
    }
}

impl IrBinOp {
    /// The binary operation an exact builtin operator member realizes (`Int.plus`, `Long.and`,
    /// `Int.shl`): the operation its source operator form lowers to. Every backend realizes the
    /// provider-authenticated member through this one mapping.
    pub fn of_primitive_operator(intrinsic: crate::libraries::CompilerIntrinsic) -> Option<Self> {
        use crate::libraries::CompilerIntrinsic;
        Some(match intrinsic {
            CompilerIntrinsic::PrimitiveBinary(operation, _) => Self::from_arithmetic(operation),
            CompilerIntrinsic::PrimitiveBitAnd => IrBinOp::BitAnd,
            CompilerIntrinsic::PrimitiveBitOr => IrBinOp::BitOr,
            CompilerIntrinsic::PrimitiveBitXor => IrBinOp::BitXor,
            CompilerIntrinsic::PrimitiveShiftLeft => IrBinOp::Shl,
            CompilerIntrinsic::PrimitiveShiftRight => IrBinOp::Shr,
            CompilerIntrinsic::PrimitiveUnsignedShiftRight => IrBinOp::Ushr,
            _ => return None,
        })
    }

    pub(super) fn primitive_arithmetic(self) -> Option<crate::libraries::PrimitiveBinaryIntrinsic> {
        use crate::libraries::PrimitiveBinaryIntrinsic::*;
        Some(match self {
            Self::Add => Add,
            Self::Sub => Subtract,
            Self::Mul => Multiply,
            Self::Div => Divide,
            Self::Rem => Remainder,
            _ => return None,
        })
    }

    fn from_arithmetic(operation: crate::libraries::PrimitiveBinaryIntrinsic) -> Self {
        use crate::libraries::PrimitiveBinaryIntrinsic::*;
        match operation {
            Add => Self::Add,
            Subtract => Self::Sub,
            Multiply => Self::Mul,
            Divide => Self::Div,
            Remainder => Self::Rem,
        }
    }

    /// Whether the operator answers a `Boolean` whatever its operands: a comparison, an identity
    /// test, or a logical connective.
    pub fn yields_boolean(self) -> bool {
        matches!(
            self,
            IrBinOp::Lt
                | IrBinOp::Le
                | IrBinOp::Gt
                | IrBinOp::Ge
                | IrBinOp::Eq
                | IrBinOp::Ne
                | IrBinOp::RefEq
                | IrBinOp::RefNe
                | IrBinOp::And
                | IrBinOp::Or
        )
    }
}

/// The `IrTypeOperatorCall` operators (Kotlin IR's `IrTypeOperator`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrTypeOp {
    InstanceOf,    // `is T`
    NotInstanceOf, // `!is T`
    Cast,          // `as T?` (or `as <primitive>`): a plain `checkcast` — `null` passes
    /// `as T` to a non-null reference type: null-check (`Intrinsics.checkNotNull`) then `checkcast`,
    /// so casting `null` throws — matching kotlinc.
    CastNonNull,
    SafeCast, // `as? T`
    /// Representation coercion the backend inserts (e.g. JVM box/unbox) — explicit in the IR so it
    /// is visible and testable, not hidden in codegen.
    ImplicitCoercion,
}

impl IrTypeOp {
    /// The type operation for a smart cast to `target`.
    ///
    /// Reference targets take `Cast` so backends can emit a narrowing check or elide it when
    /// `same_erased_upper_bound` holds; `Nothing?` records only that the value is null and keeps
    /// its own representation without a cast. Primitive and value targets take `ImplicitCoercion`.
    pub fn smart_cast(target: crate::types::Ty) -> Self {
        if target.is_reference() && target.non_null() != crate::types::Ty::Nothing {
            Self::Cast
        } else {
            Self::ImplicitCoercion
        }
    }
}

impl super::IrExpr {
    /// A type operation of `op` on `arg` against `type_operand`. Every producer builds it here, so
    /// a fact the operation gains later is added at this one place.
    pub fn type_op(op: IrTypeOp, arg: super::ExprId, type_operand: crate::types::Ty) -> Self {
        Self::TypeOp {
            op,
            arg,
            type_operand,
            erased: None,
            klib_operand_coercion: false,
            same_erased_upper_bound: false,
            upcast: false,
            flow_proven: false,
            leaves_number_read: false,
            narrowed_operand: None,
            parameter_names: None,
            klib: super::IrKlibChecks::default(),
        }
    }

    /// This cast recording the parameter names its target's function types were written with.
    pub fn with_parameter_names(mut self, names: Option<Box<super::CastParameterNames>>) -> Self {
        if let Self::TypeOp {
            parameter_names, ..
        } = &mut self
        {
            *parameter_names = names;
        }
        self
    }

    /// This written cast recording the type flow narrowed its operand read to.
    pub fn with_narrowed_operand(mut self, narrowed: Option<crate::types::Ty>) -> Self {
        if let Self::TypeOp {
            narrowed_operand, ..
        } = &mut self
        {
            *narrowed_operand = narrowed;
        }
        self
    }

    /// The implicit coercion of `value`, of checked type `actual`, to `target`. Reading a value
    /// of a scalar-bounded type parameter at its bound is an upcast: it converts nothing.
    pub fn implicit_coercion(
        value: super::ExprId,
        actual: Option<crate::types::Ty>,
        target: crate::types::Ty,
    ) -> Self {
        let upcast = actual.is_some_and(|ty| ty != target && ty.through_scalar_bound() == target);
        Self::type_op(IrTypeOp::ImplicitCoercion, value, target).with_upcast(upcast)
    }

    /// This coercion, or written cast, recording that its operand type (a cast's class, nullability
    /// aside) is already a subtype of its target.
    pub fn with_upcast(mut self, is_upcast: bool) -> Self {
        if let Self::TypeOp { upcast, .. } = &mut self {
            *upcast = is_upcast;
        }
        self
    }

    /// This cast recording that the type flow proved it: see [`IrExpr::TypeOp::flow_proven`].
    pub fn with_flow_proven(mut self, proven: bool) -> Self {
        if let Self::TypeOp { flow_proven, .. } = &mut self {
            *flow_proven = proven;
        }
        self
    }

    /// This declaration-result coercion recording that no `Number` read applies to its value.
    pub fn with_leaves_number_read(mut self, leaves: bool) -> Self {
        if let Self::TypeOp {
            leaves_number_read, ..
        } = &mut self
        {
            *leaves_number_read = leaves;
        }
        self
    }

    /// This cast recording that its operand type and target erase to one classifier.
    pub fn with_same_erased_upper_bound(mut self, same: bool) -> Self {
        if let Self::TypeOp {
            same_erased_upper_bound,
            ..
        } = &mut self
        {
            *same_erased_upper_bound = same;
        }
        self
    }

    /// This type operation recording the erasure a cast to a type parameter checks.
    pub fn with_erased(mut self, erasure: Option<crate::types::Ty>) -> Self {
        if let Self::TypeOp { erased, .. } = &mut self {
            *erased = erasure;
        }
        self
    }

    /// This expression with its operand replaced by `new_arg`, every other part of the payload
    /// kept. A pass that moves a type operation over a different operand copies it through here,
    /// so a fact the operation records survives the rewrite.
    pub fn with_arg(mut self, new_arg: super::ExprId) -> Self {
        if let Self::TypeOp { arg, .. } = &mut self {
            *arg = new_arg;
        }
        self
    }
}

impl IrTypeOp {
    /// The operator of a checked `as` cast to `target`. A cast to a type parameter follows the
    /// parameter's upper-bound nullability. Kotlin's implicit bound is `Any?`, so `value as E` in
    /// an unconstrained generic body must let `null` reach an instantiation such as `E = String?`;
    /// only `<E : Any>` or `E & Any` requires the runtime null check. The checked target already
    /// carries that distinction.
    pub fn cast_to(target: crate::types::Ty) -> IrTypeOp {
        if target.is_nullable() || (target.is_ty_param() && target.upper_bound_admits_null()) {
            IrTypeOp::Cast
        } else {
            IrTypeOp::CastNonNull
        }
    }
}

#[cfg(test)]
mod cast_operator_tests {
    use super::IrTypeOp;
    use crate::ir::IrExpr;
    use crate::types::Ty;

    #[test]
    fn a_cast_admits_null_exactly_where_the_target_does() {
        let any = Ty::obj("kotlin/Any");
        let cases = [
            (Ty::String, IrTypeOp::CastNonNull),
            (Ty::nullable(Ty::String), IrTypeOp::Cast),
            // The implicit bound `Any?` lets `null` reach `E = String?`.
            (Ty::ty_param("E", Ty::nullable(any)), IrTypeOp::Cast),
            (Ty::ty_param("E", any), IrTypeOp::CastNonNull),
        ];
        for (target, expected) in cases {
            assert_eq!(IrTypeOp::cast_to(target), expected, "{target:?}");
        }
    }

    #[test]
    fn with_arg_replaces_only_the_operand() {
        let original = IrExpr::type_op(IrTypeOp::Cast, 1, Ty::ty_param("T", Ty::obj("kotlin/Any")))
            .with_erased(Some(Ty::obj("kotlin/String")));
        let IrExpr::TypeOp {
            op,
            arg,
            type_operand,
            erased,
            ..
        } = original.with_arg(7)
        else {
            panic!("a type operation stays a type operation");
        };
        assert_eq!((op, arg), (IrTypeOp::Cast, 7));
        assert!(type_operand.is_ty_param());
        assert_eq!(erased, Some(Ty::obj("kotlin/String")));
    }

    #[test]
    fn rewriting_preserves_the_checked_divisor() {
        use super::{IrBinOp, ZeroDivisorCheck};
        use crate::libraries::{PrimitiveBinaryIntrinsic, RuntimeExceptionKind};

        let check = ZeroDivisorCheck::for_primitive(PrimitiveBinaryIntrinsic::Divide, Ty::Int)
            .expect("integral division checks its divisor");
        let expression = IrExpr::primitive_bin_op_with_check(IrBinOp::Div, 1, 2, Some(check), true)
            .with_operands(7, 8);
        let IrExpr::PrimitiveBinOp {
            op,
            lhs,
            rhs,
            zero_divisor,
            source_operator,
        } = expression
        else {
            panic!("a rewritten division stays a binary operation");
        };
        assert_eq!(
            (op, lhs, rhs, zero_divisor, source_operator),
            (IrBinOp::Div, 7, 8, Some(check), true)
        );
        assert_eq!(check.exception(), RuntimeExceptionKind::Arithmetic);
        assert_eq!(
            ZeroDivisorCheck::for_primitive(PrimitiveBinaryIntrinsic::Divide, Ty::Double),
            None
        );
        assert_eq!(
            ZeroDivisorCheck::for_primitive(PrimitiveBinaryIntrinsic::Multiply, Ty::Long),
            None
        );
        assert_eq!(
            ZeroDivisorCheck::for_primitive(PrimitiveBinaryIntrinsic::Remainder, Ty::UInt),
            Some(check)
        );
    }

    #[test]
    fn with_operands_replaces_only_the_operands() {
        let IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } =
            IrExpr::primitive_bin_op(super::IrBinOp::Div, 1, 2).with_operands(7, 8)
        else {
            panic!("a binary operation stays a binary operation");
        };
        assert_eq!((op, lhs, rhs), (super::IrBinOp::Div, 7, 8));
    }
}
