//! Pass-1 checking and retention of signature-owned executable fragments.
//!
//! The production path checks every source's selected inline declarations and parameter defaults
//! against the finalized signatures, a batch of one source for each thread of a fixed pool at a
//! time. It takes a batch's sources in order: each one's checked FIR moves into its dedicated
//! store and its `TypeInfo` is dropped before the next batch is checked. No parser coordinate or
//! default provider work survives into Pass 2.

use super::{File, FrontendSymbols, FrontendTypeInfo, StreamedPassState};

#[derive(Default)]
struct UnexpectedOrdinaryInlineBody(usize);

impl crate::fir::CheckedBodySink for UnexpectedOrdinaryInlineBody {
    fn accept_finalized(&mut self, _owner: crate::fir::BodyOwnerId, _body: crate::fir::FirBody) {
        self.0 += 1;
    }
}

#[derive(Default)]
struct InlineNestedBodyCollector {
    roots: crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::CallableId>,
    bodies: Vec<(crate::fir::CallableId, crate::fir::FirBody)>,
    missing_owner: Option<crate::fir::DeclarationId>,
}

impl crate::fir::CheckedBodySink for InlineNestedBodyCollector {
    fn accept_finalized(&mut self, owner: crate::fir::BodyOwnerId, body: crate::fir::FirBody) {
        let declaration = crate::fir::DeclarationId::from_raw(owner.raw());
        let Some(root) = self.roots.get(&declaration).copied() else {
            self.missing_owner = Some(declaration);
            return;
        };
        self.bodies.push((root, body));
    }
}

fn sorted_local_inline_owners(
    local_inline_owners: &crate::fx_hash::HashSet<crate::fir::DeclarationId>,
) -> Vec<crate::fir::DeclarationId> {
    let mut owners = local_inline_owners.iter().copied().collect::<Vec<_>>();
    owners.sort_unstable();
    owners
}

fn inline_payload_roots(
    selection: &crate::fir::BodyCheckSelection,
    index: &crate::fir::ResolvedModuleIndex,
) -> Option<crate::fx_hash::HashMap<crate::fir::DeclarationId, crate::fir::CallableId>> {
    selection
        .payload_roots
        .iter()
        .map(|(&nested, &root)| {
            index
                .callable_for_declaration(root)
                .map(|callable| (nested, callable.id))
        })
        .collect()
}

fn attach_inline_nested_bodies(
    inline_bodies: &mut crate::fir::InlineBodyStore,
    collector: InlineNestedBodyCollector,
) -> bool {
    if collector.missing_owner.is_some() {
        return false;
    }
    for (root, body) in collector.bodies {
        inline_bodies.attach_nested_declaration_body(root, body);
    }
    true
}

#[derive(Default)]
struct DefaultArgumentSink(Option<crate::fir::FirBody>);

impl crate::fir::CheckedBodySink for DefaultArgumentSink {
    fn accept_finalized(&mut self, _owner: crate::fir::BodyOwnerId, body: crate::fir::FirBody) {
        assert!(
            self.0.replace(body).is_none(),
            "one body per default provider"
        );
    }
}

/// Why Pass 1 could not check or retain a signature default. Every such failure reaches the
/// diagnostic sink: a declined default would otherwise leave the compilation failing with no
/// source diagnostic.
struct DefaultPreparationFailure {
    declaration: Option<crate::fir::DeclarationId>,
    reason: String,
}

impl DefaultPreparationFailure {
    fn at_declaration(declaration: crate::fir::DeclarationId, reason: impl Into<String>) -> Self {
        Self {
            declaration: Some(declaration),
            reason: reason.into(),
        }
    }

    fn at_selected(
        headers: &crate::fir::StreamedHeaderModule,
        selected: &crate::fx_hash::HashSet<crate::fir::DeclarationId>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            declaration: first_selected(headers, selected),
            reason: reason.into(),
        }
    }

    /// Report at the failing declaration's source range, falling back to its retained anchor when
    /// an excluded declaration has no stub. Never panics when no declaration or anchor exists.
    fn report(self, headers: &crate::fir::StreamedHeaderModule, diags: &mut crate::diag::DiagSink) {
        if let Some((source, range, kind)) = self
            .declaration
            .and_then(|declaration| headers.declaration_location(declaration))
        {
            diags.record_unexplained_failure(
                source.raw(),
                range,
                format!(
                    "the default argument of this {} could not be checked: {}",
                    kind.description(),
                    self.reason
                ),
            );
            return;
        }
        diags.record_unexplained_failure(
            0,
            crate::diag::Span::new(0, 0),
            format!("a default argument could not be checked: {}", self.reason),
        );
    }
}

/// The stub-bearing declaration of `selected` that comes first in source order of identity, so a
/// failure that concerns a whole source file is reported at a surviving declaration when one is
/// present (and falls back to any retained declaration otherwise).
fn first_selected(
    headers: &crate::fir::StreamedHeaderModule,
    selected: &crate::fx_hash::HashSet<crate::fir::DeclarationId>,
) -> Option<crate::fir::DeclarationId> {
    selected
        .iter()
        .copied()
        .filter(|declaration| headers.stub(*declaration).is_some())
        .min_by_key(|declaration| declaration.raw())
        .or_else(|| {
            selected
                .iter()
                .copied()
                .min_by_key(|declaration| declaration.raw())
        })
}

struct DefaultCheckSelection {
    roots: Vec<crate::fx_hash::HashSet<crate::fir::DeclarationId>>,
    bodies: Vec<crate::fx_hash::HashSet<crate::fir::DeclarationId>>,
    containers: Vec<crate::fx_hash::HashSet<crate::fir::DeclarationId>>,
}

fn default_check_selection(
    providers: &[crate::fir::DefaultArgumentProvider],
    index: &crate::fir::ResolvedModuleIndex,
    headers: &crate::fir::StreamedHeaderModule,
    source_count: usize,
) -> Result<DefaultCheckSelection, DefaultPreparationFailure> {
    let mut roots = vec![crate::fx_hash::HashSet::default(); source_count];
    let mut bodies = vec![crate::fx_hash::HashSet::default(); source_count];
    let mut containers = vec![crate::fx_hash::HashSet::default(); source_count];
    for work in providers {
        let Some(provider) = index.declaration_anchor(work.provider) else {
            crate::trace_compiler!(
                "fir",
                "Pass 1 default provider has no finalized anchor: {:?}",
                work.provider,
            );
            return Err(DefaultPreparationFailure::at_declaration(
                work.provider,
                "the declaration that owns a default argument has no finalized anchor",
            ));
        };
        let root_id = headers.lexical_root_for_default(index, work.provider);
        let Some(root) = index.declaration_anchor(root_id) else {
            crate::trace_compiler!(
                "fir",
                "Pass 1 default lexical root has no finalized anchor provider={:?} root={root_id:?}",
                work.provider,
            );
            return Err(DefaultPreparationFailure::at_declaration(
                work.provider,
                "the lexical root of a default argument has no finalized anchor",
            ));
        };
        if root.source != provider.source {
            return Err(DefaultPreparationFailure::at_declaration(
                work.provider,
                "a default argument and its lexical root are declared in different source files",
            ));
        }
        let Some(selected_bodies) = bodies.get_mut(provider.source.raw() as usize) else {
            return Err(DefaultPreparationFailure::at_declaration(
                work.provider,
                "a default argument's source file is outside the compilation",
            ));
        };
        // The provider selects the live syntax; the target selects the surviving semantic
        // declaration after expect/actual actualization. `bind_defaults` aliases both identities
        // to that one parser declaration for this bounded check.
        selected_bodies.insert(work.provider);
        selected_bodies.insert(work.target);
        let Some(selected_roots) = roots.get_mut(root.source.raw() as usize) else {
            return Err(DefaultPreparationFailure::at_declaration(
                work.provider,
                "a default argument's lexical root is outside the compilation",
            ));
        };
        selected_roots.insert(root_id);

        let Some(selected_containers) = containers.get_mut(root.source.raw() as usize) else {
            return Err(DefaultPreparationFailure::at_declaration(
                work.provider,
                "a default argument's lexical root is outside the compilation",
            ));
        };
        let mut seen = crate::fx_hash::HashSet::default();
        let mut reached_root = work.provider == root_id;
        let mut current = provider.owner;
        while let Some(declaration) = current {
            if !seen.insert(declaration) {
                return Err(DefaultPreparationFailure::at_declaration(
                    work.provider,
                    "the owner chain of a default argument is cyclic",
                ));
            }
            let Some(anchor) = index.declaration_anchor(declaration) else {
                crate::trace_compiler!(
                    "fir",
                    "Pass 1 default container has no finalized anchor: {declaration:?}",
                );
                return Err(DefaultPreparationFailure::at_declaration(
                    work.provider,
                    "a container of a default argument has no finalized anchor",
                ));
            };
            if anchor.source != provider.source {
                return Err(DefaultPreparationFailure::at_declaration(
                    work.provider,
                    "a default argument and its container are declared in different source files",
                ));
            }
            if declaration == root_id {
                reached_root = true;
                let non_local_classifier = anchor.kind == crate::fir::DeclarationKind::Classifier
                    && index.declaration_header(declaration).is_none_or(|header| {
                        !header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                    });
                if !non_local_classifier {
                    selected_containers.insert(declaration);
                }
                break;
            }
            selected_containers.insert(declaration);
            current = anchor.owner;
        }
        if !reached_root {
            crate::trace_compiler!(
                "fir",
                "Pass 1 default provider {:?} owner chain did not reach lexical root {:?}",
                work.provider,
                root_id,
            );
            return Err(DefaultPreparationFailure::at_declaration(
                work.provider,
                "the owner chain of a default argument does not reach its lexical root",
            ));
        }
    }
    Ok(DefaultCheckSelection {
        roots,
        bodies,
        containers,
    })
}

/// Check every signature-owned default immediately after signature finalization, while the
/// initial Pass-1 parser and compact header environment are still live. Only the detached checked
/// FIR returned from this function survives consumption of `headers`; provider/root selection is
/// transient stack state.
pub(super) struct DefaultPreparationInputs<'a> {
    pub(super) files: &'a [File],
    pub(super) local_contexts: &'a [crate::resolve::PassOneLocalClassContext],
    pub(super) skip: &'a [bool],
    pub(super) checked_count: usize,
}

pub(super) struct DefaultPreparationState<'a> {
    pub(super) headers: &'a mut crate::fir::StreamedHeaderModule,
    pub(super) index: &'a mut crate::fir::ResolvedModuleIndex,
    pub(super) symbols: &'a mut FrontendSymbols,
    pub(super) diags: &'a mut crate::diag::DiagSink,
}

pub(super) fn defaults(
    inputs: DefaultPreparationInputs<'_>,
    state: DefaultPreparationState<'_>,
    mut providers: Vec<crate::fir::DefaultArgumentProvider>,
) -> Option<crate::fir::DefaultArgumentStore> {
    let DefaultPreparationInputs {
        files,
        local_contexts,
        skip,
        checked_count,
    } = inputs;
    let DefaultPreparationState {
        headers,
        index,
        symbols,
        diags,
    } = state;
    providers.sort_by(|left, right| {
        (
            left.target,
            left.provider,
            left.relation,
            left.parameters.as_ref(),
        )
            .cmp(&(
                right.target,
                right.provider,
                right.relation,
                right.parameters.as_ref(),
            ))
    });
    providers.dedup();
    let selection = match default_check_selection(&providers, index, headers, files.len()) {
        Ok(selection) => selection,
        Err(failure) => {
            failure.report(headers, diags);
            return None;
        }
    };
    let mut items = vec![Vec::new(); files.len()];
    for provider in providers {
        let Some(anchor) = index.declaration_anchor(provider.provider) else {
            DefaultPreparationFailure::at_declaration(
                provider.provider,
                "the declaration that owns a default argument has no finalized anchor",
            )
            .report(headers, diags);
            return None;
        };
        items[anchor.source.raw() as usize].push(provider);
    }
    // Sources are checked in order up to the first one that cannot be.
    let mut jobs = Vec::new();
    let mut uncheckable = None;
    for (raw_source, items) in items.into_iter().enumerate() {
        if selection.bodies[raw_source].is_empty() {
            assert!(
                items.is_empty(),
                "every signature default must be checked and stored during Pass 1"
            );
            continue;
        }
        if raw_source >= checked_count || skip.get(raw_source).copied().unwrap_or(false) {
            uncheckable = Some(raw_source);
            break;
        }
        jobs.push((raw_source, items, diags.for_source(raw_source as u32)));
    }
    // A source's defaults are checked against the finalized signatures alone: no check reads
    // what another source's check found, so a fixed pool of threads runs them. What each one
    // found is published in source order, as one thread would publish it. A batch is one
    // source for each thread, so no more checked sources wait to be published than are checked
    // at once.
    let threads = symbols.session.worker_threads();
    let mut store = crate::fir::DefaultArgumentStore::default();
    let mut jobs = jobs.into_iter();
    loop {
        let batch = jobs.by_ref().take(threads.get()).collect::<Vec<_>>();
        if batch.is_empty() {
            break;
        }
        let mut checked = Vec::with_capacity(batch.len());
        {
            let (index, symbols, headers) = (&*index, &*symbols, &*headers);
            crate::worker_pool::run_in_order(
                crate::worker_pool::PoolSize::new(threads),
                batch,
                || (),
                |_, (raw_source, items, diags)| {
                    check_default_source(
                        DefaultSourceInput {
                            file: &files[raw_source],
                            local_context: &local_contexts[raw_source],
                            raw_source,
                            selection: &selection,
                            headers,
                        },
                        items,
                        symbols,
                        index,
                        diags,
                    )
                },
                |_, source| checked.push(source),
            );
        }
        for source in checked {
            let raw_source = source.raw_source;
            diags.set_file(raw_source as u32);
            if let Err(failure) = publish_default_source(
                source,
                &files[raw_source],
                &selection.bodies[raw_source],
                DefaultSourceState {
                    symbols,
                    index,
                    headers,
                    store: &mut store,
                    session: &mut crate::fir::BodyCheckSession::default(),
                    diags,
                },
            ) {
                failure.report(headers, diags);
                return None;
            }
        }
    }
    if let Some(raw_source) = uncheckable {
        crate::trace_compiler!(
            "fir",
            "Pass 1 signature-default source {raw_source} is not checkable",
        );
        DefaultPreparationFailure::at_selected(
            headers,
            &selection.bodies[raw_source],
            "its source file cannot be checked at this stage",
        )
        .report(headers, diags);
        return None;
    }
    Some(store)
}

struct DefaultSourceInput<'a> {
    file: &'a File,
    local_context: &'a crate::resolve::PassOneLocalClassContext,
    raw_source: usize,
    selection: &'a DefaultCheckSelection,
    headers: &'a crate::fir::StreamedHeaderModule,
}

struct DefaultSourceState<'a> {
    symbols: &'a mut FrontendSymbols,
    index: &'a mut crate::fir::ResolvedModuleIndex,
    headers: &'a mut crate::fir::StreamedHeaderModule,
    store: &'a mut crate::fir::DefaultArgumentStore,
    session: &'a mut crate::fir::BodyCheckSession,
    diags: &'a mut crate::diag::DiagSink,
}

/// What checking one source's signature defaults found, before any of it is published.
struct CheckedDefaultSource {
    raw_source: usize,
    items: Vec<crate::fir::DefaultArgumentProvider>,
    /// The source's bound declarations and its checked types, or why its declarations could not
    /// be bound.
    checked:
        Result<(crate::fir::ActiveSourceDeclarations, FrontendTypeInfo), DefaultPreparationFailure>,
    diags: crate::diag::DiagSink,
}

fn check_default_source(
    input: DefaultSourceInput<'_>,
    items: Vec<crate::fir::DefaultArgumentProvider>,
    symbols: &FrontendSymbols,
    index: &crate::fir::ResolvedModuleIndex,
    mut diags: crate::diag::DiagSink,
) -> CheckedDefaultSource {
    let DefaultSourceInput {
        file,
        local_context,
        raw_source,
        selection,
        headers,
    } = input;
    let source = crate::fir::SourceFileId::from_raw(raw_source as u32);
    crate::trace_compiler!(
        "fir",
        "Pass 1 signature-default selection source={source:?} roots={:?} providers={:?}",
        selection.roots[raw_source],
        selection.bodies[raw_source],
    );
    // Provider declarations own the retained syntax. A distinct actualized/inherited target owns
    // only the semantic signature and resulting FIR; `bind_defaults` aliases that stable identity
    // after binding the provider, without also opening the target's parser subtree.
    let provider_bindings = items
        .iter()
        .map(|item| item.provider)
        .collect::<crate::fx_hash::HashSet<_>>();
    let active = match crate::fir::ActiveSourceDeclarations::bind_defaults(
        file,
        source,
        index,
        &selection.roots[raw_source],
        &provider_bindings,
        local_context.parser_classifier_identities(),
        &items,
    ) {
        Ok(active) => active,
        Err(error) => {
            crate::trace_compiler!(
                "fir",
                "Pass 1 signature-default source binding failed source={source:?}: {error:?}",
            );
            return CheckedDefaultSource {
                raw_source,
                items,
                checked: Err(DefaultPreparationFailure::at_selected(
                    headers,
                    &selection.bodies[raw_source],
                    "its declarations could not be bound to the source",
                )),
                diags,
            };
        }
    };
    let mut diagnostic_ranges = Vec::new();
    for provider in items.iter().map(|item| item.provider) {
        if let Some(function) = active.function(file, provider) {
            diagnostic_ranges.extend(
                function
                    .params
                    .iter()
                    .filter_map(|parameter| parameter.default)
                    .filter_map(|expression| file.expr_span(expression)),
            );
            continue;
        }
        if let Some((_, class, secondary)) = active.constructor(file, provider) {
            diagnostic_ranges.extend(
                class
                    .context_params
                    .iter()
                    .filter_map(|parameter| parameter.default)
                    .filter_map(|expression| file.expr_span(expression)),
            );
            match secondary {
                Some(constructor) => diagnostic_ranges.extend(
                    constructor
                        .params
                        .iter()
                        .filter_map(|parameter| parameter.default)
                        .filter_map(|expression| file.expr_span(expression)),
                ),
                None => diagnostic_ranges.extend(
                    class
                        .props
                        .iter()
                        .filter_map(|parameter| parameter.default)
                        .filter_map(|expression| file.expr_span(expression)),
                ),
            }
        }
    }
    diagnostic_ranges.sort_by_key(|range| (range.lo, range.hi));
    diagnostic_ranges.dedup();
    let info = diags.with_authoritative_ranges(&diagnostic_ranges, |diags| {
        crate::resolve::check_signature_default_declarations_at_with_index(
            crate::resolve::SourceFileUnit {
                file,
                file_index: raw_source as u32,
            },
            &active,
            crate::resolve::StableDefaultSelection {
                roots: &selection.roots[raw_source],
                defaults: &selection.bodies[raw_source],
                containers: &selection.containers[raw_source],
            },
            symbols,
            index,
            diags,
        )
    });
    CheckedDefaultSource {
        raw_source,
        items,
        checked: Ok((active, info)),
        diags,
    }
}

/// Publish one source's checked defaults into the module: its body-local signatures, then the
/// checked FIR of every default.
fn publish_default_source(
    checked: CheckedDefaultSource,
    file: &File,
    selected_bodies: &crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    state: DefaultSourceState<'_>,
) -> Result<(), DefaultPreparationFailure> {
    let DefaultSourceState {
        symbols,
        index,
        headers,
        store,
        session,
        diags,
    } = state;
    let CheckedDefaultSource {
        raw_source,
        items,
        checked,
        diags: mut reported,
    } = checked;
    diags.absorb(&mut reported);
    let (active, mut info) = checked?;
    let source = crate::fir::SourceFileId::from_raw(raw_source as u32);
    info.publish_checked_symbols(
        &crate::resolve::CheckedSource {
            file,
            file_index: raw_source as u32,
            active_declarations: Some(&active),
            resolved_index: Some(index),
        },
        symbols,
    );
    if !symbols.native_plugins().is_empty() {
        store
            .checked_parameters
            .record(source, info.checked_parameter_types(file));
    }
    let provider_declarations = items.iter().map(|item| item.provider).collect::<Vec<_>>();
    if let Err(declarations) = crate::resolve::publish_checked_default_local_signatures(
        file,
        &active,
        source,
        symbols,
        &info,
        index,
        &provider_declarations,
    ) {
        crate::trace_compiler!(
            "fir",
            "Pass 1 signature-default local publication failed: {declarations:?}",
        );
        return Err(if let Some(declaration) = declarations.first().copied() {
            DefaultPreparationFailure::at_declaration(
                declaration,
                "its local declarations could not be published",
            )
        } else {
            DefaultPreparationFailure::at_selected(
                headers,
                selected_bodies,
                "its local declarations could not be published",
            )
        });
    }
    if let Err(identity) = crate::resolve::interface_delegate_calls::complete_local_delegates(
        &mut info,
        index,
        &*symbols.libraries,
        raw_source as u32,
    )
    .and_then(|()| store.record_external_member_facts(&info.external_member_facts))
    {
        crate::trace_compiler!(
            "fir",
            "Pass 1 inconsistent builtin implementation facts for {identity:?}",
        );
        return Err(DefaultPreparationFailure::at_selected(
            headers,
            selected_bodies,
            "the builtin implementation facts of an external member it uses are inconsistent",
        ));
    }
    let sources = &mut headers.sources;
    for item in items {
        let mut sink = DefaultArgumentSink::default();
        if let Err(error) = crate::fir::check_and_dispatch_signature_defaults_in_session(
            crate::fir::BodyCheckUnit {
                file,
                info: &info,
                source,
                index: &*index,
            },
            item.clone(),
            &active,
            sources.origins_mut(),
            &mut sink,
            session,
        ) {
            crate::trace_compiler!(
                "fir",
                "Pass 1 signature-default FIR construction failed target={:?} target_anchor={:?} provider={:?} provider_anchor={:?} target_signature={} target_callable={}: {error:?}",
                item.target,
                index.declaration_anchor(item.target),
                item.provider,
                index.declaration_anchor(item.provider),
                index.signature(item.target).is_some(),
                index.callable_for_declaration(item.target).is_some(),
            );
            return Err(DefaultPreparationFailure::at_declaration(
                item.provider,
                "its checked FIR could not be built",
            ));
        }
        let (Some(mut body), Some(callable), Some(target)) = (
            sink.0,
            index.callable_for_declaration(item.target),
            index.declaration_anchor(item.target),
        ) else {
            crate::trace_compiler!(
                "fir",
                "Pass 1 signature-default dispatch did not publish a body with a surviving target: provider={:?} target={:?}",
                item.provider,
                item.target,
            );
            return Err(DefaultPreparationFailure::at_declaration(
                item.target,
                "the target has no surviving callable",
            ));
        };
        if item.relation == crate::fir::DefaultArgumentRelation::ActualizedDeclaration
            && source != target.source
        {
            body.record_copied_debug_offsets(file, source, target.source, sources.origins());
        }
        store.insert(callable, body);
    }
    Ok(())
}

pub(super) fn from_checked_analysis(
    module: crate::fir::FrontendModule,
    bodies: crate::fir::BodyPartition,
    default_arguments: crate::fir::DefaultArgumentStore,
    files: &[File],
    types: &mut [Option<FrontendTypeInfo>],
    symbols: &mut FrontendSymbols,
) -> Option<StreamedPassState> {
    // An inline function in a source whose bodies this analysis does not check has no checked FIR
    // to prepare. The analysis then publishes the declaration inventory without inline bodies,
    // as a header-only analysis (a KSP round's) needs.
    let unchecked = bodies.inline.units().iter().any(|work| {
        module
            .index()
            .declaration_anchor(work.declaration)
            .is_some_and(|anchor| {
                types
                    .get(anchor.source.raw() as usize)
                    .is_none_or(Option::is_none)
            })
    });
    if unchecked {
        crate::trace_compiler!("fir", "Pass 1 inline work is in an unchecked source");
        let (index, _, _, sources) = module.into_parts();
        return Some(super::diagnostic_streamed_state(index, sources));
    }
    let selection = bodies.inline_check_selection(module.index(), files.len());
    let payload_roots = inline_payload_roots(&selection, module.index())?;
    let (mut index, mut inline_bodies, initial_defaults, mut sources) = module.into_parts();
    assert!(
        initial_defaults.is_empty(),
        "signature defaults are installed only after Pass-1 body preparation"
    );
    crate::trace_compiler!(
        "fir",
        "Pass 1 inline preparation inline_units={} ordinary_units={}",
        bodies.inline.len(),
        bodies.ordinary.len(),
    );
    let mut inline_owners = vec![Vec::new(); files.len()];
    for work in bodies.inline.units() {
        let Some(anchor) = index.declaration_anchor(work.declaration) else {
            crate::trace_compiler!(
                "fir",
                "Pass 1 inline work has no declaration anchor: {work:?}",
            );
            return None;
        };
        inline_owners[anchor.source.raw() as usize].push(work.declaration);
    }
    for (raw_source, owners) in inline_owners.iter().enumerate() {
        if owners.is_empty() {
            continue;
        }
        let source = crate::fir::SourceFileId::from_raw(raw_source as u32);
        let Some(file) = files.get(raw_source) else {
            crate::trace_compiler!("fir", "Pass 1 inline-local source {raw_source} is absent",);
            return None;
        };
        let info = types.get_mut(raw_source).and_then(Option::as_mut)?;
        if !symbols.native_plugins().is_empty() {
            inline_bodies
                .checked_parameters
                .record(source, info.checked_parameter_types(file));
        }
        if let Err(identity) =
            inline_bodies.record_external_member_facts(&info.external_member_facts)
        {
            crate::trace_compiler!(
                "fir",
                "Pass 1 checked inline implementation facts conflict for {identity:?}",
            );
            return None;
        }
        let enclosing_classifiers =
            sorted_local_inline_owners(&selection.local_inline_owners[raw_source]);
        if let Err(declarations) = crate::resolve::publish_checked_inline_local_signatures(
            crate::resolve::SourceFileUnit {
                file,
                file_index: raw_source as u32,
            },
            symbols,
            info,
            &mut index,
            owners,
            &enclosing_classifiers,
            None,
        ) {
            crate::trace_compiler!(
                "fir",
                "Pass 1 inline-local signature publication failed: {declarations:?}",
            );
            return None;
        }
        if let Err(identity) =
            record_published_local_facts(&mut inline_bodies, info, &index, symbols, raw_source)
        {
            crate::trace_compiler!(
                "fir",
                "Pass 1 published inline-local override facts conflict for {identity:?}",
            );
            return None;
        }
    }
    let mut unexpected = UnexpectedOrdinaryInlineBody::default();
    let mut sessions = (0..files.len())
        .map(|_| crate::fir::BodyCheckSession::default())
        .collect::<Vec<_>>();
    for work in bodies.inline.units().iter().copied() {
        let anchor = index.declaration_anchor(work.declaration)?;
        let source = anchor.source;
        let file = files.get(source.raw() as usize)?;
        let info = types.get(source.raw() as usize).and_then(Option::as_ref)?;
        if let Err(error) = crate::fir::check_and_dispatch_body_in_session(
            crate::fir::BodyCheckUnit {
                file,
                info,
                source,
                index: &mut index,
            },
            work,
            sources.origins_mut(),
            &mut inline_bodies,
            &mut unexpected,
            &mut sessions[source.raw() as usize],
        ) {
            crate::trace_compiler!(
                "fir",
                "Pass 1 inline FIR construction failed for {:?}: {error:?}",
                work.declaration,
            );
            return None;
        }
    }
    let mut nested = InlineNestedBodyCollector {
        roots: payload_roots,
        ..InlineNestedBodyCollector::default()
    };
    let nested_work = bodies
        .ordinary
        .units()
        .iter()
        .copied()
        .filter(|work| nested.roots.contains_key(&work.declaration))
        .collect::<Vec<_>>();
    for work in nested_work {
        let anchor = index.declaration_anchor(work.declaration)?;
        let source = anchor.source;
        let file = files.get(source.raw() as usize)?;
        let info = types.get(source.raw() as usize).and_then(Option::as_ref)?;
        if let Err(error) = crate::fir::check_and_dispatch_body_in_session(
            crate::fir::BodyCheckUnit {
                file,
                info,
                source,
                index: &mut index,
            },
            work,
            sources.origins_mut(),
            &mut inline_bodies,
            &mut nested,
            &mut sessions[source.raw() as usize],
        ) {
            crate::trace_compiler!(
                "fir",
                "Pass 1 nested inline-payload FIR construction failed for {:?}: {error:?}",
                work.declaration,
            );
            return None;
        }
    }
    if !attach_inline_nested_bodies(&mut inline_bodies, nested) {
        return None;
    }
    finish(index, inline_bodies, sources, default_arguments, unexpected)
}

pub(super) struct StreamingPreparationInputs<'a> {
    pub(super) files: &'a mut [File],
    pub(super) local_contexts: &'a [crate::resolve::PassOneLocalClassContext],
    pub(super) skip: &'a [bool],
    pub(super) checked_count: usize,
}

pub(super) fn streaming(
    module: crate::fir::FrontendModule,
    bodies: crate::fir::BodyPartition,
    default_arguments: crate::fir::DefaultArgumentStore,
    inputs: StreamingPreparationInputs<'_>,
    symbols: &mut FrontendSymbols,
    diags: &mut crate::diag::DiagSink,
) -> Option<StreamedPassState> {
    let StreamingPreparationInputs {
        files,
        local_contexts,
        skip,
        checked_count,
    } = inputs;
    let selection = bodies.inline_check_selection(module.index(), files.len());
    let payload_roots = inline_payload_roots(&selection, module.index())?;
    let (mut index, mut inline_bodies, initial_defaults, mut sources) = module.into_parts();
    assert!(
        initial_defaults.is_empty(),
        "signature defaults are installed only after Pass-1 body preparation"
    );
    let mut inline_work = bodies.inline;
    let mut inline_owners = vec![Vec::new(); files.len()];
    for work in inline_work.units() {
        let anchor = index.declaration_anchor(work.declaration)?;
        inline_owners[anchor.source.raw() as usize].push(work.declaration);
    }
    let mut unexpected = UnexpectedOrdinaryInlineBody::default();
    let mut sessions = (0..files.len())
        .map(|_| crate::fir::BodyCheckSession::default())
        .collect::<Vec<_>>();

    // Sources without inline bodies have no remaining Pass-1 syntax consumer: signature defaults
    // were already checked and detached before compact headers were consumed. Drop the complete
    // legacy declaration view, not only its expression/statement arenas; active inline checking
    // below resolves every sibling declaration through the finalized semantic index.
    for (raw_source, owners) in inline_owners.iter().enumerate() {
        if owners.is_empty() {
            files[raw_source] = File::default();
        }
    }

    crate::trace_compiler!(
        "fir",
        "Pass 1 streaming inline preparation inline_units={} ordinary_units={}",
        inline_work.len(),
        bodies.ordinary.len(),
    );
    // Sources are checked in order up to the first one that cannot be.
    let jobs = inline_owners
        .iter()
        .enumerate()
        .filter(|(_, owners)| !owners.is_empty())
        .map(|(raw_source, _)| raw_source)
        .take_while(|&raw_source| {
            raw_source < checked_count && !skip.get(raw_source).copied().unwrap_or(false)
        })
        .map(|raw_source| (raw_source, diags.for_source(raw_source as u32)))
        .collect::<Vec<_>>();
    // A source's inline bodies are checked against the finalized signatures alone: no check
    // reads what another source's check found, so a fixed pool of threads runs them. What each
    // one found is published in source order, as one thread would publish it. A batch is one source
    // for each thread, so no more checked sources wait to be published than are checked at once.
    let threads = symbols.session.worker_threads();
    let checkable = jobs.len();
    let mut jobs = jobs.into_iter();
    loop {
        let batch = jobs.by_ref().take(threads.get()).collect::<Vec<_>>();
        if batch.is_empty() {
            break;
        }
        let mut checked = Vec::with_capacity(batch.len());
        {
            let (files, index, symbols) = (&*files, &index, &*symbols);
            crate::worker_pool::run_in_order(
                crate::worker_pool::PoolSize::new(threads),
                batch,
                || (),
                |_, (raw_source, mut diags)| {
                    let source = crate::fir::SourceFileId::from_raw(raw_source as u32);
                    crate::trace_compiler!(
                        "fir",
                        "Pass 1 retained stable bodies source={source:?} bodies={:?}",
                        selection.stable_bodies[raw_source],
                    );
                    let mut active_roots: crate::fx_hash::HashSet<_> =
                        inline_owners[raw_source].iter().copied().collect();
                    active_roots.extend(selection.host_bodies[raw_source].iter().copied());
                    active_roots.extend(selection.local_inline_owners[raw_source].iter().copied());
                    let active = match crate::fir::ActiveSourceDeclarations::bind_retained_fragments(
                        &files[raw_source],
                        source,
                        index,
                        &active_roots,
                        &selection.stable_bodies[raw_source],
                        local_contexts[raw_source].parser_classifier_identities(),
                    ) {
                        Ok(active) => active,
                        Err(error) => {
                            crate::trace_compiler!(
                                "fir",
                                "Pass 1 inline source binding failed source={source:?}: {error:?}",
                            );
                            return (raw_source, None, diags);
                        }
                    };
                    let check_inline = |diags: &mut crate::diag::DiagSink| {
                        crate::resolve::check_preinferred_inline_declarations_at_with_index(
                            crate::resolve::SourceFileUnit {
                                file: &files[raw_source],
                                file_index: raw_source as u32,
                            },
                            crate::resolve::SpanBodySelection {
                                declarations: &selection.roots[raw_source],
                                bodies: &selection.bodies[raw_source],
                                stable_bodies: &selection.stable_bodies[raw_source],
                                metadata_classifiers: &[],
                            },
                            &active,
                            index,
                            symbols,
                            diags,
                        )
                    };
                    let info = if selection.host_bodies[raw_source].is_empty() {
                        check_inline(&mut diags)
                    } else {
                        let mut diagnostic_ranges = Vec::new();
                        for &owner in &inline_owners[raw_source] {
                            extend_inline_diagnostic_ranges(
                                &files[raw_source],
                                &active,
                                index,
                                owner,
                                &mut diagnostic_ranges,
                            );
                        }
                        diagnostic_ranges.sort_by_key(|range| (range.lo, range.hi));
                        diagnostic_ranges.dedup();
                        diags.with_authoritative_ranges(&diagnostic_ranges, check_inline)
                    };
                    (raw_source, Some((active, info)), diags)
                },
                |_, source| checked.push(source),
            );
        }
        for (raw_source, found, mut reported) in checked {
            let owners = &inline_owners[raw_source];
            let source = crate::fir::SourceFileId::from_raw(raw_source as u32);
            diags.set_file(raw_source as u32);
            diags.absorb(&mut reported);
            let (active, mut info) = found?;
            info.publish_checked_symbols(
                &crate::resolve::CheckedSource {
                    file: &files[raw_source],
                    file_index: raw_source as u32,
                    active_declarations: Some(&active),
                    resolved_index: Some(&index),
                },
                symbols,
            );
            if let Err(identity) =
                inline_bodies.record_external_member_facts(&info.external_member_facts)
            {
                diags.internal_error(
                    crate::diag::Span::new(0, 0),
                    format!(
                        "internal error: inconsistent builtin implementation facts for external member {identity:?}"
                    ),
                );
                return None;
            }
            let file = files.get(raw_source)?;
            if !symbols.native_plugins().is_empty() {
                inline_bodies
                    .checked_parameters
                    .record(source, info.checked_parameter_types(file));
            }
            let enclosing_classifiers =
                sorted_local_inline_owners(&selection.local_inline_owners[raw_source]);
            if let Err(declarations) = crate::resolve::publish_checked_inline_local_signatures(
                crate::resolve::SourceFileUnit {
                    file,
                    file_index: raw_source as u32,
                },
                symbols,
                &info,
                &mut index,
                owners,
                &enclosing_classifiers,
                Some(&active),
            ) {
                crate::trace_compiler!(
                    "fir",
                    "Pass 1 inline-local signature publication failed: {declarations:?}",
                );
                return None;
            }
            if let Err(identity) = record_published_local_facts(
                &mut inline_bodies,
                &mut info,
                &index,
                symbols,
                raw_source,
            ) {
                diags.internal_error(
                    crate::diag::Span::new(0, 0),
                    format!(
                        "internal error: inconsistent builtin implementation facts for external member {identity:?}"
                    ),
                );
                return None;
            }
            for work in inline_work.take_for_source(&index, source) {
                if let Err(error) = crate::fir::check_and_dispatch_active_body_in_session(
                    crate::fir::BodyCheckUnit {
                        file,
                        info: &info,
                        source,
                        index: &index,
                    },
                    &active,
                    work,
                    sources.origins_mut(),
                    &mut inline_bodies,
                    &mut unexpected,
                    &mut sessions[raw_source],
                ) {
                    crate::trace_compiler!(
                        "fir",
                        "Pass 1 inline FIR construction failed for {:?}: {error:?}",
                        work.declaration,
                    );
                    return None;
                }
            }
            let nested_work = bodies
                .ordinary
                .units()
                .iter()
                .copied()
                .filter(|work| {
                    index
                        .declaration_anchor(work.declaration)
                        .is_some_and(|anchor| anchor.source == source)
                        && payload_roots.contains_key(&work.declaration)
                })
                .collect::<Vec<_>>();
            let mut nested = InlineNestedBodyCollector {
                roots: payload_roots.clone(),
                ..InlineNestedBodyCollector::default()
            };
            for work in nested_work {
                if let Err(error) = crate::fir::check_and_dispatch_active_body_in_session(
                    crate::fir::BodyCheckUnit {
                        file,
                        info: &info,
                        source,
                        index: &index,
                    },
                    &active,
                    work,
                    sources.origins_mut(),
                    &mut inline_bodies,
                    &mut nested,
                    &mut sessions[raw_source],
                ) {
                    crate::trace_compiler!(
                        "fir",
                        "Pass 1 nested inline-payload FIR construction failed for {:?}: {error:?}",
                        work.declaration,
                    );
                    return None;
                }
            }
            if !attach_inline_nested_bodies(&mut inline_bodies, nested) {
                return None;
            }
            // `info` is intentionally dropped here. Production never accumulates checked side tables
            // for more than the batch of inline sources being checked. Release the complete legacy
            // declaration view at the same boundary; later inline files see this source only through
            // stable semantic data.
            files[raw_source] = File::default();
        }
    }
    if inline_owners
        .iter()
        .filter(|owners| !owners.is_empty())
        .count()
        > checkable
    {
        crate::trace_compiler!("fir", "Pass 1 selected inline source is not checkable");
        return None;
    }
    assert!(
        inline_work.is_empty(),
        "every selected inline body must be consumed with its source"
    );
    assert!(
        files.iter().all(|file| {
            file.decl_arena.is_empty() && file.expr_arena.is_empty() && file.stmt_arena.is_empty()
        }),
        "no legacy parser arena may survive Pass-1 inline/default preparation"
    );
    finish(index, inline_bodies, sources, default_arguments, unexpected)
}

/// Inline declarations own diagnostics on their context clause and declaration prefix as well
/// as their body range; include those spans so enclosing host-body filtering keeps them.
fn extend_inline_diagnostic_ranges(
    file: &File,
    active: &crate::fir::ActiveSourceDeclarations,
    index: &crate::fir::ResolvedModuleIndex,
    owner: crate::fir::DeclarationId,
    ranges: &mut Vec<crate::diag::Span>,
) {
    if let Some(range) = index.declaration_range(owner) {
        ranges.push(range);
    }
    if let Some(function) = active.function(file, owner) {
        ranges.push(function.declaration_span);
        if let Some(span) = function.context_span {
            ranges.push(span);
        }
        for parameter in &function.params[..function.context_count.min(function.params.len())] {
            ranges.push(parameter.span);
        }
    } else if let Some(property) = active.property(file, owner) {
        for parameter in &property.context_params {
            ranges.push(parameter.span);
        }
    }
}

/// A body-local classifier of an inline body has its override plan only once its checked
/// signatures are published, so the external declarations its overrides name get their builtin
/// implementation facts then, beside the ones its checked body selected. A caller that splices
/// the body, and the object with it, carries them from the inline store.
///
/// The unit's body-local delegates are completed from the same signatures first, and the facts
/// their calls name are retained with these.
fn record_published_local_facts(
    inline_bodies: &mut crate::fir::InlineBodyStore,
    info: &mut FrontendTypeInfo,
    index: &crate::fir::ResolvedModuleIndex,
    symbols: &FrontendSymbols,
    raw_source: usize,
) -> Result<(), crate::fir::ExternalCallableId> {
    crate::resolve::interface_delegate_calls::complete_local_delegates(
        info,
        index,
        &*symbols.libraries,
        raw_source as u32,
    )?;
    inline_bodies
        .record_builtin_implementations(&info.external_member_facts.builtin_implementations)?;
    let facts = crate::resolve::published_override_facts(index, symbols, raw_source as u32)?;
    inline_bodies.record_builtin_implementations(&facts)
}

fn finish(
    mut index: crate::fir::ResolvedModuleIndex,
    mut inline_bodies: crate::fir::InlineBodyStore,
    sources: crate::fir::SourceMap,
    default_arguments: crate::fir::DefaultArgumentStore,
    unexpected: UnexpectedOrdinaryInlineBody,
) -> Option<StreamedPassState> {
    assert_eq!(
        unexpected.0, 0,
        "Pass 1 may retain only semantically inline checked bodies"
    );
    if let Err(identity) = inline_bodies.retain_defaults(&default_arguments) {
        crate::trace_compiler!(
            "fir",
            "Pass 1 checked default implementation facts conflict for {identity:?}",
        );
        return None;
    }
    index.release_source_coordinates();
    assert!(
        !index.retains_source_coordinates(),
        "Pass 2 must not retain Pass-1 source coordinates"
    );
    Some(StreamedPassState {
        module: crate::fir::FrontendModule::new(index, inline_bodies, default_arguments, sources),
        diagnostic_recovery: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::{LangFeatures, SourceInput};

    #[test]
    fn default_preparation_failure_locates_excluded_expect_provider() {
        let common = "// LANGUAGE: +MultiPlatformProjects\n\
                      expect fun greet(name: String = \"world\"): String\n";
        let platform = "// LANGUAGE: +MultiPlatformProjects\n\
                        actual fun greet(name: String): String = name\n";
        let sources = [
            SourceInput::kotlin(common).with_file_stem("Common"),
            SourceInput::kotlin(platform).with_file_stem("Platform"),
        ];
        let mut build_diags = crate::diag::DiagSink::new();
        let mut headers = crate::fir::stream_file_stub_inventory(
            &sources,
            &LangFeatures::new(),
            &mut build_diags,
            |_, _, _| {},
        );
        assert_eq!(build_diags.diags.len(), 0, "{:?}", build_diags.diags);

        let expect_provider = headers.source_declarations(crate::fir::SourceFileId::from_raw(0))[0];
        let actual_target = headers.source_declarations(crate::fir::SourceFileId::from_raw(1))[0];
        let bindings = crate::resolve::actualization_type_bindings(
            &headers,
            &crate::libraries::EmptySymbolSource,
        );
        let matched = crate::fir::matched_expect_declarations(&headers, &bindings);
        assert!(matched.contains(&expect_provider));
        headers.exclude_declaration_subtrees(&matched);
        assert!(
            headers.stub(expect_provider).is_none(),
            "excluded expect provider must have no stub",
        );
        assert!(headers.stub(actual_target).is_some());

        let mut selected = crate::fx_hash::HashSet::default();
        selected.insert(expect_provider);
        selected.insert(actual_target);
        assert_eq!(first_selected(&headers, &selected), Some(actual_target));

        let mut diags = crate::diag::DiagSink::new();
        DefaultPreparationFailure::at_declaration(
            expect_provider,
            "its checked FIR could not be built",
        )
        .report(&headers, &mut diags);
        assert!(diags.report_unexplained_failures());
        assert_eq!(diags.diags.len(), 1);
        assert_eq!(
            diags.render_all(
                &[("Common.kt", common), ("Platform.kt", platform)],
                crate::diag::DiagnosticNames::Hidden,
            ),
            "Common.kt:2:8: error: internal error: the default argument of this function could not be checked: its checked FIR could not be built\nexpect fun greet(name: String = \"world\"): String\n       ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^\n"
        );
    }
}
