//! Which classifier lexically owns a parser-hoisted nested or local classifier.
//!
//! The parser lifts a nested classifier out of its outer class into a separate `File::decls` entry,
//! so its apparent file-level position would otherwise leak through as module ownership and an
//! inner class would lose the enclosing-instance identity checked FIR needs. This walk restores the
//! semantic owner before any stub is emitted.

use super::*;

pub(super) fn bind_parser_identity(
    identities: &mut ParserDeclarationIdentities,
    parser: DeclId,
    stable: DeclarationId,
) {
    assert!(
        identities.insert(parser, stable).is_none(),
        "one parser declaration binds one stable declaration"
    );
}

/// A companion classifier is emitted recursively with its owning class rather than as a second
/// file-root block. Its stable anchor is nevertheless exact and occupies its parser declaration
/// slot, so later signature publication does not need to rediscover it from names or ranges.
pub(super) fn bind_companion_identities(
    file: &File,
    companions: &crate::fx_hash::HashSet<DeclId>,
    stubs: &[DeclarationStub],
    source_declarations: &mut [Option<DeclarationId>],
    identities: &mut ParserDeclarationIdentities,
) {
    let companion_stubs = stubs
        .iter()
        .filter(|stub| stub.flags.has(DeclarationFlags::COMPANION))
        .map(|stub| ((stub.range.lo, stub.range.hi), stub.id))
        .collect::<crate::fx_hash::HashMap<_, _>>();
    for (index, declaration) in file.decls.iter().copied().enumerate() {
        if !companions.contains(&declaration) {
            continue;
        }
        let Decl::Class(companion) = file.decl(declaration) else {
            panic!("a companion declaration edge must target a class")
        };
        let range = (companion.span.lo, companion.span.hi);
        source_declarations[index] = companion_stubs.get(&range).copied();
        if let Some(stable) = source_declarations[index] {
            bind_parser_identity(identities, declaration, stable);
        }
    }
}

pub(super) fn companion_declarations(file: &File) -> crate::fx_hash::HashSet<DeclId> {
    file.decls
        .iter()
        .filter_map(|declaration| match file.decl(*declaration) {
            Decl::Class(class) => class.companion,
            Decl::Fun(_) | Decl::Property(_) => None,
        })
        .collect()
}

pub(super) fn classifier_identity(
    file: &File,
    source: SourceFileId,
    ids: &mut DeclarationIds,
    declaration: DeclId,
) -> Option<DeclarationId> {
    let Decl::Class(class) = file.decl(declaration) else {
        return None;
    };
    let owner = file
        .decls
        .iter()
        .copied()
        .filter(|candidate| *candidate != declaration && !file.is_local_declaration(*candidate))
        .filter_map(|candidate| match file.decl(candidate) {
            Decl::Class(candidate_class)
                if candidate_class.span.lo < class.span.lo
                    && class.span.hi < candidate_class.span.hi =>
            {
                Some((candidate_class.span.hi - candidate_class.span.lo, candidate))
            }
            Decl::Class(_) | Decl::Fun(_) | Decl::Property(_) => None,
        })
        .min_by_key(|(length, _)| *length)
        .and_then(|(_, owner)| classifier_identity(file, source, ids, owner));
    let companions = companion_declarations(file);
    let sibling = if companions.contains(&declaration) {
        0
    } else {
        u32::try_from(
            file.decls
                .iter()
                .position(|candidate| *candidate == declaration)?,
        )
        .ok()?
    };
    Some(ids.intern(DeclarationAnchor {
        source,
        range: class.span,
        owner,
        kind: DeclarationKind::Classifier,
        sibling,
    }))
}

pub(super) fn nested_classifier_owners(
    file: &File,
    source: SourceFileId,
    ids: &mut DeclarationIds,
) -> crate::fx_hash::HashMap<DeclId, DeclarationId> {
    let mut owners = crate::fx_hash::HashMap::default();
    let nested_local_members: crate::fx_hash::HashSet<DeclId> = file
        .local_class_nested
        .values()
        .flatten()
        .copied()
        .collect();
    let local_declarations: Vec<DeclId> = file
        .local_class_decls
        .values()
        .copied()
        .chain(nested_local_members.iter().copied())
        .collect();
    let local_set: crate::fx_hash::HashSet<DeclId> = local_declarations.iter().copied().collect();
    let companions = companion_declarations(file);
    let non_local_classes: Vec<DeclId> = file
        .decls
        .iter()
        .copied()
        .filter(|declaration| !file.is_local_declaration(*declaration))
        .filter(|declaration| matches!(file.decl(*declaration), Decl::Class(_)))
        .collect();
    let mut all_classes: Vec<DeclId> = file
        .decls
        .iter()
        .copied()
        .filter(|declaration| {
            matches!(file.decl(*declaration), Decl::Class(_))
                && (local_set.contains(declaration) || !file.is_local_declaration(*declaration))
        })
        .collect();
    // Walk outer-to-inner across local, anonymous, and non-local classifiers together so every
    // enclosing classifier already carries its canonical `DeclarationId` when an inner local or
    // anonymous classifier resolves its owning executable member.
    all_classes.sort_unstable_by_key(|declaration| match file.decl(*declaration) {
        Decl::Class(class) => (
            usize::MAX - (class.span.hi - class.span.lo) as usize,
            class.span.lo,
            file.script_class != Some(*declaration),
            local_set.contains(declaration),
        ),
        Decl::Fun(_) | Decl::Property(_) => unreachable!("filtered to classifiers"),
    });
    let mut stable = crate::fx_hash::HashMap::default();
    for declaration in all_classes.iter().copied() {
        let Decl::Class(class) = file.decl(declaration) else {
            unreachable!("filtered to classifiers")
        };
        let sibling = if companions.contains(&declaration) {
            0
        } else {
            file.decls
                .iter()
                .position(|candidate| *candidate == declaration)
                .and_then(|position| u32::try_from(position).ok())
                .expect("a hoisted classifier must be a file declaration")
        };
        let owner = if local_set.contains(&declaration) {
            // An anonymous classifier belongs to the executable declaration that contains its
            // construction, even when another local classifier also contains its source range. Use
            // the already-interned classifier identity so the member-function owner is canonical
            // rather than an anchor-only duplicate.
            let executable_owner = local_executable_owner(file, source, ids, declaration, &stable);
            let classifier_owner = local_declarations
                .iter()
                .copied()
                .filter(|candidate| *candidate != declaration)
                .filter_map(|candidate| match file.decl(candidate) {
                    Decl::Class(candidate_class)
                        if candidate_class.span.lo <= class.span.lo
                            && class.span.hi <= candidate_class.span.hi =>
                    {
                        Some((candidate_class.span.hi - candidate_class.span.lo, candidate))
                    }
                    Decl::Class(_) | Decl::Fun(_) | Decl::Property(_) => None,
                })
                .min_by_key(|(length, _)| *length)
                .and_then(|(_, owner)| stable.get(&owner).copied());
            // A classifier declared as a member of a local classifier is parser-hoisted into
            // `file.decls`, but its semantic owner remains that classifier. Statement-local and
            // anonymous classifiers instead belong to the executable declaration that introduces
            // them, even when their source range is nested inside a classifier declaration.
            if !file.is_anonymous_object_class(declaration)
                && nested_local_members.contains(&declaration)
            {
                classifier_owner.or(executable_owner)
            } else {
                executable_owner.or(classifier_owner)
            }
        } else {
            // An enum-entry body is a real semantic ownership boundary even though the parser does
            // not materialize its anonymous subclass as a `Decl::Class`. Consume the parser's
            // transient structural edge and immediately replace it with stable classifier/entry
            // identities.
            let enum_entry_owner = file
                .enum_entry_nested_classifier_owners
                .get(&declaration)
                .and_then(|entry_range| {
                    non_local_classes.iter().copied().find_map(|candidate| {
                        let parent = stable.get(&candidate).copied()?;
                        let Decl::Class(candidate_class) = file.decl(candidate) else {
                            return None;
                        };
                        let (index, _) = candidate_class
                            .enum_entries
                            .iter()
                            .enumerate()
                            .find(|(_, entry)| entry.span == *entry_range)?;
                        Some(super::executable_owners::intern_enum_entry_anchor(
                            source,
                            ids,
                            parent,
                            &candidate_class.enum_entries,
                            index,
                        ))
                    })
                });
            // A script's class starts where its first member may, so containment alone cannot tell
            // them apart: the parser's record names the script class as its members' owner.
            let classifier_owner = file
                .hoisted_classifier_owner(declaration)
                .filter(|owner| file.script_class == Some(*owner))
                .or_else(|| {
                    non_local_classes
                        .iter()
                        .copied()
                        .filter(|candidate| *candidate != declaration)
                        .filter_map(|candidate| match file.decl(candidate) {
                            Decl::Class(candidate_class)
                                if candidate_class.span.lo < class.span.lo
                                    && class.span.hi < candidate_class.span.hi =>
                            {
                                Some((candidate_class.span.hi - candidate_class.span.lo, candidate))
                            }
                            Decl::Class(_) | Decl::Fun(_) | Decl::Property(_) => None,
                        })
                        .min_by_key(|(length, _)| *length)
                        .map(|(_, owner)| owner)
                })
                .and_then(|owner| stable.get(&owner).copied());
            // An anonymous classifier declared inside an executable belongs to that FUNCTION body,
            // even when source-span containment also places it inside the surrounding source class.
            // The executable edge is what lets Pass 1 identify anonymous declarations owned by an
            // inline body; choosing the wider class would falsely turn them into ordinary members.
            let anonymous_owner = file
                .is_anonymous_object_class(declaration)
                .then(|| local_executable_owner(file, source, ids, declaration, &stable))
                .flatten();
            enum_entry_owner.or(anonymous_owner).or(classifier_owner)
        };
        let id = ids.intern(DeclarationAnchor {
            source,
            range: class.span,
            owner,
            kind: DeclarationKind::Classifier,
            sibling,
        });
        for (entry_index, entry) in class.enum_entries.iter().enumerate() {
            ids.intern(DeclarationAnchor {
                source,
                range: entry.span,
                owner: Some(id),
                kind: DeclarationKind::EnumEntry,
                sibling: u32::try_from(entry_index).expect("too many enum entries"),
            });
        }
        stable.insert(declaration, id);
        if let Some(owner) = owner {
            owners.insert(declaration, owner);
        }
    }
    for declaration in file.anonymous_object_classes.values().copied() {
        if let Some(owner) = local_executable_owner(file, source, ids, declaration, &stable) {
            owners.entry(declaration).or_insert(owner);
        }
    }
    owners
}
