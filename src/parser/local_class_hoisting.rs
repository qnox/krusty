//! Hoisting local classes out of expression/statement bodies into top-level `File::decls`
//! while preserving their lexical dotted owner paths.

use crate::ast::{
    ClassDecl, ClassInit, CtorDelegation, Decl, DeclId, ExprId, File, FunBody, PropDecl, Stmt,
    StmtId,
};

/// Hoist every local class (`class`/`interface`/… declared inside a function body, parsed as
/// `Stmt::LocalClass`) to a top-level `Decl::Class`, so signature collection and lowering treat it
/// like any other class. The `Stmt::LocalClass` stays in the body and is where the CHECKER enters
/// the class (`File::local_class_decls` links the two), so it is checked in the lexical scope it
/// was written in.
///
/// The hoisted declaration is named after the declaration it was written in, as a DOTTED path
/// (`box.Local`, `Outer.m.Local`) — the same spelling a nested class uses, so `class_internal` turns
/// it into `Outer$m$Local` and every lexical-prefix walk already in the compiler finds it without
/// being taught anything new. It is also how kotlinc names a local class. Nothing in the source is
/// rewritten to match: the SOURCE name is what the checker binds in `Ns::Classifier`, so a reference
/// resolves where it was written.
pub(super) fn hoist_local_classes(file: &mut File) {
    let mut owners: Vec<(StmtId, String, Option<String>, Option<DeclId>)> = Vec::new();
    let record =
        |file: &File,
         body: &FunBody,
         owner: String,
         classifier_scope: Option<String>,
         enclosing: Option<DeclId>,
         out: &mut Vec<(StmtId, String, Option<String>, Option<DeclId>)>| {
            let (FunBody::Expr(root) | FunBody::Block(root)) = body else {
                return;
            };
            for stmt in local_class_stmts(file, *root) {
                out.push((stmt, owner.clone(), classifier_scope.clone(), enclosing));
            }
        };
    let record_property =
        |file: &File,
         property: &PropDecl,
         owner: String,
         classifier_scope: Option<String>,
         enclosing: Option<DeclId>,
         out: &mut Vec<(StmtId, String, Option<String>, Option<DeclId>)>| {
            for body in property
                .context_params
                .iter()
                .filter_map(|parameter| parameter.default)
                .map(FunBody::Expr)
                .chain(
                    property
                        .init
                        .map(FunBody::Expr)
                        .into_iter()
                        .chain(property.delegate.map(FunBody::Expr))
                        .chain(property.getter.iter().cloned())
                        .chain(
                            property
                                .setter
                                .iter()
                                .filter_map(|setter| setter.body.clone()),
                        ),
                )
            {
                record(
                    file,
                    &body,
                    owner.clone(),
                    classifier_scope.clone(),
                    enclosing,
                    out,
                );
            }
        };
    for &declaration in &file.decls {
        match file.decl(declaration) {
            Decl::Fun(f) => {
                for default in f.params.iter().filter_map(|parameter| parameter.default) {
                    record(
                        file,
                        &FunBody::Expr(default),
                        f.name.clone(),
                        None,
                        Some(declaration),
                        &mut owners,
                    );
                }
                record(
                    file,
                    &f.body,
                    f.name.clone(),
                    None,
                    Some(declaration),
                    &mut owners,
                );
            }
            Decl::Class(c) => {
                for m in &c.methods {
                    for default in m.params.iter().filter_map(|parameter| parameter.default) {
                        record(
                            file,
                            &FunBody::Expr(default),
                            format!("{}.{}", c.name, m.name),
                            None,
                            Some(declaration),
                            &mut owners,
                        );
                    }
                    record(
                        file,
                        &m.body,
                        format!("{}.{}", c.name, m.name),
                        None,
                        Some(declaration),
                        &mut owners,
                    );
                }
                // A class body's `init` blocks and property initializers run in the constructor;
                // kotlinc names a local class declared there after the CLASS.
                for step in &c.init_order {
                    if let ClassInit::Block(b) = step {
                        record(
                            file,
                            &FunBody::Block(*b),
                            c.name.clone(),
                            None,
                            Some(declaration),
                            &mut owners,
                        );
                    }
                }
                for p in &c.body_props {
                    record_property(
                        file,
                        p,
                        c.name.clone(),
                        None,
                        Some(declaration),
                        &mut owners,
                    );
                }
                // A primary-constructor parameter default is evaluated in the constructor too.
                for default in c.props.iter().filter_map(|p| p.default) {
                    record(
                        file,
                        &FunBody::Expr(default),
                        c.name.clone(),
                        None,
                        Some(declaration),
                        &mut owners,
                    );
                }
                for expression in c.base_args.iter().copied().chain(
                    c.interface_delegations
                        .iter()
                        .map(|delegation| delegation.value),
                ) {
                    record(
                        file,
                        &FunBody::Expr(expression),
                        c.name.clone(),
                        None,
                        Some(declaration),
                        &mut owners,
                    );
                }
                for constructor in &c.secondary_ctors {
                    for expression in constructor
                        .params
                        .iter()
                        .filter_map(|parameter| parameter.default)
                        .chain(match &constructor.delegation {
                            CtorDelegation::This(call) | CtorDelegation::Super(call) => {
                                call.args.iter().copied()
                            }
                            CtorDelegation::None => [].iter().copied(),
                        })
                        .chain(constructor.body)
                    {
                        record(
                            file,
                            &FunBody::Expr(expression),
                            c.name.clone(),
                            None,
                            Some(declaration),
                            &mut owners,
                        );
                    }
                }
                // An entry's arguments are evaluated on its body classifier's lexical scope.
                for entry in &c.enum_entries {
                    let entry_scope = format!("{}.{}", c.name, entry.name);
                    for expression in entry.args.iter().copied() {
                        record(
                            file,
                            &FunBody::Expr(expression),
                            entry_scope.clone(),
                            Some(entry_scope.clone()),
                            Some(declaration),
                            &mut owners,
                        );
                    }
                }
            }
            Decl::Property(p) => {
                record_property(
                    file,
                    p,
                    p.name.clone(),
                    None,
                    Some(declaration),
                    &mut owners,
                );
            }
        }
    }
    let owner_of: crate::fx_hash::HashMap<StmtId, (String, Option<String>, Option<DeclId>)> =
        owners
            .into_iter()
            .map(|(statement, owner, classifier_scope, enclosing)| {
                (statement, (owner, classifier_scope, enclosing))
            })
            .collect();
    let hoisted: Vec<(StmtId, ClassDecl)> = file
        .stmt_arena
        .iter()
        .enumerate()
        .filter_map(|(index, s)| match s {
            Stmt::LocalClass(c) => Some((StmtId(index as u32), c.clone())),
            _ => None,
        })
        .collect();
    // Two local classes of the same name under the same owner (declared in sibling blocks) still
    // need telling apart; the statement index is unique by construction.
    let mut taken: crate::fx_hash::HashSet<String> = crate::fx_hash::HashSet::default();
    for (stmt, mut c) in hoisted {
        let source_name = c.name.clone();
        let mut name = match owner_of.get(&stmt) {
            Some((owner, _, _)) => format!("{owner}.{}", c.name),
            None => format!("loc{}.{}", stmt.0, c.name),
        };
        if !taken.insert(name.clone()) {
            name = format!("{name}{}", stmt.0);
            taken.insert(name.clone());
        }
        // A nested type hoisted out of this local class was named from the local class's SOURCE
        // name (`Local.Inner`); requalifying the outer without it would orphan the nested one.
        let qualifier = name.strip_suffix(&c.name).map(str::to_string);
        let classifier_scope = owner_of
            .get(&stmt)
            .and_then(|(_, classifier_scope, _)| classifier_scope.clone());
        let enclosing = owner_of.get(&stmt).and_then(|(_, _, enclosing)| *enclosing);
        if let (Some(qualifier), Some(nested)) =
            (qualifier, file.local_class_nested.get(&stmt).cloned())
        {
            let source = c.name.clone();
            for did in nested {
                if let Decl::Class(nc) = file.decl_mut(did) {
                    nc.name = format!("{qualifier}{}", nc.name);
                    // An `inner class` names its enclosing class by the same path, and its
                    // synthetic outer-instance field is typed from it.
                    if let Some(outer) = nc.inner_of.as_deref() {
                        if outer == source || outer.starts_with(&format!("{source}.")) {
                            nc.inner_of = Some(format!("{qualifier}{outer}"));
                        }
                    }
                }
                // A classifier nested in a local class is local as well even though the parser
                // stores the nested declaration separately. Pass-1 signature publication must not
                // mistake its members for module declarations merely because they were hoisted
                // before the enclosing local class received its qualified runtime name.
                file.mark_local_declaration(did);
                if let Some(enclosing) = enclosing {
                    file.local_class_enclosing_declarations
                        .insert(did, enclosing);
                }
                if let Some(classifier_scope) = &classifier_scope {
                    file.local_class_lexical_classifier_owners
                        .insert(did, classifier_scope.clone());
                }
            }
        }
        c.name = name;
        let id = file.add_decl(Decl::Class(c));
        file.decls.push(id);
        file.hoisted_classifier_source_names.insert(id, source_name);
        file.mark_local_declaration(id);
        file.local_class_decls.insert(stmt, id);
        if let Some(enclosing) = enclosing {
            file.local_class_enclosing_declarations
                .insert(id, enclosing);
        }
        if let Some(classifier_scope) = classifier_scope {
            file.local_class_lexical_classifier_owners
                .insert(id, classifier_scope);
        }
    }
}

/// The `Stmt::LocalClass` statements reachable from `root`, including those inside the member bodies
/// of a local class declared there (`any_child_stmt` stops at the local class, but its members are
/// written in the same lexical scope).
fn local_class_stmts(file: &File, root: ExprId) -> Vec<StmtId> {
    let mut exprs: Vec<ExprId> = vec![root];
    let mut stmts: Vec<StmtId> = Vec::new();
    let mut out: Vec<StmtId> = Vec::new();
    loop {
        if let Some(e) = exprs.pop() {
            file.any_child_expr(
                e,
                &mut |child| {
                    exprs.push(child);
                    false
                },
                &mut |child| {
                    stmts.push(child);
                    false
                },
            );
        } else if let Some(s) = stmts.pop() {
            file.any_child_stmt(s, &mut |child| {
                exprs.push(child);
                false
            });
            if let Stmt::LocalClass(c) = file.stmt(s) {
                out.push(s);
                for m in &c.methods {
                    if let FunBody::Expr(e) | FunBody::Block(e) = m.body {
                        exprs.push(e);
                    }
                }
            }
        } else {
            break;
        }
    }
    out
}
