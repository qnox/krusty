//! Constraints a local class or object contributes to the enclosing declaration's signature:
//! its members' explicit types, its property initializers, and the effects of its members.

use crate::ast::File;

use super::*;

impl SignatureConstraintExtractor {
    pub(super) fn register_local_member_effects(
        &mut self,
        file: &File,
        classifier: crate::ast::DeclId,
        spelling: &str,
        scope: SignatureScopeId,
        origin: &mut impl FnMut(crate::diag::Span) -> OriginId,
    ) -> Result<(), ExpressionForm> {
        if !file.is_local_declaration(classifier) && !file.is_anonymous_object_class(classifier) {
            return Ok(());
        }
        let crate::ast::Decl::Class(classifier_decl) = file.decl(classifier) else {
            return Ok(());
        };
        let classifier_declaration = self
            .source_classifiers
            .get(&classifier_decl.span)
            .copied()
            .ok_or(ExpressionForm::Call)?;
        let enclosing_receivers = self.lexical_receivers();
        let methods = classifier_decl
            .methods
            .iter()
            .filter(|method| method.name == spelling)
            .cloned()
            .collect::<Vec<_>>();
        for method in methods {
            let Some(declaration) = self.source_functions.get(&method.span).copied() else {
                continue;
            };
            if self.graph.local_effect(declaration).is_some()
                || !self.extracting_local_effects.insert(declaration)
            {
                continue;
            }
            if !method.type_params.is_empty() {
                // A generic member is selected through its stable ClassSig declaration, not as a
                // monomorphic compact function value. Its ordinary body can still contain nested
                // local/anonymous classifiers whose signatures belong to Pass 1, so walk it under
                // the member's own semantic scope and retain only those dependency constraints.
                // Rejecting the whole enclosing anonymous-object expression here made an explicit
                // generic override poison an otherwise fully known property signature.
                let method_scope = self.graph.add_scope(SignatureScope {
                    owner: declaration,
                    source: self
                        .graph
                        .scope(scope)
                        .expect("a local member effect must retain its source scope")
                        .source,
                });
                self.register_generic_local_function_dependencies(
                    file,
                    &method,
                    method_scope,
                    origin,
                );
                self.extracting_local_effects.remove(&declaration);
                continue;
            }
            let mut bindings = HashMap::default();
            for parameter in &method.params {
                let ty = self.compact_type(&parameter.ty, scope, origin);
                bindings.insert(parameter.name.clone().into_boxed_str(), ty);
            }
            let extension_receiver = if let Some(receiver) = &method.receiver {
                let receiver = self.compact_type(receiver, scope, origin);
                bindings.insert("this".into(), receiver);
                Some(receiver)
            } else {
                None
            };
            let dispatch_receiver = if self.local_classifier_stack.last() == Some(&classifier) {
                self.lexical_values
                    .iter()
                    .rev()
                    .find_map(|values| values.get("this").copied())
                    .expect("an active local classifier must bind its dispatch receiver")
            } else {
                self.graph.add_expr(SigExpr::ClassifierType {
                    declaration: classifier_declaration,
                    scope,
                })
            };
            bindings.entry("this".into()).or_insert(dispatch_receiver);
            self.lexical_values.push(bindings);
            self.lexical_types.push(HashMap::default());
            self.local_classifier_stack.push(classifier);
            let result = match &method.body {
                crate::ast::FunBody::Expr(expression) | crate::ast::FunBody::Block(expression) => {
                    self.expression(file, *expression, scope, origin)
                }
                crate::ast::FunBody::None => Ok(self.known(Ty::Unit)),
            };
            self.local_classifier_stack.pop();
            self.lexical_types.pop();
            self.lexical_values.pop();
            self.extracting_local_effects.remove(&declaration);
            let mut result = result?;
            if let Some(receiver) = extension_receiver {
                result = self.graph.add_expr(SigExpr::ScopedReceiver {
                    receiver,
                    result,
                    scope,
                });
            }
            result = self.graph.add_expr(SigExpr::ScopedReceiver {
                receiver: dispatch_receiver,
                result,
                scope,
            });
            result = self.wrap_lexical_receivers(
                result,
                enclosing_receivers
                    .iter()
                    .copied()
                    .filter(|receiver| *receiver != dispatch_receiver),
                scope,
            );
            let effect = crate::fir::LocalSignatureEffect {
                result,
                determines_result: method.ret.is_none()
                    && matches!(method.body, crate::ast::FunBody::Expr(_)),
            };
            self.graph.add_local_effect(declaration, effect);
            if effect.determines_result && self.graph.constraint(declaration).is_none() {
                let stub = self
                    .source_stubs
                    .get(&method.span)
                    .copied()
                    .expect("a local inferred method must retain its compact stub");
                let constraint_origin = origin(
                    file.expr_span(match method.body {
                        crate::ast::FunBody::Expr(expression) => expression,
                        crate::ast::FunBody::Block(_) | crate::ast::FunBody::None => {
                            unreachable!("a determining local result must use an expression body")
                        }
                    })
                    .expect("a local inferred method must retain its source span"),
                );
                self.graph
                    .add_inferred_constraint(&stub, result, constraint_origin);
            }
        }
        Ok(())
    }

    pub(super) fn register_local_class_property_constraints(
        &mut self,
        file: &File,
        statement: crate::ast::StmtId,
        scope: SignatureScopeId,
        origin: &mut impl FnMut(crate::diag::Span) -> OriginId,
    ) -> Result<(), ExpressionForm> {
        let Some(&classifier) = file.local_class_decls.get(&statement) else {
            return Err(ExpressionForm::Block);
        };
        self.register_local_classifier_constraints(file, classifier, scope, origin)
    }

    pub(super) fn register_local_classifier_constraints(
        &mut self,
        file: &File,
        classifier: crate::ast::DeclId,
        scope: SignatureScopeId,
        origin: &mut impl FnMut(crate::diag::Span) -> OriginId,
    ) -> Result<(), ExpressionForm> {
        let crate::ast::Decl::Class(class) = file.decl(classifier) else {
            return Err(ExpressionForm::Block);
        };
        let Some(classifier_declaration) = self.source_classifiers.get(&class.span).copied() else {
            return Err(ExpressionForm::Block);
        };
        let source = self
            .graph
            .scope(scope)
            .expect("a local classifier dependency must retain its enclosing scope")
            .source;
        let member_scope = self.graph.add_scope(SignatureScope {
            owner: classifier_declaration,
            source,
        });
        let receiver = self.graph.add_expr(SigExpr::ClassifierType {
            declaration: classifier_declaration,
            scope: member_scope,
        });
        let enclosing_receivers = self.lexical_receivers();
        let mut bindings = HashMap::default();
        if let Some(&constructor) = self.source_primary_constructors.get(&class.span) {
            for (index, parameter) in class.props.iter().enumerate() {
                bindings.insert(
                    parameter.name.clone().into_boxed_str(),
                    self.graph.add_expr(SigExpr::Parameter {
                        declaration: constructor,
                        index: u32::try_from(index)
                            .expect("too many local classifier constructor parameters"),
                    }),
                );
            }
        }
        self.lexical_values.push(bindings);
        self.lexical_types
            .push(if file.is_anonymous_object_class(classifier) {
                HashMap::default()
            } else {
                HashMap::from_iter([(
                    class
                        .name
                        .rsplit('.')
                        .next()
                        .unwrap_or(&class.name)
                        .to_owned()
                        .into_boxed_str(),
                    CompactLexicalType::Classifier(classifier_declaration),
                )])
            });
        self.local_classifier_stack.push(classifier);
        let extracted = (|| {
            self.register_local_classifier_explicit_types(
                file,
                class,
                classifier_declaration,
                member_scope,
                origin,
            );

            // Super-constructor and interface-delegate expressions execute before the new
            // classifier's dispatch receiver exists. They can nevertheless declare anonymous
            // classifiers whose inferred members capture constructor parameters or enclosing
            // lexical values, so discover those compact dependencies in this pre-`this` rung.
            for expression in class.base_args.iter().copied().chain(
                class
                    .interface_delegations
                    .iter()
                    .map(|delegation| delegation.value),
            ) {
                let _ = self.expression(file, expression, member_scope, origin);
            }

            let member_bindings = self
                .lexical_values
                .last_mut()
                .expect("a local classifier must retain its constructor scope");
            member_bindings.insert("this".into(), receiver);
            if let Some(label) = class.name.rsplit('.').next() {
                member_bindings.insert(format!("this@{label}").into_boxed_str(), receiver);
            }

            // Parser-hoisted classifiers inside a local/anonymous class include both statement
            // locals and ordinary nested/inner member classes. Walk only DIRECT children. Scanning
            // every descendant at every level revisits a depth-N anonymous chain through every
            // ancestor subset (exponential work); direct containment was derived once per file.
            let mut nested = file
                .decls
                .iter()
                .copied()
                .filter(|declaration| {
                    self.direct_classifier_parents.get(declaration) == Some(&classifier)
                })
                .collect::<Vec<_>>();
            nested.sort_unstable_by_key(|declaration| match file.decl(*declaration) {
                crate::ast::Decl::Class(candidate) => candidate.span.lo,
                crate::ast::Decl::Fun(_) | crate::ast::Decl::Property(_) => u32::MAX,
            });
            nested.dedup();
            for declaration in nested {
                self.register_local_classifier_constraints(
                    file,
                    declaration,
                    member_scope,
                    origin,
                )?;
            }

            let mut method_names = Vec::new();
            for method in &class.methods {
                if !method_names.contains(&method.name.as_str()) {
                    method_names.push(method.name.as_str());
                }
            }
            for method_name in method_names {
                self.register_local_member_effects(
                    file,
                    classifier,
                    method_name,
                    member_scope,
                    origin,
                )?;
            }
            for property in &class.body_props {
                let Some(stub) = self.source_stubs.get(&property.span).copied() else {
                    continue;
                };
                if stub.signature_inference.is_none() || self.graph.constraint(stub.id).is_some() {
                    continue;
                }
                let Some(expression) = source_signature_expression(file, &stub) else {
                    continue;
                };
                let constraint_origin = origin(
                    file.expr_span(expression)
                        .expect("a local inferred property expression has a source span"),
                );
                let delegate_site = (stub.signature_inference
                    == Some(crate::fir::InferredSignatureKind::DelegatedProperty))
                .then(|| crate::fir::SignatureDelegateSite {
                    diagnostic_owner: stub.id,
                    kind: crate::fir::SignatureDelegateSiteKind::Member {
                        dispatch: receiver,
                        extension: property.receiver.is_some(),
                    },
                    mutable: property.is_var,
                    dispatch_diagnostic_name: if file.is_anonymous_object_class(classifier) {
                        crate::fir::SignatureDelegateDispatchName::ANONYMOUS
                    } else {
                        crate::fir::SignatureDelegateDispatchName::source(
                            self.graph
                                .intern_name(class.name.rsplit('.').next().unwrap_or(&class.name)),
                        )
                    },
                    by_origin: origin(
                        property
                            .delegate_by_span
                            .expect("an inferred delegated property retains its `by` keyword"),
                    ),
                });
                let mut result = self.expression(file, expression, member_scope, origin)?;
                result = self.graph.add_expr(SigExpr::ScopedReceiver {
                    receiver,
                    result,
                    scope: member_scope,
                });
                result = self.wrap_lexical_receivers(
                    result,
                    enclosing_receivers.iter().copied(),
                    member_scope,
                );
                if stub.signature_inference
                    == Some(crate::fir::InferredSignatureKind::DelegatedProperty)
                {
                    let site = self.graph.add_delegate_site(
                        delegate_site.expect("an inferred delegated property retains its site"),
                    );
                    result = self.graph.add_expr(SigExpr::Delegate {
                        delegate: result,
                        expected: None,
                        scope: member_scope,
                        site,
                    });
                }
                self.graph
                    .add_inferred_constraint(&stub, result, constraint_origin);
            }
            Ok(())
        })();
        self.local_classifier_stack.pop();
        self.lexical_types.pop();
        self.lexical_values.pop();
        extracted
    }

    /// Capture explicit member/header types while statement-local type aliases are still in their
    /// lexical scope. The transitional symbol table cannot represent that body-local alias rung and
    /// may contain `Ty::Error`; these compact type expressions replace it before publication.
    pub(super) fn register_local_classifier_explicit_types(
        &mut self,
        _file: &File,
        class: &crate::ast::ClassDecl,
        classifier: DeclarationId,
        enclosing_scope: SignatureScopeId,
        origin: &mut impl FnMut(crate::diag::Span) -> OriginId,
    ) {
        // One local classifier can be reached by several demanded signature roots (for example,
        // an anonymous object returned through an inline lambda and its inferred member result).
        // Its declaration header is a single Pass-1 fact and must be captured only on the first
        // lexical visit; later visits still extract any independently demanded member effects.
        if !self.captured_local_classifier_headers.insert(classifier) {
            return;
        }
        let source = self
            .graph
            .scope(enclosing_scope)
            .expect("a local classifier must retain its source scope")
            .source;
        let declaration_scope = |this: &mut Self, declaration| {
            this.graph.add_scope(SignatureScope {
                owner: declaration,
                source,
            })
        };

        // Parent types belong to the classifier header, but a body-local classifier can spell
        // them through a statement-local typealias. Capture their expanded compact expressions
        // while that lexical type rung still exists; only the resolved semantic edges survive
        // Pass 1.
        let superclass = class.base_class.as_ref().map(|base| TypeRef {
            name: base.clone(),
            flags: TrFlags::default(),
            arg: None,
            targs: class.base_type_args.clone(),
            span: class.base_class_span.unwrap_or(class.span),
            fun_params: Box::new([]),
            fun_context_count: 0,
            qualifier_arguments: Default::default(),
        });
        let superclass = superclass
            .as_ref()
            .map(|parent| self.compact_type(parent, enclosing_scope, origin));
        let supertypes = class
            .supertypes
            .iter()
            .map(|parent| self.compact_type(parent, enclosing_scope, origin))
            .collect::<Vec<_>>();
        self.graph
            .add_explicit_classifier_parents(classifier, superclass, supertypes);

        if let Some(&constructor) = self.source_primary_constructors.get(&class.span) {
            if class.props.iter().all(|parameter| !parameter.is_vararg) {
                let scope = declaration_scope(self, constructor);
                let parameters = class
                    .props
                    .iter()
                    .map(|parameter| self.compact_type(&parameter.ty, scope, origin))
                    .collect::<Vec<_>>();
                self.graph.add_explicit_signature_types(
                    constructor,
                    parameters,
                    None,
                    None,
                    None,
                    None,
                );
            }
        }
        for parameter in class.props.iter().filter(|parameter| parameter.is_property) {
            let Some(stub) = self
                .source_stubs
                .get(&parameter.span)
                .copied()
                .filter(|stub| stub.kind == crate::fir::DeclarationKind::Property)
            else {
                continue;
            };
            let scope = declaration_scope(self, stub.id);
            let result = self.compact_type(&parameter.ty, scope, origin);
            self.graph
                .add_explicit_signature_types(stub.id, [], Some(result), None, None, None);
        }
        for constructor in &class.secondary_ctors {
            let Some(stub) = self
                .source_stubs
                .get(&constructor.span)
                .copied()
                .filter(|stub| stub.kind == crate::fir::DeclarationKind::Constructor)
            else {
                continue;
            };
            let scope = declaration_scope(self, stub.id);
            let parameters = constructor
                .params
                .iter()
                .map(|parameter| self.compact_type(&parameter.ty, scope, origin))
                .collect::<Vec<_>>();
            self.graph
                .add_explicit_signature_types(stub.id, parameters, None, None, None, None);
        }
        for method in &class.methods {
            let Some(declaration) = self.source_functions.get(&method.span).copied() else {
                continue;
            };
            let scope = declaration_scope(self, declaration);
            let parameters = method
                .params
                .iter()
                .map(|parameter| self.compact_type(&parameter.ty, scope, origin))
                .collect::<Vec<_>>();
            let result = method
                .ret
                .as_ref()
                .map(|result| self.compact_type(result, scope, origin));
            let receiver = method
                .receiver
                .as_ref()
                .map(|receiver| self.compact_type(receiver, scope, origin));
            self.graph.add_explicit_signature_types(
                declaration,
                parameters,
                result,
                None,
                receiver,
                None,
            );
        }
        for property in &class.body_props {
            let Some(stub) = self
                .source_stubs
                .get(&property.span)
                .copied()
                .filter(|stub| stub.kind == crate::fir::DeclarationKind::Property)
            else {
                continue;
            };
            let scope = declaration_scope(self, stub.id);
            let parameters = property
                .context_params
                .iter()
                .map(|parameter| self.compact_type(&parameter.ty, scope, origin))
                .collect::<Vec<_>>();
            let declared_result = property
                .ty
                .as_ref()
                .map(|result| self.compact_type(result, scope, origin));
            let getter_result = property
                .getter_ty
                .as_ref()
                .map(|result| self.compact_type(result, scope, origin));
            let result = declared_result.or(getter_result);
            let independent_getter_result = declared_result.and(getter_result);
            let receiver = property
                .receiver
                .as_ref()
                .map(|receiver| self.compact_type(receiver, scope, origin));
            let storage = property
                .explicit_backing_field
                .as_ref()
                .and_then(|field| field.ty.as_ref())
                .map(|storage| self.compact_type(storage, scope, origin));
            self.graph.add_explicit_signature_types(
                stub.id,
                parameters,
                result,
                independent_getter_result,
                receiver,
                storage,
            );
        }
    }
}
