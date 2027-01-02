//! Which code is a reified declaration's own template.
//!
//! Only an `inline` function may declare a reified type parameter, and every expansion that
//! executes substitutes the call's type argument for it. The declaration still keeps its own body
//! in the file, together with the lambdas and anonymous objects that body declares. That template
//! runs only if the declaration were called directly instead of inlined. A target that cannot
//! realize a runtime operation on the unsubstituted parameter may therefore stop the template
//! there. Anywhere else, an occurrence that survived is a lowering defect the target must refuse.
//!
//! Ownership is read from recorded provenance only: a function's own generic signature, the
//! enclosure of the lambda node or class that declares the code, the specialized copies an
//! expansion made, and the inline-copy marks on code an expansion copied into its caller.

use super::{ClassId, ExprId, FunId, IrEnclosure, IrExpr, IrFile};
use crate::fx_hash::HashSet;
use crate::types::Ty;

/// Where the provenance says a function is declared.
enum DeclaringScope {
    /// A member of this class.
    Member(ClassId),
    /// A lambda or anonymous function created by its one lambda node, written in this scope.
    LambdaNode(IrEnclosure),
    /// A function no class or lambda node owns.
    Declaration,
    /// Created by copied code or by more than one node, or without a recorded scope.
    Unproven,
}

impl IrFile {
    /// Whether a type operation against `tested`, emitted in `scope`, belongs to the
    /// template of the declaration that declares the reified parameter `tested` names.
    pub fn is_reified_template_operation(&self, scope: IrEnclosure, tested: Ty) -> bool {
        let mut current = scope;
        // Each step leaves a function or a class for the scope that declares it, so a walk longer
        // than every function and class is a cycle in the recorded provenance.
        for _ in 0..=self.functions.len() + self.classes.len() {
            let next = match current {
                IrEnclosure::Function(function)
                | IrEnclosure::DefaultFunction(function)
                | IrEnclosure::VersionWrapper { function, .. }
                | IrEnclosure::Lambda(function) => {
                    // A specialized copy lives inside the caller that expanded it: walk up to its
                    // enclosing copy or caller scope so a reified parameter belonging to that caller
                    // is recognized as its template without excusing a leaked callee parameter.
                    if let Some(specialized) = self.specialized_functions.get(&function) {
                        specialized
                            .parent
                            .map(IrEnclosure::Lambda)
                            .or(specialized.caller)
                    } else {
                        // A default-argument entry holds its declaration's defaults: it is the
                        // declaration's own code.
                        let function = self
                            .default_entries
                            .iter()
                            .find_map(|(declaration, entry)| {
                                (*entry == function).then_some(*declaration)
                            })
                            .unwrap_or(function);
                        match self.declaring_scope(function) {
                            // A lambda or anonymous function declares no type parameter of its own;
                            // one its signature captures continues the walk to its declaration.
                            DeclaringScope::LambdaNode(enclosure) => Some(enclosure),
                            DeclaringScope::Unproven => return false,
                            DeclaringScope::Member(class) => {
                                if self.declares_reified_occurrence(function, tested) {
                                    return true;
                                }
                                Some(IrEnclosure::Classifier(class))
                            }
                            DeclaringScope::Declaration => {
                                return self.declares_reified_occurrence(function, tested);
                            }
                        }
                    }
                }
                IrEnclosure::Constructor { class, .. }
                | IrEnclosure::DefaultConstructor { class, .. }
                | IrEnclosure::ClassInitializer(class)
                | IrEnclosure::Classifier(class) => {
                    if let Some(specialized) = self.specialized_anonymous_classes.get(&class) {
                        specialized
                            .parent
                            .map(IrEnclosure::Classifier)
                            .or(specialized.caller)
                    } else if self.is_template_class(class) {
                        self.classes[class as usize].enclosure
                    } else {
                        return false;
                    }
                }
                IrEnclosure::PropertyAccessor { .. } | IrEnclosure::File => None,
            };
            let Some(next) = next else {
                return false;
            };
            current = next;
        }
        false
    }

    /// Whether `function` itself declares a reified parameter that `tested` names. The leading
    /// parameters a lifted local or anonymous function's signature captures from an enclosing
    /// declaration are that declaration's, not this function's.
    fn declares_reified_occurrence(&self, function: FunId, tested: Ty) -> bool {
        self.signatures.get(&function).is_some_and(|signature| {
            signature.declared_type_parameters().any(|parameter| {
                parameter.reified
                    && tested
                        .type_parameter_occurrence_bound(&parameter.semantic_name)
                        .is_some()
            })
        })
    }

    /// Where `function` is declared: by the one lambda node that creates it, written in a
    /// recorded scope, or else as a member of its class. A lambda implementation lifted into a
    /// class is still declared where its literal is written. A function no class or lambda node
    /// owns is a declaration of its own.
    fn declaring_scope(&self, function: FunId) -> DeclaringScope {
        let member = self
            .classes
            .iter()
            .position(|class| class.methods.contains(&function));
        match (self.creating_scope(function), member) {
            (DeclaringScope::LambdaNode(enclosure), _) => DeclaringScope::LambdaNode(enclosure),
            (_, Some(class)) => DeclaringScope::Member(class as ClassId),
            (created, None) => created,
        }
    }

    /// The scope the lambda nodes creating `function` record. A lambda implementation that an
    /// expansion's copied code creates, or that more than one scope creates, has no proven one.
    fn creating_scope(&self, function: FunId) -> DeclaringScope {
        let inline_bodies = self.lambda_inline_body_nodes();
        let nodes = self
            .exprs
            .iter()
            .enumerate()
            .filter_map(|(node, expression)| {
                matches!(expression, IrExpr::Lambda { impl_fn, .. } if *impl_fn == function)
                    .then_some(node as ExprId)
            })
            .filter(|node| !inline_bodies.contains(node))
            .collect::<Vec<_>>();
        if nodes.is_empty() {
            return DeclaringScope::Declaration;
        }
        // An expansion's copy of a node is never the declaration, and every node of the lambda
        // must name the scope that declares it, the same one: a node that records none is not
        // proven to be the declaration's own.
        if nodes.iter().any(|node| self.is_inline_copy(*node)) {
            return DeclaringScope::Unproven;
        }
        let mut enclosures = nodes
            .iter()
            .map(|node| self.callable_reference_enclosures.get(node).copied());
        match enclosures.next().flatten() {
            Some(first) if enclosures.all(|other| other == Some(first)) => {
                DeclaringScope::LambdaNode(first)
            }
            _ => DeclaringScope::Unproven,
        }
    }

    /// The nodes the inline bodies of lambda nodes hold. A lambda declares its inline body for
    /// the expansions that splice it, beside the implementation it also keeps, so a lambda
    /// written inside it appears there once more without being created a second time.
    fn lambda_inline_body_nodes(&self) -> HashSet<ExprId> {
        let mut nodes = HashSet::default();
        let mut pending = self
            .exprs
            .iter()
            .filter_map(|expression| match expression {
                IrExpr::Lambda {
                    inline_body: Some(body),
                    ..
                } => Some(*body),
                _ => None,
            })
            .collect::<Vec<_>>();
        while let Some(node) = pending.pop() {
            if nodes.insert(node) {
                crate::ir::for_each_child(&self.exprs, node, &mut |child| pending.push(child));
            }
        }
        nodes
    }

    /// Whether `class` is a declaration's own class rather than an expansion's copied
    /// construction site.
    fn is_template_class(&self, class: ClassId) -> bool {
        let name = self.classes[class as usize].fq_name;
        !self.exprs.iter().enumerate().any(|(node, expression)| {
            matches!(expression, IrExpr::New { internal, .. } if *internal == name)
                && self.is_inline_copy(node as ExprId)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{IrFunction, IrGenericSig, IrTypeParameter};

    fn parameter() -> IrTypeParameter {
        IrTypeParameter {
            name: "T".to_owned(),
            semantic_name: "\0tp:reified-template:T".to_owned(),
            erased_upper_bound: crate::ir::erased_upper_bound(&[]),
            bounds: Vec::new(),
            variance: crate::types::TypeVariance::Invariant,
            reified: true,
            captured_from_enclosing: false,
        }
    }

    /// The entry a lifted local or anonymous function's signature lists for an outer `parameter`.
    fn captured(parameter: IrTypeParameter) -> IrTypeParameter {
        IrTypeParameter {
            captured_from_enclosing: true,
            ..parameter
        }
    }

    fn function(ir: &mut IrFile, name: &str) -> FunId {
        ir.add_fun(IrFunction {
            name: name.to_owned(),
            params: Vec::new(),
            ret: Ty::Boolean,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        })
    }

    /// A reified declaration and the lambda its body declares, with the lambda's type operation.
    fn template() -> (IrFile, FunId, ExprId, ExprId) {
        let mut ir = IrFile::default();
        let declaration = function(&mut ir, "checks");
        ir.signatures.insert(
            declaration,
            IrGenericSig {
                type_params: vec![parameter()],
                params: Vec::new(),
                ret: Some(Ty::Boolean),
                supers: Vec::new(),
            },
        );
        let lambda = function(&mut ir, "checks$lambda");
        let node = ir.add_expr(IrExpr::Lambda {
            impl_fn: lambda,
            arity: 1,
            captures: Vec::new(),
            sam: None,
            inline_body: None,
        });
        ir.callable_reference_enclosures
            .insert(node, IrEnclosure::Function(declaration));
        let operand = ir.add_expr(IrExpr::GetValue(0));
        let operation = ir.add_expr(IrExpr::type_op(
            crate::ir::IrTypeOp::InstanceOf,
            operand,
            parameter().ty(),
        ));
        (ir, lambda, node, operation)
    }

    #[test]
    fn a_declared_lambda_is_its_reified_declarations_template() {
        let (ir, lambda, _, _) = template();
        let scope = IrEnclosure::Function(lambda);
        assert!(ir.is_reified_template_operation(scope, parameter().ty()));
        let other = Ty::ty_param("\0tp:other:T", Ty::nullable(Ty::obj("kotlin/Any")));
        assert!(!ir.is_reified_template_operation(scope, other));
    }

    #[test]
    fn a_captured_signature_parameter_is_its_enclosing_declarations() {
        let (mut ir, lambda, node, _) = template();
        ir.signatures.insert(
            lambda,
            IrGenericSig {
                type_params: vec![captured(parameter())],
                params: Vec::new(),
                ret: Some(Ty::Boolean),
                supers: Vec::new(),
            },
        );
        let scope = IrEnclosure::Function(lambda);
        assert!(ir.is_reified_template_operation(scope, parameter().ty()));
        ir.mark_inline_copy(node);
        assert!(!ir.is_reified_template_operation(scope, parameter().ty()));

        // A local function that captures `T` and no node creates is not the declaration either.
        let (mut ir, _, _, _) = template();
        let local = function(&mut ir, "local");
        ir.signatures.insert(
            local,
            IrGenericSig {
                type_params: vec![captured(parameter())],
                params: Vec::new(),
                ret: Some(Ty::Boolean),
                supers: Vec::new(),
            },
        );
        assert!(!ir.is_reified_template_operation(IrEnclosure::Function(local), parameter().ty()));
    }

    #[test]
    fn an_operation_copied_into_a_template_is_still_the_template() {
        let (mut ir, lambda, _, operation) = template();
        ir.mark_inline_copy(operation);
        assert!(ir.is_reified_template_operation(IrEnclosure::Function(lambda), parameter().ty()));
    }

    #[test]
    fn a_lambda_an_expansion_copied_is_never_a_template() {
        let (mut ir, lambda, node, _) = template();
        ir.mark_inline_copy(node);
        assert!(!ir.is_reified_template_operation(IrEnclosure::Function(lambda), parameter().ty()));
    }

    #[test]
    fn a_lambda_lifted_into_a_class_is_the_template_of_the_member_that_writes_it() {
        let (mut ir, lambda, node, _) = template();
        let declaration = match ir.callable_reference_enclosures[&node] {
            IrEnclosure::Function(declaration) => declaration,
            other => panic!("the template writes its lambda in a function, not {other:?}"),
        };
        let mut owner = crate::plugins::synthetic_class("Owner");
        owner.methods = vec![declaration, lambda];
        ir.classes.push(owner);
        let scope = IrEnclosure::Function(lambda);
        assert!(ir.is_reified_template_operation(scope, parameter().ty()));
        ir.mark_inline_copy(node);
        assert!(!ir.is_reified_template_operation(scope, parameter().ty()));
    }

    #[test]
    fn a_default_argument_entry_is_its_declarations_template() {
        let (mut ir, _, _, _) = template();
        let entry = function(&mut ir, "checks$default");
        ir.default_entries.insert(0, entry);
        assert!(ir.is_reified_template_operation(IrEnclosure::Function(entry), parameter().ty()));
        let unrelated = function(&mut ir, "other$default");
        assert!(
            !ir.is_reified_template_operation(IrEnclosure::Function(unrelated), parameter().ty())
        );
    }

    #[test]
    fn a_lambda_node_without_a_recorded_scope_is_not_proven_a_template() {
        let (mut ir, lambda, node, _) = template();
        let scope = IrEnclosure::Function(lambda);
        assert!(ir.is_reified_template_operation(scope, parameter().ty()));
        ir.callable_reference_enclosures.remove(&node);
        assert!(!ir.is_reified_template_operation(scope, parameter().ty()));
    }

    fn outer_parameter() -> IrTypeParameter {
        IrTypeParameter {
            name: "Outer".to_owned(),
            semantic_name: "\0tp:outer-reified:Outer".to_owned(),
            erased_upper_bound: crate::ir::erased_upper_bound(&[]),
            bounds: Vec::new(),
            variance: crate::types::TypeVariance::Invariant,
            reified: true,
            captured_from_enclosing: false,
        }
    }

    fn specialized_lambda(
        source: FunId,
        caller: Option<IrEnclosure>,
    ) -> crate::ir::IrSpecializedFunction {
        crate::ir::IrSpecializedFunction {
            source,
            caller_declaration: crate::fir::DeclarationId::from_raw(0),
            caller,
            caller_is_default: false,
            caller_source_name: "caller".to_owned(),
            inline_callee: crate::ir::IrInlineCallee::Module(crate::fir::CallableId::from_raw(0)),
            inline_callee_source_name: "checks".to_owned(),
            inline_callee_default_entry: false,
            parent: None,
            consumed_inline_capture: false,
        }
    }

    #[test]
    fn a_specialized_lambda_inside_a_reified_caller_is_only_that_callers_template() {
        let (mut ir, template_lambda, _, _) = template();
        let outer_reified = function(&mut ir, "outerReified");
        ir.signatures.insert(
            outer_reified,
            IrGenericSig {
                type_params: vec![outer_parameter()],
                params: Vec::new(),
                ret: Some(Ty::Boolean),
                supers: Vec::new(),
            },
        );
        let non_reified = function(&mut ir, "ordinaryCaller");

        let reified_copy = function(&mut ir, "outerReified$$inlined$checks$1");
        ir.specialized_functions.insert(
            reified_copy,
            specialized_lambda(template_lambda, Some(IrEnclosure::Function(outer_reified))),
        );
        assert!(ir.is_reified_template_operation(
            IrEnclosure::Function(reified_copy),
            outer_parameter().ty(),
        ));
        assert!(!ir
            .is_reified_template_operation(IrEnclosure::Function(reified_copy), parameter().ty(),));

        let non_reified_copy = function(&mut ir, "ordinaryCaller$$inlined$checks$1");
        ir.specialized_functions.insert(
            non_reified_copy,
            specialized_lambda(template_lambda, Some(IrEnclosure::Function(non_reified))),
        );
        assert!(!ir.is_reified_template_operation(
            IrEnclosure::Function(non_reified_copy),
            outer_parameter().ty(),
        ));

        let unattached_copy = function(&mut ir, "unattached$$inlined$checks$1");
        ir.specialized_functions
            .insert(unattached_copy, specialized_lambda(template_lambda, None));
        assert!(!ir.is_reified_template_operation(
            IrEnclosure::Function(unattached_copy),
            outer_parameter().ty(),
        ));
    }

    #[test]
    fn a_specialized_anonymous_class_inside_a_reified_caller_is_only_that_callers_template() {
        let (mut ir, _, _, _) = template();
        let outer_reified = function(&mut ir, "outerReified");
        ir.signatures.insert(
            outer_reified,
            IrGenericSig {
                type_params: vec![outer_parameter()],
                params: Vec::new(),
                ret: Some(Ty::Boolean),
                supers: Vec::new(),
            },
        );
        let non_reified = function(&mut ir, "ordinaryCaller");
        let spec_class = |caller| crate::ir::IrSpecializedAnonymousClass {
            source: 0,
            order: 0,
            caller_declaration: crate::fir::DeclarationId::from_raw(1),
            caller,
            caller_is_default: false,
            caller_source_name: "caller".into(),
            inline_callee: crate::ir::IrInlineCallee::Module(crate::fir::CallableId::from_raw(0)),
            inline_callee_source_name: "checks".into(),
            inline_callee_default_entry: false,
            crossinline_operands: Vec::new(),
            parent: None,
            method_clones: Default::default(),
            bindings: Default::default(),
            reified_bindings: Default::default(),
            field_count: 0,
            property_count: 0,
            omitted_capture_fields: 0,
            constructor_parameters: Vec::new(),
            caller_property_uses: Vec::new(),
            pending_property_roots: Vec::new(),
        };

        ir.classes
            .push(crate::plugins::synthetic_class("ReifiedCallerObj"));
        let reified_class_id = (ir.classes.len() - 1) as ClassId;
        ir.specialized_anonymous_classes.insert(
            reified_class_id,
            spec_class(Some(IrEnclosure::Function(outer_reified))),
        );
        assert!(ir.is_reified_template_operation(
            IrEnclosure::Classifier(reified_class_id),
            outer_parameter().ty(),
        ));
        assert!(!ir.is_reified_template_operation(
            IrEnclosure::Classifier(reified_class_id),
            parameter().ty(),
        ));

        ir.classes
            .push(crate::plugins::synthetic_class("OrdinaryCallerObj"));
        let ordinary_class_id = (ir.classes.len() - 1) as ClassId;
        ir.specialized_anonymous_classes.insert(
            ordinary_class_id,
            spec_class(Some(IrEnclosure::Function(non_reified))),
        );
        assert!(!ir.is_reified_template_operation(
            IrEnclosure::Classifier(ordinary_class_id),
            outer_parameter().ty(),
        ));
    }
}
