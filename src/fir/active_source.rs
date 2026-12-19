//! Parser-native declaration bindings for one active source.
//!
//! Pass 1 retains only the stable declaration stream. When Pass 2 reparses a source, this module
//! zips that fresh parser stream with the stable identities and immediately converts it to arena
//! references. Stable source ranges are deliberately not consulted: they remain diagnostic data,
//! never body locators.

use crate::ast::{
    ClassDecl, ClassInit, Decl, DeclId, File, FunBody, FunDecl, PropDecl, SecondaryCtor,
};
use crate::diag::Span;

use super::{
    extract_file_stubs_for_stable_binding, order_file_stubs, DeclarationFlags, DeclarationId,
    DeclarationIds, DeclarationKind, LookupNames, ResolvedModuleIndex, SourceFileId,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum ActivePropertyRef {
    TopLevel(DeclId),
    ClassBody {
        class: DeclId,
        index: u32,
    },
    EnumEntry {
        class: DeclId,
        entry: u32,
        index: u32,
    },
    ConstructorParameter {
        class: DeclId,
        index: u32,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum ActiveDeclarationRef {
    Function(DeclId),
    ClassMethod {
        class: DeclId,
        index: u32,
    },
    EnumEntryMethod {
        class: DeclId,
        entry: u32,
        index: u32,
    },
    Property(ActivePropertyRef),
    Classifier(DeclId),
    PrimaryConstructor {
        class: DeclId,
    },
    SecondaryConstructor {
        class: DeclId,
        index: u32,
    },
    Accessor {
        property: ActivePropertyRef,
        setter: bool,
    },
    ClassInitializer {
        class: DeclId,
        index: u32,
    },
    EnumEntryInitializer {
        class: DeclId,
        entry: u32,
        index: u32,
    },
    EnumEntry {
        class: DeclId,
        index: u32,
    },
    TypeAlias,
    Generated,
}

fn file_declaration_binding(file: &File, parser: DeclId) -> ActiveDeclarationRef {
    match file.decl(parser) {
        Decl::Fun(_) => ActiveDeclarationRef::Function(parser),
        Decl::Class(_) => ActiveDeclarationRef::Classifier(parser),
        Decl::Property(_) => ActiveDeclarationRef::Property(ActivePropertyRef::TopLevel(parser)),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ActiveSourceBindingError {
    InventoryLength,
    InventoryShape(DeclarationId),
    MissingParserDeclaration(DeclarationId),
}

/// Declaration identities rebound to the parser arenas of exactly one active Pass-2 source.
///
/// The values are parser indices, not source coordinates. This object cannot outlive the active
/// `File` by API convention and is dropped with it before the next bounded source is parsed.
#[derive(Clone, Debug)]
pub(crate) struct ActiveSourceDeclarations {
    /// Parser binding of each stable declaration this unit published. Keyed by identity so binding
    /// a file does not allocate a slot for every declaration in the module.
    declarations: crate::fx_hash::HashMap<DeclarationId, ActiveDeclarationRef>,
    /// Reverse binding for the parser declaration inventory extracted from the one live unit.
    /// These are arena-local IDs and the table is dropped together with that unit.
    parser_declarations: Vec<Option<DeclarationId>>,
    /// Parser binding to the stable identities that carry it, in declaration-id order. Lookups
    /// answer from the bindings this unit published, not from a scan of the module.
    by_binding: crate::fx_hash::HashMap<ActiveDeclarationRef, Vec<DeclarationId>>,
}

fn alias_default_binding(
    active: &mut ActiveSourceDeclarations,
    index: &ResolvedModuleIndex,
    provider: DeclarationId,
    target: DeclarationId,
    redirect_reverse_binding: bool,
) -> Result<(), ActiveSourceBindingError> {
    let provider_anchor = index
        .declaration_anchor(provider)
        .ok_or(ActiveSourceBindingError::InventoryShape(provider))?;
    let target_anchor = index
        .declaration_anchor(target)
        .ok_or(ActiveSourceBindingError::InventoryShape(target))?;
    if provider_anchor.kind != target_anchor.kind {
        return Err(ActiveSourceBindingError::InventoryShape(target));
    }
    let binding = active
        .binding(provider)
        .ok_or(ActiveSourceBindingError::MissingParserDeclaration(provider))?;
    if (target.raw() as usize) >= index.declaration_count() {
        return Err(ActiveSourceBindingError::InventoryShape(target));
    }
    let existing = active.declarations.insert(target, binding);
    if redirect_reverse_binding {
        if let Some(existing) = existing.filter(|existing| *existing != binding) {
            if let Some(declarations) = active.by_binding.get_mut(&existing) {
                declarations.retain(|declaration| *declaration != target);
            }
        }
        let declarations = active.by_binding.entry(binding).or_default();
        if !declarations.contains(&target) {
            declarations.push(target);
            declarations.sort_by_key(|declaration| declaration.raw());
        }
    }
    Ok(())
}

/// Sequential cursor over the stable declaration-header stream for one Pass-2 source.
///
/// This cursor is created after reparsing starts and advances only in response to parser units. It
/// contains no body inventory and cannot select or seek to source syntax.
#[derive(Debug)]
pub(crate) struct ActiveSourceCursor {
    declarations: Box<[DeclarationId]>,
    next: usize,
}

impl ActiveSourceCursor {
    pub(crate) fn new(source: SourceFileId, index: &ResolvedModuleIndex) -> Self {
        let mut declarations = index
            .source_inventory(source)
            .iter()
            .copied()
            .filter(|declaration| {
                index
                    .declaration_anchor(*declaration)
                    .is_some_and(|anchor| anchor.kind != DeclarationKind::TypeAlias)
            })
            .collect::<Vec<_>>();
        declarations.sort_by_key(|declaration| {
            (
                index.source_order(*declaration).unwrap_or(u32::MAX),
                *declaration,
            )
        });
        Self {
            declarations: declarations.into_boxed_slice(),
            next: 0,
        }
    }

    pub(crate) fn bind_next(
        &mut self,
        file: &File,
        source: SourceFileId,
        index: &ResolvedModuleIndex,
    ) -> Result<ActiveSourceDeclarations, ActiveSourceBindingError> {
        let mut parser_ids = DeclarationIds::default();
        let mut parser_names = LookupNames::default();
        let parser_len =
            extract_file_stubs_for_stable_binding(file, source, &mut parser_ids, &mut parser_names)
                .0
                .into_iter()
                .filter(|stub| stub.kind != DeclarationKind::TypeAlias)
                .count();
        let end = self
            .next
            .checked_add(parser_len)
            .filter(|end| *end <= self.declarations.len())
            .ok_or(ActiveSourceBindingError::InventoryLength)?;
        let stable = &self.declarations[self.next..end];
        let roots = stable
            .iter()
            .copied()
            .filter(|declaration| {
                index
                    .declaration_anchor(*declaration)
                    .is_some_and(|anchor| anchor.owner.is_none())
            })
            .collect::<crate::fx_hash::HashSet<_>>();
        let active = ActiveSourceDeclarations::bind_selected(
            file,
            source,
            index,
            stable,
            ActiveBindingSelection {
                unit_roots: Some(&roots),
                root_bodies: None,
                selected: None,
                parser_classifier_identities: None,
            },
        )?;
        self.next = end;
        Ok(active)
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.next == self.declarations.len()
    }
}

impl ActiveSourceDeclarations {
    /// Stable declarations represented by this one live parser unit. The iterator exposes only
    /// semantic identities; arena bindings remain private and die with the active unit.
    pub(crate) fn stable_declarations(&self) -> impl Iterator<Item = DeclarationId> + '_ {
        let mut declarations = self.declarations.keys().copied().collect::<Vec<_>>();
        declarations.sort_by_key(|declaration| declaration.raw());
        declarations.into_iter()
    }

    /// Bind a whole-file syntax arena retained by a same-parse caller to the complete stable
    /// declaration stream. Production Pass 2 binds one bounded parser unit at a time through
    /// [`ActiveSourceCursor`]; inspection analysis and focused tests instead retain the complete
    /// syntax arena while consuming the same finalized declaration index. The returned table is
    /// still transient and contains parser indices rather than source coordinates.
    pub(crate) fn bind_complete_source(
        file: &File,
        source: SourceFileId,
        index: &ResolvedModuleIndex,
    ) -> Result<Self, ActiveSourceBindingError> {
        let mut cursor = ActiveSourceCursor::new(source, index);
        let active = cursor.bind_next(file, source, index)?;
        if !cursor.is_finished() {
            return Err(ActiveSourceBindingError::InventoryLength);
        }
        Ok(active)
    }

    /// Bind the stable declarations participating in retained Pass-1 executable fragments to the
    /// parser arena that is live right now. The binding is transient: checked FIR and stable
    /// signatures consume it before the arena is released, and no parser identity crosses into
    /// Pass 2.
    pub(crate) fn bind_retained_fragments(
        file: &File,
        source: SourceFileId,
        index: &ResolvedModuleIndex,
        roots: &crate::fx_hash::HashSet<DeclarationId>,
        bodies: &crate::fx_hash::HashSet<DeclarationId>,
        parser_classifier_identities: &crate::fx_hash::HashMap<DeclId, crate::types::TypeName>,
    ) -> Result<Self, ActiveSourceBindingError> {
        let stable = index
            .source_inventory(source)
            .iter()
            .copied()
            .filter(|declaration| {
                index
                    .declaration_anchor(*declaration)
                    .is_some_and(|anchor| anchor.kind != DeclarationKind::TypeAlias)
            })
            .collect::<Vec<_>>();
        let mut selected = roots
            .iter()
            .chain(bodies)
            .copied()
            .collect::<crate::fx_hash::HashSet<_>>();
        // A retained executable fragment owns every local declaration nested in that fragment.
        // The checker may enter an anonymous/local classifier while checking an inline body or a
        // default expression and must then publish its inferred members against their stable
        // headers. Binding only the provider and its ancestors leaves those descendants with
        // parser-arena identities and makes publication impossible. This expands semantic owner
        // edges only; it neither selects an ordinary body for checking nor retains syntax.
        let retained_roots = selected.clone();
        for declaration in stable.iter().copied() {
            let mut current = Some(declaration);
            while let Some(candidate) = current {
                if retained_roots.contains(&candidate) {
                    selected.insert(declaration);
                    break;
                }
                current = index
                    .local_classifier_lexical_root(candidate)
                    .or_else(|| {
                        index
                            .declaration_header(candidate)
                            .and_then(|header| header.owner)
                    })
                    .or_else(|| {
                        index
                            .declaration_anchor(candidate)
                            .and_then(|anchor| anchor.owner)
                    });
            }
        }
        loop {
            let before = selected.len();
            for declaration in selected.iter().copied().collect::<Vec<_>>() {
                if let Some(owner) = index
                    .declaration_header(declaration)
                    .and_then(|header| header.owner)
                    .or_else(|| {
                        index
                            .declaration_anchor(declaration)
                            .and_then(|anchor| anchor.owner)
                    })
                {
                    selected.insert(owner);
                }
            }
            if selected.len() == before {
                break;
            }
        }
        // Any selected enum entry's lexical body check (for a retained inline member, default, or
        // nested inner class) places its direct sibling properties and methods into scope from
        // their finalized declarations. Bind those member headers here while keeping their bodies
        // unselected.
        for declaration in selected.iter().copied().collect::<Vec<_>>() {
            if !index
                .declaration_anchor(declaration)
                .is_some_and(|anchor| anchor.kind == DeclarationKind::EnumEntry)
            {
                continue;
            }
            for &member in index.owned_declarations(declaration) {
                if index.declaration_anchor(member).is_some_and(|anchor| {
                    matches!(
                        anchor.kind,
                        DeclarationKind::Property | DeclarationKind::Function
                    )
                }) {
                    selected.insert(member);
                }
            }
        }
        Self::bind_selected(
            file,
            source,
            index,
            &stable,
            ActiveBindingSelection {
                unit_roots: None,
                root_bodies: None,
                selected: Some(&selected),
                parser_classifier_identities: Some(parser_classifier_identities),
            },
        )
    }

    /// Bind only signature-owned defaults and the stable declaration headers that lexically own
    /// them. Pass 1 may already have released unrelated ordinary expressions, so those declarations
    /// must neither participate in structural validation nor become active syntax bindings.
    pub(crate) fn bind_defaults(
        file: &File,
        source: SourceFileId,
        index: &ResolvedModuleIndex,
        roots: &crate::fx_hash::HashSet<DeclarationId>,
        providers: &crate::fx_hash::HashSet<DeclarationId>,
        parser_classifier_identities: &crate::fx_hash::HashMap<DeclId, crate::types::TypeName>,
        mappings: &[super::DefaultArgumentProvider],
    ) -> Result<Self, ActiveSourceBindingError> {
        let mut active = Self::bind_retained_fragments(
            file,
            source,
            index,
            roots,
            providers,
            parser_classifier_identities,
        )?;
        active.bind_default_providers(index, mappings)?;
        Ok(active)
    }

    fn bind_default_providers(
        &mut self,
        index: &ResolvedModuleIndex,
        mappings: &[super::DefaultArgumentProvider],
    ) -> Result<(), ActiveSourceBindingError> {
        // These aliases exist only while checking bounded Pass-1 defaults. Actualization replaces a
        // declaration and therefore redirects the structurally paired lexical owner chain. An
        // inherited override borrows the provider's syntax for target-owned FIR. Walking that
        // syntax still selects its original declaration and generic parameter types.
        for work in mappings {
            match work.relation {
                super::DefaultArgumentRelation::SameDeclaration => {
                    if work.provider != work.target {
                        return Err(ActiveSourceBindingError::InventoryShape(work.target));
                    }
                }
                super::DefaultArgumentRelation::ActualizedDeclaration => {
                    let mut provider = Some(work.provider);
                    let mut target = Some(work.target);
                    while let (Some(provider_id), Some(target_id)) = (provider, target) {
                        alias_default_binding(self, index, provider_id, target_id, true)?;
                        provider = index
                            .declaration_anchor(provider_id)
                            .and_then(|anchor| anchor.owner);
                        target = index
                            .declaration_anchor(target_id)
                            .and_then(|anchor| anchor.owner);
                    }
                    if provider.is_some() || target.is_some() {
                        return Err(ActiveSourceBindingError::InventoryShape(work.target));
                    }
                }
                super::DefaultArgumentRelation::InheritedOverride => {
                    alias_default_binding(self, index, work.provider, work.target, false)?;
                }
            }
        }
        Ok(())
    }

    fn bind_selected(
        file: &File,
        source: SourceFileId,
        index: &ResolvedModuleIndex,
        stable: &[DeclarationId],
        selection: ActiveBindingSelection<'_>,
    ) -> Result<Self, ActiveSourceBindingError> {
        let ActiveBindingSelection {
            unit_roots,
            root_bodies,
            selected,
            parser_classifier_identities,
        } = selection;
        let mut parser_ids = DeclarationIds::default();
        let mut parser_names = LookupNames::default();
        let (mut parser_stubs, lexical_owners) =
            extract_file_stubs_for_stable_binding(file, source, &mut parser_ids, &mut parser_names);
        // A source typealias has no ordinary executable unit. The streaming parser can accumulate
        // one immediately before the next declaration callback, while Pass 2 receives its complete
        // compact header environment separately. It therefore participates in neither active AST
        // binding nor body-group cardinality.
        parser_stubs.retain(|stub| stub.kind != DeclarationKind::TypeAlias);
        // Re-form exactly the stream Pass 1 captured from this bounded parse. The shared ordering
        // operation consumes only live syntax coordinates; none survive as a Pass-2 locator.
        order_file_stubs(&mut parser_stubs, &parser_ids, &lexical_owners);
        let mut stable = stable.to_vec();
        stable.sort_by_key(|declaration| index.source_order(*declaration).unwrap_or(u32::MAX));
        let retained_fragment = unit_roots.is_none();
        if !retained_fragment && stable.len() != parser_stubs.len() {
            crate::trace_compiler!(
                "fir",
                "active inventory length mismatch source={source:?} stable={} parser={} stable_ids={stable:?} parser_stubs={parser_stubs:?}",
                stable.len(),
                parser_stubs.len(),
            );
            return Err(ActiveSourceBindingError::InventoryLength);
        }

        let mut parser_to_stable = if retained_fragment {
            bind_retained_parser_declarations(
                file,
                source,
                index,
                &stable,
                ParserDeclarationInventory {
                    ids: &parser_ids,
                    names: &parser_names,
                    stubs: &parser_stubs,
                },
                selected.expect("retained fragment binding has an explicit stable selection"),
                parser_classifier_identities
                    .expect("retained fragment binding has exact classifier identities"),
            )?
        } else {
            let mut parser_to_stable = vec![None; parser_ids.len()];
            for (&stable, parser) in stable.iter().zip(&parser_stubs) {
                let slot = parser_to_stable
                    .get_mut(parser.id.raw() as usize)
                    .ok_or_else(|| {
                        crate::trace_compiler!(
                            "fir",
                            "active parser id outside declaration arena stable={stable:?} parser={:?} parser_ids={} stubs={parser_stubs:?}",
                            parser.id,
                            parser_ids.len(),
                        );
                        ActiveSourceBindingError::InventoryShape(stable)
                    })?;
                *slot = Some(stable);
            }
            parser_to_stable
        };
        bind_auxiliary_parser_declarations(source, index, &parser_ids, &mut parser_to_stable);

        for parser in &parser_stubs {
            let Some(stable) = parser_to_stable
                .get(parser.id.raw() as usize)
                .and_then(|stable| *stable)
            else {
                continue;
            };
            if selected.is_some_and(|selected| !selected.contains(&stable)) {
                continue;
            }
            let stable_anchor = index
                .declaration_anchor(stable)
                .ok_or(ActiveSourceBindingError::InventoryShape(stable))?;
            let parser_anchor = parser_ids
                .anchor(parser.id)
                .ok_or(ActiveSourceBindingError::InventoryShape(stable))?;
            let parser_owner = parser_anchor.owner.and_then(|owner| {
                parser_to_stable
                    .get(owner.raw() as usize)
                    .and_then(|owner| *owner)
            });
            let unit_local_sibling = unit_roots.is_some_and(|roots| {
                roots.contains(&stable) || stable_anchor.kind == DeclarationKind::Classifier
            });
            let parser_name = parser.lookup_name.and_then(|name| parser_names.get(name));
            let stable_name = index.declaration_name(stable);
            let stable_header = index.declaration_header(stable);
            let generated_local_classifier_name = stable_header.is_some_and(|header| {
                header.kind == DeclarationKind::Classifier
                    && header.flags.has(DeclarationFlags::LOCAL_CLASS)
            });
            // The whole-file Pass-1 parser hoists a statement-local classifier into the file
            // declaration arena, so its transient parser anchor has no owner. The compact header
            // has already repaired that semantic owner while both source structures were live.
            // Joining the selected stable identity to this live parser declaration is therefore
            // allowed to differ only on that owner edge; descendants bind through the classifier
            // normally. The transient binding is consumed before Pass 2.
            // Retained-fragment syntax may omit the ordinary property initializer/accessor that
            // originally introduced an anonymous classifier while retaining an inline descendant
            // body from that classifier. Re-extracting the reduced AST can then recover only a
            // wider classifier owner (or no owner). The compact header already captured the exact
            // executable owner while the complete Pass-1 unit was live, so retained-fragment
            // binding must trust that stable edge for every local classifier. Bounded Pass 2 still
            // requires exact owner equality because its ordinary unit is complete.
            let pass_one_hoisted_local_classifier =
                unit_roots.is_none() && generated_local_classifier_name;
            // Actualization deliberately removes the expect header from the semantic index while
            // retaining its stable anchor as a default-expression provider. Its parser spelling is
            // therefore unavailable from `declaration_name`; structural kind/owner/sibling checks
            // below still bind it exactly. A statement-local classifier's parser-generated suffix
            // contains an arena index, which necessarily changes when bounded Pass 2 resets the
            // arena for its unit. Its stable identity is the selected declaration's structural
            // position, never that temporary spelling. Ordinary surviving headers compare names.
            if stable_header.is_some()
                && !generated_local_classifier_name
                && stable_name != parser_name
            {
                crate::trace_compiler!(
                    "fir",
                    "active inventory name mismatch stable={stable:?} stable_name={stable_name:?} parser={:?} parser_name={parser_name:?}",
                    parser.id,
                );
                return Err(ActiveSourceBindingError::InventoryShape(stable));
            }
            if unit_roots.is_some_and(|roots| roots.contains(&stable)) {
                // An actualized-away expect deliberately has an anchor in the stable declaration
                // stream but no semantic header. Sequential Pass 2 still consumes and drops that
                // parser unit; there is simply no body to publish from it.
                if let Some(stable_header) = stable_header {
                    if stable_header.flags.has(DeclarationFlags::EXPECT)
                        != parser.flags.has(DeclarationFlags::EXPECT)
                        || (root_bodies.is_some_and(|bodies| bodies.contains(&stable))
                            && parser.body.is_none())
                    {
                        crate::trace_compiler!(
                            "fir",
                            "active root body/expect mismatch stable={stable:?} stable_flags={:?} parser={parser:?} root_bodies={root_bodies:?}",
                            stable_header.flags,
                        );
                        return Err(ActiveSourceBindingError::InventoryShape(stable));
                    }
                }
            }
            if stable_anchor.source != source
                || stable_anchor.kind != parser_anchor.kind
                || (!unit_local_sibling && stable_anchor.sibling != parser_anchor.sibling)
                || (!pass_one_hoisted_local_classifier && stable_anchor.owner != parser_owner)
            {
                crate::trace_compiler!(
                    "fir",
                    "active inventory shape mismatch stable={stable:?} stable_anchor={stable_anchor:?} parser={:?} parser_anchor={parser_anchor:?} parser_owner={parser_owner:?}",
                    parser.id,
                );
                return Err(ActiveSourceBindingError::InventoryShape(stable));
            }
        }

        let mut parser_flags = vec![DeclarationFlags::default(); parser_ids.len()];
        for stub in &parser_stubs {
            let Some(flags) = parser_flags.get_mut(stub.id.raw() as usize) else {
                crate::trace_compiler!(
                    "fir",
                    "active stub id outside flags arena stub={stub:?} parser_ids={}",
                    parser_ids.len(),
                );
                return Err(ActiveSourceBindingError::InventoryShape(stub.id));
            };
            *flags = stub.flags;
        }
        let mut parser_bindings = vec![None; parser_ids.len()];
        loop {
            let mut changed = false;
            for raw in 0..parser_ids.len() {
                if parser_bindings.get(raw).is_some_and(Option::is_some) {
                    continue;
                }
                let parser = DeclarationId::from_raw(
                    u32::try_from(raw).expect("active parser declarations exceed packed identity"),
                );
                let Some(anchor) = parser_ids.anchor(parser) else {
                    continue;
                };
                let owner = match anchor.owner {
                    Some(owner) => {
                        let Some(owner) = parser_bindings
                            .get(owner.raw() as usize)
                            .and_then(|binding| *binding)
                        else {
                            continue;
                        };
                        Some(owner)
                    }
                    None => None,
                };
                let Some(binding) =
                    active_binding(file, anchor.kind, parser_flags[raw], anchor.sibling, owner)
                else {
                    continue;
                };
                parser_bindings[raw] = Some(binding);
                changed = true;
            }
            if !changed {
                break;
            }
        }

        let parser_declarations = parser_to_stable.clone();
        let mut declarations = crate::fx_hash::HashMap::default();
        let mut by_binding: crate::fx_hash::HashMap<ActiveDeclarationRef, Vec<DeclarationId>> =
            crate::fx_hash::HashMap::default();
        for (raw, stable) in parser_to_stable.into_iter().enumerate() {
            let Some(stable) = stable else {
                continue;
            };
            let Some(binding) = parser_bindings.get(raw).and_then(|binding| *binding) else {
                return Err(ActiveSourceBindingError::MissingParserDeclaration(stable));
            };
            if (stable.raw() as usize) >= index.declaration_count() {
                crate::trace_compiler!(
                    "fir",
                    "active stable id outside declaration index stable={stable:?} declaration_count={}",
                    index.declaration_count(),
                );
                return Err(ActiveSourceBindingError::InventoryShape(stable));
            }
            if let Some(prior) = declarations.get(&stable) {
                if *prior != binding {
                    crate::trace_compiler!(
                        "fir",
                        "active stable declaration has conflicting parser bindings stable={stable:?} parser_raw={raw} parser_anchor={:?} prior={prior:?} next={binding:?}",
                        parser_ids.anchor(DeclarationId::from_raw(
                            u32::try_from(raw).expect("parser declaration overflow"),
                        )),
                    );
                    return Err(ActiveSourceBindingError::InventoryShape(stable));
                }
                continue;
            }
            declarations.insert(stable, binding);
            by_binding.entry(binding).or_default().push(stable);
        }
        for declarations in by_binding.values_mut() {
            declarations.sort_by_key(|declaration| declaration.raw());
        }
        Ok(Self {
            declarations,
            parser_declarations,
            by_binding,
        })
    }

    /// Discover executable bodies from the parser unit that is live now. No body identity or body
    /// presence fact from Pass 1 participates in this enumeration.
    pub(crate) fn ordinary_body_work(
        &self,
        file: &File,
        source: SourceFileId,
        index: &ResolvedModuleIndex,
    ) -> Result<Vec<super::BodyWorkItem>, ActiveSourceBindingError> {
        let mut parser_ids = DeclarationIds::default();
        let mut parser_names = LookupNames::default();
        let (parser_stubs, _) =
            extract_file_stubs_for_stable_binding(file, source, &mut parser_ids, &mut parser_names);
        let retained_by_inline_owner = |declaration: DeclarationId| {
            let mut current = Some(declaration);
            let mut seen = crate::fx_hash::HashSet::default();
            while let Some(candidate) = current {
                if !seen.insert(candidate) {
                    return false;
                }
                if index
                    .callable_for_declaration(candidate)
                    .is_some_and(super::ResolvedCallableHeader::is_inline)
                {
                    return true;
                }
                current = index
                    .local_classifier_lexical_root(candidate)
                    .or_else(|| {
                        index
                            .declaration_header(candidate)
                            .and_then(|header| header.owner)
                    })
                    .or_else(|| {
                        index
                            .declaration_anchor(candidate)
                            .and_then(|anchor| anchor.owner)
                    });
            }
            false
        };
        let mut work = parser_stubs
            .into_iter()
            .filter_map(|stub| stub.body.map(|kind| (stub, kind)))
            .filter_map(|(stub, kind)| {
                self.parser_declarations
                    .get(stub.id.raw() as usize)
                    .and_then(|declaration| *declaration)
                    .map(|declaration| (declaration, kind))
            })
            .filter(|(declaration, _)| index.declaration_header(*declaration).is_some())
            .filter(|(declaration, _)| !retained_by_inline_owner(*declaration))
            .map(|(declaration, kind)| {
                if index.declaration_anchor(declaration).is_none() {
                    return Err(ActiveSourceBindingError::InventoryShape(declaration));
                }
                Ok(super::BodyWorkItem {
                    declaration,
                    owner: super::BodyOwnerId::from_raw(declaration.raw()),
                    kind,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        work.sort_by_key(|unit| {
            self.span(file, unit.declaration)
                .map_or((u32::MAX, u32::MAX, unit.declaration), |span| {
                    (span.lo, span.hi, unit.declaration)
                })
        });
        Ok(work)
    }

    fn binding(&self, declaration: DeclarationId) -> Option<ActiveDeclarationRef> {
        self.declarations.get(&declaration).copied()
    }

    pub(crate) fn same_parser_declaration(
        &self,
        left: DeclarationId,
        right: DeclarationId,
    ) -> bool {
        self.binding(left)
            .is_some_and(|left| Some(left) == self.binding(right))
    }

    /// The other stable identity that binds the same parser node and carries the repaired local
    /// classifier header. An early ancestry alias and the published local class share a parser
    /// binding; callers follow the published one. This does not walk the module.
    pub(crate) fn same_parser_local_class(
        &self,
        candidate: DeclarationId,
        index: &ResolvedModuleIndex,
    ) -> Option<DeclarationId> {
        let binding = self.binding(candidate)?;
        self.by_binding
            .get(&binding)?
            .iter()
            .copied()
            .find(|other| {
                *other != candidate
                    && index
                        .declaration_header(*other)
                        .is_some_and(|header| header.flags.has(DeclarationFlags::LOCAL_CLASS))
            })
    }

    fn first_bound(&self, binding: ActiveDeclarationRef) -> Option<DeclarationId> {
        self.by_binding
            .get(&binding)
            .and_then(|declarations| declarations.first().copied())
    }

    /// When a parser binding is recorded twice, the published header is the one later phases may
    /// use. `max_by_key` keeps the last equal key, matching a low-to-high scan of declaration ids.
    fn canonical_bound(
        &self,
        binding: ActiveDeclarationRef,
        index: &ResolvedModuleIndex,
    ) -> Option<DeclarationId> {
        self.by_binding.get(&binding).and_then(|declarations| {
            declarations
                .iter()
                .copied()
                .max_by_key(|declaration| index.declaration_header(*declaration).is_some())
        })
    }

    pub(crate) fn classifier_declaration(&self, parser: DeclId) -> Option<DeclarationId> {
        self.first_bound(ActiveDeclarationRef::Classifier(parser))
    }

    pub(crate) fn canonical_classifier_declaration(
        &self,
        parser: DeclId,
        index: &ResolvedModuleIndex,
    ) -> Option<DeclarationId> {
        self.canonical_bound(ActiveDeclarationRef::Classifier(parser), index)
    }

    /// Stable identity of one parser declaration in the active file-level declaration stream.
    /// Nested members are reached through their stable owner; this reverse map is only for choosing
    /// the bounded root that the parser handed to the checker.
    pub(crate) fn file_declaration(&self, file: &File, parser: DeclId) -> Option<DeclarationId> {
        self.first_bound(file_declaration_binding(file, parser))
    }

    /// Selected stable identity carried by one parser file declaration.
    ///
    /// Default actualization binds the removed expect provider and surviving actual target to the
    /// same parser declaration. The bounded default pass selects the provider's lexical root, so
    /// it must consume that exact identity rather than whichever alias has the lowest declaration
    /// number. More than one selected identity on one parser node is an invalid bounded selection.
    pub(crate) fn selected_file_declaration(
        &self,
        file: &File,
        parser: DeclId,
        selected: &crate::fx_hash::HashSet<DeclarationId>,
    ) -> Option<DeclarationId> {
        let declarations = self
            .by_binding
            .get(&file_declaration_binding(file, parser))?;
        let mut matches = declarations
            .iter()
            .copied()
            .filter(|declaration| selected.contains(declaration));
        let declaration = matches.next()?;
        assert!(
            matches.next().is_none(),
            "one parser root cannot carry multiple selected stable identities",
        );
        Some(declaration)
    }

    pub(crate) fn top_level_property_declaration(&self, parser: DeclId) -> Option<DeclarationId> {
        self.first_bound(ActiveDeclarationRef::Property(ActivePropertyRef::TopLevel(
            parser,
        )))
    }

    pub(crate) fn constructor_property_declaration(
        &self,
        class: DeclId,
        index: u32,
    ) -> Option<DeclarationId> {
        self.first_bound(ActiveDeclarationRef::Property(
            ActivePropertyRef::ConstructorParameter { class, index },
        ))
    }

    pub(crate) fn class_body_property_declaration(
        &self,
        class: DeclId,
        index: u32,
    ) -> Option<DeclarationId> {
        self.first_bound(ActiveDeclarationRef::Property(
            ActivePropertyRef::ClassBody { class, index },
        ))
    }

    pub(crate) fn enum_entry_declaration(
        &self,
        class: DeclId,
        entry: u32,
    ) -> Option<DeclarationId> {
        self.first_bound(ActiveDeclarationRef::EnumEntry {
            class,
            index: entry,
        })
    }

    pub(crate) fn enum_entry_property_declaration(
        &self,
        class: DeclId,
        entry: u32,
        property: u32,
    ) -> Option<DeclarationId> {
        self.first_bound(ActiveDeclarationRef::Property(
            ActivePropertyRef::EnumEntry {
                class,
                entry,
                index: property,
            },
        ))
    }

    pub(crate) fn enum_entry_method_declaration(
        &self,
        class: DeclId,
        entry: u32,
        method: u32,
    ) -> Option<DeclarationId> {
        self.first_bound(ActiveDeclarationRef::EnumEntryMethod {
            class,
            entry,
            index: method,
        })
    }

    pub(crate) fn class_initializer_declaration(
        &self,
        class: DeclId,
        index: u32,
    ) -> Option<DeclarationId> {
        self.first_bound(ActiveDeclarationRef::ClassInitializer { class, index })
    }

    pub(crate) fn enum_entry_initializer_declaration(
        &self,
        class: DeclId,
        entry: u32,
        index: u32,
    ) -> Option<DeclarationId> {
        self.first_bound(ActiveDeclarationRef::EnumEntryInitializer {
            class,
            entry,
            index,
        })
    }

    pub(crate) fn constructor_declaration(
        &self,
        class: DeclId,
        secondary: Option<u32>,
    ) -> Option<DeclarationId> {
        let binding = match secondary {
            Some(index) => ActiveDeclarationRef::SecondaryConstructor { class, index },
            None => ActiveDeclarationRef::PrimaryConstructor { class },
        };
        self.first_bound(binding)
    }

    pub(crate) fn source_member_declaration(
        &self,
        file: &File,
        index: &ResolvedModuleIndex,
        member: crate::libraries::SourceMember,
    ) -> Option<DeclarationId> {
        let binding = match member {
            crate::libraries::SourceMember::Class { owner, method, .. } => {
                ActiveDeclarationRef::ClassMethod {
                    class: DeclId(owner),
                    index: method,
                }
            }
            crate::libraries::SourceMember::EnumEntry {
                owner,
                entry,
                method,
                ..
            } => ActiveDeclarationRef::EnumEntryMethod {
                class: DeclId(owner),
                entry,
                index: method,
            },
            crate::libraries::SourceMember::ClassProperty {
                owner, property, ..
            } => {
                // `owner` is a parser id from the file that declared the member. A dependency
                // member's id is not an index into the active unit; the previous scan only asked
                // classes that this unit had already bound, so a foreign id returned no overlay
                // instead of indexing off the end of this arena.
                let class = DeclId(owner);
                file.decl_arena.get(class.0 as usize)?;
                let primary = class_decl(file, class).map_or(0, |class| class.props.len());
                let index = u32::try_from((property as usize).checked_sub(primary)?)
                    .expect("a class-body property index fits in a declaration sibling");
                ActiveDeclarationRef::Property(ActivePropertyRef::ClassBody { class, index })
            }
        };
        // Anonymous/local declarations can retain a parser-ancestry alias alongside the
        // repaired semantic declaration. Only the latter owns a published header and may
        // cross into checked FIR. This is the source-member counterpart of
        // `canonical_classifier_declaration`; both choose by stable semantic publication,
        // never by a source range or parser ID.
        self.canonical_bound(binding, index)
    }

    pub(crate) fn function<'a>(
        &self,
        file: &'a File,
        declaration: DeclarationId,
    ) -> Option<&'a FunDecl> {
        match self.binding(declaration)? {
            ActiveDeclarationRef::Function(declaration) => match file.decl(declaration) {
                Decl::Fun(function) => Some(function),
                Decl::Class(_) | Decl::Property(_) => None,
            },
            ActiveDeclarationRef::ClassMethod { class, index } => {
                class_decl(file, class)?.methods.get(index as usize)
            }
            ActiveDeclarationRef::EnumEntryMethod {
                class,
                entry,
                index,
            } => class_decl(file, class)?
                .enum_entries
                .get(entry as usize)?
                .methods
                .get(index as usize),
            _ => None,
        }
    }

    pub(crate) fn property<'a>(
        &self,
        file: &'a File,
        declaration: DeclarationId,
    ) -> Option<&'a PropDecl> {
        let property = match self.binding(declaration)? {
            ActiveDeclarationRef::Property(property)
            | ActiveDeclarationRef::Accessor { property, .. } => property,
            _ => return None,
        };
        property_ref(file, property)
    }

    pub(crate) fn constructor_parameter<'a>(
        &self,
        file: &'a File,
        declaration: DeclarationId,
    ) -> Option<&'a crate::ast::PropParam> {
        let ActiveDeclarationRef::Property(ActivePropertyRef::ConstructorParameter {
            class,
            index,
        }) = self.binding(declaration)?
        else {
            return None;
        };
        class_decl(file, class)?.props.get(index as usize)
    }

    pub(crate) fn class<'a>(
        &self,
        file: &'a File,
        declaration: DeclarationId,
    ) -> Option<(DeclId, &'a ClassDecl)> {
        let ActiveDeclarationRef::Classifier(declaration) = self.binding(declaration)? else {
            return None;
        };
        Some((declaration, class_decl(file, declaration)?))
    }

    pub(crate) fn constructor<'a>(
        &self,
        file: &'a File,
        declaration: DeclarationId,
    ) -> Option<(DeclId, &'a ClassDecl, Option<&'a SecondaryCtor>)> {
        match self.binding(declaration)? {
            ActiveDeclarationRef::PrimaryConstructor { class } => {
                Some((class, class_decl(file, class)?, None))
            }
            ActiveDeclarationRef::SecondaryConstructor { class, index } => {
                let class_decl = class_decl(file, class)?;
                Some((
                    class,
                    class_decl,
                    class_decl.secondary_ctors.get(index as usize),
                ))
            }
            _ => None,
        }
    }

    pub(crate) fn enum_entry<'a>(
        &self,
        file: &'a File,
        declaration: DeclarationId,
    ) -> Option<&'a crate::ast::AstEnumEntry> {
        let ActiveDeclarationRef::EnumEntry { class, index } = self.binding(declaration)? else {
            return None;
        };
        class_decl(file, class)?.enum_entries.get(index as usize)
    }

    pub(crate) fn expression(
        &self,
        file: &File,
        declaration: DeclarationId,
    ) -> Option<crate::ast::ExprId> {
        match self.binding(declaration)? {
            ActiveDeclarationRef::ClassInitializer { class, index } => {
                match class_decl(file, class)?.init_order.get(index as usize)? {
                    ClassInit::Block(expression) => Some(*expression),
                    ClassInit::PropInit(_) => None,
                }
            }
            ActiveDeclarationRef::EnumEntryInitializer {
                class,
                entry,
                index,
            } => match class_decl(file, class)?
                .enum_entries
                .get(entry as usize)?
                .init_order
                .get(index as usize)?
            {
                ClassInit::Block(expression) => Some(*expression),
                ClassInit::PropInit(_) => None,
            },
            _ => None,
        }
    }

    pub(crate) fn span(&self, file: &File, declaration: DeclarationId) -> Option<Span> {
        match self.binding(declaration)? {
            ActiveDeclarationRef::Function(_)
            | ActiveDeclarationRef::ClassMethod { .. }
            | ActiveDeclarationRef::EnumEntryMethod { .. } => {
                Some(self.function(file, declaration)?.span)
            }
            ActiveDeclarationRef::Property(_) => Some(self.property(file, declaration)?.span),
            ActiveDeclarationRef::Classifier(_) => Some(self.class(file, declaration)?.1.span),
            ActiveDeclarationRef::PrimaryConstructor { class } => {
                Some(class_decl(file, class)?.span)
            }
            ActiveDeclarationRef::SecondaryConstructor { class, index } => Some(
                class_decl(file, class)?
                    .secondary_ctors
                    .get(index as usize)?
                    .span,
            ),
            ActiveDeclarationRef::Accessor { property, setter } => {
                let property = property_ref(file, property)?;
                let body = if setter {
                    property.setter.as_ref()?.body.as_ref()
                } else {
                    property.getter.as_ref()
                };
                body.and_then(|body| fun_body_root(body).and_then(|root| file.expr_span(root)))
                    .or(Some(property.span))
            }
            ActiveDeclarationRef::ClassInitializer { .. }
            | ActiveDeclarationRef::EnumEntryInitializer { .. } => {
                file.expr_span(self.expression(file, declaration)?)
            }
            ActiveDeclarationRef::EnumEntry { class, index } => Some(
                class_decl(file, class)?
                    .enum_entries
                    .get(index as usize)?
                    .span,
            ),
            ActiveDeclarationRef::TypeAlias | ActiveDeclarationRef::Generated => None,
        }
    }
}

/// Optional stable-declaration filters for one active-source binding.
struct ActiveBindingSelection<'a> {
    unit_roots: Option<&'a crate::fx_hash::HashSet<DeclarationId>>,
    root_bodies: Option<&'a crate::fx_hash::HashSet<DeclarationId>>,
    selected: Option<&'a crate::fx_hash::HashSet<DeclarationId>>,
    parser_classifier_identities:
        Option<&'a crate::fx_hash::HashMap<DeclId, crate::types::TypeName>>,
}

/// Parser declarations re-extracted for one retained fragment.
struct ParserDeclarationInventory<'a> {
    ids: &'a DeclarationIds,
    names: &'a LookupNames,
    stubs: &'a [super::DeclarationStub],
}

/// Bind parser-only ancestry nodes (notably anonymous/local classifier owners) by their stable
/// owner-local structure. These declarations are absent from the public header inventory, but an
/// inventoried child can still name one as its owner. No source range participates in the match.
/// Join a compacted same-parse fragment to stable declarations by semantic structure.
///
/// Retained Pass-1 syntax may have released an ordinary accessor body or anonymous-object
/// expression. Re-extracting that fragment can therefore change diagnostic spans and recover a
/// wider owner for a hoisted local classifier. Neither fact changes declaration identity. Match
/// owner/kind/sibling/name instead of zipping a range-sorted stream; bounded Pass 2 still uses the
/// stricter complete-unit zip above.
fn bind_retained_parser_declarations(
    file: &File,
    source: SourceFileId,
    index: &ResolvedModuleIndex,
    stable: &[DeclarationId],
    parser: ParserDeclarationInventory<'_>,
    selected: &crate::fx_hash::HashSet<DeclarationId>,
    parser_classifier_identities: &crate::fx_hash::HashMap<DeclId, crate::types::TypeName>,
) -> Result<Vec<Option<DeclarationId>>, ActiveSourceBindingError> {
    let ParserDeclarationInventory {
        ids: parser_ids,
        names: parser_names,
        stubs: parser_stubs,
    } = parser;
    let mut parser_to_stable = vec![None; parser_ids.len()];
    // Selected stable declarations of this source, bucketed by the structural key a parser stub
    // matches on. A file of a few thousand declarations matched each stub against every stable
    // candidate, and asked the whole binding vector whether each was already bound — cubic in
    // the file. The buckets and the bound set make each stub's search proportional to its
    // structural siblings.
    let mut structural: crate::fx_hash::HashMap<(DeclarationKind, u32), Vec<DeclarationId>> =
        crate::fx_hash::HashMap::default();
    for candidate in stable.iter().copied() {
        if !selected.contains(&candidate) {
            continue;
        }
        let Some(anchor) = index.declaration_anchor(candidate) else {
            continue;
        };
        if anchor.source != source {
            continue;
        }
        structural
            .entry((anchor.kind, anchor.sibling))
            .or_default()
            .push(candidate);
    }
    let mut bound = crate::fx_hash::HashSet::default();
    loop {
        let before = parser_to_stable.iter().flatten().count();
        for parser in parser_stubs {
            let raw = parser.id.raw() as usize;
            if parser_to_stable.get(raw).is_some_and(Option::is_some) {
                continue;
            }
            let Some(parser_anchor) = parser_ids.anchor(parser.id) else {
                continue;
            };
            let mapped_owner = match parser_anchor.owner {
                None => Some(None),
                Some(owner) => parser_to_stable
                    .get(owner.raw() as usize)
                    .and_then(|owner| owner.map(Some)),
            };
            let parser_name = parser.lookup_name.and_then(|name| parser_names.get(name));
            let parser_classifier_identity = (parser_anchor.kind == DeclarationKind::Classifier
                && !parser.flags.has(DeclarationFlags::COMPANION))
            .then(|| file.decls.get(parser_anchor.sibling as usize).copied())
            .flatten()
            .and_then(|declaration| parser_classifier_identities.get(&declaration).copied());
            let candidates = structural
                .get(&(parser_anchor.kind, parser_anchor.sibling))
                .map(Vec::as_slice)
                .unwrap_or_default();
            let mut matches = candidates.iter().copied().filter(|candidate| {
                if bound.contains(candidate) {
                    return false;
                }
                let Some(anchor) = index.declaration_anchor(*candidate) else {
                    return false;
                };
                let header = index.declaration_header(*candidate);
                let local_classifier = header.is_some_and(|header| {
                    header.kind == DeclarationKind::Classifier
                        && header.flags.has(DeclarationFlags::LOCAL_CLASS)
                });
                if !local_classifier && mapped_owner != Some(anchor.owner) {
                    return false;
                }
                if local_classifier
                    && parser_classifier_identity.is_none_or(|identity| {
                        index.classifier_identity(*candidate) != Some(identity)
                    })
                {
                    return false;
                }
                if let Some(header) = header {
                    for flag in [
                        DeclarationFlags::COMPANION,
                        DeclarationFlags::COMPILER_GENERATED,
                        DeclarationFlags::PROPERTY_PARAMETER,
                    ] {
                        if header.flags.has(flag) != parser.flags.has(flag) {
                            return false;
                        }
                    }
                    if !local_classifier && index.declaration_name(*candidate) != parser_name {
                        return false;
                    }
                }
                true
            });
            let Some(candidate) = matches.next() else {
                continue;
            };
            if matches.next().is_some() {
                continue;
            }
            parser_to_stable[raw] = Some(candidate);
            bound.insert(candidate);
        }
        bind_auxiliary_parser_declarations(source, index, parser_ids, &mut parser_to_stable);
        // The auxiliary pass binds through the vector directly; fold its additions into the set.
        bound.extend(parser_to_stable.iter().flatten().copied());
        if parser_to_stable.iter().flatten().count() == before {
            break;
        }
    }

    if let Some(missing) = stable
        .iter()
        .copied()
        .find(|candidate| selected.contains(candidate) && !bound.contains(candidate))
    {
        crate::trace_compiler!(
            "fir",
            "retained fragment has no structural parser declaration stable={missing:?} anchor={:?} name={:?}",
            index.declaration_anchor(missing),
            index.declaration_name(missing),
        );
        return Err(ActiveSourceBindingError::MissingParserDeclaration(missing));
    }
    Ok(parser_to_stable)
}

fn bind_auxiliary_parser_declarations(
    source: SourceFileId,
    index: &ResolvedModuleIndex,
    parser_ids: &DeclarationIds,
    parser_to_stable: &mut [Option<DeclarationId>],
) {
    // Headerless ancestry is matched by owner/kind/sibling. Candidates are this source's
    // declarations only: scanning the whole module for every unbound parser node, and asking the
    // binding vector whether each was already taken, was quadratic in the module. A file whose
    // only executable fragments are parameter defaults paid that cost once per file.
    let mut by_structure: crate::fx_hash::HashMap<
        (Option<DeclarationId>, DeclarationKind, u32),
        Vec<DeclarationId>,
    > = crate::fx_hash::HashMap::default();
    for stable in index.declarations_in_source(source).iter().copied() {
        if index.declaration_header(stable).is_some() {
            continue;
        }
        let Some(anchor) = index.declaration_anchor(stable) else {
            continue;
        };
        by_structure
            .entry((anchor.owner, anchor.kind, anchor.sibling))
            .or_default()
            .push(stable);
    }
    let mut bound: crate::fx_hash::HashSet<DeclarationId> =
        parser_to_stable.iter().flatten().copied().collect();
    loop {
        let mut changed = false;
        // An inventoried child gives an exact structural identity to a parser-only owner. Bind
        // that reverse edge before attempting owner-local matching: deeply nested anonymous
        // objects can have several headerless ancestry nodes with identical sibling ordinals, but
        // the selected child's stable owner is unambiguous.
        for raw in 0..parser_ids.len() {
            let Some(stable) = parser_to_stable.get(raw).and_then(|stable| *stable) else {
                continue;
            };
            let parser = DeclarationId::from_raw(
                u32::try_from(raw).expect("active parser declarations exceed packed identity"),
            );
            let Some(parser_owner) = parser_ids.anchor(parser).and_then(|anchor| anchor.owner)
            else {
                continue;
            };
            let Some(stable_owner) = index
                .declaration_anchor(stable)
                .and_then(|anchor| anchor.owner)
            else {
                continue;
            };
            let Some(slot) = parser_to_stable.get_mut(parser_owner.raw() as usize) else {
                continue;
            };
            if slot.is_none() {
                *slot = Some(stable_owner);
                bound.insert(stable_owner);
                changed = true;
            }
        }
        for raw in 0..parser_ids.len() {
            if parser_to_stable.get(raw).is_some_and(Option::is_some) {
                continue;
            }
            let parser = DeclarationId::from_raw(
                u32::try_from(raw).expect("active parser declarations exceed packed identity"),
            );
            let Some(anchor) = parser_ids.anchor(parser) else {
                continue;
            };
            let owner = match anchor.owner {
                Some(owner) => {
                    let Some(owner) = parser_to_stable
                        .get(owner.raw() as usize)
                        .and_then(|owner| *owner)
                    else {
                        continue;
                    };
                    Some(owner)
                }
                None => None,
            };
            // A bounded parse renumbers `file.decls`, so a parser-only hoisted classifier can
            // accidentally have the same owner/kind/sibling tuple as an already-bound nested
            // classifier from the whole-file Pass-1 stream. Structural fallback is only for
            // identities absent from that direct stream; never steal one already claimed by a
            // real parser stub. Exact duplicate ancestry nodes are bound above through their
            // inventoried child's stable owner.
            //
            // This fallback exists only for parser-ancestry nodes that have no semantic
            // declaration in the stable header stream. A declaration with a published header
            // belongs either to this bounded unit's direct zip (and is already bound) or to a
            // different unit. Matching that declaration structurally can otherwise bind a
            // top-level class from an earlier unit to a hoisted anonymous class in the current
            // one when both happen to be classifier sibling zero.
            let candidates = by_structure
                .get(&(owner, anchor.kind, anchor.sibling))
                .map(Vec::as_slice)
                .unwrap_or_default();
            let mut matches = candidates
                .iter()
                .copied()
                .filter(|stable| !bound.contains(stable));
            let Some(stable) = matches.next() else {
                continue;
            };
            if matches.next().is_some() {
                continue;
            }
            parser_to_stable[raw] = Some(stable);
            bound.insert(stable);
            changed = true;
        }
        if !changed {
            break;
        }
    }
}

fn active_binding(
    file: &File,
    kind: DeclarationKind,
    flags: DeclarationFlags,
    sibling: u32,
    owner: Option<ActiveDeclarationRef>,
) -> Option<ActiveDeclarationRef> {
    if flags.has(DeclarationFlags::COMPILER_GENERATED) {
        return Some(ActiveDeclarationRef::Generated);
    }
    if kind == DeclarationKind::Classifier {
        if flags.has(DeclarationFlags::COMPANION) {
            let ActiveDeclarationRef::Classifier(owner) = owner? else {
                return None;
            };
            return Some(ActiveDeclarationRef::Classifier(
                class_decl(file, owner)?.companion?,
            ));
        }
        let declaration = *file.decls.get(sibling as usize)?;
        return matches!(file.decl(declaration), Decl::Class(_))
            .then_some(ActiveDeclarationRef::Classifier(declaration));
    }
    match (kind, owner) {
        (DeclarationKind::Function, None) => {
            let declaration = *file.decls.get(sibling as usize)?;
            matches!(file.decl(declaration), Decl::Fun(_))
                .then_some(ActiveDeclarationRef::Function(declaration))
        }
        (DeclarationKind::Property, None) => {
            let declaration = *file.decls.get(sibling as usize)?;
            matches!(file.decl(declaration), Decl::Property(_)).then_some(
                ActiveDeclarationRef::Property(ActivePropertyRef::TopLevel(declaration)),
            )
        }
        (DeclarationKind::Constructor, Some(ActiveDeclarationRef::Classifier(class))) => {
            if sibling == 0 {
                Some(ActiveDeclarationRef::PrimaryConstructor { class })
            } else {
                Some(ActiveDeclarationRef::SecondaryConstructor {
                    class,
                    index: sibling - 1,
                })
            }
        }
        (DeclarationKind::Function, Some(ActiveDeclarationRef::Classifier(class))) => {
            Some(ActiveDeclarationRef::ClassMethod {
                class,
                index: sibling,
            })
        }
        (DeclarationKind::Property, Some(ActiveDeclarationRef::Classifier(class))) => Some(
            ActiveDeclarationRef::Property(if flags.has(DeclarationFlags::PROPERTY_PARAMETER) {
                ActivePropertyRef::ConstructorParameter {
                    class,
                    index: sibling,
                }
            } else {
                ActivePropertyRef::ClassBody {
                    class,
                    index: sibling,
                }
            }),
        ),
        (DeclarationKind::Initializer, Some(ActiveDeclarationRef::Classifier(class))) => {
            Some(ActiveDeclarationRef::ClassInitializer {
                class,
                index: sibling,
            })
        }
        (DeclarationKind::EnumEntry, Some(ActiveDeclarationRef::Classifier(class))) => {
            Some(ActiveDeclarationRef::EnumEntry {
                class,
                index: sibling,
            })
        }
        (
            DeclarationKind::Function,
            Some(ActiveDeclarationRef::EnumEntry {
                class,
                index: entry,
            }),
        ) => Some(ActiveDeclarationRef::EnumEntryMethod {
            class,
            entry,
            index: sibling,
        }),
        (
            DeclarationKind::Property,
            Some(ActiveDeclarationRef::EnumEntry {
                class,
                index: entry,
            }),
        ) => Some(ActiveDeclarationRef::Property(
            ActivePropertyRef::EnumEntry {
                class,
                entry,
                index: sibling,
            },
        )),
        (
            DeclarationKind::Initializer,
            Some(ActiveDeclarationRef::EnumEntry {
                class,
                index: entry,
            }),
        ) => Some(ActiveDeclarationRef::EnumEntryInitializer {
            class,
            entry,
            index: sibling,
        }),
        (DeclarationKind::Accessor, Some(ActiveDeclarationRef::Property(property))) => {
            Some(ActiveDeclarationRef::Accessor {
                property,
                setter: sibling == 1,
            })
        }
        (DeclarationKind::TypeAlias, _) => Some(ActiveDeclarationRef::TypeAlias),
        _ => None,
    }
}

fn class_decl(file: &File, declaration: DeclId) -> Option<&ClassDecl> {
    match file.decl(declaration) {
        Decl::Class(class) => Some(class),
        Decl::Fun(_) | Decl::Property(_) => None,
    }
}

fn property_ref(file: &File, property: ActivePropertyRef) -> Option<&PropDecl> {
    match property {
        ActivePropertyRef::TopLevel(declaration) => match file.decl(declaration) {
            Decl::Property(property) => Some(property),
            Decl::Class(_) | Decl::Fun(_) => None,
        },
        ActivePropertyRef::ClassBody { class, index } => {
            class_decl(file, class)?.body_props.get(index as usize)
        }
        ActivePropertyRef::EnumEntry {
            class,
            entry,
            index,
        } => class_decl(file, class)?
            .enum_entries
            .get(entry as usize)?
            .props
            .get(index as usize),
        ActivePropertyRef::ConstructorParameter { .. } => None,
    }
}

fn fun_body_root(body: &FunBody) -> Option<crate::ast::ExprId> {
    match body {
        FunBody::Expr(root) | FunBody::Block(root) => Some(*root),
        FunBody::None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir::{DeclarationAnchor, DefaultArgumentProvider, DefaultArgumentRelation};

    #[test]
    fn inherited_defaults_borrow_syntax_without_rebinding_the_provider() {
        let source = SourceFileId::from_raw(0);
        let mut declarations = DeclarationIds::default();
        let mut callable = |sibling| {
            declarations.intern(DeclarationAnchor {
                source,
                range: Span::new(sibling, sibling + 1),
                owner: None,
                kind: DeclarationKind::Function,
                sibling,
            })
        };
        let provider = callable(0);
        let target = callable(1);
        let mut index = ResolvedModuleIndex::default();
        index.publish_declarations(declarations);

        let declaration = ActiveDeclarationRef::Function(DeclId(0));
        let mut active = ActiveSourceDeclarations {
            declarations: [(provider, declaration)].into_iter().collect(),
            parser_declarations: vec![Some(provider)],
            by_binding: [(declaration, vec![provider])].into_iter().collect(),
        };
        active
            .bind_default_providers(
                &index,
                &[DefaultArgumentProvider {
                    target,
                    provider,
                    relation: DefaultArgumentRelation::InheritedOverride,
                    parameters: Box::new([true]),
                }],
            )
            .expect("the override borrows its inherited default expression");
        assert!(active.same_parser_declaration(provider, target));
        assert_eq!(active.canonical_bound(declaration, &index), Some(provider));
    }
}
