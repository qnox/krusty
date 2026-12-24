//! The function type a callable reference declares, separate from a type a previous expected
//! instantiation adapted it to.

use super::*;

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
                Some((expression, realized))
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
        let declared = member.declared_params.as_deref()?;
        if declared.len() != member.params.len() {
            return None;
        }
        let bindings = self.member_receiver_type_bindings(receiver, member);
        let first = usize::from(unbound);
        let mut changed = false;
        let mut params = signature.params.clone();
        for (index, declared) in declared.iter().enumerate() {
            let slot = params.get_mut(first + index)?;
            let (TyKind::TyParam(name, _) | TyKind::Var(name, _)) = declared.kind() else {
                continue;
            };
            if let Some(star) = bindings.get(name.as_str()) {
                if let TyKind::StarProjection(bound) = star.kind() {
                    if *slot == Ty::Nothing {
                        *slot = bound;
                        changed = true;
                    }
                }
            }
        }
        changed.then(|| signature.with_components(params, signature.ret))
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

impl TypeInfo {
    pub fn callable_reference_type(&self, e: ExprId) -> Option<Ty> {
        self.callable_reference_types
            .get(&e)
            .copied()
            .or_else(|| self.ty(e).is_fun().then(|| self.ty(e)))
    }

    /// The function type a reference's carrier is realized with: its checked type unless the
    /// checker recorded another for a star-projected receiver.
    pub fn callable_reference_realized_type(&self, e: ExprId) -> Option<Ty> {
        self.callable_reference_realized_types
            .get(&e)
            .copied()
            .or_else(|| self.callable_reference_type(e))
    }

    pub fn callable_reference_is_reflective(&self, e: ExprId) -> bool {
        self.reflective_callable_references.contains(&e)
    }
}
