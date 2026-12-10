//! Why an annotation argument did not fold to a compile-time constant, reported as kotlinc's
//! `FirAnnotationArgumentChecker` does: on the argument (or the array element) itself, never on the
//! annotation.

use super::*;
use crate::kotlin_version::Quirk;
use crate::libraries::builtin_declaration::IntrinsicPropertyOperation;

/// The diagnostic one non-constant annotation argument earns (kotlinc's `ConstantArgumentKind`).
#[derive(Clone, Copy)]
enum NonConstantArgument {
    /// `ANNOTATION_ARGUMENT_MUST_BE_CONST`.
    NotConst,
    /// `ANNOTATION_ARGUMENT_MUST_BE_ENUM_CONST`: a property of enum type, not an entry.
    NotEnumConstant,
    /// `ANNOTATION_ARGUMENT_MUST_BE_KCLASS_LITERAL`: a class literal of a value (`value::class`).
    NotKClassLiteral,
    /// `NON_CONST_VAL_USED_IN_CONSTANT_EXPRESSION`: a `val` that could have been `const`.
    NonConstVal,
    /// `ANNOTATION_ARGUMENT_WITH_CONTROL_FLOW_NOT_SUPPORTED` (2.5): an `if` or `when`.
    ControlFlow,
    /// The argument already failed resolution, which is its only diagnostic.
    ResolutionError,
}

/// A non-constant value and the expression kotlinc reports it on. From 2.5 that is the
/// offending operand, template part or nested argument itself; before, the whole argument.
type Located = (ExprId, NonConstantArgument);

/// Whether a value stands directly in an annotation slot or inside a constant expression. Enum
/// entries and class literals are legal in the former position, but are not scalar constants an
/// operator or template can consume.
#[derive(Clone, Copy, Eq, PartialEq)]
enum ConstantUse {
    DirectAnnotationValue,
    EmbeddedExpression,
}

impl<'a> Checker<'a> {
    /// Annotation publication precedes capture discovery. An unchecked anonymous object still
    /// needs its body checked so the annotation reports its non-constant argument.
    pub(super) fn check_anonymous_constructor_body(&self, declaration: DeclId) -> bool {
        self.discover_anonymous_captures
            || self.discovers_captures_at_construction
            || (self.annotation_argument_depth != 0
                && !self
                    .discovered_anonymous_captures
                    .contains_key(&declaration))
    }

    /// Report the arguments of an application whose values did not fold. Returns false when no
    /// argument is one kotlinc classifies, so the application's fold failure is krusty's own.
    pub(super) fn report_non_constant_annotation_arguments(
        &mut self,
        arguments: &[ExprId],
    ) -> bool {
        let mut diagnostics = Vec::new();
        for &argument in arguments {
            self.annotation_argument_diagnostics(argument, &mut diagnostics);
        }
        for (expression, kind) in &diagnostics {
            let (name, message) = match kind {
                NonConstantArgument::NotConst => (
                    crate::diag::names::ANNOTATION_ARGUMENT_MUST_BE_CONST,
                    "Annotation argument must be a compile-time constant.",
                ),
                NonConstantArgument::NotEnumConstant => (
                    crate::diag::names::ANNOTATION_ARGUMENT_MUST_BE_ENUM_CONST,
                    "Enum annotation argument must be an enum constant.",
                ),
                NonConstantArgument::NotKClassLiteral => (
                    crate::diag::names::ANNOTATION_ARGUMENT_MUST_BE_KCLASS_LITERAL,
                    "Annotation argument must be class literal (T::class).",
                ),
                NonConstantArgument::NonConstVal => (
                    crate::diag::names::NON_CONST_VAL_USED_IN_CONSTANT_EXPRESSION,
                    "Only 'const val' can be used in constant expressions.",
                ),
                NonConstantArgument::ControlFlow => (
                    crate::diag::names::ANNOTATION_ARGUMENT_WITH_CONTROL_FLOW_NOT_SUPPORTED,
                    "Control flow in annotation argument is not supported.",
                ),
                NonConstantArgument::ResolutionError => continue,
            };
            self.diags.error_named(
                self.annotation_argument_diagnostic_span(*expression),
                name,
                message,
            );
        }
        !diagnostics.is_empty()
    }

    fn annotation_argument_diagnostic_span(&self, expression: ExprId) -> Span {
        let span = self.span(expression);
        if !self.reports_on_whole_argument()
            || constant_evaluation::selected_intrinsic_property_operation(
                self.checked_constant_context(),
                expression,
            ) != Some(IntrinsicPropertyOperation::CallableReferenceName)
        {
            return span;
        }
        let Expr::Member { receiver, .. } = self.file.expr(expression) else {
            return span;
        };
        let Expr::CallableRef {
            receiver: Some(bound),
            ..
        } = self.file.expr(*receiver)
        else {
            return span;
        };
        // The parser keeps parentheses separately from the receiver expression. They are part of
        // the complete annotation argument when the diagnostic covers the callable-name read.
        let parentheses = &self.file.parenthesized_expression_spans;
        parentheses
            .get(&receiver.0)
            .or_else(|| parentheses.get(&bound.0))
            .map_or(span, |parentheses| Span::new(parentheses.lo, span.hi))
    }

    /// Collect kotlinc's diagnostics for one argument in emission order. An array (a literal, an
    /// `arrayOf`-family call, or the operand of a vararg spread) reports an aggregate
    /// `NON_CONST_VAL_USED_IN_CONSTANT_EXPRESSION` before its element diagnostics when any element
    /// is non-constant, except for dedicated enum/KClass and resolution-error cases.
    fn annotation_argument_diagnostics(
        &self,
        argument: ExprId,
        diagnostics: &mut Vec<(ExprId, NonConstantArgument)>,
    ) {
        let elements = match self.file.expr(argument) {
            Expr::AnnotationArrayLiteral(elements) => elements.as_slice(),
            _ => match self.synthetic_vararg_elements(argument) {
                Some(elements) => elements,
                None => {
                    if let Some((at, kind)) = self.non_constant_argument(argument) {
                        let at = if self.reports_on_whole_argument() {
                            argument
                        } else {
                            at
                        };
                        diagnostics.push((at, kind));
                    }
                    return;
                }
            },
        };
        let first_element_diagnostic = diagnostics.len();
        for &element in elements {
            self.annotation_argument_diagnostics(element, diagnostics);
        }
        if diagnostics[first_element_diagnostic..]
            .iter()
            .any(|(_, kind)| {
                matches!(
                    kind,
                    NonConstantArgument::NotConst
                        | NonConstantArgument::NonConstVal
                        | NonConstantArgument::ControlFlow
                )
            })
        {
            diagnostics.insert(
                first_element_diagnostic,
                (argument, NonConstantArgument::NonConstVal),
            );
        }
    }

    /// Source elements packed by a vararg array operation (`arrayOf`, an array literal), in their
    /// own order.
    pub(super) fn synthetic_vararg_elements(&self, argument: ExprId) -> Option<&'a [ExprId]> {
        use crate::synthetics::SyntheticKind;
        let Expr::Call { args, .. } = self.file.expr(argument) else {
            return None;
        };
        matches!(
            self.selected_array_operation(argument),
            Some(
                SyntheticKind::PrimitiveVararg(_)
                    | SyntheticKind::ReferenceVararg
                    | SyntheticKind::EmptyReference,
            )
        )
        .then_some(args.as_slice())
    }

    /// The first non-constant source value inside one annotation slot. Nested annotations inherit
    /// this kind at their own call span; unlike a direct array diagnostic, they do not inherit the
    /// array's additional aggregate diagnostic.
    fn first_non_constant_annotation_argument(&self, argument: ExprId) -> Option<Located> {
        if let Some(elements) = self.synthetic_vararg_elements(argument) {
            return elements
                .iter()
                .find_map(|&element| self.first_non_constant_annotation_argument(element));
        }
        match self.file.expr(argument) {
            Expr::AnnotationArrayLiteral(elements) => elements
                .iter()
                .find_map(|&element| self.first_non_constant_annotation_argument(element)),
            _ => self.non_constant_argument(argument),
        }
    }

    pub(super) fn check_annotation_parameter_default_constness(&mut self, default: ExprId) {
        use crate::diag::names::ANNOTATION_PARAMETER_DEFAULT_VALUE_MUST_BE_CONSTANT;

        if !self.suppresses_diagnostic(ANNOTATION_PARAMETER_DEFAULT_VALUE_MUST_BE_CONSTANT.as_str())
            && self
                .first_non_constant_annotation_argument(default)
                .is_some_and(|(_, kind)| !matches!(kind, NonConstantArgument::ResolutionError))
        {
            self.diags.error_named(
                self.span(default),
                ANNOTATION_PARAMETER_DEFAULT_VALUE_MUST_BE_CONSTANT,
                "Default value of annotation parameter must be a compile-time constant.",
            );
        }
    }

    /// A nested annotation selects a constructor or an annotation application. A function
    /// returning an annotation is still an ordinary call, including through a function value.
    pub(super) fn constructs_nested_annotation(&self, call: ExprId) -> bool {
        !self.resolved_calls.contains_key(&call)
            && !matches!(
                self.expr_lowers.get(&call),
                Some(ExprLowering::Invoke { .. } | ExprLowering::ReceiverFnInvoke { .. })
            )
            && self.expr_types[call.0 as usize]
                .kotlin_class_internal()
                .is_some_and(|annotation| self.annotation_shape(annotation).is_some())
    }

    /// A class literal folds only when its receiver selected a classifier. One whose receiver
    /// failed to resolve is not a constant; one whose receiver is a value is not a class literal.
    fn non_constant_argument(&self, leaf: ExprId) -> Option<Located> {
        self.non_constant_argument_for(leaf, ConstantUse::DirectAnnotationValue)
    }

    fn non_constant_argument_for(
        &self,
        leaf: ExprId,
        constant_use: ConstantUse,
    ) -> Option<Located> {
        if let Expr::CallableRef {
            receiver: Some(receiver),
            name,
        } = self.file.expr(leaf)
        {
            if name == "class" {
                if !self.class_literal_targets.contains_key(&leaf) {
                    let kind = if self.expr_types[receiver.0 as usize] == Ty::Error {
                        if !self
                            .file
                            .language
                            .reference
                            .has(Quirk::UnresolvedClassLiteralArgumentMustBeConst)
                        {
                            return Some((leaf, NonConstantArgument::ResolutionError));
                        }
                        NonConstantArgument::NotConst
                    } else {
                        NonConstantArgument::NotKClassLiteral
                    };
                    return Some((leaf, Self::kind_for_constant_use(kind, constant_use)));
                }
                return (constant_use == ConstantUse::EmbeddedExpression)
                    .then_some((leaf, NonConstantArgument::NotConst));
            }
        }
        if self.expr_types[leaf.0 as usize] == Ty::Error {
            return Some((leaf, NonConstantArgument::ResolutionError));
        }
        if let Expr::Member { receiver, .. } = self.file.expr(leaf) {
            match constant_evaluation::selected_intrinsic_property_operation(
                self.checked_constant_context(),
                leaf,
            ) {
                Some(IntrinsicPropertyOperation::StringLength) => {
                    if self.annotation_scalar_folds(leaf) {
                        return None;
                    }
                    return self
                        .non_constant_argument_for(*receiver, ConstantUse::EmbeddedExpression);
                }
                Some(IntrinsicPropertyOperation::EnumName) => {
                    return self.non_constant_enum_name(leaf, *receiver);
                }
                Some(IntrinsicPropertyOperation::CallableReferenceName) => {
                    return self.non_constant_callable_name(leaf, *receiver);
                }
                _ => {}
            }
        }
        self.non_constant_expression(leaf, constant_use)
            .map(|(at, kind)| (at, Self::kind_for_constant_use(kind, constant_use)))
    }

    /// A callable name is an intrinsic only when constant evaluation succeeds for the selected
    /// reference. When it cannot fold, kotlinc points at the bound value, or at the reference
    /// itself when there is no written bound value.
    fn non_constant_callable_name(&self, read: ExprId, receiver: ExprId) -> Option<Located> {
        if !self.file.language.intrinsic_const_evaluation {
            return Some((read, NonConstantArgument::NotConst));
        }
        if self.annotation_scalar_folds(read) {
            return None;
        }
        Some(match self.file.expr(receiver) {
            Expr::CallableRef {
                receiver: Some(bound),
                ..
            } => self
                .non_constant_argument_for(*bound, ConstantUse::DirectAnnotationValue)
                .unwrap_or((*bound, NonConstantArgument::NotConst)),
            _ => (receiver, NonConstantArgument::NotConst),
        })
    }

    fn annotation_scalar_folds(&self, expression: ExprId) -> bool {
        constant_evaluation::checked_constant_expression(
            self.checked_constant_context(),
            expression,
            self.expr_types[expression.0 as usize],
        )
        .is_some()
    }

    /// Without `+IntrinsicConstEvaluation`, `Enum.name` is an ordinary non-constant read. With it,
    /// the read is an intrinsic whose kind is its receiver's as an enum value: constant for an
    /// entry named directly, and otherwise the receiver's own diagnostic, which a template or
    /// operator around the `String` read keeps.
    fn non_constant_enum_name(&self, read: ExprId, receiver: ExprId) -> Option<Located> {
        if !self.file.language.intrinsic_const_evaluation {
            return Some((read, NonConstantArgument::NotConst));
        }
        if constant_evaluation::intrinsic_const_enum_entry(
            self.checked_constant_context(),
            receiver,
        )
        .is_some()
        {
            return None;
        }
        self.non_constant_argument_for(receiver, ConstantUse::DirectAnnotationValue)
    }

    /// Enum/KClass diagnostics describe values that stand directly in the annotation slot. Once
    /// embedded in a scalar expression, either value makes that complete expression non-constant.
    fn kind_for_constant_use(
        kind: NonConstantArgument,
        constant_use: ConstantUse,
    ) -> NonConstantArgument {
        match (constant_use, kind) {
            (
                ConstantUse::EmbeddedExpression,
                NonConstantArgument::NotEnumConstant | NonConstantArgument::NotKClassLiteral,
            ) => NonConstantArgument::NotConst,
            _ => kind,
        }
    }

    /// kotlinc's `computeConstantExpressionKind` for the expression forms krusty selects with a
    /// known answer: a compiler-intrinsic operator is as constant as its first non-constant operand,
    /// a lexical value or a branch is never constant, a property read is constant only for a `const
    /// val`, a cast keeps its operand's kind, and an indexed read, type test, range test, null
    /// handling, `try`, lambda, block, branch, selected constructor, or selected non-intrinsic call
    /// is never constant; a call producing a `KClass` is not a class literal. Other forms
    /// (compiler intrinsics kotlinc may evaluate) are not classified here.
    fn non_constant_expression(
        &self,
        expression: ExprId,
        constant_use: ConstantUse,
    ) -> Option<Located> {
        if let Some(&receiver) = self.resolved_constant_receivers.get(&expression) {
            return Some((receiver, NonConstantArgument::NotConst));
        }
        if self.resolved_constants.contains_key(&expression) {
            return None;
        }
        if self.resolved_enum_entries.contains_key(&expression) {
            return (constant_use == ConstantUse::EmbeddedExpression)
                .then_some((expression, NonConstantArgument::NotConst));
        }
        match self.file.expr(expression) {
            Expr::Binary { op, lhs, rhs, .. }
                if self.operator_propagates_constant_kind(expression, *op) =>
            {
                self.non_constant_argument_for(*lhs, ConstantUse::EmbeddedExpression)
                    .or_else(|| {
                        self.non_constant_argument_for(*rhs, ConstantUse::EmbeddedExpression)
                    })
            }
            Expr::Binary { .. } => Some((expression, NonConstantArgument::NotConst)),
            Expr::Unary { op, operand }
                if self.unary_operator_propagates_constant_kind(expression, *op) =>
            {
                self.non_constant_argument_for(*operand, ConstantUse::EmbeddedExpression)
            }
            Expr::Unary { .. } => Some((expression, NonConstantArgument::NotConst)),
            Expr::Template(parts) => parts.iter().find_map(|part| match part {
                TemplatePart::Str(_) => None,
                TemplatePart::Expr(expression) => {
                    self.non_constant_argument_for(*expression, ConstantUse::EmbeddedExpression)
                }
            }),
            Expr::As { operand, .. } => {
                self.non_constant_argument_for(*operand, ConstantUse::EmbeddedExpression)
            }
            Expr::Index { .. }
            | Expr::SafeIndex { .. }
            | Expr::Is { .. }
            | Expr::InRange { .. }
            | Expr::NotNull { .. }
            | Expr::Elvis { .. }
            | Expr::SafeCall { .. }
            | Expr::Try { .. }
            | Expr::Lambda { .. }
            | Expr::Block { .. } => Some((expression, NonConstantArgument::NotConst)),
            Expr::If { .. } | Expr::When { .. } => Some((
                expression,
                if self.reports_on_whole_argument() {
                    NonConstantArgument::NotConst
                } else {
                    NonConstantArgument::ControlFlow
                },
            )),
            // kotlinc reports a nested annotation at its call, with the kind of its first
            // non-constant argument.
            Expr::Call { args, .. } if self.constructs_nested_annotation(expression) => args
                .iter()
                .find_map(|&argument| self.first_non_constant_annotation_argument(argument)),
            Expr::Call { callee, .. }
                if super::constant_evaluation::selected_unary_numeric_operation(
                    self.checked_constant_context(),
                    expression,
                )
                .is_some() =>
            {
                match (
                    self.file.language.intrinsic_const_evaluation,
                    self.file.expr(*callee),
                ) {
                    (true, Expr::Member { receiver, .. }) => {
                        self.non_constant_argument_for(*receiver, ConstantUse::EmbeddedExpression)
                    }
                    _ => Some((expression, NonConstantArgument::NotConst)),
                }
            }
            Expr::Call { .. } => (self.resolved_constructors.contains_key(&expression)
                || matches!(
                    self.expr_lowers.get(&expression),
                    Some(ExprLowering::Invoke { .. } | ExprLowering::ReceiverFnInvoke { .. })
                )
                || self
                    .resolved_calls
                    .get(&expression)
                    .is_some_and(|call| call.compiler_intrinsic().is_none()))
            .then(|| {
                let kind = if self.expr_types[expression.0 as usize].kotlin_class_internal()
                    == Some(crate::types::wk::kclass())
                {
                    NonConstantArgument::NotKClassLiteral
                } else {
                    NonConstantArgument::NotConst
                };
                (expression, kind)
            }),
            _ if let Some(scope::PathRoot::Value(identity)) =
                self.read_flow_roots.get(&expression) =>
            {
                let local = self.local_properties.contains(identity);
                let kind = if local && self.expression_has_enum_type(expression) {
                    NonConstantArgument::NotEnumConstant
                } else if local
                    && !self
                        .file
                        .language
                        .reference
                        .has(Quirk::LocalVariableAnnotationArgumentIsNotConstant)
                {
                    // A `KClass` value embedded in an expression, like an enum, only makes the
                    // complete expression non-constant.
                    if constant_use == ConstantUse::EmbeddedExpression
                        && self.expr_types[expression.0 as usize].kotlin_class_internal()
                            == Some(crate::types::wk::kclass())
                    {
                        NonConstantArgument::NotConst
                    } else {
                        NonConstantArgument::NonConstVal
                    }
                } else {
                    NonConstantArgument::NotConst
                };
                Some((expression, kind))
            }
            _ => self
                .non_constant_property_read(expression)
                .map(|kind| (expression, kind)),
        }
    }

    /// Builtin non-call operators have no selected-call entry. An overload-selected operator only
    /// inherits an operand's diagnostic when the exact declaration carries a compiler intrinsic;
    /// a source overload is an ordinary call and is non-constant as a whole.
    /// Before 2.5 kotlinc reports a non-constant operand, template part or nested argument on the
    /// complete annotation argument that holds it.
    fn reports_on_whole_argument(&self) -> bool {
        self.file
            .language
            .reference
            .has(Quirk::AnnotationArgumentDiagnosedOnWholeExpression)
    }

    fn operator_call_propagates_constant_kind(
        &self,
        expression: ExprId,
        operator: SyntheticOperatorCall,
    ) -> bool {
        self.resolved_operator_calls
            .get(&(expression, operator))
            .map(|target| target.call.as_ref())
            .or_else(|| self.resolved_calls.get(&expression))
            .is_none_or(|call| call.compiler_intrinsic().is_some())
    }

    fn operator_propagates_constant_kind(&self, expression: ExprId, op: BinOp) -> bool {
        let operator = match op {
            BinOp::Add => SyntheticOperatorCall::Plus,
            BinOp::Sub => SyntheticOperatorCall::Minus,
            BinOp::Mul => SyntheticOperatorCall::Times,
            BinOp::Div => SyntheticOperatorCall::Div,
            BinOp::Rem => SyntheticOperatorCall::Rem,
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => SyntheticOperatorCall::CompareTo,
            BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or | BinOp::RefEq | BinOp::RefNe => {
                return true;
            }
        };
        self.operator_call_propagates_constant_kind(expression, operator)
    }

    fn unary_operator_propagates_constant_kind(&self, expression: ExprId, op: UnOp) -> bool {
        let operator = match op {
            UnOp::Neg => SyntheticOperatorCall::UnaryMinus,
            UnOp::Plus => SyntheticOperatorCall::UnaryPlus,
            UnOp::Not => SyntheticOperatorCall::Not,
        };
        self.operator_call_propagates_constant_kind(expression, operator)
    }

    /// A selected non-`const` property read. Enum and KClass results keep their type-specific
    /// diagnostics. Otherwise only a module `val` with a default getter and a literal initializer
    /// could have been `const`; a dependency's declaration carries no initializer, so its reads are
    /// simply not constant.
    fn non_constant_property_read(&self, expression: ExprId) -> Option<NonConstantArgument> {
        let lowering = self.expr_lowers.get(&expression)?;
        let declaration =
            constant_evaluation::ordinary_property_declaration(lowering).or_else(|| {
                // A Java field can contribute HAS_CONSTANT to a Kotlin property's metadata while
                // having no constant value usable as an annotation argument.
                let metadata_only_field = match lowering {
                    ExprLowering::TopLevelPropertyGet(access) => {
                        access.property.producer == crate::libraries::PropertyProducer::Field
                            && access.property.metadata_constant_read
                    }
                    ExprLowering::MemberPropertyRead {
                        producer: crate::libraries::PropertyProducer::Field,
                        metadata_constant_read: true,
                        ..
                    }
                    | ExprLowering::AssociatedPropertyRead {
                        metadata_constant_read: true,
                        ..
                    } => true,
                    _ => false,
                };
                metadata_only_field.then_some(None)
            })?;
        let ty = self.expr_types[expression.0 as usize];
        if ty.kotlin_class_internal() == Some(crate::types::wk::kclass()) {
            return Some(NonConstantArgument::NotKClassLiteral);
        }
        if self.expression_has_enum_type(expression) {
            return Some(NonConstantArgument::NotEnumConstant);
        }
        match self.source_property_flags(declaration) {
            Some(flags) if flags.has(crate::fir::DeclarationFlags::CONST) => None,
            flags if Self::is_literal_val_candidate(flags) => {
                Some(NonConstantArgument::NonConstVal)
            }
            _ => Some(NonConstantArgument::NotConst),
        }
    }

    /// Whether checking gave this expression an enum classifier. Source and dependency enums are
    /// normalized by the symbol provider before this query; no declaration spelling is inspected.
    fn expression_has_enum_type(&self, expression: ExprId) -> bool {
        self.expr_types[expression.0 as usize]
            .kotlin_class_internal()
            .and_then(|classifier| self.resolver().classifier(classifier))
            .is_some_and(|classifier| classifier.is_enum())
    }
}
