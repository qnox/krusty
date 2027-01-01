//! The suspension of a value selected for functional-interface conversion.
//!
//! The target method's `suspend` bit and the value's own callable view are different facts. A
//! non-suspend property reference or fun interface adapted to a suspend method is stored as that
//! value's `FunctionN`; the continuation stays on the interface method.

use crate::ast::{Expr, ExprId};
use crate::symbol_resolver::SamSignature;
use crate::types::{Ty, TyKind, TypeName};

use super::*;

/// Whether `checked` and `expected` give a lambda the same inputs. The result may still be open.
fn same_lambda_inputs(checked: Ty, expected: Ty) -> bool {
    let TyKind::Fun(checked) = checked.non_null().kind() else {
        return false;
    };
    let TyKind::Fun(expected) = expected.non_null().kind() else {
        return false;
    };
    checked.params.as_slice() == expected.params.as_slice()
        && checked.context_count == expected.context_count
        && checked.has_receiver == expected.has_receiver
        && checked.suspend == expected.suspend
}

/// Whether `checked` and `expected` give a lambda the same result.
fn same_lambda_result(checked: Ty, expected: Ty) -> bool {
    match (checked.non_null().kind(), expected.non_null().kind()) {
        (TyKind::Fun(checked), TyKind::Fun(expected)) => checked.ret == expected.ret,
        _ => true,
    }
}

/// The function type a shaped SAM check published for a lambda, when it is closed and has
/// the selected method's arity. An unshaped probe (`() -> Unit`, or a parameter that is
/// still an error) is not that type.
fn publishable_sam_lambda(ty: Ty, sam: &SamSignature) -> bool {
    if ty.mentions_error() || ty.mentions_pending() || ty.mentions_type_variable() {
        return false;
    }
    let TyKind::Fun(signature) = ty.non_null().kind() else {
        return false;
    };
    signature.params.len() == sam.params.len()
        && signature.context_count == sam.context_count
        && signature.has_receiver == sam.has_receiver
}

/// The functional interface a call constructs, as the call spells it.
pub(super) struct ConstructedSam {
    pub internal: TypeName,
    /// The expansion of the `typealias` the call spells, when it spells one.
    pub alias: Option<Ty>,
}

impl Checker<'_> {
    /// Check the language-defined single-argument construction of a selected classifier. `Ok(None)`
    /// means the classifier is not a SAM or the operand is inapplicable. `Err(())` means a provider
    /// claimed a SAM classifier but failed to publish a complete semantic contract; callers must
    /// fail closed instead of retrying an ordinary construction path.
    pub(super) fn check_selected_sam_constructor(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        constructed: ConstructedSam,
        arguments: &[ExprId],
        label: Option<&str>,
        expected: Option<Ty>,
    ) -> Result<Option<Ty>, ()> {
        let ConstructedSam { internal, alias } = constructed;
        let [argument] = arguments else {
            return Ok(None);
        };
        // An alias call's arguments and expected type are already applied to its expansion.
        let alias = alias.map(|application| {
            let formals = self
                .contextual_constructor_signatures
                .get(&call)
                .map(|signature| signature.formals.as_slice())
                .unwrap_or_default();
            let reference = &self.file.language.reference;
            sam_constructors::SamAliasApplication::new(application, formals, reference)
        });
        let contextual = expected
            .filter(|_| alias.is_none())
            .map(Ty::non_null)
            .filter(|target| target.obj_internal() == Some(internal))
            .map(|target| sam_constructors::expected_sam_application(&self.fed_source(), target));
        let contextual_target = contextual.as_ref().map(|expected| expected.application);
        let explicit_arguments = match &alias {
            None => self.resolved_explicit_type_args(scope, call),
            Some(alias) if alias.open.is_empty() => alias.application.type_args().to_vec(),
            Some(_) => Vec::new(),
        };
        let alias = alias.filter(|alias| !alias.open.is_empty());
        let explicit_target = (!explicit_arguments.is_empty())
            .then(|| Ty::obj_args_name(internal, &explicit_arguments));
        let fixed_target = explicit_target
            .or(contextual_target)
            .or_else(|| alias.as_ref().map(|alias| alias.application));
        let target = fixed_target.unwrap_or_else(|| Ty::obj_name(internal));
        let Some(signature) = self.semantic_sam_signature(target) else {
            if self
                .fed_source()
                .classifier(internal)
                .is_some_and(|classifier| classifier.sam_eligible)
            {
                self.diags.internal_error(
                    self.span(call),
                    "functional interface has no complete single-abstract-method contract"
                        .to_string(),
                );
                return Err(());
            }
            return Ok(None);
        };
        let contextual_java_result = explicit_target.is_none()
            && contextual_target.is_some()
            && signature.java_result_variable_enhanced;
        let signature = signature.for_constructor_application(explicit_target.is_some());
        let expected_callable = Ty::fun_with_shape(
            signature.params.clone(),
            signature.ret,
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
        );
        // The operand was checked under this call's variables; the constructor's selection
        // publishes over the interface's own formals.
        let site = self.call_site(call);
        let operand_view = crate::types::ty_declared_at_call(
            self.sam_source_nominal(scope, *argument, self.expr_types[argument.0 as usize]),
            site,
        );
        let postpone_lambda_body = expected.is_none()
            && signature
                .params
                .iter()
                .any(|&input| !Self::type_is_lexically_fixed(scope, input))
            && self.postponed_argument_depth != 0
            && matches!(self.file.expr(*argument), Expr::Lambda { .. })
            && matches!(expected_callable.kind(), TyKind::Fun(shape) if self.contextual_lambda_accepts_function_shape(*argument, shape));
        crate::trace_compiler!(
            "lambda_apply",
            "SAM constructor call={call:?} expected={expected:?} postponed_depth={} postpone_body={postpone_lambda_body}",
            self.postponed_argument_depth,
        );
        // A constructor lambda is typed once before this call is known to be a SAM. That
        // unshaped type is `() -> Unit` for `{ }` and still carries an uninferred parameter
        // for `{ value -> }`. The check against the selected method replaces it, including
        // the diagnostics the unshaped body committed (`it` has no binding yet).
        let (actual, shaped_recheck) = if postpone_lambda_body {
            (self.set(*argument, expected_callable), None)
        } else {
            let checked = self.expr_types[argument.0 as usize];
            let recheck_result = contextual_java_result
                || (explicit_target.is_some()
                    && signature.java_result_variable_enhanced
                    && self.postponed_diagnostics.was_captured(*argument));
            match self
                .expression_function_type(scope, *argument, checked)
                .filter(|function| !recheck_result && *function == expected_callable)
            {
                Some(function) => (function, None),
                None => {
                    let mark = self.diags.diags.len();
                    (
                        self.check_sam_constructor_operand(
                            scope,
                            *argument,
                            expected_callable,
                            label,
                            contextual_java_result,
                        ),
                        Some(mark),
                    )
                }
            }
        };
        let mut actual = crate::types::ty_declared_at_call(actual, site);
        let fixed_application = explicit_target.is_some() || contextual_target.is_some();
        let open_application = explicit_target.is_none()
            && contextual
                .as_ref()
                .is_some_and(sam_constructors::ExpectedSamApplication::has_open_slots);
        let fixed = match (explicit_target, alias) {
            (Some(result), _) => Some(sam_constructors::FixedSamTarget::Explicit(result)),
            (None, Some(alias)) => Some(sam_constructors::FixedSamTarget::Alias(alias)),
            (None, None) => contextual.map(|mut expected| {
                expected.rechecked_lambda =
                    matches!(self.file.expr(*argument), Expr::Lambda { .. })
                        && !postpone_lambda_body;
                expected.into_target()
            }),
        };
        let selection = match fixed {
            None if postpone_lambda_body => {
                sam_constructors::postponed_application(&self.fed_source(), &signature)
            }
            fixed => select_sam_constructor(&self.fed_source(), signature.clone(), fixed, actual),
        };
        let Some(selected) = selection else {
            // A written type argument is the constructed type even when the operand does not fit.
            // Falling through would rebuild it as an ordinary constructor and report that instead.
            let type_arguments_match = explicit_arguments.is_empty()
                || self
                    .fed_source()
                    .classifier(internal)
                    .is_some_and(|classifier| {
                        classifier.type_params.len() == explicit_arguments.len()
                    });
            if type_arguments_match
                && fixed_application
                && self.report_rejected_sam_application(*argument, &signature, target, actual)
            {
                return Ok(Some(self.set(call, target)));
            }
            return Ok(None);
        };
        let specialized_callable = Ty::fun_with_shape(
            selected.signature.params.clone(),
            selected.signature.ret,
            selected.signature.context_count,
            selected.signature.has_receiver,
            selected.signature.suspend,
        );
        // The lambda is the method body. A probe taken before this constructor selected the
        // applied method does not own the parameter types: the body is checked and lowered
        // against the selected method, on every backend.
        let lambda = matches!(self.file.expr(*argument), Expr::Lambda { .. });
        // A postponed lambda has not been checked. Inference then completes unbound formals
        // to their upper bounds, which is not the method the enclosing call will select.
        // Checking the body against that completion reports members of the bound (`Any?`)
        // and the diagnostic survives the later check against the selected application.
        // An application the operand completed may fix a result the lambda was checked without
        // (`{ _, _ -> null }` decided `String?`); the body is checked again against it.
        let completed_result =
            open_application && !same_lambda_result(actual, specialized_callable);
        if lambda
            && !postpone_lambda_body
            && (!same_lambda_inputs(actual, specialized_callable) || completed_result)
        {
            actual = crate::types::ty_declared_at_call(
                self.check_sam_constructor_operand(
                    scope,
                    *argument,
                    specialized_callable,
                    label,
                    contextual_java_result,
                ),
                site,
            );
        }
        let Some(source_suspend) =
            self.sam_source_suspend(scope, *argument, operand_view, &selected.signature)
        else {
            self.diags.internal_error(
                self.span(*argument),
                "functional-interface conversion has no selected callable source view".to_string(),
            );
            return Err(());
        };
        if let Some(mark) = shaped_recheck {
            self.drop_superseded_unshaped_lambda_diagnostics(*argument, mark);
        }
        let published = if source_suspend || operand_view == Ty::Error {
            specialized_callable
        } else if publishable_sam_lambda(actual, &selected.signature)
            && matches!(self.file.expr(*argument), Expr::Lambda { .. })
        {
            actual
        } else {
            operand_view
        };
        self.set(*argument, published);
        let operand = self
            .sam_operand_conversion(scope, *argument, published, &selected.signature)
            .map(|conversion| (*argument, conversion));
        self.expr_lowers.insert(
            call,
            ExprLowering::SamConstructor {
                operand,
                result: selected.result,
                sam: Box::new(selected.signature),
                source_suspend,
            },
        );
        Ok(Some(self.set(call, selected.result)))
    }

    fn check_sam_constructor_operand(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Ty,
        label: Option<&str>,
        contextual_java_result: bool,
    ) -> Ty {
        let previous = std::mem::replace(
            &mut self.lambda_returns.contextual_java_sam_constructor,
            contextual_java_result.then_some(argument),
        );
        let has_receiver = matches!(expected.kind(), TyKind::Fun(shape) if shape.has_receiver);
        let checked = self.check_argument_expected(scope, argument, expected, has_receiver, label);
        self.lambda_returns.contextual_java_sam_constructor = previous;
        checked
    }

    /// Drop diagnostics the unshaped constructor lambda committed inside its own span.
    /// The shaped recheck is the analysis that stands; diagnostics it reports are newer
    /// than `mark` and stay. The sink is shared by every file and spans are per-file byte
    /// offsets, so an error in another file is kept even when those offsets overlap.
    fn drop_superseded_unshaped_lambda_diagnostics(&mut self, lambda: ExprId, mark: usize) {
        if !matches!(self.file.expr(lambda), Expr::Lambda { .. }) {
            return;
        }
        let span = self.span(lambda);
        let file = self.file_index;
        let mark = mark.min(self.diags.diags.len());
        let fresh = self.diags.diags.split_off(mark);
        self.diags.diags.retain(|diagnostic| {
            diagnostic.file != file || diagnostic.span.lo < span.lo || diagnostic.span.hi > span.hi
        });
        self.diags.diags.extend(fresh);
    }

    /// A contextually checked local may carry the target function shape in the expression cache.
    /// Recover its declaration through the already-resolved flow identity, never its spelling.
    fn sam_source_nominal(&self, scope: &CheckerScope<'_>, argument: ExprId, nominal: Ty) -> Ty {
        self.expr_access_path(argument)
            .filter(|path| path.segments.is_empty())
            .and_then(|path| match path.root {
                scope::PathRoot::Value(identity) => Some(identity),
                _ => None,
            })
            .and_then(|identity| self.visible_flow_value(scope, identity))
            .map(|(_, local)| local.declared_ty)
            .filter(|declared| {
                matches!(nominal.non_null().kind(), TyKind::Fun(_) | TyKind::Error)
                    && !declared.non_null().is_fun()
            })
            .unwrap_or(nominal)
    }

    /// Suspension of the value adapted to `sam`, as distinct from the target method's suspension.
    ///
    /// A callable reference keeps its original function type after an expected suspend shape
    /// replaces the nominal type. A property reference or fun interface is not a `Ty::Fun`; its
    /// callable view is that classifier's function supertype or its own abstract method. Absence of
    /// an exact source view is invalid: the target method's suspension is not the source value's
    /// identity and must not be substituted for it.
    pub(super) fn sam_source_suspend(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        nominal: Ty,
        sam: &crate::symbol_resolver::SamSignature,
    ) -> Option<bool> {
        // Contextual checking may replace a local value's nominal type with the target function
        // shape. Recover its declaration only through the already-resolved value identity; never
        // perform a second spelling lookup after selection.
        let nominal = self.sam_source_nominal(scope, argument, nominal);
        if let Some(TyKind::Fun(signature)) = self
            .callable_reference_types
            .get(&argument)
            .copied()
            .map(Ty::non_null)
            .map(Ty::kind)
        {
            if signature.params.len() == sam.params.len() && (!signature.suspend || sam.suspend) {
                return Some(signature.suspend);
            }
        }
        // A lambda has no callable source view before its selected expectation checks the body.
        // Read the exact function shape that check published for this expression; unlike a named
        // value, there is no earlier declaration shape for contextual checking to overwrite.
        if matches!(self.file.expr(argument), Expr::Lambda { .. }) {
            if let TyKind::Fun(signature) = self.expr_types[argument.0 as usize].non_null().kind() {
                if signature.params.len() == sam.params.len() && (!signature.suspend || sam.suspend)
                {
                    return Some(signature.suspend);
                }
            }
        }
        if let Some(function) = self.expression_function_type_for_sam(
            scope,
            argument,
            nominal.non_null(),
            sam.params.len(),
            sam.suspend,
        ) {
            return Some(matches!(function.kind(), TyKind::Fun(signature) if signature.suspend));
        }
        self.semantic_sam_signature(nominal.non_null())
            .map(|source| source.suspend)
    }

    /// Whether `actual` is already the exact applied fun interface `expected`.
    ///
    /// Assignability is the comparison, so a different instantiation, variance, or projection is
    /// not this interface and may still convert. A function supertype on the same value is not a
    /// reason to build a fresh adapter. Lambdas and callable references stay conversions: their
    /// checked type may already be the interface.
    pub(super) fn sam_argument_already_implements(
        &self,
        argument: ExprId,
        actual: Ty,
        expected: Ty,
    ) -> bool {
        if matches!(
            self.file.expr(argument),
            Expr::Lambda { .. } | Expr::CallableRef { .. }
        ) {
            return false;
        }
        if matches!(
            actual.kind(),
            TyKind::Error | TyKind::Pending | TyKind::Fun(_)
        ) || actual.mentions_pending()
            || !matches!(expected.non_null().kind(), TyKind::Obj(_, _))
        {
            return false;
        }
        self.receiver_is_assignable(actual, expected)
    }

    /// Whether generic inference should read `actual` rather than its function supertype.
    ///
    /// A solved parameter uses the applied interface, so `Worker<TokenA>` does not instantiate
    /// `Worker<TokenB>`. An unsolved `Worker<T>` has no application to compare yet; any
    /// instantiation of that classifier is the value's own constraint.
    pub(super) fn sam_argument_supplies_interface(
        &self,
        argument: ExprId,
        actual: Ty,
        parameter: Ty,
    ) -> bool {
        if parameter.mentions_ty_param() {
            let Some(classifier) = self
                .semantic_sam_signature(parameter)
                .map(|signature| signature.internal)
            else {
                return false;
            };
            return self.sam_argument_instantiates_classifier(argument, actual, classifier);
        }
        self.sam_argument_already_implements(argument, actual, parameter)
    }

    fn sam_argument_instantiates_classifier(
        &self,
        argument: ExprId,
        actual: Ty,
        classifier: TypeName,
    ) -> bool {
        if matches!(
            self.file.expr(argument),
            Expr::Lambda { .. } | Expr::CallableRef { .. }
        ) {
            return false;
        }
        let actual = actual.non_null();
        if matches!(
            actual.kind(),
            TyKind::Error | TyKind::Pending | TyKind::Fun(_)
        ) || actual.mentions_pending()
        {
            return false;
        }
        let mut pending = vec![actual];
        let mut seen = Vec::new();
        while let Some(ty) = pending.pop() {
            let ty = ty.non_null();
            if seen.contains(&ty) {
                continue;
            }
            seen.push(ty);
            if let TyKind::Obj(name, _) = ty.kind() {
                if name == classifier {
                    return true;
                }
            }
            pending.extend(crate::assignable::TypeOracle::direct_supertypes(self, ty));
        }
        false
    }

    pub(super) fn sam_conversion_record(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        nominal: Ty,
        sam: crate::symbol_resolver::SamSignature,
    ) -> Option<ResolvedSamConversion> {
        let Some(source_suspend) = self.sam_source_suspend(scope, argument, nominal, &sam) else {
            self.diags.internal_error(
                self.span(argument),
                "functional-interface conversion has no selected callable source view".to_string(),
            );
            return None;
        };
        let operand = self.sam_operand_conversion(scope, argument, nominal, &sam);
        Some(ResolvedSamConversion {
            operand,
            source_suspend,
            signature: sam,
        })
    }

    /// Record a SAM conversion after overload selection has already admitted the argument. Some
    /// provider call paths contextually type lambdas during candidate selection and therefore do not
    /// revisit [`Self::expect_call_arg`]; this commit hook preserves the same exact target handoff.
    pub(super) fn record_selected_sam_conversion(
        &mut self,
        scope: &CheckerScope<'_>,
        expected: Ty,
        argument: ExprId,
    ) {
        let Some(sam) = self.semantic_sam_signature(expected) else {
            return;
        };
        let convertible = matches!(self.file.expr(argument), Expr::Lambda { .. })
            || self.callable_reference_types.contains_key(&argument)
            || self.expr_types[argument.0 as usize].non_null().is_fun();
        if convertible {
            let nominal = self.expr_types[argument.0 as usize];
            if let Some(conversion) = self.sam_conversion_record(scope, argument, nominal, sam) {
                self.resolved_sam_conversions.insert(argument, conversion);
            }
        }
    }

    pub(super) fn record_selected_sam_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        args: &[ExprId],
        params: &[Ty],
    ) {
        for (&argument, &parameter) in args.iter().zip(params) {
            self.record_selected_sam_conversion(scope, parameter, argument);
        }
    }

    /// Expected type of each source argument, using the vararg element when the argument is one
    /// packed value. `Ty::Error` means the mapping is unavailable; that is not evidence the value
    /// already is the target.
    pub(super) fn sam_argument_expected_types(
        &self,
        call: ExprId,
        args: &[ExprId],
        argument_names: Option<&[Option<String>]>,
        params: &[Ty],
        call_sig: &CallSig,
    ) -> Vec<Ty> {
        let Some(parameters) = call_argument_parameter_indices(
            args.len(),
            params.len(),
            argument_names,
            self.file.call_has_trailing_lambda.contains(&call.0),
            call_sig,
        ) else {
            return vec![Ty::Error; args.len()];
        };
        args.iter()
            .enumerate()
            .zip(parameters)
            .map(|((source, &argument), parameter)| {
                let Some(declared) = params.get(parameter).copied() else {
                    return Ty::Error;
                };
                let named = argument_names
                    .and_then(|names| names.get(source))
                    .is_some_and(Option::is_some);
                if call_sig.vararg_index == Some(parameter)
                    && !named
                    && !self.file.is_spread_arg(argument)
                {
                    declared.array_read_elem().unwrap_or(declared)
                } else {
                    declared
                }
            })
            .collect()
    }

    pub(super) fn record_selected_sam_signatures(
        &mut self,
        scope: &CheckerScope<'_>,
        args: &[ExprId],
        signatures: &[Option<crate::symbol_resolver::SamSignature>],
        expected_types: &[Ty],
    ) {
        for ((&argument, signature), &expected) in args.iter().zip(signatures).zip(expected_types) {
            if let Some(signature) = signature {
                let nominal = self.expr_types[argument.0 as usize];
                if self.sam_argument_already_implements(argument, nominal, expected) {
                    continue;
                }
                if let Some(conversion) =
                    self.sam_conversion_record(scope, argument, nominal, signature.clone())
                {
                    self.resolved_sam_conversions.insert(argument, conversion);
                }
            }
        }
    }

    /// Record each argument's SAM conversion at the parameter the call's argument mapping selected:
    /// a named argument, an argument after an omitted default, and a trailing lambda each convert
    /// to their own parameter's interface, never to the one at the same source position.
    pub(super) fn record_selected_sam_mapped_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        argument_names: Option<&[Option<String>]>,
        shape: &ContextualCallShape,
    ) {
        let expected_types = self.sam_argument_expected_types(
            call,
            args,
            argument_names,
            &shape.params,
            &shape.call_sig,
        );
        for (&argument, expected) in args.iter().zip(expected_types) {
            if expected != Ty::Error {
                self.record_selected_sam_conversion(scope, expected, argument);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::ast::Decl;
    use crate::diag::{DiagnosticKind, Severity, Span};
    use crate::libraries::{LibraryType, ResolvedSymbols, SemanticPlatform, TypeKind};
    use crate::symbol_source::{SymbolNamespace, SymbolSource};

    use super::*;

    fn parsed_probe() -> (Vec<crate::ast::File>, ExprId, crate::diag::DiagSink) {
        let source = "val probe = 1";
        let mut diagnostics = crate::diag::DiagSink::new();
        let tokens = crate::lexer::lex(source, &mut diagnostics);
        let file = crate::parser::parse(source, &tokens, &mut diagnostics);
        let Decl::Property(property) = file.decl(file.decls[0]) else {
            panic!("probe must parse as a property")
        };
        let expression = property.init.expect("probe initializer");
        (vec![file], expression, diagnostics)
    }

    /// One diagnostic as a comparable row.
    type DiagnosticRow<'a> = (
        u32,
        Span,
        Option<Span>,
        Severity,
        DiagnosticKind,
        &'a str,
        Option<crate::diag::DiagnosticIdentity>,
    );

    fn diagnostic_rows(diagnostics: &crate::diag::DiagSink) -> Vec<DiagnosticRow<'_>> {
        diagnostics
            .diags
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.file,
                    diagnostic.span,
                    diagnostic.editor_span,
                    diagnostic.severity,
                    diagnostic.kind,
                    diagnostic.msg.as_str(),
                    diagnostic.identity,
                )
            })
            .collect()
    }

    fn target_signature() -> crate::symbol_resolver::SamSignature {
        crate::symbol_resolver::SamSignature {
            internal: crate::types::type_name("fixture/Target"),
            method: "apply".into(),
            declaration: Some(crate::symbol_resolver::SamMethodDeclaration::FunctionTypeInvoke),
            rigid_inputs: Vec::new(),
            params: Vec::new(),
            contravariant_params: Vec::new(),
            ret: Ty::Unit,
            declared_params: Vec::new(),
            declared_ret: Ty::Unit,
            interface_params: Vec::new(),
            interface_ret: Ty::Unit,
            context_count: 0,
            has_receiver: false,
            suspend: false,
            requires_object_dispatch: false,
            intersection_argument: false,
            overridden_results: Vec::new(),
            dispatch_methods: Vec::new(),
            default_methods: Vec::new(),
            kotlin_interface: true,
            java_result_variable_enhanced: false,
            parameter_identities: Box::new([]),
            type_parameters: Vec::new(),
        }
    }

    #[test]
    fn missing_selected_source_view_reports_one_exact_diagnostic() {
        let (files, expression, mut diagnostics) = parsed_probe();
        let symbols = super::super::collect_signatures(&files, &mut diagnostics);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let mut probe_diagnostics = crate::diag::DiagSink::new();
        let mut checker = super::super::make_checker(
            &files[0],
            0,
            Some(&files),
            &symbols,
            &mut probe_diagnostics,
        );

        let record = checker.sam_conversion_record(
            &super::super::CheckerScope::root(),
            expression,
            Ty::obj("fixture/NotCallable"),
            target_signature(),
        );
        assert!(record.is_none());
        drop(checker);
        assert_eq!(
            diagnostic_rows(&probe_diagnostics),
            vec![(
                0,
                Span::new(12, 13),
                None,
                Severity::Error,
                DiagnosticKind::InternalInvariant,
                "functional-interface conversion has no selected callable source view",
                None,
            )]
        );
    }

    struct IncompleteSamPlatform {
        internal: TypeName,
        classifier: Arc<LibraryType>,
    }

    impl IncompleteSamPlatform {
        fn new() -> Self {
            let internal = crate::types::type_name("fixture/Broken");
            let mut classifier = LibraryType::declaration_header();
            classifier.kind = TypeKind::Interface;
            classifier.is_kotlin = true;
            classifier.sam_eligible = true;
            Self {
                internal,
                classifier: Arc::new(classifier),
            }
        }
    }

    impl SymbolSource for IncompleteSamPlatform {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            if namespace == SymbolNamespace::Package(crate::types::type_name("fixture"))
                && name == "Broken"
            {
                std::sync::Arc::new(ResolvedSymbols {
                    classifier_name: Some(self.internal),
                    classifier: Some(self.classifier.clone()),
                    ..ResolvedSymbols::default()
                })
            } else {
                std::sync::Arc::new(ResolvedSymbols::default())
            }
        }
    }

    impl SemanticPlatform for IncompleteSamPlatform {}

    #[test]
    fn selected_incomplete_provider_sam_fails_closed_with_one_exact_diagnostic() {
        let (files, expression, mut diagnostics) = parsed_probe();
        let platform = IncompleteSamPlatform::new();
        let internal = platform.internal;
        let symbols =
            super::super::collect_signatures_with_cp(&files, Box::new(platform), &mut diagnostics);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let mut probe_diagnostics = crate::diag::DiagSink::new();
        let mut checker = super::super::make_checker(
            &files[0],
            0,
            Some(&files),
            &symbols,
            &mut probe_diagnostics,
        );

        assert_eq!(
            checker.check_selected_sam_constructor(
                &super::super::CheckerScope::root(),
                expression,
                super::ConstructedSam {
                    internal,
                    alias: None,
                },
                &[expression],
                None,
                None,
            ),
            Err(()),
        );
        drop(checker);
        assert_eq!(
            diagnostic_rows(&probe_diagnostics),
            vec![(
                0,
                Span::new(12, 13),
                None,
                Severity::Error,
                DiagnosticKind::InternalInvariant,
                "functional interface has no complete single-abstract-method contract",
                None,
            )]
        );
    }
}
