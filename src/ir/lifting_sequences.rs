//! The sequences kotlinc numbers the local callables it lifts in.

/// One sequence of lifted local callables: the source file that declares it, the lexical owner,
/// and the outermost declaration name, as a [`crate::fir::FirLiftingSite`] spells them.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct IrLiftingSequence {
    pub source: crate::fir::SourceFileId,
    pub owner: Box<str>,
    pub container: Box<str>,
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
    /// Source order used to assign `$lambda$N`. A Java SAM adapter is not a source callable, so it
    /// takes an order between the value it adapts and the next source callable; `position` stays
    /// the stable key the frontend recorded.
    pub order: u32,
}

impl super::IrFile {
    /// Place `implementation`, a lambda a compiler plugin generates in a declaration's body, as the
    /// last callable lifted out of that declaration's sequence, so a target names it as it names
    /// a source lambda written after the others there (kotlinc's IR plugins run before its
    /// lowering lifts lambdas). The caller makes sure every callable already in the sequence is
    /// one of the declaration's own lambdas, numbered directly by the sequence, or nested in one.
    pub(crate) fn place_generated_lambda(
        &mut self,
        sequence: IrLiftingSequence,
        source_order: u32,
        container: super::IrEnclosure,
        implementation: super::FunId,
    ) {
        let entries = self.lifting_sequences.entry(sequence.clone()).or_default();
        let position = entries.keys().max().map_or(0, |last| last + 1);
        let order = entries
            .values()
            .map(|entry| entry.order + 1)
            .max()
            .unwrap_or(0);
        entries.insert(
            position,
            IrLiftingEntry {
                kind: crate::lifting_provenance::LiftingCallableKind::Lambda,
                name: None,
                lifted: true,
                scope: None,
                container: Some(container),
                order,
            },
        );
        self.lifting_sequence_source_order
            .entry(sequence.clone())
            .or_insert(source_order);
        self.lifted_functions.insert(
            implementation,
            (
                sequence.clone(),
                crate::fir::FirLiftingSite {
                    owner: sequence.owner,
                    container: sequence.container,
                    path: Box::new([crate::fir::FirLiftingStep {
                        kind: crate::lifting_provenance::LiftingCallableKind::Lambda,
                        name: None,
                        position,
                    }]),
                    lifted: true,
                    in_parameter_default: false,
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

    /// Whether a callable other than the lambdas implemented by `implementations` is lifted along
    /// `sequence`. The accessors of a local delegated property are the declaration's own callables,
    /// numbered by the sequence itself ahead of a lambda a plugin generates, as a source lambda is.
    pub(crate) fn lifts_other_than(
        &self,
        sequence: &IrLiftingSequence,
        implementations: &[super::FunId],
    ) -> bool {
        let mut excluded = implementations
            .iter()
            .filter_map(|implementation| self.lifted_functions.get(implementation))
            .filter(|(lifted, _)| lifted == sequence)
            .filter_map(|(_, site)| Some(site.path.first()?.position))
            .collect::<Vec<_>>();
        let Some(entries) = self.lifting_sequences.get(sequence) else {
            return false;
        };
        // A callable written in one of those lambdas goes with it.
        while let Some(nested) = entries.iter().find_map(|(position, entry)| {
            (!excluded.contains(position)
                && entry.scope.is_some_and(|scope| excluded.contains(&scope)))
            .then_some(*position)
        }) {
            excluded.push(nested);
        }
        entries.iter().any(|(position, entry)| {
            !excluded.contains(position)
                && entry.kind
                    != crate::lifting_provenance::LiftingCallableKind::LocalDelegatedPropertyAccessor
        })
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
            if *other_sequence == sequence
                && other_site
                    .path
                    .iter()
                    .any(|step| step.position == spliced_position)
            {
                other_site.path = other_site
                    .path
                    .iter()
                    .filter(|step| step.position != spliced_position)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_boxed_slice();
            }
        }
    }
}
