//! The flattened arguments of a string concatenation, as kotlinc's
//! `FlattenStringConcatenationLowering` collects them.
//!
//! A string template, a `String.plus` call (the member or the nullable-receiver extension) and a
//! `String` addition are one concatenation. Their operands that are themselves concatenations, or
//! an `Any?.toString()` call, contribute their own arguments in order, so `"a" + x + "$y!"` is the
//! single concatenation `["a", x, y, "!"]`.

use crate::fir::{
    FirBinaryOperation, FirBody, FirCallArgument, FirCallTarget, FirConversion, FirConversionKind,
    FirExprId, FirExprKind, FirIntrinsic,
};
use crate::types::Ty;

/// One argument of a flattened concatenation with the conversion the checker fixed for it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ConcatenationPart {
    pub(super) value: FirExprId,
    pub(super) conversion: Option<FirConversion>,
    /// The primitive the operand is read as before it is appended: a platform value received by
    /// its primitive's `toString()` is unboxed, so a `null` fails as the call would, rather than
    /// being appended as text.
    pub(super) unboxed_as: Option<Ty>,
}

/// The arguments of `expression` when it is a string concatenation, in evaluation order.
///
/// A left-nested `a + b + c + ...` chain is as deep as it is long, so the operands are expanded
/// from an explicit work stack rather than by recursion.
pub(super) fn flattened_concatenation(
    body: &FirBody,
    expression: FirExprId,
) -> Option<Vec<ConcatenationPart>> {
    let mut pending = concatenation_operands(body, expression)?;
    pending.reverse();
    let mut parts = Vec::new();
    while let Some(part) = pending.pop() {
        if let Some(operands) = concatenation_operands(body, part.value) {
            pending.extend(operands.into_iter().rev());
        } else if let Some((receiver, _)) = to_string_operand(body, part) {
            pending.push(receiver);
        } else {
            parts.push(part);
        }
    }
    Some(parts)
}

/// One step of how a concatenation was written, in postfix order, over its checked operands.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum SourceStep {
    /// An operand that is no concatenation: one flattened part, or a constant folded into one.
    Operand(FirExprId),
    /// Neighbouring string literals of a template, which kotlinc's frontend writes as one.
    Literals(Vec<FirExprId>),
    /// A `+` of string literals only, which kotlinc's frontend folds into one constant template.
    FoldedLiterals(FirExprId),
    Template(u32),
    Plus {
        operator: bool,
        nullable_receiver: bool,
        inline_dependency: Option<crate::fir::ExternalCallableId>,
    },
    /// The `Any?.toString()` call whose receiver the flattened parts append in its place.
    NullableToString {
        inline_dependency: Option<crate::fir::ExternalCallableId>,
    },
}

enum Work {
    Visit(FirExprId),
    Emit(SourceStep),
}

/// Queue the steps of one template over `entries`, its neighbouring literals written as one.
fn emit_template(body: &FirBody, entries: &[FirExprId], work: &mut Vec<Work>) -> Option<()> {
    let mut queued: Vec<Work> = Vec::new();
    let mut literals = Vec::new();
    for &entry in entries {
        if is_string_literal(body, entry) {
            literals.push(entry);
            continue;
        }
        if !literals.is_empty() {
            queued.push(Work::Emit(SourceStep::Literals(std::mem::take(
                &mut literals,
            ))));
        }
        queued.push(Work::Visit(entry));
    }
    if !literals.is_empty() {
        queued.push(Work::Emit(SourceStep::Literals(literals)));
    }
    let count = u32::try_from(queued.len()).ok()?;
    work.push(Work::Emit(SourceStep::Template(count)));
    work.extend(queued.into_iter().rev());
    Some(())
}

/// How `expression`, a concatenation [`flattened_concatenation`] flattens, was written, as
/// postfix steps over its operands. Like the flattening, the walk keeps its own stack, so a chain
/// is recorded however long it is.
pub(super) fn concatenation_source(
    body: &FirBody,
    expression: FirExprId,
) -> Option<Vec<SourceStep>> {
    let mut steps = Vec::new();
    let mut work = vec![Work::Visit(expression)];
    while let Some(item) = work.pop() {
        let expression = match item {
            Work::Emit(step) => {
                steps.push(step);
                continue;
            }
            Work::Visit(expression) => expression,
        };
        // The whole concatenation is never one: constant folding has already settled it.
        if literal_addition(body, expression) {
            steps.push(SourceStep::FoldedLiterals(expression));
            continue;
        }
        if let Some(added) = template_addition(body, expression) {
            let entries = added
                .into_iter()
                .flat_map(|operand| match concatenation_operands(body, operand) {
                    Some(parts) => parts.into_iter().map(|part| part.value).collect(),
                    None => vec![operand],
                })
                .collect::<Vec<_>>();
            emit_template(body, &entries, &mut work)?;
            continue;
        }
        let Some(operands) = concatenation_operands(body, expression) else {
            match to_string_operand(
                body,
                ConcatenationPart {
                    value: expression,
                    conversion: None,
                    unboxed_as: None,
                },
            ) {
                Some((receiver, inline_dependency)) => {
                    work.push(Work::Emit(SourceStep::NullableToString {
                        inline_dependency,
                    }));
                    work.push(Work::Visit(receiver.value));
                }
                None => steps.push(SourceStep::Operand(expression)),
            }
            continue;
        };
        let node = body.expr(expression)?;
        match &node.kind {
            FirExprKind::StringTemplate(entries) => {
                emit_template(body, entries, &mut work)?;
            }
            kind => {
                let (operator, nullable_receiver, inline_dependency) = match kind {
                    FirExprKind::Binary { .. } => (true, false, None),
                    FirExprKind::Call(call) => match call.target {
                        // The checker selected the `String?` extension for a nullable receiver.
                        FirCallTarget::Intrinsic {
                            operation:
                                FirIntrinsic::StringPlus {
                                    operator,
                                    inline_dependency,
                                },
                            receiver,
                            ..
                        } => (
                            operator,
                            receiver.is_some_and(|receiver| receiver.get().is_nullable()),
                            inline_dependency,
                        ),
                        _ => return None,
                    },
                    _ => return None,
                };
                let [receiver, appended] = <[_; 2]>::try_from(operands).ok()?;
                work.push(Work::Emit(SourceStep::Plus {
                    operator,
                    nullable_receiver,
                    inline_dependency,
                }));
                work.push(Work::Visit(appended.value));
                work.push(Work::Visit(receiver.value));
            }
        }
    }
    Some(steps)
}

/// A string literal as the source wrote it.
fn is_string_literal(body: &FirBody, expression: FirExprId) -> bool {
    matches!(
        body.expr(expression).map(|node| &node.kind),
        Some(FirExprKind::Constant(crate::fir::FirConstant::String(_)))
    )
}

/// A `+` whose operands are string literals or such additions themselves: kotlinc's frontend
/// folds it into one constant before building IR.
fn literal_addition(body: &FirBody, expression: FirExprId) -> bool {
    added_operands(body, expression, is_string_literal).is_some()
}

/// The operands, in order, of a `+` over string literals, templates and such additions, one of
/// them a template: kotlinc's frontend writes all of it as one template.
fn template_addition(body: &FirBody, expression: FirExprId) -> Option<Vec<FirExprId>> {
    let operands = added_operands(body, expression, |body, operand| {
        is_string_literal(body, operand) || is_string_template(body, operand)
    })?;
    operands
        .iter()
        .any(|&operand| is_string_template(body, operand))
        .then_some(operands)
}

/// The operands, in order, of a written `+` tree whose every leaf is one `leaf` accepts.
fn added_operands(
    body: &FirBody,
    expression: FirExprId,
    leaf: fn(&FirBody, FirExprId) -> bool,
) -> Option<Vec<FirExprId>> {
    let mut pending = vec![expression];
    let mut operands = Vec::new();
    let mut additions = 0usize;
    while let Some(expression) = pending.pop() {
        if leaf(body, expression) {
            operands.push(expression);
            continue;
        }
        let node = body.expr(expression)?;
        let plus = match &node.kind {
            FirExprKind::Binary {
                operation: FirBinaryOperation::Add,
                ..
            } => true,
            FirExprKind::Call(call) => matches!(
                call.target,
                FirCallTarget::Intrinsic {
                    operation: FirIntrinsic::StringPlus { operator: true, .. },
                    ..
                }
            ),
            _ => false,
        };
        if !plus {
            return None;
        }
        let added = concatenation_operands(body, expression)?;
        additions += 1;
        pending.extend(added.into_iter().rev().map(|operand| operand.value));
    }
    (additions > 0).then_some(operands)
}

fn is_string_template(body: &FirBody, expression: FirExprId) -> bool {
    matches!(
        body.expr(expression).map(|node| &node.kind),
        Some(FirExprKind::StringTemplate(_))
    )
}

/// The direct operands of a concatenation expression.
fn concatenation_operands(body: &FirBody, expression: FirExprId) -> Option<Vec<ConcatenationPart>> {
    let node = body.expr(expression)?;
    match &node.kind {
        FirExprKind::StringTemplate(parts) => Some(
            parts
                .iter()
                .map(|&value| ConcatenationPart {
                    value,
                    conversion: None,
                    unboxed_as: None,
                })
                .collect(),
        ),
        FirExprKind::Binary {
            operation: FirBinaryOperation::Add,
            lhs,
            rhs,
            ..
        } if node.ty.get().canonical_semantic() == Ty::String => Some(vec![
            ConcatenationPart {
                value: *lhs,
                conversion: None,
                unboxed_as: None,
            },
            ConcatenationPart {
                value: *rhs,
                conversion: None,
                unboxed_as: None,
            },
        ]),
        FirExprKind::Call(call)
            if matches!(
                call.target,
                FirCallTarget::Intrinsic {
                    operation: FirIntrinsic::StringPlus { .. },
                    ..
                }
            ) =>
        {
            let receiver = call.dispatch_receiver.or(call.extension_receiver)?;
            let [FirCallArgument::Expression {
                value, conversion, ..
            }] = call.arguments.as_ref()
            else {
                return None;
            };
            Some(vec![
                ConcatenationPart {
                    value: receiver.value,
                    conversion: appended(receiver.conversion),
                    unboxed_as: None,
                },
                ConcatenationPart {
                    value: *value,
                    conversion: appended(*conversion),
                    unboxed_as: None,
                },
            ])
        }
        _ => None,
    }
}

/// The conversion an operand keeps once it is appended. `plus` takes `Any?`, but a concatenation
/// appends each operand at its own type, so the widening to that parameter is dropped; a smart cast
/// or platform-nullability check still applies to the operand.
fn appended(conversion: Option<FirConversion>) -> Option<FirConversion> {
    conversion.filter(|conversion| {
        !matches!(
            conversion.kind,
            FirConversionKind::NullabilityWidening { .. }
                | FirConversionKind::NumericWidening { .. }
        )
    })
}

/// The receiver of an `Any?.toString()` operand, which a concatenation appends itself.
fn to_string_operand(
    body: &FirBody,
    part: ConcatenationPart,
) -> Option<(ConcatenationPart, Option<crate::fir::ExternalCallableId>)> {
    let FirExprKind::Call(call) = &body.expr(part.value)?.kind else {
        return None;
    };
    let FirCallTarget::Intrinsic {
        operation: FirIntrinsic::NullableAnyToString { inline_dependency },
        receiver: declared,
        ..
    } = call.target
    else {
        return None;
    };
    if !call.arguments.is_empty() {
        return None;
    }
    let receiver = call.dispatch_receiver.or(call.extension_receiver)?;
    Some((
        ConcatenationPart {
            value: receiver.value,
            conversion: appended(receiver.conversion),
            unboxed_as: declared
                .map(|declared| declared.get().platform_lower_bound())
                .filter(|declared| declared.is_jvm_scalar())
                .filter(|_| {
                    body.expr(receiver.value)
                        .is_some_and(|value| value.ty.get().is_platform_nullable())
                }),
        },
        inline_dependency,
    ))
}

impl super::BodyLowering<'_> {
    /// `part` read as the primitive [`ConcatenationPart::unboxed_as`] names, or as it is.
    pub(super) fn unboxed_part(
        &mut self,
        part: crate::ir::ExprId,
        unboxed_as: Option<Ty>,
    ) -> crate::ir::ExprId {
        let Some(primitive) = unboxed_as else {
            return part;
        };
        let unboxed = self.ir.add_expr(crate::ir::IrExpr::type_op(
            crate::ir::IrTypeOp::ImplicitCoercion,
            part,
            primitive,
        ));
        self.ir.set_logical_type(unboxed, primitive);
        unboxed
    }

    /// The source form of the concatenation `expression` lowers to `runs`: its steps over the
    /// runs' parts, each constant operand as written, or `Flattened` when an operand the steps
    /// name is not the part the runs hold in its place.
    pub(super) fn concatenation_form(
        &mut self,
        expression: FirExprId,
        runs: &[super::constant_evaluation::TemplateRun],
        origin: crate::fir::OriginId,
    ) -> Result<crate::ir::IrConcatForm, super::FirLoweringFailure> {
        use crate::ir::{IrConcatForm, IrConcatStep};
        let Some(source) = concatenation_source(self.body, expression) else {
            return Ok(IrConcatForm::Flattened);
        };
        let mut parts = runs
            .iter()
            .enumerate()
            .filter_map(|(index, run)| match run {
                super::constant_evaluation::TemplateRun::Part(part) => Some((index, part.value)),
                super::constant_evaluation::TemplateRun::Constant { .. } => None,
            })
            .peekable();
        let mut steps = Vec::with_capacity(source.len());
        for step in source {
            let constant = |value: Option<crate::fir::FirConstant>, ty: Ty| {
                value
                    .map(|value| super::expression::lower_constant(&value, ty, origin))
                    .transpose()
            };
            let step = match step {
                SourceStep::Operand(operand) => match parts.peek() {
                    Some(&(index, value)) if value == operand => {
                        parts.next();
                        IrConcatStep::Part(u32::try_from(index).unwrap_or(u32::MAX))
                    }
                    _ => {
                        let value = self.constants.value(self.body, operand);
                        let Some((value, ty)) = value.map(|value| (value.value, value.ty)) else {
                            return Ok(IrConcatForm::Flattened);
                        };
                        match constant(Some(value), ty)? {
                            Some(value) => IrConcatStep::Constant(value),
                            None => return Ok(IrConcatForm::Flattened),
                        }
                    }
                },
                SourceStep::Literals(literals) => {
                    let value = self.constants.joined_text(self.body, &literals);
                    match constant(value, Ty::String)? {
                        Some(value) => IrConcatStep::Constant(value),
                        None => return Ok(IrConcatForm::Flattened),
                    }
                }
                SourceStep::FoldedLiterals(addition) => {
                    let value = self.constants.joined_text(self.body, &[addition]);
                    match constant(value, Ty::String)? {
                        Some(value) => steps.push(IrConcatStep::Constant(value)),
                        None => return Ok(IrConcatForm::Flattened),
                    }
                    IrConcatStep::Template(1)
                }
                SourceStep::Template(count) => IrConcatStep::Template(count),
                SourceStep::Plus {
                    operator,
                    nullable_receiver,
                    inline_dependency,
                } => IrConcatStep::Plus {
                    operator,
                    nullable_receiver,
                    inline_dependency,
                },
                SourceStep::NullableToString { inline_dependency } => {
                    IrConcatStep::NullableToString { inline_dependency }
                }
            };
            steps.push(step);
        }
        if parts.next().is_some() {
            return Ok(IrConcatForm::Flattened);
        }
        Ok(IrConcatForm::Source(steps))
    }
}
