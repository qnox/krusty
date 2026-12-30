//! Which same-module inline calls a backend inlines from the callee's compiled body.
//!
//! Common lowering expands a call to a same-module inline function by cloning the callee's checked
//! IR template at the call. A backend that compiles each inline function to a method body first
//! (the JVM, as kotlinc's `IrSourceCompilerForInline` does) can instead inline that body, so the
//! inlined code keeps the callee's erased types. The backend states which realization it wants
//! before any body is lowered ([`SameModuleInlining`]); common lowering then decides each call's
//! route up front and records the calls it keeps as calls for the backend to inline.

use crate::fx_hash::HashMap;

use super::expression_copy::InheritedFacts;
use super::{ExprId, FunId, IrExpr, IrFile};

/// How common lowering realizes the calls of a file to same-module inline functions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SameModuleInlining {
    /// Every call is expanded in IR from the callee's template.
    #[default]
    ExpandInIr,
    /// A call whose shape the backend inlines from the callee's compiled body stays a call, recorded
    /// in [`IrFile::compiled_inline_call`]; every other call is expanded in IR.
    CompiledBodies,
}

/// What a call inlined from a compiled body passes to that body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledInlineOperands {
    /// The dispatch receiver of a member call, the body's `this`.
    pub receiver: Option<ExprId>,
    /// One value per declared parameter in parameter order, except that a member call which omits
    /// an argument supplies none for it (its `$default` stub's masks stand for it).
    pub arguments: Vec<ExprId>,
    /// The declared parameter each of `arguments` is for.
    pub parameters: Vec<usize>,
}

#[derive(Default)]
pub(super) struct CompiledInlineCalls {
    lowering: SameModuleInlining,
    /// Which dependency classifiers the backend lays out itself.
    target_representation:
        Option<std::sync::Arc<dyn Fn(crate::types::TypeName) -> bool + Send + Sync>>,
    /// Each call kept for the backend → the function whose compiled body it inlines.
    calls: HashMap<ExprId, FunId>,
    /// Each call of `calls` that passes its masks to the callee's `$default` stub → whether the
    /// stub takes the member's receiver as its first operand (a `@JvmStatic` member's stub has
    /// none).
    default_stubs: HashMap<ExprId, bool>,
    /// Each call of `default_stubs` to a static member's stub (a value class's `-impl$default`) →
    /// the logical ordinals of the parameters it omits, which its mask words name.
    omitted_parameters: HashMap<ExprId, Vec<u32>>,
    /// Each region expanded in IR from a same-module function's template → that function's module
    /// declaration. A cross-file callee's `FunId` is the caller file's imported copy, so only the
    /// module-wide callable names the template the same way in every file.
    expansions: HashMap<ExprId, crate::fir::CallableId>,
}

impl IrFile {
    /// How this file's calls to same-module inline functions are lowered.
    pub fn same_module_inlining(&self) -> SameModuleInlining {
        self.compiled_inline_calls.lowering
    }

    /// Select how this file's calls to same-module inline functions are lowered. Set once, before
    /// any body is lowered.
    pub fn set_same_module_inlining(&mut self, lowering: SameModuleInlining) {
        self.compiled_inline_calls.lowering = lowering;
    }

    /// Whether the backend lays the dependency classifier `class` out itself.
    pub fn target_represents(&self, class: crate::types::TypeName) -> bool {
        self.compiled_inline_calls
            .target_representation
            .as_ref()
            .is_some_and(|represents| represents(class))
    }

    /// State which dependency classifiers the backend lays out itself. Set once, before any body
    /// is lowered.
    pub fn set_target_representation(
        &mut self,
        represents: std::sync::Arc<dyn Fn(crate::types::TypeName) -> bool + Send + Sync>,
    ) {
        self.compiled_inline_calls.target_representation = Some(represents);
    }

    /// Record that `call` is inlined from the compiled body of `function`. Each operand carries the
    /// `crossinline`/`noinline` modifier its parameter declares, so the backend knows which literal
    /// lambdas the body's invokes take in.
    pub fn record_compiled_inline_call(&mut self, call: ExprId, function: FunId) {
        debug_assert_eq!(
            self.compiled_inline_calls.lowering,
            SameModuleInlining::CompiledBodies
        );
        let operands = match self.expr(call) {
            // A call that omits arguments passes only the supplied ones; the omitted ones are
            // named by its defaults list.
            IrExpr::Call { callee, args, .. } => {
                args.len()
                    + match &**callee {
                        crate::ir::Callee::LocalWithDefaults { defaults, .. } => defaults.len(),
                        _ => 0,
                    }
            }
            IrExpr::MethodCall { args, .. } => args.len(),
            _ => panic!(
                "expression {call} inlines function {function}'s compiled body but is no call"
            ),
        };
        let modifiers = self
            .facts(function)
            .params
            .as_ref()
            .map(|parameters| parameters.inline_modifiers.as_slice())
            .unwrap_or_default();
        // A declaration that published no contract has no function-typed parameter to inline.
        if !modifiers.is_empty() {
            assert_eq!(
                modifiers.len(),
                operands,
                "a compiled inline call has one operand per parameter of function {function}"
            );
            let modifiers = modifiers.into();
            self.call_inline_modifiers.insert(call, modifiers);
        }
        self.compiled_inline_calls.calls.insert(call, function);
    }

    /// Forget what was recorded for `call`, which a backend has dropped from the code.
    pub fn drop_compiled_inline_call(&mut self, call: ExprId) {
        self.compiled_inline_calls.calls.remove(&call);
        self.compiled_inline_calls.default_stubs.remove(&call);
        self.compiled_inline_calls.omitted_parameters.remove(&call);
        self.call_inline_modifiers.remove(&call);
    }

    /// The function whose compiled body `call` inlines, when lowering kept it as a call for that.
    pub fn compiled_inline_call(&self, call: ExprId) -> Option<FunId> {
        self.compiled_inline_calls.calls.get(&call).copied()
    }

    /// Record the exact function `call`, a member call realized as a static of the member's class,
    /// calls (`jvm_member_targets`): the declaration `function` this file holds, or else, for a
    /// member of another file inlined from its compiled body, the template of the checked
    /// `module_target` the call inlines.
    pub fn record_realized_member_target(
        &mut self,
        call: ExprId,
        function: Option<FunId>,
        module_target: Option<crate::fir::CallableId>,
    ) {
        let realized = function.or_else(|| {
            let template = self
                .checked_callable_functions
                .get(&module_target?)
                .copied();
            self.compiled_inline_call(call)
                .filter(|&inlined| Some(inlined) == template)
        });
        if let Some(function) = realized {
            self.jvm_member_targets.insert(call, function);
        }
    }

    /// The operands a call inlined from a compiled body passes to that body: the dispatch receiver
    /// a member call binds to the body's `this`, then one value per parameter. `None` when `call`
    /// is not recorded as inlined from a compiled body.
    pub fn compiled_inline_operands(&self, call: ExprId) -> Option<CompiledInlineOperands> {
        self.compiled_inline_call(call)?;
        match self.expr(call) {
            IrExpr::Call {
                dispatch_receiver,
                args,
                ..
            } => {
                // A call of a `$default` stub takes its member's receiver as the first operand.
                let stub_receiver = self
                    .compiled_inline_calls
                    .default_stubs
                    .get(&call)
                    .copied()
                    .unwrap_or(false);
                let (receiver, arguments) = match args.split_first() {
                    Some((&receiver, rest)) if stub_receiver => (Some(receiver), rest),
                    _ => (*dispatch_receiver, args.as_slice()),
                };
                Some(CompiledInlineOperands {
                    receiver,
                    arguments: arguments.to_vec(),
                    parameters: (0..arguments.len()).collect(),
                })
            }
            IrExpr::MethodCall { receiver, args, .. } => Some(CompiledInlineOperands {
                receiver: Some(*receiver),
                arguments: args.iter().flatten().copied().collect(),
                parameters: args
                    .iter()
                    .enumerate()
                    .filter_map(|(parameter, argument)| argument.map(|_| parameter))
                    .collect(),
            }),
            _ => None,
        }
    }

    /// Whether `call` passes its masks to the `$default` stub of the member it inlines, whose
    /// first operand is that member's receiver.
    pub fn calls_default_stub(&self, call: ExprId) -> bool {
        self.compiled_inline_calls.default_stubs.contains_key(&call)
    }

    /// Record that `call`, inlined from a compiled body, passes its masks to the callee's `$default`
    /// stub, which takes the member's receiver as its first operand when `receiver_first`.
    pub fn record_default_stub_call(&mut self, call: ExprId, receiver_first: bool) {
        debug_assert!(self.compiled_inline_call(call).is_some());
        self.compiled_inline_calls
            .default_stubs
            .insert(call, receiver_first);
    }

    /// Record the logical parameter ordinals a call to a static member's `$default` stub omits.
    pub fn record_static_default_stub_omissions(&mut self, call: ExprId, omitted: Vec<u32>) {
        debug_assert!(self.calls_default_stub(call));
        self.compiled_inline_calls
            .omitted_parameters
            .insert(call, omitted);
    }

    /// The logical parameter ordinals `call` omits when it calls a static member's `$default`
    /// stub, `None` for any other call.
    pub fn static_default_stub_omissions(&self, call: ExprId) -> Option<&[u32]> {
        self.compiled_inline_calls
            .omitted_parameters
            .get(&call)
            .map(Vec::as_slice)
    }

    /// Record that `region` is the template of the module callable `template` expanded in IR at a
    /// call.
    pub fn record_inline_expansion(&mut self, region: ExprId, template: crate::fir::CallableId) {
        self.compiled_inline_calls
            .expansions
            .insert(region, template);
    }

    /// The module callable whose template `region` was expanded from, if it is an expansion.
    pub fn inline_expansion_template(&self, region: ExprId) -> Option<crate::fir::CallableId> {
        self.compiled_inline_calls.expansions.get(&region).copied()
    }

    /// Whether any region of this file was expanded in IR from `callee`'s template.
    pub fn inline_template_was_expanded(&self, callee: crate::fir::CallableId) -> bool {
        self.compiled_inline_calls
            .expansions
            .values()
            .any(|&expanded| expanded == callee)
    }

    /// The checked callable this file declares as `function`, if the checked frontend named one.
    /// The imported copy of another file's inline template is not this file's declaration.
    pub fn declared_callable(&self, function: FunId) -> Option<crate::fir::CallableId> {
        if self.foreign_inline_templates.contains(&function) {
            return None;
        }
        self.checked_callable_functions
            .iter()
            .find_map(|(&callable, &realized)| (realized == function).then_some(callable))
    }

    /// Every call of this file inlined from a compiled body, with the function it inlines.
    pub fn compiled_inline_calls(&self) -> impl Iterator<Item = (ExprId, FunId)> + '_ {
        self.compiled_inline_calls
            .calls
            .iter()
            .map(|(&call, &function)| (call, function))
    }

    /// A recorded call moved to `target` (below a representation wrapper left at `source`) is
    /// still the call inlined from that body; the wrapper is not.
    pub fn move_compiled_inline_call(&mut self, source: ExprId, target: ExprId) {
        if let Some(function) = self.compiled_inline_calls.calls.remove(&source) {
            self.compiled_inline_calls.calls.insert(target, function);
            if let Some(stub) = self.compiled_inline_calls.default_stubs.remove(&source) {
                self.compiled_inline_calls
                    .default_stubs
                    .insert(target, stub);
            }
            if let Some(omitted) = self
                .compiled_inline_calls
                .omitted_parameters
                .remove(&source)
            {
                self.compiled_inline_calls
                    .omitted_parameters
                    .insert(target, omitted);
            }
        }
    }
}

impl InheritedFacts for CompiledInlineCalls {
    fn inherit(&mut self, source: ExprId, target: ExprId) {
        // How the file inlines same-module calls is a file-wide decision.
        let Self {
            lowering: _,
            target_representation: _,
            calls,
            default_stubs,
            omitted_parameters,
            expansions,
        } = self;
        calls.inherit(source, target);
        default_stubs.inherit(source, target);
        omitted_parameters.inherit(source, target);
        expansions.inherit(source, target);
    }

    fn relocate(&mut self, source: ExprId, target: ExprId) {
        let Self {
            lowering: _,
            target_representation: _,
            calls,
            default_stubs,
            omitted_parameters,
            expansions,
        } = self;
        calls.relocate(source, target);
        default_stubs.relocate(source, target);
        omitted_parameters.relocate(source, target);
        expansions.relocate(source, target);
    }

    fn truncate_from(&mut self, first: ExprId) {
        self.calls.truncate_from(first);
        self.default_stubs.truncate_from(first);
        self.omitted_parameters.truncate_from(first);
        self.expansions.truncate_from(first);
    }
}
