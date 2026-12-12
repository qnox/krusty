//! One top-level function's checked body as kotlinc's IR: its declaration from the parser's unit
//! and the index, its statements and expressions from checked FIR.

use krusty_plugin_api::ir::{
    BlockIr, BodyIr, BranchIr, CallIr, CallOrigin, CallableIdentity, CallableKind, Callee, CatchIr,
    ClassKind as PluginClassKind, ClassName, Classifier, Constant, ExpressionIr, ExpressionKind,
    FunctionIr, ParameterIr, StatementIr, TryIr, TypeIdentity, ValueId, VariableIr, Visibility,
    WhenIr, WhenOrigin,
};

use crate::ast::{AnnotationRef, File, FunBody, FunDecl, Param};
use crate::compiler::ObservedBody;
use crate::diag::Span;
use crate::fir::{
    DeclarationId, FirBinaryOperation, FirCall, FirCallArgument, FirCallTarget, FirConstant,
    FirConversion, FirConversionKind, FirExprId, FirExprKind, FirIntrinsic, FirJumpKind,
    FirPropertyDispatch, FirPropertyTarget, FirStatementId, FirStatementKind, FirTypeParameterRef,
    FirUnaryOperation, LocalValueId, Origin, SyntheticOriginKind,
};
use crate::fx_hash::HashMap;
use crate::libraries::ExternalCallableKind;
use crate::types::{SemanticCallableOwner, Ty, TyKind, TypeName};

use super::call_spans::CallSpans;
use super::encoder::ModuleFunctionPosition;
use super::types::{class_name, identity, package_name, TypeParameters};
use super::Refusal;
use crate::diag::kotlinc_offsets::Utf16Offsets;

/// The function `declaration` whose checked body `observed` holds.
pub(super) fn encode_function(
    observed: &ObservedBody<'_>,
    declaration: DeclarationId,
    raw_text: &str,
    offsets: &Utf16Offsets,
    calls: &CallSpans,
    positions: &HashMap<DeclarationId, ModuleFunctionPosition>,
    owner_class: Option<(TypeName, PluginClassKind)>,
) -> Result<FunctionIr, Refusal> {
    let index = observed.index;
    let name = index
        .declaration_name(declaration)
        .unwrap_or("")
        .to_string();
    let refuse = |span: Span, what: String| Refusal {
        source: observed.source,
        span,
        what,
    };
    let Some(syntax) = observed.declarations.function(observed.file, declaration) else {
        return Err(refuse(Span::new(0, 0), format!("the function `{name}`")));
    };
    if syntax.receiver.is_some() || syntax.context_count != 0 {
        return Err(refuse(syntax.span, format!("the receivers of `{name}`")));
    }
    if !syntax.type_params.is_empty() {
        return Err(refuse(
            syntax.span,
            format!("the type parameters of `{name}`"),
        ));
    }
    if !syntax.annotations.is_empty() {
        return Err(refuse(syntax.span, format!("the annotations of `{name}`")));
    }
    let owner_kind = owner_class.map(|(_, kind)| kind);
    if let Some(modifier) = modifier(syntax, owner_kind) {
        return Err(refuse(
            syntax.span,
            format!("the `{modifier}` modifier of `{name}`"),
        ));
    }
    if let Some(annotation) = type_annotation(observed.file, syntax.span) {
        return Err(refuse(
            Span::new(annotation.at, annotation.span.hi),
            format!("an annotated type in `{name}`"),
        ));
    }
    let visibility = match index
        .declaration_header(declaration)
        .map(|header| header.visibility)
    {
        Some(crate::types::Visibility::Public) => Visibility::Public,
        Some(crate::types::Visibility::Internal) => Visibility::Internal,
        Some(crate::types::Visibility::Private) => Visibility::Private,
        Some(crate::types::Visibility::Protected) if owner_class.is_some() => Visibility::Protected,
        other => {
            return Err(refuse(
                syntax.span,
                format!("the visibility {other:?} of `{name}`"),
            ))
        }
    };
    let Some(signature) = index.signature(declaration) else {
        return Err(refuse(syntax.span, format!("the signature of `{name}`")));
    };
    let body = observed.body;
    if body.parameters().len() != syntax.params.len() {
        return Err(refuse(syntax.span, format!("the parameters of `{name}`")));
    }
    let has_dispatch_receiver = owner_class.is_some();
    let mut encoder = BodyEncoder {
        observed,
        raw_text,
        offsets,
        calls,
        positions,
        has_dispatch_receiver,
        values: Vec::new(),
    };
    if has_dispatch_receiver {
        encoder.values.push(ValueSlot::DispatchReceiver);
    }
    let mut parameters = Vec::new();
    for (parameter, written) in body.parameters().iter().zip(&syntax.params) {
        if let Some(what) = parameter_shape(written) {
            return Err(refuse(
                written.span,
                format!("{what} of the parameter `{}` of `{name}`", written.name),
            ));
        }
        encoder.values.push(ValueSlot::Local(parameter.value));
        parameters.push(ParameterIr {
            span: plugin_span(offsets, written.span),
            name: written.name.clone(),
            ty: encoder.ty(parameter.ty.get(), written.span)?,
        });
    }
    let return_type = encoder.ty(signature.result.get(), syntax.span)?;
    let (body_span, statements) = match syntax.body {
        FunBody::Block(block) | FunBody::Expr(block) => {
            let Some(span) = observed.file.expr_span(block) else {
                return Err(refuse(syntax.span, format!("the body of `{name}`")));
            };
            (span, encoder.roots(span)?)
        }
        FunBody::None => return Err(refuse(syntax.span, format!("`{name}` without a body"))),
    };
    Ok(FunctionIr {
        span: plugin_span(offsets, syntax.span),
        name,
        visibility,
        parameters,
        return_type,
        body: BodyIr {
            span: plugin_span(offsets, body_span),
            statements,
        },
    })
}

/// The first modifier of `function` that [`FunctionIr`] does not carry, which kotlinc's IR records.
/// The others it could write are refused before this: `operator` and `infix` need a receiver,
/// `external` has no body, `inline` is not checked as an ordinary body, and `actual` needs a
/// multiplatform module.
fn modifier(function: &FunDecl, owner_class: Option<PluginClassKind>) -> Option<&'static str> {
    if function.is_suspend() {
        Some("suspend")
    } else if function.is_tailrec() {
        Some("tailrec")
    } else if function.is_override() {
        Some("override")
    } else if function.is_abstract() {
        Some("abstract")
    } else if function.is_open() && owner_class != Some(PluginClassKind::Interface) {
        Some("open")
    } else {
        None
    }
}

/// The first type-use annotation written in `span`: on a parameter, the return type, a local, or a
/// type argument nested in any of them. [`TypeIdentity`] has room for a type's annotations, but the
/// encoder does not resolve them, so an annotated type is refused
/// rather than published as the same type without them.
///
/// [`TypeIdentity`]: krusty_plugin_api::ir::TypeIdentity
fn type_annotation(file: &File, span: Span) -> Option<&AnnotationRef> {
    file.type_annotations
        .iter()
        .filter(|(start, _)| (span.lo..span.hi).contains(*start))
        .min_by_key(|(start, _)| **start)
        .and_then(|(_, annotations)| annotations.first())
}

/// What `parameter` has that [`ParameterIr`] does not carry, which kotlinc's IR records. Its
/// `crossinline` and `noinline` modifiers belong to an `inline` function, which is refused before
/// this.
fn parameter_shape(parameter: &Param) -> Option<&'static str> {
    if !parameter.annotations.is_empty() {
        Some("the annotations")
    } else if parameter.is_vararg {
        Some("the `vararg` modifier")
    } else if parameter.default.is_some() {
        Some("the default value")
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ValueSlot {
    DispatchReceiver,
    Local(LocalValueId),
}

struct BodyEncoder<'a, 'o> {
    observed: &'a ObservedBody<'o>,
    raw_text: &'a str,
    offsets: &'a Utf16Offsets,
    calls: &'a CallSpans,
    positions: &'a HashMap<DeclarationId, ModuleFunctionPosition>,
    has_dispatch_receiver: bool,
    /// Lexical stack of active value declarations: optional `<this>`, parameters, then locals in
    /// active scopes.
    values: Vec<ValueSlot>,
}

impl BodyEncoder<'_, '_> {
    fn refuse(&self, span: Span, what: impl Into<String>) -> Refusal {
        Refusal {
            source: self.observed.source,
            span,
            what: what.into(),
        }
    }

    fn ty(&self, ty: Ty, span: Span) -> Result<krusty_plugin_api::ir::TypeIdentity, Refusal> {
        identity(ty, TypeParameters::NONE).map_err(|what| self.refuse(span, what))
    }

    /// The source span `origin` names, refusing a compiler-generated one: the plugin IR gives
    /// every element the offsets of the source that wrote it.
    fn span(&self, origin: crate::fir::OriginId) -> Result<Span, Refusal> {
        match self.observed.source_map.origins().get(origin) {
            Some(Origin::Source { span, .. }) => Ok(span),
            Some(Origin::Synthetic {
                cause,
                kind: SyntheticOriginKind::StringTemplateLiteral,
            }) => self.span(cause),
            Some(Origin::Synthetic { cause, kind }) => {
                let span = self
                    .observed
                    .source_map
                    .origins()
                    .source_span(cause)
                    .map_or(Span::new(0, 0), |(_, span)| span);
                Err(self.refuse(span, format!("compiler-generated code ({kind:?})")))
            }
            None => Err(self.refuse(Span::new(0, 0), "code with no recorded origin")),
        }
    }

    /// The body's statements: a block body's own, or an expression body's expression returned at
    /// the body's end, as kotlinc builds one.
    fn roots(&mut self, body_span: Span) -> Result<Vec<StatementIr>, Refusal> {
        let body = self.observed.body;
        if body.has_implicit_return() {
            let [root] = body.roots() else {
                return Err(self.refuse(body_span, "an expression body of several roots"));
            };
            let Some(FirStatementKind::Expression(value)) =
                body.statement(*root).map(|statement| &statement.kind)
            else {
                return Err(self.refuse(body_span, "an expression body that is not an expression"));
            };
            let value = self.expression(*value)?;
            let end = plugin_span(self.offsets, Span::new(body_span.hi, body_span.hi));
            return Ok(vec![StatementIr::Expression(ExpressionIr {
                span: end,
                kind: ExpressionKind::Return(Box::new(value)),
            })]);
        }
        let mut statements = Vec::new();
        for &root in body.roots() {
            match body.statement(root).map(|statement| &statement.kind) {
                Some(FirStatementKind::Expression(expression)) => {
                    match body.expr(*expression).map(|expression| &expression.kind) {
                        Some(FirExprKind::Block {
                            statements: block,
                            result,
                        }) => {
                            for &statement in block.iter() {
                                statements.push(self.statement(statement)?);
                            }
                            if let Some(result) = result {
                                statements.push(StatementIr::Expression(self.expression(*result)?));
                            }
                        }
                        _ => statements.push(self.statement(root)?),
                    }
                }
                _ => statements.push(self.statement(root)?),
            }
        }
        Ok(statements)
    }

    fn statement(&mut self, id: FirStatementId) -> Result<StatementIr, Refusal> {
        let body = self.observed.body;
        let Some(statement) = body.statement(id) else {
            return Err(self.refuse(Span::new(0, 0), "a statement missing from its body"));
        };
        let span = self.span(statement.origin)?;
        match &statement.kind {
            FirStatementKind::Expression(expression) => {
                Ok(StatementIr::Expression(self.expression(*expression)?))
            }
            FirStatementKind::Local {
                target,
                ty,
                mutable,
                lateinit,
                deferred,
                initializer,
                conversion,
            } => {
                if *lateinit {
                    return Err(self.refuse(span, "a `lateinit` local"));
                }
                let Some(name) = body.debug_value_name(*target) else {
                    return Err(self.refuse(span, "a local the compiler introduced"));
                };
                let initializer = match (deferred, initializer) {
                    (false, Some(initializer)) => {
                        Some(self.converted(*initializer, *conversion, span)?)
                    }
                    _ => None,
                };
                self.values.push(ValueSlot::Local(*target));
                Ok(StatementIr::Variable(VariableIr {
                    span: plugin_span(self.offsets, span),
                    name: name.to_string(),
                    ty: self.ty(ty.get(), span)?,
                    mutable: *mutable,
                    initializer,
                }))
            }
            other => Err(self.refuse(span, format!("the statement {}", statement_kind(other)))),
        }
    }

    /// `value` as its consumer receives it. kotlinc's IR spells no widening to a nullable
    /// supertype, since every value of a type is a value of its supertypes; any other conversion
    /// is an IR element of its own.
    fn converted(
        &mut self,
        value: FirExprId,
        conversion: Option<FirConversion>,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        match conversion.map(|conversion| conversion.kind) {
            None | Some(FirConversionKind::NullabilityWidening { .. }) => self.expression(value),
            Some(FirConversionKind::NumericWidening { to }) => {
                let inner = self.expression(value)?;
                let from_ty = self
                    .observed
                    .body
                    .expr(value)
                    .map(|expr| self.actualized_scalar_ty(expr.ty.get()))
                    .ok_or_else(|| self.refuse(span, "missing widened expression"))?;
                let to_ty = self.actualized_scalar_ty(to.get());
                if from_ty == to_ty {
                    return Ok(inner);
                }
                if !from_ty.is_numeric_or_char() || !to_ty.is_numeric() {
                    return Err(self.refuse(span, "a non-scalar numeric widening"));
                }
                let TypeIdentity {
                    classifier:
                        Classifier::Class {
                            class: from_class, ..
                        },
                    ..
                } = self.ty(from_ty, span)?
                else {
                    return Err(self.refuse(span, "a non-class numeric widening source"));
                };
                let to_identity = self.ty(to_ty, span)?;
                let Classifier::Class {
                    class: to_class, ..
                } = &to_identity.classifier
                else {
                    return Err(self.refuse(span, "a non-class numeric widening target"));
                };
                let target_name = to_class
                    .classes
                    .last()
                    .ok_or_else(|| self.refuse(span, "an unnamed numeric widening target"))?;
                Ok(ExpressionIr {
                    span: inner.span,
                    kind: ExpressionKind::Call(Box::new(CallIr {
                        callee: Callee::External(Box::new(CallableIdentity {
                            kind: CallableKind::Function {
                                name: format!("to{target_name}"),
                            },
                            package: from_class.package,
                            classes: from_class.classes,
                            type_parameters: 0,
                            context_parameters: Vec::new(),
                            extension_receiver: None,
                            value_parameters: Vec::new(),
                        })),
                        origin: CallOrigin::None,
                        ty: to_identity,
                        type_arguments: Vec::new(),
                        arguments: vec![Some(inner)],
                    })),
                })
            }
            Some(other) => {
                Err(self.refuse(span, format!("the conversion {}", conversion_kind(&other))))
            }
        }
    }

    fn value(&self, value: LocalValueId, span: Span) -> Result<ValueId, Refusal> {
        self.values
            .iter()
            .rposition(|&slot| slot == ValueSlot::Local(value))
            .map(|id| ValueId(id as u32))
            .ok_or_else(|| self.refuse(span, "a value the compiler introduced"))
    }

    fn expression(&mut self, id: FirExprId) -> Result<ExpressionIr, Refusal> {
        let body = self.observed.body;
        let Some(expression) = body.expr(id) else {
            return Err(self.refuse(Span::new(0, 0), "an expression missing from its body"));
        };
        if matches!(
            &expression.kind,
            FirExprKind::ImplicitReceiver {
                current: true,
                depth: 0
            } if self.has_dispatch_receiver
        ) {
            if let Some(Origin::Synthetic {
                cause,
                kind: SyntheticOriginKind::ImplicitReceiver,
            }) = self.observed.source_map.origins().get(expression.origin)
            {
                let cause_span = self.span(cause)?;
                return if self.calls.is_explicit_this(cause_span) {
                    Ok(ExpressionIr {
                        span: plugin_span(self.offsets, cause_span),
                        kind: ExpressionKind::GetValue(ValueId(0)),
                    })
                } else {
                    let ir_span = self.calls.get(cause_span).unwrap_or(cause_span);
                    Ok(ExpressionIr {
                        span: plugin_span(self.offsets, ir_span),
                        kind: ExpressionKind::GetImplicitArgument(ValueId(0)),
                    })
                };
            }
        }
        if let FirExprKind::SingletonValue { classifier } = &expression.kind {
            if matches!(
                self.observed.source_map.origins().get(expression.origin),
                Some(Origin::Synthetic {
                    kind: SyntheticOriginKind::ImplicitReceiver,
                    ..
                })
            ) {
                return Ok(ExpressionIr {
                    span: krusty_plugin_api::ir::Span::UNDEFINED,
                    kind: ExpressionKind::GetObject(class_name(*classifier)),
                });
            }
        }
        let span = self.span(expression.origin)?;
        let kind = match &expression.kind {
            FirExprKind::Constant(constant) => {
                if body.is_constant_read(id) {
                    return Err(self.refuse(span, "a read of a constant"));
                }
                ExpressionKind::Constant(self.constant(constant, expression.ty.get(), span)?)
            }
            FirExprKind::ImplicitReceiver {
                current: true,
                depth: 0,
            } if self.has_dispatch_receiver => ExpressionKind::GetValue(ValueId(0)),
            FirExprKind::SingletonValue { classifier } => {
                ExpressionKind::GetObject(class_name(*classifier))
            }
            FirExprKind::ValueRead(value) => ExpressionKind::GetValue(self.value(*value, span)?),
            FirExprKind::ValueWrite {
                target,
                value,
                conversion,
            } => {
                let target = self.value(*target, span)?;
                ExpressionKind::SetValue {
                    value: target,
                    to: Box::new(self.converted(*value, *conversion, span)?),
                }
            }
            FirExprKind::Jump {
                kind: FirJumpKind::Return { target_depth: 0 },
                value: Some(value),
                ..
            } => ExpressionKind::Return(Box::new(self.expression(*value)?)),
            FirExprKind::Call(call) => {
                let call = self.call(call, expression.ty.get(), span)?;
                let Some(written) = self.calls.get(span) else {
                    return Err(self.refuse(span, "a call not written as a call"));
                };
                return Ok(ExpressionIr {
                    span: plugin_span(self.offsets, written),
                    kind: ExpressionKind::Call(Box::new(call)),
                });
            }
            FirExprKind::PropertyRead {
                target,
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                substitutions,
            } => {
                if extension_receiver.is_some()
                    || !context_arguments.is_empty()
                    || !substitutions.is_empty()
                {
                    return Err(self.refuse(
                        span,
                        "a property read with an extension receiver, context or type arguments",
                    ));
                }
                let call = self.property_call(
                    target,
                    dispatch_receiver.as_ref(),
                    None,
                    expression.ty.get(),
                    span,
                )?;
                let Some(written) = self.calls.get(span) else {
                    return Err(self.refuse(span, "a property read not written as one"));
                };
                return Ok(ExpressionIr {
                    span: plugin_span(self.offsets, written),
                    kind: ExpressionKind::Call(Box::new(call)),
                });
            }
            FirExprKind::PropertyWrite {
                target,
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                value,
                conversion,
                substitutions,
            } => {
                if extension_receiver.is_some()
                    || !context_arguments.is_empty()
                    || !substitutions.is_empty()
                {
                    return Err(self.refuse(
                        span,
                        "a property write with an extension receiver, context or type arguments",
                    ));
                }
                let call = self.property_call(
                    target,
                    dispatch_receiver.as_ref(),
                    Some((*value, *conversion)),
                    expression.ty.get(),
                    span,
                )?;
                // A write through a receiver starts at the property's name, as a read does.
                let written = if dispatch_receiver.is_some() {
                    self.calls
                        .get(span)
                        .ok_or_else(|| self.refuse(span, "a property write not written as one"))?
                } else {
                    span
                };
                return Ok(ExpressionIr {
                    span: plugin_span(self.offsets, written),
                    kind: ExpressionKind::Call(Box::new(call)),
                });
            }
            FirExprKind::Block { statements, result } => {
                let saved = self.values.len();
                let mut block_stmts =
                    Vec::with_capacity(statements.len() + usize::from(result.is_some()));
                let encoded = (|| {
                    for &statement in statements.iter() {
                        block_stmts.push(self.statement(statement)?);
                    }
                    if let Some(result) = result {
                        block_stmts.push(StatementIr::Expression(self.expression(*result)?));
                    }
                    Ok(ExpressionKind::Block(Box::new(BlockIr {
                        ty: self.ty(expression.ty.get(), span)?,
                        statements: block_stmts,
                    })))
                })();
                self.values.truncate(saved);
                encoded?
            }
            FirExprKind::StringTemplate(parts) => {
                ExpressionKind::StringConcatenation(self.string_template(parts, span)?)
            }
            FirExprKind::Unary {
                operation: FirUnaryOperation::BooleanNot,
                operand,
            } => {
                let operand = self.expression(*operand)?;
                ExpressionKind::Call(Box::new(self.boolean_not_call(operand, CallOrigin::None)))
            }
            FirExprKind::Equality {
                operation,
                lhs,
                rhs,
                ..
            } => return self.binary_operator(*operation, *lhs, *rhs, span),
            FirExprKind::Binary {
                operation,
                lhs,
                rhs,
                ..
            } => return self.binary_operator(*operation, *lhs, *rhs, span),
            FirExprKind::ComparisonCall { operation, call } => {
                return self.comparison_call(*operation, call, span);
            }
            FirExprKind::Conditional {
                condition,
                then_branch,
                then_conversion,
                else_branch,
                else_conversion,
                deeply_exhaustive,
            } => {
                let cond_ir = self.expression(*condition)?;
                let mut then_ir = self.converted(*then_branch, *then_conversion, span)?;
                let when_ty = self.ty(expression.ty.get(), span)?;
                if !*deeply_exhaustive {
                    if let ExpressionKind::Block(block) = &mut then_ir.kind {
                        block.ty = when_ty.clone();
                    }
                }
                let branch_span = krusty_plugin_api::ir::Span {
                    start: cond_ir.span.start,
                    end: then_ir.span.end,
                };
                let mut branches = vec![BranchIr {
                    span: branch_span,
                    condition: cond_ir,
                    result: then_ir,
                }];
                if *deeply_exhaustive {
                    let else_ir = self.converted(*else_branch, *else_conversion, span)?;
                    branches.push(BranchIr {
                        span: else_ir.span,
                        condition: bool_const(else_ir.span, true),
                        result: else_ir,
                    });
                }
                ExpressionKind::When(Box::new(WhenIr {
                    ty: when_ty,
                    origin: WhenOrigin::If,
                    branches,
                }))
            }
            FirExprKind::Throw(value) => ExpressionKind::Throw(Box::new(self.expression(*value)?)),
            FirExprKind::Try {
                body: try_body,
                catches,
                finally,
            } => {
                let try_result = Box::new(self.expression(*try_body)?);
                let mut encoded_catches = Vec::with_capacity(catches.len());
                for catch in catches.iter() {
                    let catch_span = self.span(catch.origin)?;
                    let param_ty = self.ty(catch.parameter_ty.get(), catch_span)?;
                    let param_name = self
                        .observed
                        .body
                        .debug_value_name(catch.parameter)
                        .unwrap_or("_")
                        .to_string();
                    let saved = self.values.len();
                    self.values.push(ValueSlot::Local(catch.parameter));
                    let result = self.expression(catch.body);
                    self.values.truncate(saved);
                    let result = result?;
                    let param_span = plugin_span(self.offsets, catch_span);
                    let catch_start = self
                        .calls
                        .catch_keyword(catch_span)
                        .map(|kw| plugin_span(self.offsets, kw).start)
                        .unwrap_or(param_span.start);
                    encoded_catches.push(CatchIr {
                        span: krusty_plugin_api::ir::Span {
                            start: catch_start,
                            end: result.span.end,
                        },
                        parameter: VariableIr {
                            span: param_span,
                            name: param_name,
                            ty: param_ty,
                            mutable: false,
                            initializer: None,
                        },
                        result,
                    });
                }
                let finally = finally
                    .map(|expr| self.expression(expr).map(Box::new))
                    .transpose()?;
                ExpressionKind::Try(Box::new(TryIr {
                    ty: self.ty(expression.ty.get(), span)?,
                    try_result,
                    catches: encoded_catches,
                    finally,
                }))
            }
            other => {
                return Err(self.refuse(span, format!("the expression {}", expression_kind(other))))
            }
        };
        Ok(ExpressionIr {
            span: plugin_span(self.offsets, span),
            kind,
        })
    }

    fn boolean_not_call(&self, receiver: ExpressionIr, origin: CallOrigin) -> CallIr {
        CallIr {
            callee: Callee::External(Box::new(CallableIdentity {
                kind: CallableKind::Function { name: "not".into() },
                package: "kotlin".into(),
                classes: vec!["Boolean".into()],
                type_parameters: 0,
                context_parameters: Vec::new(),
                extension_receiver: None,
                value_parameters: Vec::new(),
            })),
            origin,
            ty: bool_type(),
            type_arguments: Vec::new(),
            arguments: vec![Some(receiver)],
        }
    }

    fn binary_operator(
        &mut self,
        operation: FirBinaryOperation,
        lhs: FirExprId,
        rhs: FirExprId,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let ir_span = plugin_span(self.offsets, span);
        match operation {
            FirBinaryOperation::Equal
            | FirBinaryOperation::NotEqual
            | FirBinaryOperation::ReferentialEqual
            | FirBinaryOperation::ReferentialNotEqual => {
                let lhs_ir = self.expression(lhs)?;
                let rhs_ir = self.expression(rhs)?;
                let (fn_name, origin, wrap_not) = match operation {
                    FirBinaryOperation::Equal => ("EQEQ", CallOrigin::Eqeq, false),
                    FirBinaryOperation::NotEqual => ("EQEQ", CallOrigin::Excleq, true),
                    FirBinaryOperation::ReferentialEqual => ("EQEQEQ", CallOrigin::Eqeqeq, false),
                    FirBinaryOperation::ReferentialNotEqual => {
                        ("EQEQEQ", CallOrigin::Excleqeq, true)
                    }
                    _ => unreachable!(),
                };
                let eq_call = ExpressionIr {
                    span: ir_span,
                    kind: ExpressionKind::Call(Box::new(CallIr {
                        callee: Callee::External(Box::new(CallableIdentity {
                            kind: CallableKind::Function {
                                name: fn_name.into(),
                            },
                            package: "kotlin.internal.ir".into(),
                            classes: Vec::new(),
                            type_parameters: 0,
                            context_parameters: Vec::new(),
                            extension_receiver: None,
                            value_parameters: vec![any_nullable_type(), any_nullable_type()],
                        })),
                        origin,
                        ty: bool_type(),
                        type_arguments: Vec::new(),
                        arguments: vec![Some(lhs_ir), Some(rhs_ir)],
                    })),
                };
                Ok(if wrap_not {
                    ExpressionIr {
                        span: ir_span,
                        kind: ExpressionKind::Call(Box::new(
                            self.boolean_not_call(eq_call, origin),
                        )),
                    }
                } else {
                    eq_call
                })
            }
            FirBinaryOperation::Less
            | FirBinaryOperation::LessOrEqual
            | FirBinaryOperation::Greater
            | FirBinaryOperation::GreaterOrEqual => {
                let lhs_ty = self
                    .observed
                    .body
                    .expr(lhs)
                    .map(|expr| expr.ty.get())
                    .ok_or_else(|| self.refuse(span, "missing comparison operand"))?;
                let rhs_ty = self
                    .observed
                    .body
                    .expr(rhs)
                    .map(|expr| expr.ty.get())
                    .ok_or_else(|| self.refuse(span, "missing comparison operand"))?;
                if lhs_ty != rhs_ty {
                    return Err(self.refuse(span, "a comparison between differing operand types"));
                }
                let param_ty = self.ty(lhs_ty, span)?;
                let lhs_ir = self.expression(lhs)?;
                let rhs_ir = self.expression(rhs)?;
                self.relational_ir_call(operation, param_ty, lhs_ir, rhs_ir, span)
            }
            FirBinaryOperation::BooleanAnd => {
                let lhs_ir = self.expression(lhs)?;
                let rhs_ir = self.expression(rhs)?;
                let rhs_span = rhs_ir.span;
                Ok(ExpressionIr {
                    span: ir_span,
                    kind: ExpressionKind::When(Box::new(WhenIr {
                        ty: bool_type(),
                        origin: WhenOrigin::AndAnd,
                        branches: vec![
                            BranchIr {
                                span: ir_span,
                                condition: lhs_ir,
                                result: rhs_ir,
                            },
                            BranchIr {
                                span: rhs_span,
                                condition: bool_const(rhs_span, true),
                                result: bool_const(rhs_span, false),
                            },
                        ],
                    })),
                })
            }
            FirBinaryOperation::BooleanOr => {
                let lhs_ir = self.expression(lhs)?;
                let rhs_ir = self.expression(rhs)?;
                let lhs_span = lhs_ir.span;
                let rhs_span = rhs_ir.span;
                Ok(ExpressionIr {
                    span: ir_span,
                    kind: ExpressionKind::When(Box::new(WhenIr {
                        ty: bool_type(),
                        origin: WhenOrigin::OrOr,
                        branches: vec![
                            BranchIr {
                                span: lhs_span,
                                condition: lhs_ir,
                                result: bool_const(lhs_span, true),
                            },
                            BranchIr {
                                span: rhs_span,
                                condition: bool_const(rhs_span, true),
                                result: rhs_ir,
                            },
                        ],
                    })),
                })
            }
            other => Err(self.refuse(span, format!("the binary operation {other:?}"))),
        }
    }

    fn comparison_call(
        &mut self,
        operation: FirBinaryOperation,
        call: &FirCall,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let ir_span = plugin_span(self.offsets, span);
        let (_, origin) = self.relational_spec(operation, span)?;
        let compare_call = if let FirCallTarget::Intrinsic {
            operation:
                FirIntrinsic::PrimitiveCompare {
                    operand,
                    direct_relational,
                },
            ..
        } = &call.target
        {
            let (lhs, rhs, rhs_conv, lhs_ty, rhs_ty) =
                self.primitive_compare_operands(call, span)?;
            if *direct_relational
                && operand.get().is_numeric()
                && lhs_ty != Ty::Char
                && rhs_ty != Ty::Char
            {
                let param_ty = self.ty(operand.get(), span)?;
                let lhs_ir = self.converted(lhs.value, lhs.conversion, span)?;
                let rhs_ir = self.converted(rhs, rhs_conv, span)?;
                return self.relational_ir_call(operation, param_ty, lhs_ir, rhs_ir, span);
            }
            self.primitive_compare_to_call(operand.get(), call, origin, span)?
        } else {
            let mut compare_call = self.call(call, Ty::Int, span)?;
            compare_call.origin = origin;
            compare_call
        };

        let cmp_ir = ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Call(Box::new(compare_call)),
        };
        let zero = ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Constant(Constant::Int(0)),
        };
        self.relational_ir_call(operation, int_type(), cmp_ir, zero, span)
    }

    fn primitive_compare_operands<'c>(
        &self,
        call: &'c FirCall,
        span: Span,
    ) -> Result<
        (
            &'c crate::fir::FirReceiver,
            FirExprId,
            Option<FirConversion>,
            Ty,
            Ty,
        ),
        Refusal,
    > {
        let Some(lhs) = &call.dispatch_receiver else {
            return Err(self.refuse(span, "missing primitive comparison receiver"));
        };
        let [FirCallArgument::Expression {
            parameter: 0,
            value: rhs,
            conversion: rhs_conv,
        }] = call.arguments.as_ref()
        else {
            return Err(self.refuse(span, "unsupported primitive comparison arguments"));
        };
        let lhs_ty = self
            .observed
            .body
            .expr(lhs.value)
            .map(|expr| self.actualized_scalar_ty(expr.ty.get()))
            .ok_or_else(|| self.refuse(span, "missing primitive comparison receiver"))?;
        let rhs_ty = self
            .observed
            .body
            .expr(*rhs)
            .map(|expr| self.actualized_scalar_ty(expr.ty.get()))
            .ok_or_else(|| self.refuse(span, "missing primitive comparison argument"))?;
        Ok((lhs, *rhs, *rhs_conv, lhs_ty, rhs_ty))
    }

    fn actualized_scalar_ty(&self, ty: Ty) -> Ty {
        let ty = ty.canonical_semantic();
        if let TyKind::Obj(name, arguments) = ty.kind() {
            if arguments.is_empty()
                && self
                    .observed
                    .index
                    .source_fragments()
                    .is_aliased_expect(name)
            {
                if let Some(header) = self.observed.index.type_alias_by_identity(name) {
                    return header.expansion.get().canonical_semantic();
                }
            }
        }
        ty
    }

    fn primitive_compare_to_call(
        &mut self,
        operand: Ty,
        call: &FirCall,
        origin: CallOrigin,
        span: Span,
    ) -> Result<CallIr, Refusal> {
        let (lhs, rhs, rhs_conv, lhs_ty, rhs_ty) = self.primitive_compare_operands(call, span)?;
        let (owner_ty, param_ty, lhs_ir, rhs_ir) =
            if is_scalar_primitive(lhs_ty) && is_scalar_primitive(rhs_ty) {
                (
                    lhs_ty,
                    rhs_ty,
                    self.expression(lhs.value)?,
                    self.expression(rhs)?,
                )
            } else {
                (
                    operand,
                    operand,
                    self.converted(lhs.value, lhs.conversion, span)?,
                    self.converted(rhs, rhs_conv, span)?,
                )
            };
        let TypeIdentity {
            classifier: Classifier::Class { class, .. },
            ..
        } = self.ty(owner_ty, span)?
        else {
            return Err(self.refuse(span, "non-class primitive compareTo receiver"));
        };
        let param_identity = self.ty(param_ty, span)?;
        Ok(CallIr {
            callee: Callee::External(Box::new(CallableIdentity {
                kind: CallableKind::Function {
                    name: "compareTo".into(),
                },
                package: class.package,
                classes: class.classes,
                type_parameters: 0,
                context_parameters: Vec::new(),
                extension_receiver: None,
                value_parameters: vec![param_identity],
            })),
            origin,
            ty: int_type(),
            type_arguments: Vec::new(),
            arguments: vec![Some(lhs_ir), Some(rhs_ir)],
        })
    }

    fn relational_spec(
        &self,
        operation: FirBinaryOperation,
        span: Span,
    ) -> Result<(&'static str, CallOrigin), Refusal> {
        Ok(match operation {
            FirBinaryOperation::Less => ("less", CallOrigin::Lt),
            FirBinaryOperation::LessOrEqual => ("lessOrEqual", CallOrigin::Lteq),
            FirBinaryOperation::Greater => ("greater", CallOrigin::Gt),
            FirBinaryOperation::GreaterOrEqual => ("greaterOrEqual", CallOrigin::Gteq),
            other => return Err(self.refuse(span, format!("the comparison operation {other:?}"))),
        })
    }

    fn relational_ir_call(
        &self,
        operation: FirBinaryOperation,
        param_ty: TypeIdentity,
        lhs_ir: ExpressionIr,
        rhs_ir: ExpressionIr,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let ir_span = plugin_span(self.offsets, span);
        let (fn_name, origin) = self.relational_spec(operation, span)?;
        Ok(ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(CallableIdentity {
                    kind: CallableKind::Function {
                        name: fn_name.into(),
                    },
                    package: "kotlin.internal.ir".into(),
                    classes: Vec::new(),
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters: vec![param_ty.clone(), param_ty],
                })),
                origin,
                ty: bool_type(),
                type_arguments: Vec::new(),
                arguments: vec![Some(lhs_ir), Some(rhs_ir)],
            })),
        })
    }

    fn string_template(
        &mut self,
        parts: &[FirExprId],
        span: Span,
    ) -> Result<Vec<ExpressionIr>, Refusal> {
        let bytes = self.raw_text.as_bytes();
        let delim = if self
            .raw_text
            .get(span.lo as usize..span.hi as usize)
            .is_some_and(|s| s.starts_with("\"\"\""))
        {
            3u32
        } else {
            1u32
        };
        let content_lo = (span.lo + delim).min(span.hi);
        let content_hi = span.hi.saturating_sub(delim).max(content_lo);
        let mut token_ranges: Vec<Option<(u32, u32)>> = Vec::with_capacity(parts.len());
        for &part_id in parts {
            let Some(part_expr) = self.observed.body.expr(part_id) else {
                return Err(self.refuse(span, "an expression missing from its body"));
            };
            let is_literal = matches!(
                self.observed.source_map.origins().get(part_expr.origin),
                Some(Origin::Synthetic {
                    kind: SyntheticOriginKind::StringTemplateLiteral,
                    ..
                })
            );
            if is_literal {
                token_ranges.push(None);
                continue;
            }
            let expr_span = self.span(part_expr.origin)?;
            let mut left = expr_span.lo as usize;
            while left > content_lo as usize && bytes[left - 1].is_ascii_whitespace() {
                left -= 1;
            }
            let range = if left >= (content_lo as usize) + 2
                && bytes[left - 2] == b'$'
                && bytes[left - 1] == b'{'
            {
                let mut right = expr_span.hi as usize;
                while right < content_hi as usize && bytes[right].is_ascii_whitespace() {
                    right += 1;
                }
                if right < content_hi as usize && bytes[right] == b'}' {
                    ((left - 2) as u32, (right + 1) as u32)
                } else {
                    (expr_span.lo, expr_span.hi)
                }
            } else if expr_span.lo > content_lo && bytes[(expr_span.lo - 1) as usize] == b'$' {
                (expr_span.lo - 1, expr_span.hi)
            } else {
                (expr_span.lo, expr_span.hi)
            };
            token_ranges.push(Some(range));
        }

        let mut encoded = Vec::with_capacity(parts.len());
        let mut pos = content_lo;
        for (idx, &part_id) in parts.iter().enumerate() {
            if let Some((_, tok_hi)) = token_ranges[idx] {
                encoded.push(self.expression(part_id)?);
                pos = tok_hi;
            } else {
                let end = token_ranges[idx + 1..]
                    .iter()
                    .flatten()
                    .next()
                    .map_or(content_hi, |&(tok_lo, _)| tok_lo);
                let lit_span = Span::new(pos, end.max(pos));
                let mut expr_ir = self.expression(part_id)?;
                expr_ir.span = plugin_span(self.offsets, lit_span);
                encoded.push(expr_ir);
                pos = end.max(pos);
            }
        }
        Ok(encoded)
    }

    fn constant(&self, constant: &FirConstant, ty: Ty, span: Span) -> Result<Constant, Refusal> {
        Ok(match constant {
            FirConstant::Boolean(value) => Constant::Boolean(*value),
            FirConstant::Int(value) if ty == Ty::Byte => Constant::Byte(
                i8::try_from(*value)
                    .map_err(|_| self.refuse(span, "a Byte constant out of range"))?,
            ),
            FirConstant::Int(value) if ty == Ty::Short => Constant::Short(
                i16::try_from(*value)
                    .map_err(|_| self.refuse(span, "a Short constant out of range"))?,
            ),
            FirConstant::Int(value) if ty == Ty::Int => Constant::Int(
                i32::try_from(*value)
                    .map_err(|_| self.refuse(span, "an Int constant out of range"))?,
            ),
            FirConstant::Long(value) => Constant::Long(*value),
            FirConstant::Float(value) => Constant::FloatBits(value.to_bits()),
            FirConstant::Double(value) => Constant::DoubleBits(value.to_bits()),
            FirConstant::Char(value) => Constant::Char(*value),
            FirConstant::String(value) => Constant::String(
                value
                    .as_str()
                    .ok_or_else(|| self.refuse(span, "a string with an unpaired surrogate"))?
                    .to_string(),
            ),
            FirConstant::Null => Constant::Null(self.ty(ty, span)?),
            other => {
                return Err(self.refuse(span, format!("the constant {other:?} of type {ty:?}")))
            }
        })
    }

    fn call(&mut self, call: &FirCall, ty: Ty, span: Span) -> Result<CallIr, Refusal> {
        let (callee, layout) = match &call.target {
            FirCallTarget::Module(callable) => self.module_callee(*callable, span)?,
            FirCallTarget::External { declaration, .. } => {
                let receiver = match &call.dispatch_receiver {
                    Some(receiver) => Some(self.receiver_class(receiver.value, span)?),
                    None => None,
                };
                self.external_callee(*declaration, receiver, span)?
            }
            FirCallTarget::Intrinsic {
                operation:
                    FirIntrinsic::PrimitiveCompare {
                        operand,
                        direct_relational: _,
                    },
                ..
            } => {
                return self.primitive_compare_to_call(operand.get(), call, CallOrigin::None, span);
            }
            FirCallTarget::Intrinsic { .. } => {
                return Err(self.refuse(span, "a call to a compiler intrinsic"))
            }
            FirCallTarget::Classifier { .. } => {
                return Err(self.refuse(span, "a call through a classifier"))
            }
            FirCallTarget::Super { .. } => return Err(self.refuse(span, "a `super` call")),
        };
        let mut arguments: Vec<Option<ExpressionIr>> = Vec::new();
        match (layout.dispatch, &call.dispatch_receiver) {
            (true, Some(receiver)) => arguments.push(Some(self.converted(
                receiver.value,
                receiver.conversion,
                span,
            )?)),
            (false, None) => {}
            _ => return Err(self.refuse(span, "a call's dispatch receiver")),
        }
        match (layout.extension, &call.extension_receiver) {
            (true, Some(receiver)) => arguments.push(Some(self.converted(
                receiver.value,
                receiver.conversion,
                span,
            )?)),
            (false, None) => {}
            _ => return Err(self.refuse(span, "a call's extension receiver")),
        }
        let first = arguments.len();
        arguments.resize_with(first + layout.values, || None);
        for argument in call.arguments.iter() {
            match argument {
                FirCallArgument::Expression {
                    parameter,
                    value,
                    conversion,
                } if (*parameter as usize) < layout.values => {
                    arguments[first + *parameter as usize] =
                        Some(self.converted(*value, *conversion, span)?);
                }
                FirCallArgument::Default { parameter, .. }
                    if (*parameter as usize) < layout.values => {}
                FirCallArgument::Expression { .. } | FirCallArgument::Default { .. } => {
                    return Err(self.refuse(span, "an argument beyond the callee's parameters"))
                }
                FirCallArgument::Vararg { .. } => {
                    return Err(self.refuse(span, "a vararg argument"))
                }
            }
        }
        let mut type_arguments = vec![None; layout.type_parameters];
        for substitution in call.substitutions.iter() {
            let ordinal = match substitution.parameter {
                FirTypeParameterRef::External { ordinal, .. } => ordinal as usize,
                FirTypeParameterRef::Module(_) => {
                    return Err(self.refuse(span, "a type argument of a module function"))
                }
            };
            let Some(slot) = type_arguments.get_mut(ordinal) else {
                return Err(self.refuse(span, "a type argument beyond the callee's"));
            };
            *slot = Some(self.ty(substitution.value.get(), span)?);
        }
        let type_arguments = type_arguments
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| self.refuse(span, "a call with a type argument left uninferred"))?;
        Ok(CallIr {
            callee,
            origin: CallOrigin::None,
            ty: self.ty(ty, span)?,
            type_arguments,
            arguments,
        })
    }

    /// A read of a dependency property as the call of its getter, or, when `written` carries the
    /// assigned value, a write as the call of its setter: kotlinc's IR spells both as calls.
    fn property_call(
        &mut self,
        target: &FirPropertyTarget,
        dispatch_receiver: Option<&crate::fir::FirReceiver>,
        written: Option<(FirExprId, Option<FirConversion>)>,
        ty: Ty,
        span: Span,
    ) -> Result<CallIr, Refusal> {
        let FirPropertyTarget::External {
            property,
            extension_receiver_parameter: None,
            dispatch: FirPropertyDispatch::Ordinary,
            ..
        } = target
        else {
            return Err(self.refuse(
                span,
                "a property that is not an ordinary dependency member or top-level property",
            ));
        };
        let platform = self.observed.symbols.semantic_platform();
        let Some(property) = platform.external_property(*property) else {
            return Err(self.refuse(span, "a property the platform does not describe"));
        };
        let accessor = if written.is_some() {
            property.setter
        } else {
            Some(property.getter)
        };
        let Some(accessor) = accessor else {
            return Err(self.refuse(span, "a write to a property that has no setter"));
        };
        let Some(realization) = platform.external_callable(accessor) else {
            return Err(self.refuse(span, "an accessor the platform does not describe"));
        };
        let receiver = dispatch_receiver
            .map(|receiver| self.receiver_class(receiver.value, span))
            .transpose()?;
        let (identity, layout) = external_callable_identity(platform, &realization, receiver)
            .map_err(|what| self.refuse(span, what))?;
        if layout.dispatch != dispatch_receiver.is_some()
            || layout.extension
            || layout.values != usize::from(written.is_some())
        {
            return Err(self.refuse(span, "a property accessor with unexpected arguments"));
        }
        let mut arguments = Vec::new();
        if let Some(receiver) = self.converted_receiver(dispatch_receiver, span)? {
            arguments.push(Some(receiver));
        }
        if let Some((value, conversion)) = written {
            arguments.push(Some(self.converted(value, conversion, span)?));
        }
        Ok(CallIr {
            callee: Callee::External(Box::new(identity)),
            origin: if written.is_some() {
                CallOrigin::None
            } else {
                CallOrigin::GetProperty
            },
            ty: self.ty(ty, span)?,
            type_arguments: Vec::new(),
            arguments,
        })
    }

    fn converted_receiver(
        &mut self,
        receiver: Option<&crate::fir::FirReceiver>,
        span: Span,
    ) -> Result<Option<ExpressionIr>, Refusal> {
        receiver
            .map(|receiver| self.converted(receiver.value, receiver.conversion, span))
            .transpose()
    }

    fn module_callee(
        &self,
        callable: crate::fir::CallableId,
        span: Span,
    ) -> Result<(Callee, Layout), Refusal> {
        let index = self.observed.index;
        let header = index
            .callable(callable)
            .ok_or_else(|| self.refuse(span, "a call to an unknown module function"))?;
        let &position = self.positions.get(&header.declaration).ok_or_else(|| {
            self.refuse(
                span,
                "a call to a module declaration that is not a top-level or member function",
            )
        })?;
        let values = index
            .signature(header.declaration)
            .map(|signature| signature.parameters.len())
            .ok_or_else(|| self.refuse(span, "a call to a module function without a signature"))?;
        let (callee, dispatch) = match position {
            ModuleFunctionPosition::TopLevel { file, function } => {
                (Callee::Module { file, function }, false)
            }
            ModuleFunctionPosition::Member {
                file,
                class,
                function,
            } => (
                Callee::ModuleMember {
                    file,
                    class,
                    function,
                },
                true,
            ),
        };
        Ok((
            callee,
            Layout {
                dispatch,
                extension: false,
                values,
                type_parameters: 0,
            },
        ))
    }

    /// The class a member call's dispatch receiver has: kotlinc's IR calls the member as that
    /// class sees it, a fake override where the class inherits it.
    fn receiver_class(&self, receiver: FirExprId, span: Span) -> Result<TypeName, Refusal> {
        let Some(expression) = self.observed.body.expr(receiver) else {
            return Err(self.refuse(span, "a receiver missing from its body"));
        };
        {
            let other = expression.ty.get();
            match other.kind() {
                TyKind::Obj(class, _) => Ok(class),
                _ => Err(self.refuse(
                    span,
                    format!("a member call on a receiver of type {other:?}"),
                )),
            }
        }
    }

    /// The dependency callable `declaration`, named for a member call by `receiver`'s class.
    fn external_callee(
        &self,
        declaration: crate::fir::ExternalCallableId,
        receiver: Option<TypeName>,
        span: Span,
    ) -> Result<(Callee, Layout), Refusal> {
        let platform = self.observed.symbols.semantic_platform();
        let Some(realization) = platform.external_callable(declaration) else {
            return Err(self.refuse(
                span,
                "a call to a dependency the platform does not describe",
            ));
        };
        if realization.callable.external_property_identity.is_some() {
            return Err(self.refuse(span, "a call to a property accessor"));
        }
        external_callable_identity(platform, &realization, receiver)
            .map(|(identity, layout)| (Callee::External(Box::new(identity)), layout))
            .map_err(|what| self.refuse(span, what))
    }
}

/// Maps `realization` (and `receiver` when it is a member) into the canonical [`CallableIdentity`]
/// and parameter [`Layout`] used by both encoding and decoding for functions and property
/// accessors.
pub(crate) fn external_callable_identity(
    platform: &dyn crate::libraries::SemanticPlatform,
    realization: &crate::libraries::ExternalCallableRealization,
    receiver: Option<TypeName>,
) -> Result<(CallableIdentity, Layout), String> {
    let callable = &realization.callable;
    let (dispatch, extension) = match realization.kind {
        ExternalCallableKind::TopLevel => (false, false),
        ExternalCallableKind::Extension => (false, true),
        ExternalCallableKind::Member => (true, false),
        ExternalCallableKind::StaticFieldRead | ExternalCallableKind::StaticFieldWrite
            if callable.external_property_identity.is_some() =>
        {
            (false, false)
        }
        ExternalCallableKind::InstanceFieldRead | ExternalCallableKind::InstanceFieldWrite
            if callable.external_property_identity.is_some() =>
        {
            (true, false)
        }
        other => return Err(format!("a call realized as {other:?}")),
    };
    if callable.context_count != 0 {
        return Err("a call to a function with context parameters".into());
    }
    let (package, classes, class_record) =
        match (&realization.declaration_owner, dispatch, receiver) {
            (Some(SemanticCallableOwner::Package(package)), false, _) => {
                (package_name(*package), Vec::new(), None)
            }
            (Some(SemanticCallableOwner::Classifier(declaring_class)), true, Some(receiver)) => {
                let class = class_name(receiver);
                let record = (receiver == *declaring_class)
                    .then(|| platform.classifier(*declaring_class))
                    .flatten()
                    .map(|classifier| (*declaring_class, classifier));
                (class.package, class.classes, record)
            }
            (Some(SemanticCallableOwner::Classifier(_)), true, None) => {
                return Err("a member call without its receiver".into());
            }
            _ => return Err("a call to a dependency of unknown owner".into()),
        };
    let formals: &[crate::types::TyParamName] = callable
        .generic_sig
        .as_ref()
        .map_or(&[], |signature| &signature.formals);
    let parameters = TypeParameters {
        callable: formals,
        class: class_record.as_ref().map(|(owner, classifier)| {
            (
                *owner,
                &classifier.type_params()[..classifier.own_type_parameter_count],
            )
        }),
    };
    if let Some(property_id) = callable.external_property_identity {
        let Some(property) = platform.external_property(property_id) else {
            return Err("a property the platform does not describe".into());
        };
        let is_setter = property.setter.is_some() && property.setter == callable.external_identity;
        let is_getter = Some(property.getter) == callable.external_identity;
        if !is_setter && !is_getter {
            return Err("an accessor that does not belong to its property".into());
        }
        if extension {
            return Err("an extension property accessor".into());
        }
        if !formals.is_empty() {
            return Err("a generic property accessor".into());
        }
        let (kind, value_parameters) = if is_setter {
            let declared = callable
                .declared_params
                .as_deref()
                .ok_or_else(|| "a property accessor without declared parameters".to_string())?;
            let declared = declared
                .iter()
                .map(|ty| identity(*ty, parameters))
                .collect::<Result<Vec<_>, _>>()?;
            if declared.len() != 1 {
                return Err("a setter without exactly one parameter".into());
            }
            (
                CallableKind::PropertySetter {
                    name: property.name,
                },
                declared,
            )
        } else {
            let declared = callable.declared_params.as_deref().unwrap_or(&[]);
            if !declared.is_empty() {
                return Err("a getter with unexpected parameters".into());
            }
            (
                CallableKind::Property {
                    name: property.name,
                },
                Vec::new(),
            )
        };
        let values = value_parameters.len();
        return Ok((
            CallableIdentity {
                kind,
                package,
                classes,
                type_parameters: 0,
                context_parameters: Vec::new(),
                extension_receiver: None,
                value_parameters,
            },
            Layout {
                dispatch,
                extension: false,
                values,
                type_parameters: 0,
            },
        ));
    }

    let declared = callable
        .declared_params
        .as_deref()
        .ok_or_else(|| "a call to a dependency without declared parameters".to_string())?;
    let declared = declared
        .iter()
        .map(|ty| identity(*ty, parameters))
        .collect::<Result<Vec<_>, _>>()?;
    let (extension_receiver, value_parameters) = if extension {
        let Some((receiver, values)) = declared.split_first() else {
            return Err("an extension without its receiver".into());
        };
        (Some(receiver.clone()), values.to_vec())
    } else {
        (None, declared)
    };
    let values = value_parameters.len();
    Ok((
        CallableIdentity {
            kind: CallableKind::Function {
                name: callable.name.clone(),
            },
            package,
            classes,
            type_parameters: formals.len() as u32,
            context_parameters: Vec::new(),
            extension_receiver,
            value_parameters,
        },
        Layout {
            dispatch,
            extension,
            values,
            type_parameters: formals.len(),
        },
    ))
}

/// Where a callee's arguments go in kotlinc's parameter order.
pub(crate) struct Layout {
    pub(crate) dispatch: bool,
    pub(crate) extension: bool,
    pub(crate) values: usize,
    pub(crate) type_parameters: usize,
}

fn conversion_kind(kind: &FirConversionKind) -> &'static str {
    match kind {
        FirConversionKind::NumericWidening { .. } => "numeric widening",
        FirConversionKind::NumericConversion { .. } => "numeric conversion",
        FirConversionKind::NumericClassConversion { .. } => "numeric class conversion",
        FirConversionKind::NullabilityWidening { .. } => "nullability widening",
        FirConversionKind::SmartCast { .. } => "smart cast",
        FirConversionKind::BoundView { .. } => "type-parameter bound view",
        FirConversionKind::Sam(_) => "SAM conversion",
        FirConversionKind::PlatformNarrowing { .. } => "platform-type narrowing",
        FirConversionKind::FunctionValue { .. } => "function value conversion",
        FirConversionKind::CoerceToUnit => "coercion to Unit",
    }
}

fn statement_kind(kind: &FirStatementKind) -> &'static str {
    match kind {
        FirStatementKind::Local { .. } => "local",
        FirStatementKind::Destructure { .. } => "destructuring declaration",
        FirStatementKind::ConstructorDelegation(_) => "constructor delegation",
        FirStatementKind::InterfaceDelegationInitializer { .. } => "interface delegation",
        FirStatementKind::Expression(_) => "expression",
        FirStatementKind::Loop { .. } => "loop",
        FirStatementKind::LocalTypeAlias => "local type alias",
        FirStatementKind::LocalDeclaration { .. } => "local class",
        FirStatementKind::LocalFunction { .. } => "local function",
    }
}

fn expression_kind(kind: &FirExprKind) -> String {
    // The variant's name says which construct it is; its fields are checked FIR, not source.
    let debug = format!("{kind:?}");
    let name = debug
        .split(|character: char| !character.is_alphanumeric())
        .next()
        .unwrap_or_default();
    format!("`{name}`")
}

/// `span` of the file as kotlinc's offsets into the text it reads.
pub(super) fn plugin_span(offsets: &Utf16Offsets, span: Span) -> krusty_plugin_api::ir::Span {
    krusty_plugin_api::ir::Span {
        start: kotlinc_offset(offsets.unit(span.lo)),
        end: kotlinc_offset(offsets.unit(span.hi)),
    }
}

/// A UTF-16 offset as kotlinc's IR keeps one, an `Int`.
fn kotlinc_offset(unit: u32) -> i32 {
    i32::try_from(unit).expect("kotlinc reads no file past an Int offset")
}

fn is_scalar_primitive(ty: Ty) -> bool {
    ty.is_numeric() || ty == Ty::Char || ty == Ty::Boolean
}

fn kotlin_simple_type(name: &str, nullable: bool) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin".into(),
                classes: vec![name.into()],
            },
            arguments: Vec::new(),
        },
        nullable,
        annotations: Vec::new(),
    }
}

fn bool_type() -> TypeIdentity {
    kotlin_simple_type("Boolean", false)
}

fn int_type() -> TypeIdentity {
    kotlin_simple_type("Int", false)
}

fn any_nullable_type() -> TypeIdentity {
    kotlin_simple_type("Any", true)
}

fn bool_const(span: krusty_plugin_api::ir::Span, value: bool) -> ExpressionIr {
    ExpressionIr {
        span,
        kind: ExpressionKind::Constant(Constant::Boolean(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::{CheckedBodyObserver, ObservedBody, ObservedModule};
    use crate::diag::DiagSink;
    use crate::fir::DeclarationKind;
    use crate::source::{SourceFragment, SourceInput};

    struct RecordedFunctions<'a> {
        texts: &'a [&'a str],
        functions: Vec<(String, FunctionIr)>,
        refusal: Option<String>,
    }

    impl CheckedBodyObserver for RecordedFunctions<'_> {
        fn begin_module(&mut self, _module: ObservedModule<'_>) {}

        fn observe(&mut self, observed: ObservedBody<'_>) {
            let declaration = DeclarationId::from_raw(observed.owner.raw());
            let Some(anchor) = observed.index.declaration_anchor(declaration) else {
                return;
            };
            if anchor.kind != DeclarationKind::Function || anchor.owner.is_some() {
                return;
            }
            let name = observed
                .index
                .declaration_name(declaration)
                .unwrap_or("")
                .to_string();
            let raw_text = self.texts[observed.source.raw() as usize];
            let offsets = Utf16Offsets::new(raw_text);
            let calls = CallSpans::new(observed.file);
            let positions = HashMap::default();
            match encode_function(
                &observed,
                declaration,
                raw_text,
                &offsets,
                &calls,
                &positions,
                None,
            ) {
                Ok(function) => self.functions.push((name, function)),
                Err(refusal) => {
                    self.refusal.get_or_insert(refusal.what);
                }
            }
        }
    }

    #[test]
    fn encodes_actualized_expect_and_explicit_primitive_compare_as_compare_to() {
        let (Some(stdlib), Some(jdk)) = (
            crate::toolchain::stdlib_jar(),
            crate::toolchain::jdk_modules(),
        ) else {
            return;
        };
        let classpath =
            std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
        let common = SourceFragment::new(0, []);
        let platform = SourceFragment::new(1, [0]);
        let sources = [
            SourceInput::kotlin(
                r#"// LANGUAGE: +MultiPlatformProjects
package cmp
expect class Reading {
    operator fun compareTo(other: Double): Int
}
expect class Count {
    operator fun compareTo(other: Int): Int
}
fun commonReading(value: Reading): Boolean = value < 0.0
fun commonCount(value: Count): Boolean = value <= 0
"#,
            )
            .with_file_stem("Common")
            .common()
            .with_fragment(common),
            SourceInput::kotlin(
                r#"package cmp
actual typealias Reading = Float
actual typealias Count = Long
fun explicitCompare(a: Int, b: Int): Int = a.compareTo(b)
"#,
            )
            .with_file_stem("Platform")
            .with_fragment(platform),
        ];
        let stems = ["Common".to_string(), "Platform".to_string()];
        let mut diagnostics = DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in_and_prepare(
            &sources,
            crate::frontend::PlatformProvider::jvm(Box::new(
                crate::jvm::jvm_libraries::JvmLibraries::new(classpath).expect("the JVM provider"),
            )),
            &crate::features::Session::from(
                crate::features::LangFeatures::from_source_in_environment(sources[0].text),
            ),
            |files, symbols| crate::jvm::prepare_module_symbols(files, &stems, symbols),
            &mut diagnostics,
        );
        let texts = [sources[0].text, sources[1].text];
        let mut recorded = RecordedFunctions {
            texts: &texts,
            functions: Vec::new(),
            refusal: None,
        };
        crate::compiler::lower_analyzed_observing(
            analysis,
            &stems,
            &mut recorded,
            &mut diagnostics,
        );
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
        assert_eq!(recorded.refusal, None);

        let by_name = |target: &str| -> &FunctionIr {
            &recorded
                .functions
                .iter()
                .find(|(name, _)| name == target)
                .unwrap_or_else(|| panic!("missing encoded function `{target}`"))
                .1
        };

        let assert_wrapped_compare_to =
            |fn_ir: &FunctionIr,
             outer_fn: &str,
             outer_origin: CallOrigin,
             receiver_class: &str,
             param_class: &str| {
                let [StatementIr::Expression(ExpressionIr {
                    kind: ExpressionKind::Return(returned),
                    ..
                })] = fn_ir.body.statements.as_slice()
                else {
                    panic!("expected single return statement, got {:?}", fn_ir.body);
                };
                let ExpressionKind::Call(outer) = &returned.kind else {
                    panic!("expected outer relational call, got {:?}", returned.kind);
                };
                assert_eq!(outer.origin, outer_origin);
                let Callee::External(outer_id) = &outer.callee else {
                    panic!("expected external relational callee");
                };
                assert_eq!(outer_id.package, "kotlin.internal.ir");
                assert_eq!(
                    outer_id.kind,
                    CallableKind::Function {
                        name: outer_fn.into()
                    }
                );
                assert_eq!(outer_id.value_parameters, vec![int_type(), int_type()]);
                let [Some(cmp_expr), Some(zero_expr)] = outer.arguments.as_slice() else {
                    panic!("expected two outer comparison arguments");
                };
                assert!(matches!(
                    zero_expr.kind,
                    ExpressionKind::Constant(Constant::Int(0))
                ));
                let ExpressionKind::Call(cmp_call) = &cmp_expr.kind else {
                    panic!("expected nested compareTo call, got {:?}", cmp_expr.kind);
                };
                assert_eq!(cmp_call.origin, outer_origin);
                let Callee::External(cmp_id) = &cmp_call.callee else {
                    panic!("expected external compareTo callee");
                };
                assert_eq!(cmp_id.package, "kotlin");
                assert_eq!(cmp_id.classes, vec![receiver_class.to_string()]);
                assert_eq!(
                    cmp_id.kind,
                    CallableKind::Function {
                        name: "compareTo".into()
                    }
                );
                assert_eq!(
                    cmp_id.value_parameters,
                    vec![kotlin_simple_type(param_class, false)]
                );
            };

        assert_wrapped_compare_to(
            by_name("commonReading"),
            "less",
            CallOrigin::Lt,
            "Float",
            "Double",
        );
        assert_wrapped_compare_to(
            by_name("commonCount"),
            "lessOrEqual",
            CallOrigin::Lteq,
            "Long",
            "Int",
        );

        let [StatementIr::Expression(ExpressionIr {
            kind: ExpressionKind::Return(returned),
            ..
        })] = by_name("explicitCompare").body.statements.as_slice()
        else {
            panic!("expected single return in explicitCompare");
        };
        let ExpressionKind::Call(call) = &returned.kind else {
            panic!("expected compareTo call");
        };
        assert_eq!(call.origin, CallOrigin::None);
        let Callee::External(id) = &call.callee else {
            panic!("expected external compareTo callee");
        };
        assert_eq!(id.package, "kotlin");
        assert_eq!(id.classes, vec!["Int".to_string()]);
        assert_eq!(
            id.kind,
            CallableKind::Function {
                name: "compareTo".into()
            }
        );
        assert_eq!(id.value_parameters, vec![int_type()]);
    }
}
