//! Which route a call to a same-module inline function takes: inlined by the backend from the
//! callee's compiled body, or expanded here from the callee's IR template.
//!
//! The route is decided once, from checked facts, before the call is lowered. A backend that asks
//! for compiled bodies ([`SameModuleInlining::CompiledBodies`]) receives the calls whose shape it
//! inlines that way; every other call is expanded in IR, for a named reason.

use super::super::BodyLowering;
use crate::fir::{
    CallableId, DeclarationFlags, FirBody, FirCapture, FirCaptureSource, LocalValueId,
};
use crate::fx_hash::HashSet;
use crate::ir::{ExprId, FunId, IrCheckedArgument, IrExpr, SameModuleInlining};
use crate::types::{InlineExpansionMode, TyKind};

#[cfg(test)]
mod tests;

/// How one call to a same-module inline function is realized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum InlineCallRoute {
    /// The call stays a call; the backend inlines the callee's compiled body there.
    CompiledBody,
    /// The callee's IR template is expanded at the call.
    Expansion(ExpansionReason),
}

/// Why a call is expanded from the callee's IR template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum ExpansionReason {
    /// The backend expands every same-module inline call in IR.
    BackendExpandsInIr,
    /// The callee is a suspend function, whose template is expanded in IR at its call sites, or
    /// the call hands a literal that such an expansion has to bind a caller's literal into.
    SuspendCallee,
    /// The call omits an argument that has a default.
    DefaultArguments,
    /// The callee has no body of its own in this file's IR.
    NoTemplate,
    /// The callee is another file's and its body holds a subject `when` that switches on an enum's
    /// keys. The keys are read from a table of the callee's own class (the JVM's `$WhenMappings`),
    /// numbered by every `when` of that class in source order; this file's emission sees only the
    /// callee's.
    EnumSwitchInBody,
}

impl BodyLowering<'_> {
    /// The route of a call to the same-module inline function `target`, whose IR function is
    /// `function`. `inline_lambdas` holds the call's literal lambda arguments and `has_defaults`
    /// says whether the call omits a defaulted argument. A literal lambda is no reason to expand:
    /// the backend inlines it into the compiled body's invokes.
    pub(in super::super) fn same_module_inline_route(
        &mut self,
        target: CallableId,
        function: Option<FunId>,
        inline_lambdas: &[Option<ExprId>],
        has_defaults: bool,
    ) -> InlineCallRoute {
        match self.compiled_body_exclusion(target, function, inline_lambdas, has_defaults) {
            Some(reason) => {
                crate::trace_compiler!("lower", "inline route: expand {target:?} ({reason:?})");
                InlineCallRoute::Expansion(reason)
            }
            None => InlineCallRoute::CompiledBody,
        }
    }

    /// Whether a dependency call's suspending literal is inlined into the current method from the
    /// callee's compiled body, before its coroutine is transformed, instead of being expanded
    /// structurally. That holds inside an inline function too: kotlinc's inliner works on the
    /// finished bytecode there as anywhere, so its `$$forInline` copy keeps every instruction the
    /// inliner writes. The structural expansion stays when the literal exits its caller's frame.
    pub(super) fn keeps_suspend_literal_for_compiled_body(
        &mut self,
        can_inline: bool,
        plan: Option<&crate::fir::FirInlineBodyPlan>,
        arguments: &[IrCheckedArgument],
    ) -> bool {
        if self.ir.same_module_inlining() != SameModuleInlining::CompiledBodies || !can_inline {
            return false;
        }
        let Some(lambda_parameter) = plan.and_then(crate::fir::FirInlineBodyPlan::lambda_parameter)
        else {
            return false;
        };
        // A suspend inline function's `$$forInline` copy is never optimized, so what the inliner
        // writes there stays even when the literal does not suspend.
        let marked_body = self.inline_declaration.is_some_and(|inline| {
            self.index
                .declaration_header(inline.declaration)
                .is_some_and(|header| header.flags.has(DeclarationFlags::SUSPEND))
        });
        arguments.iter().any(|argument| {
            let IrCheckedArgument::Expression {
                parameter, value, ..
            } = *argument
            else {
                return false;
            };
            if parameter != lambda_parameter {
                return false;
            }
            let IrExpr::Lambda {
                inline_body: Some(body),
                ..
            } = *self.ir.expr(value)
            else {
                return false;
            };
            (marked_body || self.operand_suspends(body))
                && !self.ir.record_lambda_exit(body)
                && !self.binds_into_a_caller_expansion(value)
        })
    }

    /// Whether `argument`, a literal written in the inline function being lowered, reads one of
    /// that function's inline parameters while callers expand the function in IR. The expansion
    /// puts the caller's literal where the parameter is read, which a compiled body cannot do: it
    /// would keep the literal as a function object. A literal that regenerates a `crossinline`
    /// suspend lambda is bound by the compiled body's inliner instead.
    fn binds_into_a_caller_expansion(&self, argument: ExprId) -> bool {
        let Some(function) = self.inline_declaration.and_then(|inline| {
            if !self
                .index
                .declaration_header(inline.declaration)?
                .flags
                .has(DeclarationFlags::SUSPEND)
            {
                return None;
            }
            let callable = self.index.callable_for_declaration(inline.declaration)?;
            self.ir
                .checked_callable_functions
                .get(&callable.id)
                .copied()
        }) else {
            return false;
        };
        // A private one is only ever inlined from its compiled body.
        if self.ir.method_visibility(function).is_private() {
            return false;
        }
        let IrExpr::Lambda { captures, .. } = self.ir.expr(argument) else {
            return false;
        };
        let Some(shape) = self.ir.functions.get(function as usize) else {
            return false;
        };
        let first = u32::from(shape.dispatch_receiver.is_some() && !shape.is_static);
        let Some(modes) = self.ir.inline_expansion_modes(function) else {
            return false;
        };
        captures.iter().any(|&capture| {
            matches!(self.ir.expr(capture), IrExpr::GetValue(value)
                if value.checked_sub(first).and_then(|position| modes.get(position as usize))
                    == Some(&InlineExpansionMode::Splice))
        }) && !self.regenerates_crossinline_parameter(argument)
    }

    /// Whether `argument`, a literal written in the inline function being lowered, hands one of
    /// that function's `crossinline` parameters to a suspend lambda, directly or through the
    /// lambdas written around it. kotlinc regenerates such a lambda around the literal a call
    /// binds to the parameter, so a call taking `argument` is inlined from the callee's compiled
    /// body as in any suspend caller, and the calls it holds are kept with it. A parameter the
    /// literal only invokes in its own frame is inlined with the literal and needs no regeneration.
    fn regenerates_crossinline_parameter(&self, argument: ExprId) -> bool {
        let Some(function) = self.inline_declaration.and_then(|inline| {
            let callable = self.index.callable_for_declaration(inline.declaration)?;
            self.ir
                .checked_callable_functions
                .get(&callable.id)
                .copied()
        }) else {
            return false;
        };
        let crossinline: HashSet<u32> = self
            .ir
            .crossinline_parameter_values(function)
            .into_iter()
            .collect();
        !crossinline.is_empty()
            && retains_in_suspend_lambda(self.ir, argument, &crossinline, &mut HashSet::default())
    }

    fn compiled_body_exclusion(
        &mut self,
        target: CallableId,
        function: Option<FunId>,
        inline_lambdas: &[Option<ExprId>],
        has_defaults: bool,
    ) -> Option<ExpansionReason> {
        if self.ir.same_module_inlining() != SameModuleInlining::CompiledBodies {
            return Some(ExpansionReason::BackendExpandsInIr);
        }
        if inline_lambdas
            .iter()
            .flatten()
            .any(|&lambda| self.binds_into_a_caller_expansion(lambda))
        {
            return Some(ExpansionReason::SuspendCallee);
        }
        if has_defaults {
            return Some(ExpansionReason::DefaultArguments);
        }
        let Some(function) = function else {
            return Some(ExpansionReason::NoTemplate);
        };
        let Some(callable) = self.index.callable(target) else {
            return Some(ExpansionReason::NoTemplate);
        };
        let declaration = callable.declaration;
        let Some(header) = self.index.declaration_header(declaration) else {
            return Some(ExpansionReason::NoTemplate);
        };
        // A private `suspend inline` function is only ever inlined: kotlinc writes no state
        // machine for it, so its compiled body is the one method, with the suspension markers
        // kotlinc's inliner places. So is one the call regenerates a class of for a function
        // value it passes. Every other suspend callee stays an expansion until its compiled body
        // reaches parity.
        let suspend_callee = header.flags.has(DeclarationFlags::SUSPEND);
        if suspend_callee
            && !self.ir.method_visibility(function).is_private()
            && !self.regenerates_for_suspend_values(function, inline_lambdas)
        {
            return Some(ExpansionReason::SuspendCallee);
        }
        let Some(_) = self.index.signature(declaration) else {
            return Some(ExpansionReason::NoTemplate);
        };
        let Some(body) = self
            .ir
            .functions
            .get(function as usize)
            .and_then(|function| function.body)
        else {
            return Some(ExpansionReason::NoTemplate);
        };
        self.template_exclusion(function, body)
    }

    /// Whether a call to `function` regenerates a class for function values alone: it passes no
    /// literal lambda, and a suspend lambda of the body captures one of the `crossinline` suspend
    /// parameters. kotlinc regenerates that lambda's class for the call
    /// (`NonInlineArgumentForInlineSuspendParameter`), which the compiled body's inliner does and
    /// the IR expansion does not.
    fn regenerates_for_suspend_values(
        &self,
        function: FunId,
        inline_lambdas: &[Option<ExprId>],
    ) -> bool {
        if inline_lambdas.iter().any(Option::is_some) {
            return false;
        }
        let Some(shape) = self.ir.functions.get(function as usize) else {
            return false;
        };
        let Some(body) = shape.body else {
            return false;
        };
        let first = u32::from(shape.dispatch_receiver.is_some() && !shape.is_static);
        let values: HashSet<u32> = self
            .ir
            .crossinline_parameter_values(function)
            .into_iter()
            .filter(|value| {
                shape.params.get((value - first) as usize).is_some_and(|ty| {
                    matches!(ty.non_null().kind(), TyKind::Fun(signature) if signature.suspend)
                })
            })
            .collect();
        !values.is_empty()
            && retains_in_suspend_lambda(self.ir, body, &values, &mut HashSet::default())
    }

    /// What in the IR template `body` of the callee `function` keeps a call to it expanded in IR.
    fn template_exclusion(&self, function: FunId, body: ExprId) -> Option<ExpansionReason> {
        let foreign = self.ir.foreign_inline_templates.contains(&function);
        let mut pending = vec![body];
        let mut seen = std::collections::HashSet::new();
        while let Some(expression) = pending.pop() {
            if !seen.insert(expression) {
                continue;
            }
            if foreign && self.ir.enum_switch_when(expression).is_some() {
                return Some(ExpansionReason::EnumSwitchInBody);
            }
            crate::ir::for_each_child(&self.ir.exprs, expression, &mut |child| pending.push(child));
        }
        None
    }

    /// Record the call-site value of each type parameter of `function`, which `call` inlines from
    /// its compiled body, by the parameter's source name the body's markers and signatures carry:
    /// every one specializes the generic signatures of the objects the call regenerates, and the
    /// reified ones the body's operations too.
    pub(in super::super) fn record_compiled_type_arguments(
        &mut self,
        call: ExprId,
        function: FunId,
        substitutions: &[crate::fir::FirTypeSubstitution],
    ) {
        let Some(signature) = self.ir.signatures.get(&function) else {
            return;
        };
        let arguments = substitutions
            .iter()
            .filter_map(|substitution| {
                let crate::fir::FirTypeParameterRef::Module(parameter) = substitution.parameter
                else {
                    return None;
                };
                let semantic = self.index.type_parameter_semantic_name(parameter)?;
                let formal = signature
                    .type_params
                    .iter()
                    .find(|formal| formal.semantic_name == semantic)?;
                Some((formal, substitution))
            })
            .collect::<Vec<_>>();
        let reified = arguments
            .iter()
            .filter(|(formal, substitution)| formal.reified && substitution.reified)
            .map(|(formal, substitution)| (formal.name.clone(), substitution.reified_runtime.get()))
            .collect::<Vec<_>>();
        let type_arguments = arguments
            .iter()
            .map(|(formal, substitution)| (formal.name.clone(), substitution.value.get()))
            .collect::<Vec<_>>();
        if !reified.is_empty() {
            self.ir.reified_call_subst.insert(call, reified);
        }
        if !type_arguments.is_empty() {
            self.ir
                .inline_call_type_arguments
                .insert(call, type_arguments);
        }
    }
}

/// Whether `body`, which numbers its own values, captures one of the values `tainted` in a suspend
/// lambda it builds, directly or through the lambdas written around that one.
fn retains_in_suspend_lambda(
    ir: &crate::ir::IrFile,
    body: ExprId,
    tainted: &HashSet<u32>,
    seen: &mut HashSet<(ExprId, Vec<u32>)>,
) -> bool {
    let mut key: Vec<u32> = tainted.iter().copied().collect();
    key.sort_unstable();
    if !seen.insert((body, key)) {
        return false;
    }
    let mut pending = vec![body];
    while let Some(expression) = pending.pop() {
        let IrExpr::Lambda {
            impl_fn,
            captures,
            inline_body,
            ..
        } = ir.expr(expression)
        else {
            crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
            continue;
        };
        let inner: HashSet<u32> = captures
            .iter()
            .enumerate()
            .filter(|(_, &capture)| {
                matches!(ir.expr(capture), IrExpr::GetValue(value) if tainted.contains(value))
            })
            .map(|(position, _)| position as u32)
            .collect();
        pending.extend(captures.iter().copied());
        if inner.is_empty() {
            continue;
        }
        if ir.suspend_funs.contains(impl_fn) {
            return true;
        }
        if let Some(lambda_body) = inline_body.or(ir.functions[*impl_fn as usize].body) {
            if retains_in_suspend_lambda(ir, lambda_body, &inner, seen) {
                return true;
            }
        }
    }
    false
}

/// The values of a body that hold an inline parameter of the inline function it is written in:
/// a splice-mode parameter of that function's own body, and the captures through which a lambda
/// written in it reads one, keyed as the lambda's checked captures name them.
#[derive(Clone, Debug, Default)]
pub(in super::super) struct InlineParameterValues {
    own: HashSet<LocalValueId>,
    captured: HashSet<(u32, LocalValueId)>,
}

impl InlineParameterValues {
    /// The splice-mode value parameters of an inline function's `body`, as checking bound them.
    pub(in super::super) fn of_inline_function(body: &FirBody) -> Self {
        Self {
            own: body.spliced_inline_parameters().iter().copied().collect(),
            captured: HashSet::default(),
        }
    }

    /// Whether `capture`, of a callable written in this body, reads one of these values.
    pub(in super::super) fn holds(&self, capture: &FirCapture) -> bool {
        let FirCaptureSource::Value(value) = capture.source else {
            return false;
        };
        match capture.enclosing_depth.checked_sub(1) {
            None => self.own.contains(&value),
            Some(depth) => self.captured.contains(&(depth, value)),
        }
    }

    /// The values of `body`, a callable written in this body, that hold an inline parameter.
    pub(in super::super) fn nested(&self, body: &FirBody) -> Self {
        let captured = body
            .captures()
            .iter()
            .filter(|capture| self.holds(capture))
            .filter_map(|capture| {
                let FirCaptureSource::Value(value) = capture.source else {
                    return None;
                };
                Some((capture.enclosing_depth, value))
            })
            .collect();
        Self {
            own: HashSet::default(),
            captured,
        }
    }
}
