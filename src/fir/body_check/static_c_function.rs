//! The argument rule of `kotlinx.cinterop.staticCFunction`: a C-callable entry has no closure, so
//! kotlinc's frontend accepts only an unbound, non-capturing function or lambda.

use super::{BodyCheckFailure, BodyCheckFailureKind, BodyFirChecker};
use crate::ast::{Expr, ExprId};
use crate::diag::Span;
use crate::fir::{FirCallArgument, FirExprKind};

/// Whether the selected callable is a `kotlinx.cinterop.staticCFunction` declaration.
pub(super) fn is_static_c_function(callable: &crate::libraries::LibraryCallable) -> bool {
    callable.declaration_owner.is_some_and(|owner| {
        crate::libraries::DependencyCallableSignature {
            owner,
            name: &callable.name,
            kind: crate::libraries::ExternalCallableKind::TopLevel,
            parameters: &callable.params,
            result: callable.ret,
            declaration: None,
        }
        .has_static_c_function_shape()
    })
}

impl BodyFirChecker<'_> {
    /// Reject a capturing lambda, a bound callable reference, or any argument that is not written
    /// as a function literal or reference. `arguments` are the checked arguments of the selected
    /// call, `written` the source expressions they came from.
    pub(super) fn check_static_c_function_argument(
        &self,
        call: ExprId,
        written: &[ExprId],
        arguments: &[FirCallArgument],
    ) -> Result<(), BodyCheckFailure> {
        let ([argument], [FirCallArgument::Expression { value, .. }]) = (written, arguments) else {
            return Ok(());
        };
        let uses: Vec<(Span, Box<str>)> = match self.file.expr(*argument) {
            Expr::Lambda { .. } => {
                match self.body.expr(*value).map(|expression| &expression.kind) {
                    Some(FirExprKind::Lambda { body, .. }) => body.capture_uses().to_vec(),
                    _ => return Ok(()),
                }
            }
            Expr::CallableRef {
                receiver: Some(receiver),
                ..
            } => {
                let name = match self.file.expr(*receiver) {
                    Expr::Name(name) => name.as_str(),
                    _ => "<this>",
                };
                self.file
                    .expr_span(*receiver)
                    .map(|span| vec![(span, name.into())])
                    .unwrap_or_default()
            }
            Expr::CallableRef { receiver: None, .. } => return Ok(()),
            _ => Vec::new(),
        };
        if uses.is_empty() && matches!(self.file.expr(*argument), Expr::Lambda { .. }) {
            return Ok(());
        }
        Err(self.failure(
            self.file.expr_span(call),
            BodyCheckFailureKind::StaticCFunctionCaptures(uses.into_boxed_slice()),
        ))
    }
}
