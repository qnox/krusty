//! Taking the plugin marker nodes out of a file once a target has decided what to do with them.

use super::{ExprId, IrExpr, IrFile, IrReifiedPluginMarker};

impl IrFile {
    /// Replace every [`IrExpr::ReifiedPluginMarkers`] with a plain block that yields its call, and
    /// answer what each carried, call first. A parent of the node already expects the call's value,
    /// so nothing else changes; a target that realizes the markers records them in its own fact,
    /// and one that does not simply drops them.
    pub fn take_reified_plugin_markers(&mut self) -> Vec<(ExprId, Box<[IrReifiedPluginMarker]>)> {
        let mut taken = Vec::new();
        for index in 0..self.exprs.len() {
            let IrExpr::ReifiedPluginMarkers { call, markers } = &mut self.exprs[index] else {
                continue;
            };
            let call = *call;
            let markers = std::mem::take(markers);
            self.exprs[index] = IrExpr::Block {
                stmts: Vec::new(),
                value: Some(call),
            };
            taken.push((call, markers));
        }
        taken
    }
}
