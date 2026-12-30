//! Header mode (`-Xheader-mode`) leaves block bodies out: nothing a body reports exists and nothing
//! in it is lowered.

use crate::ast::{Decl, Expr, ExprId, File, FunBody, PropDecl};

/// Empty every block body of `file`: function bodies, accessor bodies and `init` blocks. A local
/// declaration lives inside such a body, so it goes with it. An expression body stays, since the
/// declaration's type may be inferred from it.
pub(crate) fn leave_bodies_out(file: &mut File) {
    let mut blocks = Vec::new();
    for (index, declaration) in file.decl_arena.iter().enumerate() {
        if file.is_local_declaration(crate::ast::DeclId(index as u32)) {
            continue;
        }
        match declaration {
            Decl::Fun(function) => push_block(&mut blocks, &function.body),
            Decl::Property(property) => {
                push_property_blocks(&mut blocks, property);
            }
            Decl::Class(class) => {
                for method in &class.methods {
                    push_block(&mut blocks, &method.body);
                }
                for property in &class.body_props {
                    push_property_blocks(&mut blocks, property);
                }
                for init in &class.init_order {
                    if let crate::ast::ClassInit::Block(block) = init {
                        blocks.push(*block);
                    }
                }
            }
        }
    }
    for block in blocks {
        file.expr_arena[block.0 as usize] = Expr::Block {
            stmts: Vec::new(),
            trailing: None,
        };
    }
    let local = file.local_declarations.clone();
    file.decls
        .retain(|declaration| !local.contains(declaration));
}

fn push_block(blocks: &mut Vec<ExprId>, body: &FunBody) {
    if let FunBody::Block(block) = body {
        blocks.push(*block);
    }
}

fn push_property_blocks(blocks: &mut Vec<ExprId>, property: &PropDecl) {
    for body in property.getter.iter().chain(
        property
            .setter
            .iter()
            .filter_map(|setter| setter.body.as_ref()),
    ) {
        push_block(blocks, body);
    }
}
