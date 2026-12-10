//! The function type a callable reference declares, separate from a type a previous expected
//! instantiation adapted it to.

use super::*;

impl<'a> Checker<'a> {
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
