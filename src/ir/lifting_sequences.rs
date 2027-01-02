//! The sequences kotlinc numbers the local callables it lifts in.

// A target names an owner's sequences, so the owner is part of the IR contract.
use crate::lifting_provenance::LiftingOrder;
pub use crate::lifting_provenance::LiftingOwner;

/// One sequence of lifted local callables: the source file that declares it, the lexical owner,
/// and the outermost declaration name, as a [`crate::fir::FirLiftingSite`] spells them.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct IrLiftingSequence {
    pub source: crate::fir::SourceFileId,
    pub owner: LiftingOwner,
    pub container: Box<str>,
}

impl IrLiftingSequence {
    /// Sequence owned by a file-level declaration or a named class member.
    pub fn for_member(
        source: crate::fir::SourceFileId,
        member: Option<&str>,
        container: impl Into<Box<str>>,
    ) -> Self {
        Self {
            source,
            owner: member.map_or(LiftingOwner::File, |name| LiftingOwner::Class(name.into())),
            container: container.into(),
        }
    }
}

/// The outermost position of the path a callable was lifted along: the declaration whose body it
/// is written in, through every enclosing local callable. A callable that stops being lifted (a
/// lambda realized as a class of its own) keeps it, so a target can still find that declaration's
/// realization once its own passes have placed it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrLiftingRoot {
    pub sequence: IrLiftingSequence,
    pub position: u32,
}

/// One position of an [`IrLiftingSequence`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrLiftingEntry {
    pub kind: crate::lifting_provenance::LiftingCallableKind,
    pub name: Option<Box<str>>,
    pub lifted: bool,
    /// The position of the innermost lambda this entry is nested in, whose own numbering it takes
    /// part in; `None` for one numbered by the sequence itself.
    pub scope: Option<u32>,
    /// The declaration whose body writes this entry. Overloads that share the sequence's source
    /// name are distinct containers; a target whose ABI renames one of them names and numbers its
    /// lifted callables after that realization.
    pub container: Option<super::IrEnclosure>,
    /// Source order used to assign `$lambda$N`; `position` stays the stable key the frontend
    /// recorded.
    pub order: LiftingOrder,
    /// Set for a copy a compiler plugin wrote in a member it adds: the target emits its method
    /// after every source member's, in the order of the added members.
    pub added_member: Option<AddedMember>,
}

/// The kind of member a compiler plugin adds, in the order kotlinc's plugins declare them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum AddedMember {
    Function,
    Constructor,
}

impl super::IrFile {
    /// Place `implementation`, a lambda a compiler plugin generates in a declaration's body, as the
    /// last callable lifted out of that declaration, so a target names it as it names a source
    /// lambda written after the others there (kotlinc's IR plugins run before its lowering lifts
    /// lambdas). Overloads that share the sequence are lifted in source order, one declaration
    /// after another: the lambda follows every callable of the declarations written up to and
    /// including its own, and precedes those of the declarations after it.
    pub(crate) fn place_generated_lambda(
        &mut self,
        sequence: IrLiftingSequence,
        source_order: u32,
        container: super::IrEnclosure,
        implementation: super::FunId,
    ) {
        let entries = self.lifting_sequences.entry(sequence.clone()).or_default();
        let written_through = declaring_function(container);
        let order = entries
            .values()
            .filter(|entry| {
                entry
                    .container
                    .and_then(declaring_function)
                    .zip(written_through)
                    .is_some_and(|(written, through)| written <= through)
            })
            .map(|entry| entry.order.after())
            .max()
            .unwrap_or_default();
        self.lifting_sequence_source_order
            .entry(sequence.clone())
            .or_insert(source_order);
        self.insert_generated_lambda(sequence, Vec::new(), None, order, container, implementation);
    }

    /// Place `implementation`, a lambda a compiler plugin generates at a call in the body of
    /// `enclosing`, where kotlinc's lowering would meet it: nested in `enclosing` when that is a
    /// lifted callable itself, and before the callables of `following`, those written after the
    /// call in that body. A declaration that lifts nothing has no sequence to join, and the lambda
    /// keeps the name its origin gives it.
    pub(crate) fn place_generated_call_lambda(
        &mut self,
        enclosing: super::FunId,
        following: &[super::FunId],
        written: &[super::FunId],
        implementation: super::FunId,
    ) {
        let (sequence, parent) = match self.lifted_functions.get(&enclosing) {
            Some((sequence, site)) => (sequence.clone(), site.path.to_vec()),
            None => {
                let Some((sequence, _)) = written
                    .iter()
                    .filter_map(|function| self.lifted_functions.get(function))
                    .find(|(_, site)| site.path.len() == 1)
                else {
                    return;
                };
                (sequence.clone(), Vec::new())
            }
        };
        let scope = parent
            .iter()
            .rev()
            .find(|step| step.kind == crate::lifting_provenance::LiftingCallableKind::Lambda)
            .map(|step| step.position);
        let following = following
            .iter()
            .filter_map(|function| self.lifted_functions.get(function))
            .filter(|(written, _)| *written == sequence)
            .filter_map(|(_, site)| site.path.last())
            .filter_map(|step| {
                let entries = self.lifting_sequences.get(&sequence)?;
                Some(entries.get(&step.position)?.order)
            })
            .min();
        let entries = self.lifting_sequences.entry(sequence.clone()).or_default();
        let order = following.unwrap_or_else(|| {
            entries
                .values()
                .map(|entry| entry.order.after())
                .max()
                .unwrap_or_default()
        });
        // Nested in a lambda, it is written in the declaration that lambda is written in.
        let container = scope
            .and_then(|position| {
                self.lifting_sequences
                    .get(&sequence)?
                    .get(&position)?
                    .container
            })
            .unwrap_or(super::IrEnclosure::Function(enclosing));
        self.insert_generated_lambda(sequence, parent, scope, order, container, implementation);
    }

    fn insert_generated_lambda(
        &mut self,
        sequence: IrLiftingSequence,
        mut path: Vec<crate::fir::FirLiftingStep>,
        scope: Option<u32>,
        order: LiftingOrder,
        container: super::IrEnclosure,
        implementation: super::FunId,
    ) {
        let entries = self.lifting_sequences.entry(sequence.clone()).or_default();
        let position = entries.keys().max().map_or(0, |last| last + 1);
        for entry in entries.values_mut().filter(|entry| entry.order >= order) {
            entry.order = entry.order.after();
        }
        entries.insert(
            position,
            IrLiftingEntry {
                kind: crate::lifting_provenance::LiftingCallableKind::Lambda,
                name: None,
                lifted: true,
                scope,
                container: Some(container),
                order,
                added_member: None,
            },
        );
        path.push(crate::fir::FirLiftingStep {
            kind: crate::lifting_provenance::LiftingCallableKind::Lambda,
            name: None,
            position,
        });
        self.lifted_functions.insert(
            implementation,
            (
                sequence.clone(),
                crate::fir::FirLiftingSite {
                    owner: sequence.owner,
                    container: sequence.container,
                    path: path.into_boxed_slice(),
                    lifted: true,
                    in_parameter_default: false,
                    member_start: 0,
                },
            ),
        );
    }

    /// Number the lambdas `implementations` (a call's lambda arguments, in parameter order) in
    /// that order: kotlinc names `$lambda$N` after the call's parameters, not the order named
    /// arguments were written in. They trade the source orders they already hold, so the lambdas
    /// around them keep their numbers. Lambdas that do not share one numbering scope are left.
    pub(crate) fn number_lambdas_in_parameter_order(&mut self, implementations: &[super::FunId]) {
        let mut places = Vec::with_capacity(implementations.len());
        for implementation in implementations {
            let Some((sequence, site)) = self.lifted_functions.get(implementation) else {
                return;
            };
            let Some(step) = site.path.last() else {
                return;
            };
            places.push((sequence.clone(), step.position));
        }
        let Some((sequence, _)) = places.first() else {
            return;
        };
        let Some(entries) = self.lifting_sequences.get(sequence) else {
            return;
        };
        let mut scope = None;
        let mut orders = Vec::with_capacity(places.len());
        for (place, position) in &places {
            let Some(entry) = (place == sequence)
                .then(|| entries.get(position))
                .flatten()
                .filter(|entry| entry.lifted)
            else {
                return;
            };
            if *scope.get_or_insert(entry.scope) != entry.scope {
                return;
            }
            orders.push(entry.order);
        }
        orders.sort_unstable();
        let entries = self
            .lifting_sequences
            .get_mut(sequence)
            .expect("the sequence was just read");
        for ((_, position), order) in places.iter().zip(orders) {
            entries
                .get_mut(position)
                .expect("the entry was just read")
                .order = order;
        }
    }

    /// Move `implementation`, a source lambda a compiler plugin takes out of the body it is
    /// written in, to `container`, as the only callable lifted along `sequence`. kotlinc's IR
    /// plugins run before its lowering lifts lambdas, so the body it leaves numbers what remains
    /// as though the lambda had never been written there. The lambda declares no callable of its
    /// own.
    pub(crate) fn relocate_lifted_lambda(
        &mut self,
        implementation: super::FunId,
        sequence: IrLiftingSequence,
        source_order: u32,
        container: super::IrEnclosure,
    ) {
        let (written, site) = self
            .lifted_functions
            .remove(&implementation)
            .expect("a relocated lambda was lifted from its source body");
        let step = site
            .path
            .last()
            .expect("a relocated lambda was lifted along a path");
        if let Some(entries) = self.lifting_sequences.get_mut(&written) {
            debug_assert!(
                !entries
                    .values()
                    .any(|entry| entry.scope == Some(step.position)),
                "a relocated lambda declares no callable of its own"
            );
            entries.remove(&step.position);
        }
        self.place_generated_lambda(sequence, source_order, container, implementation);
    }

    /// Drop an immediately-invoked synchronous source lambda from its lifting sequence and flatten
    /// anything nested inside it directly into its enclosing scope, matching kotlinc's
    /// direct-invocation inlining before `LocalDeclarationsLowering`.
    pub(crate) fn flatten_inlined_immediate_lambda(&mut self, implementation: super::FunId) {
        let Some((sequence, site)) = self.lifted_functions.remove(&implementation) else {
            return;
        };
        let Some(spliced) = site.path.last() else {
            return;
        };
        let spliced_position = spliced.position;
        if let Some(entries) = self.lifting_sequences.get_mut(&sequence) {
            let parent_scope = entries
                .remove(&spliced_position)
                .and_then(|entry| entry.scope);
            for entry in entries.values_mut() {
                if entry.scope == Some(spliced_position) {
                    entry.scope = parent_scope;
                }
            }
        }
        for (other_sequence, other_site) in self.lifted_functions.values_mut() {
            if *other_sequence == sequence {
                leave_scope(other_site, spliced_position);
            }
        }
        // A delegated local's accessors are lifted by the target from these recorded sites.
        for plan in &mut self.local_delegate_plans {
            let source = plan.reference.source.source;
            for accessor in std::iter::once(&mut plan.getter).chain(plan.setter.as_mut()) {
                if source == sequence.source
                    && accessor.site.owner == sequence.owner
                    && accessor.site.container == sequence.container
                {
                    leave_scope(&mut accessor.site, spliced_position);
                }
            }
        }
    }
}

/// Drop the step at `position` from the path of a callable written inside it.
fn leave_scope(site: &mut crate::fir::FirLiftingSite, position: u32) {
    if site.path.iter().any(|step| step.position == position) {
        site.path = site
            .path
            .iter()
            .filter(|step| step.position != position)
            .cloned()
            .collect::<Vec<_>>()
            .into_boxed_slice();
    }
}

/// The function whose body an enclosure is, which orders the declarations of one sequence.
fn declaring_function(enclosure: super::IrEnclosure) -> Option<super::FunId> {
    match enclosure {
        super::IrEnclosure::Function(function)
        | super::IrEnclosure::DefaultFunction(function)
        | super::IrEnclosure::VersionWrapper { function, .. } => Some(function),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{IrEnclosure, IrFile};

    fn sequence() -> IrLiftingSequence {
        IrLiftingSequence {
            source: crate::fir::SourceFileId::from_raw(0),
            owner: LiftingOwner::File,
            container: "content".into(),
        }
    }

    fn source_lambda(ir: &mut IrFile, position: u32, order: u32, function: super::super::FunId) {
        ir.lifting_sequences.entry(sequence()).or_default().insert(
            position,
            IrLiftingEntry {
                kind: crate::lifting_provenance::LiftingCallableKind::Lambda,
                name: None,
                lifted: true,
                scope: None,
                container: Some(IrEnclosure::Function(function)),
                order: LiftingOrder::of_source(order),
                added_member: None,
            },
        );
    }

    #[test]
    fn a_generated_lambda_follows_the_lambdas_of_the_overloads_written_before_it() {
        let mut ir = IrFile::default();
        // `content(a)` writes one lambda and `content(b)` writes one; each then gets its own
        // recomposition lambda, the first placed while the second overload's lambda exists.
        source_lambda(&mut ir, 0, 0, 3);
        source_lambda(&mut ir, 1, 1, 4);
        ir.place_generated_lambda(sequence(), 0, IrEnclosure::Function(3), 10);
        ir.place_generated_lambda(sequence(), 0, IrEnclosure::Function(4), 11);
        let entries = &ir.lifting_sequences[&sequence()];
        let mut positions = entries.keys().copied().collect::<Vec<_>>();
        positions.sort_by_key(|position| entries[position].order);
        assert_eq!(positions, [0, 2, 1, 3]);
    }

    #[test]
    fn a_generated_lambda_of_a_declaration_with_no_lambda_of_its_own_keeps_source_order() {
        let mut ir = IrFile::default();
        source_lambda(&mut ir, 0, 0, 3);
        source_lambda(&mut ir, 1, 1, 5);
        ir.place_generated_lambda(sequence(), 0, IrEnclosure::Function(4), 10);
        let entries = &ir.lifting_sequences[&sequence()];
        let mut positions = entries.keys().copied().collect::<Vec<_>>();
        positions.sort_by_key(|position| entries[position].order);
        assert_eq!(positions, [0, 2, 1]);
    }
}
