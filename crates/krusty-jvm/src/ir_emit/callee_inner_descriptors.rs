//! Callee descriptors recorded for JVM `InnerClasses` mention retention.
//!
//! When kotlinc maps a generic callee signature for a call instruction, a parameter or return
//! position whose unsubstituted Kotlin type is a type parameter erases in bytecode to the type
//! parameter's upper bound without adding an `InnerClasses` entry for that bound, whereas concrete
//! nested classifiers in the signature (`CoroutineContext.Key`, non-generic `Elem`) are listed.

use krusty::backend::BackendCallableFact;
use krusty::ir::{Callee, ExprId, FunId, IrExpr, IrVirtualTarget};
use krusty::jvm::names::parse_method_descriptor;
use krusty::types::{Ty, TyKind};

use super::Emitter;

impl Emitter<'_> {
    /// Record an `InnerClasses` descriptor override on `member` when `expression` invokes a
    /// declaration whose unsubstituted parameter or return types include type parameters erased to
    /// nested classes in `descriptor`. Otherwise mark `member` as using its raw descriptor.
    pub(super) fn record_callee_inner_descriptor_for(
        &mut self,
        expression: ExprId,
        member: u16,
        descriptor: &str,
        dispatch_prefix: usize,
    ) {
        if let Some((params, ret)) = self.declared_callee_types(expression) {
            if let Some(inner) = callee_inner_descriptor(descriptor, &params, ret, dispatch_prefix)
            {
                self.cw.record_callee_inner_descriptor(member, &inner);
                return;
            }
        }
        self.cw.mark_member_raw_inner_descriptor(member);
    }

    fn declared_callee_types(&self, expression: ExprId) -> Option<(Vec<Ty>, Ty)> {
        match self.ir.expr(expression) {
            IrExpr::MethodCall { class, index, .. } => {
                let fid = *self
                    .ir
                    .classes
                    .get(*class as usize)?
                    .methods
                    .get(*index as usize)?;
                self.local_function_declared_types(fid)
            }
            IrExpr::Call { callee, .. } => match &**callee {
                Callee::Local { function: fid, .. }
                | Callee::ClassStatic { function: fid, .. }
                | Callee::LocalDefault(fid)
                | Callee::ClassStaticDefault { function: fid, .. } => {
                    self.local_function_declared_types(*fid)
                }
                Callee::Virtual { target, .. } => {
                    if let Some(
                        IrVirtualTarget::Function(
                            krusty::fir::ResolvedFunctionOverrideTarget::External(id),
                        )
                        | IrVirtualTarget::PropertyGetter(
                            krusty::fir::ResolvedPropertyOverrideTarget::External(id),
                        )
                        | IrVirtualTarget::PropertySetter(
                            krusty::fir::ResolvedPropertyOverrideTarget::External(id),
                        ),
                    ) = target
                    {
                        let callable = self.dependency_callables.callable(*id)?;
                        return Some(external_callable_declared_types(callable));
                    }
                    self.recorded_call_declared_types(expression)
                }
                _ => self.recorded_call_declared_types(expression),
            },
            _ => None,
        }
    }

    fn local_function_declared_types(&self, fid: FunId) -> Option<(Vec<Ty>, Ty)> {
        if let Some(sig) = self.ir.signatures.get(&fid) {
            let ret = sig.ret.or_else(|| {
                self.ir
                    .functions
                    .get(fid as usize)
                    .map(|function| function.ret)
            })?;
            return Some((sig.params.clone(), ret));
        }
        if let Some((params, ret)) = self.ir.member_semantic_sigs.get(&fid) {
            return Some((params.clone(), *ret));
        }
        None
    }

    fn recorded_call_declared_types(&self, expression: ExprId) -> Option<(Vec<Ty>, Ty)> {
        let params = self
            .ir
            .call_declared_params
            .get(&expression)
            .map(|params| params.to_vec())
            .unwrap_or_default();
        let ret = self
            .ir
            .call_declared_ret
            .get(&expression)
            .copied()
            .unwrap_or(Ty::Unit);
        (!params.is_empty() || self.ir.call_declared_ret.contains_key(&expression))
            .then_some((params, ret))
    }
}

fn external_callable_declared_types(callable: &BackendCallableFact) -> (Vec<Ty>, Ty) {
    if let Some(sig) = callable.generic_sig.as_deref() {
        return (
            sig.parameters_with_receiver(callable.context_count)
                .into_vec(),
            sig.ret,
        );
    }
    let params = callable
        .declared_params
        .as_deref()
        .unwrap_or(&callable.params)
        .to_vec();
    let ret = callable.declared_ret.unwrap_or(callable.ret);
    (params, ret)
}

fn is_type_parameter_slot(mut ty: Ty) -> bool {
    loop {
        match ty.kind() {
            TyKind::Nullable(inner) | TyKind::DefinitelyNotNull(inner) => ty = inner,
            TyKind::TyParam(..) => return true,
            _ => return false,
        }
    }
}

fn callee_inner_descriptor(
    descriptor: &str,
    params: &[Ty],
    ret: Ty,
    dispatch_prefix: usize,
) -> Option<String> {
    let (desc_params, desc_ret) = parse_method_descriptor(descriptor)?;
    let mut changed = false;
    let mut out = String::with_capacity(descriptor.len());
    out.push('(');
    for (index, param_desc) in desc_params.into_iter().enumerate() {
        let semantic_ty = index
            .checked_sub(dispatch_prefix)
            .and_then(|pos| params.get(pos))
            .copied();
        if semantic_ty.is_some_and(is_type_parameter_slot)
            && (param_desc.starts_with('L') || param_desc.starts_with('['))
            && param_desc != "Ljava/lang/Object;"
        {
            out.push_str("Ljava/lang/Object;");
            changed = true;
        } else {
            out.push_str(param_desc);
        }
    }
    out.push(')');
    if is_type_parameter_slot(ret)
        && (desc_ret.starts_with('L') || desc_ret.starts_with('['))
        && desc_ret != "Ljava/lang/Object;"
    {
        out.push_str("Ljava/lang/Object;");
        changed = true;
    } else {
        out.push_str(desc_ret);
    }
    changed.then_some(out)
}
