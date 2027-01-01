//! The JVM's reified-operation markers that its reified-operation pass records per expression,
//! while the semantic type-parameter identities are still in the IR, for emission to write.

use crate::fx_hash::HashMap;

use super::expression_copy::InheritedFacts;
use super::ExprId;

#[derive(Default)]
pub struct ReifiedMarkers {
    /// Try `ExprId` → source spelling of each catch that is still a reified parameter of a
    /// declaration in this file, parallel to that try's catches. `None` is an ordinary clause.
    /// Try emission reads it for `reifiedOperationMarker` mode 7 and does not recover the
    /// spelling from the identity.
    pub catches: HashMap<ExprId, Vec<Option<String>>>,
    /// `NewArray`/`Vararg` `ExprId` → the `NEW_ARRAY` marker argument of an array a reified
    /// declaration creates of its own parameter, kotlinc's `ReificationArgument.asString`: a `[`
    /// per nested array level, the parameter's source spelling, and `?` for a marked-nullable
    /// element. Array emission writes it, mode 0, before the `anewarray`.
    pub arrays: HashMap<ExprId, String>,
    /// The JVM's realization of [`super::IrExpr::ReifiedPluginMarkers`]: call `ExprId` → what a
    /// plugin substitutes for its markers in the compiled body that call inlines. The JVM backend
    /// derives it at its realization boundary, once common lowering and inline expansion no longer
    /// copy calls; the common IR carries the same facts as the marker node's own operands.
    pub plugin_markers: HashMap<ExprId, Vec<super::IrReifiedPluginMarker>>,
}

impl InheritedFacts for ReifiedMarkers {
    fn inherit(&mut self, source: ExprId, target: ExprId) {
        let Self {
            catches,
            arrays,
            plugin_markers,
        } = self;
        catches.inherit(source, target);
        arrays.inherit(source, target);
        plugin_markers.inherit(source, target);
    }

    fn relocate(&mut self, source: ExprId, target: ExprId) {
        // Only plugin markers are operation-owned on a relocated call; catch and array markers
        // stay on the source expression too.
        self.plugin_markers.relocate(source, target);
    }

    fn truncate_from(&mut self, first: ExprId) {
        self.catches.truncate_from(first);
        self.arrays.truncate_from(first);
        self.plugin_markers.truncate_from(first);
    }
}
