//! Source-line metadata attached while parsed syntax and exact spans are simultaneously live.

use crate::ast::{Decl, Expr, File, FunBody};
use crate::diag::Span;

/// Attach 1-based source lines to syntax nodes and declarations after parsing. The emitter consumes
/// this metadata only after declarations have been rebound to stable FIR/IR identities. Uses one
/// newline index for every span lookup, so the whole arena costs one pass over `src` plus lookups.
pub(super) fn attach(file: &mut File, src: &str) {
    // `line_starts[k]` = byte offset where line (k+1) begins; line 1 starts at 0.
    let line_starts = crate::diag::line_breaks::line_starts(src);
    file.source_line_count = line_starts.len() as u32;
    let line_at = |off: u32| -> u32 {
        // 1-based line: index of the last start <= off.
        match line_starts.binary_search(&off) {
            Ok(k) => k as u32 + 1,
            Err(k) => k as u32, // k = count of starts strictly <= off (since off not found)
        }
    };
    let span_line_at = |span: Span, off: u32| {
        if span.lo == 0 && span.hi == 0 {
            0
        } else {
            line_at(off)
        }
    };
    // Per-node start lines for the statement-level `LineNumberTable` mapping.
    file.expr_lines = file
        .expr_spans
        .iter()
        .map(|&span| span_line_at(span, span.lo))
        .collect();
    // A template literal piece starts the offsets of its own constant, on the line its text starts.
    for expr in &mut file.expr_arena {
        if let Expr::Template(parts) = expr {
            for part in parts {
                if let crate::ast::TemplatePart::Str(_, span, line) = part {
                    *line = span_line_at(*span, span.lo);
                }
            }
        }
    }
    file.expr_source_lines = file
        .expr_arena
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let anchor = file.expression_source_span(crate::ast::ExprId(index as u32));
            span_line_at(anchor, anchor.lo)
        })
        .collect();
    file.expr_end_lines = file
        .expr_spans
        .iter()
        .map(|&span| span_line_at(span, span.hi))
        .collect();
    // A catch clause's own line, its `catch` keyword's: kotlinc marks it at the handler's entry,
    // ahead of the store of the caught exception.
    for expr in &mut file.expr_arena {
        if let Expr::Try { catches, .. } = expr {
            for catch in catches {
                catch.line = span_line_at(catch.keyword_span, catch.keyword_span.lo);
            }
        }
    }
    // A local function's declaration line, where its `$default` stub maps.
    for stmt in &mut file.stmt_arena {
        if let crate::ast::Stmt::LocalFun(function) = stmt {
            function.sig_line = span_line_at(function.span, function.span.lo);
            function.param_lines = function
                .params
                .iter()
                .map(|param| span_line_at(param.span, param.span.lo))
                .collect();
        }
    }
    for stmt in &mut file.stmt_arena {
        if let crate::ast::Stmt::Destructure { entries, .. } = stmt {
            for entry in entries {
                entry.entry_line = span_line_at(entry.entry_span, entry.entry_span.lo);
                entry.property_line = span_line_at(entry.property_span, entry.property_span.lo);
            }
        }
    }
    file.stmt_lines = file
        .stmt_spans
        .iter()
        .map(|&span| span_line_at(span, span.lo))
        .collect();
    // A destructured lambda parameter's `val (a, b) = <parameter>` is generated from the parameter
    // itself: neither the statement nor the parameter read it destructures starts a line.
    for &statement in &file.destructuring.lambda_parameters {
        file.stmt_lines[statement.0 as usize] = 0;
        if let crate::ast::Stmt::Destructure { init, .. } = file.stmt(statement) {
            let init = init.0 as usize;
            file.expr_lines[init] = 0;
            file.expr_source_lines[init] = 0;
            file.expr_end_lines[init] = 0;
        }
    }
    // An assignment's accessor line. A call anchors on its selector name; a WRITE anchors the same
    // way, on the member it assigns, so `b\n    .value =\n    x` puts the setter dispatch on the
    // `.value` line rather than on the receiver's.
    file.assignment_target_lines = file
        .assignment_target_spans
        .iter()
        .map(|(&statement, &span)| (statement, span_line_at(span, span.lo)))
        .filter(|&(_, line)| line != 0)
        .collect();
    // Snapshot each expression's start offset before the mutable walk of `decl_arena` (a disjoint
    // field, but only borrowck's field-splitting sees that — a helper can't).
    let expr_lo: Vec<u32> = file.expr_spans.iter().map(|s| s.lo).collect();
    let expr_hi: Vec<u32> = file.expr_spans.iter().map(|s| s.hi).collect();
    // kotlinc attributes a method's `LineNumberTable` to its BODY, not the `fun` keyword — for an
    // EXPRESSION body that is the `=` expression's line, which differs from the declaration line when
    // the signature wraps across lines. A block body is left at the declaration line (its per-statement
    // mapping is a separate, larger matter); a single-line expression body is unchanged (same line).
    let body_line = |body: &FunBody, decl: u32| -> u32 {
        match body {
            FunBody::Expr(e) => expr_lo.get(e.0 as usize).map_or(decl, |&lo| line_at(lo)),
            _ => decl,
        }
    };
    // The line a body's last character sits on: a block's closing `}` (kotlinc maps a `Unit` fn's
    // implicit `return` there) or an expression body's end.
    let body_lines = |body: &FunBody| -> crate::ast::FunBodyLines {
        let (FunBody::Block(e) | FunBody::Expr(e)) = body else {
            return crate::ast::FunBodyLines::default();
        };
        // A synthesized body with the zero span stays "unknown" (mirror the
        // `expr_lines`/`stmt_lines` guard) — `line_at(0)` would fabricate line 1.
        let (lo, hi) = expr_lo
            .get(e.0 as usize)
            .copied()
            .zip(expr_hi.get(e.0 as usize).copied())
            .unwrap_or((0, 0));
        let end = if lo == 0 && hi == 0 {
            0
        } else {
            line_at(hi.saturating_sub(1))
        };
        crate::ast::FunBodyLines {
            close: if matches!(body, FunBody::Block(_)) {
                end
            } else {
                0
            },
            end,
        }
    };
    // A bodiless (abstract) function still ends somewhere: its declaration's last line, where a
    // generated forwarder of it (a `$DefaultImpls` stub) returns. An expression body ends there
    // too: parentheses leave no node, so the closing `)` of `= !(\n  a\n)` lies past the body
    // expression's own span but is still the body's last character.
    let function_lines = |body: &FunBody, span: Span| {
        let mut lines = body_lines(body);
        if (lines.end == 0 || matches!(body, FunBody::Expr(_))) && span.hi != 0 {
            lines.end = line_at(span.hi.saturating_sub(1));
        }
        lines
    };
    for decl in &mut file.decl_arena {
        match decl {
            Decl::Class(c) => {
                c.decl_line = line_at(c.span.lo);
                // Where the DECLARATION starts, annotations included: kotlinc maps the primary
                // constructor's `super()` call there, while the trailing `return` goes back to the
                // class HEADER line above. The two differ exactly when an annotation sits on its own
                // line (`@Serializable` over `data class Foo`). `line_at` is a binary search, so an
                // out-of-order offset here is fine.
                let start = c
                    .annotations
                    .iter()
                    .map(|annotation| annotation.span.lo)
                    .filter(|lo| *lo != 0)
                    .chain(std::iter::once(c.span.lo))
                    .min()
                    .unwrap_or(c.span.lo);
                c.decl_start_line = line_at(start);
                c.decl_end_line = if c.span.lo == 0 && c.span.hi == 0 {
                    0
                } else {
                    line_at(c.span.hi.saturating_sub(1))
                };
                // The parser stored the primary ctor's token OFFSETS — rewrite them to lines.
                for offset in [
                    &mut c.primary_ctor_lines.open_line,
                    &mut c.primary_ctor_lines.decl_line,
                    &mut c.primary_ctor_lines.close_line,
                ] {
                    if *offset != 0 {
                        *offset = line_at(*offset);
                    }
                }
                if let Some(base_span) = c.base_class_span {
                    c.primary_ctor_lines.super_call_line = span_line_at(base_span, base_span.lo);
                }
                // A class's methods live INSIDE the class decl, not in `decl_arena` — walk them too,
                // or every member method keeps line 0 and gets no `LineNumberTable`.
                for m in &mut c.methods {
                    m.sig_line = line_at(m.span.lo);
                    m.param_lines = m
                        .params
                        .iter()
                        .map(|param| line_at(param.span.lo))
                        .collect();
                    m.decl_line = body_line(&m.body, m.sig_line);
                    m.body_lines = function_lines(&m.body, m.span);
                }
                for p in &mut c.props {
                    if p.span.lo != 0 || p.span.hi != 0 {
                        p.decl_line = line_at(p.span.lo);
                        // Where the parameter's declaration starts, annotations included — the line
                        // kotlinc maps the constructor's store of this property to. Same shape as
                        // the class's own `decl_start_line` above.
                        let start = p
                            .annotations
                            .iter()
                            .map(|annotation| annotation.span.lo)
                            .filter(|lo| *lo != 0)
                            .chain(std::iter::once(p.span.lo))
                            .min()
                            .unwrap_or(p.span.lo);
                        p.decl_start_line = line_at(start);
                    }
                }
                for p in &mut c.body_props {
                    p.decl_line = line_at(p.span.lo);
                    p.accessor_lines = accessor_lines(p, line_at, body_lines);
                }
                // An entry's class body declares methods and properties of its own, with the same
                // lines as a class member.
                for e in &mut c.enum_entries {
                    e.decl_line = line_at(e.span.lo);
                    for m in &mut e.methods {
                        m.sig_line = line_at(m.span.lo);
                        m.param_lines = m
                            .params
                            .iter()
                            .map(|param| line_at(param.span.lo))
                            .collect();
                        m.decl_line = body_line(&m.body, m.sig_line);
                        m.body_lines = function_lines(&m.body, m.span);
                    }
                    for p in &mut e.props {
                        p.decl_line = line_at(p.span.lo);
                        p.accessor_lines = accessor_lines(p, line_at, body_lines);
                    }
                }
                // A secondary constructor is a declaration of its own, and its lines are its own:
                // kotlinc anchors the synthetic `$default` overload on the `constructor` keyword
                // and the delegation on the `this`/`super` keyword; each masked fill carries its
                // default expression's own lines. Different source facts on different lines —
                // which is why none of them may be recovered from another later.
                for constructor in &mut c.secondary_ctors {
                    constructor.decl_line = line_at(constructor.span.lo);
                    constructor.decl_end_line = if constructor.span.hi == 0 {
                        0
                    } else {
                        line_at(constructor.span.hi.saturating_sub(1))
                    };
                    let delegation_at = if constructor.delegation_line != 0 {
                        constructor.delegation_line
                    } else {
                        constructor.signature_span.hi.saturating_sub(1)
                    };
                    constructor.delegation_line = line_at(delegation_at);
                }
            }
            Decl::Fun(f) => {
                f.sig_line = line_at(f.span.lo);
                f.param_lines = f
                    .params
                    .iter()
                    .map(|param| line_at(param.span.lo))
                    .collect();
                f.decl_line = body_line(&f.body, f.sig_line);
                f.body_lines = function_lines(&f.body, f.span);
            }
            // A top-level property's accessors and `<clinit>` store map to its declaration line.
            Decl::Property(p) => {
                p.decl_line = line_at(p.span.lo);
                p.accessor_lines = accessor_lines(p, line_at, body_lines);
                // The implicit setter's value parameter spans the written property type.
                // Its return belongs to the last type token, before any initializer.
                if p.is_var && p.setter.is_none() {
                    if let Some(ty) = &p.ty {
                        let span = file
                            .written_type_spans
                            .get(&ty.span)
                            .copied()
                            .unwrap_or(ty.span);
                        if span.hi > span.lo {
                            p.accessor_lines.setter_end = line_at(span.hi - 1);
                        }
                    }
                }
            }
        }
    }
}

/// The source header lines of written accessors, the lines their bodies or bodyless headers end on,
/// and the last line of the whole property declaration.
fn accessor_lines(
    property: &crate::ast::PropDecl,
    line_at: impl Fn(u32) -> u32,
    body_lines: impl Fn(&FunBody) -> crate::ast::FunBodyLines,
) -> crate::ast::AccessorLines {
    let getter = property
        .getter_span
        .filter(|_| property.getter_declared)
        .map_or(0, |span| {
            line_at(
                if property.getter.is_none() && property.getter_declaration_start != 0 {
                    property.getter_declaration_start
                } else {
                    span.lo
                },
            )
        });
    let setter = property
        .setter
        .as_ref()
        .filter(|setter| setter.span.lo != 0 || setter.span.hi != 0)
        .map_or(0, |setter| {
            line_at(if setter.body.is_none() && setter.declaration_start != 0 {
                setter.declaration_start
            } else {
                setter.span.lo
            })
        });
    let getter_end = property
        .getter
        .as_ref()
        .map_or(0, |body| body_lines(body).end);
    let setter_end = property.setter.as_ref().map_or(0, |setter| {
        setter.body.as_ref().map_or_else(
            || {
                if setter.span.lo == 0 && setter.span.hi == 0 {
                    0
                } else {
                    line_at(setter.span.hi.saturating_sub(1))
                }
            },
            |body| body_lines(body).end,
        )
    });
    let declaration_end = if property.span.lo == 0 && property.span.hi == 0 {
        0
    } else {
        line_at(property.span.hi.saturating_sub(1))
    };
    crate::ast::AccessorLines {
        getter,
        setter,
        getter_end,
        setter_end,
        declaration_end,
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::{ClassDecl, Decl};
    use crate::diag::DiagSink;

    fn parsed_class(source: &str, name: &str) -> ClassDecl {
        let mut diagnostics = DiagSink::new();
        let tokens = crate::lexer::lex(source, &mut diagnostics);
        let file = crate::parser::parse(source, &tokens, &mut diagnostics);
        assert!(
            !diagnostics.has_errors(),
            "{}",
            diagnostics.render("test", source)
        );
        file.decl_arena
            .iter()
            .find_map(|declaration| match declaration {
                Decl::Class(class) if class.name == name => Some(class.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name} parsed"))
    }

    fn class_lines(source: &str, name: &str) -> (u32, u32, u32) {
        let class = parsed_class(source, name);
        (class.decl_start_line, class.decl_line, class.decl_end_line)
    }

    /// Annotation, header, and closing brace are distinct stable source facts.
    #[test]
    fn class_declaration_lines_cover_the_whole_annotated_body() {
        let source =
            "package a\n\n@Deprecated(\"old\")\nenum class Phase {\n    OPEN,\n    CLOSED,\n}\n";
        assert_eq!(class_lines(source, "Phase"), (3, 4, 7));
    }

    /// A bodyless, unannotated declaration starts and ends on its header line.
    #[test]
    fn bodyless_class_declaration_lines_match_the_header() {
        let source = "package a\n\ndata class Plain(val x: Int)\n";
        assert_eq!(class_lines(source, "Plain"), (3, 3, 3));
    }

    /// Optional-body lookahead must not attach following trivia or a sibling to a bodyless
    /// declaration. The span itself is the ownership fact; line metadata is derived from it.
    #[test]
    fn bodyless_declaration_span_stops_before_sibling_trivia() {
        let source = "data class First(val x: Int)\n\n/* between\n   declarations */\ninterface Second\n\nobject Third\n\nenum class Fourth\n\nclass Fifth\n";
        for (name, end, line) in [
            ("First", "data class First(val x: Int)".len(), 1),
            (
                "Second",
                source.find("interface Second").unwrap() + "interface Second".len(),
                5,
            ),
            (
                "Third",
                source.find("object Third").unwrap() + "object Third".len(),
                7,
            ),
            (
                "Fourth",
                source.find("enum class Fourth").unwrap() + "enum class Fourth".len(),
                9,
            ),
            (
                "Fifth",
                source.find("class Fifth").unwrap() + "class Fifth".len(),
                11,
            ),
        ] {
            let class = parsed_class(source, name);
            assert_eq!(class.span.hi as usize, end, "{name} exact span");
            assert_eq!(class.decl_end_line, line, "{name} end line");
        }
    }

    #[test]
    fn a_bodyless_setter_retains_its_own_header_line() {
        let class = parsed_class(
            "class Holder {\n    lateinit var value: String\n        private set\n}\n",
            "Holder",
        );
        assert_eq!(class.body_props[0].accessor_lines.setter, 3);
        assert_eq!(class.body_props[0].accessor_lines.setter_end, 3);
        assert_eq!(class.body_props[0].accessor_lines.declaration_end, 3);
    }
}
