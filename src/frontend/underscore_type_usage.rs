//! kotlinc's `UNDERSCORE_USAGE_WITHOUT_BACKTICKS` on a type reference to a type parameter named
//! with underscores only.
//!
//! kotlinc reports the use where a declaration's signature mentions the type parameter: a
//! function's or constructor's parameter, receiver and result types, a type parameter's upper
//! bounds, and a type alias's target. It descends into type arguments but not into a function
//! type's parts, and it does not check a `vararg` parameter or a property's declared type. The
//! parser records which references were written without back-ticks.

use crate::ast::{ClassDecl, Decl, File, FunDecl, Param, TypeRef};
use crate::diag::DiagSink;

/// The underscores-only type parameters a signature sees. A type reference binds to the type
/// parameter of its name before any classifier, as the resolver orders them, so a reference
/// spelled like one of them (`_`, `__`, ...) denotes it.
struct Scope<'a> {
    underscore_parameters: Vec<&'a str>,
}

impl<'a> Scope<'a> {
    fn new(outer: &Scope<'a>, declared: &'a [String]) -> Self {
        let mut underscore_parameters = outer.underscore_parameters.clone();
        underscore_parameters.extend(
            declared
                .iter()
                .map(String::as_str)
                .filter(|name| name.bytes().all(|byte| byte == b'_')),
        );
        Self {
            underscore_parameters,
        }
    }

    fn binds(&self, name: &str) -> bool {
        self.underscore_parameters.contains(&name)
    }
}

pub(super) fn check(file: &File, diagnostics: &mut DiagSink) {
    let file_scope = Scope {
        underscore_parameters: Vec::new(),
    };
    let mut report = |reference: &TypeRef, scope: &Scope| {
        visit(reference, scope, file, diagnostics);
    };
    for alias in &file.type_alias_decls {
        report(&alias.target, &Scope::new(&file_scope, &alias.type_params));
    }
    for declaration in &file.decl_arena {
        match declaration {
            Decl::Fun(function) => function_signature(function, &file_scope, &mut report),
            Decl::Property(_) => {}
            Decl::Class(class) => class_signature(class, &file_scope, &mut report),
        }
    }
}

fn class_signature(class: &ClassDecl, outer: &Scope, report: &mut impl FnMut(&TypeRef, &Scope)) {
    let scope = Scope::new(outer, class.type_params());
    for (_, bound) in class.type_param_bounds() {
        report(bound, &scope);
    }
    for property in &class.props {
        parameter(&property.ty, property.is_vararg, &scope, report);
    }
    for constructor in &class.secondary_ctors {
        parameters(&constructor.params, &scope, report);
    }
    for function in &class.methods {
        function_signature(function, &scope, report);
    }
}

fn function_signature(
    function: &FunDecl,
    outer: &Scope,
    report: &mut impl FnMut(&TypeRef, &Scope),
) {
    let scope = Scope::new(outer, &function.type_params);
    parameters(&function.params, &scope, report);
    for reference in function.receiver.iter().chain(function.ret.iter()) {
        report(reference, &scope);
    }
    for (_, bound) in &function.type_param_bounds {
        report(bound, &scope);
    }
}

fn parameters(parameters: &[Param], scope: &Scope, report: &mut impl FnMut(&TypeRef, &Scope)) {
    for declared in parameters {
        parameter(&declared.ty, declared.is_vararg, scope, report);
    }
}

fn parameter(
    reference: &TypeRef,
    is_vararg: bool,
    scope: &Scope,
    report: &mut impl FnMut(&TypeRef, &Scope),
) {
    if !is_vararg {
        report(reference, scope);
    }
}

fn visit(reference: &TypeRef, scope: &Scope, file: &File, diagnostics: &mut DiagSink) {
    if reference.is_function_type_syntax() {
        return;
    }
    if scope.binds(&reference.name)
        && file
            .unescaped_underscore_names
            .contains_declaration(reference.span.lo)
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
