//! Realization of a member call on an `expect` class that an `actual typealias` actualizes.
//!
//! In a refined fragment hierarchy a common source binds `expect class NSInteger { operator fun
//! compareTo(other: Long): Int }` by its own declaration, so overload selection runs over the
//! members the `expect` declares. Every target realizes the aliased class, and the `expect`
//! declares no body to call, so the selected member is realized as the aliased class's member with
//! the same parameter types, as kotlinc's actualization does. The published actualization decides
//! which classifier that is; the member is read from that classifier's own declarations.

use super::{Checker, ResolvedCall};
use crate::symbol_resolver::ResolvedMember;
use crate::types::Ty;

impl Checker<'_> {
    /// Replace every selected `expect` member by the member that realizes it. This runs once the
    /// body's selections are final, before their declaring receivers are published.
    pub(super) fn realize_expect_member_calls(&mut self) {
        if !self
            .resolved_index
            .is_some_and(|index| index.source_fragments().has_aliased_expects())
        {
            return;
        }
        let realize = |checker: &Self, call: &ResolvedCall| match call {
            ResolvedCall::Member(selected) => checker
                .realized_expect_member(selected)
                .map(ResolvedCall::Member),
            _ => None,
        };
        let calls = self
            .resolved_calls
            .iter()
            .filter_map(|(key, call)| Some((*key, realize(self, call)?)))
            .collect::<Vec<_>>();
        for (key, call) in calls {
            self.resolved_calls.insert(key, call);
        }
        let operators = self
            .resolved_operator_calls
            .iter()
            .filter_map(|(key, call)| Some((*key, realize(self, call)?)))
            .collect::<Vec<_>>();
        for (key, call) in operators {
            self.resolved_operator_calls.insert(key, call);
        }
        let statements = self
            .resolved_stmt_operator_calls
            .iter()
            .filter_map(|(key, call)| Some((*key, realize(self, call)?)))
            .collect::<Vec<_>>();
        for (key, call) in statements {
            self.resolved_stmt_operator_calls.insert(key, call);
        }
    }

    fn realized_expect_member(&self, selected: &ResolvedMember) -> Option<ResolvedMember> {
        let index = self.resolved_index?;
        let declaration = selected.member.stable_declaration?;
        let owner = index.declaration_header(declaration)?.owner?;
        if !index
            .declaration_header(owner)?
            .flags
            .has(crate::fir::DeclarationFlags::EXPECT)
        {
            return None;
        }
        let expect = index.classifier_header(owner)?.classifier;
        if !index.source_fragments().is_aliased_expect(expect) {
            return None;
        }
        let target = index.type_alias_by_identity(expect)?.target;
        let receiver = Ty::obj_name(target);
        let same = |declared: Ty, actual: Ty| {
            declared.is_nullable() == actual.is_nullable()
                && (declared.non_null() == actual.non_null()
                    || (declared.non_null().obj_internal() == Some(expect)
                        && actual.non_null().obj_internal() == Some(target)))
        };
        let callables = self
            .resolver()
            .receiver_callables(receiver, &selected.member.name);
        let mut matching = callables.functions().iter().filter(|function| {
            function.kind == crate::libraries::FnKind::Member
                && function.callable.params.len() == selected.member.params.len()
                && function
                    .callable
                    .params
                    .iter()
                    .zip(&selected.member.params)
                    .all(|(actual, declared)| same(*declared, *actual))
        });
        let function = matching.next()?;
        // Two members that differ only by their results do not select one realization.
        if matching.next().is_some() {
            return None;
        }
        Some(
            self.resolver()
                .commit_selected_member_function(receiver, function.clone()),
        )
    }
}
