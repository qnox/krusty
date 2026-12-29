//! Overrides of supertype members, recorded for the dependency classes checked code names.
//!
//! A generic body is checked against its bounds, so a call in it names the bound's member. Where
//! the body is expanded with a type argument nothing extends, the member that runs is known, and
//! is recorded here while the checker owns the provider: from a source unit's checked expression
//! types and type arguments, and from the types of a dependency body when it is ingested. Any
//! value such an expansion computes has a type one of the two names.

use crate::fir::{ExternalCallableId, ExternalMemberFacts};
use crate::fx_hash::HashSet;
use crate::symbol_resolver::class_member_overrides;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

use super::super::Checker;
use super::record_member;

/// Record the overrides of every class nothing extends that the checked unit's expression types
/// and type arguments name.
pub(super) fn record_checked_unit(
    facts: &mut ExternalMemberFacts,
    checker: &Checker<'_>,
) -> Result<(), ExternalCallableId> {
    let generic_arguments = checker
        .selected_generic_calls
        .values()
        .chain(
            checker
                .resolved_operator_calls
                .values()
                .filter_map(|call| call.generic.as_deref()),
        )
        .flat_map(|call| call.materialized_arguments())
        .map(|(_, argument)| argument);
    let types = checker.expr_types.iter().copied().chain(generic_arguments);
    record_class_overrides(facts, checker.libraries, types)
}

/// Record the overrides of every class nothing extends that `types` name.
pub(crate) fn record_class_overrides(
    facts: &mut ExternalMemberFacts,
    source: &dyn SymbolSource,
    types: impl Iterator<Item = Ty>,
) -> Result<(), ExternalCallableId> {
    let Some(memo) = source.class_member_override_memo() else {
        return Ok(());
    };
    let mut seen = HashSet::default();
    let mut classes: Vec<TypeName> = Vec::new();
    for ty in types {
        if seen.insert(ty) {
            crate::ir::referenced_classifiers::collect_classifier_names(ty, &mut classes);
        }
    }
    for class in classes {
        if facts.class_overrides.contains_key(&class) {
            continue;
        }
        let overrides = memo.get_or_compute(class, || class_member_overrides(source, class));
        for declaration in &overrides {
            record_member(
                &mut facts.builtin_implementations,
                source,
                declaration.function,
            )?;
        }
        if !overrides.is_empty() {
            facts.class_overrides.insert(class, overrides);
        }
    }
    Ok(())
}
