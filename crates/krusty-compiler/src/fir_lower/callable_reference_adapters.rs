//! Shared creation and registration of callable-reference adapter functions.

use crate::ir::{ExprId, FunId, IrFunction};
use crate::types::{stored_value_ty, FnSig, Ty, Visibility};

use super::BodyLowering;

/// Shape of a callable-reference adapter function before its parameters are laid out.
pub(super) struct CallableReferenceAdapterSpec<'a> {
    pub(super) prefix: &'a str,
    pub(super) captures: Vec<Ty>,
    pub(super) params: &'a [Ty],
    pub(super) ret: Ty,
    pub(super) suspend: bool,
    pub(super) body: ExprId,
}

impl<'a> CallableReferenceAdapterSpec<'a> {
    /// Adapter specification derived directly from a callable reference's function signature.
    pub(super) fn from_signature(
        prefix: &'a str,
        captures: Vec<Ty>,
        signature: &'a FnSig,
        body: ExprId,
    ) -> Self {
        Self {
            prefix,
            captures,
            params: &signature.params,
            ret: signature.ret,
            suspend: signature.suspend,
            body,
        }
    }
}

/// Registered adapter function along with the functional-interface arity including any continuation.
pub(super) struct RegisteredCallableReferenceAdapter {
    pub(super) function: FunId,
    pub(super) lambda_arity: Option<u8>,
}

impl BodyLowering<'_> {
    /// Create and register a private static adapter function for a callable reference, marking it
    /// as suspend when its reference signature is suspend.
    pub(super) fn add_callable_reference_adapter(
        &mut self,
        spec: CallableReferenceAdapterSpec<'_>,
    ) -> RegisteredCallableReferenceAdapter {
        let mut params = spec.captures;
        params.extend(spec.params.iter().copied());
        let function = self.ir.add_fun(IrFunction {
            name: format!(
                "{}_{}_{}",
                spec.prefix,
                self.body.owner().raw(),
                self.ir.functions.len()
            ),
            params,
            ret: stored_value_ty(spec.ret),
            body: Some(spec.body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        if spec.suspend {
            self.ir.suspend_funs.push(function);
        }
        self.ir.set_method_visibility(function, Visibility::Private);
        let lambda_arity = spec
            .params
            .len()
            .checked_add(usize::from(spec.suspend))
            .and_then(|arity| u8::try_from(arity).ok());
        RegisteredCallableReferenceAdapter {
            function,
            lambda_arity,
        }
    }
}
