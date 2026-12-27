//! A modifier a context parameter cannot carry (`WRONG_MODIFIER_TARGET`).
//!
//! `vararg` is a modifier of value parameters: kotlinc rejects it on a context parameter and
//! names the target `context parameter`. The parser keeps a context clause's own modifiers on its
//! parameters, so the check reads them there and reports the exact `vararg` keyword. Every
//! declaration that can carry a context clause is read from the arenas that own it: top-level
//! functions and properties, the members of every class body (companions, enum entry bodies and
//! local classes included), and local functions.

use crate::ast::{Decl, File, FunDecl, Param, PropDecl, Stmt};
use crate::diag::{names, DiagSink};

pub(super) fn check(file: &File, diagnostics: &mut DiagSink) {
    let functions = file
        .decl_arena
        .iter()
        .flat_map(|declaration| match declaration {
            Decl::Fun(function) => std::slice::from_ref(function),
            Decl::Class(class) => class.methods.as_slice(),
            _ => &[],
        })
        .chain(file.decl_arena.iter().flat_map(entry_methods))
        .chain(
            file.stmt_arena
                .iter()
                .filter_map(|statement| match statement {
                    Stmt::LocalFun(function) => Some(function),
                    _ => None,
                }),
        );
    let properties = file
        .decl_arena
        .iter()
        .flat_map(|declaration| match declaration {
            Decl::Property(property) => std::slice::from_ref(property),
            Decl::Class(class) => class.body_props.as_slice(),
            _ => &[],
        })
        .chain(file.decl_arena.iter().flat_map(entry_properties));
    let context_parameters = functions
        .map(context_parameters_of_function)
        .chain(properties.map(|property| property.context_params.as_slice()));
    let mut reported = Vec::new();
    for parameter in context_parameters.flatten() {
        if let Some(span) = parameter.vararg_span {
            reported.push(span);
        }
    }
    reported.sort_by_key(|span| span.lo);
    for span in reported {
        diagnostics.error_named(
            span,
            names::WRONG_MODIFIER_TARGET,
            "Modifier 'vararg' is not applicable to 'context parameter'.",
        );
    }
}

/// The functions the bodies of a class's enum entries declare.
fn entry_methods(declaration: &Decl) -> impl Iterator<Item = &FunDecl> {
    let entries = match declaration {
        Decl::Class(class) => class.enum_entries.as_slice(),
        _ => &[],
    };
    entries.iter().flat_map(|entry| entry.methods.iter())
}

/// The properties the bodies of a class's enum entries declare.
fn entry_properties(declaration: &Decl) -> impl Iterator<Item = &PropDecl> {
    let entries = match declaration {
        Decl::Class(class) => class.enum_entries.as_slice(),
        _ => &[],
    };
    entries.iter().flat_map(|entry| entry.props.iter())
}

fn context_parameters_of_function(function: &FunDecl) -> &[Param] {
    &function.params[..function.context_count.min(function.params.len())]
}
