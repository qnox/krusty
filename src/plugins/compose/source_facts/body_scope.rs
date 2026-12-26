//! The scope one function body is classified in: which lambdas its composable calls pass, how
//! each is keyed and memoized, and which of its uses the transform rejects.

use super::*;

/// What names a composable lambda: its group key, how it is memoized, and the source name of the
/// function that writes it.
pub(super) struct LambdaIdentity<'a> {
    pub(super) key: i32,
    pub(super) memoization: Memoization,
    pub(super) qualified_caller: &'a str,
    /// The values of the lambda's caller that are its parameters.
    pub(super) caller_parameters: u32,
    /// The path of the scope that passes the lambda, its callee and the number of that callee's
    /// calls before the lambda's, which key what the lambda's body passes in turn.
    pub(super) path: &'a KeyPath<'a>,
    pub(super) callee: Option<&'a str>,
    pub(super) sibling: u32,
}

/// The function whose body passes composable lambdas: its durable key path, qualified name and id.
pub(super) struct LambdaOwner<'a> {
    pub(super) path: &'a KeyPath<'a>,
    pub(super) qualified: &'a str,
    pub(super) caller: FunId,
    /// The values of the caller that are its parameters.
    pub(super) caller_parameters: u32,
    /// The composable calls directly in its body, in order.
    pub(super) direct: &'a [ExprId],
    /// The lambdas those calls pass to composable lambda parameters.
    pub(super) arguments: &'a [LambdaArgument],
    /// Whether the body is composable, which gives a capturing lambda a composition to be kept in.
    pub(super) composable: bool,
}

pub(super) struct BodyScope<'a> {
    pub(super) calls: &'a HashMap<ExprId, ComposableCall>,
    pub(super) positions: &'a Utf16Offsets,
    pub(super) composable: TypeName,
    pub(super) options: &'a ComposeOptions,
    pub(super) source: &'a PluginSourceView<'a>,
    /// The file as source information names it, with its package hash.
    pub(super) file_reference: &'a str,
    /// The source name of the file's `ComposableSingletons` class.
    pub(super) singletons: &'a str,
    /// Where the singletons are created, which names the declaration their lambdas are lifted from.
    pub(super) singleton_creation: SingletonCreation,
    /// The runtime, which decides the stability of the types a lambda is called with.
    pub(super) runtime: &'a dyn PluginRuntime,
}

impl BodyScope<'_> {
    /// The composable lambdas `lambda_arguments` of the `direct` calls of `owner`'s body are, each
    /// keyed by its position among its caller's lambdas.
    pub(super) fn register_lambdas(
        &self,
        ir: &IrFile,
        owner: LambdaOwner<'_>,
        direct_calls: &mut crate::fx_hash::HashSet<ExprId>,
        rejections: &mut Vec<PluginRejection>,
        lambdas: &mut Vec<ComposableLambda>,
    ) {
        for argument in owner.arguments {
            let callee = argument
                .site
                .call()
                .and_then(|call| callee_name(ir, self.source, call));
            let sibling = argument.site.call().map_or(0, |at| {
                owner
                    .direct
                    .iter()
                    .take_while(|&&call| call != at)
                    .filter(|&&call| {
                        callee.is_some() && callee_name(ir, self.source, call) == callee
                    })
                    .count() as u32
            });
            let key = match argument.site {
                LambdaSite::Argument(_) => owner.path.lambda_key(
                    &argument.signature,
                    callee.unwrap_or_default(),
                    sibling,
                    argument.parameter,
                ),
                LambdaSite::Returned(_) | LambdaSite::Chosen(_) => owner
                    .path
                    .returned_lambda_key(&argument.signature, &argument.scopes),
            };
            let memoization = match (
                argument
                    .site
                    .call()
                    .is_some_and(|call| self.places_lambda(ir, call, argument.lambda)),
                argument.captures,
                owner.composable,
            ) {
                (true, _, _) => Memoization::Inline {
                    caller: owner.caller,
                },
                (false, false, _) => Memoization::Singleton,
                (false, true, true) => Memoization::Remembered {
                    caller: owner.caller,
                },
                (false, true, false) => Memoization::Instance {
                    caller: owner.caller,
                },
            };
            if let Some(lambda) = self.composable_lambda(
                ir,
                argument,
                LambdaIdentity {
                    key,
                    memoization,
                    qualified_caller: owner.qualified,
                    caller_parameters: owner.caller_parameters,
                    path: owner.path,
                    callee,
                    sibling,
                },
                direct_calls,
                rejections,
                lambdas,
            ) {
                lambdas.push(lambda);
            }
        }
    }

    /// What the caller knows of each argument of a call of a member of the file, ending with its
    /// dispatch receiver, the last value the callee tracks; `None` when an argument is more than
    /// the pass classifies yet.
    fn member_call_arguments(
        &self,
        ir: &IrFile,
        receiver: ExprId,
        args: &[Option<ExprId>],
        values: CallValues<'_>,
    ) -> Option<Vec<ArgumentState>> {
        let mut arguments = Vec::with_capacity(args.len() + 1);
        for argument in args {
            let Some(argument) = *argument else {
                arguments.push(ArgumentState::Omitted);
                continue;
            };
            if matches!(ir.exprs[argument as usize], IrExpr::Lambda { .. })
                || values.reads_captured_local(ir, argument)
            {
                return None;
            }
            // The result of a composable call is computed in the body, never a static value.
            let mut computed = Vec::new();
            value_calls(ir, argument, self.calls, &mut computed);
            arguments.push(if computed.is_empty() {
                argument_state(ir, argument, values)?
            } else {
                ArgumentState::Uncertain
            });
        }
        arguments.push(argument_state(ir, receiver, values)?);
        Some(arguments)
    }

    /// The site of `call`, a direct call of one of the file's composable functions in a body
    /// whose first `values` values are its parameters, when `forwards`, or a lambda's captures,
    /// and its `sourceInformation` location; `None` after rejecting it.
    pub(super) fn direct_call_site(
        &self,
        ir: &IrFile,
        call: ExprId,
        values: CallValues<'_>,
        span: crate::diag::Span,
        rejections: &mut Vec<PluginRejection>,
    ) -> Option<(ComposableCallSite, String)> {
        let found = &self.calls[&call];
        let declined = match found.origin {
            CalleeOrigin::File => None,
            CalleeOrigin::Module => unsupported_module_call(ir, call),
            CalleeOrigin::Library(target) => self.unsupported_library_call(ir, call, target),
        };
        if let Some(what) = declined {
            rejections.push(PluginRejection {
                refusal: true,
                span: found.span.unwrap_or(span),
                message: unsupported(what),
            });
            return None;
        }
        let Some(call_span) = found.span else {
            rejections.push(PluginRejection {
                refusal: true,
                span,
                message: unsupported("a composable call without a source position"),
            });
            return None;
        };
        if let IrExpr::MethodCall { receiver, args, .. } = &ir.exprs[call as usize] {
            let Some(arguments) = self.member_call_arguments(ir, *receiver, args, values) else {
                rejections.push(PluginRejection {
                    refusal: true,
                    span: call_span,
                    message: unsupported(
                        "a composable call argument that is not a constant, a parameter, or \
                         computed from a parameter",
                    ),
                });
                return None;
            };
            return Some((
                ComposableCallSite {
                    call,
                    arguments,
                    library_mask: false,
                    inline_callee: false,
                    value_parameters: Vec::new(),
                    receiver: false,
                    stability: Vec::new(),
                    marker: None,
                },
                call_location(self.positions, found.own_span.unwrap_or(call_span)),
            ));
        }
        let IrExpr::Call {
            callee,
            args,
            dispatch_receiver,
            ..
        } = &ir.exprs[call as usize]
        else {
            unreachable!("a composable call is a call");
        };
        // A library callee takes no function value, so only the file's own callee is passed one.
        let function = (found.origin == CalleeOrigin::File).then(|| {
            callee
                .source_function()
                .expect("a call of the file's composable function names it")
        });
        // A library extension's receiver is its dispatch receiver, ahead of the arguments. An
        // extension of the file takes it as its first argument.
        // A library member's dispatch receiver is tracked after the arguments, as a file member's
        // is; only a library extension's receiver comes first.
        let library_member = matches!(found.origin, CalleeOrigin::Library(target)
            if self
                .source
                .checked
                .dependency_shape(target)
                .is_some_and(|shape| !shape.extension));
        let receiver = match found.origin {
            CalleeOrigin::Library(_) if !library_member => *dispatch_receiver,
            _ => None,
        };
        let file_receiver = function.is_some_and(|function| {
            ir.package_functions.iter().any(|declaration| {
                declaration.function == function && declaration.receiver.is_some()
            })
        });
        // A member of the file takes its dispatch receiver as its last tracked value.
        let file_dispatch = match found.origin {
            CalleeOrigin::File => *dispatch_receiver,
            CalleeOrigin::Library(_) if library_member => *dispatch_receiver,
            _ => None,
        };
        let omitted = omitted_parameters(callee);
        let mut supplied = supplied_arguments(callee, args).peekable();
        let arguments = receiver
            .into_iter()
            .map(|receiver| {
                if matches!(ir.exprs[receiver as usize], IrExpr::Lambda { .. }) {
                    return None;
                }
                argument_state(ir, receiver, values)
            })
            .chain((0..(args.len() + omitted.len()) as u32).map(|parameter| {
                if omitted.contains(&parameter) {
                    return Some(ArgumentState::Omitted);
                }
                let (_, argument) = supplied.next()?;
                // A composable lambda is memoized, the same value in every execution.
                if matches!(ir.exprs[argument as usize], IrExpr::Lambda { .. }) {
                    // The body an inline call places is no value the callee can compare.
                    if self.places_lambda(ir, call, argument)
                        || (has_result(ir, call)
                            && self.lambda_placement(ir, call, argument)
                                == Some(LambdaPlacement::Crossinline))
                    {
                        return Some(ArgumentState::Uncertain);
                    }
                    return composable_lambda_parameter(
                        ir,
                        self.source,
                        callee,
                        parameter,
                        self.composable,
                    )
                    .then_some(ArgumentState::Static);
                }
                // The result of a composable call is computed in the body, never a static value.
                let mut computed = Vec::new();
                value_calls(ir, argument, self.calls, &mut computed);
                if !computed.is_empty() {
                    return Some(ArgumentState::Uncertain);
                }
                argument_state(ir, argument, values)
            }))
            .chain(file_dispatch.map(|receiver| argument_state(ir, receiver, values)))
            .collect::<Option<Vec<_>>>();
        let Some(arguments) = arguments else {
            rejections.push(PluginRejection {
                refusal: true,
                span: call_span,
                message: unsupported(
                    "a composable call argument that is not a constant, a parameter, or \
                     computed from a parameter",
                ),
            });
            return None;
        };
        let inline_callee = match found.origin {
            CalleeOrigin::Library(target) => self
                .source
                .checked
                .dependency_shape(target)
                .is_some_and(|shape| shape.inline),
            _ => false,
        };
        let first = usize::from(receiver.is_some() || file_receiver);
        let value_parameters = match found.origin {
            CalleeOrigin::Library(target) => self
                .source
                .checked
                .dependency_shape(target)
                .map(|shape| {
                    inline_library_calls::value_parameters(
                        &shape,
                        (0u32..)
                            .zip(&arguments[first..])
                            .filter(|(_, argument)| **argument != ArgumentState::Omitted)
                            .map(|(ordinal, _)| ordinal),
                    )
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let library_mask = match found.origin {
            CalleeOrigin::Library(target) => self
                .source
                .checked
                .dependency_shape(target)
                .is_some_and(|shape| shape.defaults),
            _ => false,
        };
        // An inline library composable with a result is bracketed by the caller's own markers.
        let marker = self.inline_call_marker(found.origin, callee, call_span, span);
        Some((
            ComposableCallSite {
                call,
                arguments,
                library_mask,
                inline_callee,
                value_parameters,
                receiver: receiver.is_some() || file_receiver,
                stability: Vec::new(),
                marker,
            },
            call_location(self.positions, found.own_span.unwrap_or(call_span)),
        ))
    }

    /// The facts of the composable lambda `argument` passes, or `None` after rejecting its body.
    /// The composable calls in it join `direct_calls`.
    fn composable_lambda(
        &self,
        ir: &IrFile,
        argument: &LambdaArgument,
        identity: LambdaIdentity<'_>,
        direct_calls: &mut crate::fx_hash::HashSet<ExprId>,
        rejections: &mut Vec<PluginRejection>,
        lambdas: &mut Vec<ComposableLambda>,
    ) -> Option<ComposableLambda> {
        let LambdaIdentity {
            key,
            memoization,
            qualified_caller,
            caller_parameters,
            path,
            callee,
            sibling,
        } = identity;
        if matches!(memoization, Memoization::Inline { .. }) {
            return self.placed_lambda(
                ir,
                argument,
                LambdaIdentity {
                    key,
                    memoization,
                    qualified_caller,
                    caller_parameters,
                    path,
                    callee,
                    sibling,
                },
                direct_calls,
                rejections,
            );
        }
        let IrExpr::Lambda { captures, .. } = &ir.exprs[argument.lambda as usize] else {
            unreachable!("a lambda argument is a lambda");
        };
        let static_values = StaticValues {
            ir,
            source: self.source,
            runtime: self.runtime,
        };
        let local_captures = captures
            .iter()
            .map(
                |&capture| match (&ir.exprs[capture as usize], memoization) {
                    // A composable caller's local is refused: kotlinc's state of it is not pinned.
                    (&IrExpr::GetValue(index), Memoization::Remembered { caller }) => {
                        if (index as usize) < ir.functions[caller as usize].params.len() {
                            CaptureKind::Parameter
                        } else {
                            CaptureKind::Opaque
                        }
                    }
                    (&IrExpr::GetValue(index), Memoization::Instance { caller }) => {
                        capture_kind(&static_values, caller, capture, index)
                    }
                    _ => CaptureKind::Parameter,
                },
            )
            .collect::<Vec<_>>();
        let captures = captures.len() as u32;
        let span = self
            .source
            .expression_span(ir, argument.lambda)
            .unwrap_or(crate::diag::Span::new(0, 0));
        let reject = |rejections: &mut Vec<PluginRejection>, what: &str| {
            rejections.push(PluginRejection {
                refusal: true,
                span,
                message: unsupported(what),
            });
        };
        // The form of the body kept for inlining goes with the lambda, calls and all.
        if let IrExpr::Lambda {
            inline_body: Some(copy),
            ..
        } = ir.exprs[argument.lambda as usize]
        {
            let mut pending = vec![copy];
            while let Some(expression) = pending.pop() {
                if self.calls.contains_key(&expression) {
                    direct_calls.insert(expression);
                }
                crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
            }
        }
        let Some(body) = lambda_body(ir, argument.implementation) else {
            reject(rejections, "a composable lambda whose body is not a block");
            return None;
        };
        let mut direct = Vec::new();
        for &statement in &body.statements {
            value_calls(
                ir,
                initializing_call(ir, statement),
                self.calls,
                &mut direct,
            );
        }
        direct_calls.extend(direct.iter().copied());
        // Composable lambdas the body passes are keyed under this lambda's path, and a capturing
        // one is remembered in the composition this lambda's group opens.
        let nested = lambda_arguments(ir, self.source, &direct, self.composable);
        if let Some(what) =
            unsupported_body_expression(ir, body.block, (&nested, &[], &Default::default()))
        {
            reject(rejections, what);
            return None;
        }
        // A singleton is moved to the singletons class, while a lambda it remembers stays numbered
        // in the function that writes both.
        if memoization == Memoization::Singleton && nested.iter().any(|inner| inner.captures) {
            reject(
                rejections,
                "a composable lambda that captures nothing passing a capturing composable lambda",
            );
            include_lambda_calls(ir, &nested, self.calls, direct_calls);
            return None;
        }
        let path = match argument.site {
            LambdaSite::Argument(_) => identity.path.lambda_path(
                &argument.signature,
                identity.callee.unwrap_or_default(),
                identity.sibling,
                argument.parameter,
            ),
            LambdaSite::Returned(_) | LambdaSite::Chosen(_) => identity
                .path
                .returned_lambda_path(&argument.signature, &argument.scopes),
        };
        let inner_owner = match memoization {
            Memoization::Singleton => format!("{}.lambda${key}", self.singletons),
            Memoization::Remembered { .. } | Memoization::Instance { .. } => {
                qualified_caller.to_string()
            }
            Memoization::Inline { .. } => unreachable!("a placed lambda returned above"),
        };
        let qualified = format!("{inner_owner}.<anonymous>");
        let within = KeyPath {
            signature: "",
            package: "",
            file_name: "",
            within: Some(&path),
            class: None,
            property: None,
        };
        self.register_lambdas(
            ir,
            LambdaOwner {
                path: &within,
                qualified: &qualified,
                caller: argument.implementation,
                caller_parameters: ir.functions[argument.implementation as usize].params.len()
                    as u32,
                direct: &direct,
                arguments: &nested,
                composable: true,
            },
            direct_calls,
            rejections,
            lambdas,
        );
        let Some(first) = body
            .statements
            .first()
            .and_then(|&statement| self.source.expression_span(ir, statement))
        else {
            reject(rejections, "an empty composable lambda");
            return None;
        };
        if span.hi == 0 {
            reject(rejections, "a composable lambda without a source position");
            return None;
        }
        let mut calls = Vec::with_capacity(direct.len());
        let mut locations = Vec::with_capacity(direct.len());
        for &call in &direct {
            if let Some((site, location)) = self.direct_call_site(
                ir,
                call,
                CallValues::Captures(
                    &local_captures,
                    ir.functions[argument.implementation as usize].params.len() as u32 - captures,
                ),
                span,
                rejections,
            ) {
                // A remembered lambda's group comes before the call it is passed to.
                locations.extend(
                    nested
                        .iter()
                        .filter(|inner| {
                            inner.site == LambdaSite::Argument(call)
                                && inner.captures
                                && !self.places_lambda(ir, call, inner.lambda)
                        })
                        .filter_map(|inner| self.source.expression_span(ir, inner.lambda))
                        .map(|lambda| call_location(self.positions, lambda)),
                );
                calls.push(site);
                locations.push(location);
            }
        }
        let parameters = match lambda_parameters(
            ir,
            self.runtime,
            argument.implementation,
            body.block,
            captures,
        ) {
            Ok(parameters) => parameters,
            Err(what) => {
                rejections.push(PluginRejection {
                    refusal: true,
                    span,
                    message: unsupported(what),
                });
                return None;
            }
        };
        let source_information = self.options.source_information.then(|| {
            // `parameterNameInformation`: the names of the values the lambda is called with,
            // but for its receiver.
            let names = parameters
                .iter()
                .skip(usize::from(argument.receiver))
                .map(|parameter| parameter.name.as_str())
                .collect::<Vec<_>>();
            let names = if names.is_empty() {
                String::new()
            } else {
                format!("N({})", names.join(","))
            };
            format!("C{names}{}:{}", locations.join(","), self.file_reference)
        });
        let positions = self.positions;
        // kotlinc names a singleton after its property, and a remembered lambda after its caller.
        let owner = match memoization {
            Memoization::Singleton => format!(
                "{}.{}",
                self.singletons,
                self.singleton_creation.holder_name(key)
            ),
            Memoization::Remembered { .. }
            | Memoization::Instance { .. }
            | Memoization::Inline { .. } => qualified_caller.to_string(),
        };
        Some(ComposableLambda {
            lambda: argument.lambda,
            site: argument.site,
            memoization,
            captures,
            parameters,
            source_information,
            implementation: argument.implementation,
            key,
            offsets: (
                positions.unit(span.lo) as i32,
                positions.unit(span.hi) as i32,
            ),
            // kotlinc names the line the body starts on, its first statement's.
            trace: self.options.trace_markers.then(|| {
                format!(
                    "{owner}.<anonymous> ({}:{})",
                    self.source.file_name,
                    positions.line(first.lo)
                )
            }),
            key_meta: self.options.function_key_meta,
            opening_line: positions.line(span.lo) + 1,
            calls,
            inline_template: None,
            emitted: None,
        })
    }
}
