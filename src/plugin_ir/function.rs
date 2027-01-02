//! One top-level function's checked body as kotlinc's IR: its declaration from the parser's unit
//! and the index, its statements and expressions from checked FIR.

use krusty_plugin_api::ir::{
    BlockIr, BlockOrigin, BodyIr, BranchIr, CallIr, CallOrigin, CallableIdentity, CallableKind,
    Callee, CatchIr, ClassKind as PluginClassKind, Classifier, Constant, ExpressionIr,
    ExpressionKind, FunctionExpressionIr, FunctionIr, Modality, ParameterIr, StatementIr, TryIr,
    ValueId, VariableIr, Visibility, WhenIr, WhenOrigin,
};

use crate::ast::{AnnotationRef, File, FunBody, FunDecl, Param};
use crate::compiler::ObservedBody;
use crate::diag::Span;
use crate::fir::{
    DeclarationId, FirCall, FirCallArgument, FirCallTarget, FirConstant, FirConstructorCall,
    FirConstructorTarget, FirConversion, FirConversionKind, FirExprId, FirExprKind, FirIntrinsic,
    FirJumpKind, FirPropertyDispatch, FirPropertyTarget, FirStatementId, FirStatementKind,
    FirTypeParameterRef, LocalValueId, Origin, PropertyId, ResolvedModuleIndex, SourceFileId,
    SyntheticOriginKind,
};
use crate::fx_hash::HashMap;
use crate::libraries::ExternalCallableKind;
use crate::types::{SemanticCallableOwner, Ty, TyKind, TypeName};

use super::call_spans::CallSpans;
use super::encoder::{ModuleFunctionPosition, PropertyPosition};
use super::operators::bool_const;
#[cfg(test)]
use super::operators::{int_type, kotlin_simple_type};
use super::when::CheckedWhen;
use super::Refusal;
use crate::diag::kotlinc_offsets::Utf16Offsets;
use crate::plugin_types::{class_name, identity, package_name, TypeParameters};

/// What a function's declaration says, without its body.
pub(super) struct FunctionDeclaration<'a> {
    pub(super) index: &'a ResolvedModuleIndex,
    pub(super) file: &'a File,
    pub(super) source: SourceFileId,
    pub(super) offsets: &'a Utf16Offsets,
    pub(super) declaration: DeclarationId,
    pub(super) syntax: &'a FunDecl,
    pub(super) owner_class: Option<OwnerClass>,
}

/// The class a member function is declared in.
#[derive(Clone, Copy)]
pub(super) struct OwnerClass {
    pub(super) kind: PluginClassKind,
    pub(super) modality: Modality,
}

/// What a member's declaration says about its modality.
pub(super) struct WrittenModality {
    pub(super) bodiless: bool,
    pub(super) is_abstract: bool,
    pub(super) is_open: bool,
    pub(super) is_override: bool,
    pub(super) is_final: bool,
}

/// The modality kotlinc gives a function or property: an interface's member is open unless it is
/// private or has no body, and a class's is as written.
pub(super) fn member_modality(
    owner_class: Option<OwnerClass>,
    visibility: Visibility,
    written: &WrittenModality,
) -> Modality {
    match owner_class {
        Some(OwnerClass {
            kind: PluginClassKind::Interface,
            ..
        }) if written.bodiless => Modality::Abstract,
        Some(OwnerClass {
            kind: PluginClassKind::Interface,
            ..
        }) if visibility != Visibility::Private => Modality::Open,
        Some(_) if written.is_abstract => Modality::Abstract,
        Some(_) if written.is_open => Modality::Open,
        // An override stays open unless it says `final` or its class cannot be extended.
        Some(owner)
            if written.is_override && !written.is_final && owner.modality != Modality::Final =>
        {
            Modality::Open
        }
        _ => Modality::Final,
    }
}

/// The function `declaration` writes, with no body.
pub(super) fn encode_declared_function(
    function: FunctionDeclaration<'_>,
) -> Result<FunctionIr, Refusal> {
    let FunctionDeclaration {
        index,
        file,
        source,
        offsets,
        declaration,
        syntax,
        owner_class,
    } = function;
    let name = index
        .declaration_name(declaration)
        .unwrap_or("")
        .to_string();
    let refuse = |span: Span, what: String| Refusal { source, span, what };
    if syntax.receiver.is_some() || syntax.context_count != 0 {
        return Err(refuse(syntax.span, format!("the receivers of `{name}`")));
    }
    if !syntax.type_params.is_empty() {
        return Err(refuse(
            syntax.span,
            format!("the type parameters of `{name}`"),
        ));
    }
    if let Some(modifier) = modifier(syntax) {
        return Err(refuse(
            syntax.span,
            format!("the `{modifier}` modifier of `{name}`"),
        ));
    }
    if let Some(annotation) = type_annotation(file, syntax.span) {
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
    if signature.parameters.len() != syntax.params.len() {
        return Err(refuse(syntax.span, format!("the parameters of `{name}`")));
    }
    let ty =
        |ty: Ty, span: Span| identity(ty, TypeParameters::NONE).map_err(|what| refuse(span, what));
    let mut parameters = Vec::new();
    for (position, (parameter, written)) in
        signature.parameters.iter().zip(&syntax.params).enumerate()
    {
        if let Some(what) = parameter_shape(written) {
            return Err(refuse(
                written.span,
                format!("{what} of the parameter `{}` of `{name}`", written.name),
            ));
        }
        let span = plugin_span(offsets, written.span);
        let annotations = super::annotations::encode_parameter_annotations(
            index,
            declaration,
            position as u32,
            written.annotations.len(),
            span,
        )
        .map_err(|what| refuse(written.span, what))?;
        parameters.push(ParameterIr {
            span,
            annotations,
            name: written.name.clone(),
            ty: ty(parameter.get(), written.span)?,
            default: None,
        });
    }
    let return_type = ty(signature.result.get(), syntax.span)?;
    let span = plugin_span(offsets, syntax.span);
    let annotations =
        super::annotations::encode_annotations(index, declaration, syntax.annotations.len(), span)
            .map_err(|what| refuse(syntax.span, what))?;
    let modality = member_modality(
        owner_class,
        visibility,
        &WrittenModality {
            bodiless: matches!(syntax.body, FunBody::None),
            is_abstract: syntax.is_abstract(),
            is_open: syntax.is_open(),
            is_override: syntax.is_override(),
            is_final: syntax.is_final(),
        },
    );
    let inherited = index
        .callable_for_declaration(declaration)
        .map(|callable| index.callable_inherited_status(callable.id))
        .unwrap_or_default();
    Ok(FunctionIr {
        span,
        annotations,
        name,
        visibility,
        modality,
        // An override has the modifiers of what it overrides, written or not.
        is_operator: syntax.is_operator() || inherited.operator,
        is_infix: syntax.is_infix() || inherited.infix,
        generated_by: None,
        parameters,
        return_type,
        body: None,
    })
}

/// The function `declaration` whose checked body `observed` holds.
pub(super) fn encode_function(
    scope: BodyScope<'_, '_>,
    declaration: DeclarationId,
    owner_class: Option<(TypeName, OwnerClass)>,
) -> Result<FunctionIr, Refusal> {
    let BodyScope {
        observed,
        raw_text,
        offsets,
        calls,
        positions,
        property_positions,
        constructors,
        classes,
        ..
    } = scope;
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
    let mut function = encode_declared_function(FunctionDeclaration {
        index,
        file: observed.file,
        source: observed.source,
        offsets,
        declaration,
        syntax,
        owner_class: owner_class.map(|(_, owner)| owner),
    })?;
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
        property_positions,
        constructors,
        classes,
        has_dispatch_receiver,
        values: Vec::new(),
        subject_reads: Vec::new(),
        temporaries: 0,
    };
    if has_dispatch_receiver {
        encoder.values.push(ValueSlot::DispatchReceiver);
    }
    for parameter in body.parameters() {
        encoder.values.push(ValueSlot::Local(parameter.value));
    }
    let (body_span, statements) = match syntax.body {
        FunBody::Block(block) => {
            let Some(span) = observed.file.expr_span(block) else {
                return Err(refuse(syntax.span, format!("the body of `{name}`")));
            };
            (span, encoder.roots(span)?)
        }
        FunBody::Expr(expr) => {
            let Some(span) = calls
                .outer_expr_span(expr)
                .or_else(|| observed.file.expr_span(expr))
            else {
                return Err(refuse(syntax.span, format!("the body of `{name}`")));
            };
            (span, encoder.roots(span)?)
        }
        FunBody::None => return Err(refuse(syntax.span, format!("`{name}` without a body"))),
    };
    function.body = Some(BodyIr {
        span: plugin_span(offsets, body_span),
        statements,
    });
    Ok(function)
}

/// The first modifier of `function` that [`FunctionIr`] does not carry, which kotlinc's IR records.
/// `operator` and `infix` are carried, and `override` is what the supertypes say it is. The others
/// it could write are refused before this: `external` has no body, `inline` is not checked as an
/// ordinary body, and `actual` needs a multiplatform module.
fn modifier(function: &FunDecl) -> Option<&'static str> {
    if function.is_suspend() {
        Some("suspend")
    } else if function.is_tailrec() {
        Some("tailrec")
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
pub(super) fn type_annotation(file: &File, span: Span) -> Option<&AnnotationRef> {
    file.type_annotations
        .iter()
        .filter(|(start, _)| (span.lo..span.hi).contains(*start))
        .min_by_key(|(start, _)| **start)
        .and_then(|(_, annotations)| annotations.first())
}

/// What `parameter` has that [`ParameterIr`] does not carry, which kotlinc's IR records. Its
/// default is checked apart and attached to it later. Its
/// `crossinline` and `noinline` modifiers belong to an `inline` function, which is refused before
/// this.
fn parameter_shape(parameter: &Param) -> Option<&'static str> {
    if parameter.is_vararg {
        Some("the `vararg` modifier")
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ValueSlot {
    DispatchReceiver,
    Local(LocalValueId),
    Temporary,
}

/// What encoding a declaration's checked body reads.
#[derive(Clone, Copy)]
pub(super) struct BodyScope<'a, 'o> {
    pub(super) observed: &'a ObservedBody<'o>,
    pub(super) raw_text: &'a str,
    pub(super) offsets: &'a Utf16Offsets,
    pub(super) calls: &'a CallSpans,
    pub(super) positions: &'a HashMap<DeclarationId, ModuleFunctionPosition>,
    pub(super) property_positions: &'a HashMap<DeclarationId, PropertyPosition>,
    /// The module's primary constructors, by the file and class that declare them.
    pub(super) constructors: &'a HashMap<DeclarationId, (u32, u32)>,
    /// The module's classes, by their files and positions.
    pub(super) classes: &'a HashMap<DeclarationId, (u32, u32)>,
    pub(super) owner_is_class: bool,
}

impl BodyScope<'_, '_> {
    pub(super) fn has_type_annotation(&self, span: Span) -> bool {
        type_annotation(self.observed.file, span).is_some()
    }
}

pub(super) struct BodyEncoder<'a, 'o> {
    pub(super) observed: &'a ObservedBody<'o>,
    pub(super) raw_text: &'a str,
    pub(super) offsets: &'a Utf16Offsets,
    pub(super) calls: &'a CallSpans,
    positions: &'a HashMap<DeclarationId, ModuleFunctionPosition>,
    property_positions: &'a HashMap<DeclarationId, PropertyPosition>,
    constructors: &'a HashMap<DeclarationId, (u32, u32)>,
    classes: &'a HashMap<DeclarationId, (u32, u32)>,
    has_dispatch_receiver: bool,
    /// Lexical stack of active value declarations: optional `<this>`, parameters, then locals in
    /// active scopes.
    pub(super) values: Vec<ValueSlot>,
    /// The `when` subjects whose reads are their variables, with where each read is.
    pub(super) subject_reads: Vec<(FirExprId, ValueId, krusty_plugin_api::ir::Span)>,
    /// How many temporaries the body has named.
    pub(super) temporaries: u32,
}

impl<'a, 'o> BodyEncoder<'a, 'o> {
    /// An encoder of an expression checked outside a function's body: a property's initializer or a
    /// parameter's default. A member's sees its `this`; both see the parameters of the fragment
    /// that was checked, which for an initializer are its class's primary constructor's.
    pub(super) fn for_initializer(scope: BodyScope<'a, 'o>) -> Self {
        let mut encoder = Self::without_receiver(scope);
        if scope.owner_is_class {
            encoder.has_dispatch_receiver = true;
            encoder.values.push(ValueSlot::DispatchReceiver);
        }
        encoder.values.extend(
            scope
                .observed
                .body
                .parameters()
                .iter()
                .map(|parameter| ValueSlot::Local(parameter.value)),
        );
        encoder
    }

    /// An encoder of a body with no values of its own yet.
    fn without_receiver(scope: BodyScope<'a, 'o>) -> Self {
        Self {
            observed: scope.observed,
            raw_text: scope.raw_text,
            offsets: scope.offsets,
            calls: scope.calls,
            positions: scope.positions,
            property_positions: scope.property_positions,
            constructors: scope.constructors,
            classes: scope.classes,
            has_dispatch_receiver: false,
            values: Vec::new(),
            subject_reads: Vec::new(),
            temporaries: 0,
        }
    }

    pub(super) fn refuse(&self, span: Span, what: impl Into<String>) -> Refusal {
        Refusal {
            source: self.observed.source,
            span,
            what: what.into(),
        }
    }

    pub(super) fn ty(
        &self,
        ty: Ty,
        span: Span,
    ) -> Result<krusty_plugin_api::ir::TypeIdentity, Refusal> {
        identity(ty, TypeParameters::NONE).map_err(|what| self.refuse(span, what))
    }

    /// The source span `origin` names, refusing a compiler-generated one: the plugin IR gives
    /// every element the offsets of the source that wrote it.
    pub(super) fn span(&self, origin: crate::fir::OriginId) -> Result<Span, Refusal> {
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
                    temporary: false,
                    initializer,
                }))
            }
            other => Err(self.refuse(span, format!("the statement {}", statement_kind(other)))),
        }
    }

    /// `value` as its consumer receives it. kotlinc's IR spells no widening to a nullable
    /// supertype, since every value of a type is a value of its supertypes; any other conversion
    /// is an IR element of its own.
    pub(super) fn converted(
        &mut self,
        value: FirExprId,
        conversion: Option<FirConversion>,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        match conversion.map(|conversion| conversion.kind) {
            None | Some(FirConversionKind::NullabilityWidening { .. }) => self.expression(value),
            // kotlinc writes no coercion over a value that is `Unit` or never completes.
            Some(FirConversionKind::CoerceToUnit) if self.is_unit_or_nothing(value) => {
                self.expression(value)
            }
            // A value whose declared bounds already reach the type is read as it is.
            Some(
                FirConversionKind::SmartCast { upcast: true, .. }
                | FirConversionKind::BoundView { .. },
            ) => self.expression(value),
            Some(FirConversionKind::SmartCast { to, .. }) => {
                let argument = self.expression(value)?;
                self.implicit_cast(argument, to.get(), span)
            }
            Some(
                conv @ (FirConversionKind::NumericWidening { to }
                | FirConversionKind::NumericConversion { to }),
            ) => {
                let explicit_call = match conv {
                    FirConversionKind::NumericConversion { .. } => self.calls.get(span),
                    FirConversionKind::NumericWidening { .. } => None,
                    _ => unreachable!(),
                };
                let to_ty = self.actualized_scalar_ty(to.get());
                if matches!(conv, FirConversionKind::NumericConversion { .. })
                    && explicit_call.is_none()
                    && matches!(to_ty, Ty::Byte | Ty::Short | Ty::Int | Ty::Long)
                {
                    if let Some(FirExprKind::Constant(constant @ FirConstant::Int(_))) =
                        self.observed.body.expr(value).map(|expr| &expr.kind)
                    {
                        let inner_span = self.expression(value)?.span;
                        return Ok(ExpressionIr {
                            span: inner_span,
                            kind: ExpressionKind::Constant(self.constant(constant, to_ty, span)?),
                        });
                    }
                }
                let inner = self.expression(value)?;
                let from_ty = self
                    .observed
                    .body
                    .expr(value)
                    .map(|expr| self.actualized_scalar_ty(expr.ty.get()))
                    .ok_or_else(|| self.refuse(span, "missing widened expression"))?;
                if explicit_call.is_none() && from_ty == to_ty {
                    return Ok(inner);
                }
                if !from_ty.is_numeric_or_char() || !to_ty.is_numeric_or_char() {
                    return Err(self.refuse(span, "a non-scalar numeric conversion"));
                }
                let krusty_plugin_api::ir::TypeIdentity {
                    classifier:
                        Classifier::Class {
                            class: from_class, ..
                        },
                    ..
                } = self.ty(from_ty, span)?
                else {
                    return Err(self.refuse(span, "a non-class numeric conversion source"));
                };
                let to_identity = self.ty(to_ty, span)?;
                let Classifier::Class {
                    class: to_class, ..
                } = &to_identity.classifier
                else {
                    return Err(self.refuse(span, "a non-class numeric conversion target"));
                };
                let target_name = to_class
                    .classes
                    .last()
                    .ok_or_else(|| self.refuse(span, "an unnamed numeric conversion target"))?;
                Ok(ExpressionIr {
                    span: explicit_call.map_or(inner.span, |written| {
                        plugin_span(self.offsets, self.calls.expanded_span(written))
                    }),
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

    fn is_unit_or_nothing(&self, value: FirExprId) -> bool {
        self.observed
            .body
            .expr(value)
            .is_some_and(|expr| matches!(expr.ty.get(), Ty::Unit | Ty::Nothing))
    }

    fn converted_ty(
        &self,
        value: FirExprId,
        conversion: Option<FirConversion>,
        span: Span,
    ) -> Result<Ty, Refusal> {
        match conversion.map(|conversion| conversion.kind) {
            None
            | Some(
                FirConversionKind::NullabilityWidening { .. }
                | FirConversionKind::SmartCast { upcast: true, .. }
                | FirConversionKind::BoundView { .. },
            ) => self
                .observed
                .body
                .expr(value)
                .map(|expr| expr.ty.get())
                .ok_or_else(|| self.refuse(span, "missing expression in body")),
            Some(
                FirConversionKind::NumericWidening { to }
                | FirConversionKind::NumericConversion { to },
            ) => Ok(self.actualized_scalar_ty(to.get())),
            Some(FirConversionKind::SmartCast {
                to, upcast: false, ..
            }) => Ok(to.get()),
            Some(FirConversionKind::CoerceToUnit) if self.is_unit_or_nothing(value) => Ok(Ty::Unit),
            Some(other) => {
                Err(self.refuse(span, format!("the conversion {}", conversion_kind(&other))))
            }
        }
    }

    pub(super) fn value(&self, value: LocalValueId, span: Span) -> Result<ValueId, Refusal> {
        self.values
            .iter()
            .rposition(|&slot| slot == ValueSlot::Local(value))
            .map(|id| ValueId(id as u32))
            .ok_or_else(|| self.refuse(span, "a value the compiler introduced"))
    }

    pub(super) fn expression(&mut self, id: FirExprId) -> Result<ExpressionIr, Refusal> {
        let body = self.observed.body;
        let Some(expression) = body.expr(id) else {
            return Err(self.refuse(Span::new(0, 0), "an expression missing from its body"));
        };
        if let Some(&(_, value, span)) = self
            .subject_reads
            .iter()
            .rev()
            .find(|(subject, ..)| *subject == id)
        {
            return Ok(ExpressionIr {
                span,
                kind: ExpressionKind::GetValue(value),
            });
        }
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
            if let Some(Origin::Synthetic {
                cause,
                kind: SyntheticOriginKind::ImplicitReceiver,
            }) = self.observed.source_map.origins().get(expression.origin)
            {
                // kotlinc gives an implicit object the offsets of the access it receives, and a
                // qualifier those it is written at, which the access sets.
                let access = self.span(cause)?;
                return Ok(ExpressionIr {
                    span: plugin_span(self.offsets, self.calls.get(access).unwrap_or(access)),
                    kind: ExpressionKind::GetObject(class_name(*classifier)),
                });
            }
        }
        let span = self.span(expression.origin)?;
        let kind = match &expression.kind {
            FirExprKind::Constant(constant) => {
                // kotlinc leaves a read of a `const val` as its value where the read is written,
                // which for `Owner.NAME` is the name.
                if body.is_constant_read(id) {
                    return Ok(ExpressionIr {
                        span: plugin_span(self.offsets, self.calls.get(span).unwrap_or(span)),
                        kind: ExpressionKind::Constant(self.constant(
                            constant,
                            expression.ty.get(),
                            span,
                        )?),
                    });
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
                if let FirCallTarget::Intrinsic {
                    operation: FirIntrinsic::StringPlus { operator, .. },
                    ..
                } = &call.target
                {
                    return self.string_plus_call(call, *operator, expression.ty.get(), span);
                }
                let Some(written) = self.calls.get(span) else {
                    return Err(self.refuse(span, "a call not written as a call"));
                };
                return self.call_expression(call, expression.ty.get(), span, written);
            }
            FirExprKind::ConstructorCall(call) => {
                let constructed = self.constructor_call(call, expression.ty.get(), span)?;
                // Like a call through a receiver, a qualified construction starts at its name.
                return Ok(ExpressionIr {
                    span: plugin_span(self.offsets, self.calls.get(span).unwrap_or(span)),
                    kind: ExpressionKind::Call(Box::new(constructed)),
                });
            }
            FirExprKind::PropertyRead {
                target,
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                substitutions,
                ..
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
                ..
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
                // A write through a written receiver starts at the property's name, as a read does.
                // A written `this` is one, unlike the receiver a bare name implies.
                let explicit_receiver = dispatch_receiver.is_some()
                    && !matches!(
                        call.arguments.first(),
                        Some(Some(ExpressionIr {
                            kind: ExpressionKind::GetImplicitArgument(_),
                            ..
                        }))
                    );
                let written = if explicit_receiver {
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
                let subject = self.declared_when_subject(statements, *result);
                let encoded = (|| {
                    for &statement in statements.iter() {
                        block_stmts.push(self.statement(statement)?);
                    }
                    let mut origin = BlockOrigin::None;
                    if let Some(result) = result {
                        let result = self.expression(*result)?;
                        // fir2ir holds a declared subject and its `when` in one block.
                        if subject {
                            origin = BlockOrigin::When;
                        }
                        block_stmts.push(StatementIr::Expression(result));
                    }
                    Ok(ExpressionKind::Block(Box::new(BlockIr {
                        ty: self.ty(expression.ty.get(), span)?,
                        origin,
                        statements: block_stmts,
                    })))
                })();
                self.values.truncate(saved);
                encoded?
            }
            FirExprKind::StringTemplate(parts) => {
                ExpressionKind::StringConcatenation(self.string_template(parts, span)?)
            }
            FirExprKind::ImplicitConversion { value, conversion } => {
                return self.converted(*value, Some(*conversion), span);
            }
            FirExprKind::Unary { operation, operand } => {
                return self.unary_operator(*operation, *operand, expression.ty.get(), span);
            }
            FirExprKind::Equality {
                operation,
                mode,
                lhs,
                rhs,
            } => return self.equality_operator(*operation, *mode, *lhs, *rhs, span),
            FirExprKind::Binary {
                operation,
                lhs,
                rhs,
                ..
            } => return self.binary_operator(*operation, *lhs, *rhs, expression.ty.get(), span),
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
                let mut then_ir = self.branch_result(*then_branch, *then_conversion, span)?;
                let when_ty = self.ty(expression.ty.get(), span)?;
                if !*deeply_exhaustive {
                    if let ExpressionKind::Block(block) = &mut then_ir.kind {
                        block.ty = when_ty.clone();
                    }
                }
                let cond_start = self
                    .observed
                    .body
                    .expr(*condition)
                    .and_then(|cond| self.span(cond.origin).ok())
                    .map(|s| plugin_span(self.offsets, self.calls.expanded_span(s)).start)
                    .unwrap_or(cond_ir.span.start);
                let branch_span = krusty_plugin_api::ir::Span {
                    start: cond_start,
                    end: then_ir.span.end,
                };
                let mut branches = vec![BranchIr {
                    span: branch_span,
                    condition: cond_ir,
                    result: then_ir,
                }];
                if *deeply_exhaustive {
                    let else_ir = self.branch_result(*else_branch, *else_conversion, span)?;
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
            FirExprKind::When {
                subject,
                subject_variable,
                branches,
                deeply_exhaustive,
                subject_failure,
            } => {
                let when = CheckedWhen {
                    subject: *subject,
                    subject_variable: *subject_variable,
                    branches,
                    result_ty: expression.ty.get(),
                    deeply_exhaustive: *deeply_exhaustive,
                    subject_failure: subject_failure.as_ref(),
                };
                return self.when_expression(when, span);
            }
            FirExprKind::Range {
                operation,
                start,
                end,
                declaration,
                ..
            } => {
                return self.range(
                    *operation,
                    [*start, *end],
                    *declaration,
                    expression.ty.get(),
                    span,
                )
            }
            FirExprKind::ContainmentCall { call, negated } => {
                return self.containment(call, *negated, span);
            }
            FirExprKind::TypeOperation {
                operation,
                operand,
                target,
            } => self.type_operation(*operation, *operand, *target, expression.ty.get(), span)?,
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
                            temporary: false,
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
            FirExprKind::Lambda {
                type_parameters,
                body: lambda,
                ..
            } => ExpressionKind::FunctionExpression(Box::new(self.lambda(
                expression.ty.get(),
                type_parameters,
                lambda,
                span,
            )?)),
            other => {
                return Err(self.refuse(span, format!("the expression {}", expression_kind(other))))
            }
        };
        Ok(ExpressionIr {
            span: plugin_span(self.offsets, self.calls.expanded_span(span)),
            kind,
        })
    }

    /// A lambda literal that closes over nothing and takes no parameter, as kotlinc's
    /// `FUN_EXPR` with the lambda origin. Its body is the lambda's own checked body, encoded under
    /// an encoder of its own: the enclosing values stay in the numbering, so a body's own locals
    /// follow them, but none can be read, because a lambda that reads one captures it.
    fn lambda(
        &self,
        ty: Ty,
        type_parameters: &[crate::fir::TypeParameterId],
        lambda: &crate::fir::FirBody,
        span: Span,
    ) -> Result<FunctionExpressionIr, Refusal> {
        let source = lambda
            .source_lambda()
            .ok_or_else(|| self.refuse(span, "a lambda that is not written in the source"))?;
        if source.form() != crate::fir::FirLambdaForm::Literal
            || source.suspend()
            || source.explicit_suspend()
            || source.restricted_receiver()
        {
            return Err(self.refuse(
                span,
                "an anonymous function, suspend lambda or receiver lambda",
            ));
        }
        if !type_parameters.is_empty() {
            return Err(self.refuse(span, "the type parameters of a lambda"));
        }
        if !lambda.parameters().is_empty() {
            return Err(self.refuse(span, "the parameters of a lambda"));
        }
        if !lambda.captures().is_empty() || !lambda.implicit_receiver_captures().is_empty() {
            return Err(self.refuse(span, "the captured values of a lambda"));
        }
        if lambda.receiver_type().is_some() || !lambda.context_receiver_types().is_empty() {
            return Err(self.refuse(span, "the receivers of a lambda"));
        }
        let result = lambda
            .result_type()
            .ok_or_else(|| self.refuse(span, "a lambda with no checked result type"))?;
        let return_type = self.ty(result.get(), span)?;
        let unit_result = result.get() == Ty::Unit;
        let observed = ObservedBody {
            index: self.observed.index,
            symbols: self.observed.symbols,
            source_map: self.observed.source_map,
            file: self.observed.file,
            declarations: self.observed.declarations,
            source: self.observed.source,
            owner: self.observed.owner,
            body: lambda,
        };
        let mut nested = BodyEncoder {
            observed: &observed,
            raw_text: self.raw_text,
            offsets: self.offsets,
            calls: self.calls,
            positions: self.positions,
            property_positions: self.property_positions,
            constructors: self.constructors,
            classes: self.classes,
            has_dispatch_receiver: false,
            values: vec![ValueSlot::Temporary; self.values.len()],
            subject_reads: Vec::new(),
            temporaries: 0,
        };
        let statements = nested.lambda_statements(unit_result, span)?;
        Ok(FunctionExpressionIr {
            ty: self.ty(ty, span)?,
            function_span: plugin_span(self.offsets, span),
            parameters: Vec::new(),
            return_type,
            body: BodyIr {
                span: plugin_span(self.offsets, span),
                statements,
            },
        })
    }

    /// The statements of a lambda's body: its one checked root, a block's own statements, and its
    /// value returned unless the lambda returns `Unit`, as kotlinc builds one.
    fn lambda_statements(
        &mut self,
        unit_result: bool,
        span: Span,
    ) -> Result<Vec<StatementIr>, Refusal> {
        let body = self.observed.body;
        let [root] = body.roots() else {
            return Err(self.refuse(span, "a lambda body of several roots"));
        };
        let Some(FirStatementKind::Expression(root)) =
            body.statement(*root).map(|statement| &statement.kind)
        else {
            return Err(self.refuse(span, "a lambda body that is not an expression"));
        };
        // A `Unit` lambda coerces its whole body to `Unit`; kotlinc's IR keeps the statements and
        // leaves the coercion implicit.
        let root = match body.expr(*root).map(|expression| &expression.kind) {
            Some(FirExprKind::ImplicitConversion {
                value,
                conversion:
                    FirConversion {
                        kind: FirConversionKind::CoerceToUnit,
                        ..
                    },
            }) if unit_result => value,
            _ => root,
        };
        let mut statements = Vec::new();
        let value = match body.expr(*root).map(|expression| &expression.kind) {
            Some(FirExprKind::Block {
                statements: block,
                result,
            }) => {
                for &statement in block.iter() {
                    statements.push(self.statement(statement)?);
                }
                *result
            }
            _ => Some(*root),
        };
        if let Some(value) = value {
            let value = self.expression(value)?;
            statements.push(StatementIr::Expression(if unit_result {
                value
            } else {
                ExpressionIr {
                    span: value.span,
                    kind: ExpressionKind::Return(Box::new(value)),
                }
            }));
        }
        Ok(statements)
    }

    pub(super) fn actualized_scalar_ty(&self, ty: Ty) -> Ty {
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

    pub(super) fn constant(
        &self,
        constant: &FirConstant,
        ty: Ty,
        span: Span,
    ) -> Result<Constant, Refusal> {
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
            FirConstant::Int(value) if ty == Ty::Long => Constant::Long(*value),
            FirConstant::Long(value) => Constant::Long(*value),
            FirConstant::Float(value) => Constant::FloatBits(value.to_bits()),
            FirConstant::Double(value) => Constant::DoubleBits(value.to_bits()),
            FirConstant::Char(value) => Constant::Char(*value),
            FirConstant::UInt(value) if ty == Ty::UByte => Constant::UByte(
                u8::try_from(*value)
                    .map_err(|_| self.refuse(span, "a UByte constant out of range"))?,
            ),
            FirConstant::UInt(value) if ty == Ty::UShort => Constant::UShort(
                u16::try_from(*value)
                    .map_err(|_| self.refuse(span, "a UShort constant out of range"))?,
            ),
            FirConstant::UInt(value) if ty == Ty::UInt => Constant::UInt(
                u32::try_from(*value)
                    .map_err(|_| self.refuse(span, "a UInt constant out of range"))?,
            ),
            // The frontend carries an unsigned `Long` as its bit pattern.
            FirConstant::ULong(value) => Constant::ULong(*value as u64),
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

    fn resolve_call_callee(&self, call: &FirCall, span: Span) -> Result<(Callee, Layout), Refusal> {
        match &call.target {
            FirCallTarget::Module(callable) => {
                let receiver = match &call.dispatch_receiver {
                    Some(receiver) => Some(self.receiver_class(receiver.value, span)?),
                    None => None,
                };
                self.module_callee(*callable, receiver, span)
            }
            FirCallTarget::External { declaration, .. } => {
                let receiver = match &call.dispatch_receiver {
                    Some(receiver) => Some(self.receiver_class(receiver.value, span)?),
                    None => None,
                };
                self.external_callee(*declaration, receiver, span)
            }
            FirCallTarget::Intrinsic { .. } => {
                Err(self.refuse(span, "a call to a compiler intrinsic"))
            }
            FirCallTarget::Classifier { .. } => {
                Err(self.refuse(span, "a call through a classifier"))
            }
            FirCallTarget::Super { .. } => Err(self.refuse(span, "a `super` call")),
        }
    }

    fn resolve_call_type_arguments(
        &self,
        call: &FirCall,
        count: usize,
        span: Span,
    ) -> Result<Vec<krusty_plugin_api::ir::TypeIdentity>, Refusal> {
        let mut type_arguments = vec![None; count];
        for substitution in call.substitutions.iter() {
            let ordinal = match substitution.parameter {
                FirTypeParameterRef::External { ordinal, .. } => ordinal as usize,
                FirTypeParameterRef::Module(_) => {
                    return Err(self.refuse(span, "a type argument of a module function"));
                }
            };
            let Some(slot) = type_arguments.get_mut(ordinal) else {
                return Err(self.refuse(span, "a type argument beyond the callee's"));
            };
            *slot = Some(self.ty(substitution.value.get(), span)?);
        }
        type_arguments
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| self.refuse(span, "a call with a type argument left uninferred"))
    }

    fn spill_temporary(
        &mut self,
        name: String,
        init_ir: ExpressionIr,
        init_ty: Ty,
        statements: &mut Vec<StatementIr>,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let expr_span = init_ir.span;
        let ty = self.ty(init_ty, span)?;
        let slot = ValueId(self.values.len() as u32);
        self.values.push(ValueSlot::Temporary);
        statements.push(StatementIr::Variable(VariableIr {
            span: expr_span,
            name,
            ty,
            mutable: false,
            temporary: true,
            initializer: Some(init_ir),
        }));
        Ok(ExpressionIr {
            span: expr_span,
            kind: ExpressionKind::GetValue(slot),
        })
    }

    /// `arguments` as the source wrote them. A dependency default the provider states as a
    /// constant reaches checked FIR as that value, which kotlinc's IR leaves omitted.
    pub(super) fn written_arguments(&self, arguments: &[FirCallArgument]) -> Vec<FirCallArgument> {
        let omitted = |value: FirExprId| {
            let origin = self.observed.body.expr(value)?.origin;
            match self.observed.source_map.origins().get(origin)? {
                Origin::Synthetic {
                    kind: SyntheticOriginKind::DefaultArgument,
                    ..
                } => Some(origin),
                _ => None,
            }
        };
        arguments
            .iter()
            .map(|argument| match argument {
                FirCallArgument::Expression {
                    parameter, value, ..
                } => omitted(*value).map_or_else(
                    || argument.clone(),
                    |origin| FirCallArgument::Default {
                        parameter: *parameter,
                        origin,
                    },
                ),
                _ => argument.clone(),
            })
            .collect()
    }

    pub(super) fn call_expression(
        &mut self,
        call: &FirCall,
        ty: Ty,
        span: Span,
        written: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let source_arguments = self.written_arguments(&call.arguments);
        if !arguments_reordered(&source_arguments) {
            let call_ir = self.call(call, ty, span)?;
            return Ok(ExpressionIr {
                span: plugin_span(self.offsets, written),
                kind: ExpressionKind::Call(Box::new(call_ir)),
            });
        }
        let (callee, layout) = self.resolve_call_callee(call, span)?;
        let type_arguments =
            self.resolve_call_type_arguments(call, layout.type_parameters, span)?;
        let result_ty = self.ty(ty, span)?;
        let saved = self.values.len();
        let encoded = (|| {
            let mut statements = Vec::new();
            let mut arguments: Vec<Option<ExpressionIr>> = Vec::new();
            let mut tmp_index = 0usize;
            match (layout.dispatch, &call.dispatch_receiver) {
                (true, Some(receiver)) => {
                    let recv_ir = self.converted(receiver.value, receiver.conversion, span)?;
                    let recv_ty = self.converted_ty(receiver.value, receiver.conversion, span)?;
                    let name = format!("tmp{tmp_index}_dispatch");
                    tmp_index += 1;
                    let ref_ir =
                        self.spill_temporary(name, recv_ir, recv_ty, &mut statements, span)?;
                    arguments.push(Some(ref_ir));
                }
                (false, None) => {}
                _ => return Err(self.refuse(span, "a call's dispatch receiver")),
            }
            match (layout.extension, &call.extension_receiver) {
                (true, Some(receiver)) => {
                    let recv_ir = self.converted(receiver.value, receiver.conversion, span)?;
                    let recv_ty = self.converted_ty(receiver.value, receiver.conversion, span)?;
                    let name = format!("tmp{tmp_index}_extension");
                    tmp_index += 1;
                    let ref_ir =
                        self.spill_temporary(name, recv_ir, recv_ty, &mut statements, span)?;
                    arguments.push(Some(ref_ir));
                }
                (false, None) => {}
                _ => return Err(self.refuse(span, "a call's extension receiver")),
            }
            let first = arguments.len();
            arguments.resize_with(first + layout.values, || None);
            for argument in &source_arguments {
                match argument {
                    FirCallArgument::Expression {
                        parameter,
                        value,
                        conversion,
                    } if (*parameter as usize) < layout.values => {
                        let arg_ir = self.converted(*value, *conversion, span)?;
                        let arg_ty = self.converted_ty(*value, *conversion, span)?;
                        let name = format!("tmp{tmp_index}_arg{parameter}");
                        tmp_index += 1;
                        let ref_ir =
                            self.spill_temporary(name, arg_ir, arg_ty, &mut statements, span)?;
                        arguments[first + *parameter as usize] = Some(ref_ir);
                    }
                    FirCallArgument::Default { parameter, .. }
                        if (*parameter as usize) < layout.values => {}
                    FirCallArgument::Expression { .. } | FirCallArgument::Default { .. } => {
                        return Err(self.refuse(span, "an argument beyond the callee's parameters"));
                    }
                    FirCallArgument::Vararg { .. } => {
                        return Err(self.refuse(span, "a vararg argument"));
                    }
                }
            }
            statements.push(StatementIr::Expression(ExpressionIr {
                span: plugin_span(self.offsets, written),
                kind: ExpressionKind::Call(Box::new(CallIr {
                    callee,
                    origin: CallOrigin::None,
                    ty: result_ty.clone(),
                    type_arguments,
                    arguments,
                })),
            }));
            Ok(ExpressionIr {
                span: plugin_span(self.offsets, span),
                kind: ExpressionKind::Block(Box::new(BlockIr {
                    ty: result_ty,
                    origin: BlockOrigin::None,
                    statements,
                })),
            })
        })();
        self.values.truncate(saved);
        encoded
    }

    pub(super) fn call(&mut self, call: &FirCall, ty: Ty, span: Span) -> Result<CallIr, Refusal> {
        let source_arguments = self.written_arguments(&call.arguments);
        if arguments_reordered(&source_arguments) {
            return Err(self.refuse(span, "reordered named arguments in direct call encoding"));
        }
        if let FirCallTarget::Intrinsic {
            operation:
                FirIntrinsic::PrimitiveCompare {
                    operand,
                    direct_relational: _,
                },
            ..
        } = &call.target
        {
            return self.primitive_compare_to_call(operand.get(), call, CallOrigin::None, span);
        }
        let (callee, layout) = self.resolve_call_callee(call, span)?;
        let mut arguments: Vec<Option<ExpressionIr>> = Vec::new();
        match (layout.dispatch, &call.dispatch_receiver) {
            (true, Some(receiver)) => {
                let mut dispatch = self.converted(receiver.value, receiver.conversion, span)?;
                // With an extension receiver, that one is what is written before the name.
                if !layout.extension {
                    self.place_qualifier(&mut dispatch, span);
                }
                arguments.push(Some(dispatch));
            }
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
        for argument in &source_arguments {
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
        let type_arguments =
            self.resolve_call_type_arguments(call, layout.type_parameters, span)?;
        Ok(CallIr {
            callee,
            origin: CallOrigin::None,
            ty: self.ty(ty, span)?,
            type_arguments,
            arguments,
        })
    }

    /// A call of one of the module's primary constructors.
    fn constructor_call(
        &mut self,
        call: &FirConstructorCall,
        ty: Ty,
        span: Span,
    ) -> Result<CallIr, Refusal> {
        let (declaration, external) = match &call.target {
            FirConstructorTarget::Module {
                declaration,
                annotation: None,
            } => (Some(*declaration), None),
            FirConstructorTarget::External {
                declaration,
                annotation: None,
                ..
            } => (None, Some(*declaration)),
            _ => return Err(self.refuse(span, "a construction of an annotation")),
        };
        if call.outer_receiver.is_some()
            || call.context_parameter_count != 0
            || call
                .external_capture_arguments
                .as_ref()
                .is_some_and(|captures| !captures.is_empty())
            || !call.substitutions.is_empty()
        {
            return Err(self.refuse(
                span,
                "a constructor call with an outer instance, captures or type arguments",
            ));
        }
        let callee = match (declaration, external) {
            (_, Some(external)) => self.external_callee(external, None, span)?.0,
            (Some(declaration), None) => {
                let position = self
                    .observed
                    .index
                    .callable(declaration)
                    .and_then(|header| self.constructors.get(&header.declaration))
                    .copied();
                let Some((file, class)) = position else {
                    return Err(
                        self.refuse(span, "a call of a constructor other than a primary one")
                    );
                };
                Callee::ModuleConstructor { file, class }
            }
            (None, None) => unreachable!("every constructor target names its declaration"),
        };
        let source_arguments = self.written_arguments(&call.arguments);
        if arguments_reordered(&source_arguments) {
            return Err(self.refuse(span, "reordered named arguments in a constructor call"));
        }
        let mut arguments: Vec<Option<ExpressionIr>> = Vec::new();
        arguments.resize_with(call.parameter_types.len(), || None);
        for argument in &source_arguments {
            let (parameter, value, conversion) = match argument {
                FirCallArgument::Expression {
                    parameter,
                    value,
                    conversion,
                } => (parameter, value, conversion),
                // A dependency declares its own default, which the call leaves to it.
                FirCallArgument::Default { .. } if external.is_some() => continue,
                _ => {
                    return Err(self.refuse(span, "a defaulted or vararg constructor argument"));
                }
            };
            let Some(slot) = arguments.get_mut(*parameter as usize) else {
                return Err(self.refuse(span, "an argument beyond the constructor's parameters"));
            };
            *slot = Some(self.converted(*value, *conversion, span)?);
        }
        Ok(CallIr {
            callee,
            origin: CallOrigin::None,
            ty: self.ty(ty, span)?,
            type_arguments: Vec::new(),
            arguments,
        })
    }

    /// [`Self::property_call`] of one of the module's own properties, named by its position.
    fn module_property_call(
        &mut self,
        property: PropertyId,
        dispatch_receiver: Option<&crate::fir::FirReceiver>,
        written: Option<(FirExprId, Option<FirConversion>)>,
        ty: Ty,
        span: Span,
    ) -> Result<CallIr, Refusal> {
        let position = self
            .observed
            .index
            .property(property)
            .and_then(|header| self.property_positions.get(&header.declaration))
            .copied();
        let Some(position) = position else {
            return Err(self.refuse(span, "a property that is not one of the module's own"));
        };
        if position.class.is_some() != dispatch_receiver.is_some() {
            return Err(self.refuse(span, "a property accessor with unexpected arguments"));
        }
        let inherited_by = match (position.class, dispatch_receiver) {
            (Some(class), Some(receiver)) => {
                let receiver = self.receiver_class(receiver.value, span)?;
                self.heir(Some(receiver), (position.file, class), span)?
            }
            _ => None,
        };
        let mut arguments = Vec::new();
        if let Some(receiver) = self.converted_receiver(dispatch_receiver, span)? {
            arguments.push(Some(receiver));
        }
        if let Some((value, conversion)) = written {
            arguments.push(Some(self.converted(value, conversion, span)?));
        }
        Ok(CallIr {
            callee: Callee::ModuleAccessor {
                file: position.file,
                class: position.class,
                property: position.property,
                setter: written.is_some(),
                inherited_by,
            },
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

    /// A read of a property as the call of its getter, or, when `written` carries the assigned
    /// value, a write as the call of its setter: kotlinc's IR spells both as calls.
    fn property_call(
        &mut self,
        target: &FirPropertyTarget,
        dispatch_receiver: Option<&crate::fir::FirReceiver>,
        written: Option<(FirExprId, Option<FirConversion>)>,
        ty: Ty,
        span: Span,
    ) -> Result<CallIr, Refusal> {
        if let FirPropertyTarget::Module {
            property,
            inline_splice: None,
        } = target
        {
            return self.module_property_call(*property, dispatch_receiver, written, ty, span);
        }
        let FirPropertyTarget::External {
            property,
            extension_receiver_parameter: None,
            dispatch: FirPropertyDispatch::Ordinary,
            ..
        } = target
        else {
            return Err(self.refuse(
                span,
                "a property that is not an ordinary member or top-level property",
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
        let mut receiver = receiver
            .map(|receiver| self.converted(receiver.value, receiver.conversion, span))
            .transpose()?;
        if let Some(receiver) = &mut receiver {
            self.place_qualifier(receiver, span);
        }
        Ok(receiver)
    }

    /// An object dispatching the access at `span` is at its written qualifier, if it has one.
    fn place_qualifier(&self, dispatch: &mut ExpressionIr, span: Span) {
        if !matches!(dispatch.kind, ExpressionKind::GetObject(_)) {
            return;
        }
        if let Some(qualifier) = self.calls.receiver(span) {
            dispatch.span = plugin_span(self.offsets, qualifier);
        }
    }

    fn module_callee(
        &self,
        callable: crate::fir::CallableId,
        receiver: Option<TypeName>,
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
                    inherited_by: self.heir(receiver, (file, class), span)?,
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

    /// The receiver's class, when it inherits the member that the class at `declaring` declares.
    fn heir(
        &self,
        receiver: Option<TypeName>,
        declaring: (u32, u32),
        span: Span,
    ) -> Result<Option<(u32, u32)>, Refusal> {
        let Some(receiver) = receiver else {
            return Ok(None);
        };
        let slot = self
            .observed
            .index
            .classifier_declaration(receiver)
            .and_then(|declaration| self.classes.get(&declaration))
            .copied()
            .ok_or_else(|| self.refuse(span, "a member call on a receiver outside the module"))?;
        Ok((slot != declaring).then_some(slot))
    }

    /// The class a member call's dispatch receiver has: kotlinc's IR calls the member as that
    /// class sees it, a fake override where the class inherits it.
    pub(super) fn receiver_class(
        &self,
        receiver: FirExprId,
        span: Span,
    ) -> Result<TypeName, Refusal> {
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
    pub(super) fn external_callee(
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
        ExternalCallableKind::Constructor => (false, false),
        other => return Err(format!("a call realized as {other:?}")),
    };
    if callable.context_count != 0 {
        return Err("a call to a function with context parameters".into());
    }
    if realization.kind == ExternalCallableKind::Constructor {
        return external_constructor_identity(platform, realization);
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
    let enclosing: Vec<_> = class_record
        .iter()
        .map(|(owner, classifier)| {
            (
                *owner,
                &classifier.type_params()[..classifier.own_type_parameter_count],
            )
        })
        .collect();
    let parameters = TypeParameters {
        callable: formals,
        classes: &enclosing,
        admitting_null: &[],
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
            let declared = callable
                .declared_params
                .as_deref()
                .ok_or_else(|| "a property accessor without declared parameters".to_string())?;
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
                name: callable.name.to_string(),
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

/// [`external_callable_identity`] of a constructor, which its class names. A generic class's and an
/// inner class's constructors are not covered.
fn external_constructor_identity(
    platform: &dyn crate::libraries::SemanticPlatform,
    realization: &crate::libraries::ExternalCallableRealization,
) -> Result<(CallableIdentity, Layout), String> {
    let Some(SemanticCallableOwner::Classifier(owner)) = realization.declaration_owner else {
        return Err("a constructor of unknown class".into());
    };
    let Some(classifier) = platform.classifier(owner) else {
        return Err("a constructor of a class the platform does not describe".into());
    };
    if !classifier.type_params().is_empty() {
        return Err("a construction of a generic dependency class".into());
    }
    if classifier.outer_instance.is_some() {
        return Err("a construction of a dependency's inner class".into());
    }
    let value_parameters = realization
        .callable
        .declared_params
        .as_deref()
        .ok_or_else(|| "a call to a dependency without declared parameters".to_string())?
        .iter()
        .map(|ty| identity(*ty, TypeParameters::NONE))
        .collect::<Result<Vec<_>, _>>()?;
    let values = value_parameters.len();
    let class = class_name(owner);
    Ok((
        CallableIdentity {
            kind: CallableKind::Constructor,
            package: class.package,
            classes: class.classes,
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters,
        },
        Layout {
            dispatch: false,
            extension: false,
            values,
            type_parameters: 0,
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
        FirConversionKind::BottomNotNullAssertion { .. } => "bottom not-null assertion narrowing",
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

pub(super) fn arguments_reordered(arguments: &[FirCallArgument]) -> bool {
    let mut prev_param = None;
    for argument in arguments {
        if let FirCallArgument::Expression { parameter, .. } = argument {
            if prev_param.is_some_and(|prev| *parameter <= prev) {
                return true;
            }
            prev_param = Some(*parameter);
        }
    }
    false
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
            let scope = BodyScope {
                observed: &observed,
                raw_text,
                offsets: &offsets,
                calls: &calls,
                positions: &positions,
                property_positions: &HashMap::default(),
                constructors: &HashMap::default(),
                classes: &HashMap::default(),
                owner_is_class: false,
            };
            match encode_function(scope, declaration, None) {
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
fun commonReading(value: Reading, limit: Double): Boolean = value < limit
fun commonReadingConstant(value: Reading): Boolean = value < 0.0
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
                })] = fn_ir.body.as_ref().unwrap().statements.as_slice()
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
            by_name("commonReadingConstant"),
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
        })] = by_name("explicitCompare")
            .body
            .as_ref()
            .unwrap()
            .statements
            .as_slice()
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

    fn encode_single_file_module(text: &str) -> krusty_plugin_api::ir::ModuleIr {
        let stdlib = crate::toolchain::stdlib_jar().expect("stdlib jar");
        let jdk = crate::toolchain::jdk_modules().expect("jdk modules");
        let classpath =
            std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
        let sources = [SourceInput::kotlin(text).with_file_stem("Test")];
        let stems = vec!["Test".to_string()];
        let paths = vec!["Test.kt".to_string()];
        let mut diagnostics = DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in_and_prepare(
            &sources,
            crate::frontend::PlatformProvider::jvm(Box::new(
                crate::jvm::jvm_libraries::JvmLibraries::new(classpath).expect("the JVM provider"),
            )),
            &crate::features::Session::from(
                crate::features::LangFeatures::from_source_in_environment(text),
            ),
            |files, symbols| crate::jvm::prepare_module_symbols(files, &stems, symbols),
            &mut diagnostics,
        );
        let mut encoder = crate::plugin_ir::ModuleIrEncoder::new(&paths);
        crate::compiler::lower_analyzed_observing(analysis, &stems, &mut encoder, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
        encoder
            .finish()
            .unwrap_or_else(|refusal| panic!("encode module IR refused: {}", refusal.what))
    }

    #[test]
    fn encodes_ieee754_equality_for_float_and_double_and_eqeq_for_int() {
        if crate::toolchain::stdlib_jar().is_none() || crate::toolchain::jdk_modules().is_none() {
            return;
        }
        let module = encode_single_file_module(
            r#"package eqtest
fun eqFloat(a: Float, b: Float): Boolean = a == b
fun neqFloat(a: Float, b: Float): Boolean = a != b
fun eqDouble(a: Double, b: Double): Boolean = a == b
fun neqDouble(a: Double, b: Double): Boolean = a != b
fun eqInt(a: Int, b: Int): Boolean = a == b
"#,
        );
        let fn_by_name = |target: &str| -> &FunctionIr {
            module.files[0]
                .functions
                .iter()
                .find(|fn_ir| fn_ir.name == target)
                .unwrap_or_else(|| panic!("missing encoded function `{target}`"))
        };
        fn returned_expr(fn_ir: &FunctionIr) -> &ExpressionIr {
            let [StatementIr::Expression(ExpressionIr {
                kind: ExpressionKind::Return(inner),
                ..
            })] = fn_ir.body.as_ref().unwrap().statements.as_slice()
            else {
                panic!("expected single return in {}", fn_ir.name);
            };
            inner
        }
        let assert_ieee = |fn_name: &str, negated: bool, scalar: &str| {
            let expr = returned_expr(fn_by_name(fn_name));
            let eq_call = if negated {
                let ExpressionKind::Call(not_call) = &expr.kind else {
                    panic!("expected Boolean.not wrapper in {fn_name}");
                };
                assert_eq!(not_call.origin, CallOrigin::Excleq);
                let Callee::External(not_id) = &not_call.callee else {
                    panic!("expected external Boolean.not callee in {fn_name}");
                };
                assert_eq!(not_id.package, "kotlin");
                assert_eq!(not_id.classes, vec!["Boolean".to_string()]);
                assert_eq!(not_id.kind, CallableKind::Function { name: "not".into() });
                let [Some(inner)] = not_call.arguments.as_slice() else {
                    panic!("expected single argument to Boolean.not in {fn_name}");
                };
                let ExpressionKind::Call(eq_call) = &inner.kind else {
                    panic!("expected inner ieee754equals call in {fn_name}");
                };
                assert_eq!(eq_call.origin, CallOrigin::Excleq);
                eq_call
            } else {
                let ExpressionKind::Call(eq_call) = &expr.kind else {
                    panic!("expected ieee754equals call in {fn_name}");
                };
                assert_eq!(eq_call.origin, CallOrigin::Eqeq);
                eq_call
            };
            let Callee::External(id) = &eq_call.callee else {
                panic!("expected external ieee754equals callee in {fn_name}");
            };
            assert_eq!(id.package, "kotlin.internal.ir");
            assert_eq!(
                id.kind,
                CallableKind::Function {
                    name: "ieee754equals".into()
                }
            );
            let nullable_scalar = kotlin_simple_type(scalar, true);
            assert_eq!(
                id.value_parameters,
                vec![nullable_scalar.clone(), nullable_scalar]
            );
        };

        assert_ieee("eqFloat", false, "Float");
        assert_ieee("neqFloat", true, "Float");
        assert_ieee("eqDouble", false, "Double");
        assert_ieee("neqDouble", true, "Double");

        let ExpressionKind::Call(int_eq) = &returned_expr(fn_by_name("eqInt")).kind else {
            panic!("expected EQEQ call in eqInt");
        };
        assert_eq!(int_eq.origin, CallOrigin::Eqeq);
        let Callee::External(int_id) = &int_eq.callee else {
            panic!("expected external EQEQ callee");
        };
        assert_eq!(
            int_id.kind,
            CallableKind::Function {
                name: "EQEQ".into()
            }
        );
    }

    #[test]
    fn encodes_reordered_named_arguments_with_source_order_temporaries() {
        if crate::toolchain::stdlib_jar().is_none() || crate::toolchain::jdk_modules().is_none() {
            return;
        }
        let module = encode_single_file_module(
            r#"package ordtest
object Box {
    fun m(a: Int, b: Int): Int = a - b
}
fun f(a: Int, b: Int): Int = a - b
fun nextA(x: Int): Int = x + 1
fun nextB(y: Int): Int = y + 2
fun makeBox(): Box = Box
fun reorderedTop(x: Int, y: Int): Int = f(b = nextB(y), a = nextA(x))
fun reorderedMember(x: Int, y: Int): Int = makeBox().m(b = nextB(y), a = nextA(x))
fun inOrderTop(x: Int, y: Int): Int = f(a = nextA(x), b = nextB(y))
"#,
        );
        let fn_by_name = |target: &str| -> &FunctionIr {
            module.files[0]
                .functions
                .iter()
                .find(|fn_ir| fn_ir.name == target)
                .unwrap_or_else(|| panic!("missing encoded function `{target}`"))
        };

        // reorderedTop: BlockIr [val tmp0_arg1 = nextB(y), val tmp1_arg0 = nextA(x), f(tmp1_arg0, tmp0_arg1)]
        let [StatementIr::Expression(ExpressionIr {
            kind: ExpressionKind::Return(top_ret),
            ..
        })] = fn_by_name("reorderedTop")
            .body
            .as_ref()
            .unwrap()
            .statements
            .as_slice()
        else {
            panic!("expected single return in reorderedTop");
        };
        let ExpressionKind::Block(top_block) = &top_ret.kind else {
            panic!("expected BlockIr for reorderedTop, got {:?}", top_ret.kind);
        };
        let [StatementIr::Variable(v0), StatementIr::Variable(v1), StatementIr::Expression(call_expr)] =
            top_block.statements.as_slice()
        else {
            panic!(
                "expected 2 temps + call in reorderedTop, got {:?}",
                top_block.statements
            );
        };
        assert!(!v0.mutable && !v1.mutable);
        let ExpressionKind::Call(v0_call) = &v0.initializer.as_ref().unwrap().kind else {
            panic!("expected call init on v0");
        };
        let ExpressionKind::Call(v1_call) = &v1.initializer.as_ref().unwrap().kind else {
            panic!("expected call init on v1");
        };
        assert_ne!(v0_call.callee, v1_call.callee);
        let ExpressionKind::Call(top_call) = &call_expr.kind else {
            panic!("expected final CallIr in reorderedTop");
        };
        assert!(matches!(
            top_call.arguments.as_slice(),
            [
                Some(ExpressionIr {
                    kind: ExpressionKind::GetValue(ValueId(3)),
                    ..
                }),
                Some(ExpressionIr {
                    kind: ExpressionKind::GetValue(ValueId(2)),
                    ..
                }),
            ]
        ));

        // reorderedMember: BlockIr [val tmp0_dispatch = makeBox(), val tmp1_arg1 = nextB(y), val tmp2_arg0 = nextA(x), tmp0_dispatch.m(tmp2_arg0, tmp1_arg1)]
        let [StatementIr::Expression(ExpressionIr {
            kind: ExpressionKind::Return(mem_ret),
            ..
        })] = fn_by_name("reorderedMember")
            .body
            .as_ref()
            .unwrap()
            .statements
            .as_slice()
        else {
            panic!("expected single return in reorderedMember");
        };
        let ExpressionKind::Block(mem_block) = &mem_ret.kind else {
            panic!(
                "expected BlockIr for reorderedMember, got {:?}",
                mem_ret.kind
            );
        };
        assert_eq!(mem_block.statements.len(), 4);
        let StatementIr::Expression(mem_call_expr) = &mem_block.statements[3] else {
            panic!("expected final call expression in reorderedMember");
        };
        let ExpressionKind::Call(mem_call) = &mem_call_expr.kind else {
            panic!("expected CallIr in reorderedMember");
        };
        assert!(matches!(
            mem_call.arguments.as_slice(),
            [
                Some(ExpressionIr {
                    kind: ExpressionKind::GetValue(ValueId(2)),
                    ..
                }),
                Some(ExpressionIr {
                    kind: ExpressionKind::GetValue(ValueId(4)),
                    ..
                }),
                Some(ExpressionIr {
                    kind: ExpressionKind::GetValue(ValueId(3)),
                    ..
                }),
            ]
        ));

        // inOrderTop: encoded directly as CallIr without a BlockIr wrapper
        let [StatementIr::Expression(ExpressionIr {
            kind: ExpressionKind::Return(in_order_ret),
            ..
        })] = fn_by_name("inOrderTop")
            .body
            .as_ref()
            .unwrap()
            .statements
            .as_slice()
        else {
            panic!("expected single return in inOrderTop");
        };
        assert!(
            matches!(in_order_ret.kind, ExpressionKind::Call(_)),
            "expected direct CallIr for inOrderTop, got {:?}",
            in_order_ret.kind
        );
    }

    #[test]
    fn encodes_a_lambda_without_parameters_or_captures_with_its_own_locals() {
        let (Some(stdlib), Some(jdk)) = (
            crate::toolchain::stdlib_jar(),
            crate::toolchain::jdk_modules(),
        ) else {
            return;
        };
        let classpath =
            std::sync::Arc::new(crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]));
        let sources =
            [
                SourceInput::kotlin("fun box() {\n    val block = { val sum = 1 + 2 }\n}\n")
                    .with_file_stem("Main"),
            ];
        let stems = ["Main".to_string()];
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
        let texts = [sources[0].text];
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
        let (_, function) = recorded
            .functions
            .iter()
            .find(|(name, _)| name == "box")
            .expect("the encoded `box`");
        let [StatementIr::Variable(VariableIr {
            initializer:
                Some(ExpressionIr {
                    kind: ExpressionKind::FunctionExpression(lambda),
                    ..
                }),
            ..
        })] = function
            .body
            .as_ref()
            .map(|body| body.statements.as_slice())
            .unwrap_or_default()
        else {
            panic!("expected one lambda local, got {:?}", function.body);
        };
        assert_eq!(lambda.parameters, Vec::new());
        assert_eq!(
            lambda.return_type,
            identity(Ty::Unit, TypeParameters::NONE).unwrap()
        );
        let [StatementIr::Variable(variable)] = lambda.body.statements.as_slice() else {
            panic!("expected the lambda's one local, got {:?}", lambda.body);
        };
        assert_eq!(variable.name, "sum");
    }
}
