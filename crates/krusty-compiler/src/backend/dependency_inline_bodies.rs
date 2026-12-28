//! Checked dependency inline bodies with the source coordinates needed by a metadata writer.

use crate::fir::ExternalCallableId;
use crate::fx_hash::HashMap;
use crate::ir::{ExprId, FunId, IrFile};
use crate::types::Ty;

use super::CheckedBackendCallables;

/// A metadata writer supplies the roots it serializes. Compiler orchestration prepares the
/// selected dependency bodies from its checked platform input.
pub(crate) type PrepareDependencyInlineBodies<'a> =
    dyn Fn(&IrFile, &[ExprId]) -> Option<CheckedDependencyInlineBodies> + 'a;

/// The selected copies use a separate arena from the file being serialized. Adding them does
/// not introduce declarations into the caller's metadata or alter its executable IR.
pub(crate) struct CheckedDependencyInlineBodies {
    pub(crate) ir: IrFile,
    pub(crate) callables: CheckedBackendCallables,
    pub(crate) templates: HashMap<ExternalCallableId, CheckedDependencyInlineBody>,
    pub(crate) generated_calls: HashMap<Ty, ExternalCallableId>,
}

pub(crate) struct CheckedDependencyInlineBody {
    pub(crate) function: FunId,
    pub(crate) source_name: String,
    pub(crate) line_start_offsets: Vec<i32>,
    pub(crate) first_relevant_line_index: i32,
}
