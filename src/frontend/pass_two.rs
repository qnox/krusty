//! The bounded Pass-2 unit of checking: the body groups of one reparsed source and their check.

mod local_visibility;
#[cfg(test)]
mod tests;

use crate::ast::File;
use crate::diag::{DiagSink, Span};

pub(crate) struct ActiveBodyGroup<'a> {
    pub(crate) file: &'a File,
    pub(crate) declarations: &'a crate::fir::ActiveSourceDeclarations,
    pub(crate) raw_source: usize,
    pub(crate) source: crate::fir::SourceFileId,
    pub(crate) group: &'a BodyCheckGroup,
    pub(crate) streamed_cache: &'a crate::fir::StreamedModuleProjectionCache,
}

#[derive(Debug)]
pub(crate) struct BodyCheckGroup {
    pub(crate) root: crate::fir::DeclarationId,
    pub(crate) bodies: crate::fx_hash::HashSet<crate::fir::DeclarationId>,
    pub(crate) work: Vec<crate::fir::BodyWorkItem>,
    /// Local and anonymous classifiers declared inside this group's bodies. Checking those bodies
    /// checks them, so their declaration metadata is handed off with this group's result.
    pub(crate) local_classifiers: Vec<crate::fir::DeclarationId>,
}

/// Partition one active source's stable work by the parser declaration subtree needed to recreate
/// its lexical scopes. Named classifiers are independently reparsed roots; local/anonymous
/// classifiers remain with the enclosing callable that introduces them.
fn body_check_groups(
    work: Vec<(crate::fir::DeclarationId, crate::fir::BodyWorkItem)>,
) -> Vec<BodyCheckGroup> {
    let mut groups = Vec::<(crate::fir::DeclarationId, BodyCheckGroup)>::new();
    for (root, unit) in work {
        crate::trace_compiler!(
            "fir",
            "Pass 2 group body={:?} kind={:?} root={root:?}",
            unit.declaration,
            unit.kind,
        );
        let position = groups
            .iter()
            .position(|(candidate, _)| *candidate == root)
            .unwrap_or_else(|| {
                groups.push((
                    root,
                    BodyCheckGroup {
                        root,
                        bodies: crate::fx_hash::HashSet::default(),
                        work: Vec::new(),
                        local_classifiers: Vec::new(),
                    },
                ));
                groups.len() - 1
            });
        let group = &mut groups[position].1;
        group.bodies.insert(unit.declaration);
        group.work.push(unit);
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

/// Reconstruct checker roots from the one parser unit that is live now. Source containment is
/// consulted only inside that unit to repair parser-hoisted local classifiers; no resulting root
/// survives the callback.
pub(crate) fn active_body_check_groups(
    mut work: Vec<crate::fir::BodyWorkItem>,
    file: &File,
    active: &crate::fir::ActiveSourceDeclarations,
    index: &crate::fir::ResolvedModuleIndex,
) -> Vec<BodyCheckGroup> {
    fn ordinary_root(
        declaration: crate::fir::DeclarationId,
        index: &crate::fir::ResolvedModuleIndex,
    ) -> crate::fir::DeclarationId {
        crate::fir::checker_root(
            index,
            declaration,
            |declaration| index.declaration_anchor(declaration),
            |declaration| index.local_classifier_lexical_root(declaration),
        )
    }

    // Parser hoisting may enumerate a local classifier before the executable declaration that
    // creates it. Check by the live unit's lexical order so the enclosing body publishes capture
    // state before a nested member consumes it. This ordering is computed from the active AST and
    // disappears with it; no Pass-1 coordinate participates.
    work.sort_by_key(|unit| {
        active
            .span(file, unit.declaration)
            .map_or((u32::MAX, u32::MAX, unit.declaration), |span| {
                (span.lo, span.hi, unit.declaration)
            })
    });
    let declarations = work.iter().map(|unit| unit.declaration).collect::<Vec<_>>();
    let mut rooted = Vec::with_capacity(work.len());
    for unit in work {
        let mut root = ordinary_root(unit.declaration, index);
        let root_is_orphaned_local_classifier =
            index.declaration_anchor(root).is_some_and(|anchor| {
                anchor.kind == crate::fir::DeclarationKind::Classifier
                    && anchor.owner.is_none()
                    && index.declaration_header(root).is_some_and(|header| {
                        header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                    })
            });
        if root_is_orphaned_local_classifier {
            if let Some(classifier_span) = active.span(file, root) {
                if let Some(enclosing) = declarations
                    .iter()
                    .copied()
                    .filter(|candidate| *candidate != root)
                    .filter_map(|candidate| {
                        active.span(file, candidate).map(|span| (candidate, span))
                    })
                    .filter(|(_, span)| {
                        span.lo <= classifier_span.lo
                            && classifier_span.hi <= span.hi
                            && *span != classifier_span
                    })
                    .min_by_key(|(_, span)| span.hi - span.lo)
                    .map(|(candidate, _)| candidate)
                {
                    root = ordinary_root(enclosing, index);
                }
            }
        }
        rooted.push((root, unit));
    }
    let mut groups = body_check_groups(rooted);
    // Declaration annotations and other checked header metadata are consumed during this same
    // bounded Pass-2 reparse. A classifier with no executable body (most notably an interface or
    // annotation class) still needs one semantic group, and so does a top-level property or
    // function without one (a `lateinit var`, an `external fun`); tying metadata handoff to body
    // presence silently dropped their annotations, `@set:JvmName` among them. This group selects
    // no body and retains no syntax/FIR after the callback.
    for declaration in active.stable_declarations().filter(|declaration| {
        index
            .declaration_header(*declaration)
            .is_some_and(|header| match header.kind {
                crate::fir::DeclarationKind::Classifier => true,
                crate::fir::DeclarationKind::Property | crate::fir::DeclarationKind::Function => {
                    index
                        .declaration_anchor(*declaration)
                        .is_some_and(|anchor| anchor.owner.is_none())
                }
                _ => false,
            })
    }) {
        if groups.iter().any(|group| group.root == declaration) {
            continue;
        }
        // A local classifier is checked with the body that declares it, so its metadata belongs
        // to the innermost group whose root encloses it. A group of its own would check nothing.
        let local = index
            .declaration_header(declaration)
            .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS));
        let enclosing = local
            .then(|| active.span(file, declaration))
            .flatten()
            .and_then(|classifier_span| {
                groups
                    .iter()
                    .enumerate()
                    .filter(|(_, group)| !group.work.is_empty())
                    .filter_map(|(position, group)| {
                        active.span(file, group.root).map(|span| (position, span))
                    })
                    .filter(|(_, span)| {
                        span.lo <= classifier_span.lo && classifier_span.hi <= span.hi
                    })
                    .min_by_key(|(_, span)| span.hi - span.lo)
                    .map(|(position, _)| position)
            });
        if let Some(position) = enclosing {
            groups[position].local_classifiers.push(declaration);
            continue;
        }
        groups.push(BodyCheckGroup {
            root: declaration,
            bodies: crate::fx_hash::HashSet::default(),
            work: Vec::new(),
            local_classifiers: Vec::new(),
        });
    }
    groups.sort_by_key(|group| {
        active
            .span(file, group.root)
            .map_or((u32::MAX, u32::MAX, group.root), |span| {
                (span.lo, span.hi, group.root)
            })
    });
    groups
}

pub(crate) fn check_body_group(
    active_group: ActiveBodyGroup<'_>,
    symbols: &crate::resolve::PassTwoSymbols,
    index: &mut crate::fir::ResolvedModuleIndex,
    diags: &mut DiagSink,
) -> Option<crate::resolve::TypeInfo> {
    let ActiveBodyGroup {
        file: active_file,
        declarations: active,
        raw_source,
        source: source_id,
        group,
        streamed_cache,
    } = active_group;
    let diagnostics_start = diags.diags.len();
    let selected_roots =
        crate::fx_hash::HashSet::from_iter([active.span(active_file, group.root)?]);
    let body_spans = group
        .bodies
        .iter()
        .filter_map(|declaration| active.span(active_file, *declaration))
        .collect::<Vec<_>>();
    if body_spans.len() != group.bodies.len() {
        let missing = group
            .bodies
            .iter()
            .filter(|declaration| active.span(active_file, **declaration).is_none())
            .copied()
            .collect::<Vec<_>>();
        crate::trace_compiler!(
            "fir",
            "active body declarations without parser bindings root={:?} missing={missing:?}",
            group.root,
        );
        diags.internal_error(
            Span::new(0, 0),
            "internal error: active body declaration has no parser binding",
        );
        return None;
    }
    // A constructor, initializer, accessor, and nested anonymous member can legitimately share the
    // same enclosing expression span. The checker selects syntax regions, so deduplicate only after
    // proving that every stable body declaration has an active parser binding.
    let mut selected_bodies = body_spans
        .into_iter()
        .collect::<crate::fx_hash::HashSet<_>>();
    if selected_bodies.len() != group.bodies.len() {
        crate::trace_compiler!(
            "fir",
            "active body declarations share parser spans root={:?} bindings={:?}",
            group.root,
            group
                .bodies
                .iter()
                .map(|declaration| (*declaration, active.span(active_file, *declaration)))
                .collect::<Vec<_>>(),
        );
    }
    // A local declaration's stable owner chain names the executable declarations whose lexical
    // scopes introduce it. Re-enter those ancestor bodies during this active reparse so nested
    // class headers, captures, and local bindings are checked on their real tower rungs. They are
    // traversal-only: `group.work` still contains only the requested ordinary FIR bodies, and these
    // transient parser spans disappear with the callback.
    for &body in &group.bodies {
        let mut current = body;
        while let Some(owner) = index
            .declaration_header(current)
            .and_then(|header| header.owner)
            .or_else(|| {
                index
                    .declaration_anchor(current)
                    .and_then(|anchor| anchor.owner)
            })
        {
            if owner == group.root {
                if !index
                    .declaration_header(owner)
                    .is_some_and(|header| header.kind == crate::fir::DeclarationKind::Classifier)
                {
                    if let Some(span) = active.span(active_file, owner) {
                        selected_bodies.insert(span);
                    }
                }
                break;
            }
            if let Some(span) = active.span(active_file, owner) {
                selected_bodies.insert(span);
            }
            current = owner;
        }
    }
    let metadata_classifiers = std::iter::once(group.root)
        .chain(group.local_classifiers.iter().copied())
        .collect::<Vec<_>>();
    let mut info = crate::resolve::check_selected_declarations_in_pass_two(
        crate::resolve::SourceFileUnit {
            file: active_file,
            file_index: raw_source as u32,
        },
        crate::resolve::SpanBodySelection {
            declarations: &selected_roots,
            bodies: &selected_bodies,
            stable_bodies: &group.bodies,
            metadata_classifiers: &metadata_classifiers,
        },
        active,
        symbols,
        index,
        streamed_cache,
        diags,
    );
    // Capture discovery and the authoritative body check enter the same active lexical headers.
    // Keep one exact source diagnostic when both observe the same invalid declaration.
    diags.collapse_duplicates_from(diagnostics_start);
    if diags.diags[diagnostics_start..]
        .iter()
        .any(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
    {
        return None;
    }
    if let Err(declarations) = crate::resolve::publish_checked_local_signatures_in_pass_two_root(
        active_file,
        active,
        source_id,
        symbols.semantic_platform(),
        &info,
        index,
        group.root,
        &group.bodies,
    ) {
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: checked local signatures were not publishable: {declarations:?}"
            ),
        );
        return None;
    }
    // Publication populates signatures, property shapes, supertypes, and inherited visibilities
    // onto already-allocated local declarations without changing `declaration_count`. Clear any
    // cached pre-publication projections so re-entries and later groups read the published model.
    streamed_cache.invalidate();
    // The body-local override plans published above can name external declarations no checked
    // selection reached; freeze their builtin implementation facts with the unit's own.
    if let Err(identity) = complete_local_signatures(
        &mut info,
        index,
        symbols.semantic_platform(),
        raw_source as u32,
    ) {
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: selected external member has incomplete builtin implementation facts: {identity:?}"
            ),
        );
        return None;
    }
    // Most local classifiers retain public/default visibility, so their first checked body is
    // already final. Repeat the body check only when publishing an override plan actually made a
    // modifier-less member non-public; that later access check must consume the corrected header.
    // Re-entering every body that merely contains a local classifier makes already-published local
    // inheritance edges look like a second declaration and produces spurious `overrides nothing`.
    let inherited_local_visibility =
        local_visibility::group_published_non_public_member(active_file, active, &info, index);
    if !inherited_local_visibility {
        return Some(info);
    }

    // A body-local classifier does not have a stable checked signature until the first traversal
    // has entered its lexical statement and the bridge above has published that signature. The
    // inherited override plan is part of that signature: member access later in the same enclosing
    // body must therefore be checked against the published plan, not the provisional parser
    // declaration. Repeat the ordinary checker after publication instead of duplicating access or
    // override semantics at this orchestration boundary. The first traversal is discovery-only for
    // this group, so replace its diagnostics with the authoritative traversal's exact sequence.
    diags.diags.truncate(diagnostics_start);
    let mut info = crate::resolve::check_selected_declarations_in_pass_two(
        crate::resolve::SourceFileUnit {
            file: active_file,
            file_index: raw_source as u32,
        },
        crate::resolve::SpanBodySelection {
            declarations: &selected_roots,
            bodies: &selected_bodies,
            stable_bodies: &group.bodies,
            metadata_classifiers: &metadata_classifiers,
        },
        active,
        symbols,
        index,
        streamed_cache,
        diags,
    );
    diags.collapse_duplicates_from(diagnostics_start);
    if diags.diags[diagnostics_start..]
        .iter()
        .any(|diagnostic| diagnostic.severity == crate::diag::Severity::Error)
    {
        return None;
    }
    if let Err(identity) = complete_local_signatures(
        &mut info,
        index,
        symbols.semantic_platform(),
        raw_source as u32,
    ) {
        diags.internal_error(
            Span::new(0, 0),
            format!(
                "internal error: selected external member has incomplete builtin implementation facts: {identity:?}"
            ),
        );
        return None;
    }
    Some(info)
}

/// Finish the selections of a checked unit that read the body-local signatures and override plans
/// published from it.
fn complete_local_signatures(
    info: &mut crate::resolve::TypeInfo,
    index: &crate::fir::ResolvedModuleIndex,
    platform: &dyn crate::libraries::SemanticPlatform,
    source_file: u32,
) -> Result<(), crate::fir::ExternalCallableId> {
    crate::resolve::interface_delegate_calls::complete_local_delegates(
        info,
        index,
        platform,
        source_file,
    )?;
    crate::resolve::record_override_edges(
        &mut info.external_member_facts.builtin_implementations,
        index,
        platform,
        source_file,
    )
}
