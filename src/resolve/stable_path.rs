//! Stability and declared-type reads for smart-cast access paths.

use super::scope::{PathRoot, PropertyPathStability};
use super::{Checker, CheckerScope, NarrowPath, ReceiverFnValueOrigin, Span, Ty};
use crate::libraries::PropertyReadStability;

mod smart_cast_local_declaration;

/// Bounded view of the checker facts needed to decide whether an access path can be read twice.
pub(super) struct StablePathRead<'checker, 'source> {
    checker: &'checker Checker<'source>,
}

impl<'checker, 'source> StablePathRead<'checker, 'source> {
    pub(super) fn new(checker: &'checker Checker<'source>) -> Self {
        Self { checker }
    }

    /// The declared type of a stable access path. `None` means some read can change between the
    /// proof and its later use, so retaining a smart cast would be unsound.
    pub(super) fn ty(&self, scope: &CheckerScope<'_>, path: &NarrowPath, site: Span) -> Option<Ty> {
        let mut ty = match &path.root {
            PathRoot::Receiver(identity) => {
                let receiver = self
                    .checker
                    .implicit_receivers(scope)
                    .into_iter()
                    .find(|receiver| receiver.identity == *identity)?;
                // A property of a smart-cast `this` is read through the narrowed receiver.
                if receiver.current {
                    self.checker
                        .actual_this_narrow(scope)
                        .unwrap_or(receiver.ty)
                } else {
                    receiver.ty
                }
            }
            PathRoot::Value(identity) => {
                let (name, local) = self.checker.visible_flow_value(scope, *identity)?;
                if local.is_var
                    && (!path.segments.is_empty()
                        || !matches!(local.origin, ReceiverFnValueOrigin::Local)
                        || self.checker.closure_reassigned_before(&name, site))
                {
                    return None;
                }
                if local.has_unstable_delegated_read() {
                    return None;
                }
                // A top-level property at the root of a longer path re-enters its accessor.
                if !path.segments.is_empty()
                    && !matches!(local.origin, ReceiverFnValueOrigin::Local)
                {
                    return None;
                }
                // A write below a smart-cast shadow leaves its read fact on the current edge. A
                // value known to be null proves nothing about its type: a later proof starts from
                // the declaration (`b = null; if (b != null) b.length` reads `String`).
                match self.checker.local_narrowing(scope, &name) {
                    Some(fact) if fact.non_null() == Ty::Nothing => local.declared_ty,
                    Some(fact) => fact,
                    None => local.ty,
                }
            }
            // The accessor's own field is read directly, so a longer path through it is a member
            // read of the field's value, whose segments carry their own stability.
            PathRoot::BackingField { stable, .. } => self.checker.field_ty.filter(|_| *stable)?,
            // A top-level property at the root of a longer path re-enters its accessor.
            PathRoot::TopLevel(property) => {
                return (property.stability == PropertyPathStability::Stable
                    && path.segments.is_empty())
                .then_some(property.ty);
            }
        };
        // Each segment is the declaration its read selected, with that selection's stability.
        for segment in &path.segments {
            ty.non_null().obj_internal()?;
            ty = (segment.stability == PropertyPathStability::Stable).then_some(segment.ty)?;
        }
        Some(ty)
    }

    /// The declared type a smart cast on `path` starts from, before any flow narrowing: a local's
    /// declaration, or the declaration selected by the path's last property read
    /// (`delegate is B` on a member `val delegate: A` keeps `A` beside `B`).
    pub(super) fn declared_ty(&self, scope: &CheckerScope<'_>, path: &NarrowPath) -> Option<Ty> {
        match (&path.root, path.segments.last()) {
            (_, Some(segment)) => Some(segment.ty),
            (PathRoot::Value(identity), None) => self
                .checker
                .visible_flow_value(scope, *identity)
                .map(|(_, local)| local.declared_ty),
            (PathRoot::TopLevel(property), None) => Some(property.ty),
            (PathRoot::BackingField { .. }, None) => self.checker.field_ty,
            // The receiver's own declared type, before any proof about `this`.
            (PathRoot::Receiver(identity), None) => self
                .checker
                .declared_implicit_receivers(scope)
                .into_iter()
                .find(|receiver| receiver.identity == *identity)
                .map(|receiver| receiver.declared_ty),
        }
    }
}

impl PropertyPathStability {
    pub(super) fn for_read(
        stability: PropertyReadStability,
        receiver_final: bool,
        value_class_components: bool,
    ) -> Self {
        if stability.permits(receiver_final, value_class_components) {
            return Self::Stable;
        }
        match stability {
            PropertyReadStability::Mutable => Self::Mutable,
            PropertyReadStability::Delegated => Self::Delegated,
            PropertyReadStability::CustomGetter | PropertyReadStability::StableOnFinalReceiver => {
                Self::OpenOrCustomGetter
            }
            _ => Self::Unstable,
        }
    }
}
