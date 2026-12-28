//! How a declining diagnostic names the construct or the call it declined.

use super::*;

/// What kind of callee a declined call has.
pub(super) fn callee_kind(callee: &Callee) -> &'static str {
    match callee {
        Callee::Local { .. } => "local",
        Callee::ClassStatic { .. }
        | Callee::ClassStaticWithDefaults { .. }
        | Callee::ClassStaticDefault { .. } => "class-static",
        Callee::LocalDefault(_) | Callee::LocalWithDefaults { .. } => "defaulted",
        Callee::Intrinsic { .. } => "intrinsic",
        Callee::CrossFile { .. } => "cross-file",
        Callee::Module { .. }
        | Callee::ModuleWithDefaults { .. }
        | Callee::ModuleDefaultEntry { .. }
        | Callee::ModuleConstructorDefaultEntry { .. } => "same-module",
        Callee::DependencySupportEntry { .. } => "dependency-support",
        Callee::External { .. } => "dependency",
        Callee::Static { .. } => "static",
        Callee::Virtual { .. } => "virtual",
        Callee::Super { .. } => "super",
        Callee::ValueClassAdapter { .. } => "value-class adapter",
        Callee::Special { .. } => "special",
    }
}

/// A short phrase naming the construct, for the declining diagnostic.
pub(super) fn describe(node: &IrExpr) -> String {
    // A CHECKED callable reference is one whose invocation common lowering did not turn into an
    // adapter, so the target is what says which piece of work it is. Reporting the node alone put
    // every one of them under one line of the backlog, which cannot be worked from.
    if let IrExpr::CallableReference(reference) = node {
        use krusty::ir::IrCallableReferenceTarget as Target;
        return match &reference.target {
            Target::Module(_) => {
                "a reference to a declaration of this file, kept as a reflection value".to_string()
            }
            Target::Constructor { .. } => "a reference to a CONSTRUCTOR".to_string(),
            Target::External { .. } => "a reference to a DEPENDENCY declaration".to_string(),
            Target::Classifier { .. } => {
                "a reference to a classifier's implicit member".to_string()
            }
            Target::Local { .. } => "a reference to a local declaration".to_string(),
            Target::FunctionValueConversion { .. } => {
                "a reference adapting another function value".to_string()
            }
            Target::FunctionInvoke => {
                "a reference to a function value's `invoke` declaration".to_string()
            }
            Target::Property(_) => "a property reference read as a function value".to_string(),
        };
    }
    // The first two identifiers, not one: `Checked(Call { … })` and `Checked(PropertyRead { … })`
    // are different pieces of work, and a backlog that lumps them together cannot be worked from.
    let debug = format!("{node:?}");
    let mut identifiers = debug
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|piece| !piece.is_empty());
    let head = identifiers.next().unwrap_or("expression");
    match (head, identifiers.next()) {
        ("Checked", Some(operation)) => format!("`Checked({operation})`"),
        _ => format!("`{head}`"),
    }
}
