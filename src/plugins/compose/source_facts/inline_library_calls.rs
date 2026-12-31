//! Calls of inline library composables: which of a call's lambdas the callee inlines, and the facts
//! of a lambda whose body the call places in its caller.

use super::super::durable_keys::{package_hash, radix_string};
use super::*;

/// How a call passes one of its lambda arguments ([`BodyScope::lambda_placement`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LambdaPlacement {
    /// The call inlines the lambda's body into its caller.
    Placed,
    /// The lambda of a `crossinline` parameter, which the callee may move into code of its own.
    Crossinline,
    /// The lambda is a function value the callee receives.
    Value,
}

/// Of the value-parameter `supplied` ordinals of a call of an inline library composable, those that
/// declare a default. The callee's body stores that default into the parameter, so a lambda passed
/// for one is a function value instead of inlined: the one rule the Compose pass and the JVM
/// realization (through [`crate::ir::IrInlineDefaultMask::value_parameters`]) share.
pub(super) fn value_parameters(
    shape: &crate::plugins::DependencyCallableShape,
    supplied: impl IntoIterator<Item = u32>,
) -> Vec<u32> {
    if !shape.inline {
        return Vec::new();
    }
    supplied
        .into_iter()
        .filter(|&ordinal| shape.default_parameters.get(ordinal as usize) == Some(&true))
        .collect()
}

/// Whether `call` is a call of a dependency function with a result.
pub(super) fn has_result(ir: &IrFile, call: ExprId) -> bool {
    matches!(
        &ir.exprs[call as usize],
        IrExpr::Call { callee, .. }
            if matches!(&**callee, Callee::External { ret, .. } if !matches!(ret.kind(), TyKind::Unit))
    )
}

/// The `sourceInformationMarkerStart`/`End` pair kotlinc brackets an inline library composable
/// call with, in place of the markers of the callee's own body.
pub(in crate::plugins::compose) struct InlineCallMarker {
    /// The call's UTF-16 start and end offsets from the start of the declaration that contains it,
    /// which the marker's key hashes with the declaration's own key.
    pub(in crate::plugins::compose) offsets: (i32, i32),
    /// The marker's source information: `CC(<callee>):<file>#<callee package hash>`.
    pub(in crate::plugins::compose) information: String,
}

/// A file as source information names it: its name, then its package's hash unless the package is
/// the root.
pub(super) fn file_reference(file_name: &str, package: &str) -> String {
    match package_hash(package) {
        0 => file_name.to_string(),
        hash => format!("{file_name}#{}", radix_string(hash, 36)),
    }
}

/// The refusals of the calls with an inline library composable's markers that nothing expands: so
/// far only the runtime's `remember` with a calculation, in a function's own body.
pub(super) fn unexpanded_marker_refusals(
    ir: &IrFile,
    runtime: &ComposeRuntime,
    calls: &HashMap<ExprId, ComposableCall>,
    functions: &[RestartableFunction],
    lambdas: &[ComposableLambda],
) -> Vec<PluginRejection> {
    let lambda_sites = lambdas.iter().flat_map(|lambda| &lambda.calls);
    let function_sites = functions.iter().flat_map(|function| &function.calls);
    function_sites
        .map(|site| (site, true))
        .chain(lambda_sites.map(|site| (site, false)))
        .filter(|(site, in_function)| {
            site.marker.is_some()
                && !(*in_function
                    && matches!(
                        &ir.exprs[site.call as usize],
                        IrExpr::Call { callee, .. }
                            if matches!(&**callee, Callee::External { target, .. }
                                if *target == runtime.remember.target)
                    ))
        })
        .map(|(site, _)| PluginRejection {
            refusal: true,
            span: calls
                .get(&site.call)
                .and_then(|call| call.span)
                .unwrap_or(crate::diag::Span::new(0, 0)),
            message: unsupported("a call to a library composable function with a result"),
        })
        .collect()
}

impl BodyScope<'_> {
    /// The markers the caller brackets `callee` with, an inline library composable with a result.
    pub(super) fn inline_call_marker(
        &self,
        origin: CalleeOrigin,
        callee: &Callee,
        call_span: crate::diag::Span,
        span: crate::diag::Span,
    ) -> Option<InlineCallMarker> {
        let (CalleeOrigin::Library(target), Callee::External { ret, .. }) = (origin, callee) else {
            return None;
        };
        if matches!(ret.kind(), TyKind::Unit)
            || !self
                .source
                .checked
                .dependency_shape(target)
                .is_some_and(|shape| shape.inline)
        {
            return None;
        }
        let declaration = self.source.checked.dependency_callable(target)?;
        let offset = |at| self.positions.unit(at) as i32 - self.positions.unit(span.lo) as i32;
        Some(InlineCallMarker {
            offsets: (offset(call_span.lo), offset(call_span.hi)),
            // kotlinc names the caller's file by the callee's package hash.
            information: format!(
                "CC({}):{}",
                declaration.name,
                file_reference(
                    self.source.file_name,
                    &declaration.owner.render().replace('/', ".")
                )
            ),
        })
    }

    /// Whether `lambda`, an argument of `call`, is placed in its caller.
    pub(super) fn places_lambda(&self, ir: &IrFile, call: ExprId, lambda: ExprId) -> bool {
        self.lambda_placement(ir, call, lambda) == Some(LambdaPlacement::Placed)
    }

    /// How `call` passes `lambda`, one of its arguments: a call of an inline library composable
    /// places the lambda of an inline parameter ([`crate::types::is_inline_parameter`]) in its
    /// caller, and passes any other lambda as a function value. `None` when the declaration
    /// published neither the parameter's modifier nor its declared type, so the call is refused.
    pub(super) fn lambda_placement(
        &self,
        ir: &IrFile,
        call: ExprId,
        lambda: ExprId,
    ) -> Option<LambdaPlacement> {
        let IrExpr::Call { callee, args, .. } = &ir.exprs[call as usize] else {
            return Some(LambdaPlacement::Value);
        };
        let Callee::External {
            target,
            extension_receiver_parameter,
            ..
        } = &**callee
        else {
            return Some(LambdaPlacement::Value);
        };
        let shape = self.source.checked.dependency_shape(*target)?;
        if !shape.inline || !matches!(ir.exprs[lambda as usize], IrExpr::Lambda { .. }) {
            return Some(LambdaPlacement::Value);
        }
        let (parameter, _) =
            supplied_arguments(callee, args).find(|&(_, argument)| argument == lambda)?;
        // The declaration's modifiers skip the extension receiver; its declared types do not.
        let value_parameter = match *extension_receiver_parameter {
            Some(receiver) if receiver == parameter => return Some(LambdaPlacement::Value),
            Some(receiver) if receiver < parameter => parameter - 1,
            _ => parameter,
        };
        let modifier = *shape.inline_modifiers.get(value_parameter as usize)?;
        let declared = *shape
            .declared_parameters
            .as_ref()?
            .get(parameter as usize)?;
        Some(if !crate::types::is_inline_parameter(modifier, declared) {
            LambdaPlacement::Value
        } else if modifier == crate::types::InlineParameterModifier::Crossinline {
            LambdaPlacement::Crossinline
        } else {
            LambdaPlacement::Placed
        })
    }

    /// Whether `lambda`, an argument of the call of an inline library composable, goes to a
    /// parameter whose default the callee's body stores into it, so that kotlinc passes the lambda
    /// as a function value the body invokes, built where it is written and not memoized
    /// ([`value_parameters`]).
    pub(super) fn stores_default_into(&self, ir: &IrFile, call: ExprId, lambda: ExprId) -> bool {
        let IrExpr::Call { callee, args, .. } = &ir.exprs[call as usize] else {
            return false;
        };
        let Callee::External {
            target,
            extension_receiver_parameter,
            ..
        } = &**callee
        else {
            return false;
        };
        let Some(shape) = self.source.checked.dependency_shape(*target) else {
            return false;
        };
        let Some((parameter, _)) =
            supplied_arguments(callee, args).find(|&(_, argument)| argument == lambda)
        else {
            return false;
        };
        let value_parameter = match *extension_receiver_parameter {
            Some(receiver) if receiver < parameter => parameter - 1,
            _ => parameter,
        };
        value_parameters(&shape, [value_parameter]).contains(&value_parameter)
    }

    /// Find lambdas passed in inline positions throughout the body. An ordinary library
    /// call may itself supply an argument of a composable call. A lambda body belongs to a
    /// separate function, so only its captures are evaluated in this scope.
    pub(super) fn inlined_lambdas(
        &self,
        ir: &IrFile,
        body: ExprId,
        passed: &[LambdaArgument],
    ) -> crate::fx_hash::HashSet<ExprId> {
        let mut lambdas = crate::fx_hash::HashSet::default();
        let mut pending = vec![body];
        while let Some(call) = pending.pop() {
            if let IrExpr::Lambda { captures, .. } = &ir.exprs[call as usize] {
                pending.extend(captures.iter().copied());
                continue;
            }
            crate::ir::for_each_child(&ir.exprs, call, &mut |child| pending.push(child));
            let IrExpr::Call { args, .. } = &ir.exprs[call as usize] else {
                continue;
            };
            for &argument in args {
                if !matches!(ir.exprs[argument as usize], IrExpr::Lambda { .. })
                    || passed.iter().any(|passed| passed.lambda == argument)
                {
                    continue;
                }
                match self.lambda_placement(ir, call, argument) {
                    Some(LambdaPlacement::Placed) => {
                        lambdas.insert(argument);
                    }
                    Some(LambdaPlacement::Crossinline) if has_result(ir, call) => {
                        lambdas.insert(argument);
                    }
                    _ => {}
                }
            }
        }
        lambdas
    }

    /// The facts of the composable lambda `argument` an inline library composable places in its
    /// caller: its body is the template the call splices, and the composable calls in it, which
    /// also pass on the caller's own parameters through the values the lambda captures.
    pub(super) fn placed_lambda(
        &self,
        ir: &IrFile,
        argument: &LambdaArgument,
        identity: LambdaIdentity<'_>,
        direct_calls: &mut crate::fx_hash::HashSet<ExprId>,
        rejections: &mut Vec<PluginRejection>,
    ) -> Option<ComposableLambda> {
        let LambdaIdentity {
            key,
            memoization,
            caller_parameters,
            ..
        } = identity;
        let LambdaSite::Argument(call) = argument.site else {
            unreachable!("an inline library composable places the lambda it is passed");
        };
        let IrExpr::Lambda {
            captures,
            inline_body: Some(template),
            ..
        } = &ir.exprs[argument.lambda as usize]
        else {
            rejections.push(PluginRejection {
                span: self
                    .source
                    .expression_span(ir, argument.lambda)
                    .unwrap_or(crate::diag::Span::new(0, 0)),
                message: unsupported("an inline library composable's lambda without a template"),
                refusal: true,
            });
            return None;
        };
        let span = self
            .source
            .expression_span(ir, argument.lambda)
            .unwrap_or(crate::diag::Span::new(0, 0));
        // The standalone function the lambda was also lowered to holds the same calls; nothing
        // emits it.
        let mut pending = vec![*template];
        pending.extend(ir.functions[argument.implementation as usize].body);
        while let Some(expression) = pending.pop() {
            if self.calls.contains_key(&expression) {
                direct_calls.insert(expression);
            }
            crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        }
        let mut reject = |what: &str| {
            rejections.push(PluginRejection {
                span,
                message: unsupported(what),
                refusal: true,
            });
        };
        let IrExpr::Block { stmts, .. } = &ir.exprs[*template as usize] else {
            reject("a composable lambda whose body is not a block");
            return None;
        };
        let direct = stmts
            .iter()
            .copied()
            .filter(|statement| self.calls.contains_key(statement))
            .collect::<Vec<_>>();
        if let Some(what) =
            unsupported_body_expression(ir, *template, (&[], &[], &Default::default()))
        {
            reject(what);
            return None;
        }
        if stmts
            .first()
            .and_then(|&statement| self.source.expression_span(ir, statement))
            .is_none()
        {
            reject("an empty composable lambda");
            return None;
        }
        // The values the lambda takes of its own, its receiver first, follow its captures.
        let parameters = match lambda_parameters(
            ir,
            self.runtime,
            argument.implementation,
            *template,
            captures.len() as u32,
        ) {
            Ok(parameters) => parameters,
            Err(what) => {
                reject(what);
                return None;
            }
        };
        // A captured parameter of the caller is that parameter in the lambda's calls.
        let parameter_of_capture = |capture: u32| match captures
            .get(capture as usize)
            .map(|&value| &ir.exprs[value as usize])
        {
            Some(IrExpr::GetValue(parameter)) if *parameter < caller_parameters => Some(*parameter),
            _ => None,
        };
        let mut calls = Vec::with_capacity(direct.len());
        let mut locations = Vec::with_capacity(direct.len());
        for &call in &direct {
            if let Some((mut site, location)) = self.direct_call_site(
                ir,
                call,
                CallValues::Parameters(
                    ir.functions[argument.implementation as usize].params.len() as u32
                ),
                span,
                rejections,
            ) {
                for argument in &mut site.arguments {
                    if let ArgumentState::Forwarded(capture) = *argument {
                        *argument = parameter_of_capture(capture)
                            .map_or(ArgumentState::Uncertain, ArgumentState::Forwarded);
                    }
                }
                calls.push(site);
                locations.push(location);
            }
        }
        // The markers around the body are keyed by where its statements lie in the lambda.
        let statement_spans = stmts
            .iter()
            .filter_map(|&statement| self.source.expression_span(ir, statement))
            .collect::<Vec<_>>();
        // The first statement has a span: an empty lambda was refused above.
        let (first, last) = (
            statement_spans[0],
            statement_spans[statement_spans.len() - 1],
        );
        let from_lambda =
            |at: u32| self.positions.unit(at) as i32 - self.positions.unit(span.lo) as i32;
        let lambda_key = key;
        let key = super::super::durable_keys::placed_lambda_marker_key(
            key,
            from_lambda(first.lo),
            from_lambda(last.hi),
        );
        Some(ComposableLambda {
            lambda: argument.lambda,
            site: argument.site,
            memoization,
            captures: captures.len() as u32,
            parameters,
            implementation: argument.implementation,
            key,
            offsets: (0, 0),
            source_information: self
                .options
                .source_information
                .then(|| format!("C{}:{}", locations.join(","), self.file_reference)),
            trace: None,
            key_meta: self.options.function_key_meta,
            opening_line: 0,
            calls,
            inline_template: Some(*template),
            emitted: self
                .stores_default_into(ir, call, argument.lambda)
                .then(|| EmittedLambda {
                    key: lambda_key,
                    offsets: (
                        self.positions.unit(span.lo) as i32,
                        self.positions.unit(span.hi) as i32,
                    ),
                }),
        })
    }

    /// What a call to the library composable `target` does that the pass does not cover yet.
    pub(super) fn unsupported_library_call(
        &self,
        ir: &IrFile,
        call: ExprId,
        target: crate::ir::ExternalCallableId,
    ) -> Option<&'static str> {
        let IrExpr::Call {
            callee,
            args,
            dispatch_receiver,
            ..
        } = &ir.exprs[call as usize]
        else {
            unreachable!("a composable call is a call");
        };
        let Callee::External {
            params,
            extension_receiver_parameter,
            ..
        } = &**callee
        else {
            unreachable!("a library composable call selects a dependency declaration");
        };
        let Some(shape) = self.source.checked.dependency_shape(target) else {
            return Some(
                "a call to a library composable function the compilation does not declare",
            );
        };
        if shape.context_parameters
            || extension_receiver_parameter.is_some()
            || (shape.extension && dispatch_receiver.is_none())
        {
            Some("a call to a library composable function with a receiver")
        } else if !(shape.inline && has_result(ir, call))
            && (0..params.len()).any(|index| {
                matches!(params[index].kind(), TyKind::Fun(_))
                    && !composable_lambda_parameter(
                        ir,
                        self.source,
                        callee,
                        index as u32,
                        self.composable,
                    )
            })
        {
            Some(
                "a call to a library composable function with a function-typed parameter that is \
                 not a composable function type",
            )
        } else if supplied_arguments(callee, args).any(|(parameter, argument)| {
            // A placed lambda takes a receiver after its captures; value parameters of its own
            // are not placed yet.
            self.places_lambda(ir, call, argument)
                && params.get(parameter as usize).is_some_and(|ty| {
                    matches!(ty.kind(), TyKind::Fun(signature)
                        if signature.context_count > 0
                            || signature.params.len() > usize::from(signature.has_receiver))
                })
        }) {
            Some(
                "a call to an inline library composable function with a composable lambda that \
                 takes parameters",
            )
        } else if let Some(placement) = shape
            .inline
            .then(|| {
                supplied_arguments(callee, args)
                    .filter(|&(_, argument)| {
                        matches!(ir.exprs[argument as usize], IrExpr::Lambda { .. })
                    })
                    .map(|(_, argument)| self.lambda_placement(ir, call, argument))
                    .find(|placement| {
                        // A call with a result is expanded by its own rule, or refused later,
                        // so a `crossinline` lambda is no reason to refuse it here.
                        *placement != Some(LambdaPlacement::Placed)
                            && !(has_result(ir, call)
                                && *placement == Some(LambdaPlacement::Crossinline))
                    })
            })
            .flatten()
        {
            Some(match placement {
                None => {
                    "a call to an inline library composable function that publishes no inline \
                     facts for a lambda's parameter"
                }
                Some(LambdaPlacement::Crossinline) => {
                    "a call to an inline library composable function with a lambda passed to a \
                     `crossinline` parameter"
                }
                _ => {
                    "a call to an inline library composable function with a lambda passed to a \
                     parameter it does not inline"
                }
            })
        } else if !takes_composer_frame(&shape.synthetic_parameters, params.len(), shape.defaults) {
            Some(
                "a call to a library composable function whose entry does not take the composer, \
                 `$changed` and `$default` parameters",
            )
        } else {
            None
        }
    }
}
