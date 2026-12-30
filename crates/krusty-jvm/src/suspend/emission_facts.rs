//! JVM emission facts produced while coroutine lowering still owns the physical suspend shape.

/// Which method owns a continuation class's `EnclosingMethod` attribute.
///
/// When the continuation belongs to a function in `IrFile`, storing its `FunId` ensures later
/// backend renames (lifting a local function, suffixing a private multifile-part member) take
/// effect automatically without repairing a cached string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContinuationEnclosingMethod {
    Function(krusty::ir::FunId),
    Named(String),
}

impl Default for ContinuationEnclosingMethod {
    fn default() -> Self {
        Self::Named(String::new())
    }
}

/// JVM class metadata computed before continuation spill scopes are discarded.
#[derive(Clone, Debug, Default)]
pub struct ContinuationMetadata {
    pub l: Vec<i32>,
    pub nl: Vec<i32>,
    pub i: Vec<i32>,
    pub s: Vec<String>,
    pub n: Vec<String>,
    pub m: String,
    pub c: String,
    pub v: i32,
    pub enclosing_class: String,
    pub enclosing_method: ContinuationEnclosingMethod,
    pub enclosing_descriptor: String,
}

impl ContinuationMetadata {
    pub fn enclosing_method<'a>(&'a self, ir: &'a krusty::ir::IrFile) -> &'a str {
        match &self.enclosing_method {
            ContinuationEnclosingMethod::Function(function) => {
                ir.functions[*function as usize].name.as_str()
            }
            ContinuationEnclosingMethod::Named(name) => name.as_str(),
        }
    }

    pub fn enclosing_function(&self) -> Option<krusty::ir::FunId> {
        match self.enclosing_method {
            ContinuationEnclosingMethod::Function(function) => Some(function),
            ContinuationEnclosingMethod::Named(_) => None,
        }
    }
}

pub type ContinuationMetadataMap =
    krusty::fx_hash::HashMap<krusty::types::TypeName, ContinuationMetadata>;

/// What a JVM return node makes of the suspend result it returns when that result is not
/// `COROUTINE_SUSPENDED`, which it returns as is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SuspendedResultReturn {
    /// A forwarded `Unit` result becomes `Unit.INSTANCE`, for the selected Kotlin target version.
    Unit,
    /// A value class's carrier, as a function returns it, becomes the value class's box, as a
    /// continuation's `invokeSuspend` hands it to its completion. A nullable value class boxes all
    /// but `null`.
    ValueClassBox {
        classifier: krusty::types::TypeName,
        carrier: krusty::types::Ty,
        /// Whether the value class is nullable, its `null` the carrier's.
        nullable: bool,
    },
    /// An interface-delegation forwarder whose callee returns a value class as its reference
    /// carrier. `COROUTINE_SUSPENDED` is returned as it is; any other result is that carrier,
    /// which `checkcast`s and is returned without boxing.
    ValueClassCarrier { carrier: krusty::types::Ty },
}

/// The return nodes that reshape a suspend result, and how.
pub(crate) type SuspendedResultReturns =
    krusty::fx_hash::HashMap<krusty::ir::ExprId, SuspendedResultReturn>;

/// The continuation passed to an unintercepted intrinsic suspension point, which its debug probe
/// reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProbedContinuation {
    /// The JVM value index the CPS pass bound the block's continuation to.
    Value(u32),
    /// The continuation of a machine emission owns, wherever emission keeps it.
    Machine,
}

/// The continuation each unintercepted intrinsic suspension point probes. The CPS pass owns this
/// physical choice; common IR retains only the semantic point kind.
pub(crate) type IntrinsicProbeContinuations =
    krusty::fx_hash::HashMap<krusty::ir::ExprId, ProbedContinuation>;

/// What building a file's machines records for their emission.
pub(super) struct MachineOutputs<'b> {
    pub(super) continuation_metadata: &'b mut ContinuationMetadataMap,
    pub(super) default_call_operands: &'b mut crate::default_call_operands::DefaultCallOperands,
    pub(super) suspended_result_returns: &'b mut SuspendedResultReturns,
    pub(super) intrinsic_probe_continuations: &'b mut IntrinsicProbeContinuations,
    pub(super) specialized_lambda_classes: &'b mut super::SpecializedLambdaClasses,
}

/// The function an IR state machine is built for: its body, whether it returns `Unit`, the
/// suspension scopes captured before inline bodies were spliced, and its suspension lines.
pub(super) struct MachineSubject<'a> {
    pub(super) fid: u32,
    pub(super) body: krusty::ir::ExprId,
    pub(super) unit_ret: bool,
    pub(super) captured_scopes: Option<super::SuspensionScopes>,
    pub(super) suspension_lines: &'a krusty::fx_hash::HashMap<krusty::ir::ExprId, (u32, u32)>,
}

/// The backend pass facts suspend lowering records into.
pub(crate) struct SuspendLoweringFacts<'a> {
    pub(crate) continuation_metadata: &'a mut ContinuationMetadataMap,
    pub(crate) default_call_operands: &'a mut crate::default_call_operands::DefaultCallOperands,
    pub(crate) emit_time_machines: &'a mut super::EmitTimeMachines,
    pub(crate) suspended_result_returns: &'a mut SuspendedResultReturns,
    pub(crate) intrinsic_probe_continuations: &'a mut IntrinsicProbeContinuations,
    pub(crate) specialized_lambda_classes: &'a mut super::SpecializedLambdaClasses,
    /// The super accessors realized for this file, which forward rather than resume.
    pub(crate) super_accessors: &'a crate::module_calls::SuperAccessors,
}
