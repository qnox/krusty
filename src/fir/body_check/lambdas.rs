//! Checked FIR construction for body-local anonymous callables.

use super::*;
use crate::fir::FirValueParameterName;
use crate::types::TyKind;

impl BodyFirChecker<'_> {
    pub(super) fn lambda(
        &mut self,
        expression: ExprId,
        source_parameters: &[String],
        root: ExprId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        crate::trace_compiler!(
            "fir",
            "checked lambda expression={expression:?} type={:?} parameters={source_parameters:?} lowering={:?}",
            self.info.semantic_ty(expression),
            self.info.expr_lowers.get(&expression),
        );
        let TyKind::Fun(signature) = self.info.semantic_ty(expression).non_null().kind() else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::Lambda),
            ));
        };
        let context_count = signature.context_count.min(signature.params.len());
        let named_context_count = self
            .file
            .anon_fun_context_count
            .get(&expression.0)
            .copied()
            .unwrap_or(0) as usize;
        if named_context_count > context_count || named_context_count > source_parameters.len() {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::Lambda),
            ));
        }
        let receiver_count = usize::from(signature.has_receiver);
        let value_parameters = signature
            .params
            .get(context_count + receiver_count..)
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::Lambda),
                )
            })?;
        let (context_parameter_names, source_value_parameters) =
            source_parameters.split_at(named_context_count);
        let parameter_names = match (source_value_parameters, value_parameters) {
            ([], [_]) => vec!["it"],
            ([], []) => Vec::new(),
            (names, parameters) if names.len() == parameters.len() => {
                names.iter().map(String::as_str).collect()
            }
            _ => {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::Lambda),
                ));
            }
        };
        let span = self
            .file
            .expr_span(expression)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let type_parameters = source_lambda_type_parameters(
            self.index,
            DeclarationId::from_raw(self.body.owner().raw()),
            self.info.semantic_ty(expression),
        );
        let callable = self.body.allocate_local_callable();
        let owner = self.body.owner();
        let target_origin = self.origins.source(self.source, span);
        let mut body = FirBody::new_local(owner, callable);
        if let Some(name) = self.body.debug_name() {
            body.set_debug_name(name.to_owned());
        }
        let (form, label) = if self.file.anon_fun_lambdas.contains(&expression.0) {
            (crate::fir::FirLambdaForm::AnonymousFunction, None)
        } else {
            let label = (self.file.lambda_labels.get(&expression.0))
                .or_else(|| self.file.lambda_call_labels.get(&expression.0));
            (crate::fir::FirLambdaForm::Literal, label.cloned())
        };
        let body_facts = self.info.lambda_body_facts.get(&expression);
        body.mark_source_lambda(
            crate::fir::FirSourceLambda::new(
                form,
                self.file.suspend_lambdas.contains(&expression.0),
                signature.suspend,
                body_facts.is_some_and(|facts| facts.restricted_receiver),
                self.lambda_binding_name.clone(),
                label,
            )
            .with_result_spelling(
                body_facts
                    .map(|facts| facts.result_spelling.clone())
                    .unwrap_or_default(),
            ),
        );
        body.set_close_line(
            self.file
                .expr_end_lines
                .get(expression.0 as usize)
                .copied()
                .unwrap_or(0),
        );
        if let Some(site) = self.file.lambda_lifting_sites.get(&expression.0) {
            // A suspend lambda becomes a class of its own rather than a lifted method.
            body.set_lifting_site(crate::fir::FirLiftingSite::from_source(
                site,
                !signature.suspend,
            ));
        }
        if let Some(owner) = self.body.lexical_class_owner() {
            body.set_lexical_class_owner(Some(owner));
        }
        // A body whose value its statement typing discarded returns `Unit`, even where the
        // function type is wider: its valueless exits joined a still-open last value.
        let discards = matches!(self.file.expr(expression), Expr::Lambda { body, .. }
            if self.info.is_discarded_expression(*body));
        let result = if discards { Ty::Unit } else { signature.ret };
        let result_type = self.resolved_type(span, result)?;
        body.set_result_type(result_type);
        if self
            .file
            .language
            .lambda_implementation_uses_inferred_result
        {
            if let Some(facts) = body_facts {
                let inferred = if discards {
                    Ty::Unit
                } else {
                    facts.inferred_result
                };
                body.set_inferred_result_type(self.resolved_type(span, inferred)?);
            }
        }
        body.set_implicit_return();
        let context_receivers = signature.params[..context_count]
            .iter()
            .map(|receiver| self.resolved_type(span, *receiver))
            .collect::<Result<Vec<_>, _>>()?;
        body.set_context_receiver_types(context_receivers);
        body.set_context_value_count(
            u32::try_from(named_context_count).expect("too many named context parameters"),
        );
        if signature.has_receiver {
            let receiver = self.resolved_type(span, signature.params[context_count])?;
            body.set_receiver_type(receiver);
        }
        let return_target = body.add_control_target(FirControlTarget {
            origin: target_origin,
            kind: FirControlTargetKind::Body(owner),
        });
        let mut outer_lambda_return_depths = self
            .outer_lambda_return_depths
            .iter()
            .map(|(source, depth)| {
                (
                    *source,
                    depth.checked_add(1).expect("too many nested lambdas"),
                )
            })
            .collect::<HashMap<_, _>>();
        if let Some(source) = self.lambda_return_source {
            outer_lambda_return_depths.insert(source, 1);
        }
        let outer_values = self
            .outer_values
            .nested(&self.scopes, &self.delegate_scopes);
        crate::trace_compiler!(
            "fir",
            "checked lambda captures expression={expression:?} outer_values={:?}",
            outer_values.names().collect::<Vec<_>>(),
        );
        let receiver_frame = self.receiver_frame();
        let class_values = self.nested_class_values()?;
        let class_capture_values = self.nested_class_capture_values()?;
        let class_delegates = self.nested_class_delegates()?;
        // Named context parameters are lexical values, not implicit-receiver tower rungs.
        let owned_receiver_count =
            u32::try_from(context_count - named_context_count + receiver_count)
                .expect("too many lambda receiver rungs");
        let class_receivers = self.nested_class_receivers(owned_receiver_count)?;
        let outer_callables = self.nested_outer_callables();
        let mut nested = BodyFirChecker {
            file: self.file,
            info: self.info,
            source: self.source,
            index: self.index,
            origins: self.origins,
            body,
            scopes: vec![HashMap::default()],
            delegate_scopes: vec![HashMap::default()],
            outer_values,
            class_values,
            class_capture_values,
            class_delegates,
            class_receivers,
            counted_loop_variables: HashSet::default(),
            enclosing_property: self.enclosing_property,
            session: self.session,
            return_target,
            lambda_return_source: Some(expression),
            outer_lambda_return_depths,
            function_return_depth: self
                .function_return_depth
                .checked_add(1)
                .expect("too many nested lambdas"),
            loops: if matches!(
                self.info.expr_lowers.get(&expression),
                Some(ExprLowering::Lambda(crate::resolve::LambdaInfo {
                    capture: crate::resolve::LambdaCapture::InlineSplice,
                    ..
                }))
            ) {
                self.loops
                    .iter()
                    .map(|(label, depth, target)| {
                        (
                            label.clone(),
                            depth
                                .checked_add(1)
                                .expect("too many nested inline lambdas"),
                            *target,
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            },
            local_callable_scopes: vec![HashMap::default()],
            expression_substitutions: HashMap::default(),
            lambda_binding_name: None,
            outer_callables,
            streamed_outer_callables: self.streamed_outer_callables.clone(),
            nested_body_depth: self
                .nested_body_depth
                .checked_add(1)
                .expect("too many nested bodies"),
            expression_depth: 0,
            owned_receiver_count,
            outer_receiver_frames: std::iter::once(receiver_frame)
                .chain(self.outer_receiver_frames.iter().cloned())
                .collect(),
            // A lambda written INSIDE a constructor prefix runs there too: its capture values are
            // bound at the construction site, before the instance exists. The prefix rule therefore
            // follows the lambda in, and the capture it needs is carried in as a capture parameter.
            constructor_prefix_capture_access: self.constructor_prefix_capture_access,
            property_reference_delegate: false,
            hoist_anonymous_super_argument: self.hoist_anonymous_super_argument,
            construction_site_receiver_frames: self.construction_site_receiver_frames.clone(),
            operator_selection: None,
        };
        for (name, ty) in context_parameter_names
            .iter()
            .map(String::as_str)
            .zip(signature.params[..named_context_count].iter().copied())
        {
            let ty = nested.resolved_type(span, ty)?;
            let value = nested.bind_local(name, ty);
            nested
                .body
                .add_parameter(FirValueParameter::bound(target_origin, value, ty));
        }
        let roles = self.file.lambda_parameter_roles.get(&expression.0);
        let enhanced_inputs = match self.info.expr_lowers.get(&expression) {
            Some(crate::resolve::ExprLowering::Lambda(info)) => info.enhanced_inputs,
            _ => 0,
        };
        let first_value = context_count + receiver_count;
        for (ordinal, (name, ty)) in parameter_names
            .into_iter()
            .zip(value_parameters.iter().copied())
            .enumerate()
        {
            let ty = nested.resolved_type(span, ty)?;
            let value = nested.bind_local(name, ty);
            let role = roles.map(|roles| roles[named_context_count + ordinal]);
            nested.body.add_parameter(FirValueParameter {
                origin: target_origin,
                value,
                ty,
                enhanced: u32::try_from(first_value + ordinal)
                    .is_ok_and(|input| input < 32 && enhanced_inputs >> input & 1 == 1),
                name: match role {
                    None | Some(crate::ast::LambdaParameterRole::Named) => {
                        FirValueParameterName::Bound
                    }
                    Some(crate::ast::LambdaParameterRole::Unused) => FirValueParameterName::Unused,
                    Some(crate::ast::LambdaParameterRole::Destructured) => {
                        FirValueParameterName::Destructured
                    }
                },
            });
        }
        // The lambda's callable result is a real value boundary. Keep the source expression's
        // checked type on its child and publish the exact conversion to the contextually selected
        // function result on the FIR node. In particular, an effect-only block (`{ while (…) {} }`)
        // has source type `Unit`; when selected as `() -> Any?`, lowering must materialize the Unit
        // value before returning it instead of treating the effect-only root as an Object value.
        let result = nested.lambda_result_at_coerced_boundary(root, result_type)?;
        let result_origin = nested.expression_origin(root)?;
        let statement = nested.body.add_statement(FirStatement {
            origin: result_origin,
            kind: FirStatementKind::Expression(result),
        });
        nested.body.push_root(statement);
        // The annotations written on the lambda expression (`@Ann { … }`, `f @Ann { … }`) are the
        // annotations of its implementation function.
        if let Some(written) = self.file.expression_annotations.get(&expression) {
            let written = written
                .iter()
                .map(|use_site| use_site.annotation.clone())
                .collect::<Vec<_>>();
            nested
                .body
                .set_local_annotations(crate::fir::FirLocalFunctionAnnotations {
                    function: super::local_functions::checked_declaration_annotations(
                        self.info, &written,
                    ),
                    parameters: Box::default(),
                });
        }
        Ok(FirExprKind::Lambda {
            callable,
            type_parameters,
            body: Box::new(nested.body),
        })
    }
}

/// The declarations `function_type` names, then those their bounds name, in first-use order.
///
/// A name that is not a type parameter of this declaration or one of its owners is an inference
/// variable. It is not published. Lowering consumes these identities and does not recover them
/// by scanning type text.
fn source_lambda_type_parameters(
    index: &ResolvedModuleIndex,
    owner: DeclarationId,
    function_type: Ty,
) -> Box<[crate::fir::TypeParameterId]> {
    let mut names = Vec::new();
    crate::ir::type_reflection::type_parameters_named_by(function_type, &mut names);
    let mut parameters = Vec::new();
    let mut cursor = 0;
    while let Some(&name) = names.get(cursor) {
        cursor += 1;
        let Some(identity) = index.type_parameter_in_declaration_scope(owner, name) else {
            continue;
        };
        if parameters.contains(&identity) {
            continue;
        }
        parameters.push(identity);
        let header = index
            .type_parameter_header(identity)
            .expect("a resolved type parameter retains its header");
        for bound in &header.bounds {
            crate::ir::type_reflection::type_parameters_named_by(bound.ty.get(), &mut names);
        }
    }
    parameters.into_boxed_slice()
}
