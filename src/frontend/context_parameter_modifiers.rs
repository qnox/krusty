//! A modifier a context parameter cannot carry (`WRONG_MODIFIER_TARGET`).
//!
//! `vararg` is a modifier of value parameters: kotlinc rejects it on a context parameter and
//! names the target `context parameter`. The parser keeps a context clause's own modifiers on its
//! parameters, so the check reads them there and reports the exact `vararg` keyword.

use crate::ast::{Decl, File, Param};
use crate::diag::{names, DiagSink};

pub(super) fn check(file: &File, diagnostics: &mut DiagSink) {
    for &id in &file.decls {
        let context_parameters: &[Param] = match file.decl(id) {
            Decl::Fun(function) => {
                &function.params[..function.context_count.min(function.params.len())]
            }
            Decl::Property(property) => &property.context_params,
            _ => continue,
        };
        for parameter in context_parameters {
            if let Some(span) = parameter.vararg_span {
                diagnostics.error_named(
                    span,
                    names::WRONG_MODIFIER_TARGET,
                    "Modifier 'vararg' is not applicable to 'context parameter'.",
                );
            }
        }
    }
}
