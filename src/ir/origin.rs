//! Origin provenance attached to lowered IR nodes.

/// Where a lowered IR node came from in checked FIR or synthetic lowering.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrNodeOrigin {
    Fir(crate::fir::OriginId),
    Synthetic {
        cause: crate::fir::OriginId,
        kind: crate::fir::SyntheticOriginKind,
    },
}

impl IrNodeOrigin {
    /// The checked FIR origin this node was lowered from, or was generated for.
    pub fn fir_origin(self) -> crate::fir::OriginId {
        match self {
            Self::Fir(origin) | Self::Synthetic { cause: origin, .. } => origin,
        }
    }
}
