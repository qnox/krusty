//! Whether a file's IR is ready for JVM emission: every type and callee the emitter consumes has
//! been realized, and no checked operation, plugin placeholder or local delegate access remains.

use crate::ir::{Callee, IrExpr, IrFile};
use crate::types::Ty;
use crate::types::TyKind;

/// Whether every node the JVM emitter consumes has been realized.
pub fn jvm_can_emit(ir: &IrFile) -> bool {
    first_residual(ir).is_none()
}

/// The diagnostic for a file the JVM emitter must decline, or `None` when it can be emitted. A
/// declined file also traces every residual node.
pub fn decline_reason(ir: &IrFile) -> Option<String> {
    let residual = first_residual(ir)?;
    trace_residual_nodes(ir);
    Some(format!(
        "krusty: JVM emission declined the file: {residual}"
    ))
}

/// The first thing that keeps the file from being emitted, described for a diagnostic: a node
/// kind the JVM never emits (and which pass was meant to consume it), or a type or callee shape no
/// realization pass resolved. The text names IR constructs only, never source spellings.
pub fn first_residual(ir: &IrFile) -> Option<String> {
    fn ty_ok(t: &Ty) -> bool {
        match t.non_null().kind() {
            TyKind::Fun(s) => s.params.iter().all(ty_ok) && ty_ok(&s.ret),
            TyKind::Obj(_, type_args) => type_args.iter().all(ty_ok),
            _ => true,
        }
    }
    fn callee_residual(callee: &Callee) -> Option<&'static str> {
        match callee {
            Callee::Static { .. } | Callee::Special { .. } => None,
            // Realized into `Callee::Static`/`Callee::Virtual` by the value-class lowering.
            Callee::ValueClassAdapter { .. } => Some("a value-class adapter call"),
            // Realized into `Callee::Special` before emission.
            Callee::Super { params, ret, .. } => (!(params.iter().all(ty_ok) && ty_ok(ret)))
                .then_some("a super call with an unrealized type"),
            // A user (sibling-file) method carries `Ty`s; a classpath one a descriptor string.
            Callee::Virtual { params, .. } => match params {
                Some((ps, ret)) => (!(ps.iter().all(ty_ok) && ty_ok(ret)))
                    .then_some("a virtual call with an unrealized type"),
                None => None,
            },
            Callee::CrossFile { params, ret, .. } => (!(params.iter().all(ty_ok) && ty_ok(ret)))
                .then_some("a cross-file call with an unrealized type"),
            Callee::GeneratedStatic { params, ret, .. } => (!(params.iter().all(ty_ok)
                && ty_ok(ret)))
            .then_some("a generated static call with an unrealized type"),
            // The JVM realizes defaults through its `$default` methods and never runs the shared
            // default-argument lowering that builds a module default entry.
            Callee::Module { .. } => Some("an unrealized module call"),
            Callee::ModuleDefaultEntry { .. } => Some("a module default-entry call"),
            Callee::ModuleConstructorDefaultEntry { .. } => {
                Some("a module constructor default-entry call")
            }
            Callee::DependencySupportEntry { .. } => Some("a dependency support entry call"),
            Callee::ModuleWithDefaults { .. } => Some("a module call with unlowered defaults"),
            Callee::LocalWithDefaults { .. } => Some("a local call with unlowered defaults"),
            Callee::ClassStaticWithDefaults { .. } => {
                Some("a class-static call with unlowered defaults")
            }
            Callee::External { .. } => Some("an unrealized external call"),
            Callee::Local { .. }
            | Callee::LocalDefault(_)
            | Callee::ClassStatic { .. }
            | Callee::ClassStaticDefault { .. }
            | Callee::Intrinsic { .. } => None,
        }
    }
    if ir
        .functions
        .iter()
        .any(|f| !ty_ok(&f.ret) || !f.params.iter().all(ty_ok))
    {
        return Some("a function with an unrealized type in its signature".into());
    }
    if ir.statics.iter().any(|s| !ty_ok(&s.ty)) {
        return Some("a static with an unrealized type".into());
    }
    ir.exprs.iter().find_map(|e| {
        let what: String = match e {
            IrExpr::Variable { ty, .. } if !ty_ok(ty) => "a local with an unrealized type".into(),
            IrExpr::Call { callee, .. } => callee_residual(callee)?.into(),
            // Every other checked operation must have been consumed by its JVM realization pass.
            IrExpr::Checked(_) => "a checked operation no realization pass consumed".into(),
            // A plugin placeholder that reached emit means its owning plugin didn't run (or couldn't
            // specialize it) — decline the file rather than miscompile (the node has no JVM lowering).
            IrExpr::PluginPlaceholder { plugin, kind, .. } => {
                format!("an unspecialized `{plugin}` plugin placeholder `{kind}`")
            }
            IrExpr::LocalDelegateAccess(_) => "a local delegated-property access".into(),
            // Built only by the shared default-argument lowering, which the JVM does not run.
            IrExpr::AbsentArgument { .. } => "an absent default-argument operand".into(),
            _ => return None,
        };
        Some(what)
    })
}

/// Name the residual nodes that made [`jvm_can_emit`] decline the file.
pub fn trace_residual_nodes(ir: &IrFile) {
    crate::trace_compiler!(
        "lower",
        "JVM emission declined residual IR nodes: {:?}",
        ir.exprs
            .iter()
            .enumerate()
            .filter_map(|(expression, value)| match value {
                IrExpr::Checked(_)
                | IrExpr::PluginPlaceholder { .. }
                | IrExpr::LocalDelegateAccess(_) => Some((expression, value)),
                IrExpr::Call { callee, .. }
                    if matches!(**callee, Callee::Module { .. } | Callee::External { .. }) =>
                {
                    Some((expression, value))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    );
}
