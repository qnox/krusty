//! The function type a callable reference declares, separate from a type a previous expected
//! instantiation adapted it to.

use super::*;

impl TypeInfo {
    pub fn callable_reference_type(&self, e: ExprId) -> Option<Ty> {
        self.callable_reference_types
            .get(&e)
            .copied()
            .or_else(|| self.ty(e).is_fun().then(|| self.ty(e)))
    }

    /// The function type a member reference on a star-projected receiver is realized with: its
    /// input positions carry the star's upper bound where the checked type reads `Nothing`.
    pub fn callable_reference_realized_type(&self, e: ExprId) -> Option<Ty> {
        self.callable_reference_realized_types
            .get(&e)
            .copied()
            .or_else(|| self.callable_reference_type(e))
    }
}

impl<'a> Checker<'a> {
    /// The function type each member reference on a star-projected receiver is realized with.
    /// The checked type reads a star in an input position as `Nothing`, which admits no value;
    /// the realized carrier takes the value the declaration's parameter holds, which is the
    /// star's upper bound, as kotlinc's IR approximates the capture (`Box<*>::bar` is invoked
    /// with `Any?`).
    pub(super) fn callable_reference_realized_types(&self) -> HashMap<ExprId, Ty> {
        self.callable_reference_types
            .iter()
            .filter_map(|(&expression, &function)| {
                let ExprLowering::CallableReference {
                    binding,
                    target: CallableReferenceTarget::Member { receiver, member },
                } = self.expr_lowers.get(&expression)?
                else {
                    return None;
                };
                let realized = self.realized_member_reference_type(
                    function.non_null(),
                    matches!(binding, CallableReferenceBinding::Unbound),
                    *receiver,
                    member,
                )?;
                Some((expression, realized.approximate_lambda_captures()))
            })
            .collect()
    }

    fn realized_member_reference_type(
        &self,
        function: Ty,
        unbound: bool,
        receiver: Ty,
        member: &crate::libraries::LibraryMember,
    ) -> Option<Ty> {
        let TyKind::Fun(signature) = function.kind() else {
            return None;
        };
        let declared = member.declared_params.as_deref().unwrap_or_default();
        if declared.len() != member.params.len() {
            return None;
        }
        // The receiver's projected arguments are captured, the declaration is read through the
        // captures, and each parameter and the result publish them: a parameter `T` takes `Any?`,
        // an `Inv<T>` takes `Inv<out Any?>`, an `In<T>` takes `In<Nothing>`.
        let source = self.fed_source();
        let captured =
            receiver_capture::projection_capture::CallCaptures::new(&source).operand(receiver);
        if captured == receiver {
            return None;
        }
        let bindings = self.member_receiver_type_bindings(captured, member);
        // A source member keeps its declared result as its unerased physical one.
        let declared_ret = member.declared_ret.unwrap_or(member.physical_ret);
        let publish = |declared: Ty, checked: Ty| {
            let applied = reapply_receiver_arguments(declared, checked, &bindings);
            if applied.mentions_capture() {
                applied.approximate_published_captures(&|classifier, index| {
                    crate::assignable::TypeOracle::type_param_variance(self, classifier, index)
                })
            } else {
                checked
            }
        };
        let first = usize::from(unbound);
        let mut params = signature.params.clone();
        for (index, &declared) in declared.iter().enumerate() {
            let slot = params.get_mut(first + index)?;
            *slot = publish(declared, *slot);
        }
        let ret = publish(declared_ret, signature.ret);
        (params != signature.params || ret != signature.ret)
            .then(|| signature.with_components(params, ret))
    }

    /// The referenced callable's own function type, not the type a previous expected
    /// instantiation adapted it to.
    pub(super) fn declared_callable_reference_function_type(
        &self,
        expression: ExprId,
    ) -> Option<Ty> {
        match self.expr_lowers.get(&expression)? {
            ExprLowering::CallableReference { binding, target }
            | ExprLowering::AdaptedCallableReference {
                binding, target, ..
            } => self.callable_reference_target_function_type(binding, target),
            ExprLowering::TopLevelFunctionRef(reference) => Some(if reference.target.suspend {
                Ty::fun_suspend(reference.target.params.clone(), reference.target.ret)
            } else {
                Ty::fun(reference.target.params.clone(), reference.target.ret)
            }),
            _ => None,
        }
    }

    pub(super) fn callable_reference_target_function_type(
        &self,
        binding: &CallableReferenceBinding,
        target: &CallableReferenceTarget,
    ) -> Option<Ty> {
        match target {
            CallableReferenceTarget::Classifier(member) => Some(if member.suspend() {
                Ty::fun_suspend(member.params.clone(), member.ret)
            } else {
                Ty::fun(member.params.clone(), member.ret)
            }),
            CallableReferenceTarget::ClassifierProperty { property, .. } => {
                Some(Ty::fun(Vec::new(), property.ty))
            }
            CallableReferenceTarget::Property(property) => {
                let unbound = matches!(binding, CallableReferenceBinding::Unbound);
                let extension = property.extension_facade.is_some();
                let params = if unbound {
                    vec![property.reflection_owner]
                } else {
                    Vec::new()
                };
                // An unbound extension-property reference has the same receiver-function
                // callable view as an unbound extension-function reference. Its nominal API
                // remains `KProperty1<Receiver, Value>`, but a functional expectation such as
                // `Receiver.() -> Value` consumes this exact receiver-bearing shape. Ordinary
                // member properties stay plain `(Receiver) -> Value` function values.
                Some(Ty::fun_with_shape(
                    params,
                    property.prop_ty,
                    0,
                    unbound && extension,
                    false,
                ))
            }
            CallableReferenceTarget::TopLevelProperty(property) => {
                Some(Ty::fun(Vec::new(), property.ty))
            }
            CallableReferenceTarget::Member { receiver, member } => {
                let mut params = Vec::new();
                if matches!(binding, CallableReferenceBinding::Unbound) {
                    params.push(*receiver);
                }
                params.extend(member.params.iter().copied());
                Some(if member.suspend() {
                    Ty::fun_suspend(params, member.ret)
                } else {
                    Ty::fun(params, member.ret)
                })
            }
            CallableReferenceTarget::Extension { callable, .. } => {
                let unbound = matches!(binding, CallableReferenceBinding::Unbound);
                let params = if !unbound {
                    callable.params.get(1..).unwrap_or_default().to_vec()
                } else {
                    callable.params.clone()
                };
                Some(Ty::fun_with_shape(
                    params,
                    callable.ret,
                    0,
                    unbound,
                    callable.suspend,
                ))
            }
        }
    }

    /// An explicitly expected callable-reference reflection type. The exact function signature is
    /// retained separately, so invocation and function-parameter matching never reconstruct arity or
    /// parameter types from this nominal classifier.
    pub(super) fn expected_callable_reference_type(
        &self,
        function_type: Ty,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        let TyKind::Fun(signature) = function_type.kind() else {
            return None;
        };
        let expected = expected?.non_null();
        let mut declared_arguments = signature.params.to_vec();
        declared_arguments.push(signature.ret);
        if expected.type_args() != declared_arguments {
            return None;
        }

        let source = self.fed_source();
        let mut pending = std::collections::VecDeque::from([expected]);
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some(current) = pending.pop_front() {
            let internal = current.obj_internal()?;
            if !seen.insert(internal) {
                continue;
            }
            if internal.matches(crate::types::KFUNCTION_INTERNAL)
                || internal.matches("kotlin/reflect/KProperty")
            {
                return Some(expected);
            }
            pending.extend(crate::symbol_resolver::direct_supertypes(&source, current));
        }
        None
    }

    /// Whether the reference `expression` of type `function_type` is an unadapted function
    /// reference: the reflective object itself, which a function-typed expectation does not retype.
    pub(super) fn is_reflective_value(
        &self,
        expression: ExprId,
        function_type: Option<Ty>,
    ) -> bool {
        let unadapted = match self.expr_lowers.get(&expression) {
            Some(ExprLowering::CallableReference { target, .. }) => match target {
                CallableReferenceTarget::Classifier(_)
                | CallableReferenceTarget::Extension { .. }
                | CallableReferenceTarget::Member { .. }
                | CallableReferenceTarget::TopLevelProperty(_) => true,
                // A property reference passed on as a function value is retyped so an inline
                // callee can splice its accessor. Only a lambda's result keeps the reflective object.
                CallableReferenceTarget::Property(property) => {
                    property.extension_facade.is_none()
                        && self.lambda_returns.bounded_tails.contains(&expression)
                }
                CallableReferenceTarget::ClassifierProperty { .. } => false,
            },
            Some(ExprLowering::TopLevelFunctionRef(_)) => true,
            _ => false,
        };
        unadapted
            && function_type
                .is_some_and(|function| matches!(function.non_null().kind(), TyKind::Fun(_)))
    }

    /// The type a reflective reference has where its reflection classifier is expected. Inference
    /// binds a type parameter to the reference's own type, while the argument is still measured by
    /// the function type it declares.
    pub(super) fn reflective_reference_for_expected(
        &self,
        expression: ExprId,
        nominal: Ty,
        expected: Ty,
    ) -> Option<Ty> {
        self.reflective_callable_references
            .contains(&expression)
            .then(|| self.expected_callable_reference_type(nominal, Some(expected)))
            .flatten()
    }
}

/// `checked`, a selected member's parameter or result type, with the receiver's arguments put back
/// wherever `declared` names one of its class's type parameters. Everything else is already
/// instantiated in `checked`, including the method's own type arguments.
fn reapply_receiver_arguments(
    declared: Ty,
    checked: Ty,
    receiver: &crate::symbol_resolver::GSigBinds,
) -> Ty {
    let apply = |declared, checked| reapply_receiver_arguments(declared, checked, receiver);
    match (declared.kind(), checked.kind()) {
        (TyKind::TyParam(name, _) | TyKind::Var(name, _), _) => {
            receiver.get(name.as_str()).copied().unwrap_or(checked)
        }
        (TyKind::Nullable(inner), _) => Ty::nullable(apply(inner, checked.non_null())),
        (TyKind::DefinitelyNotNull(inner), _) => apply(inner, checked).definitely_non_null(),
        (TyKind::Obj(classifier, declared), TyKind::Obj(applied, arguments))
            if classifier == applied && declared.len() == arguments.len() =>
        {
            let arguments = declared
                .iter()
                .zip(arguments)
                .map(|(&declared, &checked)| apply(declared, checked))
                .collect::<Vec<_>>();
            Ty::obj_args_name(classifier, &arguments)
        }
        (TyKind::InProjection(declared), TyKind::InProjection(checked)) => {
            Ty::in_projection(apply(declared, checked))
        }
        (TyKind::OutProjection(declared), TyKind::OutProjection(checked)) => {
            Ty::out_projection(apply(declared, checked))
        }
        (TyKind::Fun(declared), TyKind::Fun(signature))
            if declared.params.len() == signature.params.len() =>
        {
            let params = declared
                .params
                .iter()
                .zip(&signature.params)
                .map(|(&declared, &checked)| apply(declared, checked))
                .collect();
            signature.with_components(params, apply(declared.ret, signature.ret))
        }
        _ => checked,
    }
}
