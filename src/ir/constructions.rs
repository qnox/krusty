//! Construction nodes and the facts recorded about them.

use super::*;

impl IrFile {
    pub fn new_external(
        &mut self,
        internal: &str,
        ctor_desc: impl Into<String>,
        args: Vec<ExprId>,
    ) -> ExprId {
        self.new_external_name(crate::types::type_name(internal), ctor_desc, args)
    }

    /// An external construction whose classifier is already resolved.
    pub fn new_external_name(
        &mut self,
        internal: TypeName,
        ctor_desc: impl Into<String>,
        args: Vec<ExprId>,
    ) -> ExprId {
        self.add_expr(IrExpr::New {
            internal,
            args,
            ctor_params: None,
            declared_params: None,
            ctor_desc: Some(ctor_desc.into().into_boxed_str()),
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        })
    }

    pub fn new_cross_file(&mut self, internal: &str, params: Vec<Ty>, args: Vec<ExprId>) -> ExprId {
        let internal = crate::types::type_name(internal);
        self.add_expr(IrExpr::New {
            internal,
            args,
            ctor_params: Some(params),
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        })
    }

    /// The selected constructor declaration's own parameter types a construction carries; `None`
    /// for a construction synthesized without a checked declaration, or for another node.
    pub fn construction_declared_params(&self, construction: ExprId) -> Option<&[Ty]> {
        match self.expr(construction) {
            IrExpr::New {
                declared_params, ..
            } => declared_params.as_deref(),
            _ => None,
        }
    }

    /// The checker-selected constructor a source construction reaches; `None` for a construction
    /// synthesized without a checked selection.
    pub fn construction_target(
        &self,
        construction: ExprId,
    ) -> Option<crate::ir::IrConstructorTarget> {
        self.construction_targets.get(&construction).copied()
    }
}
