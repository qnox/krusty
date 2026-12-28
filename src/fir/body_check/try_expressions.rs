//! Checked-FIR publication for `try` expressions: each catch clause binds its parameter in a scope
//! of its own, and keeps its `catch` keyword's line for the handler's entry.

use crate::fx_hash::HashMap;

use crate::ast::{CatchClause, ExprId};
use crate::fir::FirCatch;
use crate::types::TyKind;

use super::{BodyCheckFailure, BodyCheckFailureKind, BodyFirChecker, FirExprKind};

impl BodyFirChecker<'_> {
    pub(super) fn try_expression(
        &mut self,
        body: ExprId,
        catches: &[CatchClause],
        finally: Option<ExprId>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let body = self.expression(body)?;
        let mut checked_catches = Vec::with_capacity(catches.len());
        for catch in catches {
            let parameter_ty = self.info.resolved_type(&catch.ty).ok_or_else(|| {
                self.failure(
                    Some(catch.ty.span),
                    BodyCheckFailureKind::UnresolvedTypeSyntax,
                )
            })?;
            // A clause tests a class. `catch (e: E & Any)` takes it from `E`'s bound, which the
            // intersection's compact face carries.
            let parameter_ty = match parameter_ty.kind() {
                TyKind::DefinitelyNotNull(parameter) => parameter.definitely_non_null(),
                _ => parameter_ty,
            };
            self.scopes.push(HashMap::default());
            self.delegate_scopes.push(HashMap::default());
            let parameter_ty = self.resolved_type(catch.ty.span, parameter_ty)?;
            // An underscore declares no name: nothing in the body can refer to it.
            let parameter = if catch.unused {
                self.allocate_local()
            } else {
                self.bind_local(&catch.name, parameter_ty)
            };
            let checked_body = self.expression(catch.body);
            self.delegate_scopes.pop();
            self.scopes.pop();
            checked_catches.push(FirCatch {
                origin: self.origins.source(self.source, catch.param_span),
                parameter,
                parameter_ty,
                unused: catch.unused,
                body: checked_body?,
                debug_line: catch.line,
            });
        }
        Ok(FirExprKind::Try {
            body,
            catches: checked_catches.into_boxed_slice(),
            finally: finally
                .map(|finally| self.expression(finally))
                .transpose()?,
        })
    }
}
