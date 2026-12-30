//! Header mode (`-Xheader-mode`) leaves non-inline declaration bodies, typed expression
//! initializers, and default arguments out so nothing in them is checked or lowered.

use crate::ast::{
    ClassDecl, ClassInit, Decl, Expr, ExprId, File, FunBody, FunDecl, PropDecl, Stmt,
};
use crate::features::{LangFeatures, HEADER_MODE};

#[derive(Default)]
struct StrippedBodies {
    empty_blocks: Vec<ExprId>,
    throw_blocks: Vec<ExprId>,
    throw_exprs: Vec<ExprId>,
}

/// Strip block bodies, typed expression bodies/initializers, and non-inline default arguments
/// when `-Xheader-mode` is enabled on `features`.
pub(crate) fn leave_bodies_out(file: &mut File, features: &LangFeatures) {
    if !features.has(HEADER_MODE) {
        return;
    }
    let mut collected = StrippedBodies::default();
    for declaration in &file.decl_arena {
        match declaration {
            Decl::Fun(function) => collect_function(function, &mut collected),
            Decl::Property(property) => collect_property(property, &mut collected),
            Decl::Class(class) => collect_class(class, &mut collected),
        }
    }
    for block in collected.empty_blocks {
        file.expr_arena[block.0 as usize] = Expr::Block {
            stmts: Vec::new(),
            trailing: None,
        };
    }
    for block in collected.throw_blocks {
        let span = file.expr_spans[block.0 as usize];
        let null = file.add_expr(Expr::NullLit, span);
        let thrown = file.add_expr(Expr::Throw { operand: null }, span);
        let stmt = file.add_stmt(Stmt::Expr(thrown), span);
        file.expr_arena[block.0 as usize] = Expr::Block {
            stmts: vec![stmt],
            trailing: None,
        };
    }
    for expr in collected.throw_exprs {
        let span = file.expr_spans[expr.0 as usize];
        let null = file.add_expr(Expr::NullLit, span);
        file.expr_arena[expr.0 as usize] = Expr::Throw { operand: null };
    }
}

fn collect_function(function: &FunDecl, out: &mut StrippedBodies) {
    if function.is_inline() {
        return;
    }
    for param in &function.params {
        if let Some(default) = param.default {
            out.throw_exprs.push(default);
        }
    }
    let has_ret = function.ret.is_some();
    match &function.body {
        FunBody::Block(block) if has_ret => out.throw_blocks.push(*block),
        FunBody::Block(block) => out.empty_blocks.push(*block),
        FunBody::Expr(expr) if has_ret => out.throw_exprs.push(*expr),
        FunBody::Expr(_) | FunBody::None => {}
    }
}

fn collect_property(property: &PropDecl, out: &mut StrippedBodies) {
    let has_declared_ty = property.declared_ty().is_some();
    for param in &property.context_params {
        if let Some(default) = param.default {
            out.throw_exprs.push(default);
        }
    }
    if has_declared_ty && !property.is_const {
        if let Some(init) = property.init {
            out.throw_exprs.push(init);
        }
    }
    if !property.getter_inline {
        match &property.getter {
            Some(FunBody::Block(block)) => out.throw_blocks.push(*block),
            Some(FunBody::Expr(expr)) if has_declared_ty => out.throw_exprs.push(*expr),
            Some(FunBody::Expr(_) | FunBody::None) | None => {}
        }
    }
    if let Some(setter) = &property.setter {
        if !setter.is_inline {
            match &setter.body {
                Some(FunBody::Block(block)) => out.empty_blocks.push(*block),
                Some(FunBody::Expr(expr)) => out.throw_exprs.push(*expr),
                Some(FunBody::None) | None => {}
            }
        }
    }
}

fn collect_class(class: &ClassDecl, out: &mut StrippedBodies) {
    for prop in &class.props {
        if let Some(default) = prop.default {
            out.throw_exprs.push(default);
        }
    }
    for ctor in &class.secondary_ctors {
        for param in &ctor.params {
            if let Some(default) = param.default {
                out.throw_exprs.push(default);
            }
        }
        if let Some(body) = ctor.body {
            out.empty_blocks.push(body);
        }
    }
    for method in &class.methods {
        collect_function(method, out);
    }
    for property in &class.body_props {
        collect_property(property, out);
    }
    for init in &class.init_order {
        if let ClassInit::Block(block) = init {
            out.empty_blocks.push(*block);
        }
    }
    for entry in &class.enum_entries {
        for method in &entry.methods {
            collect_function(method, out);
        }
        for property in &entry.props {
            collect_property(property, out);
        }
        for init in &entry.init_order {
            if let ClassInit::Block(block) = init {
                out.empty_blocks.push(*block);
            }
        }
    }
}
