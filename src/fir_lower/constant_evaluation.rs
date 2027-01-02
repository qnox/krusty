//! Compile-time evaluation of checked operations whose operands are constants.
//!
//! This is kotlinc's `ConstEvaluationLowering` in `EvaluationMode.OnlyIntrinsicConst` over the
//! operations checked FIR publishes. kotlinc folds a call to a declaration marked
//! `@IntrinsicConstEvaluation`, and the language operators `==`, `<`, `<=`, `>`, `>=`, `&&` and `||`,
//! once every argument is a constant, and it merges the constant arguments of a string template.
//! The checker publishes exactly those builtin declarations as typed operations (`Binary`,
//! `Unary`, a numeric conversion, a `String` intrinsic), or, for a builtin's `toString`, `equals`
//! and `compareTo`, as an external call it marks intrinsic-const with the override role naming the
//! operation. A read of `String.length` or `Enum.name` stays an ordinary dependency property read
//! whose getter carries the provider's role. Evaluation reads only those facts and the checked types; it never selects a
//! declaration or inspects a source spelling.
//!
//! An operation kotlinc's interpreter would reject is left alone: an integer division by zero or a
//! referential comparison.

use crate::fx_hash::{HashMap, HashSet};

use crate::kt_string::{KtString, KtStringBuf};
use crate::types::{SemanticCallRole, Ty};

mod numeric_operations;

use super::string_concatenation::ConcatenationPart;
use crate::fir::{
    FirBinaryOperation, FirBody, FirCallArgument, FirCallTarget, FirConstant, FirConversion,
    FirConversionKind, FirExpr, FirExprId, FirExprKind, FirIntrinsic, FirPropertyDispatch,
    FirPropertyTarget, FirReceiver, FirUnaryOperation,
};

/// A constant value together with the type it has as a value, before any widening to a nullable
/// or supertype slot the checker placed it in.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EvaluatedConstant {
    pub(super) value: FirConstant,
    pub(super) ty: Ty,
}

impl EvaluatedConstant {
    fn is_nan(&self) -> bool {
        match self.value {
            FirConstant::Float(value) => value.is_nan(),
            FirConstant::Double(value) => value.is_nan(),
            _ => false,
        }
    }
}

/// One argument of a folded string concatenation.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum TemplateRun {
    /// Neighbouring constants folded into one literal. `source` is the first constant in the run:
    /// kotlinc marks the folded literal on that part's line, not on a later constant absorbed into it.
    Constant {
        value: FirConstant,
        source: FirExprId,
    },
    Part(ConcatenationPart),
}

/// Memoized constant values of one checked body's expressions.
///
/// Lowering asks for the value of each operation it reaches, outermost first, so a subtree whose
/// root is not constant is asked again for each of its operations; the memo keeps that linear.
///
/// An expression bound to a runtime temporary is opaque from then on: it has no value and no
/// structure an operation reading it can fold through.
pub(super) struct ConstantEvaluation {
    values: HashMap<FirExprId, Option<EvaluatedConstant>>,
    temporaries: HashSet<FirExprId>,
    /// Strings built over `null`: constants of their own concatenation, but no operand for any
    /// other operation, as kotlinc's interpreter does not evaluate them.
    null_strings: HashSet<FirExprId>,
    depth: u32,
    text: ConstantText,
    /// Whether an operation whose floating result is NaN folds to that constant.
    folds_nan_results: bool,
    folds_nan_operands: bool,
    folds_string_length: bool,
    folds_inlined_conversions: bool,
    folds_numeric_steps: bool,
    folds_template_and_trailing_null_strings: bool,
}

/// Which constants folding renders as text. A constant it does not render stays a value that the
/// target converts to text at run time, and every operation over that text stays a run-time one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ConstantText {
    /// Whether a `Float` or `Double` constant is rendered (see
    /// [`crate::ir::IrFile::floating_point_text_at_run_time`]).
    floating_point: bool,
}

impl ConstantText {
    /// Append a constant's `toString()` text, or answer `None` for a constant this text leaves to
    /// the run time.
    fn push(self, constant: &EvaluatedConstant, text: &mut KtStringBuf) -> Option<()> {
        if !self.floating_point
            && matches!(
                constant.value,
                FirConstant::Float(_) | FirConstant::Double(_)
            )
        {
            return None;
        }
        crate::fir::push_constant_text(&constant.value, constant.ty, text)
    }
}

/// How many nested evaluations run between checks that the stack can take more.
const STACK_CHECK_INTERVAL: u32 = 64;

impl ConstantEvaluation {
    pub(super) fn for_body(ir: &crate::ir::IrFile) -> Self {
        Self::new(
            !ir.floating_point_text_at_run_time,
            ir.folds_nan_results(),
            ir.folds_nan_operands(),
            !ir.string_length_at_run_time,
            ir.folds_inlined_conversions(),
            ir.folds_numeric_steps(),
            ir.folds_template_and_trailing_null_strings(),
        )
    }

    pub(super) fn for_const_initializer() -> Self {
        Self::new(true, true, true, true, true, true, false)
    }

    fn new(
        floating_point_text: bool,
        folds_nan_results: bool,
        folds_nan_operands: bool,
        folds_string_length: bool,
        folds_inlined_conversions: bool,
        folds_numeric_steps: bool,
        folds_template_and_trailing_null_strings: bool,
    ) -> Self {
        Self {
            values: HashMap::default(),
            temporaries: HashSet::default(),
            null_strings: HashSet::default(),
            depth: 0,
            text: ConstantText {
                floating_point: floating_point_text,
            },
            folds_nan_results,
            folds_nan_operands,
            folds_string_length,
            folds_inlined_conversions,
            folds_numeric_steps,
            folds_template_and_trailing_null_strings,
        }
    }

    /// The constant `expression` evaluates to, when it is an operation kotlinc folds and every
    /// operand is itself constant. A literal is not an operation and yields `None`.
    pub(super) fn fold(
        &mut self,
        body: &FirBody,
        expression: FirExprId,
    ) -> Option<EvaluatedConstant> {
        let kind = &body.expr(expression)?.kind;
        let operation = match kind {
            FirExprKind::Unary { .. }
            | FirExprKind::Binary { .. }
            | FirExprKind::Equality { .. }
            | FirExprKind::StringTemplate(_)
            | FirExprKind::Call(_)
            | FirExprKind::ComparisonCall { .. } => true,
            // A read of a property whose getter has a const-evaluable role (`"a".length`).
            FirExprKind::PropertyRead {
                target:
                    FirPropertyTarget::External {
                        semantic_role: Some(_),
                        ..
                    },
                ..
            } => true,
            // An explicit conversion call (`300.toByte()`) is intrinsic-const; an implicit widening
            // (`d + 1.0F`) is not a call kotlinc evaluates and keeps its runtime widening.
            FirExprKind::ImplicitConversion { conversion, .. } => {
                matches!(conversion.kind, FirConversionKind::NumericConversion { .. })
            }
            _ => false,
        };
        if !operation {
            return None;
        }
        let constant = self.evaluate(body, expression)?;
        // The folded value replaces the whole expression, so it must already have the
        // expression's own type; a constant seen through a widening keeps its narrower type and
        // is folded at the operation inside instead.
        (constant.ty == body.expr(expression)?.ty.get().canonical_semantic()).then_some(constant)
    }

    /// Fold a checker-selected conversion carried by an expression edge. Numeric constant
    /// conversions are intrinsic-const just like an explicit conversion node; a plain numeric
    /// widening remains a runtime conversion.
    pub(super) fn fold_conversion(
        &mut self,
        body: &FirBody,
        expression: FirExprId,
        conversion: FirConversion,
    ) -> Option<EvaluatedConstant> {
        let FirConversionKind::NumericConversion { to } = conversion.kind else {
            return None;
        };
        if !self.folds_conversion(body, conversion) {
            return None;
        }
        let constant = self.evaluate(body, expression)?;
        let converted = self.convert_numeric_operand(constant, conversion)?;
        (converted.ty == to.get().canonical_semantic()).then_some(converted)
    }

    /// Bind `expression` to the runtime temporary that holds its value from here on, so no
    /// operation reading it folds. A safe call's selector reads its receiver through such a
    /// temporary: kotlinc's `"123456"?.get(0)` calls `charAt` on the temporary rather than folding
    /// `'1'`, even though the receiver itself is a constant (and is folded as the temporary's
    /// initializer, which lowering has already emitted by the time the receiver is bound).
    pub(super) fn bind_temporary(&mut self, expression: FirExprId) {
        self.temporaries.insert(expression);
    }

    /// The checked node an operation reads as its operand, unless the operand is bound to a
    /// runtime temporary. Every fold that inspects an operand's shape rather than its value
    /// (`Enum.name` on a direct entry) reads it through here, so a temporary hides the shape just
    /// as it hides the value.
    fn operand<'body>(&self, body: &'body FirBody, operand: FirExprId) -> Option<&'body FirExpr> {
        if self.temporaries.contains(&operand) {
            return None;
        }
        body.expr(operand)
    }

    /// A flattened concatenation's parts with each run of constant parts merged into one
    /// `String` constant, as kotlinc folds a string concatenation whose neighbouring arguments
    /// are constants or operations over constants.
    pub(super) fn template_runs(
        &mut self,
        body: &FirBody,
        parts: &[ConcatenationPart],
    ) -> Vec<TemplateRun> {
        let mut runs = Vec::with_capacity(parts.len());
        let mut run: Option<(FirExprId, KtStringBuf)> = None;
        for &part in parts {
            let text = self.evaluate(body, part.value).and_then(|constant| {
                let mut text = KtStringBuf::new();
                self.text.push(&constant, &mut text)?;
                Some(text.finish())
            });
            match text {
                Some(text) => {
                    let entry = run.get_or_insert_with(|| (part.value, KtStringBuf::new()));
                    entry.1.push_kt(&text);
                }
                None => {
                    if let Some((source, text)) = run.take() {
                        runs.push(TemplateRun::Constant {
                            value: FirConstant::String(text.finish()),
                            source,
                        });
                    }
                    runs.push(TemplateRun::Part(part));
                }
            }
        }
        if let Some((source, text)) = run {
            runs.push(TemplateRun::Constant {
                value: FirConstant::String(text.finish()),
                source,
            });
        }
        runs
    }

    /// The constant `expression` stands for, a literal included.
    pub(super) fn value(
        &mut self,
        body: &FirBody,
        expression: FirExprId,
    ) -> Option<EvaluatedConstant> {
        self.evaluate(body, expression)
    }

    /// The text of the constants `expressions` stand for, one after another, as one `String`.
    pub(super) fn joined_text(
        &mut self,
        body: &FirBody,
        expressions: &[FirExprId],
    ) -> Option<FirConstant> {
        let mut text = KtStringBuf::new();
        for &expression in expressions {
            let constant = self.evaluate(body, expression)?;
            self.text.push(&constant, &mut text)?;
        }
        Some(FirConstant::String(text.finish()))
    }

    fn evaluate(&mut self, body: &FirBody, expression: FirExprId) -> Option<EvaluatedConstant> {
        if self.temporaries.contains(&expression) {
            return None;
        }
        if let Some(known) = self.values.get(&expression) {
            return known.clone();
        }
        // Evaluation recurses over an operand chain as deep as the checked nesting, ahead of the
        // lowering dispatcher's own stack checks, so it grows the stack on the same schedule.
        self.depth = self
            .depth
            .checked_add(1)
            .expect("constant nesting exceeds u32");
        let value = if self.depth == 1 || self.depth.is_multiple_of(STACK_CHECK_INTERVAL) {
            crate::wide_stack::on_wide_stack(|| self.compute(body, expression))
        } else {
            self.compute(body, expression)
        };
        self.depth -= 1;
        self.values.insert(expression, value.clone());
        value
    }

    /// Whether `folded` replaces its operation: a floating NaN does only when the release folds it.
    fn folds(&self, folded: &EvaluatedConstant) -> bool {
        self.folds_nan_results || !folded.is_nan()
    }

    fn folds_numeric_operands(
        &self,
        receiver: &EvaluatedConstant,
        arguments: &[EvaluatedConstant],
    ) -> bool {
        self.folds_nan_operands
            || (!receiver.is_nan() && !arguments.iter().any(EvaluatedConstant::is_nan))
    }

    /// An inline getter keeps its call boundary when the reference release leaves it at run time.
    fn folds_conversion(&self, body: &FirBody, conversion: FirConversion) -> bool {
        self.folds_inlined_conversions || !body.is_inlined_call_conversion(conversion.origin)
    }

    fn convert_numeric_operand(
        &self,
        value: EvaluatedConstant,
        conversion: FirConversion,
    ) -> Option<EvaluatedConstant> {
        if !self.folds_numeric_operands(&value, &[]) {
            return None;
        }
        convert(value, conversion).filter(|folded| self.folds(folded))
    }

    fn compute(&mut self, body: &FirBody, expression: FirExprId) -> Option<EvaluatedConstant> {
        let node = body.expr(expression)?;
        let ty = node.ty.get().canonical_semantic();
        match &node.kind {
            FirExprKind::Constant(value) => Some(EvaluatedConstant {
                value: value.clone(),
                ty: if matches!(value, FirConstant::Null) {
                    ty
                } else {
                    ty.non_null()
                },
            }),
            FirExprKind::ImplicitConversion { value, conversion } => {
                if !self.folds_conversion(body, *conversion) {
                    return None;
                }
                let value = self.evaluate(body, *value)?;
                if matches!(conversion.kind, FirConversionKind::NumericConversion { .. }) {
                    self.convert_numeric_operand(value, *conversion)
                } else {
                    convert(value, *conversion)
                }
            }
            FirExprKind::Unary { operation, operand } => {
                let operand = self.evaluate(body, *operand)?;
                unary(*operation, operand, ty).filter(|folded| self.folds(folded))
            }
            FirExprKind::Equality {
                operation,
                lhs,
                rhs,
                ..
            }
            | FirExprKind::Binary {
                operation,
                lhs,
                rhs,
                ..
            } => {
                let (lhs_id, rhs_id) = (*lhs, *rhs);
                let lhs = self.evaluate(body, lhs_id)?;
                let rhs = self.evaluate(body, rhs_id)?;
                if self.null_strings.contains(&lhs_id) || self.null_strings.contains(&rhs_id) {
                    return None;
                }
                if ty.non_null() != Ty::String
                    && !self.folds_numeric_operands(&lhs, std::slice::from_ref(&rhs))
                {
                    return None;
                }
                binary(*operation, lhs, rhs, ty, self.text).filter(|folded| self.folds(folded))
            }
            FirExprKind::StringTemplate(parts) => {
                let mut text = KtStringBuf::new();
                let mut over_null = false;
                for part in parts.iter() {
                    let constant = self.evaluate(body, *part)?;
                    over_null |= self.null_strings.contains(part)
                        || (!self.folds_template_and_trailing_null_strings
                            && matches!(constant.value, FirConstant::Null));
                    self.text.push(&constant, &mut text)?;
                }
                if over_null {
                    self.null_strings.insert(expression);
                }
                Some(string(text.finish()))
            }
            FirExprKind::Call(call) => {
                let value = self.call_value(body, call);
                if value.is_some() && self.string_call_over_null(body, call) {
                    self.null_strings.insert(expression);
                }
                value
            }
            FirExprKind::PropertyRead {
                target:
                    FirPropertyTarget::External {
                        semantic_role: Some(role),
                        parameters,
                        dispatch: FirPropertyDispatch::Ordinary,
                        ..
                    },
                dispatch_receiver: Some(receiver),
                extension_receiver: None,
                context_arguments,
                ..
            } if parameters.is_empty() && context_arguments.is_empty() => {
                self.property_value(body, *role, *receiver)
            }
            // `a < b` over a selected `compareTo` is the language operator over that call's result.
            FirExprKind::ComparisonCall { operation, call } => {
                let FirConstant::Int(order) = self.call_value(body, call)?.value else {
                    return None;
                };
                Some(boolean(match operation {
                    FirBinaryOperation::Less => order < 0,
                    FirBinaryOperation::LessOrEqual => order <= 0,
                    FirBinaryOperation::Greater => order > 0,
                    FirBinaryOperation::GreaterOrEqual => order >= 0,
                    _ => return None,
                }))
            }
            _ => None,
        }
    }

    /// The value of a call to an intrinsic-const declaration whose operands are all constants.
    fn call_value(
        &mut self,
        body: &FirBody,
        call: &crate::fir::FirCall,
    ) -> Option<EvaluatedConstant> {
        match &call.target {
            FirCallTarget::Intrinsic { operation, .. } => {
                let (receiver, arguments) =
                    self.operands(body, call, is_string_operation(operation))?;
                if matches!(operation, FirIntrinsic::PrimitiveCompare { .. })
                    && !self.folds_numeric_operands(&receiver, &arguments)
                {
                    return None;
                }
                intrinsic(operation, receiver, &arguments, self.text)
                    .filter(|folded| self.folds(folded))
            }
            // The newer builtin-table evaluator also knows numeric steps whose declarations
            // have no intrinsic-const annotation; a conversion is annotated.
            FirCallTarget::External {
                numeric_unary: Some(unary),
                intrinsic_const,
                result,
                ..
            } if *intrinsic_const || self.folds_numeric_steps => {
                let (receiver, arguments) = self.call_operands(body, call)?;
                if !self.folds_numeric_operands(&receiver, &arguments) {
                    return None;
                }
                numeric_operations::evaluate_unary(
                    *unary,
                    &receiver,
                    result.get().canonical_semantic().non_null(),
                )
                .filter(|folded| self.folds(folded))
            }
            // Sub-word `kotlin.experimental` bitwise calls fold from Kotlin 2.5 and in const
            // initializers without `@IntrinsicConstEvaluation`; annotated operations fold everywhere.
            FirCallTarget::External {
                semantic_role: Some(SemanticCallRole::IntrinsicConstNumeric(operation)),
                intrinsic_const,
                result,
                ..
            } if *intrinsic_const || self.folds_numeric_steps => {
                let (receiver, arguments) = self.call_operands(body, call)?;
                if !self.folds_numeric_operands(&receiver, &arguments) {
                    return None;
                }
                numeric_operations::evaluate(
                    *operation,
                    &receiver,
                    &arguments,
                    result.get().canonical_semantic().non_null(),
                )
                .filter(|folded| self.folds(folded))
            }
            // Unsigned `equals(Any?)` overrides `Any.equals` without repeating
            // `@IntrinsicConstEvaluation` in stdlib metadata; kotlinc folds it from 2.5 (and in
            // const initializers), while keeping annotated `Any.equals` overrides folded everywhere.
            FirCallTarget::External {
                semantic_role: Some(SemanticCallRole::KotlinAnyEquals),
                intrinsic_const,
                receiver,
                ..
            } if *intrinsic_const
                || (self.folds_numeric_steps
                    && receiver.is_some_and(|ty| ty.get().non_null().is_unsigned())) =>
            {
                let (receiver, arguments) = self.call_operands(body, call)?;
                if !self.folds_numeric_operands(&receiver, &arguments) {
                    return None;
                }
                let [other] = arguments.as_slice() else {
                    return None;
                };
                Some(boolean(crate::fir::constant_value_equals(
                    (&receiver.value, receiver.ty),
                    (&other.value, other.ty),
                )))
                .filter(|folded| self.folds(folded))
            }
            // All other calls keep the annotation gate.
            FirCallTarget::External {
                semantic_role,
                intrinsic_const: true,
                overridden_declarations,
                ..
            } => {
                let (receiver, arguments) = self.call_operands(body, call)?;
                match semantic_role {
                    Some(role) => declared_operation(*role, receiver, &arguments, self.text)
                        .filter(|folded| self.folds(folded)),
                    None if overridden_declarations.iter().any(is_comparable_compare_to) => {
                        unsigned_compare(&receiver, &arguments)
                    }
                    None => None,
                }
            }
            _ => None,
        }
    }

    /// The receiver and argument values of a call whose every operand is a constant.
    fn call_operands(
        &mut self,
        body: &FirBody,
        call: &crate::fir::FirCall,
    ) -> Option<(EvaluatedConstant, Vec<EvaluatedConstant>)> {
        self.operands(body, call, false)
    }

    /// Whether `call` is a string operation (`+`, `toString`) with an operand that is `null` or a
    /// string built over it: the call folds into its own concatenation, but is no constant to the
    /// operations that read it.
    fn string_call_over_null(&mut self, body: &FirBody, call: &crate::fir::FirCall) -> bool {
        let FirCallTarget::Intrinsic { operation, .. } = &call.target else {
            return false;
        };
        if !is_string_operation(operation) {
            return false;
        }
        let Some((receiver, arguments)) = self.operands(body, call, true) else {
            return false;
        };
        if self.folds_template_and_trailing_null_strings {
            return matches!(receiver.value, FirConstant::Null)
                || call
                    .dispatch_receiver
                    .or(call.extension_receiver)
                    .is_some_and(|receiver| self.null_strings.contains(&receiver.value));
        }
        std::iter::once(&receiver)
            .chain(&arguments)
            .any(|operand| matches!(operand.value, FirConstant::Null))
            || self
                .operand_ids(call)
                .any(|id| self.null_strings.contains(&id))
    }

    fn operand_ids<'a>(
        &self,
        call: &'a crate::fir::FirCall,
    ) -> impl Iterator<Item = FirExprId> + 'a {
        call.dispatch_receiver
            .or(call.extension_receiver)
            .map(|receiver| receiver.value)
            .into_iter()
            .chain(call.arguments.iter().filter_map(|argument| match argument {
                FirCallArgument::Expression { value, .. } => Some(*value),
                _ => None,
            }))
    }

    fn operands(
        &mut self,
        body: &FirBody,
        call: &crate::fir::FirCall,
        allows_null_strings: bool,
    ) -> Option<(EvaluatedConstant, Vec<EvaluatedConstant>)> {
        let receiver = call.dispatch_receiver.or(call.extension_receiver)?;
        let receiver = self.converted(body, receiver.value, receiver.conversion);
        let arguments = call
            .arguments
            .iter()
            .map(|argument| match argument {
                FirCallArgument::Expression {
                    value, conversion, ..
                } => self.converted(body, *value, *conversion),
                FirCallArgument::Default { .. } | FirCallArgument::Vararg { .. } => None,
            })
            .collect::<Option<Vec<_>>>()?;
        if !allows_null_strings
            && self
                .operand_ids(call)
                .any(|id| self.null_strings.contains(&id))
        {
            return None;
        }
        Some((receiver?, arguments))
    }

    /// The value of a read of an intrinsic-const property, by the role of its selected getter.
    ///
    /// `Enum.name` on a direct entry is that entry's declaration name. The entry expression is not
    /// itself a constant: evaluating it would initialize the enum. A name read through any other
    /// receiver, including a safe call's temporary, stays a read.
    fn property_value(
        &mut self,
        body: &FirBody,
        role: SemanticCallRole,
        receiver: FirReceiver,
    ) -> Option<EvaluatedConstant> {
        match role {
            SemanticCallRole::KotlinEnumName => {
                if receiver.conversion.is_some() {
                    return None;
                }
                let FirExprKind::EnumEntry { name, .. } = &self.operand(body, receiver.value)?.kind
                else {
                    return None;
                };
                Some(string(KtString::from(name.as_ref())))
            }
            SemanticCallRole::KotlinStringLength if self.folds_string_length => {
                let receiver = self.converted(body, receiver.value, receiver.conversion)?;
                Some(EvaluatedConstant {
                    value: FirConstant::Int(crate::fir::constant_string_length(&receiver.value)?),
                    ty: Ty::Int,
                })
            }
            _ => None,
        }
    }

    fn converted(
        &mut self,
        body: &FirBody,
        value: FirExprId,
        conversion: Option<FirConversion>,
    ) -> Option<EvaluatedConstant> {
        let value = self.evaluate(body, value)?;
        match conversion {
            Some(conversion) => convert(value, conversion),
            None => Some(value),
        }
    }
}

fn is_string_operation(operation: &FirIntrinsic) -> bool {
    matches!(
        operation,
        FirIntrinsic::StringPlus { .. } | FirIntrinsic::NullableAnyToString { .. }
    )
}

fn string(value: KtString) -> EvaluatedConstant {
    EvaluatedConstant {
        value: FirConstant::String(value),
        ty: Ty::String,
    }
}

fn boolean(value: bool) -> EvaluatedConstant {
    EvaluatedConstant {
        value: FirConstant::Boolean(value),
        ty: Ty::Boolean,
    }
}

fn convert(value: EvaluatedConstant, conversion: FirConversion) -> Option<EvaluatedConstant> {
    match conversion.kind {
        FirConversionKind::NumericConversion { to } | FirConversionKind::NumericWidening { to } => {
            numeric(&value, to.get().canonical_semantic().non_null())
        }
        // A value placed in a nullable or supertype slot keeps its value; the operation that
        // consumes it reads it at its own type.
        FirConversionKind::NullabilityWidening { .. } | FirConversionKind::SmartCast { .. } => {
            Some(value)
        }
        _ => None,
    }
}

/// A numeric constant as the JVM holds it: integral types as a sign-extended `i64`, `Char` as its
/// code.
enum Number {
    Integral(i64),
    Float(f32),
    Double(f64),
}

fn number(value: &EvaluatedConstant) -> Option<Number> {
    Some(match (&value.value, value.ty) {
        (FirConstant::Int(value), Ty::Byte | Ty::Short | Ty::Int) => Number::Integral(*value),
        (FirConstant::Long(value), Ty::Long) => Number::Integral(*value),
        (FirConstant::Char(value), Ty::Char) => Number::Integral(i64::from(*value)),
        (FirConstant::Float(value), Ty::Float) => Number::Float(*value),
        (FirConstant::Double(value), Ty::Double) => Number::Double(*value),
        _ => return None,
    })
}

/// Kotlin's `toByte()`/`toInt()`/`toDouble()`/... on a constant: integral narrowing truncates,
/// a floating value converts to an integral type rounding toward zero and saturating, NaN to 0.
fn numeric(value: &EvaluatedConstant, to: Ty) -> Option<EvaluatedConstant> {
    let integral = |value: i64| -> Option<FirConstant> {
        Some(match to {
            Ty::Byte => FirConstant::Int(i64::from(value as i8)),
            Ty::Short => FirConstant::Int(i64::from(value as i16)),
            Ty::Int => FirConstant::Int(i64::from(value as i32)),
            Ty::Long => FirConstant::Long(value),
            Ty::Char => FirConstant::Char(value as u16),
            Ty::Float => FirConstant::Float(value as f32),
            Ty::Double => FirConstant::Double(value as f64),
            _ => return None,
        })
    };
    let converted = match number(value)? {
        Number::Integral(value) => integral(value)?,
        Number::Float(value) => match to {
            Ty::Float => FirConstant::Float(value),
            Ty::Double => FirConstant::Double(f64::from(value)),
            // `Float.toLong()` saturates at `Long`'s range; the narrower integral conversions go
            // through `toInt()` first, as `Float.toByte()` is defined.
            Ty::Long => FirConstant::Long(value as i64),
            _ => integral(i64::from(value as i32))?,
        },
        Number::Double(value) => match to {
            Ty::Float => FirConstant::Float(value as f32),
            Ty::Double => FirConstant::Double(value),
            Ty::Long => FirConstant::Long(value as i64),
            _ => integral(i64::from(value as i32))?,
        },
    };
    Some(EvaluatedConstant {
        value: converted,
        ty: to,
    })
}

fn unary(
    operation: FirUnaryOperation,
    operand: EvaluatedConstant,
    ty: Ty,
) -> Option<EvaluatedConstant> {
    let ty = ty.non_null();
    if operation == FirUnaryOperation::BooleanNot {
        let FirConstant::Boolean(value) = operand.value else {
            return None;
        };
        return Some(boolean(!value));
    }
    if operation == FirUnaryOperation::BitwiseNot && matches!(ty, Ty::UInt | Ty::ULong) {
        return numeric_operations::unsigned_inverse(&operand, ty);
    }
    // A signed literal is negated before it is narrowed to the checked result type. This ordering
    // is observable at the lower bound: `val b: Byte = -128` has an `Int` literal `128` under the
    // unary operation, and narrowing that magnitude first produces `-128`, whose negation is the
    // out-of-range `128`. Kotlin instead treats the signed source literal as one constant and only
    // then records its `Byte` identity.
    if operation == FirUnaryOperation::Negate {
        let negated = match operand.value {
            FirConstant::Int(value) => FirConstant::Int(value.wrapping_neg()),
            FirConstant::Long(value) => FirConstant::Long(value.wrapping_neg()),
            FirConstant::Float(value) => FirConstant::Float(-value),
            FirConstant::Double(value) => FirConstant::Double(-value),
            _ => return None,
        };
        return numeric(
            &EvaluatedConstant {
                value: negated,
                ty: operand.ty,
            },
            ty,
        );
    }
    let operand = numeric(&operand, ty)?;
    let value = match (operation, operand.value) {
        (FirUnaryOperation::Identity, value) => value,
        (FirUnaryOperation::BitwiseNot, FirConstant::Int(value)) if ty == Ty::Int => {
            FirConstant::Int(!value)
        }
        (FirUnaryOperation::BitwiseNot, FirConstant::Long(value)) => FirConstant::Long(!value),
        (FirUnaryOperation::Increment | FirUnaryOperation::Decrement, value) => {
            let step = if operation == FirUnaryOperation::Increment {
                1
            } else {
                -1
            };
            return arithmetic(
                FirBinaryOperation::Add,
                EvaluatedConstant { value, ty },
                EvaluatedConstant {
                    value: FirConstant::Int(step),
                    ty: Ty::Int,
                },
                ty,
            );
        }
        _ => return None,
    };
    Some(EvaluatedConstant { value, ty })
}

fn binary(
    operation: FirBinaryOperation,
    lhs: EvaluatedConstant,
    rhs: EvaluatedConstant,
    ty: Ty,
    constant_text: ConstantText,
) -> Option<EvaluatedConstant> {
    let ty = ty.non_null();
    match operation {
        FirBinaryOperation::Add if ty == Ty::String => {
            let mut text = KtStringBuf::new();
            constant_text.push(&lhs, &mut text)?;
            constant_text.push(&rhs, &mut text)?;
            Some(string(text.finish()))
        }
        FirBinaryOperation::Add
        | FirBinaryOperation::Subtract
        | FirBinaryOperation::Multiply
        | FirBinaryOperation::Divide
        | FirBinaryOperation::Remainder
        | FirBinaryOperation::BitwiseAnd
        | FirBinaryOperation::BitwiseOr
        | FirBinaryOperation::BitwiseXor
        | FirBinaryOperation::ShiftLeft
        | FirBinaryOperation::ShiftRight
        | FirBinaryOperation::UnsignedShiftRight => arithmetic(operation, lhs, rhs, ty),
        FirBinaryOperation::Less
        | FirBinaryOperation::LessOrEqual
        | FirBinaryOperation::Greater
        | FirBinaryOperation::GreaterOrEqual => {
            let order = compare(&lhs, &rhs)?;
            // An unordered pair (a NaN operand) makes every relational comparison false.
            Some(boolean(order.is_some_and(|order| match operation {
                FirBinaryOperation::Less => order.is_lt(),
                FirBinaryOperation::LessOrEqual => order.is_le(),
                FirBinaryOperation::Greater => order.is_gt(),
                _ => order.is_ge(),
            })))
        }
        FirBinaryOperation::Equal | FirBinaryOperation::NotEqual => {
            let equal = equals(&lhs, &rhs)?;
            Some(boolean(equal == (operation == FirBinaryOperation::Equal)))
        }
        FirBinaryOperation::BooleanAnd | FirBinaryOperation::BooleanOr => {
            let (FirConstant::Boolean(lhs), FirConstant::Boolean(rhs)) = (lhs.value, rhs.value)
            else {
                return None;
            };
            Some(boolean(if operation == FirBinaryOperation::BooleanAnd {
                lhs && rhs
            } else {
                lhs || rhs
            }))
        }
        FirBinaryOperation::ReferentialEqual | FirBinaryOperation::ReferentialNotEqual => None,
    }
}

/// Whether kotlinc's codegen still knows the value of the constant `expression`. It folds
/// operations over constants before codegen, but `&&`, `||` and conditionals are branches there.
/// Before 2.5 an operation over one of those folds all the same (`operation_folds_branches`).
pub(super) fn is_constant_to_codegen(
    body: &FirBody,
    expression: FirExprId,
    operation_folds_branches: bool,
) -> bool {
    let Some(node) = body.expr(expression) else {
        return true;
    };
    let constant =
        |operand| operation_folds_branches || is_constant_to_codegen(body, operand, false);
    match &node.kind {
        FirExprKind::Binary {
            operation: FirBinaryOperation::BooleanAnd | FirBinaryOperation::BooleanOr,
            ..
        }
        | FirExprKind::Conditional { .. } => false,
        FirExprKind::Binary { lhs, rhs, .. } | FirExprKind::Equality { lhs, rhs, .. } => {
            constant(*lhs) && constant(*rhs)
        }
        FirExprKind::Unary { operand, .. } => constant(*operand),
        _ => true,
    }
}

/// An arithmetic, bitwise or shift operation producing `ty`. `Char` arithmetic adds or subtracts
/// an `Int` offset (`Char - Char` produces an `Int`); every other operation has both operands
/// already converted to its result type by the checker.
fn arithmetic(
    operation: FirBinaryOperation,
    lhs: EvaluatedConstant,
    rhs: EvaluatedConstant,
    ty: Ty,
) -> Option<EvaluatedConstant> {
    if let (FirConstant::Boolean(lhs), FirConstant::Boolean(rhs)) = (&lhs.value, &rhs.value) {
        return Some(boolean(match operation {
            FirBinaryOperation::BitwiseAnd => lhs & rhs,
            FirBinaryOperation::BitwiseOr => lhs | rhs,
            FirBinaryOperation::BitwiseXor => lhs ^ rhs,
            _ => return None,
        }));
    }
    if matches!(ty, Ty::UInt | Ty::ULong) {
        return numeric_operations::unsigned_bitwise(operation, &lhs, &rhs, ty);
    }
    let value = match (number(&lhs)?, number(&rhs)?) {
        (Number::Integral(lhs), Number::Integral(rhs)) => match ty {
            Ty::Int | Ty::Char => {
                let (lhs, rhs) = (lhs as i32, rhs as i32);
                let value = match operation {
                    FirBinaryOperation::Add => lhs.wrapping_add(rhs),
                    FirBinaryOperation::Subtract => lhs.wrapping_sub(rhs),
                    FirBinaryOperation::Multiply => lhs.wrapping_mul(rhs),
                    FirBinaryOperation::Divide => (rhs != 0).then(|| lhs.wrapping_div(rhs))?,
                    FirBinaryOperation::Remainder => (rhs != 0).then(|| lhs.wrapping_rem(rhs))?,
                    FirBinaryOperation::BitwiseAnd => lhs & rhs,
                    FirBinaryOperation::BitwiseOr => lhs | rhs,
                    FirBinaryOperation::BitwiseXor => lhs ^ rhs,
                    FirBinaryOperation::ShiftLeft => lhs.wrapping_shl(rhs as u32),
                    FirBinaryOperation::ShiftRight => lhs.wrapping_shr(rhs as u32),
                    FirBinaryOperation::UnsignedShiftRight => {
                        (lhs as u32).wrapping_shr(rhs as u32) as i32
                    }
                    _ => return None,
                };
                if ty == Ty::Char {
                    FirConstant::Char(value as u16)
                } else {
                    FirConstant::Int(i64::from(value))
                }
            }
            Ty::Long => FirConstant::Long(match operation {
                FirBinaryOperation::Add => lhs.wrapping_add(rhs),
                FirBinaryOperation::Subtract => lhs.wrapping_sub(rhs),
                FirBinaryOperation::Multiply => lhs.wrapping_mul(rhs),
                FirBinaryOperation::Divide => (rhs != 0).then(|| lhs.wrapping_div(rhs))?,
                FirBinaryOperation::Remainder => (rhs != 0).then(|| lhs.wrapping_rem(rhs))?,
                FirBinaryOperation::BitwiseAnd => lhs & rhs,
                FirBinaryOperation::BitwiseOr => lhs | rhs,
                FirBinaryOperation::BitwiseXor => lhs ^ rhs,
                // A `Long` shift takes an `Int` distance.
                FirBinaryOperation::ShiftLeft => lhs.wrapping_shl(rhs as u32),
                FirBinaryOperation::ShiftRight => lhs.wrapping_shr(rhs as u32),
                FirBinaryOperation::UnsignedShiftRight => {
                    (lhs as u64).wrapping_shr(rhs as u32) as i64
                }
                _ => return None,
            }),
            _ => return None,
        },
        (Number::Float(lhs), Number::Float(rhs)) if ty == Ty::Float => {
            FirConstant::Float(floating(operation, lhs, rhs)?)
        }
        (Number::Double(lhs), Number::Double(rhs)) if ty == Ty::Double => {
            FirConstant::Double(floating(operation, lhs, rhs)?)
        }
        _ => return None,
    };
    Some(EvaluatedConstant { value, ty })
}

fn floating<T>(operation: FirBinaryOperation, lhs: T, rhs: T) -> Option<T>
where
    T: std::ops::Add<Output = T>
        + std::ops::Sub<Output = T>
        + std::ops::Mul<Output = T>
        + std::ops::Div<Output = T>
        + std::ops::Rem<Output = T>,
{
    Some(match operation {
        FirBinaryOperation::Add => lhs + rhs,
        FirBinaryOperation::Subtract => lhs - rhs,
        FirBinaryOperation::Multiply => lhs * rhs,
        FirBinaryOperation::Divide => lhs / rhs,
        FirBinaryOperation::Remainder => lhs % rhs,
        _ => return None,
    })
}

/// The IEEE order of two numeric or `Char` constants of one type; `Some(None)` when a NaN makes
/// them unordered.
fn compare(lhs: &EvaluatedConstant, rhs: &EvaluatedConstant) -> Option<Option<std::cmp::Ordering>> {
    if lhs.ty != rhs.ty {
        return None;
    }
    Some(match (number(lhs)?, number(rhs)?) {
        (Number::Integral(lhs), Number::Integral(rhs)) => Some(lhs.cmp(&rhs)),
        (Number::Float(lhs), Number::Float(rhs)) => lhs.partial_cmp(&rhs),
        (Number::Double(lhs), Number::Double(rhs)) => lhs.partial_cmp(&rhs),
        _ => return None,
    })
}

/// Kotlin `==` between two constants of one type: IEEE equality for a floating type, value
/// equality otherwise (an unsigned value's bits at its width), and `null == null`.
fn equals(lhs: &EvaluatedConstant, rhs: &EvaluatedConstant) -> Option<bool> {
    match (&lhs.value, &rhs.value) {
        (FirConstant::Null, FirConstant::Null) => return Some(true),
        (FirConstant::String(lhs), FirConstant::String(rhs)) => return Some(lhs == rhs),
        (FirConstant::Boolean(lhs), FirConstant::Boolean(rhs)) => return Some(lhs == rhs),
        _ => {}
    }
    if lhs.ty == rhs.ty {
        if let (Some(lhs), Some(rhs)) = (unsigned(lhs), unsigned(rhs)) {
            return Some(lhs == rhs);
        }
    }
    compare(lhs, rhs).map(|order| order.is_some_and(std::cmp::Ordering::is_eq))
}

fn intrinsic(
    operation: &FirIntrinsic,
    receiver: EvaluatedConstant,
    arguments: &[EvaluatedConstant],
    constant_text: ConstantText,
) -> Option<EvaluatedConstant> {
    match (operation, receiver, arguments) {
        // `toString()` on a builtin value, `Any?.toString()` on `null`, and an unsigned value's
        // `toString()` are each intrinsic-const: the value's string conversion.
        (
            FirIntrinsic::NullableAnyToString { .. } | FirIntrinsic::UnsignedToString { .. },
            receiver,
            [],
        ) => {
            let mut text = KtStringBuf::new();
            constant_text.push(&receiver, &mut text)?;
            Some(string(text.finish()))
        }
        // An index outside the string throws at run time, which kotlinc's interpreter leaves to
        // the call.
        (FirIntrinsic::StringGet, receiver, [index]) => {
            let (FirConstant::String(text), FirConstant::Int(index)) =
                (&receiver.value, &index.value)
            else {
                return None;
            };
            let unit = text.unit_at(*index)?;
            Some(EvaluatedConstant {
                value: FirConstant::Char(unit),
                ty: Ty::Char,
            })
        }
        (FirIntrinsic::StringPlus { .. }, receiver, [other]) => {
            let mut text = KtStringBuf::new();
            constant_text.push(&receiver, &mut text)?;
            constant_text.push(other, &mut text)?;
            Some(string(text.finish()))
        }
        (FirIntrinsic::PrimitiveCompare { .. }, receiver, [other]) => {
            // `compareTo` orders a floating pair totally (`-0.0 < 0.0`, NaN above everything),
            // unlike the relational operators, and `false` below `true`.
            let order = crate::fir::scalar_compare_to(
                &receiver.value,
                receiver.ty,
                &other.value,
                other.ty,
            )?;
            Some(EvaluatedConstant {
                value: FirConstant::Int(order as i64),
                ty: Ty::Int,
            })
        }
        _ => None,
    }
}

/// An intrinsic-const override of `Any.toString` or `Comparable.compareTo` on a constant
/// receiver. The receiver is a builtin value, so the operation is that builtin's own.
fn declared_operation(
    role: crate::types::SemanticCallRole,
    receiver: EvaluatedConstant,
    arguments: &[EvaluatedConstant],
    constant_text: ConstantText,
) -> Option<EvaluatedConstant> {
    match (role, arguments) {
        (SemanticCallRole::KotlinUnsignedCompareTo, _) => unsigned_compare(&receiver, arguments),
        (SemanticCallRole::KotlinAnyToString, []) => {
            let mut text = KtStringBuf::new();
            constant_text.push(&receiver, &mut text)?;
            Some(string(text.finish()))
        }
        // `String.compareTo` is Java's: the first differing UTF-16 unit's difference, else the
        // length difference. A primitive's `compareTo` is the `PrimitiveCompare` intrinsic.
        (SemanticCallRole::KotlinStringCompareTo, [other]) => {
            let (FirConstant::String(lhs), FirConstant::String(rhs)) =
                (&receiver.value, &other.value)
            else {
                return None;
            };
            let difference = crate::fir::string_compare_to(lhs, rhs)?;
            Some(EvaluatedConstant {
                value: FirConstant::Int(difference),
                ty: Ty::Int,
            })
        }
        _ => None,
    }
}

/// Whether an overridden declaration is `kotlin.Comparable.compareTo(other: T): Int`, by its
/// owner, name and declared signature.
fn is_comparable_compare_to(declaration: &crate::types::OverriddenDeclaration) -> bool {
    declaration.owner == crate::types::wk::comparable()
        && &*declaration.name == "compareTo"
        && declaration.receiver.is_none()
        && matches!(&*declaration.params, [parameter] if parameter.is_ty_param())
        && declaration.ret == Ty::Int
}

/// An unsigned `compareTo` orders the two unsigned values, whatever their widths.
fn unsigned_compare(
    receiver: &EvaluatedConstant,
    arguments: &[EvaluatedConstant],
) -> Option<EvaluatedConstant> {
    numeric_operations::evaluate(
        crate::types::ConstNumericOperation::CompareTo,
        receiver,
        arguments,
        Ty::Int,
    )
}

/// An unsigned constant's value, read at its checked type's width.
pub(super) fn unsigned(constant: &EvaluatedConstant) -> Option<u64> {
    crate::fir::unsigned_constant(&constant.value, constant.ty)
}

fn ir_const_as_evaluated(
    ir: &crate::ir::IrFile,
    expression: crate::ir::ExprId,
    ty: Ty,
) -> Option<EvaluatedConstant> {
    let crate::ir::IrExpr::Const(constant) = ir.expr(expression) else {
        return None;
    };
    let ty = ty.canonical_semantic();
    let value = match constant {
        crate::ir::IrConst::Boolean(value) => FirConstant::Boolean(*value),
        crate::ir::IrConst::Byte(value) => FirConstant::Int(i64::from(*value)),
        crate::ir::IrConst::Short(value) => FirConstant::Int(i64::from(*value)),
        crate::ir::IrConst::Int(value) => FirConstant::Int(i64::from(*value)),
        crate::ir::IrConst::Long(value) => FirConstant::Long(*value),
        crate::ir::IrConst::UByte(value) => FirConstant::UInt(i64::from(*value)),
        crate::ir::IrConst::UShort(value) => FirConstant::UInt(i64::from(*value)),
        crate::ir::IrConst::UInt(value) => FirConstant::UInt(i64::from(*value)),
        crate::ir::IrConst::ULong(value) => FirConstant::ULong(*value as i64),
        crate::ir::IrConst::Float(value) => FirConstant::Float(*value),
        crate::ir::IrConst::Double(value) => FirConstant::Double(*value),
        crate::ir::IrConst::Char(value) => FirConstant::Char(*value),
        crate::ir::IrConst::String(value) => FirConstant::String(value.clone()),
        crate::ir::IrConst::Null => FirConstant::Null,
    };
    let semantic_ty = if matches!(value, FirConstant::Null) {
        ty
    } else {
        ty.non_null()
    };
    Some(EvaluatedConstant {
        value,
        ty: semantic_ty,
    })
}

/// Folds a binary operation over lowered constant IR operands with the same release rules as
/// [`ConstantEvaluation::fold`].
pub(super) fn fold_ir_binary(
    ir: &crate::ir::IrFile,
    operation: FirBinaryOperation,
    lhs: (crate::ir::ExprId, Ty, Ty),
    rhs: (crate::ir::ExprId, Ty, Ty),
    ty: Ty,
) -> Option<crate::ir::IrConst> {
    let evaluation = ConstantEvaluation::for_body(ir);
    let mut lhs_val = ir_const_as_evaluated(ir, lhs.0, lhs.1)?;
    let mut rhs_val = ir_const_as_evaluated(ir, rhs.0, rhs.1)?;
    if ty.non_null() != Ty::String {
        if lhs_val.ty != lhs.2 {
            lhs_val = numeric(&lhs_val, lhs.2.non_null())?;
        }
        if rhs_val.ty != rhs.2 {
            rhs_val = numeric(&rhs_val, rhs.2.non_null())?;
        }
        if !evaluation.folds_numeric_operands(&lhs_val, std::slice::from_ref(&rhs_val)) {
            return None;
        }
    }
    let folded =
        binary(operation, lhs_val, rhs_val, ty, evaluation.text).filter(|f| evaluation.folds(f))?;
    super::expression::lower_constant(&folded.value, folded.ty, crate::fir::OriginId::from_raw(0))
        .ok()
}

/// Folds a unary operation over a lowered constant IR operand with the same release rules as
/// [`ConstantEvaluation::fold`].
pub(super) fn fold_ir_unary(
    ir: &crate::ir::IrFile,
    operation: FirUnaryOperation,
    operand: (crate::ir::ExprId, Ty),
    ty: Ty,
) -> Option<crate::ir::IrConst> {
    let evaluation = ConstantEvaluation::for_body(ir);
    let mut operand_val = ir_const_as_evaluated(ir, operand.0, operand.1)?;
    if matches!(
        operation,
        FirUnaryOperation::Identity | FirUnaryOperation::Negate
    ) && operand_val.ty != ty.non_null()
    {
        operand_val = numeric(&operand_val, ty.non_null())?;
    }
    let folded = unary(operation, operand_val, ty).filter(|f| evaluation.folds(f))?;
    super::expression::lower_constant(&folded.value, folded.ty, crate::fir::OriginId::from_raw(0))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const JVM_TEXT: ConstantText = ConstantText {
        floating_point: true,
    };
    const WASM_TEXT: ConstantText = ConstantText {
        floating_point: false,
    };

    fn rendered_as(text: ConstantText, value: FirConstant, ty: Ty) -> Option<String> {
        let mut rendered = KtStringBuf::new();
        text.push(&EvaluatedConstant { value, ty }, &mut rendered)?;
        rendered.finish().as_str().map(str::to_owned)
    }

    fn rendered(value: FirConstant, ty: Ty) -> Option<String> {
        rendered_as(JVM_TEXT, value, ty)
    }

    #[test]
    fn floating_point_text_is_folded_only_where_the_target_renders_it() {
        assert_eq!(
            rendered_as(JVM_TEXT, FirConstant::Double(1e-5), Ty::Double),
            Some("1.0E-5".to_string())
        );
        assert_eq!(
            rendered_as(JVM_TEXT, FirConstant::Float(1e-5), Ty::Float),
            Some("1.0E-5".to_string())
        );
        assert_eq!(
            rendered_as(WASM_TEXT, FirConstant::Double(1e-5), Ty::Double),
            None
        );
        assert_eq!(
            rendered_as(WASM_TEXT, FirConstant::Float(1e-5), Ty::Float),
            None
        );
        assert_eq!(
            rendered_as(WASM_TEXT, FirConstant::Int(7), Ty::Int),
            Some("7".to_string())
        );
    }

    #[test]
    fn narrow_unsigned_constants_render_at_their_checked_width() {
        assert_eq!(
            rendered(FirConstant::UInt(i64::from(u32::MAX)), Ty::UByte),
            Some("255".to_string())
        );
        assert_eq!(
            rendered(FirConstant::UInt(i64::from(u32::MAX)), Ty::UShort),
            Some("65535".to_string())
        );
        assert_eq!(
            rendered(FirConstant::UInt(i64::from(u32::MAX)), Ty::UInt),
            Some("4294967295".to_string())
        );
    }

    fn constant(value: FirConstant, ty: Ty) -> EvaluatedConstant {
        EvaluatedConstant { value, ty }
    }

    #[test]
    fn builtin_equals_is_the_boxed_values_equals() {
        let eq = |lhs: &EvaluatedConstant, rhs: &EvaluatedConstant| {
            crate::fir::constant_value_equals((&lhs.value, lhs.ty), (&rhs.value, rhs.ty))
        };
        let int = constant(FirConstant::Int(1), Ty::Int);
        assert!(eq(&int, &constant(FirConstant::Int(1), Ty::Int)));
        assert!(!eq(&int, &constant(FirConstant::Long(1), Ty::Long)));
        assert!(!eq(
            &int,
            &constant(FirConstant::Null, Ty::nullable(Ty::Nothing))
        ));
        let nan = constant(FirConstant::Double(f64::NAN), Ty::Double);
        assert!(eq(
            &nan,
            &constant(FirConstant::Double(-f64::NAN), Ty::Double)
        ));
        let zero = constant(FirConstant::Double(0.0), Ty::Double);
        assert!(!eq(&zero, &constant(FirConstant::Double(-0.0), Ty::Double)));
    }

    #[test]
    fn unsigned_equality_compares_the_bits_at_the_checked_width() {
        let max = constant(FirConstant::ULong(-1), Ty::ULong);
        assert_eq!(
            equals(&max, &constant(FirConstant::ULong(-1), Ty::ULong)),
            Some(true)
        );
        assert_eq!(
            equals(&max, &constant(FirConstant::ULong(0), Ty::ULong)),
            Some(false)
        );
        let byte = constant(FirConstant::UInt(255), Ty::UByte);
        assert_eq!(
            equals(&byte, &constant(FirConstant::UInt(-1), Ty::UByte)),
            Some(true)
        );
        assert_eq!(
            equals(&max, &constant(FirConstant::UInt(-1), Ty::UInt)),
            None
        );
    }

    #[test]
    fn string_compare_to_is_javas_unit_difference() {
        let text = |value: &str| constant(FirConstant::String(KtString::from(value)), Ty::String);
        let order = |lhs, rhs| {
            declared_operation(
                crate::types::SemanticCallRole::KotlinStringCompareTo,
                text(lhs),
                &[text(rhs)],
                JVM_TEXT,
            )
            .map(|order| order.value)
        };
        assert_eq!(order("b", "abc"), Some(FirConstant::Int(1)));
        assert_eq!(order("ab", "abcd"), Some(FirConstant::Int(-2)));
        assert_eq!(order("abc", "abc"), Some(FirConstant::Int(0)));
    }

    #[test]
    fn signed_minimum_literals_are_negated_before_narrowing() {
        let minimum = |magnitude, ty| {
            unary(
                FirUnaryOperation::Negate,
                EvaluatedConstant {
                    value: FirConstant::Int(magnitude),
                    ty: Ty::Int,
                },
                ty,
            )
            .expect("a signed literal folds")
        };

        let byte = minimum(128, Ty::Byte);
        assert_eq!(byte.value, FirConstant::Int(-128));
        assert_eq!(byte.ty, Ty::Byte);

        let short = minimum(32_768, Ty::Short);
        assert_eq!(short.value, FirConstant::Int(-32_768));
        assert_eq!(short.ty, Ty::Short);
    }
}
