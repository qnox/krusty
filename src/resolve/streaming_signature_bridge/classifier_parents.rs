//! Direct classifier parents published from compact Pass-1 syntax, with the superclass kept in its
//! written slot among the interfaces.

use crate::fir::DeclarationFlags;
use crate::fx_hash::{HashMap, HashSet};

use super::{semantic_type_with_classifier_captures, ProductionSignatureSemantics};
use crate::resolve::ClassSig;
use crate::types::{Ty, TypeName};

pub(super) type ResolvedGraphParents = HashMap<crate::fir::DeclarationId, (Option<Ty>, Vec<Ty>)>;
pub(super) type ParentInventory = HashMap<crate::fir::DeclarationId, ParentFacts>;

pub(super) fn resolve_graph_parents(
    graph: &crate::fir::SignatureGraph,
    semantics: &ProductionSignatureSemantics<'_>,
    failed: &mut Vec<crate::fir::DeclarationId>,
) -> ResolvedGraphParents {
    let mut resolved_classifier_parents = HashMap::default();
    for (declaration, parents) in graph.explicit_classifier_parents() {
        let superclass = match parents.superclass {
            Some(expression) => {
                let Some(parent) = semantics.resolve_compact_graph_type(graph, expression) else {
                    failed.push(declaration);
                    continue;
                };
                Some(parent)
            }
            None => None,
        };
        let resolved_supertypes = graph
            .operands(parents.supertypes)
            .iter()
            .map(|expression| semantics.resolve_compact_graph_type(graph, *expression))
            .collect::<Option<Vec<_>>>();
        let Some(resolved_supertypes) = resolved_supertypes else {
            failed.push(declaration);
            continue;
        };
        resolved_classifier_parents.insert(declaration, (superclass, resolved_supertypes));
    }
    resolved_classifier_parents
}

/// Canonical declaration templates. Written edges remain distinct from implicit language parents:
/// anonymous exposure counts written parents, while header publication needs the full hierarchy.
pub(super) struct CanonicalParents {
    pub(super) superclass: Option<crate::fir::DeclaredSuperclass>,
    /// Ordinal of a written superclass without a constructor call, among the source operands.
    pub(super) listed_superclass: Option<usize>,
    pub(super) interfaces: Vec<Ty>,
    pub(super) source_supertypes: Vec<Ty>,
    pub(super) declared: Vec<Ty>,
}

pub(super) struct ParentFacts {
    pub(super) parents: Option<CanonicalParents>,
    diagnostics: Vec<super::ProductionSignatureDiagnostic>,
}

impl ParentFacts {
    /// Normalization happens before inferred signatures. Preserve its diagnostic effects at the
    /// original classifier-publication boundary, without resolving the source edges a second time.
    pub(super) fn publish_diagnostics(&self, semantics: &ProductionSignatureSemantics<'_>) {
        semantics
            .diagnostics
            .borrow_mut()
            .extend(self.diagnostics.iter().cloned());
    }
}

pub(super) fn inventory(
    semantics: &ProductionSignatureSemantics<'_>,
    resolved: &ResolvedGraphParents,
    compact_cycle_edges: &HashSet<(crate::fir::DeclarationId, TypeName)>,
) -> ParentInventory {
    let mut inventory = ParentInventory::default();
    for stub in super::deferred_local_headers::classifiers(semantics.headers) {
        let Some(classifier) = semantics.classifier_signature(stub.id) else {
            continue;
        };
        if semantics.headers.syntax.declaration(stub.id).is_none() {
            continue;
        }
        let start = semantics.diagnostics.borrow().len();
        let parents = compact_classifier_parents(
            semantics.headers,
            semantics,
            stub.id,
            stub.source,
            classifier,
            resolved.get(&stub.id),
            compact_cycle_edges,
        );
        let diagnostics = semantics.diagnostics.borrow()[start..].to_vec();
        inventory.insert(
            stub.id,
            ParentFacts {
                parents,
                diagnostics,
            },
        );
    }
    inventory
}

/// Publish classifier inheritance from compact Pass-1 syntax. Every source-written edge is resolved
/// from its compact semantic type. The transitional collector contributes only language-defined
/// implicit parents, never a fallback spelling or type argument for a source edge.
pub(super) fn compact_classifier_parents(
    headers: &crate::fir::StreamedHeaderModule,
    semantics: &ProductionSignatureSemantics<'_>,
    declaration: crate::fir::DeclarationId,
    source: crate::fir::SourceFileId,
    classifier: &ClassSig,
    resolved_local: Option<&(Option<Ty>, Vec<Ty>)>,
    compact_cycle_edges: &HashSet<(crate::fir::DeclarationId, TypeName)>,
) -> Option<CanonicalParents> {
    let header = headers.syntax.declaration(declaration)?;
    let crate::fir::HeaderDeclarationKind::Classifier {
        supertypes,
        base,
        base_callee,
        ..
    } = header.kind
    else {
        return None;
    };
    let scope = crate::fir::SignatureScope {
        owner: declaration,
        source,
    };
    let flags = headers.stub(declaration)?.flags;
    let error_edge = (!flags.has(DeclarationFlags::LOCAL_CLASS)).then_some(Ty::Error);
    let explicit_base = resolved_local
        .and_then(|(base, _)| *base)
        .or_else(|| base.and_then(|syntax| semantics.resolve_compact_header_type(scope, syntax)))
        .or(base.and(error_edge));
    (base.is_none() || explicit_base.is_some()).then_some(())?;
    if let (Some(callee), Some(superclass)) = (
        base_callee,
        explicit_base.and_then(|base| base.non_null().kotlin_class_internal()),
    ) {
        semantics.check_superclass_call_access(scope, callee, superclass);
    }
    let source_syntax = headers.syntax.type_operands(supertypes);
    if resolved_local.is_some_and(|(_, parents)| parents.len() != source_syntax.len()) {
        crate::trace_compiler!(
            "signature",
            "classifier parent resolution declaration={declaration:?} compact/source supertype count mismatch compact={} source={}",
            resolved_local.map_or(0, |(_, parents)| parents.len()),
            source_syntax.len(),
        );
        return None;
    }
    let resolved_source_supertypes = source_syntax
        .iter()
        .enumerate()
        .map(|(ordinal, syntax)| {
            resolved_local
                .and_then(|(_, parents)| parents.get(ordinal).copied())
                .or_else(|| semantics.resolve_compact_header_type(scope, *syntax))
                .or(error_edge)
        })
        .collect::<Option<Vec<_>>>()?;

    let parent_is_interface = |parent: Ty| {
        if parent.non_null().is_fun() {
            return Some(true);
        }
        let owner = parent.non_null().kotlin_class_internal()?;
        semantics
            .table
            .classifier_interface_in_source(owner, source)
    };
    let source_superclass = if explicit_base.is_some() {
        None
    } else {
        resolved_source_supertypes
            .iter()
            .position(|parent| parent_is_interface(*parent) == Some(false))
    };
    if resolved_source_supertypes
        .iter()
        .enumerate()
        .any(|(ordinal, parent)| {
            *parent != Ty::Error && parent_is_interface(*parent).is_none()
                || parent_is_interface(*parent) == Some(false) && Some(ordinal) != source_superclass
        })
    {
        crate::trace_compiler!(
            "signature",
            "classifier parent resolution declaration={declaration:?} has invalid source parents={resolved_source_supertypes:?} classifications={:?} selected_superclass={source_superclass:?}",
            resolved_source_supertypes
                .iter()
                .map(|parent| parent_is_interface(*parent))
                .collect::<Vec<_>>(),
        );
        return None;
    }

    // Signature collection has already validated the complete module hierarchy and removed only
    // edges that participate in a source cycle. Compact type resolution above recovers the applied
    // source shapes, but must not resurrect one of those rejected nominal edges merely because its
    // syntax still exists in the header inventory.
    // A class extending an alias-actualized `expect` class declares the `expect` class; the
    // collected hierarchy already names the classifier its `actual typealias` names.
    let actualized_expect = |owner: TypeName| {
        let table = semantics.table;
        table
            .source_fragments
            .is_aliased_expect(owner)
            .then(|| table.source_alias_fqns.get(&owner).copied())
            .flatten()
    };
    let retained_parent = |parent: Ty| {
        if parent.non_null().is_fun() {
            return true;
        }
        parent
            .non_null()
            .kotlin_class_internal()
            .is_some_and(|owner| {
                if resolved_local.is_some() {
                    // A body-local alias is visible only while its bounded Pass-1 unit is live. The
                    // compact graph has already expanded and resolved that edge; the transitional
                    // collector can retain only the unresolvable alias spelling and therefore cannot
                    // validate its identity. Reject semantic cycle edges using the completed compact
                    // graph, otherwise make its resolved parent authoritative.
                    return !compact_cycle_edges.contains(&(declaration, owner));
                }
                {
                    classifier.super_internal == Some(owner)
                        || classifier.super_internal.is_some()
                            && actualized_expect(owner) == classifier.super_internal
                        || classifier
                            .interfaces
                            .iter_ids()
                            .any(|parent| parent == owner)
                }
            })
    };
    let (written_superclass, mut interfaces) = crate::fir::written_classifier_parents(
        &headers.syntax,
        source_syntax,
        &resolved_source_supertypes,
        base,
        explicit_base,
        source_superclass,
        retained_parent,
    )?;
    let written = source_syntax
        .iter()
        .copied()
        .zip(resolved_source_supertypes.iter().copied())
        .chain(base.zip(explicit_base))
        .filter(|&(_, parent)| retained_parent(parent));
    check_function_supertype_kinds(semantics, scope, written);
    let superclass = written_superclass.or_else(|| {
        let owner = classifier.super_internal?;
        let implicit = semantic_type_with_classifier_captures(
            semantics.table,
            Ty::obj_args_name(owner, &classifier.super_type_args),
        );
        (!implicit.mentions_error()).then(|| crate::fir::DeclaredSuperclass::after(implicit, 0))
    });
    let mut declared = interfaces.clone();
    if let Some(parent) = written_superclass {
        declared.insert(parent.interfaces_before as usize, parent.ty);
    }
    // Add validated implicit language parents from ClassSig. Source interfaces already carry their
    // compact applied arguments above; compare by resolved identity rather than relying on an
    // ordinal, because cycle removal can shrink the validated source-interface list.
    for (ordinal, owner) in classifier.interfaces.iter_ids().enumerate() {
        if interfaces
            .iter()
            .any(|parent| parent.non_null().kotlin_class_internal() == Some(owner))
        {
            continue;
        }
        let implicit = semantic_type_with_classifier_captures(
            semantics.table,
            Ty::obj_args_name(
                owner,
                classifier
                    .interface_type_args
                    .get(ordinal)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
            ),
        );
        if implicit.mentions_error() {
            crate::trace_compiler!(
                "signature",
                "classifier parent resolution declaration={declaration:?} implicit interface {owner} is unpublishable as {implicit:?}",
            );
            return None;
        }
        interfaces.push(implicit);
    }
    Some(CanonicalParents {
        superclass,
        listed_superclass: source_superclass.filter(|_| written_superclass.is_some()),
        interfaces,
        source_supertypes: resolved_source_supertypes,
        declared,
    })
}

/// A classifier must inherit only one suspension kind, even when it acquires a function type
/// through a nominal superclass, an interface, or an expanded type alias.
fn check_function_supertype_kinds(
    semantics: &ProductionSignatureSemantics<'_>,
    scope: crate::fir::SignatureScope,
    parents: impl Iterator<Item = (crate::fir::HeaderTypeId, Ty)>,
) {
    use crate::libraries::function_classifiers::{classifier, supertype_classifier};
    use crate::module_symbols::ModuleSymbols;
    use crate::symbol_source::{CompositeSource, SymbolSource};

    let table = semantics.table;
    let module = ModuleSymbols::for_file(table, scope.source.raw());
    let libraries = table
        .source_fragments
        .libraries(scope.source.raw(), table.libraries.as_ref());
    let source = CompositeSource::new(vec![
        &module as &dyn SymbolSource,
        libraries as &dyn SymbolSource,
    ]);
    let mut kinds = [false; 2];
    let mut span: Option<crate::diag::Span> = None;
    for (syntax, parent) in parents {
        let mut contributes = false;
        for (identity, _, _) in crate::symbol_resolver::applied_hierarchy(
            &source,
            supertype_classifier(parent.non_null()),
        ) {
            if let Some(function) = classifier(identity) {
                kinds[usize::from(function.is_suspend())] = true;
                contributes = true;
            }
        }
        if contributes {
            if let Some(parent) = semantics
                .headers
                .syntax
                .written_type_span(scope.source, syntax)
            {
                span = Some(span.map_or(parent, |earlier| {
                    crate::diag::Span::new(earlier.lo.min(parent.lo), earlier.hi.max(parent.hi))
                }));
            }
        }
    }
    if let Some(span) = span.filter(|_| kinds == [true, true]) {
        semantics.diagnostics.borrow_mut().push(
            super::ProductionSignatureDiagnostic::required_named(
                scope.owner,
                scope.source.raw(),
                span,
                crate::diag::names::MIXING_SUSPEND_AND_NON_SUSPEND_SUPERTYPES,
                "Mixing suspend and non-suspend supertypes is not allowed.",
            ),
        );
    }
}
