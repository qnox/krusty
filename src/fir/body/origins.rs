//! Where each FIR node came from: a source span, or the node a synthetic one was made for.

use super::super::header::{next_id, OriginId, SourceFileId};
use crate::diag::Span;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyntheticOriginKind {
    ImplicitReceiver,
    ImplicitConversion,
    DefaultArgument,
    VarargArray,
    StringTemplateLiteral,
    MissingElseUnit,
    GeneratedAccessor,
    GeneratedControlFlow,
    /// A backend lowering's in-place realization of a call of an inline function that kotlinc
    /// inlines, such as the `toInt()` an unsigned counted loop converts a bound with: the call
    /// leaves no dispatch of its own, only the end of an inlined call.
    InlinedCall,
    /// A backend lowering's call of an inline conversion member that kotlinc inlines in the
    /// middle of an operand, such as the `toUInt()` a mixed-width unsigned membership converts a
    /// bound with. The operand holding it is marked at its line before its first instruction.
    InlinedConversion,
    /// An implicit context argument a call passes. kotlinc builds it without source offsets, so it
    /// carries no line of its own: the call's line is marked at its dispatch.
    ContextArgument,
    /// A script statement's read of an implicit receiver from its constructor parameter. kotlinc
    /// builds it without source offsets too, so the call's line is marked after it.
    ScriptReceiver,
    /// The `null` `thisRef` argument a top-level or local delegated property passes to
    /// `provideDelegate`. kotlinc builds it without source offsets, so the property reference's
    /// load marks the call's line instead.
    DelegateNullThisRef,
    /// An operand a compiler plugin's expression plan composes from a frontend-selected
    /// declaration rather than from source syntax, such as the companion accessor call that
    /// supplies kotlinx's `serializer<T>()`. It belongs to the planned expression's line.
    PluginOperand,
    /// The root of a `crossinline` literal's body an inline expansion spliced into its caller.
    /// kotlinc reaches private declarations from such a body through accessors wherever the body
    /// runs, so the origin outlives every copy of the node.
    CrossinlineLiteralBody,
    /// An inline call's binding of a parameter to a plain local argument that nothing writes
    /// during the call. Reading the binding or the local is the same value, so a backend may give
    /// the binding the local's own storage. The parameter's declared type is the binding's
    /// recorded inline declaration type. The origin outlives every copy of the node.
    InlineLocalOperand,
    /// A directly invoked lambda or callable reference (`{ ... }()`, `(::f)(x)`) expanded in
    /// place into a block (`kotlinc`'s `DirectInvokeOptimizationLowering`). The block carries no
    /// start/source offset of its own, while keeping the invocation's closing line for an
    /// enclosing expression body's implicit return.
    DirectInvokeBlock,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    Source {
        file: SourceFileId,
        span: Span,
    },
    Synthetic {
        cause: OriginId,
        kind: SyntheticOriginKind,
    },
}

/// The origins of one module. Pass 1 records the origins of everything it retains; once the
/// module is frozen, each source file checks its bodies against a [`fork`](Self::fork) that reads
/// those and records its own after them.
#[derive(Debug, Default)]
pub struct OriginStore {
    /// The origins every fork reads, fixed when the module was frozen.
    frozen: Option<Arc<Vec<Origin>>>,
    /// The origins recorded here since, numbered after the frozen ones.
    local: Vec<Origin>,
}

impl OriginStore {
    pub fn source(&mut self, file: SourceFileId, span: Span) -> OriginId {
        self.push(Origin::Source { file, span })
    }

    pub fn synthetic(&mut self, cause: OriginId, kind: SyntheticOriginKind) -> OriginId {
        assert!(
            self.get(cause).is_some(),
            "a synthetic FIR origin must reference an existing cause"
        );
        self.push(Origin::Synthetic { cause, kind })
    }

    fn frozen(&self) -> &[Origin] {
        self.frozen.as_deref().map_or(&[], Vec::as_slice)
    }

    fn push(&mut self, origin: Origin) -> OriginId {
        let id = OriginId::from_raw(next_id(self.len(), "origins"));
        self.local.push(origin);
        id
    }

    pub fn get(&self, id: OriginId) -> Option<Origin> {
        let index = id.raw() as usize;
        let frozen = self.frozen();
        match index.checked_sub(frozen.len()) {
            None => frozen.get(index).copied(),
            Some(local) => self.local.get(local).copied(),
        }
    }

    /// Fix every origin recorded so far as the part all later forks share.
    pub fn freeze(&mut self) {
        if self.local.is_empty() && self.frozen.is_some() {
            return;
        }
        let mut origins = self.frozen.take().map_or_else(Vec::new, |frozen| {
            Arc::try_unwrap(frozen).unwrap_or_else(|shared| shared.to_vec())
        });
        origins.append(&mut self.local);
        self.frozen = Some(Arc::new(origins));
    }

    /// A store that reads the frozen origins and keeps what it records to itself. Two forks number
    /// their own origins alike, so an origin id is meaningful only with the store that issued it.
    pub fn fork(&self) -> Self {
        assert!(
            self.local.is_empty(),
            "an origin store is frozen before it is forked"
        );
        Self {
            frozen: self.frozen.clone(),
            local: Vec::new(),
        }
    }

    /// The source occurrence that ultimately caused `id`.
    ///
    /// A synthetic origin can only name an origin already stored by [`Self::synthetic`], so this
    /// chain is finite by construction and needs no arbitrary traversal limit.
    pub fn source_span(&self, mut id: OriginId) -> Option<(SourceFileId, Span)> {
        loop {
            match self.get(id)? {
                Origin::Source { file, span } => return Some((file, span)),
                Origin::Synthetic { cause, .. } => id = cause,
            }
        }
    }

    pub fn len(&self) -> usize {
        self.frozen().len() + self.local.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(in crate::fir) fn storage_payload_bytes(&self) -> usize {
        self.len() * std::mem::size_of::<Origin>()
    }
}

/// Body-local synthetic origin roles checked by FIR lowering without consulting the module origin
/// table.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct BodySyntheticOrigins {
    inlined_call_conversions: crate::fx_hash::HashSet<OriginId>,
    plugin_operands: crate::fx_hash::HashSet<OriginId>,
}

impl BodySyntheticOrigins {
    pub(super) fn record_inlined_call_conversion(&mut self, origin: OriginId) {
        self.inlined_call_conversions.insert(origin);
    }

    pub(super) fn is_inlined_call_conversion(&self, origin: OriginId) -> bool {
        self.inlined_call_conversions.contains(&origin)
    }

    pub(super) fn record_plugin_operand(&mut self, origin: OriginId) {
        self.plugin_operands.insert(origin);
    }

    pub(super) fn is_plugin_operand(&self, origin: OriginId) -> bool {
        self.plugin_operands.contains(&origin)
    }
}

impl super::FirBody {
    pub(crate) fn record_inlined_call_conversion(&mut self, origin: OriginId) {
        self.synthetic_origins
            .record_inlined_call_conversion(origin);
    }

    pub(crate) fn is_inlined_call_conversion(&self, origin: OriginId) -> bool {
        self.synthetic_origins.is_inlined_call_conversion(origin)
    }

    pub(crate) fn record_plugin_operand_origin(&mut self, origin: OriginId) {
        self.synthetic_origins.record_plugin_operand(origin);
    }

    pub(crate) fn is_plugin_operand_origin(&self, origin: OriginId) -> bool {
        self.synthetic_origins.is_plugin_operand(origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: u32) -> Span {
        Span::new(start, start + 1)
    }

    #[test]
    fn a_fork_reads_the_frozen_origins_and_keeps_its_own_from_other_forks() {
        let file = SourceFileId::from_raw(0);
        let mut module = OriginStore::default();
        let retained = module.source(file, span(1));
        module.freeze();

        let mut first = module.fork();
        let mut second = module.fork();
        let in_first = first.source(file, span(2));
        let derived = first.synthetic(retained, SyntheticOriginKind::DefaultArgument);
        let in_second = second.source(file, span(3));

        assert_eq!(first.source_span(retained), Some((file, span(1))));
        assert_eq!(first.source_span(in_first), Some((file, span(2))));
        assert_eq!(first.source_span(derived), Some((file, span(1))));
        assert_eq!(second.source_span(in_second), Some((file, span(3))));
        assert_eq!(
            in_first, in_second,
            "forks number their origins independently"
        );
        assert_eq!((module.len(), first.len(), second.len()), (1, 3, 2));
        assert_eq!(module.get(in_first), None);
    }

    #[test]
    fn freezing_again_keeps_the_ids_already_issued() {
        let file = SourceFileId::from_raw(0);
        let mut module = OriginStore::default();
        let first = module.source(file, span(1));
        module.freeze();
        let second = module.source(file, span(2));
        module.freeze();

        let fork = module.fork();
        assert_eq!(fork.source_span(first), Some((file, span(1))));
        assert_eq!(fork.source_span(second), Some((file, span(2))));
    }
}
