//! Which executable declaration owns a parser-hoisted local or anonymous classifier.
//!
//! A classifier written inside a body belongs to the executable that introduces it: a property
//! initializer or accessor, a function, or a class initializer block. The owner is the same stable
//! anchor that declaration's own stub interns, so both sides name one declaration.

use super::nested_classifiers::classifier_identity;
use super::*;
use crate::ast::AstEnumEntry;

fn anonymous_property_owner(
    file: &File,
    source: SourceFileId,
    ids: &mut DeclarationIds,
    property: &PropDecl,
    owner: Option<DeclarationId>,
    sibling: u32,
    anonymous: Span,
) -> Option<(u32, DeclarationId)> {
    let contains = |outer: Span| outer.lo <= anonymous.lo && anonymous.hi <= outer.hi;
    let body_range = |body: &FunBody| match body {
        FunBody::Expr(expression) | FunBody::Block(expression) => file.expr_span(*expression),
        FunBody::None => None,
    };
    if let Some(range) = property
        .getter
        .as_ref()
        .and_then(body_range)
        .filter(|range| contains(*range))
    {
        let property_id = ids.intern(DeclarationAnchor {
            source,
            range: property.span,
            owner,
            kind: DeclarationKind::Property,
            sibling,
        });
        return Some((
            range.hi - range.lo,
            ids.intern(DeclarationAnchor {
                source,
                range,
                owner: Some(property_id),
                kind: DeclarationKind::Accessor,
                sibling: 0,
            }),
        ));
    }
    if let Some(range) = property
        .setter
        .as_ref()
        .and_then(|setter| setter.body.as_ref())
        .and_then(body_range)
        .filter(|range| contains(*range))
    {
        let property_id = ids.intern(DeclarationAnchor {
            source,
            range: property.span,
            owner,
            kind: DeclarationKind::Property,
            sibling,
        });
        return Some((
            range.hi - range.lo,
            ids.intern(DeclarationAnchor {
                source,
                range,
                owner: Some(property_id),
                kind: DeclarationKind::Accessor,
                sibling: 1,
            }),
        ));
    }
    property
        .init
        .into_iter()
        .chain(property.delegate)
        .filter_map(|expression| file.expr_span(expression))
        .filter(|range| contains(*range))
        .min_by_key(|range| range.hi - range.lo)
        .map(|range| {
            let property_id = ids.intern(DeclarationAnchor {
                source,
                range: property.span,
                owner,
                kind: DeclarationKind::Property,
                sibling,
            });
            (range.hi - range.lo, property_id)
        })
}

fn property_contains_anonymous(file: &File, property: &PropDecl, anonymous: Span) -> bool {
    let contains = |outer: Span| outer.lo <= anonymous.lo && anonymous.hi <= outer.hi;
    let body_range = |body: &FunBody| match body {
        FunBody::Expr(expression) | FunBody::Block(expression) => file.expr_span(*expression),
        FunBody::None => None,
    };
    property
        .getter
        .as_ref()
        .and_then(body_range)
        .is_some_and(contains)
        || property
            .setter
            .as_ref()
            .and_then(|setter| setter.body.as_ref())
            .and_then(body_range)
            .is_some_and(contains)
        || property
            .init
            .into_iter()
            .chain(property.delegate)
            .filter_map(|expression| file.expr_span(expression))
            .any(contains)
}

struct OwnerSearchContext<'a> {
    file: &'a File,
    source: SourceFileId,
    classifier_ids: &'a crate::fx_hash::HashMap<DeclId, DeclarationId>,
    local: Span,
}

pub(super) fn intern_enum_entry_anchor(
    source: SourceFileId,
    ids: &mut DeclarationIds,
    class_id: DeclarationId,
    entries: &[AstEnumEntry],
    entry_index: usize,
) -> DeclarationId {
    // Intern every entry in source order so `owned_declarations(class_id)` preserves entry
    // ordinals even when a classifier inside a later entry is anchored before the enum's stubs.
    let mut selected = None;
    for (sibling, entry) in entries.iter().enumerate() {
        let id = ids.intern(DeclarationAnchor {
            source,
            range: entry.span,
            owner: Some(class_id),
            kind: DeclarationKind::EnumEntry,
            sibling: u32::try_from(sibling).expect("too many enum entries"),
        });
        if sibling == entry_index {
            selected = Some(id);
        }
    }
    selected.expect("enum entry index must exist in enclosing class")
}

impl OwnerSearchContext<'_> {
    fn contains(&self, outer: Span) -> bool {
        outer.lo <= self.local.lo && self.local.hi <= outer.hi
    }

    fn resolve_classifier(
        &self,
        ids: &mut DeclarationIds,
        candidate: DeclId,
    ) -> Option<DeclarationId> {
        self.classifier_ids
            .get(&candidate)
            .copied()
            .or_else(|| classifier_identity(self.file, self.source, ids, candidate))
    }

    fn enum_entry_anchor(
        &self,
        ids: &mut DeclarationIds,
        class_id: DeclarationId,
        entries: &[AstEnumEntry],
        entry_index: usize,
    ) -> DeclarationId {
        intern_enum_entry_anchor(self.source, ids, class_id, entries, entry_index)
    }
}

fn collect_class_property_owners(
    ctx: &OwnerSearchContext<'_>,
    ids: &mut DeclarationIds,
    candidate: DeclId,
    class: &ClassDecl,
    out: &mut Vec<(u32, DeclarationId)>,
) {
    let has_body_match = class
        .body_props
        .iter()
        .any(|property| property_contains_anonymous(ctx.file, property, ctx.local));
    let matching_entries = class
        .enum_entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            ctx.file
                .enum_entry_properties(entry)
                .iter()
                .any(|property| property_contains_anonymous(ctx.file, property, ctx.local))
        })
        .collect::<Vec<_>>();
    if !has_body_match && matching_entries.is_empty() {
        return;
    }
    let Some(class_id) = ctx.resolve_classifier(ids, candidate) else {
        return;
    };
    if has_body_match {
        for (property_sibling, property) in class.body_props.iter().enumerate() {
            if let Some(found) = anonymous_property_owner(
                ctx.file,
                ctx.source,
                ids,
                property,
                Some(class_id),
                u32::try_from(property_sibling).expect("too many class properties"),
                ctx.local,
            ) {
                out.push(found);
            }
        }
    }
    for (entry_index, entry) in matching_entries {
        let entry_id = ctx.enum_entry_anchor(ids, class_id, &class.enum_entries, entry_index);
        for (property_sibling, property) in ctx.file.enum_entry_properties(entry).iter().enumerate()
        {
            if let Some(found) = anonymous_property_owner(
                ctx.file,
                ctx.source,
                ids,
                property,
                Some(entry_id),
                u32::try_from(property_sibling).expect("too many enum-entry properties"),
                ctx.local,
            ) {
                out.push(found);
            }
        }
    }
}

fn collect_enum_entry_executable_owners(
    ctx: &OwnerSearchContext<'_>,
    ids: &mut DeclarationIds,
    class_id: DeclarationId,
    entries: &[AstEnumEntry],
    entry_index: usize,
    entry: &AstEnumEntry,
    out: &mut Vec<(u32, DeclarationId)>,
) {
    let methods = ctx
        .file
        .enum_entry_methods(entry)
        .iter()
        .enumerate()
        .filter(|(_, method)| ctx.contains(method.span))
        .collect::<Vec<_>>();
    let initializers = ctx
        .file
        .enum_entry_init_order(entry)
        .iter()
        .enumerate()
        .filter_map(|(order, step)| match step {
            ClassInit::Block(block) => Some((order, ctx.file.expr_span(*block)?)),
            ClassInit::PropInit(_) => None,
        })
        .filter(|(_, range)| ctx.contains(*range))
        .collect::<Vec<_>>();
    let args = entry
        .args
        .iter()
        .filter_map(|arg| ctx.file.expr_span(*arg))
        .filter(|range| ctx.contains(*range))
        .collect::<Vec<_>>();
    if methods.is_empty() && initializers.is_empty() && args.is_empty() {
        return;
    }
    for range in args {
        out.push((range.hi - range.lo, class_id));
    }
    if methods.is_empty() && initializers.is_empty() {
        return;
    }
    let entry_id = ctx.enum_entry_anchor(ids, class_id, entries, entry_index);
    for (order, range) in initializers {
        out.push((
            range.hi - range.lo,
            ids.intern(DeclarationAnchor {
                source: ctx.source,
                range,
                owner: Some(entry_id),
                kind: DeclarationKind::Initializer,
                sibling: u32::try_from(order).expect("too many enum-entry initializers"),
            }),
        ));
    }
    for (method_sibling, method) in methods {
        out.push((
            method.span.hi - method.span.lo,
            ids.intern(DeclarationAnchor {
                source: ctx.source,
                range: method.span,
                owner: Some(entry_id),
                kind: DeclarationKind::Function,
                sibling: u32::try_from(method_sibling).expect("too many enum-entry methods"),
            }),
        ));
    }
}

fn collect_class_executable_owners(
    ctx: &OwnerSearchContext<'_>,
    ids: &mut DeclarationIds,
    candidate: DeclId,
    class: &ClassDecl,
    out: &mut Vec<(u32, DeclarationId)>,
) {
    let containing_methods = class
        .methods
        .iter()
        .enumerate()
        .filter(|(_, function)| ctx.contains(function.span))
        .collect::<Vec<_>>();
    // An `init` block is an executable of its own: the stub inventory interns it with
    // the block's range and its position in the class's initialization order.
    let containing_initializers = class
        .init_order
        .iter()
        .enumerate()
        .filter_map(|(order, step)| match step {
            ClassInit::Block(block) => Some((order, ctx.file.expr_span(*block)?)),
            ClassInit::PropInit(_) => None,
        })
        .filter(|(_, range)| ctx.contains(*range))
        .collect::<Vec<_>>();
    let containing_secondary_ctors = class
        .secondary_ctors
        .iter()
        .enumerate()
        .filter(|(_, constructor)| ctx.contains(constructor.span))
        .collect::<Vec<_>>();
    let header_expr_ranges = class
        .props
        .iter()
        .filter_map(|property| property.default)
        .chain(class.base_args.iter().copied())
        .chain(class.interface_delegations.iter().map(|d| d.value))
        .filter_map(|expr| ctx.file.expr_span(expr))
        .filter(|range| ctx.contains(*range))
        .collect::<Vec<_>>();
    let has_enum_entry_match = class.enum_entries.iter().any(|entry| {
        ctx.file
            .enum_entry_methods(entry)
            .iter()
            .any(|method| ctx.contains(method.span))
            || ctx
                .file
                .enum_entry_init_order(entry)
                .iter()
                .any(|step| match step {
                    ClassInit::Block(block) => ctx
                        .file
                        .expr_span(*block)
                        .is_some_and(|range| ctx.contains(range)),
                    ClassInit::PropInit(_) => false,
                })
            || entry.args.iter().any(|arg| {
                ctx.file
                    .expr_span(*arg)
                    .is_some_and(|range| ctx.contains(range))
            })
    });
    if containing_methods.is_empty()
        && containing_initializers.is_empty()
        && containing_secondary_ctors.is_empty()
        && header_expr_ranges.is_empty()
        && !has_enum_entry_match
    {
        return;
    }
    let Some(class_id) = ctx.resolve_classifier(ids, candidate) else {
        return;
    };
    for (order, range) in containing_initializers {
        out.push((
            range.hi - range.lo,
            ids.intern(DeclarationAnchor {
                source: ctx.source,
                range,
                owner: Some(class_id),
                kind: DeclarationKind::Initializer,
                sibling: u32::try_from(order).expect("too many class initializers"),
            }),
        ));
    }
    for (method_sibling, function) in containing_methods {
        out.push((
            function.span.hi - function.span.lo,
            ids.intern(DeclarationAnchor {
                source: ctx.source,
                range: function.span,
                owner: Some(class_id),
                kind: DeclarationKind::Function,
                sibling: u32::try_from(method_sibling).expect("too many class methods"),
            }),
        ));
    }
    for (ctor_index, constructor) in containing_secondary_ctors {
        out.push((
            constructor.span.hi - constructor.span.lo,
            ids.intern(DeclarationAnchor {
                source: ctx.source,
                range: constructor.span,
                owner: Some(class_id),
                kind: DeclarationKind::Constructor,
                sibling: u32::try_from(ctor_index + 1).expect("too many secondary constructors"),
            }),
        ));
    }
    let header_owner = if class.primary_ctor_annotations.is_some() && !class.is_interface() {
        ids.intern(DeclarationAnchor {
            source: ctx.source,
            range: class.span,
            owner: Some(class_id),
            kind: DeclarationKind::Constructor,
            sibling: 0,
        })
    } else {
        class_id
    };
    for range in header_expr_ranges {
        out.push((range.hi - range.lo, header_owner));
    }
    if has_enum_entry_match {
        for (entry_index, entry) in class.enum_entries.iter().enumerate() {
            collect_enum_entry_executable_owners(
                ctx,
                ids,
                class_id,
                &class.enum_entries,
                entry_index,
                entry,
                out,
            );
        }
    }
}

pub(super) fn local_executable_owner(
    file: &File,
    source: SourceFileId,
    ids: &mut DeclarationIds,
    declaration: DeclId,
    classifier_ids: &crate::fx_hash::HashMap<DeclId, DeclarationId>,
) -> Option<DeclarationId> {
    let local = match file.decl(declaration) {
        Decl::Class(class) => class.span,
        Decl::Fun(_) | Decl::Property(_) => return None,
    };
    let ctx = OwnerSearchContext {
        file,
        source,
        classifier_ids,
        local,
    };
    let mut property_candidates = Vec::new();
    for (sibling, candidate) in file.decls.iter().copied().enumerate() {
        match file.decl(candidate) {
            Decl::Property(property) => {
                if let Some(candidate) = anonymous_property_owner(
                    file,
                    source,
                    ids,
                    property,
                    None,
                    u32::try_from(sibling).expect("too many file declarations"),
                    local,
                ) {
                    property_candidates.push(candidate);
                }
            }
            Decl::Class(class) => {
                collect_class_property_owners(
                    &ctx,
                    ids,
                    candidate,
                    class,
                    &mut property_candidates,
                );
            }
            Decl::Fun(_) => {}
        }
    }
    if let Some((_, owner)) = property_candidates
        .into_iter()
        .min_by_key(|(length, _)| *length)
    {
        return Some(owner);
    }

    let mut function_candidates = Vec::new();
    for (sibling, candidate) in file.decls.iter().copied().enumerate() {
        match file.decl(candidate) {
            Decl::Fun(function) if ctx.contains(function.span) => {
                function_candidates.push((
                    function.span.hi - function.span.lo,
                    ids.intern(DeclarationAnchor {
                        source,
                        range: function.span,
                        owner: None,
                        kind: DeclarationKind::Function,
                        sibling: u32::try_from(sibling).expect("too many file declarations"),
                    }),
                ));
            }
            Decl::Class(class) => {
                collect_class_executable_owners(
                    &ctx,
                    ids,
                    candidate,
                    class,
                    &mut function_candidates,
                );
            }
            Decl::Fun(_) | Decl::Property(_) => {}
        }
    }
    if let Some((_, owner)) = function_candidates
        .into_iter()
        .min_by_key(|(length, _)| *length)
    {
        return Some(owner);
    }

    enclosing_function_identity(
        file,
        source,
        ids,
        classifier_ids,
        *file
            .anonymous_object_enclosing_functions
            .get(&declaration)?,
    )
}

/// The stable identity of a source function the parser recorded as an exact lexical enclosure.
///
/// The only way from [`crate::ast::AnonymousEnclosingFunction`] to a declaration id: it interns the
/// same anchor `function_stub` does, so both sides name one declaration. Every consumer of that
/// edge goes through here rather than matching on the variants again.
fn enclosing_function_identity(
    file: &File,
    source: SourceFileId,
    ids: &mut DeclarationIds,
    classifier_ids: &crate::fx_hash::HashMap<DeclId, DeclarationId>,
    enclosing: crate::ast::AnonymousEnclosingFunction,
) -> Option<DeclarationId> {
    match enclosing {
        crate::ast::AnonymousEnclosingFunction::TopLevel(function) => {
            let Decl::Fun(function_decl) = file.decl(function) else {
                return None;
            };
            let sibling = u32::try_from(
                file.decls
                    .iter()
                    .position(|candidate| *candidate == function)?,
            )
            .ok()?;
            Some(ids.intern(DeclarationAnchor {
                source,
                range: function_decl.span,
                owner: None,
                kind: DeclarationKind::Function,
                sibling,
            }))
        }
        crate::ast::AnonymousEnclosingFunction::Member { class, method } => {
            let owner = classifier_ids
                .get(&class)
                .copied()
                .or_else(|| classifier_identity(file, source, ids, class))?;
            let Decl::Class(class_decl) = file.decl(class) else {
                return None;
            };
            let function = class_decl.methods.get(method as usize)?;
            Some(ids.intern(DeclarationAnchor {
                source,
                range: function.span,
                owner: Some(owner),
                kind: DeclarationKind::Function,
                sibling: method,
            }))
        }
    }
}
