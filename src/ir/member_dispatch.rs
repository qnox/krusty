//! Checked member-dispatch facts recorded per call or property-access expression.
//!
//! Common lowering records both the receiver's static dispatch classifier and any intersection
//! fake-override sibling declarations merged into that call's slot. Grouping them keeps
//! expression copies, relocations, and arena truncations aligned.

use crate::fir::ResolvedFunctionOverrideTarget;
use crate::fx_hash::HashMap;
use crate::types::TypeName;

use super::expression_copy::InheritedFacts;
use super::ExprId;

#[derive(Default)]
pub struct MemberDispatchFacts {
    /// Member call or property access `ExprId` → the classifier its dispatch receiver statically
    /// has, after smart casts: the class the member was selected through, whether this module or a
    /// dependency declares it. A type-parameter receiver records nothing. What a target names for
    /// the call is its own decision.
    pub classes: HashMap<ExprId, TypeName>,
    /// Call `ExprId` → other inherited declarations merged into the call's intersection
    /// fake-override slot, carried so target backends can pick the descriptor along supertype
    /// preorder without re-running overload matching.
    pub fake_override_siblings: HashMap<ExprId, Box<[ResolvedFunctionOverrideTarget]>>,
}

impl MemberDispatchFacts {
    /// The classifier the dispatch receiver of `expression` statically has.
    pub fn class(&self, expression: ExprId) -> Option<TypeName> {
        self.classes.get(&expression).copied()
    }

    #[deny(unused_variables)]
    pub fn copy_entry(&mut self, source: ExprId, target: ExprId) {
        let Self {
            classes,
            fake_override_siblings,
        } = self;
        classes.inherit(source, target);
        fake_override_siblings.inherit(source, target);
    }

    #[deny(unused_variables)]
    pub fn move_entry(&mut self, source: ExprId, target: ExprId) {
        let Self {
            classes,
            fake_override_siblings,
        } = self;
        classes.relocate(source, target);
        fake_override_siblings.relocate(source, target);
    }
}

impl InheritedFacts for MemberDispatchFacts {
    fn inherit(&mut self, source: ExprId, target: ExprId) {
        self.copy_entry(source, target);
    }

    fn relocate(&mut self, source: ExprId, target: ExprId) {
        self.move_entry(source, target);
    }

    #[deny(unused_variables)]
    fn truncate_from(&mut self, first: ExprId) {
        let Self {
            classes,
            fake_override_siblings,
        } = self;
        classes.truncate_from(first);
        fake_override_siblings.truncate_from(first);
    }
}
