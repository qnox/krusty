//! S-expression debug-tree rendering for AST declarations, statements, and expressions (used by
//! parser tests).

use super::operators::{binop, unop};
use super::*;

impl File {
    /// Render all top-level declarations as an S-expression tree for parser tests.
    pub fn debug_tree(&self) -> String {
        let mut s = String::new();
        for &d in &self.decls {
            self.write_decl(d, &mut s);
            s.push('\n');
        }
        s
    }

    fn write_decl(&self, id: DeclId, out: &mut String) {
        match self.decl(id) {
            Decl::Property(p) => {
                out.push_str(&format!(
                    "({} {}",
                    if p.is_var { "var" } else { "val" },
                    p.name
                ));
                if let Some(t) = &p.ty {
                    out.push_str(&format!(" :{}", t.name));
                }
                out.push(' ');
                match p.init {
                    Some(i) => self.write_expr(i, out),
                    None => out.push_str("<lateinit>"),
                }
                out.push(')');
            }
            Decl::Class(c) if c.is_interface() => {
                out.push_str(&format!("(interface {}", c.name));
                for m in &c.methods {
                    out.push_str(&format!(" (absfun {})", m.name));
                }
                out.push(')');
            }
            Decl::Class(c) if c.is_enum() => {
                out.push_str(&format!("(enum {}", c.name));
                for e in &c.enum_entries {
                    out.push_str(&format!(" {}", e.name));
                }
                out.push(')');
            }
            Decl::Class(c) => {
                let keyword = match (c.singleton, c.kind) {
                    (true, _) => "object",
                    (_, ClassKind::Annotation) => "annotation",
                    _ => "class",
                };
                out.push_str(&format!("({} {}", keyword, c.name));
                for p in &c.props {
                    out.push_str(&format!(
                        " ({} {} {})",
                        if p.is_var { "var" } else { "val" },
                        p.name,
                        p.ty.name
                    ));
                }
                for m in &c.methods {
                    out.push(' ');
                    let id = DeclId(u32::MAX); // not arena-backed; render inline
                    let _ = id;
                    out.push_str(&format!("(method {}", m.name));
                    for p in &m.params {
                        out.push_str(&format!(" (param {} {})", p.name, p.ty.name));
                    }
                    if let Some(r) = &m.ret {
                        out.push_str(&format!(" :{}", r.name));
                    }
                    out.push(')');
                }
                out.push(')');
            }
            Decl::Fun(f) => {
                out.push_str(&format!("(fun {}", f.name));
                for p in &f.params {
                    out.push_str(&format!(" (param {} {})", p.name, p.ty.name));
                }
                if let Some(r) = &f.ret {
                    out.push_str(&format!(" :{}", r.name));
                }
                out.push(' ');
                match &f.body {
                    FunBody::Expr(e) | FunBody::Block(e) => self.write_expr(*e, out),
                    FunBody::None => out.push_str("<none>"),
                }
                out.push(')');
            }
        }
    }

    fn write_member_name(&self, access: ExprId, out: &mut String) {
        if let Expr::Member { name, .. } = self.expr(access) {
            out.push(' ');
            out.push_str(name);
        }
    }

    fn write_safe_index(
        &self,
        out: &mut String,
        label: &str,
        receiver: ExprId,
        access: ExprId,
        indices: &[ExprId],
    ) {
        out.push_str(label);
        self.write_expr(receiver, out);
        self.write_member_name(access, out);
        for &index in indices {
            out.push(' ');
            self.write_expr(index, out);
        }
        out.push(')');
    }

    fn write_expr(&self, id: ExprId, out: &mut String) {
        match self.expr(id) {
            Expr::IntLit(v) => out.push_str(&v.to_string()),
            Expr::LongLit(v) => out.push_str(&format!("{v}L")),
            Expr::UIntLit(v) => out.push_str(&format!("{v}u")),
            Expr::ULongLit(v) => out.push_str(&format!("{v}uL")),
            Expr::DoubleLit(v) => out.push_str(&format!("{v}d")),
            Expr::FloatLit(v) => out.push_str(&format!("{v}f")),
            Expr::BoolLit(b) => out.push_str(if *b { "true" } else { "false" }),
            Expr::StringLit(s) => out.push_str(&format!("{s:?}")),
            // A code unit that is not a scalar value (a lone surrogate) has no `char` to print.
            Expr::CharLit(c) => match char::from_u32(*c as u32) {
                Some(c) => out.push_str(&format!("'{c}'")),
                None => out.push_str(&format!("'\\u{c:04X}'")),
            },
            Expr::NullLit => out.push_str("null"),
            Expr::AnnotationArrayLiteral(elements) => {
                out.push('[');
                for (index, element) in elements.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    self.write_expr(*element, out);
                }
                out.push(']');
            }
            Expr::UnsupportedAnnotationArgument(kind) => {
                out.push_str(match kind {
                    UnsupportedAnnotationArgument::NestedAnnotation => {
                        "<unsupported nested annotation>"
                    }
                });
            }
            Expr::Name(n) => out.push_str(n),
            Expr::NotNull { operand } => {
                out.push_str("(!! ");
                self.write_expr(*operand, out);
                out.push(')');
            }
            Expr::Elvis { lhs, rhs } => {
                out.push_str("(?: ");
                self.write_expr(*lhs, out);
                out.push(' ');
                self.write_expr(*rhs, out);
                out.push(')');
            }
            Expr::Throw { operand } => {
                out.push_str("(throw ");
                self.write_expr(*operand, out);
                out.push(')');
            }
            Expr::Break { label } => {
                out.push_str("(break");
                if let Some(l) = label {
                    out.push_str(&format!("@{l}"));
                }
                out.push(')');
            }
            Expr::Continue { label } => {
                out.push_str("(continue");
                if let Some(l) = label {
                    out.push_str(&format!("@{l}"));
                }
                out.push(')');
            }
            Expr::Return { value, label } => {
                out.push_str("(return");
                if let Some(l) = label {
                    out.push_str(&format!("@{l}"));
                }
                if let Some(v) = value {
                    out.push(' ');
                    self.write_expr(*v, out);
                }
                out.push(')');
            }
            Expr::Lambda { params, body } => {
                out.push_str(&format!(
                    "(lambda {} ",
                    if params.is_empty() {
                        first_lambda_param_or_it(params)
                    } else {
                        params.join(",")
                    }
                ));
                self.write_expr(*body, out);
                out.push(')');
            }
            Expr::Index { array, indices } => {
                out.push_str(if indices.len() == 1 {
                    "(index "
                } else {
                    "(index-multi "
                });
                self.write_expr(*array, out);
                for &i in indices {
                    out.push(' ');
                    self.write_expr(i, out);
                }
                out.push(')');
            }
            Expr::SafeIndex {
                receiver,
                access,
                indices,
                ..
            } => {
                let receiver = *receiver;
                let access = *access;
                let indices = indices.clone();
                self.write_safe_index(out, "(safe-index ", receiver, access, &indices);
            }
            Expr::SafeIndexIncDec {
                receiver,
                access,
                indices,
                prefix,
                ..
            } => {
                let label = if *prefix {
                    "(safe-index-pre "
                } else {
                    "(safe-index-post "
                };
                let receiver = *receiver;
                let access = *access;
                let indices = indices.clone();
                self.write_safe_index(out, label, receiver, access, &indices);
            }
            Expr::Try {
                body,
                catches,
                finally,
            } => {
                out.push_str("(try ");
                self.write_expr(*body, out);
                for c in catches {
                    out.push_str(&format!(" catch {}:{} ", c.name, c.ty.name));
                    self.write_expr(c.body, out);
                }
                if let Some(f) = finally {
                    out.push_str(" finally ");
                    self.write_expr(*f, out);
                }
                out.push(')');
            }
            Expr::Is {
                operand,
                ty,
                negated,
            } => {
                out.push_str(if *negated { "(!is " } else { "(is " });
                self.write_expr(*operand, out);
                out.push_str(&format!(" {})", ty.name));
            }
            Expr::As {
                operand,
                ty,
                nullable,
            } => {
                out.push_str(if *nullable { "(as? " } else { "(as " });
                self.write_expr(*operand, out);
                out.push_str(&format!(" {})", ty.name));
            }
            Expr::InRange {
                value,
                start,
                end,
                kind,
                negated,
            } => {
                out.push_str(if *negated { "(!in " } else { "(in " });
                self.write_expr(*value, out);
                let op = match kind {
                    RangeKind::Through => "..",
                    RangeKind::OpenEnd => "..<",
                    RangeKind::Until => "until",
                    RangeKind::DownTo => "downTo",
                };
                out.push_str(&format!(" {op} "));
                self.write_expr(*start, out);
                out.push(' ');
                self.write_expr(*end, out);
                out.push(')');
            }
            Expr::RangeTo { lo, hi, kind } => {
                let op = match kind {
                    RangeKind::Through => "..",
                    RangeKind::OpenEnd => "..<",
                    RangeKind::Until => "until",
                    RangeKind::DownTo => "downTo",
                };
                out.push_str(&format!("({op} "));
                self.write_expr(*lo, out);
                out.push(' ');
                self.write_expr(*hi, out);
                out.push(')');
            }
            Expr::IncDec {
                target,
                dec,
                prefix,
            } => {
                out.push_str(if *prefix { "(pre" } else { "(post" });
                out.push_str(if *dec { "-- " } else { "++ " });
                self.write_expr(*target, out);
                out.push(')');
            }
            Expr::SafeCall {
                receiver,
                name,
                args,
            } => {
                out.push_str("(?. ");
                self.write_expr(*receiver, out);
                out.push_str(&format!(" {name}"));
                if let Some(args) = args {
                    for a in args {
                        out.push(' ');
                        self.write_expr(*a, out);
                    }
                }
                out.push(')');
            }
            Expr::Template(parts) => {
                out.push_str("(template");
                for p in parts {
                    match p {
                        TemplatePart::Str(s, ..) => out.push_str(&format!(" {s:?}")),
                        TemplatePart::Expr(e) => {
                            out.push(' ');
                            self.write_expr(*e, out);
                        }
                    }
                }
                out.push(')');
            }
            Expr::Unary { op, operand } => {
                out.push_str(&format!("({} ", unop(*op)));
                self.write_expr(*operand, out);
                out.push(')');
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                out.push_str(&format!("({} ", binop(*op)));
                self.write_expr(*lhs, out);
                out.push(' ');
                self.write_expr(*rhs, out);
                out.push(')');
            }
            Expr::Member { receiver, name } => {
                out.push_str("(. ");
                self.write_expr(*receiver, out);
                out.push_str(&format!(" {name})"));
            }
            Expr::ExtensionAccess { receiver, callable } => {
                out.push_str("(.invoke ");
                self.write_expr(*receiver, out);
                out.push(' ');
                self.write_expr(*callable, out);
                out.push(')');
            }
            Expr::Call { callee, args } => {
                out.push_str("(call ");
                self.write_expr(*callee, out);
                for a in args {
                    out.push(' ');
                    self.write_expr(*a, out);
                }
                out.push(')');
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                out.push_str("(if ");
                self.write_expr(*cond, out);
                out.push(' ');
                self.write_expr(*then_branch, out);
                if let Some(e) = else_branch {
                    out.push(' ');
                    self.write_expr(*e, out);
                }
                out.push(')');
            }
            Expr::When { subject, arms, .. } => {
                out.push_str("(when");
                if let Some(s) = subject {
                    out.push(' ');
                    self.write_expr(*s, out);
                }
                for arm in arms {
                    out.push_str(" (arm");
                    for cnd in &arm.conditions {
                        out.push(' ');
                        self.write_expr(cnd.expression(), out);
                    }
                    if arm.conditions.is_empty() {
                        out.push_str(" else");
                    }
                    if let Some(guard) = arm.guard {
                        out.push_str(" if ");
                        self.write_expr(guard, out);
                    }
                    out.push_str(" => ");
                    self.write_expr(arm.body, out);
                    out.push(')');
                }
                out.push(')');
            }
            Expr::Block { stmts, trailing } => {
                out.push_str("(block");
                for s in stmts {
                    out.push(' ');
                    self.write_stmt(*s, out);
                }
                if let Some(e) = trailing {
                    out.push_str(" =>");
                    self.write_expr(*e, out);
                }
                out.push(')');
            }
            Expr::CallableRef { receiver, name } => {
                if let Some(r) = receiver {
                    self.write_expr(*r, out);
                }
                out.push_str(&format!("::{name}"));
            }
        }
    }

    fn write_stmt(&self, id: StmtId, out: &mut String) {
        match self.stmt(id) {
            Stmt::Local {
                is_var, name, init, ..
            } => {
                out.push_str(&format!("({} {name} ", if *is_var { "var" } else { "val" }));
                self.write_expr(*init, out);
                out.push(')');
            }
            Stmt::LocalLateinit { name, .. } => {
                out.push_str(&format!("(lateinit var {name})"));
            }
            Stmt::LocalDelegate {
                is_var,
                name,
                delegate,
                ..
            } => {
                out.push_str(&format!(
                    "({} {name} by ",
                    if *is_var { "var" } else { "val" }
                ));
                self.write_expr(*delegate, out);
                out.push(')');
            }
            Stmt::Destructure { entries, init } => {
                let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
                out.push_str(&format!("(destructure ({}) ", names.join(" ")));
                self.write_expr(*init, out);
                out.push(')');
            }
            Stmt::Assign { name, value } => {
                out.push_str(&format!("(set {name} "));
                self.write_expr(*value, out);
                out.push(')');
            }
            Stmt::IncDec { name, dec, .. } => {
                out.push_str(&format!("({} {name})", if *dec { "dec" } else { "inc" }));
            }
            Stmt::AssignMember {
                receiver,
                name,
                value,
                ..
            } => {
                out.push_str("(set-member ");
                self.write_expr(*receiver, out);
                out.push_str(&format!(" {name} "));
                self.write_expr(*value, out);
                out.push(')');
            }
            Stmt::AssignIndex {
                array,
                indices,
                value,
            } => {
                out.push_str(if indices.len() == 1 {
                    "(set-index "
                } else {
                    "(set-index-multi "
                });
                self.write_expr(*array, out);
                for &i in indices {
                    out.push(' ');
                    self.write_expr(i, out);
                }
                out.push(' ');
                self.write_expr(*value, out);
                out.push(')');
            }
            Stmt::AssignSafeIndex {
                receiver,
                access,
                indices,
                value,
                ..
            } => {
                let receiver = *receiver;
                let access = *access;
                let indices = indices.clone();
                let value = *value;
                out.push_str("(set-safe-index ");
                self.write_expr(receiver, out);
                self.write_member_name(access, out);
                for index in indices {
                    out.push(' ');
                    self.write_expr(index, out);
                }
                out.push(' ');
                self.write_expr(value, out);
                out.push(')');
            }
            Stmt::Break(l) => out.push_str(&format!(
                "(break{})",
                l.as_ref().map(|s| format!("@{s}")).unwrap_or_default()
            )),
            Stmt::Continue(l) => out.push_str(&format!(
                "(continue{})",
                l.as_ref().map(|s| format!("@{s}")).unwrap_or_default()
            )),
            Stmt::Return(e, label) => {
                out.push_str("(return");
                if let Some(l) = label {
                    out.push_str(&format!("@{l}"));
                }
                if let Some(e) = e {
                    out.push(' ');
                    self.write_expr(*e, out);
                }
                out.push(')');
            }
            Stmt::While { cond, body, .. } => {
                out.push_str("(while ");
                self.write_expr(*cond, out);
                out.push(' ');
                self.write_expr(*body, out);
                out.push(')');
            }
            Stmt::DoWhile { body, cond, .. } => {
                out.push_str("(do ");
                self.write_expr(*body, out);
                out.push_str(" while ");
                self.write_expr(*cond, out);
                out.push(')');
            }
            Stmt::For {
                name, range, body, ..
            } => {
                let op = match range.kind {
                    crate::ast::RangeKind::Through => "..",
                    crate::ast::RangeKind::OpenEnd => "..<",
                    crate::ast::RangeKind::Until => "until",
                    crate::ast::RangeKind::DownTo => "downTo",
                };
                out.push_str(&format!("(for {name} ("));
                self.write_expr(range.start, out);
                out.push_str(&format!(" {op} "));
                self.write_expr(range.end, out);
                out.push_str(") ");
                self.write_expr(*body, out);
                out.push(')');
            }
            Stmt::ForEach {
                name,
                iterable,
                body,
                ..
            } => {
                out.push_str(&format!("(for-each {name} "));
                self.write_expr(*iterable, out);
                out.push(' ');
                self.write_expr(*body, out);
                out.push(')');
            }
            Stmt::Expr(e) => self.write_expr(*e, out),
            Stmt::LocalFun(f) => {
                out.push_str(&format!("(local-fun {})", f.name));
            }
            Stmt::LocalClass(c) => {
                out.push_str(&format!("(local-class {})", c.name));
            }
            Stmt::LocalTypeAlias(alias) => {
                out.push_str(&format!(
                    "(local-typealias {} {})",
                    alias.name, alias.target.name
                ));
            }
            Stmt::CompoundAssign {
                target, value, op, ..
            } => {
                out.push_str(&format!("(compound-{} ", binop(*op)));
                self.write_expr(*target, out);
                out.push(' ');
                self.write_expr(*value, out);
                out.push(')');
            }
        }
    }
}
