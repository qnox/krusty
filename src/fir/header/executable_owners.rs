//! Which executable declaration owns a parser-hoisted local or anonymous classifier.
//!
//! A classifier written inside a body belongs to the executable that introduces it: a property
//! initializer or accessor, a function, or a class initializer block. The owner is the same stable
//! anchor that declaration's own stub interns, so both sides name one declaration.

use super::*;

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
                let has_body_prop = class
                    .body_props
                    .iter()
                    .any(|property| property_contains_anonymous(file, property, local));
                let has_entry_prop = class.enum_entries.iter().any(|entry| {
                    entry
                        .props
                        .iter()
                        .any(|property| property_contains_anonymous(file, property, local))
                });
                if !has_body_prop && !has_entry_prop {
                    continue;
                }
                let class_id = classifier_ids
                    .get(&candidate)
                    .copied()
                    .or_else(|| classifier_identity(file, source, ids, candidate));
                let Some(class_id) = class_id else {
                    continue;
                };
                for (property_sibling, property) in class.body_props.iter().enumerate() {
                    if let Some(candidate) = anonymous_property_owner(
                        file,
                        source,
                        ids,
                        property,
                        Some(class_id),
                        u32::try_from(property_sibling).expect("too many class properties"),
                        local,
                    ) {
                        property_candidates.push(candidate);
                    }
                }
                for (entry_index, entry) in class.enum_entries.iter().enumerate() {
                    if !entry
                        .props
                        .iter()
                        .any(|property| property_contains_anonymous(file, property, local))
                    {
                        continue;
                    }
                    let entry_id =
                        enum_entry_anchor(source, ids, class_id, entry_index, entry.span);
                    for (property_sibling, property) in entry.props.iter().enumerate() {
                        if let Some(candidate) = anonymous_property_owner(
                            file,
                            source,
                            ids,
                            property,
                            Some(entry_id),
                            u32::try_from(property_sibling)
                                .expect("too many enum-entry properties"),
                            local,
                        ) {
                            property_candidates.push(candidate);
                        }
                    }
                }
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

    let contains = |outer: Span| outer.lo <= local.lo && local.hi <= outer.hi;
    let mut function_candidates = Vec::new();
    for (sibling, candidate) in file.decls.iter().copied().enumerate() {
        match file.decl(candidate) {
            Decl::Fun(function) if contains(function.span) => {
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
                let containing_methods = containing_class_methods(&class.methods, contains);
                // An `init` block is an executable of its own: the stub inventory interns it with
                // the block's range and its position in the class's initialization order.
                let containing_initializers =
                    containing_class_initializers(file, &class.init_order, contains);
                let containing_secondary_ctors = class
                    .secondary_ctors
                    .iter()
                    .enumerate()
                    .filter(|(_, constructor)| contains(constructor.span))
                    .collect::<Vec<_>>();
                let header_expr_ranges = class
                    .props
                    .iter()
                    .filter_map(|prop| prop.default.and_then(|expr| file.expr_span(expr)))
                    .chain(
                        class
                            .base_args
                            .iter()
                            .filter_map(|arg| file.expr_span(*arg)),
                    )
                    .chain(
                        class
                            .interface_delegations
                            .iter()
                            .filter_map(|delegation| file.expr_span(delegation.value)),
                    )
                    .filter(|range| contains(*range))
                    .collect::<Vec<_>>();
                let has_entry_executable = class.enum_entries.iter().any(|entry| {
                    entry.methods.iter().any(|function| contains(function.span))
                        || entry.init_order.iter().any(|step| match step {
                            ClassInit::Block(block) => file.expr_span(*block).is_some_and(contains),
                            ClassInit::PropInit(_) => false,
                        })
                        || entry
                            .args
                            .iter()
                            .any(|arg| file.expr_span(*arg).is_some_and(contains))
                });
                if containing_methods.is_empty()
                    && containing_initializers.is_empty()
                    && containing_secondary_ctors.is_empty()
                    && header_expr_ranges.is_empty()
                    && !has_entry_executable
                {
                    continue;
                }
                let class_id = classifier_ids
                    .get(&candidate)
                    .copied()
                    .or_else(|| classifier_identity(file, source, ids, candidate));
                let Some(class_id) = class_id else {
                    continue;
                };
                push_initializer_and_method_candidates(
                    source,
                    ids,
                    class_id,
                    &containing_initializers,
                    &containing_methods,
                    &mut function_candidates,
                );
                let header_owner =
                    if class.primary_ctor_annotations.is_some() && !class.is_interface() {
                        ids.intern(DeclarationAnchor {
                            source,
                            range: class.span,
                            owner: Some(class_id),
                            kind: DeclarationKind::Constructor,
                            sibling: 0,
                        })
                    } else {
                        class_id
                    };
                for range in header_expr_ranges {
                    function_candidates.push((range.hi - range.lo, header_owner));
                }
                for (ctor_index, constructor) in containing_secondary_ctors {
                    function_candidates.push((
                        constructor.span.hi - constructor.span.lo,
                        ids.intern(DeclarationAnchor {
                            source,
                            range: constructor.span,
                            owner: Some(class_id),
                            kind: DeclarationKind::Constructor,
                            sibling: u32::try_from(ctor_index + 1)
                                .expect("too many secondary constructors"),
                        }),
                    ));
                }
                for (entry_index, entry) in class.enum_entries.iter().enumerate() {
                    let entry_methods = containing_class_methods(&entry.methods, contains);
                    let entry_initializers =
                        containing_class_initializers(file, &entry.init_order, contains);
                    let entry_arg_ranges = entry
                        .args
                        .iter()
                        .filter_map(|arg| file.expr_span(*arg).filter(|range| contains(*range)))
                        .collect::<Vec<_>>();
                    if entry_methods.is_empty()
                        && entry_initializers.is_empty()
                        && entry_arg_ranges.is_empty()
                    {
                        continue;
                    }
                    let entry_id =
                        enum_entry_anchor(source, ids, class_id, entry_index, entry.span);
                    push_initializer_and_method_candidates(
                        source,
                        ids,
                        entry_id,
                        &entry_initializers,
                        &entry_methods,
                        &mut function_candidates,
                    );
                    for range in entry_arg_ranges {
                        function_candidates.push((range.hi - range.lo, entry_id));
                    }
                }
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

fn enum_entry_anchor(
    source: SourceFileId,
    ids: &mut DeclarationIds,
    class_id: DeclarationId,
    entry_index: usize,
    entry_span: Span,
) -> DeclarationId {
    ids.intern(DeclarationAnchor {
        source,
        range: entry_span,
        owner: Some(class_id),
        kind: DeclarationKind::EnumEntry,
        sibling: u32::try_from(entry_index).expect("too many enum entries"),
    })
}

fn containing_class_methods(
    methods: &[crate::ast::FunDecl],
    contains: impl Fn(Span) -> bool,
) -> Vec<(usize, &crate::ast::FunDecl)> {
    methods
        .iter()
        .enumerate()
        .filter(|(_, function)| contains(function.span))
        .collect()
}

fn containing_class_initializers(
    file: &File,
    init_order: &[ClassInit],
    contains: impl Fn(Span) -> bool,
) -> Vec<(usize, Span)> {
    init_order
        .iter()
        .enumerate()
        .filter_map(|(order, step)| match step {
            ClassInit::Block(block) => Some((order, file.expr_span(*block)?)),
            ClassInit::PropInit(_) => None,
        })
        .filter(|(_, range)| contains(*range))
        .collect()
}

fn push_initializer_and_method_candidates(
    source: SourceFileId,
    ids: &mut DeclarationIds,
    owner: DeclarationId,
    initializers: &[(usize, Span)],
    methods: &[(usize, &crate::ast::FunDecl)],
    candidates: &mut Vec<(u32, DeclarationId)>,
) {
    for &(order, range) in initializers {
        candidates.push((
            range.hi - range.lo,
            ids.intern(DeclarationAnchor {
                source,
                range,
                owner: Some(owner),
                kind: DeclarationKind::Initializer,
                sibling: u32::try_from(order).expect("too many initializers"),
            }),
        ));
    }
    for &(method_sibling, function) in methods {
        candidates.push((
            function.span.hi - function.span.lo,
            ids.intern(DeclarationAnchor {
                source,
                range: function.span,
                owner: Some(owner),
                kind: DeclarationKind::Function,
                sibling: u32::try_from(method_sibling).expect("too many methods"),
            }),
        ));
    }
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
