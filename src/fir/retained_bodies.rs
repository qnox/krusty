//! Checked bodies retained across Pass 2 sources: inline templates and signature defaults.

use super::layered_tables::Shared;
use super::signature::ResolvedModuleIndex;
use super::{
    BodyOwnerId, CallableId, DeclarationId, FirBody, ResolvedCallableHeader, SourceFileId,
};

type CheckedParameterTypes = crate::fx_hash::HashMap<crate::diag::Span, crate::types::Ty>;

/// Source parameter facts from checking a retained fragment, consumed by the owning source's
/// plugin handoff. No AST or body-checking state follows them into Pass 2.
#[derive(Debug, Default)]
pub(crate) struct RetainedCheckedParameters(
    crate::fx_hash::HashMap<SourceFileId, CheckedParameterTypes>,
);

impl RetainedCheckedParameters {
    pub(crate) fn record(
        &mut self,
        source: SourceFileId,
        types: impl Iterator<Item = (crate::diag::Span, crate::types::Ty)>,
    ) {
        let types: CheckedParameterTypes = types.collect();
        if !types.is_empty() {
            self.0.entry(source).or_default().extend(types);
        }
    }

    pub(crate) fn take(&mut self, source: SourceFileId) -> CheckedParameterTypes {
        self.0.remove(&source).unwrap_or_default()
    }

    /// Remove the facts of `source` into a record of their own.
    fn split_off(&mut self, source: SourceFileId) -> Self {
        Self(self.0.remove_entry(&source).into_iter().collect())
    }

    /// The facts of `source` alone, for the fork that source is checked with.
    fn of_source(&self, source: SourceFileId) -> Self {
        Self(
            self.0
                .get(&source)
                .map(|types| (source, types.clone()))
                .into_iter()
                .collect(),
        )
    }

    fn storage_payload_bytes(&self) -> usize {
        self.0
            .values()
            .map(CheckedParameterTypes::len)
            .sum::<usize>()
            * std::mem::size_of::<(crate::diag::Span, crate::types::Ty)>()
    }
}

/// Persistent checked bodies required by call-site inlining. The only insertion path checks the
/// resolved declaration header and rejects every ordinary body.
///
/// Pass 1 retains the bodies every source can inline. Each source file then checks its bodies
/// with a [fork](Self::fork_for_source), which reads those and keeps to itself the inline
/// callables it meets inside its own bodies: no other file can name them.
#[derive(Debug, Default)]
pub struct InlineBodyStore {
    pub(crate) checked_parameters: RetainedCheckedParameters,
    /// The bodies Pass 1 retained, shared by every fork.
    bodies: Shared<InlineBodies>,
    /// Whether this store is one source file's fork, whose insertions stay in `local_bodies`.
    forked: bool,
    /// The bodies a fork retained while checking its own source file.
    local_bodies: InlineBodies,
    /// The checked defaults of the retained inline callables. A call from another source expands
    /// them inside the inlined body, after their owning source drained its own default store.
    defaults: Shared<std::collections::BTreeMap<CallableId, Vec<FirBody>>>,
    /// The retained inline callables each callable's checked defaults call, by the declaration
    /// that owns those defaults. They must be templates before the defaults are lowered.
    default_dependencies:
        Shared<std::collections::BTreeMap<CallableId, (BodyOwnerId, Vec<CallableId>)>>,
    builtin_implementations: Shared<
        crate::fx_hash::HashMap<
            crate::fir::ExternalCallableId,
            Box<[crate::fir::BuiltinImplementation]>,
        >,
    >,
}

type InlineBodies = std::collections::BTreeMap<CallableId, FirBody>;

/// Checked signature expressions retained from Pass 1 until their owning source is lowered. Unlike
/// an ordinary body, a default is callable signature payload: callers and the generated default ABI
/// need it even when the declaration body is reparsed later.
#[derive(Debug, Default)]
pub struct DefaultArgumentStore {
    pub(crate) checked_parameters: RetainedCheckedParameters,
    bodies: std::collections::BTreeMap<CallableId, Vec<FirBody>>,
    builtin_implementations: Shared<
        crate::fx_hash::HashMap<
            crate::fir::ExternalCallableId,
            Box<[crate::fir::BuiltinImplementation]>,
        >,
    >,
}

impl InlineBodyStore {
    /// The store `source` checks its bodies with: every body retained so far, the checked
    /// parameter facts of `source`, and room for what its own bodies retain.
    pub(crate) fn fork_for_source(&self, source: SourceFileId) -> Self {
        assert!(
            self.local_bodies.is_empty(),
            "a source file's fork is not forked again"
        );
        Self {
            checked_parameters: self.checked_parameters.of_source(source),
            bodies: self.bodies.fork(),
            forked: true,
            local_bodies: InlineBodies::new(),
            defaults: self.defaults.fork(),
            default_dependencies: self.default_dependencies.fork(),
            builtin_implementations: self.builtin_implementations.fork(),
        }
    }

    /// Every retained body in callable order: the shared ones and this fork's own.
    fn retained(&self) -> impl Iterator<Item = (&CallableId, &FirBody)> {
        let mut shared = self.bodies.iter().peekable();
        let mut local = self.local_bodies.iter().peekable();
        std::iter::from_fn(move || match (shared.peek(), local.peek()) {
            (Some((shared_id, _)), Some((local_id, _))) if local_id < shared_id => local.next(),
            (Some(_), _) => shared.next(),
            (None, _) => local.next(),
        })
    }

    pub(crate) fn record_builtin_implementations(
        &mut self,
        facts: &crate::fx_hash::HashMap<
            crate::fir::ExternalCallableId,
            Box<[crate::fir::BuiltinImplementation]>,
        >,
    ) -> Result<(), crate::fir::ExternalCallableId> {
        merge_builtin_implementations(&mut self.builtin_implementations, facts)
    }

    pub(crate) fn builtin_implementations(
        &self,
    ) -> &crate::fx_hash::HashMap<
        crate::fir::ExternalCallableId,
        Box<[crate::fir::BuiltinImplementation]>,
    > {
        &self.builtin_implementations
    }

    pub fn insert(&mut self, callable: ResolvedCallableHeader, body: FirBody) {
        assert!(
            callable.is_inline(),
            "only semantically inline declarations may enter InlineBodyStore"
        );
        assert_eq!(
            body.owner(),
            BodyOwnerId::from_raw(callable.declaration.raw()),
            "inline FIR must belong to the inserted declaration"
        );
        crate::trace_compiler!(
            "fir",
            "retain signature defaults callable={:?} declaration={:?} count={}",
            callable.id,
            callable.declaration,
            body.default_values().len(),
        );
        assert!(
            self.get(callable.id).is_none(),
            "an inline callable body may be inserted only once"
        );
        if self.forked {
            self.local_bodies.insert(callable.id, body);
        } else {
            self.bodies.insert(callable.id, body);
        }
    }

    pub fn get(&self, callable: CallableId) -> Option<&FirBody> {
        self.local_bodies
            .get(&callable)
            .or_else(|| self.bodies.get(&callable))
    }

    /// Keep a copy of each retained inline callable's checked defaults, and record the retained
    /// inline callables every default calls.
    pub(crate) fn retain_defaults(
        &mut self,
        defaults: &DefaultArgumentStore,
    ) -> Result<(), crate::fir::ExternalCallableId> {
        merge_builtin_implementations(
            &mut self.builtin_implementations,
            &defaults.builtin_implementations,
        )?;
        assert!(!self.forked, "Pass 1 retains defaults before any fork");
        for (callable, fragments) in &defaults.bodies {
            if self.bodies.contains_key(callable) {
                self.defaults.insert(*callable, fragments.clone());
            }
            let mut referenced = crate::fx_hash::HashSet::default();
            for body in fragments {
                body.collect_referenced_module_callables(&mut referenced);
            }
            let mut dependencies = referenced
                .into_iter()
                .filter(|dependency| self.bodies.contains_key(dependency))
                .collect::<Vec<_>>();
            if !dependencies.is_empty() {
                dependencies.sort_unstable_by_key(|dependency| dependency.raw());
                self.default_dependencies
                    .insert(*callable, (fragments[0].owner(), dependencies));
            }
        }
        Ok(())
    }

    /// The retained inline callables that the checked defaults declared in `source` call.
    pub(crate) fn default_dependencies_for_source<'a>(
        &'a self,
        index: &'a ResolvedModuleIndex,
        source: SourceFileId,
    ) -> impl Iterator<Item = CallableId> + 'a {
        self.default_dependencies
            .values()
            .filter(move |(owner, _)| {
                index
                    .declaration_anchor(DeclarationId::from_raw(owner.raw()))
                    .is_some_and(|anchor| anchor.source == source)
            })
            .flat_map(|(_, dependencies)| dependencies.iter().copied())
    }

    pub(crate) fn default_bodies_mut(&mut self) -> impl Iterator<Item = &mut FirBody> {
        self.defaults.values_mut().flatten()
    }

    pub(crate) fn defaults(&self, callable: CallableId) -> Option<&[FirBody]> {
        self.defaults.get(&callable).map(Vec::as_slice)
    }

    pub(crate) fn attach_nested_declaration_body(&mut self, callable: CallableId, body: FirBody) {
        assert!(
            !self.forked,
            "Pass 1 attaches nested bodies before any fork"
        );
        self.bodies
            .get_mut(&callable)
            .expect("an inline root must be retained before its nested declarations")
            .attach_inline_nested_declaration_body(body);
    }

    pub(crate) fn retained_bodies_for_source<'a>(
        &'a self,
        index: &'a ResolvedModuleIndex,
        source: SourceFileId,
    ) -> impl Iterator<Item = &'a FirBody> + 'a {
        self.retained().map(|(_, body)| body).filter(move |body| {
            index
                .declaration_anchor(DeclarationId::from_raw(body.owner().raw()))
                .is_some_and(|anchor| anchor.source == source)
        })
    }

    /// Clone the retained bodies for one source into a consuming lowering unit. The originals remain
    /// available for call-site inlining throughout Pass 2; only inline FIR is allowed to pay this
    /// retention/copy cost.
    pub fn bodies_for_source(
        &self,
        index: &ResolvedModuleIndex,
        source: SourceFileId,
    ) -> Vec<(CallableId, FirBody)> {
        self.retained()
            .filter(|(_, body)| {
                index
                    .declaration_anchor(DeclarationId::from_raw(body.owner().raw()))
                    .is_some_and(|anchor| anchor.source == source)
            })
            .map(|(callable, body)| (*callable, body.clone()))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.bodies.len() + self.local_bodies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty() && self.local_bodies.is_empty()
    }

    pub fn storage_payload_bytes(&self) -> usize {
        let bodies = self
            .retained()
            .map(|(_, body)| std::mem::size_of::<CallableId>() + body.storage_payload_bytes())
            .sum::<usize>();
        bodies
            + self.checked_parameters.storage_payload_bytes()
            + self
                .defaults
                .values()
                .flatten()
                .map(|body| std::mem::size_of::<CallableId>() + body.storage_payload_bytes())
                .sum::<usize>()
    }
}

impl DefaultArgumentStore {
    /// Divide the store among the module's `sources`: each source file gets the checked defaults
    /// its own declarations own, which is all its lowering consumes. The builtin facts Pass 1
    /// recorded are shared by every part.
    pub(crate) fn split_by_source(
        mut self,
        index: &ResolvedModuleIndex,
        sources: usize,
    ) -> Vec<DefaultArgumentStore> {
        let mut parts = (0..sources)
            .map(|source| DefaultArgumentStore {
                checked_parameters: self
                    .checked_parameters
                    .split_off(SourceFileId::from_raw(source as u32)),
                bodies: std::collections::BTreeMap::new(),
                builtin_implementations: self.builtin_implementations.fork(),
            })
            .collect::<Vec<_>>();
        for (callable, fragments) in self.bodies {
            let owner = fragments
                .first()
                .expect("a callable's checked defaults are nonempty")
                .owner();
            let source = index
                .declaration_anchor(DeclarationId::from_raw(owner.raw()))
                .expect("a checked default belongs to a source declaration")
                .source;
            parts[source.raw() as usize]
                .bodies
                .insert(callable, fragments);
        }
        parts
    }

    pub(crate) fn record_builtin_implementations(
        &mut self,
        facts: &crate::fx_hash::HashMap<
            crate::fir::ExternalCallableId,
            Box<[crate::fir::BuiltinImplementation]>,
        >,
    ) -> Result<(), crate::fir::ExternalCallableId> {
        merge_builtin_implementations(&mut self.builtin_implementations, facts)
    }

    pub(crate) fn builtin_implementations(
        &self,
    ) -> &crate::fx_hash::HashMap<
        crate::fir::ExternalCallableId,
        Box<[crate::fir::BuiltinImplementation]>,
    > {
        &self.builtin_implementations
    }

    pub(crate) fn default_bodies_mut(&mut self) -> impl Iterator<Item = &mut FirBody> {
        self.bodies.values_mut().flatten()
    }

    pub(crate) fn bodies(&self, callable: CallableId) -> impl Iterator<Item = &FirBody> {
        self.bodies.get(&callable).into_iter().flatten()
    }

    pub fn insert(&mut self, callable: ResolvedCallableHeader, body: FirBody) {
        assert!(
            body.is_default_fragment(),
            "only checked defaults enter the store"
        );
        assert!(
            !body.default_values().is_empty(),
            "a default fragment is nonempty"
        );
        assert_eq!(
            body.owner(),
            BodyOwnerId::from_raw(callable.declaration.raw()),
            "checked defaults must belong to their surviving callable"
        );
        let fragments = self.bodies.entry(callable.id).or_default();
        for default in body.default_values() {
            assert!(
                fragments.iter().all(|fragment| fragment
                    .default_values()
                    .iter()
                    .all(|existing| existing.parameter != default.parameter)),
                "one callable parameter may have only one checked default provider"
            );
        }
        fragments.push(body);
    }

    pub fn take_for_source(
        &mut self,
        index: &ResolvedModuleIndex,
        source: SourceFileId,
    ) -> Vec<(CallableId, FirBody)> {
        self.take_for_source_matching(index, source, |_, _| true)
    }

    /// Remove the checked defaults in `source` whose callable is ready for the consuming phase.
    /// Defaults whose body-local owner is still incomplete stay retained for the later Pass-2
    /// publication boundary.
    pub(crate) fn take_for_source_matching(
        &mut self,
        index: &ResolvedModuleIndex,
        source: SourceFileId,
        mut ready: impl FnMut(CallableId, &FirBody) -> bool,
    ) -> Vec<(CallableId, FirBody)> {
        let selected = self
            .bodies
            .iter()
            .filter_map(|(callable, bodies)| {
                let body = bodies.first()?;
                (index
                    .declaration_anchor(DeclarationId::from_raw(body.owner().raw()))
                    .is_some_and(|anchor| anchor.source == source)
                    && ready(*callable, body))
                .then_some(*callable)
            })
            .collect::<Vec<_>>();
        selected
            .into_iter()
            .flat_map(|callable| {
                self.bodies
                    .remove(&callable)
                    .into_iter()
                    .flatten()
                    .map(move |body| (callable, body))
            })
            .collect()
    }

    pub(crate) fn retained_bodies_for_source<'a>(
        &'a self,
        index: &'a ResolvedModuleIndex,
        source: SourceFileId,
    ) -> impl Iterator<Item = &'a FirBody> + 'a {
        self.bodies.values().flatten().filter(move |body| {
            index
                .declaration_anchor(DeclarationId::from_raw(body.owner().raw()))
                .is_some_and(|anchor| anchor.source == source)
        })
    }

    pub fn len(&self) -> usize {
        self.bodies.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    pub fn storage_payload_bytes(&self) -> usize {
        self.checked_parameters.storage_payload_bytes()
            + self
                .bodies
                .values()
                .flatten()
                .map(|body| std::mem::size_of::<CallableId>() + body.storage_payload_bytes())
                .sum::<usize>()
    }
}

fn merge_builtin_implementations(
    destination: &mut crate::fx_hash::HashMap<
        crate::fir::ExternalCallableId,
        Box<[crate::fir::BuiltinImplementation]>,
    >,
    source: &crate::fx_hash::HashMap<
        crate::fir::ExternalCallableId,
        Box<[crate::fir::BuiltinImplementation]>,
    >,
) -> Result<(), crate::fir::ExternalCallableId> {
    for (&identity, facts) in source {
        if let Some(existing) = destination.get(&identity) {
            if existing != facts {
                return Err(identity);
            }
        } else {
            destination.insert(identity, facts.clone());
        }
    }
    Ok(())
}
