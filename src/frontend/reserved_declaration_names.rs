//! kotlinc's `UNDERSCORE_IS_RESERVED` on the name a declaration introduces.
//!
//! A classifier, type alias, function or property named with underscores only (`_`, `__`) and
//! without back-ticks is rejected at its name. The parser records that syntax fact on the name's
//! position; a local variable's, lambda's or destructuring's bare `_` is an unused binding instead
//! and is not checked here.

use crate::ast::{ClassDecl, Decl, File, Param};
use crate::diag::{DiagSink, Span};

pub(super) fn check(file: &File, diagnostics: &mut DiagSink) {
    for parameter in file.unescaped_underscore_names.type_parameters() {
        diagnostics.report_error(
            *parameter,
            crate::diagnostic_wording::underscore_is_reserved(),
        );
    }
    let mut report = |name: Span| {
        if file
            .unescaped_underscore_names
            .contains_declaration(name.lo)
        {
            diagnostics.report_error(name, crate::diagnostic_wording::underscore_is_reserved());
        }
    };
    for alias in &file.type_alias_decls {
        report(alias.name_span);
    }
    for declaration in &file.decl_arena {
        match declaration {
            Decl::Fun(function) => {
                report(function.name_span);
                function_parameters(&function.params, function.context_count, &mut report);
            }
            Decl::Property(property) => report(property.name_span),
            Decl::Class(class) => class_members(class, &mut report),
        }
    }
}

/// The value parameters a function or constructor declares, after its `context_count` leading
/// context parameters: `context(_: T)` is how kotlinc spells an unnamed context parameter.
fn function_parameters(parameters: &[Param], context_count: usize, report: &mut impl FnMut(Span)) {
    for name in parameters
        .iter()
        .skip(context_count)
        .filter_map(|parameter| parameter.name_span)
    {
        report(name);
    }
}

fn class_members(class: &ClassDecl, report: &mut impl FnMut(Span)) {
    report(class.name_span);
    for property in &class.props {
        report(property.span);
    }
    for constructor in &class.secondary_ctors {
        function_parameters(&constructor.params, 0, report);
    }
    for alias in &class.type_aliases {
        report(alias.name_span);
    }
    for function in class
        .methods
        .iter()
        .chain(class.enum_entries.iter().flat_map(|entry| &entry.methods))
    {
        report(function.name_span);
        function_parameters(&function.params, function.context_count, report);
    }
    for property in class
        .body_props
        .iter()
        .chain(class.enum_entries.iter().flat_map(|entry| &entry.props))
    {
        report(property.name_span);
    }
}
