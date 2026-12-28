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
        let formals = bindings.keys().cloned().collect::<Vec<_>>();
        let publish = |declared: Ty, checked: Ty| {
            let applied = crate::types::ty_subst_formals(declared, &formals, &bindings);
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
        // A source member keeps its declared result as its unerased physical one.
        let ret = publish(
            member.declared_ret.unwrap_or(member.physical_ret),
            signature.ret,
        );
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
}
