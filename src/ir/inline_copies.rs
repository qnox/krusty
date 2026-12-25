//! What an inline expansion copied from the inline function's own body, and which of the call
//! site's operands that body never reads.
//!
//! kotlinc compiles an inline function once and copies its compiled instructions into each call
//! site; the caller's code generator never maps the signatures those copied instructions name.
//! Common lowering expands a same-module inline call by copying the body's expressions instead, so
//! it records which expressions are such copies and a backend treats them as copied code.
//!
//! An operand the inlined body never reads is still evaluated, but its value has no use. A target
//! decides from that fact whether the value needs materializing at all.

use crate::fx_hash::{HashMap, HashSet};

use super::expression_copy::InheritedFacts;
use super::{ExprId, IrExpr, IrFile, IrNodeOrigin};
use crate::types::{Ty, TypeName};

/// Source identity for code copied from a same-module inline declaration. Common IR retains the
/// exact callable identity, semantic owner, the callee's source file, and the call line; a target
/// formats the physical source-map path and line range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrInlineCopyProvenance {
    /// Exact common-IR declaration whose body was copied. A backend uses this identity to obtain
    /// an already-resolved physical realization; it must not reconstruct one from source names.
    pub function: super::FunId,
    pub owner: Option<TypeName>,
    /// The source file that declares the inline function.
    pub source: crate::fir::SourceFileId,
    pub call_line: Option<u32>,
}

#[derive(Default)]
pub(super) struct InlineExpansions {
    copies: HashSet<ExprId>,
    unread_operands: HashSet<ExprId>,
    /// Innermost-to-outermost source frames. A same-module body can already contain an inline
    /// expansion when it is copied into another call; retaining only its first frame loses the
    /// containing call and prevents a backend from mapping that nested source boundary.
    provenance: HashMap<ExprId, Vec<IrInlineCopyProvenance>>,
    /// The semantic type of a materialized inline declaration before call-site specialization.
    /// Operands, unnamed generic temporaries, and result frames keep this provenance while their
    /// expressions carry the specialized semantic type. A backend may use the declaration type
    /// for physical storage and debug representation.
    declared_inline_types: HashMap<ExprId, Ty>,
    /// Same-module inline-expansion blocks whose trailing value crosses the copied function's
    /// frame boundary. The copied body produces the physical value; its caller adapts or discards
    /// that value only after the frame's debug locals have ended.
    result_boundaries: HashSet<ExprId>,
    /// Discarded copied `Unit` values whose source closing line must remain physically anchored.
    /// Other copied `Unit` nodes carry source-map provenance without inventing an instruction.
    retained_unit_lines: HashSet<ExprId>,
    /// The body each lambda implementation an expansion consumed had, by implementation. An
    /// expansion clears a consumed implementation's body, so no backend emits an orphan, while the
    /// shared inline template that creates the lambda is expanded again by later calls.
    consumed_lambda_bodies: HashMap<super::FunId, ExprId>,
}

impl IrFile {
    /// Clear `function`'s body because an inline expansion now runs it only as copies, keeping the
    /// body for the later expansions of the shared template that creates it.
    pub(crate) fn consume_lambda_body(&mut self, function: super::FunId) {
        if let Some(body) = self.functions[function as usize].body.take() {
            self.inline_expansions
                .consumed_lambda_bodies
                .insert(function, body);
        }
    }

    /// Give a consumed lambda implementation back the body it had, when an earlier expansion
    /// cleared it.
    pub(crate) fn restore_consumed_lambda_body(&mut self, function: super::FunId) {
        let function_body = &mut self.functions[function as usize].body;
        if function_body.is_none() {
            *function_body = self
                .inline_expansions
                .consumed_lambda_bodies
                .get(&function)
                .copied();
        }
    }

    /// Forget the consumed bodies of the functions from `first` on, as a rolled-back lowering
    /// removes them.
    pub(crate) fn forget_consumed_lambda_bodies_from(&mut self, first: super::FunId) {
        self.inline_expansions
            .consumed_lambda_bodies
            .retain(|function, _| *function < first);
    }

    /// Record `copy` as copied from an inline function's own body.
    pub fn mark_inline_copy(&mut self, copy: ExprId) {
        self.inline_expansions.copies.insert(copy);
    }

    /// Record the declaration identity, owner, and source file whose body `copy` came from. An
    /// already-provenanced nested copy keeps its inner frames and appends this containing
    /// expansion.
    pub fn record_inline_copy_owner(
        &mut self,
        copy: ExprId,
        function: super::FunId,
        owner: Option<TypeName>,
        source: crate::fir::SourceFileId,
    ) {
        self.mark_inline_copy(copy);
        self.inline_expansions
            .provenance
            .entry(copy)
            .or_default()
            .push(IrInlineCopyProvenance {
                function,
                owner,
                source,
                call_line: None,
            });
    }

    /// Attach the source call line once the containing FIR expression has supplied it.
    pub fn record_inline_copy_call_line(&mut self, copy: ExprId, line: u32) {
        if line == 0 {
            return;
        }
        if let Some(provenance) = self
            .inline_expansions
            .provenance
            .get_mut(&copy)
            .and_then(|frames| frames.last_mut())
        {
            provenance.call_line.get_or_insert(line);
        }
    }

    pub fn inline_copy_provenance(&self, expression: ExprId) -> Option<&[IrInlineCopyProvenance]> {
        self.inline_expansions
            .provenance
            .get(&expression)
            .map(Vec::as_slice)
    }

    /// `expression` now holds code the call site supplied rather than the inline body's.
    pub(crate) fn unmark_inline_copy(&mut self, expression: ExprId) {
        self.inline_expansions.copies.remove(&expression);
        self.inline_expansions.provenance.remove(&expression);
        self.inline_expansions.result_boundaries.remove(&expression);
        self.inline_expansions
            .retained_unit_lines
            .remove(&expression);
    }

    /// A clone keeps what its source was: an inline copy (expanding an inline call copies an
    /// inline body that may already hold another expansion), or an operand left unread.
    pub fn copy_inline_copy_mark(&mut self, source: ExprId, target: ExprId) {
        self.inline_expansions.inherit(source, target);
    }

    /// Wrap `body`, the code an expansion spliced from a `crossinline` literal's body, in a block
    /// that is the crossinline scope's root. The root's origin is the fact, so every copy keeps
    /// it, and `body` keeps the origin it was lowered with (an inlined call's role among them).
    /// Returns the wrapper that takes `body`'s place.
    pub(crate) fn wrap_crossinline_body(&mut self, body: ExprId) -> ExprId {
        let wrapper = self.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(body),
        });
        if let Some(cause) = self.node_origin(body) {
            self.fir_origins.insert(
                wrapper,
                IrNodeOrigin::Synthetic {
                    cause,
                    kind: crate::fir::SyntheticOriginKind::CrossinlineLiteralBody,
                },
            );
        }
        wrapper
    }

    /// Whether `expression` is the root of code spliced from a `crossinline` literal's body.
    pub fn is_crossinline_body(&self, expression: ExprId) -> bool {
        matches!(
            self.fir_origins.get(&expression),
            Some(IrNodeOrigin::Synthetic {
                kind: crate::fir::SyntheticOriginKind::CrossinlineLiteralBody,
                ..
            })
        )
    }

    /// Whether `expression` was synthesized as a plugin expression operand (not written or mapped
    /// directly in the caller's source signature).
    pub fn is_plugin_operand(&self, expression: ExprId) -> bool {
        matches!(
            self.fir_origins.get(&expression),
            Some(IrNodeOrigin::Synthetic {
                kind: crate::fir::SyntheticOriginKind::PluginOperand,
                ..
            })
        )
    }

    pub fn is_inline_copy(&self, expression: ExprId) -> bool {
        self.inline_expansions.copies.contains(&expression)
    }

    /// Record `operand`, passed to an inline expansion, as never read by the inlined body.
    pub fn mark_unread_inline_operand(&mut self, operand: ExprId) {
        self.inline_expansions.unread_operands.insert(operand);
    }

    pub fn is_unread_inline_operand(&self, operand: ExprId) -> bool {
        self.inline_expansions.unread_operands.contains(&operand)
    }

    pub fn record_inline_declared_type(&mut self, declaration: ExprId, ty: Ty) {
        self.inline_expansions
            .declared_inline_types
            .insert(declaration, ty);
    }

    pub fn inline_declared_type(&self, declaration: ExprId) -> Option<Ty> {
        self.inline_expansions
            .declared_inline_types
            .get(&declaration)
            .copied()
    }

    /// The type parameter an inlined declaration keeps when it was declared at a non-reified one.
    /// kotlinc's inliner does not substitute such a parameter, so the local stays erased and holds
    /// the reference it is given: a boxed `Int` keeps its identity, and each use unboxes it. An
    /// inlined read of a property at such a parameter answers the same erased reference.
    pub fn erased_inline_declaration_type(&self, declaration: ExprId) -> Option<Ty> {
        self.inline_declared_type(declaration)
            .filter(|declared| declared.non_null().is_ty_param())
    }

    /// The declaration result a result-boundary wrapper has to check.
    ///
    /// A call or property read carries that type on itself. Blocks are transparent because
    /// argument ordering may have wrapped the producer in its evaluation statements. An inlined
    /// function whose result is an unreified type parameter records that parameter on the frame
    /// instead: the copied body may already be the template's own result coercion, or a producer
    /// whose recorded type was specialized, and neither of those still says the result is erased.
    pub fn declared_call_result(&self, mut expression: ExprId) -> Option<Ty> {
        let mut erased_inline = None;
        loop {
            if erased_inline.is_none() {
                erased_inline = self.erased_inline_declaration_type(expression);
            }
            match self.expr(expression) {
                IrExpr::Call { .. }
                | IrExpr::MethodCall { .. }
                | IrExpr::GetField { .. }
                | IrExpr::PropertyRead { .. } => {
                    return self.erased_or_recorded_result(expression, erased_inline);
                }
                IrExpr::Checked(operation)
                    if matches!(**operation, super::IrCheckedOperation::PropertyRead { .. }) =>
                {
                    return self.erased_or_recorded_result(expression, erased_inline);
                }
                IrExpr::Block {
                    value: Some(value), ..
                } => expression = *value,
                _ => return erased_inline,
            }
        }
    }

    /// A recorded type parameter is the declaration result. Once specialization has replaced it
    /// with the call's substitution, the frame's erased parameter is the one the check still uses.
    fn erased_or_recorded_result(
        &self,
        expression: ExprId,
        erased_inline: Option<Ty>,
    ) -> Option<Ty> {
        let recorded = self.call_declared_ret.get(&expression).copied();
        match recorded {
            Some(recorded) if recorded.non_null().is_ty_param() => Some(recorded),
            _ => erased_inline.or(recorded),
        }
    }

    /// The slot of every inlined declaration in `root`'s value namespace that keeps a type
    /// parameter's erasure ([`Self::erased_inline_declaration_type`]), at that type. A backend
    /// reading such a slot before it lowers the declaration knows the value is stored erased.
    pub fn erased_inline_value_slot_types(&self, root: ExprId) -> HashMap<u32, Ty> {
        super::value_namespace_expressions(self, root)
            .into_iter()
            .filter_map(|expression| match self.expr(expression) {
                IrExpr::Variable { index, .. } => self
                    .erased_inline_declaration_type(expression)
                    .map(|erased| (*index, erased)),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn inline_declared_types(&self) -> impl Iterator<Item = Ty> + '_ {
        self.inline_expansions
            .declared_inline_types
            .values()
            .copied()
    }

    pub(crate) fn inline_declared_types_mut(&mut self) -> impl Iterator<Item = &mut Ty> {
        self.inline_expansions.declared_inline_types.values_mut()
    }

    pub(crate) fn inline_declared_type_mut(&mut self, declaration: ExprId) -> Option<&mut Ty> {
        self.inline_expansions
            .declared_inline_types
            .get_mut(&declaration)
    }

    /// Mark `binding`, which copies a local nothing writes during an inline call into a parameter
    /// declared as `parameter`, as that call's local operand. `cause` is the checked origin the
    /// argument was lowered from.
    pub(crate) fn mark_inline_local_operand(
        &mut self,
        binding: ExprId,
        cause: crate::fir::OriginId,
        parameter: Ty,
    ) {
        self.fir_origins.insert(
            binding,
            IrNodeOrigin::Synthetic {
                cause,
                kind: crate::fir::SyntheticOriginKind::InlineLocalOperand,
            },
        );
        self.record_inline_declared_type(binding, parameter);
    }

    /// `binding` is also the store of the parameter it binds, so it keeps storage of its own.
    pub(crate) fn unmark_inline_local_operand(&mut self, binding: ExprId) {
        if self.is_inline_local_operand(binding) {
            self.fir_origins.remove(&binding);
        }
    }

    /// Whether `binding` is an inline call's local operand (see [`Self::mark_inline_local_operand`]).
    pub fn is_inline_local_operand(&self, binding: ExprId) -> bool {
        matches!(
            self.fir_origins.get(&binding),
            Some(IrNodeOrigin::Synthetic {
                kind: crate::fir::SyntheticOriginKind::InlineLocalOperand,
                ..
            })
        )
    }

    /// Whether `expression` is the `Unit` value a checked coercion produced after its effect,
    /// rather than a `Unit` the source wrote.
    pub fn is_unit_coercion_value(&self, expression: ExprId) -> bool {
        matches!(
            self.fir_origins.get(&expression),
            Some(IrNodeOrigin::Synthetic {
                kind: crate::fir::SyntheticOriginKind::UnitCoercion,
                ..
            })
        )
    }

    pub(crate) fn mark_inline_result_boundary(&mut self, expression: ExprId) {
        self.inline_expansions.result_boundaries.insert(expression);
    }

    pub fn is_inline_result_boundary(&self, expression: ExprId) -> bool {
        self.inline_expansions
            .result_boundaries
            .contains(&expression)
    }

    pub(crate) fn retain_inline_unit_line(&mut self, expression: ExprId) {
        self.inline_expansions
            .retained_unit_lines
            .insert(expression);
    }

    pub fn retains_inline_unit_line(&self, expression: ExprId) -> bool {
        self.inline_expansions
            .retained_unit_lines
            .contains(&expression)
    }

    pub(crate) fn remap_inline_copy_owners(
        &mut self,
        names: &crate::fx_hash::HashMap<TypeName, TypeName>,
    ) {
        for provenance in self.inline_expansions.provenance.values_mut() {
            for frame in provenance {
                if let Some(owner) = &mut frame.owner {
                    *owner = names.get(owner).copied().unwrap_or(*owner);
                }
            }
        }
    }
}

impl InheritedFacts for InlineExpansions {
    fn inherit(&mut self, source: ExprId, target: ExprId) {
        let Self {
            copies,
            unread_operands,
            provenance,
            declared_inline_types,
            result_boundaries,
            retained_unit_lines,
            // Keyed by function, not expression: `forget_consumed_lambda_bodies_from` prunes it.
            consumed_lambda_bodies: _,
        } = self;
        copies.inherit(source, target);
        unread_operands.inherit(source, target);
        // A copy placed in a frame that already has provenance keeps those frames and appends
        // the source's.
        if let Some(frames) = provenance.get(&source).cloned() {
            provenance.entry(target).or_default().extend(frames);
        }
        declared_inline_types.inherit(source, target);
        result_boundaries.inherit(source, target);
        retained_unit_lines.inherit(source, target);
    }

    fn truncate_from(&mut self, first: ExprId) {
        let Self {
            copies,
            unread_operands,
            provenance,
            declared_inline_types,
            result_boundaries,
            retained_unit_lines,
            // Keyed by function, not expression: `forget_consumed_lambda_bodies_from` prunes it.
            consumed_lambda_bodies: _,
        } = self;
        for facts in [
            copies as &mut dyn InheritedFacts,
            unread_operands,
            provenance,
            declared_inline_types,
            result_boundaries,
            retained_unit_lines,
        ] {
            facts.truncate_from(first);
        }
    }
}
