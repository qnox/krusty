//! Semantic evaluation of Kotlin compile-time constant expressions.
//!
//! The parser contributes only expression structure. Operator meaning comes from the exact callable
//! selected by the checker, and constant reads arrive as declaration-owned payloads. This keeps
//! `const val` publication from growing a second syntax-only resolver and prevents an overloaded
//! `plus`/`compareTo` from being mistaken for a builtin constant operation.

use std::cell::Cell;

use crate::fx_hash::HashMap;

use crate::ast::{BinOp, Expr, ExprId, File, TemplatePart, UnOp};
use crate::kt_string::{self, KtString, KtStringBuf};
use crate::libraries::builtin_declaration::{
    builtin_property_operation, BuiltinMemberDeclaration, IntrinsicPropertyOperation,
};
use crate::libraries::builtin_member_realization::ScalarMemberOperation;
use crate::libraries::intrinsic_const_numeric::is_intrinsic_const;
use crate::libraries::{
    CompilerIntrinsic, LibConst, LibraryConst, PrimitiveBinaryIntrinsic, PrimitiveUnaryIntrinsic,
};
use crate::types::{
    ConstNumericOperation, ConstStringOperation, ConstUnaryNumeric, SemanticCallRole,
    SemanticCallableOwner, Ty,
};

use super::{ExprLowering, ResolvedCall, ResolvedEnumEntry, SyntheticOperatorCall};

mod callable_reference_name;

pub(super) use callable_reference_name::reference_name_reads;
use callable_reference_name::{
    binds_extension_receiver, selected_reference_name, ReferenceReceiver,
};

/// Extract a literal's value after checking has fixed its semantic type.
///
/// This deliberately remains narrower than [`checked_constant_expression`]. Ordinary immutable
/// properties use it for Kotlin metadata's literal `HAS_CONSTANT` fact, while only a declaration
/// carrying `const` may publish a folded expression such as `2 + 2`.
pub(super) fn source_literal_constant(
    file: &File,
    expression: ExprId,
    ty: Ty,
) -> Option<LibraryConst> {
    let mut ty = ty.canonical_semantic();
    if ty.mentions_error() {
        return None;
    }
    // An inferred literal has an intrinsic Kotlin type even while its declaration's compact
    // signature is still provisional. Use that concrete literal type rather than placing
    // `Ty::Pending` in the constant payload; projection may later narrow an explicitly declared
    // integer constant, while every published payload remains a real semantic value.
    if ty.mentions_pending() {
        ty = match file.expr(expression) {
            Expr::IntLit(_) => Ty::Int,
            Expr::LongLit(_) => Ty::Long,
            Expr::UIntLit(_) => Ty::UInt,
            Expr::ULongLit(_) => Ty::ULong,
            Expr::FloatLit(_) => Ty::Float,
            Expr::DoubleLit(_) => Ty::Double,
            Expr::BoolLit(_) => Ty::Boolean,
            Expr::CharLit(_) => Ty::Char,
            Expr::StringLit(_) => Ty::String,
            Expr::Unary {
                op: UnOp::Plus | UnOp::Neg,
                operand,
            } => source_literal_constant(file, *operand, Ty::Pending)?.ty,
            _ => return None,
        };
    }
    let value = match file.expr(expression) {
        // An integer literal takes the declared type, so `const val x: Long = 60` is a Long.
        Expr::IntLit(value) => match ty {
            Ty::Long => LibConst::Long(*value),
            _ => LibConst::Int(*value as i32),
        },
        Expr::LongLit(value) => LibConst::Long(*value),
        Expr::UIntLit(value) => match ty {
            Ty::ULong => LibConst::Long(*value),
            _ => LibConst::Int(*value as i32),
        },
        Expr::ULongLit(value) => LibConst::Long(*value),
        Expr::FloatLit(value) => LibConst::Float(*value),
        Expr::DoubleLit(value) => LibConst::Double(*value),
        Expr::BoolLit(value) => LibConst::Int(i32::from(*value)),
        Expr::CharLit(value) => LibConst::Int(i32::from(*value)),
        Expr::StringLit(value) => LibConst::Str(value.clone()),
        Expr::Unary {
            op: UnOp::Plus,
            operand,
        } if ty.non_null().is_numeric() => {
            return source_literal_constant(file, *operand, ty);
        }
        Expr::Unary {
            op: UnOp::Neg,
            operand,
        } => {
            let constant = source_literal_constant(file, *operand, ty)?;
            match constant.value {
                LibConst::Int(value) => LibConst::Int(value.checked_neg()?),
                LibConst::Long(value) => LibConst::Long(value.checked_neg()?),
                LibConst::Float(value) => LibConst::Float(-value),
                LibConst::Double(value) => LibConst::Double(-value),
                LibConst::Str(_) => return None,
            }
        }
        _ => return None,
    };
    Some(LibraryConst { ty, value })
}

/// Checked facts needed to evaluate one `const val` initializer.
#[derive(Clone, Copy)]
pub(crate) struct CheckedConstantExpression<'a> {
    pub file: &'a File,
    pub expression_types: &'a [Ty],
    pub resolved_constants: &'a HashMap<ExprId, LibraryConst>,
    pub resolved_constant_receivers: &'a HashMap<ExprId, ExprId>,
    pub resolved_calls: &'a HashMap<ExprId, ResolvedCall>,
    pub resolved_operator_calls:
        &'a HashMap<(ExprId, SyntheticOperatorCall), super::ResolvedOperatorCall>,
    pub resolved_enum_entries: &'a HashMap<ExprId, ResolvedEnumEntry>,
    pub expr_lowers: &'a HashMap<ExprId, ExprLowering>,
}

/// The receiver of a `Char.code` read whose selected getter is the character-code intrinsic.
pub(super) fn selected_character_code_receiver(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
) -> Option<ExprId> {
    let Some(ExprLowering::ExtensionPropertyGet { access }) = context.expr_lowers.get(&expression)
    else {
        return None;
    };
    crate::libraries::intrinsic_const_character::is_selected_character_code(&access.property)
        .then_some(())?;
    let Expr::Member { receiver, .. } = context.file.expr(expression) else {
        return None;
    };
    Some(*receiver)
}

impl super::Checker<'_> {
    pub(super) fn evaluate_property_constant(
        &mut self,
        initializer: ExprId,
        ty: Ty,
    ) -> Option<LibraryConst> {
        match evaluate_checked(self.checked_constant_context(), initializer, ty) {
            Ok(value) => value,
            Err(failure) => {
                self.report_constant_initializer_failure(initializer, ty, failure);
                None
            }
        }
    }

    fn report_constant_initializer_failure(
        &mut self,
        initializer: ExprId,
        ty: Ty,
        failure: ConstantFailure,
    ) {
        use crate::diag::names;
        use crate::kotlin_version::KotlinVersion;

        let precise = self.file.language.reference.release() >= KotlinVersion::V2_5_0;
        let property_flags = self
            .expr_lowers
            .get(&failure.expression)
            .and_then(ordinary_property_declaration)
            .and_then(|declaration| self.source_property_flags(declaration));
        if !ty.can_be_used_for_const_val()
            || (!precise && failure.kind == ConstantFailureKind::StringIndexOutOfBounds)
        {
            return;
        }
        let at = if precise {
            failure.expression
        } else {
            initializer
        };
        let (name, message) = match failure.kind {
            ConstantFailureKind::PropertyRead if Self::is_literal_val_candidate(property_flags) => {
                (
                    names::NON_CONST_VAL_USED_IN_CONSTANT_EXPRESSION,
                    "Only 'const val' can be used in constant expressions.",
                )
            }
            ConstantFailureKind::ConditionalBranch if precise => (
                names::CONST_VAL_WITH_CONTROL_FLOW_IN_INITIALIZER,
                "Const 'val' initializer cannot contain controlflow.",
            ),
            _ => (
                names::CONST_VAL_WITH_NON_CONST_INITIALIZER,
                "Const 'val' initializer must be a constant value.",
            ),
        };
        self.diags.error_named(self.span(at), name, message);
    }

    pub(super) fn source_property_flags(
        &self,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> Option<crate::fir::DeclarationFlags> {
        self.finalized_declaration_facts?
            .declaration_header(declaration?)
            .map(|header| header.flags)
    }

    pub(super) fn is_literal_val_candidate(flags: Option<crate::fir::DeclarationFlags>) -> bool {
        use crate::fir::DeclarationFlags as F;

        flags.is_some_and(|flags| {
            flags.has(F::LITERAL_INITIALIZER)
                && !flags.has(F::CONST)
                && !flags.has(F::MUTABLE)
                && !flags.has(F::CUSTOM_GETTER)
                && !flags.has(F::DELEGATED)
        })
    }

    /// The checked facts this checker has recorded so far, for evaluating a constant expression.
    pub(super) fn checked_constant_context(&self) -> CheckedConstantExpression<'_> {
        CheckedConstantExpression {
            file: self.file,
            expression_types: &self.expr_types,
            resolved_constants: &self.resolved_constants,
            resolved_constant_receivers: &self.resolved_constant_receivers,
            resolved_calls: &self.resolved_calls,
            resolved_operator_calls: &self.resolved_operator_calls,
            resolved_enum_entries: &self.resolved_enum_entries,
            expr_lowers: &self.expr_lowers,
        }
    }
}

/// Evaluate the Kotlin compile-time expression rooted at `expression`.
///
/// `declared_ty` is authoritative at the root (`const val b: Byte = 1`); nested nodes use the types
/// assigned by ordinary checking. A result is produced only for operations whose selected callable
/// carries the corresponding provider-normalized builtin intrinsic.
pub(crate) fn checked_constant_expression(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
    declared_ty: Ty,
) -> Option<LibraryConst> {
    evaluate_checked(context, expression, declared_ty)
        .ok()
        .flatten()
}

/// Whether a checked expression lowers to a Kotlin IR constant (`IrConst`), including `null`
/// (`IrConstKind.Null`), which is not a Kotlin `const val` (`LibraryConst`) but is still a
/// side-effect-free IR constant for passes such as anonymous super-argument forwarding.
pub(super) fn is_checked_ir_constant(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
    ty: Ty,
) -> bool {
    (ty == Ty::Null && matches!(context.file.expr(expression), Expr::NullLit))
        || checked_constant_expression(context, expression, ty).is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConstantFailureKind {
    StringIndexOutOfBounds,
    ConditionalBranch,
    PropertyRead,
    NonConstant,
}

#[derive(Clone, Copy)]
struct ConstantFailure {
    expression: ExprId,
    kind: ConstantFailureKind,
}

#[derive(Clone, Debug, PartialEq)]
enum EvaluatedConst {
    Value(LibraryConst),
    Null,
}

impl EvaluatedConst {
    fn into_library_const(self) -> Option<LibraryConst> {
        match self {
            Self::Value(constant) => Some(constant),
            Self::Null => None,
        }
    }
}

/// The error identifies an operation that constant evaluation explicitly rejects.
fn evaluate_checked(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
    declared_ty: Ty,
) -> Result<Option<LibraryConst>, ConstantFailure> {
    let evaluator = Evaluator {
        context,
        depth: Cell::new(0),
        failure: Cell::new(None),
    };
    let value = evaluator
        .evaluate(expression, Some(declared_ty))
        .and_then(EvaluatedConst::into_library_const);
    match evaluator.failure.get() {
        Some(failure) => Err(failure),
        None => Ok(value),
    }
}

/// How many evaluation levels run between stack-headroom checks, on the schedule the checked-FIR
/// constant evaluator uses (`src/fir_lower/constant_evaluation.rs`).
const STACK_CHECK_INTERVAL: u32 = 64;

struct Evaluator<'a> {
    context: CheckedConstantExpression<'a>,
    /// Current recursion depth. Evaluation has no depth cap of its own: the checker already bounds
    /// source nesting at `MAX_SEMANTIC_EXPR_DEPTH`, and the recursion grows the stack as it
    /// descends so that bound is survivable on any thread.
    depth: Cell<u32>,
    failure: Cell<Option<ConstantFailure>>,
}

impl<'a> Evaluator<'a> {
    fn expression_ty(&self, expression: ExprId, requested: Option<Ty>) -> Option<Ty> {
        let ty = requested.unwrap_or(*self.context.expression_types.get(expression.0 as usize)?);
        (!ty.mentions_error() && !ty.mentions_pending()).then(|| ty.canonical_semantic())
    }

    fn selected_character_code_receiver(&self, expression: ExprId) -> Option<ExprId> {
        selected_character_code_receiver(self.context, expression)
    }

    fn selected_role(&self, expression: ExprId) -> Option<SemanticCallRole> {
        match self.context.resolved_calls.get(&expression)? {
            ResolvedCall::Member(member) => member.member.semantic_role,
            _ => None,
        }
    }

    fn selected_intrinsic(
        &self,
        expression: ExprId,
        operator: SyntheticOperatorCall,
    ) -> Option<Option<CompilerIntrinsic>> {
        self.context
            .resolved_operator_calls
            .get(&(expression, operator))
            .map(|target| target.compiler_intrinsic())
    }

    /// The value of `expression`, as kotlinc's FIR evaluator turns each evaluated node into a
    /// literal (`toConstExpression`): under `NormalizeNaNValuesInConstContext` a NaN is the
    /// canonical NaN of its type.
    fn evaluate(&self, expression: ExprId, requested: Option<Ty>) -> Option<EvaluatedConst> {
        let depth = self.depth.get() + 1;
        self.depth.set(depth);
        let constant = if depth == 1 || depth.is_multiple_of(STACK_CHECK_INTERVAL) {
            crate::wide_stack::on_wide_stack(|| self.evaluate_node(expression, requested))
        } else {
            self.evaluate_node(expression, requested)
        };
        self.depth.set(depth - 1);
        let constant = constant?;
        Some(match constant {
            EvaluatedConst::Value(constant)
                if self.context.file.language.normalize_nan_in_const_context =>
            {
                EvaluatedConst::Value(canonical_nan(constant))
            }
            other => other,
        })
    }

    fn evaluate_library(&self, expression: ExprId, requested: Option<Ty>) -> Option<LibraryConst> {
        self.evaluate(expression, requested)?.into_library_const()
    }

    fn evaluate_node(&self, expression: ExprId, requested: Option<Ty>) -> Option<EvaluatedConst> {
        let ty = self.expression_ty(expression, requested)?;
        // A value-qualified read still evaluates its receiver at runtime even when the value
        // read from the selected declaration can be folded.
        if let Some(&receiver) = self.context.resolved_constant_receivers.get(&expression) {
            return self.reject(receiver, ConstantFailureKind::NonConstant);
        }
        if let Some(constant) = self.context.resolved_constants.get(&expression) {
            return retype_constant(constant.clone(), ty).map(EvaluatedConst::Value);
        }
        if let Some(literal) = source_literal_constant(self.context.file, expression, ty) {
            return Some(EvaluatedConst::Value(literal));
        }
        if let Some(operand) = self.selected_character_code_receiver(expression) {
            // `Char.code` is an `Int` that no literal adaptation can narrow or widen.
            if ty.non_null() != Ty::Int {
                return None;
            }
            let operand = self.evaluate_library(operand, None)?;
            return evaluate_numeric_conversion(operand, ty).map(EvaluatedConst::Value);
        }
        if self
            .context
            .expr_lowers
            .get(&expression)
            .and_then(ordinary_property_declaration)
            .is_some()
        {
            return self.reject(expression, ConstantFailureKind::PropertyRead);
        }
        match self.context.file.expr(expression) {
            Expr::NullLit => Some(EvaluatedConst::Null),
            Expr::If { .. } | Expr::When { .. } => {
                self.reject(expression, ConstantFailureKind::ConditionalBranch)
            }
            Expr::Block {
                trailing: Some(when),
                ..
            } if self.context.file.when_subject_variables.contains(&when.0) => {
                self.reject(*when, ConstantFailureKind::ConditionalBranch)
            }
            Expr::Try { .. } => self.reject(expression, ConstantFailureKind::NonConstant),
            Expr::Call { .. } if self.invokes_function_value(expression) => {
                self.reject(expression, ConstantFailureKind::NonConstant)
            }
            Expr::Call { args, .. }
                if let Some(ResolvedCall::TopLevel(call)) =
                    self.context.resolved_calls.get(&expression) =>
            {
                if self.context.file.language.intrinsic_const_evaluation
                    && is_character_factory(call)
                {
                    let [code] = args.as_slice() else { return None };
                    let code = self.evaluate_library(*code, None)?;
                    let value = constant_i32(&code).and_then(|code| u16::try_from(code).ok());
                    if let Some(unit) = value {
                        return Some(EvaluatedConst::Value(LibraryConst {
                            ty,
                            value: LibConst::Int(i32::from(unit)),
                        }));
                    }
                    return self.reject(expression, ConstantFailureKind::NonConstant);
                }
                if call.stable_declaration.is_some() || call.source_decl.is_some() {
                    return self.reject(expression, ConstantFailureKind::NonConstant);
                }
                None
            }
            Expr::Unary { op, operand } => {
                let operand = self.evaluate_library(*operand, None)?;
                evaluate_unary(*op, operand, ty).map(EvaluatedConst::Value)
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let left = self.evaluate_library(*lhs, None)?;
                let right = self.evaluate_library(*rhs, None)?;
                fold_integer_operation(&left.clone(), &right.clone(), ty, |ty| {
                    self.evaluate_binary(expression, *op, left, right, ty)
                })
                .map(EvaluatedConst::Value)
            }
            Expr::Template(parts) => {
                let mut output = KtStringBuf::new();
                for part in parts {
                    match part {
                        TemplatePart::Str(value, ..) => output.push_kt(value),
                        TemplatePart::Expr(value) => {
                            let value = self.evaluate(*value, None)?;
                            push_constant_string(&value, &mut output)?;
                        }
                    }
                }
                Some(EvaluatedConst::Value(LibraryConst {
                    ty,
                    value: LibConst::Str(output.finish()),
                }))
            }
            Expr::Member { receiver, .. } => {
                match selected_intrinsic_property_operation(self.context, expression)? {
                    IntrinsicPropertyOperation::StringLength => {
                        let text = self.evaluate_library(*receiver, None)?;
                        let length = crate::fir::constant_string_length(
                            &crate::fir::library_constant_value(&text),
                        )?;
                        Some(EvaluatedConst::Value(LibraryConst {
                            ty,
                            value: LibConst::Int(i32::try_from(length).ok()?),
                        }))
                    }
                    IntrinsicPropertyOperation::EnumName => {
                        let entry = intrinsic_const_enum_entry(self.context, *receiver)?;
                        Some(EvaluatedConst::Value(LibraryConst {
                            ty,
                            value: LibConst::Str(KtString::from(entry.name.as_str())),
                        }))
                    }
                    IntrinsicPropertyOperation::CallableReferenceName
                        if self.context.file.language.intrinsic_const_evaluation =>
                    {
                        let name = self.reference_name(*receiver)?;
                        Some(EvaluatedConst::Value(LibraryConst {
                            ty,
                            value: LibConst::Str(KtString::from(name)),
                        }))
                    }
                    _ => None,
                }
            }
            Expr::Call { callee, args }
                if args.is_empty()
                    && self.selected_role(expression)
                        == Some(SemanticCallRole::KotlinAnyToString) =>
            {
                let Expr::Member { receiver, .. } = self.context.file.expr(*callee) else {
                    return None;
                };
                let operand = self.evaluate_library(*receiver, None)?;
                let mut output = KtStringBuf::new();
                push_library_constant_string(&operand, &mut output)?;
                Some(EvaluatedConst::Value(LibraryConst {
                    ty,
                    value: LibConst::Str(output.finish()),
                }))
            }
            Expr::Call { callee, args }
                if let Some(operation) = self.selected_string_operation(expression) =>
            {
                let Expr::Member { receiver, .. } = self.context.file.expr(*callee) else {
                    return None;
                };
                let receiver = self.evaluate_library(*receiver, None)?;
                let argument = match args.as_slice() {
                    [] => None,
                    [argument] => Some(self.evaluate_library(*argument, None)?),
                    _ => return None,
                };
                evaluate_string_operation(operation, &receiver, argument.as_ref(), ty)
                    .map(EvaluatedConst::Value)
            }
            Expr::Call { callee, args } if args.is_empty() => {
                if let Some(operation) = selected_unary_numeric_operation(self.context, expression)
                {
                    let Expr::Member { receiver, .. } = self.context.file.expr(*callee) else {
                        return None;
                    };
                    if !self.context.file.language.intrinsic_const_evaluation {
                        return self.reject(expression, ConstantFailureKind::NonConstant);
                    }
                    let Some(operand) = self.evaluate_library(*receiver, None) else {
                        return if self.failure.get().is_none() {
                            let at = if operation == ConstUnaryNumeric::Conversion {
                                *receiver
                            } else {
                                expression
                            };
                            self.reject(at, ConstantFailureKind::NonConstant)
                        } else {
                            None
                        };
                    };
                    let value = crate::fir::library_constant_value(&operand);
                    let value = match operation {
                        ConstUnaryNumeric::Increment => {
                            crate::fir::numeric_step(&value, operand.ty, 1)
                        }
                        ConstUnaryNumeric::Decrement => {
                            crate::fir::numeric_step(&value, operand.ty, -1)
                        }
                        ConstUnaryNumeric::Conversion => {
                            crate::fir::convert_intrinsic_numeric(&value, operand.ty, ty)
                        }
                    }?;
                    return crate::fir::fir_constant_to_library_const(value, ty)
                        .map(EvaluatedConst::Value);
                }
                let Expr::Member { receiver, .. } = self.context.file.expr(*callee) else {
                    return None;
                };
                if let Some((SemanticCallRole::IntrinsicConstNumeric(operation), _)) = self
                    .context
                    .resolved_calls
                    .get(&expression)
                    .and_then(call_semantic_role)
                {
                    if !self.context.file.language.intrinsic_const_evaluation {
                        return self.reject(expression, ConstantFailureKind::NonConstant);
                    }
                    let operand = self.evaluate_library(*receiver, None)?;
                    let lhs = crate::fir::library_constant_value(&operand);
                    let value = crate::fir::evaluate_const_numeric_unary(
                        operation,
                        (&lhs, operand.ty),
                        ty.non_null(),
                    )?;
                    return crate::fir::fir_constant_to_library_const(value, ty)
                        .map(EvaluatedConst::Value);
                }
                // `a.unaryPlus()`, `a.unaryMinus()` and `b.not()` are the operators `+a`, `-a` and
                // `!b`: one unary rule serves both spellings.
                if let Some(operation) = self
                    .context
                    .resolved_calls
                    .get(&expression)
                    .and_then(selected_scalar_operation)
                {
                    let operator = match operation {
                        ScalarMemberOperation::Unary(PrimitiveUnaryIntrinsic::Identity) => {
                            UnOp::Plus
                        }
                        ScalarMemberOperation::Unary(PrimitiveUnaryIntrinsic::Negate) => UnOp::Neg,
                        ScalarMemberOperation::BooleanNot => UnOp::Not,
                        _ => return None,
                    };
                    let operand = self.evaluate_library(*receiver, None)?;
                    return evaluate_unary(operator, operand, ty).map(EvaluatedConst::Value);
                }
                let intrinsic = self
                    .context
                    .resolved_calls
                    .get(&expression)
                    .and_then(ResolvedCall::compiler_intrinsic)?;
                if matches!(intrinsic, CompilerIntrinsic::PrimitiveBitNot)
                    && ty.is_unsigned()
                    && !self.context.file.language.intrinsic_const_evaluation
                {
                    return self.reject(expression, ConstantFailureKind::NonConstant);
                }
                let operand = self.evaluate_library(*receiver, None)?;
                match intrinsic {
                    CompilerIntrinsic::NumericConversion => {
                        evaluate_numeric_conversion(operand, ty)
                    }
                    CompilerIntrinsic::PrimitiveBitNot => evaluate_bit_not(operand, ty),
                    _ => None,
                }
                .map(EvaluatedConst::Value)
            }
            Expr::Index { array, indices }
                if self
                    .context
                    .resolved_calls
                    .get(&expression)
                    .is_some_and(is_string_get) =>
            {
                let [index] = indices.as_slice() else {
                    return None;
                };
                let receiver = self.evaluate_library(*array, None)?;
                let index = self.evaluate_library(*index, None)?;
                self.string_index(expression, receiver, index, ty)
                    .map(EvaluatedConst::Value)
            }
            Expr::Call { callee, args } if args.len() == 1 => {
                let selected = self.context.resolved_calls.get(&expression)?;
                let Expr::Member { receiver, .. } = self.context.file.expr(*callee) else {
                    return None;
                };
                if let Some((role, intrinsic_const)) = call_semantic_role(selected) {
                    match role {
                        SemanticCallRole::IntrinsicConstNumeric(operation) => {
                            // Signed `floorDiv`/`mod` extensions carry `@IntrinsicConstEvaluation`
                            // and fold in `const val` without explicit feature enablement; unsigned
                            // members and unannotated `kotlin.experimental` extensions require it.
                            let requires_feature =
                                matches!(selected, ResolvedCall::Member(_)) || !intrinsic_const;
                            if requires_feature
                                && !self.context.file.language.intrinsic_const_evaluation
                            {
                                return self.reject(expression, ConstantFailureKind::NonConstant);
                            }
                            let receiver = self.evaluate_library(*receiver, None)?;
                            let argument = self.evaluate_library(args[0], None)?;
                            return fold_integer_operation(
                                &receiver.clone(),
                                &argument.clone(),
                                ty,
                                |ty| evaluate_const_numeric_call(operation, receiver, argument, ty),
                            )
                            .map(EvaluatedConst::Value);
                        }
                        SemanticCallRole::KotlinUnsignedCompareTo if intrinsic_const => {
                            if !self.context.file.language.intrinsic_const_evaluation {
                                return self.reject(expression, ConstantFailureKind::NonConstant);
                            }
                            let receiver = self.evaluate_library(*receiver, None)?;
                            let argument = self.evaluate_library(args[0], None)?;
                            return evaluate_const_numeric_call(
                                ConstNumericOperation::CompareTo,
                                receiver,
                                argument,
                                Ty::Int,
                            )
                            .map(EvaluatedConst::Value);
                        }
                        SemanticCallRole::KotlinAnyEquals
                            if intrinsic_const
                                || matches!(
                                    selected,
                                    ResolvedCall::Member(call)
                                        if call.receiver.non_null().is_unsigned()
                                ) =>
                        {
                            if !self.context.file.language.intrinsic_const_evaluation {
                                return self.reject(expression, ConstantFailureKind::NonConstant);
                            }
                            let receiver = self.evaluate_library(*receiver, None)?;
                            let Some(argument) = self.evaluate_library(args[0], None) else {
                                return if self.failure.get().is_none() {
                                    self.reject(args[0], ConstantFailureKind::NonConstant)
                                } else {
                                    None
                                };
                            };
                            let (lhs, rhs) = (
                                crate::fir::library_constant_value(&receiver),
                                crate::fir::library_constant_value(&argument),
                            );
                            return Some(EvaluatedConst::Value(boolean_constant(
                                crate::fir::constant_value_equals(
                                    (&lhs, receiver.ty),
                                    (&rhs, argument.ty),
                                ),
                            )));
                        }
                        _ => {}
                    }
                }
                // `a.plus(b)` is the operator `a + b`: one arithmetic rule serves both spellings.
                if let Some(operation) = selected_scalar_operation(selected) {
                    let receiver = self.evaluate_library(*receiver, None)?;
                    let argument = self.evaluate_library(args[0], None)?;
                    return match operation {
                        ScalarMemberOperation::Binary(operation) => {
                            fold_integer_operation(&receiver.clone(), &argument.clone(), ty, |ty| {
                                arithmetic_numeric(operation, receiver, argument, ty)
                            })
                        }
                        ScalarMemberOperation::Compare | ScalarMemberOperation::StringCompare => {
                            evaluate_compare_to(&receiver, &argument, ty)
                        }
                        ScalarMemberOperation::Unary(_) | ScalarMemberOperation::BooleanNot => None,
                    }
                    .map(EvaluatedConst::Value);
                }
                let intrinsic = if is_string_get(selected) {
                    None
                } else {
                    Some(selected.compiler_intrinsic()?)
                };
                if ty.is_unsigned()
                    && intrinsic.is_some()
                    && !self.context.file.language.intrinsic_const_evaluation
                {
                    return self.reject(expression, ConstantFailureKind::NonConstant);
                }
                let receiver = self.evaluate_library(*receiver, None)?;
                let argument = self.evaluate_library(args[0], None)?;
                match intrinsic {
                    Some(intrinsic) => {
                        fold_integer_operation(&receiver.clone(), &argument.clone(), ty, |ty| {
                            evaluate_primitive_intrinsic(intrinsic, receiver, argument, ty)
                        })
                    }
                    None => self.string_index(expression, receiver, argument, ty),
                }
                .map(EvaluatedConst::Value)
            }
            _ => None,
        }
    }

    fn string_index(
        &self,
        expression: ExprId,
        receiver: LibraryConst,
        index: LibraryConst,
        ty: Ty,
    ) -> Option<LibraryConst> {
        let LibConst::Str(text) = receiver.value else {
            return None;
        };
        match text.unit_at(i64::from(constant_i32(&index)?)) {
            Some(unit) => Some(LibraryConst {
                ty,
                value: LibConst::Int(i32::from(unit)),
            }),
            None => self.reject(expression, ConstantFailureKind::StringIndexOutOfBounds),
        }
    }

    fn reject<T>(&self, expression: ExprId, kind: ConstantFailureKind) -> Option<T> {
        self.failure.set(Some(ConstantFailure { expression, kind }));
        None
    }

    fn invokes_function_value(&self, expression: ExprId) -> bool {
        matches!(
            self.context.expr_lowers.get(&expression),
            Some(ExprLowering::Invoke { .. } | ExprLowering::ReceiverFnInvoke { .. })
        )
    }

    /// The string operation kotlinc's evaluator knows by name that the call at `expression`
    /// selected. Only `+IntrinsicConstEvaluation` makes one a constant.
    fn selected_string_operation(&self, expression: ExprId) -> Option<ConstStringOperation> {
        if !self.context.file.language.intrinsic_const_evaluation {
            return None;
        }
        match self.context.resolved_calls.get(&expression)? {
            ResolvedCall::Extension(call) => match call.callable.semantic_role {
                Some(SemanticCallRole::IntrinsicConstString(operation)) => Some(operation),
                _ => None,
            },
            _ => None,
        }
    }

    /// The selected declaration's name is constant when its dispatch receiver is absent or folds.
    /// The extension receiver still runs when ordinary runtime lowering replaces the reference.
    fn reference_name(&self, reference: ExprId) -> Option<&'a str> {
        let Expr::CallableRef { receiver, .. } = self.context.file.expr(reference) else {
            return None;
        };
        let lowering = self.context.expr_lowers.get(&reference)?;
        let selected = selected_reference_name(self.context.file, lowering)?;
        if binds_extension_receiver(lowering) {
            return Some(selected.name);
        }
        match selected.receiver {
            ReferenceReceiver::None => {}
            ReferenceReceiver::Value => {
                if let Some(receiver) = receiver {
                    self.evaluate(*receiver, None)?;
                }
            }
            ReferenceReceiver::Implicit => return None,
        }
        Some(selected.name)
    }

    fn evaluate_binary(
        &self,
        expression: ExprId,
        operation: BinOp,
        left: LibraryConst,
        right: LibraryConst,
        result_ty: Ty,
    ) -> Option<LibraryConst> {
        let operator = match operation {
            BinOp::Add => SyntheticOperatorCall::Plus,
            BinOp::Sub => SyntheticOperatorCall::Minus,
            BinOp::Mul => SyntheticOperatorCall::Times,
            BinOp::Div => SyntheticOperatorCall::Div,
            BinOp::Rem => SyntheticOperatorCall::Rem,
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => SyntheticOperatorCall::CompareTo,
            BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or | BinOp::RefEq | BinOp::RefNe => {
                return evaluate_non_call_binary(operation, left, right);
            }
        };
        if let Some((role, intrinsic_const)) = self
            .context
            .resolved_operator_calls
            .get(&(expression, operator))
            .and_then(|target| call_semantic_role(&target.call))
        {
            match role {
                SemanticCallRole::KotlinUnsignedCompareTo
                | SemanticCallRole::IntrinsicConstNumeric(ConstNumericOperation::CompareTo)
                    if intrinsic_const
                        && matches!(operation, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) =>
                {
                    if !self.context.file.language.intrinsic_const_evaluation {
                        return self.reject(expression, ConstantFailureKind::NonConstant);
                    }
                    let order = evaluate_const_numeric_call(
                        ConstNumericOperation::CompareTo,
                        left,
                        right,
                        Ty::Int,
                    )?;
                    let order = constant_i32(&order)?;
                    return Some(boolean_constant(match operation {
                        BinOp::Lt => order < 0,
                        BinOp::Le => order <= 0,
                        BinOp::Gt => order > 0,
                        BinOp::Ge => order >= 0,
                        _ => return None,
                    }));
                }
                SemanticCallRole::IntrinsicConstNumeric(const_op)
                    if intrinsic_const
                        && matches!(
                            (operation, const_op),
                            (BinOp::Add, ConstNumericOperation::Add)
                                | (BinOp::Sub, ConstNumericOperation::Subtract)
                                | (BinOp::Mul, ConstNumericOperation::Multiply)
                                | (BinOp::Div, ConstNumericOperation::Divide)
                                | (BinOp::Rem, ConstNumericOperation::Remainder)
                        ) =>
                {
                    if !self.context.file.language.intrinsic_const_evaluation {
                        return self.reject(expression, ConstantFailureKind::NonConstant);
                    }
                    return evaluate_const_numeric_call(const_op, left, right, result_ty);
                }
                _ => {}
            }
        }
        let selected_intrinsic = self.selected_intrinsic(expression, operator);
        if operation == BinOp::Add
            && result_ty.non_null() == Ty::String
            && matches!(
                selected_intrinsic,
                None | Some(Some(CompilerIntrinsic::StringPlus))
            )
        {
            return concatenate_constant_strings(&left, &right, result_ty);
        }
        if matches!(operation, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
            matches!(
                selected_intrinsic,
                None | Some(Some(CompilerIntrinsic::PrimitiveCompare))
            )
            .then_some(())?;
            return compare_numeric(operation, left, right);
        }
        let expected = match operation {
            BinOp::Add => PrimitiveBinaryIntrinsic::Add,
            BinOp::Sub => PrimitiveBinaryIntrinsic::Subtract,
            BinOp::Mul => PrimitiveBinaryIntrinsic::Multiply,
            BinOp::Div => PrimitiveBinaryIntrinsic::Divide,
            BinOp::Rem => PrimitiveBinaryIntrinsic::Remainder,
            _ => return None,
        };
        match selected_intrinsic {
            None => true,
            Some(Some(CompilerIntrinsic::PrimitiveBinary(operation, _))) => operation == expected,
            Some(Some(_)) | Some(None) => false,
        }
        .then_some(())?;
        arithmetic_numeric(expected, left, right, result_ty)
    }
}

/// The source declaration, if available, behind a selected ordinary property access.
/// Intrinsic properties are evaluated by their selected accessor instead. Java field metadata can
/// mark a read without a compile-time value. A usable value was already recorded by the checker
/// and consumed before classifying a read as ordinary.
pub(super) fn ordinary_property_declaration(
    lowering: &ExprLowering,
) -> Option<Option<crate::fir::DeclarationId>> {
    match lowering {
        ExprLowering::TopLevelPropertyGet(access)
        | ExprLowering::ExtensionPropertyGet { access } => {
            let property = &access.property;
            (!is_intrinsic_const(&property.getter.annotations))
                .then_some(property.stable_declaration)
        }
        ExprLowering::MemberPropertyRead {
            accessor: Some(accessor),
            ..
        } if is_intrinsic_const(&accessor.annotations) => None,
        ExprLowering::MemberPropertyRead {
            stable_declaration, ..
        }
        | ExprLowering::AssociatedPropertyRead {
            stable_declaration, ..
        }
        | ExprLowering::MemberExtensionPropertyRead {
            stable_declaration, ..
        } => Some(*stable_declaration),
        ExprLowering::ClassifierPropertyRead { .. } => Some(None),
        _ => None,
    }
}

fn is_character_factory(call: &super::ResolvedTopLevelCall) -> bool {
    crate::libraries::intrinsic_const_character::is_selected_character_factory(&call.callable)
}

/// The selected getter must be annotated and match the builtin's exact declaration signature.
pub(super) fn selected_intrinsic_property_operation(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
) -> Option<IntrinsicPropertyOperation> {
    let ExprLowering::MemberPropertyRead {
        accessor: Some(accessor),
        name,
        ..
    } = context.expr_lowers.get(&expression)?
    else {
        return None;
    };
    is_intrinsic_const(&accessor.annotations).then_some(())?;
    let SemanticCallableOwner::Classifier(owner) = accessor.declaration_owner? else {
        return None;
    };
    builtin_property_operation(&BuiltinMemberDeclaration {
        owner,
        name,
        params: accessor
            .declared_params
            .as_deref()
            .unwrap_or(&accessor.params),
        ret: accessor.declared_ret.unwrap_or(accessor.ret),
        is_property: true,
        is_operator: false,
        is_infix: false,
        annotations: &accessor.annotations,
    })
}

/// The builtin scalar operation `call` selected, read from the selected member's declaration.
pub(super) fn selected_scalar_operation(call: &ResolvedCall) -> Option<ScalarMemberOperation> {
    match call {
        ResolvedCall::Member(call) => {
            crate::libraries::intrinsic_const_numeric::selected_member_scalar(&call.member)
        }
        _ => None,
    }
}

pub(super) fn selected_unary_numeric_operation(
    context: CheckedConstantExpression<'_>,
    expression: ExprId,
) -> Option<ConstUnaryNumeric> {
    match context.resolved_calls.get(&expression)? {
        ResolvedCall::Member(call) => {
            crate::libraries::intrinsic_const_numeric::selected_member_unary(&call.member)
        }
        ResolvedCall::Extension(call) => {
            crate::libraries::intrinsic_const_numeric::selected_callable_unary(&call.callable)
        }
        _ => None,
    }
}

/// The entry `receiver` names directly, when `+IntrinsicConstEvaluation` makes its `name` a
/// constant. An entry read through any other value is not a constant expression.
pub(super) fn intrinsic_const_enum_entry<'a>(
    context: CheckedConstantExpression<'a>,
    receiver: ExprId,
) -> Option<&'a ResolvedEnumEntry> {
    context
        .file
        .language
        .intrinsic_const_evaluation
        .then(|| context.resolved_enum_entries.get(&receiver))
        .flatten()
}

/// Match the selected declaration; an extension named `get` is a different callable.
fn is_string_get(selected: &ResolvedCall) -> bool {
    matches!(selected, ResolvedCall::Member(call)
        if call.member.declaration_owner
            == Some(crate::types::SemanticCallableOwner::Classifier(crate::types::wk::string()))
            && call.member.name == "get"
            && call.member.params.as_slice() == [Ty::Int]
            && call.member.ret == Ty::Char)
}

/// The value of a `String` extension kotlinc's evaluator folds, over a constant receiver and the
/// constant argument of `trimMargin`, whose omitted prefix is the declaration's default.
fn evaluate_string_operation(
    operation: ConstStringOperation,
    receiver: &LibraryConst,
    argument: Option<&LibraryConst>,
    ty: Ty,
) -> Option<LibraryConst> {
    let LibConst::Str(text) = &receiver.value else {
        return None;
    };
    let value = match (operation, argument) {
        (ConstStringOperation::Uppercase, None) => kt_string::to_uppercase(text),
        (ConstStringOperation::Lowercase, None) => kt_string::to_lowercase(text),
        (ConstStringOperation::Trim, None) => kt_string::trim(text),
        (ConstStringOperation::TrimStart, None) => kt_string::trim_start(text),
        (ConstStringOperation::TrimEnd, None) => kt_string::trim_end(text),
        (ConstStringOperation::TrimIndent, None) => kt_string::trim_indent(text),
        (ConstStringOperation::TrimMargin, None) => {
            kt_string::trim_margin(text, &KtString::from(kt_string::DEFAULT_MARGIN_PREFIX))?
        }
        (ConstStringOperation::TrimMargin, Some(prefix)) => {
            let LibConst::Str(prefix) = &prefix.value else {
                return None;
            };
            kt_string::trim_margin(text, prefix)?
        }
        _ => return None,
    };
    Some(LibraryConst {
        ty,
        value: LibConst::Str(value),
    })
}

/// `constant` with a NaN replaced by its type's canonical NaN (`Float.NaN`, `Double.NaN`).
fn canonical_nan(constant: LibraryConst) -> LibraryConst {
    let value = match constant.value {
        LibConst::Float(value) if value.is_nan() => LibConst::Float(f32::NAN),
        LibConst::Double(value) if value.is_nan() => LibConst::Double(f64::NAN),
        value => value,
    };
    LibraryConst { value, ..constant }
}

fn call_semantic_role(call: &ResolvedCall) -> Option<(SemanticCallRole, bool)> {
    match call {
        ResolvedCall::Member(call) => call
            .member
            .semantic_role
            .map(|role| (role, is_intrinsic_const(&call.member.annotations))),
        ResolvedCall::Extension(call) => call
            .callable
            .semantic_role
            .map(|role| (role, is_intrinsic_const(&call.callable.annotations))),
        _ => None,
    }
}

fn evaluate_const_numeric_call(
    operation: ConstNumericOperation,
    receiver: LibraryConst,
    argument: LibraryConst,
    result_ty: Ty,
) -> Option<LibraryConst> {
    let target_ty = if operation == ConstNumericOperation::CompareTo {
        Ty::Int
    } else {
        result_ty.non_null()
    };
    let lhs = crate::fir::library_constant_value(&receiver);
    let rhs = crate::fir::library_constant_value(&argument);
    let value = crate::fir::evaluate_const_numeric(
        operation,
        (&lhs, receiver.ty),
        (&rhs, argument.ty),
        target_ty,
    )?;
    crate::fir::fir_constant_to_library_const(
        value,
        if operation == ConstNumericOperation::CompareTo {
            Ty::Int
        } else {
            result_ty
        },
    )
}

fn evaluate_primitive_intrinsic(
    intrinsic: CompilerIntrinsic,
    receiver: LibraryConst,
    argument: LibraryConst,
    ty: Ty,
) -> Option<LibraryConst> {
    let value = match (ty.non_null(), intrinsic) {
        (Ty::Int | Ty::UInt | Ty::Boolean, CompilerIntrinsic::PrimitiveBitAnd) => {
            LibConst::Int(constant_i32(&receiver)? & constant_i32(&argument)?)
        }
        (Ty::Int | Ty::UInt | Ty::Boolean, CompilerIntrinsic::PrimitiveBitOr) => {
            LibConst::Int(constant_i32(&receiver)? | constant_i32(&argument)?)
        }
        (Ty::Int | Ty::UInt | Ty::Boolean, CompilerIntrinsic::PrimitiveBitXor) => {
            LibConst::Int(constant_i32(&receiver)? ^ constant_i32(&argument)?)
        }
        (Ty::Long | Ty::ULong, CompilerIntrinsic::PrimitiveBitAnd) => {
            LibConst::Long(constant_i64(&receiver)? & constant_i64(&argument)?)
        }
        (Ty::Long | Ty::ULong, CompilerIntrinsic::PrimitiveBitOr) => {
            LibConst::Long(constant_i64(&receiver)? | constant_i64(&argument)?)
        }
        (Ty::Long | Ty::ULong, CompilerIntrinsic::PrimitiveBitXor) => {
            LibConst::Long(constant_i64(&receiver)? ^ constant_i64(&argument)?)
        }
        (Ty::Int | Ty::UInt, CompilerIntrinsic::PrimitiveShiftLeft) => {
            LibConst::Int(constant_i32(&receiver)?.wrapping_shl(constant_i32(&argument)? as u32))
        }
        (Ty::Int, CompilerIntrinsic::PrimitiveShiftRight) => {
            LibConst::Int(constant_i32(&receiver)?.wrapping_shr(constant_i32(&argument)? as u32))
        }
        (Ty::Int | Ty::UInt, CompilerIntrinsic::PrimitiveUnsignedShiftRight) => LibConst::Int(
            (constant_i32(&receiver)? as u32).wrapping_shr(constant_i32(&argument)? as u32) as i32,
        ),
        (Ty::Long | Ty::ULong, CompilerIntrinsic::PrimitiveShiftLeft) => {
            LibConst::Long(constant_i64(&receiver)?.wrapping_shl(constant_i32(&argument)? as u32))
        }
        (Ty::Long, CompilerIntrinsic::PrimitiveShiftRight) => {
            LibConst::Long(constant_i64(&receiver)?.wrapping_shr(constant_i32(&argument)? as u32))
        }
        (Ty::String, CompilerIntrinsic::StringPlus) => {
            return concatenate_constant_strings(&receiver, &argument, ty);
        }
        (Ty::Long | Ty::ULong, CompilerIntrinsic::PrimitiveUnsignedShiftRight) => LibConst::Long(
            (constant_i64(&receiver)? as u64).wrapping_shr(constant_i32(&argument)? as u32) as i64,
        ),
        _ => return None,
    };
    Some(LibraryConst { ty, value })
}

/// `compareTo` of two builtin scalar or `String` constants, through the one definition the
/// lowering fold shares.
fn evaluate_compare_to(
    receiver: &LibraryConst,
    argument: &LibraryConst,
    ty: Ty,
) -> Option<LibraryConst> {
    let (left, right) = (
        crate::fir::library_constant_value(receiver),
        crate::fir::library_constant_value(argument),
    );
    let order = match (&left, &right) {
        (crate::fir::FirConstant::String(left), crate::fir::FirConstant::String(right)) => {
            i32::try_from(crate::fir::string_compare_to(left, right)?).ok()?
        }
        _ => crate::fir::scalar_compare_to(&left, receiver.ty, &right, argument.ty)? as i32,
    };
    Some(LibraryConst {
        ty,
        value: LibConst::Int(order),
    })
}

fn evaluate_bit_not(operand: LibraryConst, ty: Ty) -> Option<LibraryConst> {
    let value = match ty.non_null() {
        Ty::Int | Ty::UInt => LibConst::Int(!constant_i32(&operand)?),
        Ty::Long | Ty::ULong => LibConst::Long(!constant_i64(&operand)?),
        _ => return None,
    };
    Some(LibraryConst { ty, value })
}

/// Fold a binary integer operation whose result is wanted as `ty`. Two `Int` operands produce an
/// `Int` even where the whole expression is declared `Long`: kotlinc computes `100000 * 100000` at
/// `Int` width, overflow included, and widens the result.
fn fold_integer_operation(
    left: &LibraryConst,
    right: &LibraryConst,
    ty: Ty,
    fold: impl FnOnce(Ty) -> Option<LibraryConst>,
) -> Option<LibraryConst> {
    let int_operands = [left, right].iter().all(|operand| {
        matches!(operand.value, LibConst::Int(_)) && operand.ty.non_null() == Ty::Int
    });
    if ty.non_null() != Ty::Long || !int_operands {
        return fold(ty);
    }
    let result = fold(Ty::Int)?;
    let LibConst::Int(value) = result.value else {
        return None;
    };
    Some(LibraryConst {
        ty,
        value: LibConst::Long(i64::from(value)),
    })
}

fn retype_constant(mut constant: LibraryConst, ty: Ty) -> Option<LibraryConst> {
    let ty = ty.canonical_semantic();
    match (&constant.value, ty.non_null()) {
        (LibConst::Int(_), Ty::Boolean | Ty::Byte | Ty::Short | Ty::Int | Ty::Char)
        | (LibConst::Int(_), Ty::UByte | Ty::UShort | Ty::UInt)
        | (LibConst::Long(_), Ty::Long | Ty::ULong)
        | (LibConst::Float(_), Ty::Float)
        | (LibConst::Double(_), Ty::Double)
        | (LibConst::Str(_), Ty::String) => {
            constant.ty = ty;
            Some(constant)
        }
        _ => None,
    }
}

fn evaluate_unary(operation: UnOp, operand: LibraryConst, ty: Ty) -> Option<LibraryConst> {
    let value = match (operation, operand.value) {
        (
            UnOp::Plus,
            value @ (LibConst::Int(_)
            | LibConst::Long(_)
            | LibConst::Float(_)
            | LibConst::Double(_)),
        ) => value,
        (UnOp::Neg, LibConst::Int(value)) => LibConst::Int(value.wrapping_neg()),
        (UnOp::Neg, LibConst::Long(value)) => LibConst::Long(value.wrapping_neg()),
        (UnOp::Neg, LibConst::Float(value)) => LibConst::Float(-value),
        (UnOp::Neg, LibConst::Double(value)) => LibConst::Double(-value),
        (UnOp::Not, LibConst::Int(value)) if operand.ty.non_null() == Ty::Boolean => {
            LibConst::Int(i32::from(value == 0))
        }
        _ => return None,
    };
    // An integer operand is negated at its own width, then widened to a Long result type: kotlinc
    // folds `-(1 shl 31)` declared Long to -2147483648.
    let value = match (value, ty.non_null()) {
        (LibConst::Int(value), Ty::Long) => LibConst::Long(i64::from(value)),
        (value, _) => value,
    };
    Some(LibraryConst { ty, value })
}

fn evaluate_numeric_conversion(operand: LibraryConst, ty: Ty) -> Option<LibraryConst> {
    let target = ty.non_null();
    let value = match target {
        Ty::Byte | Ty::Short | Ty::Int | Ty::Char | Ty::UByte | Ty::UShort | Ty::UInt => {
            let value = match operand.value {
                LibConst::Int(value) => value,
                LibConst::Long(value) => value as i32,
                LibConst::Float(value) => value as i32,
                LibConst::Double(value) => value as i32,
                LibConst::Str(_) => return None,
            };
            LibConst::Int(match target {
                Ty::Byte | Ty::UByte => i32::from(value as i8),
                Ty::Short | Ty::UShort => i32::from(value as i16),
                Ty::Char => i32::from(value as u16),
                Ty::Int | Ty::UInt => value,
                _ => unreachable!("guard admits only 32-bit constant representations"),
            })
        }
        Ty::Long | Ty::ULong => LibConst::Long(match operand.value {
            LibConst::Int(value) => i64::from(value),
            LibConst::Long(value) => value,
            LibConst::Float(value) => value as i64,
            LibConst::Double(value) => value as i64,
            LibConst::Str(_) => return None,
        }),
        Ty::Float => LibConst::Float(match operand.value {
            LibConst::Int(value) => value as f32,
            LibConst::Long(value) => value as f32,
            LibConst::Float(value) => value,
            LibConst::Double(value) => value as f32,
            LibConst::Str(_) => return None,
        }),
        Ty::Double => LibConst::Double(match operand.value {
            LibConst::Int(value) => f64::from(value),
            LibConst::Long(value) => value as f64,
            LibConst::Float(value) => f64::from(value),
            LibConst::Double(value) => value,
            LibConst::Str(_) => return None,
        }),
        _ => return None,
    };
    Some(LibraryConst { ty, value })
}

fn arithmetic_numeric(
    operation: PrimitiveBinaryIntrinsic,
    left: LibraryConst,
    right: LibraryConst,
    ty: Ty,
) -> Option<LibraryConst> {
    let target = ty.non_null();
    let value = match target {
        Ty::Byte | Ty::Short | Ty::Int | Ty::Char | Ty::UByte | Ty::UShort | Ty::UInt => {
            let left = constant_i32(&left)?;
            let right = constant_i32(&right)?;
            LibConst::Int(match operation {
                PrimitiveBinaryIntrinsic::Add => left.wrapping_add(right),
                PrimitiveBinaryIntrinsic::Subtract => left.wrapping_sub(right),
                PrimitiveBinaryIntrinsic::Multiply => left.wrapping_mul(right),
                PrimitiveBinaryIntrinsic::Divide if target == Ty::UInt => {
                    (left as u32).checked_div(right as u32)? as i32
                }
                PrimitiveBinaryIntrinsic::Remainder if target == Ty::UInt => {
                    (left as u32).checked_rem(right as u32)? as i32
                }
                PrimitiveBinaryIntrinsic::Divide => left
                    .checked_div(right)
                    .or_else(|| (left == i32::MIN && right == -1).then_some(i32::MIN))?,
                PrimitiveBinaryIntrinsic::Remainder => left
                    .checked_rem(right)
                    .or_else(|| (left == i32::MIN && right == -1).then_some(0))?,
            })
        }
        Ty::Long | Ty::ULong => {
            let left = constant_i64(&left)?;
            let right = constant_i64(&right)?;
            LibConst::Long(match operation {
                PrimitiveBinaryIntrinsic::Add => left.wrapping_add(right),
                PrimitiveBinaryIntrinsic::Subtract => left.wrapping_sub(right),
                PrimitiveBinaryIntrinsic::Multiply => left.wrapping_mul(right),
                PrimitiveBinaryIntrinsic::Divide if target == Ty::ULong => {
                    (left as u64).checked_div(right as u64)? as i64
                }
                PrimitiveBinaryIntrinsic::Remainder if target == Ty::ULong => {
                    (left as u64).checked_rem(right as u64)? as i64
                }
                PrimitiveBinaryIntrinsic::Divide => left
                    .checked_div(right)
                    .or_else(|| (left == i64::MIN && right == -1).then_some(i64::MIN))?,
                PrimitiveBinaryIntrinsic::Remainder => left
                    .checked_rem(right)
                    .or_else(|| (left == i64::MIN && right == -1).then_some(0))?,
            })
        }
        Ty::Float => {
            let left = constant_f32(&left)?;
            let right = constant_f32(&right)?;
            LibConst::Float(match operation {
                PrimitiveBinaryIntrinsic::Add => left + right,
                PrimitiveBinaryIntrinsic::Subtract => left - right,
                PrimitiveBinaryIntrinsic::Multiply => left * right,
                PrimitiveBinaryIntrinsic::Divide => left / right,
                PrimitiveBinaryIntrinsic::Remainder => left % right,
            })
        }
        Ty::Double => {
            let left = constant_f64(&left)?;
            let right = constant_f64(&right)?;
            LibConst::Double(match operation {
                PrimitiveBinaryIntrinsic::Add => left + right,
                PrimitiveBinaryIntrinsic::Subtract => left - right,
                PrimitiveBinaryIntrinsic::Multiply => left * right,
                PrimitiveBinaryIntrinsic::Divide => left / right,
                PrimitiveBinaryIntrinsic::Remainder => left % right,
            })
        }
        _ => return None,
    };
    Some(LibraryConst { ty, value })
}

fn compare_numeric(
    operation: BinOp,
    left: LibraryConst,
    right: LibraryConst,
) -> Option<LibraryConst> {
    let left_val = crate::fir::library_constant_value(&left);
    let right_val = crate::fir::library_constant_value(&right);
    let order = crate::fir::scalar_compare_to(&left_val, left.ty, &right_val, right.ty)?;
    let value = match operation {
        BinOp::Lt => order.is_lt(),
        BinOp::Le => order.is_le(),
        BinOp::Gt => order.is_gt(),
        BinOp::Ge => order.is_ge(),
        _ => return None,
    };
    Some(boolean_constant(value))
}

fn evaluate_non_call_binary(
    operation: BinOp,
    left: LibraryConst,
    right: LibraryConst,
) -> Option<LibraryConst> {
    match operation {
        BinOp::And | BinOp::Or
            if left.ty.non_null() == Ty::Boolean && right.ty.non_null() == Ty::Boolean =>
        {
            let left = constant_i32(&left)? != 0;
            let right = constant_i32(&right)? != 0;
            Some(boolean_constant(if operation == BinOp::And {
                left && right
            } else {
                left || right
            }))
        }
        BinOp::Eq | BinOp::Ne => {
            let equal = if left.ty.non_null().is_unsigned() && right.ty.non_null().is_unsigned() {
                let lhs = crate::fir::library_constant_value(&left);
                let rhs = crate::fir::library_constant_value(&right);
                crate::fir::unsigned_constant(&lhs, left.ty)?
                    == crate::fir::unsigned_constant(&rhs, right.ty)?
            } else {
                left.value == right.value
            };
            Some(boolean_constant(if operation == BinOp::Eq {
                equal
            } else {
                !equal
            }))
        }
        _ => None,
    }
}

fn boolean_constant(value: bool) -> LibraryConst {
    LibraryConst {
        ty: Ty::Boolean,
        value: LibConst::Int(i32::from(value)),
    }
}

fn constant_i32(constant: &LibraryConst) -> Option<i32> {
    match constant.value {
        LibConst::Int(value) => Some(value),
        _ => None,
    }
}

fn constant_i64(constant: &LibraryConst) -> Option<i64> {
    match constant.value {
        LibConst::Int(value) => Some(i64::from(value)),
        LibConst::Long(value) => Some(value),
        _ => None,
    }
}

fn constant_f32(constant: &LibraryConst) -> Option<f32> {
    match constant.value {
        LibConst::Int(value) => Some(value as f32),
        LibConst::Long(value) => Some(value as f32),
        LibConst::Float(value) => Some(value),
        _ => None,
    }
}

fn constant_f64(constant: &LibraryConst) -> Option<f64> {
    match constant.value {
        LibConst::Int(value) => Some(f64::from(value)),
        LibConst::Long(value) => Some(value as f64),
        LibConst::Float(value) => Some(f64::from(value)),
        LibConst::Double(value) => Some(value),
        _ => None,
    }
}

/// Append `constant`'s `toString()` text through the operation body folding shares.
fn push_library_constant_string(constant: &LibraryConst, output: &mut KtStringBuf) -> Option<()> {
    crate::fir::push_constant_text(
        &crate::fir::library_constant_value(constant),
        constant.ty,
        output,
    )
}

fn push_constant_string(constant: &EvaluatedConst, output: &mut KtStringBuf) -> Option<()> {
    match constant {
        EvaluatedConst::Value(constant) => push_library_constant_string(constant, output),
        EvaluatedConst::Null => {
            crate::fir::push_constant_text(&crate::fir::FirConstant::Null, Ty::Null, output)
        }
    }
}

fn concatenate_constant_strings(
    left: &LibraryConst,
    right: &LibraryConst,
    result_ty: Ty,
) -> Option<LibraryConst> {
    let mut output = KtStringBuf::new();
    push_library_constant_string(left, &mut output)?;
    push_library_constant_string(right, &mut output)?;
    Some(LibraryConst {
        ty: result_ty,
        value: LibConst::Str(output.finish()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_extraction_remains_narrow() {
        let file = crate::frontend::parse_source(
            "val ordinary = 2 + 2",
            &crate::features::LangFeatures::new(),
            &mut crate::diag::DiagSink::new(),
        );
        let crate::ast::Decl::Property(property) = file.decl(file.decls[0]) else {
            panic!("property declaration")
        };
        assert!(source_literal_constant(&file, property.init.unwrap(), Ty::Int).is_none());
    }

    #[test]
    fn an_integer_literal_declared_long_is_a_long_constant() {
        let file = crate::frontend::parse_source(
            "const val a: Long = 60\nconst val b: Long = -60",
            &crate::features::LangFeatures::new(),
            &mut crate::diag::DiagSink::new(),
        );
        let values: Vec<_> = file
            .decls
            .iter()
            .map(|&decl| {
                let crate::ast::Decl::Property(property) = file.decl(decl) else {
                    panic!("property declaration")
                };
                source_literal_constant(&file, property.init.unwrap(), Ty::Long)
            })
            .collect();
        let long = |value| {
            Some(LibraryConst {
                ty: Ty::Long,
                value: LibConst::Long(value),
            })
        };
        assert_eq!(values, vec![long(60), long(-60)]);
    }

    #[test]
    fn a_unary_operator_widens_its_integer_result_to_a_long() {
        let int = |value| LibraryConst {
            ty: Ty::Int,
            value: LibConst::Int(value),
        };
        let long = |value| {
            Some(LibraryConst {
                ty: Ty::Long,
                value: LibConst::Long(value),
            })
        };
        assert_eq!(evaluate_unary(UnOp::Neg, int(61), Ty::Long), long(-61));
        assert_eq!(evaluate_unary(UnOp::Plus, int(6), Ty::Long), long(6));
        assert_eq!(
            evaluate_unary(UnOp::Neg, int(i32::MIN), Ty::Long),
            long(i64::from(i32::MIN))
        );
    }

    #[test]
    fn numeric_constant_conversion_uses_kotlin_narrowing() {
        assert_eq!(
            evaluate_numeric_conversion(
                LibraryConst {
                    ty: Ty::Int,
                    value: LibConst::Int(0x1_0002),
                },
                Ty::Short,
            ),
            Some(LibraryConst {
                ty: Ty::Short,
                value: LibConst::Int(2),
            }),
        );
        assert_eq!(
            evaluate_numeric_conversion(
                LibraryConst {
                    ty: Ty::Double,
                    value: LibConst::Double(2.75),
                },
                Ty::Float,
            ),
            Some(LibraryConst {
                ty: Ty::Float,
                value: LibConst::Float(2.75),
            }),
        );
    }

    #[test]
    fn null_template_part_and_string_concatenation_render_consistently() {
        let mut rendered = KtStringBuf::new();
        push_constant_string(&EvaluatedConst::Null, &mut rendered).expect("render null");
        assert_eq!(rendered.finish().as_str(), Some("null"));

        let prefix = LibraryConst {
            ty: Ty::String,
            value: LibConst::Str(KtString::from("123")),
        };
        let suffix = LibraryConst {
            ty: Ty::String,
            value: LibConst::Str(KtString::from("other")),
        };
        let one = LibraryConst {
            ty: Ty::Int,
            value: LibConst::Int(1),
        };
        assert_eq!(
            concatenate_constant_strings(&prefix, &suffix, Ty::String),
            Some(LibraryConst {
                ty: Ty::String,
                value: LibConst::Str(KtString::from("123other")),
            })
        );
        assert_eq!(
            concatenate_constant_strings(&prefix, &one, Ty::String),
            Some(LibraryConst {
                ty: Ty::String,
                value: LibConst::Str(KtString::from("1231")),
            })
        );
    }

    #[test]
    fn unsigned_bitwise_and_shift_intrinsics_fold() {
        let uint = |value: u32| LibraryConst {
            ty: Ty::UInt,
            value: LibConst::Int(value as i32),
        };
        let ulong = |value: u64| LibraryConst {
            ty: Ty::ULong,
            value: LibConst::Long(value as i64),
        };
        let int = |value: i32| LibraryConst {
            ty: Ty::Int,
            value: LibConst::Int(value),
        };
        assert_eq!(evaluate_bit_not(uint(0), Ty::UInt), Some(uint(u32::MAX)));
        assert_eq!(evaluate_bit_not(ulong(1), Ty::ULong), Some(ulong(!1u64)));
        assert_eq!(
            evaluate_primitive_intrinsic(
                CompilerIntrinsic::PrimitiveShiftLeft,
                uint(1),
                int(63),
                Ty::UInt
            ),
            Some(uint(1u32 << 31))
        );
        assert_eq!(
            evaluate_primitive_intrinsic(
                CompilerIntrinsic::PrimitiveUnsignedShiftRight,
                uint(u32::MAX),
                int(1),
                Ty::UInt
            ),
            Some(uint(u32::MAX >> 1))
        );
        assert_eq!(
            evaluate_primitive_intrinsic(
                CompilerIntrinsic::PrimitiveUnsignedShiftRight,
                ulong(u64::MAX),
                int(127),
                Ty::ULong
            ),
            Some(ulong(1))
        );
    }

    #[test]
    fn unsigned_non_call_equality_compares_at_declared_width() {
        let ubyte = |value: i32| LibraryConst {
            ty: Ty::UByte,
            value: LibConst::Int(value),
        };
        let uint = |value: u32| LibraryConst {
            ty: Ty::UInt,
            value: LibConst::Int(value as i32),
        };
        assert_eq!(
            evaluate_non_call_binary(BinOp::Eq, ubyte(255), ubyte(-1)),
            Some(boolean_constant(true))
        );
        assert_eq!(
            evaluate_non_call_binary(BinOp::Ne, ubyte(255), uint(255)),
            Some(boolean_constant(false))
        );
        assert_eq!(
            evaluate_non_call_binary(BinOp::Eq, ubyte(1), uint(2)),
            Some(boolean_constant(false))
        );
    }
}
