//! Integer-constant provenance used by call applicability and contextual coercion.

use crate::ast::{BinOp, Expr, ExprId, File, UnOp};
use crate::integer_constant::{IntegerConstant, IntegerConstantOp};
use crate::libraries::{CompilerIntrinsic, LibConst, PrimitiveBinaryIntrinsic};
use crate::symbol_source::SymbolSource;
use crate::types::Ty;

use super::constant_evaluation::selected_scalar_operation;
use super::{
    checked_constant_expression, BuiltinUnaryOperation, CallArgKind, CheckedConstantExpression,
    SyntheticOperatorCall,
};
use crate::libraries::builtin_member_realization::ScalarMemberOperation;

impl super::Checker<'_> {
    pub(super) fn implicit_integer_coercion_applies(
        &self,
        argument: ExprId,
        expected: Ty,
        marked_parameter: bool,
    ) -> bool {
        self.implicit_integer_coercion_target(argument, expected, marked_parameter)
            .is_some()
    }

    /// The selected argument converts to the unsigned type the calling fragment sees. Probe
    /// applicability and commit the same carrier, including when a visible actual alias supplies it.
    pub(super) fn commit_implicit_integer_coercion(
        &mut self,
        argument: ExprId,
        expected: Ty,
        marked_parameter: bool,
    ) -> bool {
        let Some(target) =
            self.implicit_integer_coercion_target(argument, expected, marked_parameter)
        else {
            return false;
        };
        self.selected_numeric_conversions.insert(argument, target);
        true
    }

    fn implicit_integer_coercion_target(
        &self,
        argument: ExprId,
        expected: Ty,
        marked_parameter: bool,
    ) -> Option<Ty> {
        if !self
            .file
            .language
            .implicit_signed_to_unsigned_integer_conversion
            || !marked_parameter
        {
            return None;
        }
        let expected = expected
            .non_null()
            .kotlin_class_internal()
            .and_then(|classifier| self.module.actualized_expect(classifier))
            .map_or(expected, |actual| {
                expected.rewrap_nullability(Ty::obj_name(actual).canonical_semantic())
            });
        if !expected.non_null().is_unsigned() {
            return None;
        }
        let literal =
            super::call_arg_kind(self.file, argument, self.expr_types[argument.0 as usize]);
        let coercible = literal.adapts_signed_integer_literal_to_unsigned(expected)
            || self.constant_integer_coercion_reads.contains(&argument)
            || matches!(
                self.expr_lowers.get(&argument),
                Some(super::ExprLowering::TopLevelPropertyGet(access))
                    if access.property.is_const && access.property.implicit_integer_coercion
            );
        coercible.then_some(expected)
    }
}

/// Branch values of a conditional integer constant: an `if` that has an `else`, a `when` that has
/// an `else` arm, or a block through its trailing expression. A missing `else` is not a value.
pub(super) fn integer_constant_branches(file: &File, expression: ExprId) -> Option<Vec<ExprId>> {
    match file.expr(expression) {
        Expr::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => Some(vec![*then_branch, *else_branch]),
        Expr::When { arms, .. } if arms.iter().any(|arm| arm.conditions.is_empty()) => {
            Some(arms.iter().map(|arm| arm.body).collect())
        }
        Expr::Block {
            trailing: Some(trailing),
            ..
        } => Some(vec![*trailing]),
        _ => None,
    }
}

/// Whether every value of `expression` is a literal, possibly signed. Only a literal narrows to
/// `Byte` or `Short`: kotlinc types an operator expression such as `1 + 2` as `Int` or `Long`.
pub(super) fn denotes_integer_literal(file: &File, expression: ExprId) -> bool {
    if let Some(branches) = integer_constant_branches(file, expression) {
        return branches
            .into_iter()
            .all(|branch| denotes_integer_literal(file, branch));
    }
    match file.expr(expression) {
        Expr::IntLit(_) => true,
        Expr::Unary {
            op: UnOp::Plus | UnOp::Neg,
            operand,
        } => denotes_integer_literal(file, *operand),
        _ => false,
    }
}

/// Recognize and safely fold the integer-constant syntax accepted at call sites.
///
/// This is deliberately the one AST walk used by both lightweight signature inference and the full
/// checker. Every operation is evaluated in the expression's ordinary width (`Int` or `UInt`), not
/// in a wider scratch type: Kotlin wraps integral overflow before any call-boundary coercion, so the
/// recorded constant must carry that wrapped value.
/// Keeping this outside either phase also prevents the two call paths from drifting on which
/// expressions carry literal provenance. An `if`, `when`, or block is the same kind of constant
/// when every branch value is: adaptation uses one representative that fits a target only when
/// every branch does, and the branches themselves still evaluate as `Int`.
pub(super) fn folded_integer_literal(file: &File, expression: ExprId) -> Option<IntegerConstant> {
    integer_constant(file, expression)
}

/// Evaluate an integer constant from the exact operator/call decisions already recorded by checking.
/// Conditional and block nodes contribute one representative only when every value branch is a
/// checked constant. Unsigned arithmetic deliberately remains an ordinary `UInt` value: Kotlin does
/// not contextually adapt `1u + 2u` to another unsigned width.
pub(super) fn checked_integer_constant(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
) -> Option<IntegerConstant> {
    let branches = integer_constant_branches(context.file, expression);
    if let Some(branches) = branches {
        let values = branches
            .into_iter()
            .map(|branch| checked_integer_constant(context, branch))
            .collect::<Option<Vec<_>>>()?;
        return IntegerConstant::representative(&values);
    }

    if !spells_integer_operation(context, expression) {
        // A constant read, a conversion or any other call has an ordinary type, not a literal's.
        return None;
    }
    let ty = *context.expression_types.get(expression.0 as usize)?;
    if let Some(constant) = checked_constant_expression(context, expression, ty) {
        return match (ty.non_null(), constant.value) {
            (Ty::Int, LibConst::Int(_))
                if contains_explicit_member_arithmetic(context, expression) =>
            {
                // Kotlin widens such a value to `Long` but never narrows it to `Byte` or `Short`:
                // only the operator spelling keeps the literal's magnitude.
                Some(IntegerConstant::ExplicitCall)
            }
            (Ty::Int, LibConst::Int(value)) => Some(IntegerConstant::Signed(value)),
            (Ty::UInt, LibConst::Int(value))
                if matches!(context.file.expr(expression), Expr::UIntLit(_)) =>
            {
                Some(IntegerConstant::Unsigned(u64::from(value as u32)))
            }
            _ => None,
        };
    }
    // A primitive division or remainder by zero has no magnitude, but it is still an `Int`
    // constant: it adapts to `Long` and throws when executed. An overloaded operator is not one.
    (ty.non_null() == Ty::Int)
        .then(|| signed_division_by_zero(context, expression))
        .flatten()
}

/// Whether `expression` is written as integer literals joined by built-in arithmetic and bit
/// operations. Only such an expression takes its type from where it is used.
fn spells_integer_operation(context: CheckedConstantExpression<'_>, expression: ExprId) -> bool {
    if let Some(branches) = integer_constant_branches(context.file, expression) {
        return branches
            .into_iter()
            .all(|branch| spells_integer_operation(context, branch));
    }
    match context.file.expr(expression) {
        Expr::IntLit(_) | Expr::UIntLit(_) => true,
        Expr::Unary {
            op: UnOp::Plus | UnOp::Neg,
            operand,
        } => spells_integer_operation(context, *operand),
        Expr::Binary {
            op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
            lhs,
            rhs,
            ..
        } => spells_integer_operation(context, *lhs) && spells_integer_operation(context, *rhs),
        Expr::Call { callee, args } => {
            let Expr::Member { receiver, .. } = context.file.expr(*callee) else {
                return false;
            };
            selects_integer_operation(context, expression)
                && spells_integer_operation(context, *receiver)
                && args
                    .iter()
                    .all(|&argument| spells_integer_operation(context, argument))
        }
        _ => false,
    }
}

/// Whether the call selected a built-in arithmetic or bit operation, however it is spelled.
fn selects_integer_operation(context: CheckedConstantExpression<'_>, expression: ExprId) -> bool {
    if matches!(
        context.expr_lowers.get(&expression),
        Some(super::ExprLowering::BuiltinUnaryCall { .. })
    ) {
        return true;
    }
    let Some(call) = context.resolved_calls.get(&expression) else {
        return false;
    };
    matches!(
        selected_scalar_operation(call),
        Some(ScalarMemberOperation::Binary(_) | ScalarMemberOperation::Unary(_))
    ) || matches!(
        call.compiler_intrinsic(),
        Some(
            CompilerIntrinsic::PrimitiveUnary(_)
                | CompilerIntrinsic::PrimitiveBinary(..)
                | CompilerIntrinsic::PrimitiveBitAnd
                | CompilerIntrinsic::PrimitiveBitOr
                | CompilerIntrinsic::PrimitiveBitXor
                | CompilerIntrinsic::PrimitiveBitNot
                | CompilerIntrinsic::PrimitiveShiftLeft
                | CompilerIntrinsic::PrimitiveShiftRight
                | CompilerIntrinsic::PrimitiveUnsignedShiftRight
        )
    )
}

/// Whether the operator/call tree under `expression` contains an explicit call of a builtin
/// arithmetic member (`1.plus(1)`, `1.unaryMinus()`). Such a call is an ordinary `Int` value,
/// unlike the operator `1 + 1`: it does not carry integer-literal provenance, so `fooByte(1.plus(1))`
/// and `fooByte(1.unaryMinus())` are type mismatches while `Long` widening still applies.
fn contains_explicit_member_arithmetic(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
) -> bool {
    contains_scalar_member_operation(context, expression, |operation| {
        matches!(
            operation,
            ScalarMemberOperation::Binary(_) | ScalarMemberOperation::Unary(_)
        )
    })
}

fn contains_scalar_member_operation(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
    predicate: fn(ScalarMemberOperation) -> bool,
) -> bool {
    match context.file.expr(expression) {
        Expr::Call { callee, args } => {
            if context
                .resolved_calls
                .get(&expression)
                .and_then(selected_scalar_operation)
                .is_some_and(predicate)
            {
                return true;
            }
            let receiver_matches = matches!(
                context.file.expr(*callee),
                Expr::Member { receiver, .. }
                    if contains_scalar_member_operation(context, *receiver, predicate)
            );
            receiver_matches
                || args
                    .iter()
                    .any(|&arg| contains_scalar_member_operation(context, arg, predicate))
        }
        Expr::Unary { operand, .. } => {
            contains_scalar_member_operation(context, *operand, predicate)
        }
        Expr::Binary { lhs, rhs, .. } => {
            contains_scalar_member_operation(context, *lhs, predicate)
                || contains_scalar_member_operation(context, *rhs, predicate)
        }
        _ => integer_constant_branches(context.file, expression).is_some_and(|branches| {
            branches
                .into_iter()
                .any(|branch| contains_scalar_member_operation(context, branch, predicate))
        }),
    }
}

/// Signed `Int` arithmetic whose selected operator is primitive and whose value is unavailable
/// because a division or remainder by zero was reached.
fn signed_division_by_zero(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
) -> Option<IntegerConstant> {
    if let Expr::Unary {
        op: UnOp::Plus | UnOp::Neg,
        operand,
    } = context.file.expr(expression)
    {
        return signed_division_by_zero(context, *operand);
    }
    let (lhs, rhs, div_or_rem) = signed_binary_arithmetic(context, expression)?;
    let left = signed_piece(context, lhs)?;
    let right = signed_piece(context, rhs)?;
    let lost = matches!(
        (left, right, div_or_rem),
        (_, SignedPiece::Value(0), true)
            | (SignedPiece::DivisionByZero, _, _)
            | (_, SignedPiece::DivisionByZero, _)
    );
    lost.then_some(IntegerConstant::DivisionByZero)
}

/// The `(lhs, rhs, is_div_or_rem)` operands of a primitive signed `Int` binary operator or explicit
/// arithmetic member call.
fn signed_binary_arithmetic(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
) -> Option<(ExprId, ExprId, bool)> {
    match context.file.expr(expression) {
        Expr::Binary { op, lhs, rhs, .. }
            if matches!(
                op,
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
            ) && primitive_int_arithmetic(context, expression, *op) =>
        {
            Some((*lhs, *rhs, matches!(op, BinOp::Div | BinOp::Rem)))
        }
        Expr::Call { callee, args } if args.len() == 1 => {
            let Expr::Member { receiver, .. } = context.file.expr(*callee) else {
                return None;
            };
            let ScalarMemberOperation::Binary(operation) = context
                .resolved_calls
                .get(&expression)
                .and_then(selected_scalar_operation)?
            else {
                return None;
            };
            Some((
                *receiver,
                args[0],
                matches!(
                    operation,
                    PrimitiveBinaryIntrinsic::Divide | PrimitiveBinaryIntrinsic::Remainder
                ),
            ))
        }
        _ => None,
    }
}

enum SignedPiece {
    Value(i32),
    DivisionByZero,
}

fn signed_piece(context: CheckedConstantExpression<'_>, expression: ExprId) -> Option<SignedPiece> {
    let ty = *context.expression_types.get(expression.0 as usize)?;
    if ty.non_null() != Ty::Int {
        return None;
    }
    if let Some(constant) = checked_constant_expression(context, expression, ty) {
        return match constant.value {
            LibConst::Int(value) if constant.ty.non_null() == Ty::Int => {
                Some(SignedPiece::Value(value))
            }
            _ => None,
        };
    }
    signed_division_by_zero(context, expression).map(|_| SignedPiece::DivisionByZero)
}

/// Whether checking selected the builtin `Int` operator, matching constant evaluation.
///
/// A missing operator record is the builtin arithmetic table. A recorded non-primitive callable
/// is a source operator and is not an integer constant.
fn primitive_int_arithmetic(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
    operation: BinOp,
) -> bool {
    let (operator, expected) = match operation {
        BinOp::Add => (SyntheticOperatorCall::Plus, PrimitiveBinaryIntrinsic::Add),
        BinOp::Sub => (
            SyntheticOperatorCall::Minus,
            PrimitiveBinaryIntrinsic::Subtract,
        ),
        BinOp::Mul => (
            SyntheticOperatorCall::Times,
            PrimitiveBinaryIntrinsic::Multiply,
        ),
        BinOp::Div => (SyntheticOperatorCall::Div, PrimitiveBinaryIntrinsic::Divide),
        BinOp::Rem => (
            SyntheticOperatorCall::Rem,
            PrimitiveBinaryIntrinsic::Remainder,
        ),
        _ => return false,
    };
    match context
        .resolved_operator_calls
        .get(&(expression, operator))
        .map(|target| target.compiler_intrinsic())
    {
        None => true,
        Some(Some(CompilerIntrinsic::PrimitiveBinary(intrinsic, _))) => intrinsic == expected,
        Some(Some(_)) | Some(None) => false,
    }
}

fn integer_constant(file: &File, expression: ExprId) -> Option<IntegerConstant> {
    match file.expr(expression) {
        Expr::IntLit(value) => i32::try_from(*value).ok().map(IntegerConstant::Signed),
        Expr::UIntLit(value) => u64::try_from(*value).ok().and_then(|magnitude| {
            let constant = IntegerConstant::Unsigned(magnitude);
            constant.fits(Ty::UInt).then_some(constant)
        }),
        Expr::Unary {
            op: UnOp::Plus,
            operand,
        } => integer_constant(file, *operand),
        Expr::Unary {
            op: UnOp::Neg,
            operand,
        } => match integer_constant(file, *operand)? {
            IntegerConstant::Signed(value) => value.checked_neg().map(IntegerConstant::Signed),
            IntegerConstant::DivisionByZero => Some(IntegerConstant::DivisionByZero),
            IntegerConstant::ExplicitCall => Some(IntegerConstant::ExplicitCall),
            IntegerConstant::Unsigned(_) => None,
        },
        Expr::Binary { op, lhs, rhs, .. }
            if matches!(
                op,
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
            ) =>
        {
            let left = integer_constant(file, *lhs)?;
            let right = integer_constant(file, *rhs)?;
            let operation = match op {
                BinOp::Add => IntegerConstantOp::Add,
                BinOp::Sub => IntegerConstantOp::Subtract,
                BinOp::Mul => IntegerConstantOp::Multiply,
                BinOp::Div => IntegerConstantOp::Divide,
                BinOp::Rem => IntegerConstantOp::Remainder,
                _ => unreachable!("guarded integer constant operator"),
            };
            let folded = left.fold(operation, right)?;
            // Unsigned arithmetic stays `UInt`. The reference compiler does not adapt
            // `1u + 2u` to `UByte` or `65535u + 1u` to `ULong`.
            (!folded.is_unsigned()).then_some(folded)
        }
        _ => {
            let branches = integer_constant_branches(file, expression)?;
            let folded = branches
                .into_iter()
                .map(|branch| integer_constant(file, branch))
                .collect::<Option<Vec<_>>>()?;
            IntegerConstant::representative(&folded)
        }
    }
}

/// Apply a selected primitive unary operation to its syntax-only constant operand.
///
/// The operation is semantic provenance recorded by overload selection. The member spelling is
/// deliberately ignored: a source member named `unaryPlus` or `unaryMinus` is not a built-in
/// integer constant merely because it has the same name.
pub(super) fn selected_builtin_unary_integer_constant(
    file: &File,
    expression: ExprId,
    operation: BuiltinUnaryOperation,
) -> Option<IntegerConstant> {
    let Expr::Call { callee, args } = file.expr(expression) else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    let Expr::Member { receiver, .. } = file.expr(*callee) else {
        return None;
    };
    let value = integer_constant(file, *receiver)?;
    match (operation, value) {
        (BuiltinUnaryOperation::Identity, value) => Some(value),
        (BuiltinUnaryOperation::Negate, IntegerConstant::Signed(value)) => {
            value.checked_neg().map(IntegerConstant::Signed)
        }
        (BuiltinUnaryOperation::Negate, IntegerConstant::DivisionByZero) => {
            Some(IntegerConstant::DivisionByZero)
        }
        (BuiltinUnaryOperation::Negate, IntegerConstant::ExplicitCall) => {
            Some(IntegerConstant::ExplicitCall)
        }
        (BuiltinUnaryOperation::Negate, IntegerConstant::Unsigned(_)) => None,
    }
}

/// Combine an already-computed runtime type with syntax-only call-argument provenance.
pub(super) fn call_arg_kind(file: &File, expression: ExprId, ty: Ty) -> CallArgKind {
    if file.is_spread_arg(expression) {
        CallArgKind::Spread(ty)
    } else if matches!(file.expr(expression), Expr::Lambda { .. })
        && !file.anon_fun_lambdas.contains(&expression.0)
    {
        CallArgKind::LambdaLiteral(ty)
    } else if let Some(constant) = folded_integer_literal(file, expression) {
        CallArgKind::integer_constant(ty, constant)
    } else {
        CallArgKind::Typed(ty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::DiagSink;
    use crate::lexer::lex;
    use crate::libraries::Origin;
    use crate::parser::parse;
    use crate::resolve::{ExprLowering, ResolvedCall};

    fn analyze(source: &str) -> (crate::ast::File, crate::resolve::TypeInfo, DiagSink) {
        let mut diagnostics = DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let info = info.expect("production retained analysis must check the source");
        (file, info, diagnostics)
    }

    fn signed(values: &[i32]) -> CallArgKind {
        let values = values
            .iter()
            .copied()
            .map(IntegerConstant::Signed)
            .collect::<Vec<_>>();
        let representative =
            IntegerConstant::representative(&values).expect("signed representative");
        CallArgKind::integer_constant(Ty::Int, representative)
    }

    fn unsigned(values: &[u64]) -> CallArgKind {
        let values = values
            .iter()
            .copied()
            .map(IntegerConstant::Unsigned)
            .collect::<Vec<_>>();
        let representative =
            IntegerConstant::representative(&values).expect("unsigned representative");
        CallArgKind::integer_constant(Ty::UInt, representative)
    }

    #[test]
    fn branch_representative_preserves_the_narrowest_shared_range() {
        assert!(signed(&[-128, 127]).adapts_integer_literal_to(Ty::Byte));

        let short = signed(&[-129, 128]);
        assert!(!short.adapts_integer_literal_to(Ty::Byte));
        assert!(short.adapts_integer_literal_to(Ty::Short));

        let int = signed(&[-32_769, 32_768]);
        assert!(!int.adapts_integer_literal_to(Ty::Short));
        assert!(int.adapts_integer_literal_to(Ty::Long));

        assert!(unsigned(&[0, 255]).adapts_integer_literal_to(Ty::UByte));

        let ushort = unsigned(&[0, 256]);
        assert!(!ushort.adapts_integer_literal_to(Ty::UByte));
        assert!(ushort.adapts_integer_literal_to(Ty::UShort));

        let uint = unsigned(&[0, 65_536]);
        assert!(!uint.adapts_integer_literal_to(Ty::UShort));
        assert!(uint.adapts_integer_literal_to(Ty::ULong));

        let above_i32 = unsigned(&[0, u64::from(i32::MAX as u32) + 1]);
        assert!(!above_i32.adapts_integer_literal_to(Ty::UShort));
        assert!(above_i32.adapts_integer_literal_to(Ty::ULong));

        let uint_max = unsigned(&[u64::from(u32::MAX)]);
        assert!(uint_max.adapts_integer_literal_to(Ty::ULong));
        assert!(!uint_max.adapts_integer_literal_to(Ty::UShort));
    }

    #[test]
    fn signed_and_unsigned_branches_do_not_share_literal_provenance() {
        assert_eq!(
            IntegerConstant::representative(&[
                IntegerConstant::Signed(1),
                IntegerConstant::Unsigned(1),
            ]),
            None
        );
    }

    #[test]
    fn literal_provenance_is_call_local_and_range_aware() {
        let source = "fun sample() { target(127, 128, -129, 1 + 2, 1 / 0, 2_000_000_000 + 2_000_000_000, 255u, 256u, 65536u, 1u + 2u) }";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let arguments = file
            .expr_arena
            .iter()
            .find_map(|expression| match expression {
                Expr::Call { callee, args }
                    if matches!(file.expr(*callee), Expr::Name(name) if name == "target") =>
                {
                    Some(args)
                }
                _ => None,
            })
            .expect("target call");
        let kinds = arguments
            .iter()
            .enumerate()
            .map(|(index, argument)| {
                let ty = if index >= 6 { Ty::UInt } else { Ty::Int };
                call_arg_kind(&file, *argument, ty)
            })
            .collect::<Vec<_>>();

        assert!(kinds[0].adapts_integer_literal_to(Ty::Byte));
        assert!(!kinds[1].adapts_integer_literal_to(Ty::Byte));
        assert!(kinds[1].adapts_integer_literal_to(Ty::Short));
        assert!(!kinds[2].adapts_integer_literal_to(Ty::Byte));
        assert!(kinds[3].adapts_integer_literal_to(Ty::Byte));
        assert_eq!(
            folded_integer_literal(&file, arguments[4]),
            Some(IntegerConstant::DivisionByZero)
        );
        assert!(!kinds[4].adapts_integer_literal_to(Ty::Byte));
        assert!(!kinds[4].adapts_integer_literal_to(Ty::Short));
        assert!(kinds[4].adapts_integer_literal_to(Ty::Long));
        assert!(kinds[5].adapts_integer_literal_to(Ty::Long));
        assert!(kinds[6].adapts_integer_literal_to(Ty::UByte));
        assert!(!kinds[7].adapts_integer_literal_to(Ty::UByte));
        assert!(kinds[7].adapts_integer_literal_to(Ty::UShort));
        assert!(!kinds[8].adapts_integer_literal_to(Ty::UShort));
        assert!(kinds[8].adapts_integer_literal_to(Ty::ULong));
        assert!(!kinds[9].adapts_integer_literal_to(Ty::UByte));
        assert!(!kinds[9].adapts_integer_literal_to(Ty::ULong));
        assert!(kinds[..6].iter().all(|argument| argument.ty() == Ty::Int));
        assert!(kinds[6..].iter().all(|argument| argument.ty() == Ty::UInt));
    }

    #[test]
    fn explicit_unary_call_requires_the_selected_builtin_operation() {
        let source = "fun sample() { target(1.unaryMinus()) }";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        let argument = file
            .expr_arena
            .iter()
            .find_map(|expression| match expression {
                Expr::Call { callee, args }
                    if matches!(file.expr(*callee), Expr::Name(name) if name == "target") =>
                {
                    args.first().copied()
                }
                _ => None,
            })
            .expect("unaryMinus argument");

        assert_eq!(folded_integer_literal(&file, argument), None);
        assert_eq!(
            selected_builtin_unary_integer_constant(&file, argument, BuiltinUnaryOperation::Negate,),
            Some(IntegerConstant::Signed(-1)),
        );
    }

    #[test]
    fn same_spelled_source_member_does_not_record_a_builtin_unary_operation() {
        let source = "class Counter {\n\
                          fun unaryMinus(): Int = 1\n\
                      }\n\
                      fun use(counter: Counter): Int = counter.unaryMinus()";
        let (file, info, diagnostics) = analyze(source);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);

        let call = file
            .expr_arena
            .iter()
            .enumerate()
            .find_map(|(index, expression)| match expression {
                Expr::Call { callee, .. }
                    if matches!(file.expr(*callee), Expr::Member { name, .. } if name == "unaryMinus") =>
                {
                    Some(ExprId(index as u32))
                }
                _ => None,
            })
            .expect("source unaryMinus call");
        assert!(!matches!(
            info.expr_lowers.get(&call),
            Some(ExprLowering::BuiltinUnaryCall { .. })
        ));
        assert!(matches!(
            info.resolved_calls.get(&call),
            Some(ResolvedCall::Member(member))
                if matches!(member.origin, Origin::Module { .. })
                    && member.member.name == "unaryMinus"
                    && member.member.stable_declaration.is_some()
        ));
    }

    #[test]
    fn overflowing_int_constant_initializers_widen_to_long() {
        let source = "fun box(): String {\n\
                          val sum: Long = 2147483647 + 1\n\
                          val shifted: Long = -(1 shl 31)\n\
                          val typed: Int = 1\n\
                          val widened: Long = typed\n\
                          return \"OK\"\n\
                      }";
        let (file, info, diagnostics) = analyze(source);
        let messages = diagnostics
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            messages,
            vec!["Initializer type mismatch: expected 'Long', actual 'Int'.".to_string()]
        );
        let sums = file
            .expr_arena
            .iter()
            .enumerate()
            .filter_map(|(index, expression)| match expression {
                Expr::Binary { op: BinOp::Add, .. } => Some(ExprId(index as u32)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(sums.len(), 1);
        assert_eq!(info.expr_types[sums[0].0 as usize], Ty::Int);
        assert_eq!(
            info.selected_numeric_conversions.get(&sums[0]),
            Some(&Ty::Long)
        );
    }

    #[test]
    fn overflowing_int_constant_in_a_long_conditional_stays_int() {
        let source = "fun returned(flag: Boolean): Long = if (flag) 2147483647 + 1 else 0\n";
        let (file, info, diagnostics) = analyze(source);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let sums = file
            .expr_arena
            .iter()
            .enumerate()
            .filter_map(|(index, expression)| match expression {
                Expr::Binary { op: BinOp::Add, .. } => Some(ExprId(index as u32)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(sums.len(), 1);
        assert_eq!(info.expr_types[sums[0].0 as usize], Ty::Int);
        assert_eq!(
            info.selected_numeric_conversions.get(&sums[0]),
            Some(&Ty::Long)
        );
    }

    #[test]
    fn division_by_zero_adapts_to_long_without_a_folded_value() {
        let source = "const val lost: Long = 1 / 0\n\
                      const val kept: Long = 1 / 1\n\
                      fun box(): String {\n\
                          val quotient: Long = 1 / 0\n\
                          val remainder: Long = 1 % 0\n\
                          val typed: Int = 1\n\
                          val widened: Long = typed\n\
                          val narrow: Byte = 1 / 0\n\
                          return \"OK\"\n\
                      }";
        let (file, info, diagnostics) = analyze(source);
        let messages = diagnostics
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            messages,
            vec![
                "const 'val' initializer must be a constant value.".to_string(),
                "Initializer type mismatch: expected 'Long', actual 'Int'.".to_string(),
                "Initializer type mismatch: expected 'Byte', actual 'Int'.".to_string(),
            ]
        );
        let context = CheckedConstantExpression {
            file: &file,
            expression_types: &info.expr_types,
            resolved_constants: &info.resolved_constants,
            resolved_constant_receivers: &info.resolved_constant_receivers,
            resolved_calls: &info.resolved_calls,
            resolved_operator_calls: &info.resolved_operator_calls,
            resolved_enum_entries: &info.resolved_enum_entries,
            expr_lowers: &info.expr_lowers,
        };
        let division = file
            .expr_arena
            .iter()
            .enumerate()
            .find_map(|(index, expression)| match expression {
                Expr::Binary { op: BinOp::Div, .. } => Some(ExprId(index as u32)),
                _ => None,
            })
            .expect("division");
        let remainder = file
            .expr_arena
            .iter()
            .enumerate()
            .find_map(|(index, expression)| match expression {
                Expr::Binary { op: BinOp::Rem, .. } => Some(ExprId(index as u32)),
                _ => None,
            })
            .expect("remainder");
        assert_eq!(
            checked_integer_constant(context, division),
            Some(IntegerConstant::DivisionByZero)
        );
        assert_eq!(
            checked_integer_constant(context, remainder),
            Some(IntegerConstant::DivisionByZero)
        );
        assert_eq!(info.expr_types[division.0 as usize], Ty::Int);
        assert_eq!(info.expr_types[remainder.0 as usize], Ty::Int);
        assert_eq!(
            info.selected_numeric_conversions.get(&division),
            Some(&Ty::Long)
        );
        assert_eq!(
            info.selected_numeric_conversions.get(&remainder),
            Some(&Ty::Long)
        );
        assert!(info.resolved_constants.values().any(|constant| {
            matches!(
                constant.value,
                crate::libraries::LibConst::Long(1) | crate::libraries::LibConst::Int(1)
            )
        }));
        assert!(!info
            .resolved_constants
            .values()
            .any(|constant| matches!(constant.value, crate::libraries::LibConst::Int(0))));
    }

    #[test]
    fn an_unsigned_sum_is_a_call_constant_but_not_a_sibling_constant() {
        let source = "fun sample() { target(1u + 2u) }";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        let argument = file
            .expr_arena
            .iter()
            .find_map(|expression| match expression {
                Expr::Call { callee, args }
                    if matches!(file.expr(*callee), Expr::Name(name) if name == "target") =>
                {
                    args.first().copied()
                }
                _ => None,
            })
            .expect("unsigned sum");
        assert_eq!(folded_integer_literal(&file, argument), None);
        assert!(!call_arg_kind(&file, argument, Ty::UInt).adapts_integer_literal_to(Ty::UByte));
    }

    #[test]
    fn unsigned_literals_above_i32_max_keep_a_ulong_range() {
        let source = "fun sample() { target(2147483648u, 4294967295u, 2147483648u) }";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let arguments = file
            .expr_arena
            .iter()
            .find_map(|expression| match expression {
                Expr::Call { callee, args }
                    if matches!(file.expr(*callee), Expr::Name(name) if name == "target") =>
                {
                    Some(args)
                }
                _ => None,
            })
            .expect("target call");
        let kinds = arguments
            .iter()
            .map(|argument| call_arg_kind(&file, *argument, Ty::UInt))
            .collect::<Vec<_>>();
        assert!(kinds[0].adapts_integer_literal_to(Ty::ULong));
        assert!(!kinds[0].adapts_integer_literal_to(Ty::UShort));
        assert!(kinds[1].adapts_integer_literal_to(Ty::ULong));
        assert!(!kinds[1].adapts_integer_literal_to(Ty::UShort));
        assert!(!kinds[2].adapts_integer_literal_to(Ty::UByte));
        assert!(kinds.iter().all(|argument| argument.ty() == Ty::UInt));
    }
}
