//! The checked types every expression node carries, kotlinc's `IrExpression.type`.
//!
//! A type belongs to the node, not to a table a pass must remember: it lives in a column parallel
//! to [`IrFile::exprs`], so a copy of the node takes it with the node's other facts
//! ([`InheritedFacts`]).

use super::expression_copy::InheritedFacts;
use super::{ExprId, IrFile};
use crate::types::Ty;

/// The types of one expression node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrNodeTypes {
    /// The expression's logical (source) type as the checker inferred it, recorded verbatim by
    /// lowering and never erased. The value-class pass reads it to recover the representation of a
    /// value whose node alone is ambiguous: a library call returns a physical `Object`, but its
    /// logical type may be a value class (`runCatching {…}: Result`). Target-neutral rewrites that
    /// keep a value in a new temporary read [`Self::physical`] first, when a backend has already
    /// changed the representation, and this type otherwise.
    pub logical: Option<Ty>,
    /// The physical type before a semantic read coercion.
    pub physical: Option<Ty>,
    /// The value carries kotlinc's `EnhancedNullability`: a Java result enhanced to not-null by
    /// the declarations it overrides (`ArrayList<Int>.get`). The checker decides it; a target maps
    /// it to its representation. A copy of the node keeps it.
    pub enhanced: bool,
    /// The node reads a binding narrowed by a smart cast that its consumer takes unnarrowed.
    /// kotlinc's implicit-not-null lowering repositions its shared builder at every type operator
    /// it visits inside a checked value, so the check of such a value reads at this node's line.
    /// A copy of the node keeps it.
    pub smart_cast_read: bool,
}

/// The types of every expression node, by [`ExprId`].
#[derive(Default)]
pub struct IrNodeTypeColumn {
    nodes: Vec<IrNodeTypes>,
}

impl IrNodeTypeColumn {
    fn get(&self, expression: ExprId) -> IrNodeTypes {
        self.nodes
            .get(expression as usize)
            .copied()
            .unwrap_or_default()
    }

    fn get_mut(&mut self, expression: ExprId) -> &mut IrNodeTypes {
        let index = expression as usize;
        if self.nodes.len() <= index {
            self.nodes.resize(index + 1, IrNodeTypes::default());
        }
        &mut self.nodes[index]
    }

    fn existing_mut(&mut self, expression: ExprId) -> Option<&mut IrNodeTypes> {
        self.nodes.get_mut(expression as usize)
    }

    fn all(&self) -> impl Iterator<Item = (ExprId, IrNodeTypes)> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .map(|(expression, types)| (expression as ExprId, *types))
    }
}

impl IrNodeTypeColumn {
    /// The checked logical type of `expression`.
    pub fn logical(&self, expression: ExprId) -> Option<Ty> {
        self.get(expression).logical
    }

    /// The physical type `expression` has before a semantic read coercion.
    pub fn physical(&self, expression: ExprId) -> Option<Ty> {
        self.get(expression).physical
    }
}

impl InheritedFacts for IrNodeTypeColumn {
    fn inherit(&mut self, source: ExprId, target: ExprId) {
        let IrNodeTypes {
            logical,
            physical,
            enhanced,
            smart_cast_read,
        } = self.get(source);
        let copy = self.get_mut(target);
        copy.enhanced |= enhanced;
        copy.smart_cast_read |= smart_cast_read;
        if logical.is_some() {
            copy.logical = logical;
        }
        if physical.is_some() {
            copy.physical = physical;
        }
    }

    fn relocate(&mut self, source: ExprId, target: ExprId) {
        // The replacement keeps the source expression's logical type, while its physical result
        // belongs to the new invocation. The lowering that changes the invocation ABI may then
        // clear or replace that transferred physical carrier explicitly.
        let physical = self.get_mut(source).physical.take();
        if let Some(physical) = physical {
            self.get_mut(target).physical = Some(physical);
        }
    }

    fn truncate_from(&mut self, first: ExprId) {
        self.nodes.truncate(first as usize);
    }
}

impl IrFile {
    /// Give `target` the types `source` has.
    pub fn copy_types(&mut self, source: ExprId, target: ExprId) {
        self.types.inherit(source, target);
    }

    /// The node types, for a view that borrows them beside other parts of the file.
    pub fn node_types(&self) -> &IrNodeTypeColumn {
        &self.types
    }

    /// The checked logical type of `expression`.
    pub fn logical_type(&self, expression: ExprId) -> Option<Ty> {
        self.types.get(expression).logical
    }

    /// The physical type `expression` has before a semantic read coercion.
    pub fn physical_type(&self, expression: ExprId) -> Option<Ty> {
        self.types.get(expression).physical
    }

    /// The type `expression`'s value is carried at: its physical type when a backend or a lowering
    /// recorded one, otherwise its logical type. Target-neutral rewrites that keep a value in a new
    /// temporary read this one type.
    pub fn carried_type(&self, expression: ExprId) -> Option<Ty> {
        let types = self.types.get(expression);
        types.physical.or(types.logical)
    }

    /// Whether `expression`'s value carries `EnhancedNullability`.
    pub fn is_enhanced_value(&self, expression: ExprId) -> bool {
        self.types.get(expression).enhanced
    }

    pub fn mark_enhanced_value(&mut self, expression: ExprId) {
        self.types.get_mut(expression).enhanced = true;
    }

    /// Whether `expression` is a smart-cast read its consumer takes unnarrowed.
    pub fn is_smart_cast_read(&self, expression: ExprId) -> bool {
        self.types.get(expression).smart_cast_read
    }

    pub fn mark_smart_cast_read(&mut self, expression: ExprId) {
        self.types.get_mut(expression).smart_cast_read = true;
    }

    pub fn set_logical_type(&mut self, expression: ExprId, ty: Ty) {
        self.types.get_mut(expression).logical = Some(ty);
    }

    pub fn set_physical_type(&mut self, expression: ExprId, ty: Ty) {
        self.types.get_mut(expression).physical = Some(ty);
    }

    /// Give `expression` the logical type `ty` unless it already has one.
    pub fn set_logical_type_if_absent(&mut self, expression: ExprId, ty: Ty) {
        self.types.get_mut(expression).logical.get_or_insert(ty);
    }

    /// Give `expression` the physical type `ty` unless it already has one.
    pub fn set_physical_type_if_absent(&mut self, expression: ExprId, ty: Ty) {
        self.types.get_mut(expression).physical.get_or_insert(ty);
    }

    /// Remove `expression`'s logical type, returning it.
    pub fn take_logical_type(&mut self, expression: ExprId) -> Option<Ty> {
        self.types.existing_mut(expression)?.logical.take()
    }

    /// Remove `expression`'s physical type, returning it.
    pub fn take_physical_type(&mut self, expression: ExprId) -> Option<Ty> {
        self.types.existing_mut(expression)?.physical.take()
    }

    /// `expression`'s logical type, to rewrite in place.
    pub(crate) fn logical_type_mut(&mut self, expression: ExprId) -> Option<&mut Ty> {
        self.types.existing_mut(expression)?.logical.as_mut()
    }

    /// `expression`'s physical type, to rewrite in place.
    pub(crate) fn physical_type_mut(&mut self, expression: ExprId) -> Option<&mut Ty> {
        self.types.existing_mut(expression)?.physical.as_mut()
    }

    /// Every expression with a logical type, in arena order.
    pub fn logical_types(&self) -> impl Iterator<Item = (ExprId, Ty)> + '_ {
        self.types
            .all()
            .filter_map(|(expression, types)| Some((expression, types.logical?)))
    }

    /// Every expression with a physical type, in arena order.
    pub(crate) fn physical_types(&self) -> impl Iterator<Item = (ExprId, Ty)> + '_ {
        self.types
            .all()
            .filter_map(|(expression, types)| Some((expression, types.physical?)))
    }

    /// Rewrite every recorded logical and physical type in place.
    pub(crate) fn rewrite_types(&mut self, mut rewrite: impl FnMut(Ty) -> Ty) {
        for types in &mut self.types.nodes {
            for ty in [&mut types.logical, &mut types.physical]
                .into_iter()
                .flatten()
            {
                *ty = rewrite(*ty);
            }
        }
    }
}
