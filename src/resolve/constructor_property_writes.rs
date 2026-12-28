//! Writes that initialize a `val` from a constructor or an `init` block, and the flow fact such a
//! write leaves behind. `p = v` and `this.p = v` are the same initialization, so both spellings
//! record it here.

use super::scope::{PathProperty, PathRoot, PropertyPathStability};
use super::*;

/// The `val` a constructor write initializes, on the receiver carrying it.
pub(super) struct InitializedProperty<'a> {
    pub(super) receiver_identity: (usize, usize),
    pub(super) owner: TypeName,
    pub(super) name: &'a str,
    pub(super) ty: Ty,
}

impl Checker<'_> {
    /// The receiver identity `this.name = …` initializes, when a constructor scope published the
    /// one permission to write that `val` on its dispatch-property binding.
    pub(super) fn deferred_constructor_receiver(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
        name: &str,
        owner: TypeName,
    ) -> Option<(usize, usize)> {
        if !matches!(self.file.expr(receiver), Expr::Name(this) if this == "this") {
            return None;
        }
        scope.ancestors().find_map(|rung| {
            let local = rung.own_binding(name, Ns::Value)?.value()?;
            match local.origin {
                ReceiverFnValueOrigin::DispatchProperty {
                    owner: binding_owner,
                    receiver_identity,
                    ..
                } if local.is_var && binding_owner == owner => Some(receiver_identity),
                _ => None,
            }
        })
    }

    /// Initializing a `val` is a stable write: later reads through the same dispatch receiver see
    /// the assigned value's type (`func = {}; func()`).
    pub(super) fn record_initialized_property(
        &mut self,
        scope: &CheckerScope<'_>,
        property: InitializedProperty<'_>,
        value: ExprId,
        value_ty: Ty,
    ) {
        let InitializedProperty {
            receiver_identity,
            owner,
            name,
            ty,
        } = property;
        let path =
            NarrowPath::root_only(PathRoot::Receiver(receiver_identity)).then(PathProperty {
                owner,
                name: name.to_string(),
                ty,
                stability: PropertyPathStability::Stable,
            });
        if let Some(implications) = self.value_implications(scope, value, ty) {
            scope.record_value_implications(path.clone(), implications);
        }
        if let Some(narrowed) =
            self.assignment_narrowing_for_value(name, ty, value, value_ty, self.span(value))
        {
            self.record_path_narrowing(scope, path, narrowed);
        }
    }
}
