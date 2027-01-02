//! Facts recorded for one composable function declaration at the Compose source-facts boundary.

use super::{BranchGroups, ComposableCallSite, TrackedParameter};
use crate::ir::{FunId, IrLiftingSequence};

/// A composable function the transform turns into a restartable group.
pub(in crate::plugins::compose) struct RestartableFunction {
    pub(in crate::plugins::compose) function: FunId,
    /// Whether the function owns a restartable group. A traced result function uses the incoming
    /// composer and change mask for any callback invocation inside its source and trace markers.
    pub(in crate::plugins::compose) restartable: bool,
    /// A function that is not restartable is in a replace group instead of source-information
    /// markers: it overrides a declaration.
    pub(in crate::plugins::compose) replace_group: bool,
    /// The function has no body, so it takes the composer parameters and nothing else.
    pub(in crate::plugins::compose) bodiless: bool,
    /// An `inline` function takes the composer parameters and passes them to the composable calls
    /// of its body, but has no group, trace markers or source information: its body is inlined into
    /// the caller's group.
    pub(in crate::plugins::compose) inline: bool,
    /// The durable group key, `DurableFunctionKeyTransformer`'s hash of the function's path.
    pub(in crate::plugins::compose) key: i32,
    /// The declaration's UTF-16 start and end offsets, which `@FunctionKeyMeta` records.
    pub(in crate::plugins::compose) offsets: (i32, i32),
    /// The `sourceInformation` string, when the option asks for it.
    pub(in crate::plugins::compose) source_information: Option<String>,
    /// The `traceEventStart` string, when trace markers are enabled.
    pub(in crate::plugins::compose) trace: Option<String>,
    /// Whether the function is annotated with its key.
    pub(in crate::plugins::compose) key_meta: bool,
    /// The applier scheme inferred for its composable lambda parameters, which
    /// `@ComposableInferredTarget` records.
    pub(in crate::plugins::compose) inferred_target: Option<String>,
    /// The concrete applier the function's own calls need, which `@ComposableTarget` records.
    pub(in crate::plugins::compose) applier_target: Option<String>,
    /// The 1-based line of the body's opening brace, where the group starts.
    pub(in crate::plugins::compose) opening_line: u32,
    /// The 1-based line of the `fun` keyword, where the group is skipped.
    pub(in crate::plugins::compose) declaration_line: u32,
    /// The 1-based line of the body's closing brace, where the group ends.
    pub(in crate::plugins::compose) closing_line: u32,
    /// The function's value parameters, which its `$changed` bits track slot by slot. An extension
    /// function's receiver is the first, and `$default` bits number the parameters after it.
    pub(in crate::plugins::compose) parameters: Vec<TrackedParameter>,
    /// Whether the first tracked parameter is the extension receiver.
    pub(in crate::plugins::compose) receiver: bool,
    /// Whether the last tracked parameter is the dispatch receiver of a member, which is the first
    /// value of the function's frame.
    pub(in crate::plugins::compose) dispatch: bool,
    /// The function's direct composable calls, in source order, then those of its branches.
    pub(in crate::plugins::compose) calls: Vec<ComposableCallSite>,
    /// The `if` statements whose branches call composables, each branch a replace group.
    pub(in crate::plugins::compose) branches: Vec<BranchGroups>,
    /// The lifting sequence the function's recompose lambda is numbered in, and the function's
    /// source order among the file's declarations, when it has a recompose lambda.
    pub(in crate::plugins::compose) lifting: Option<(IrLiftingSequence, u32)>,
}

impl RestartableFunction {
    /// The tracked parameters the function declares: all but a member's dispatch receiver.
    pub(in crate::plugins::compose) fn declared_parameters(&self) -> &[TrackedParameter] {
        &self.parameters[..self.parameters.len() - usize::from(self.dispatch)]
    }

    /// The tracked parameter of a member's dispatch receiver.
    pub(in crate::plugins::compose) fn dispatch_parameter(&self) -> Option<&TrackedParameter> {
        self.dispatch
            .then(|| &self.parameters[self.parameters.len() - 1])
    }
}
