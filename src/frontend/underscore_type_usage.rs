//! kotlinc's `UNDERSCORE_USAGE_WITHOUT_BACKTICKS` on a type reference to a type parameter named
//! with underscores only.
//!
//! kotlinc reports the use where a declaration's signature mentions the type parameter: a function's
//! or constructor's parameter, receiver and result types, a type parameter's upper bounds, and a type alias's
//! target. It descends into type arguments but not into a function type's parts, and it does not
//! check a `vararg` parameter or a property's declared type. The parser
//! records which references were written without back-ticks.

use crate::ast::{ClassDecl, Decl, File, FunDecl, Param, TypeRef};
use crate::diag::DiagSink;

/// The type parameters a signature can see, by whether one is named with underscores only.
struct Scope {
    declares_underscore: bool,
}

pub(super) fn check(file: &File, diagnostics: &mut DiagSink) {
    let underscore = |names: &[String]| names.iter().any(|name| name.bytes().all(|b| b == b'_'));
    let mut report = |reference: &TypeRef, scope: &Scope| {
        visit(reference, scope, file, diagnostics);
    };
    for alias in &file.type_alias_decls {
        let scope = Scope {
            declares_underscore: underscore(&alias.type_params),
        };
        report(&alias.target, &scope);
    }
    for declaration in &file.decl_arena {
        match declaration {
            Decl::Fun(function) => {
                let scope = Scope {
                    declares_underscore: underscore(&function.type_params),
                };
                function_signature(function, &scope, &mut report);
            }
            Decl::Property(_) => {}
            Decl::Class(class) => class_signature(class, &mut report),
        }
    }
}

fn class_signature(class: &ClassDecl, report: &mut impl FnMut(&TypeRef, &Scope)) {
    let class_scope = Scope {
        declares_underscore: class
            .type_params()
            .iter()
            .any(|name| name.bytes().all(|b| b == b'_')),
    };
    for (_, bound) in class.type_param_bounds() {
        report(bound, &class_scope);
    }
    for property in &class.props {
        if !property.is_vararg {
            report(&property.ty, &class_scope);
        }
    }
    for constructor in &class.secondary_ctors {
        parameters(&constructor.params, 0, &class_scope, report);
    }
    for function in &class.methods {
        let scope = Scope {
            declares_underscore: class_scope.declares_underscore
                || function
                    .type_params
                    .iter()
                    .any(|name| name.bytes().all(|b| b == b'_')),
        };
        function_signature(function, &scope, report);
    }
}

fn function_signature(
    function: &FunDecl,
    scope: &Scope,
    report: &mut impl FnMut(&TypeRef, &Scope),
) {
    parameters(&function.params, function.context_count, scope, report);
    if let Some(receiver) = &function.receiver {
        report(receiver, scope);
    }
    if let Some(result) = &function.ret {
        report(result, scope);
    }
    for (_, bound) in &function.type_param_bounds {
        report(bound, scope);
    }
}

fn parameters(
    parameters: &[Param],
    context_count: usize,
    scope: &Scope,
    report: &mut impl FnMut(&TypeRef, &Scope),
) {
    let _ = context_count;
    for parameter in parameters.iter().filter(|parameter| !parameter.is_vararg) {
        report(&parameter.ty, scope);
    }
}

fn visit(reference: &TypeRef, scope: &Scope, file: &File, diagnostics: &mut DiagSink) {
    if reference.is_function_type_syntax() {
        return;
    }
    if scope.declares_underscore
        && reference.name == "_"
        && file
            .unescaped_underscore_type_references
            .contains(&reference.span.lo)
    {
        diagnostics.report_error(
            reference.span,
            crate::diagnostic_wording::underscore_usage_without_backticks(),
        );
    }
    for argument in &reference.targs {
        visit(argument, scope, file, diagnostics);
    }
}
