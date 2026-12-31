//! The `Checker`'s side of the expression checkers: it builds the subject of a finalized
//! expression from resolved facts and runs the registry's expression checks on it.

use super::checkers::{
    self, ExpressionKind, ExpressionSubject, LambdaSubject, Reporter, SourceSpans,
};
use super::{Checker, CheckerScope, Expr, ExprId, ExprLowering, Span, Ty};
use crate::synthetics::SyntheticKind;
use crate::types::wk;

/// Which compiler vararg array operation an array literal or `arrayOf` call checks against.
#[derive(Clone, Copy)]
pub(super) enum ArrayVarargKind {
    Reference,
    Primitive(Ty),
}

impl ArrayVarargKind {
    pub(super) fn from_expected(expected: Ty, element: Ty) -> Self {
        if expected.is_reference_array() {
            Self::Reference
        } else {
            Self::Primitive(element)
        }
    }

    pub(super) fn synthetic(self) -> SyntheticKind {
        match self {
            Self::Reference => SyntheticKind::ReferenceVararg,
            Self::Primitive(elem) => SyntheticKind::PrimitiveVararg(elem),
        }
    }
}

impl Checker<'_> {
    /// Type a `[…]` literal while the `CollectionLiterals` feature is off: outside annotations it
    /// is checked as an array literal against any array expectation (or inferred from its elements,
    /// defaulting empty literals to `Array<Any?>`), while the expression checker reports the
    /// unsupported literal diagnostics.
    pub(super) fn check_disabled_collection_literal(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        span: Span,
        expected: Option<Ty>,
    ) -> Ty {
        let (kind, element) =
            match expected.and_then(|expected| Some((expected, expected.array_elem()?))) {
                Some((expected, element)) => (
                    ArrayVarargKind::from_expected(expected, element),
                    Some(element),
                ),
                // A literal with no element has nothing to infer its array's element from.
                None => (
                    ArrayVarargKind::Reference,
                    args.is_empty()
                        .then(|| Ty::nullable(Ty::obj_name(wk::any()))),
                ),
            };
        self.check_array_literal(scope, call, kind, args, span, element)
    }

    /// Check an array literal `[…]` as its selected compiler array vararg operation and record its
    /// synthetic lowering.
    pub(super) fn check_array_literal(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        kind: ArrayVarargKind,
        args: &[ExprId],
        span: Span,
        element_hint: Option<Ty>,
    ) -> Ty {
        let result = self.check_vararg_array_builtin(scope, call, kind, args, span, element_hint);
        self.expr_lowers
            .insert(call, ExprLowering::CompilerSynthetic(kind.synthetic()));
        result
    }

    /// Check a compiler-built vararg array (`arrayOf`, `[…]`, annotation array literal). Always
    /// returns the resolved array `Ty`, reporting a diagnostic before returning `Ty::Error` when an
    /// untyped empty reference array cannot infer its element type.
    pub(super) fn check_vararg_array_builtin(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        kind: ArrayVarargKind,
        args: &[ExprId],
        span: Span,
        element_hint: Option<Ty>,
    ) -> Ty {
        let argument_names = self.file.call_arg_names.get(&call.0);
        let whole_array_arguments = args
            .iter()
            .enumerate()
            .map(|(index, &argument)| {
                self.file.is_spread_arg(argument)
                    || argument_names
                        .and_then(|names| names.get(index))
                        .is_some_and(Option::is_some)
            })
            .collect::<Vec<_>>();
        for (&argument, &whole_array) in args.iter().zip(&whole_array_arguments) {
            if whole_array && !self.file.is_spread_arg(argument) {
                self.resolved_whole_array_vararg_args.insert(argument);
            }
        }
        // `Array<out Bound>` / `Array<in Bound>` constrains the produced array (and bounds a spread
        // array) but does not select its invariant element type. Infer that type from the arguments,
        // then let the enclosing assignability check validate `Array<T>` against the projection.
        let raw_hint = element_hint;
        let element_hint = raw_hint.filter(|element| element.projection_inner().is_none());
        match kind {
            ArrayVarargKind::Primitive(elem) => {
                for (&argument, &whole_array) in args.iter().zip(&whole_array_arguments) {
                    let expected = if whole_array { Ty::array(elem) } else { elem };
                    let actual = self.expr_expected(scope, argument, expected);
                    self.expect_assignable(expected, actual, self.span(argument), "array element");
                }
                Ty::array(elem)
            }
            ArrayVarargKind::Reference => {
                // An explicit type argument (`arrayOf<Byte>(1)`) or contextual `Array<T>` expectation
                // fixes the element type; otherwise infer it as the common type of the arguments.
                let mut elem: Option<Ty> = element_hint;
                let arg_tys = args
                    .iter()
                    .zip(&whole_array_arguments)
                    .map(|(&argument, &whole_array)| {
                        if !whole_array {
                            return match element_hint {
                                Some(expected) => self.expr_expected(scope, argument, expected),
                                None => self.expr(scope, argument),
                            };
                        }
                        self.reference_array_spread_element(scope, argument, raw_hint)
                    })
                    .collect::<Vec<_>>();
                self.commit_checked_single_vararg_arguments(
                    scope,
                    call,
                    args,
                    &arg_tys,
                    &whole_array_arguments,
                );
                if element_hint.is_none() {
                    for &t in &arg_tys {
                        elem = Some(match elem {
                            Some(prev) => self.join(prev, t, span),
                            None => t,
                        });
                    }
                }
                if let Some(e) = elem {
                    for (&argument, &actual) in args.iter().zip(&arg_tys) {
                        self.expect_assignable(e, actual, self.span(argument), "array element");
                    }
                }
                match elem {
                    // `arrayOf` always produces the semantic reference-array type `Array<T>`.
                    // Whether `T` needs a wrapper, value-class carrier, or another physical
                    // representation is exclusively a backend decision and cannot make a source
                    // element inapplicable.
                    Some(e) => Ty::obj_args_name(wk::array(), &[e]),
                    None => {
                        self.diags.error(
                            span,
                            "krusty: empty arrayOf() needs an explicit type (unsupported)"
                                .to_string(),
                        );
                        Ty::Error
                    }
                }
            }
        }
    }

    /// Run the registry's expression checks on `expression`, once it is finalized.
    pub(super) fn check_expression_rules(&mut self, expression: ExprId) {
        if self.discover_anonymous_captures {
            return;
        }
        let Some(kind) = self.expression_kind(expression) else {
            return;
        };
        let subject = ExpressionSubject {
            spans: SourceSpans::at(self.span(expression)),
            kind,
        };
        let mut reporter = Reporter::new(
            self.diags,
            self.file.language.reference,
            &self.active_lexical_policies,
        );
        checkers::check_expression(self.compilation_target, &subject, &mut reporter);
    }

    /// Run the registry's lambda checks on `lambda`, a finalized lambda literal of type `ty`.
    pub(super) fn check_lambda_rules(&mut self, scope: &CheckerScope<'_>, lambda: ExprId, ty: Ty) {
        if self.discover_anonymous_captures
            || !matches!(self.file.expr(lambda), Expr::Lambda { .. })
        {
            return;
        }
        let Some(written) = self.file.expression_annotations.get(&lambda) else {
            return;
        };
        let annotations = written
            .iter()
            .filter_map(|use_site| {
                let annotation = &use_site.annotation;
                let identity = self.annotation_identity_in_scope(scope, annotation)?;
                Some((
                    identity,
                    Span::new(annotation.at, annotation.application_end),
                ))
            })
            .collect();
        let subject = LambdaSubject {
            spans: SourceSpans {
                default: self.span(lambda),
                modifiers: Vec::new(),
                annotations,
                name: None,
            },
            is_suspend: matches!(ty.kind(), crate::types::TyKind::Fun(sig) if sig.suspend),
        };
        let mut reporter = Reporter::new(
            self.diags,
            self.file.language.reference,
            &self.active_lexical_policies,
        );
        checkers::check_lambda(self.compilation_target, &subject, &mut reporter);
    }

    /// The facts of `expression` the registry has a check for, or `None` when it has none.
    fn expression_kind(&self, expression: ExprId) -> Option<ExpressionKind> {
        if self.file.collection_literal_calls.contains(&expression.0) {
            return Some(ExpressionKind::CollectionLiteral {
                feature_unsupported: self
                    .file
                    .language
                    .unsupported_collection_literals
                    .as_ref()
                    .map(|report| report.message.clone()),
            });
        }
        None
    }
}
