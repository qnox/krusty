//! The local properties a function body declares in source, by flow identity.

use super::*;
use crate::fx_hash::{HashMap, HashSet};

/// Every local-property declaration (plain, `lateinit`, delegated, destructured, or a loop
/// variable) records its flow identity here once, with the mutability its source declares. A
/// narrowing shadow keeps its identity, and parameters are never recorded.
#[derive(Default)]
pub(super) struct LocalProperties {
    declared: HashSet<u32>,
    source_var: HashSet<u32>,
    /// The declared type of a `val` whose non-null initializer already narrows its binding
    /// (`val x: Any? = Q` reads as `Any`).
    initializer_narrowed: HashMap<u32, Ty>,
}

impl LocalProperties {
    pub(super) fn record(&mut self, identity: u32, source_var: bool) {
        self.declared.insert(identity);
        if source_var {
            self.source_var.insert(identity);
        }
    }

    /// Record that `val identity: declared` reads as its non-null initializer's narrowing.
    pub(super) fn record_initializer_narrowing(&mut self, identity: u32, declared: Ty) {
        self.initializer_narrowed.insert(identity, declared);
    }

    /// The source-declared type of a `val` its initializer narrowed, which its binding no longer
    /// shows.
    pub(super) fn declared_before_initializer(&self, identity: u32) -> Option<Ty> {
        self.initializer_narrowed.get(&identity).copied()
    }

    pub(super) fn contains(&self, identity: &u32) -> bool {
        self.declared.contains(identity)
    }

    /// Declared `var` in source. A loop variable the counted-loop lowering mutates is not.
    pub(super) fn is_source_var(&self, identity: u32) -> bool {
        self.source_var.contains(&identity)
    }
}

impl Checker<'_> {
    /// The type a read of `value` has without the smart cast its declaration takes from its own
    /// initializer (`val f: F? = g` is still an `F?`); a later assignment or check does narrow it.
    pub(super) fn type_before_initializer_cast(
        &self,
        scope: &CheckerScope<'_>,
        value: ExprId,
        actual: Ty,
    ) -> Ty {
        // Only a read copies the local's smart cast; `value as T?` states its own type.
        if !matches!(self.file.expr(value), Expr::Name(_)) {
            return actual;
        }
        self.expr_access_path(value)
            .filter(|path| path.segments.is_empty())
            .and_then(|path| {
                let scope::PathRoot::Value(identity) = path.root else {
                    return None;
                };
                let declared = self
                    .local_properties
                    .declared_before_initializer(identity)?;
                let (name, _) = self.visible_flow_value(scope, identity)?;
                let proved_since = self.local_narrowing(scope, &name).is_some()
                    || scope.ancestors().any(|rung| {
                        rung.path_narrowing(&path).is_some() || !rung.exclusions(&path).is_empty()
                    });
                (!proved_since).then_some(declared)
            })
            .unwrap_or(actual)
    }

    /// The type a local without a written one is declared at, given its initializer's type `it`.
    /// A copy does not inherit the source's initializer smart cast, and a `var` initialized from
    /// a smart-cast local keeps that local's declared type.
    pub(super) fn inferred_local_type(
        &self,
        scope: &CheckerScope<'_>,
        init: ExprId,
        it: Ty,
        is_var: bool,
    ) -> Ty {
        let copied = self.type_before_initializer_cast(scope, init, it);
        if copied != it {
            return copied;
        }
        if !is_var {
            return self.smart_cast_initializer_declared_ty(scope, init, it);
        }
        // A stored type cannot name a capture made while checking the initializer.
        let inferred = it.approximate_captures();
        let Expr::Name(name) = self.file.expr(init) else {
            return inferred;
        };
        self.lookup(scope, name)
            .map(|local| local.declared_ty)
            .filter(|declared| {
                *declared != it
                    && crate::assignable::is_subtype(
                        &crate::assignable::TyCtx::new(),
                        self,
                        it,
                        *declared,
                    )
            })
            .unwrap_or(inferred)
    }
}
