//! Written supertype lists and superclass references.

use super::{simple_type_ref, Parser, TokenKind};
use crate::ast::{ClassKind, ExprId, File, InterfaceDelegation, TrFlags, TypeRef};
use crate::diag::Span;

/// A class with NO primary constructor names its base class WITHOUT parentheses (`class A : B { …
/// constructor(): super(…) }`) — the base arguments come from each secondary `super(…)`, not a
/// `: Base(args)` supertype entry. The parser can't tell a parenless class supertype from an interface
/// syntactically, so it parks every parenless supertype in `supertypes`; here, with the whole file
/// visible, we move a supertype that names a concrete file class into `base_class` for such classes.
pub(super) fn fixup_parenless_base_classes(file: &mut File) {
    use crate::ast::{CtorDelegation, Decl};
    let base_candidates: crate::fx_hash::HashSet<String> = file
        .decl_arena
        .iter()
        .filter_map(|d| match d {
            Decl::Class(c) if c.kind == ClassKind::Class || c.is_annotation() => {
                Some(c.name.clone())
            }
            _ => None,
        })
        .collect();
    let mut detached = Vec::new();
    for d in file.decl_arena.iter_mut() {
        if let Decl::Class(c) = d {
            if c.primary_ctor_annotations.is_some() || c.base_class.is_some() {
                continue;
            }
            let super_delegates = c.secondary_ctors.iter().any(|sc| {
                matches!(
                    sc.delegation,
                    CtorDelegation::Super(_) | CtorDelegation::None
                )
            });
            if !super_delegates {
                continue;
            }
            if let Some(pos) = c
                .supertypes
                .iter()
                .position(|s| base_candidates.contains(&s.name))
            {
                let base = c.supertypes.remove(pos);
                let mut reference = base.clone();
                reference.flags = reference.flags.with_superclass(true);
                detached.push(reference);
                c.base_class_span = Some(base.span);
                c.base_class = Some(base.name);
                c.base_type_args = base.targs;
            }
        }
    }
    file.detached_type_refs.extend(detached);
}

pub(super) struct ParsedSupertypes {
    pub(super) supertypes: Vec<TypeRef>,
    pub(super) base_class: Option<String>,
    pub(super) base_class_span: Option<Span>,
    pub(super) base_type_args: Vec<TypeRef>,
    pub(super) base_args: Vec<ExprId>,
    pub(super) interface_delegations: Vec<InterfaceDelegation>,
}

impl ParsedSupertypes {
    /// The supertypes of a declaration that has no superclass call of its own, such as an
    /// interface: a class it calls stays a listed supertype for the checker to reject.
    pub(super) fn all_listed(mut self) -> Vec<TypeRef> {
        if let (Some(name), Some(span)) = (self.base_class, self.base_class_span) {
            self.supertypes
                .push(written_supertype(name, self.base_type_args, span));
        }
        self.supertypes
    }
}

impl Parser<'_> {
    /// Parse an optional list of supertypes and the arguments of its superclass constructor call.
    pub(super) fn parse_supertypes(&mut self) -> ParsedSupertypes {
        let mut ifaces: Vec<TypeRef> = Vec::new();
        let mut base: Option<String> = None;
        let mut base_span = None;
        let mut base_type_args = Vec::new();
        let mut base_args = Vec::new();
        let mut interface_delegations = Vec::new();
        // Kotlin declaration headers permit physical line breaks before the supertype-list colon.
        // The shared lookahead deliberately stops at `;`, which terminates the declaration even though
        // the lexer represents it with the same token kind as a line break.
        if self.eat(TokenKind::Colon) {
            let start = self.i;
            loop {
                self.skip_semicolons();
                let sup_span = self.tok().span;
                let mut supertype_annotations = Vec::new();
                while self.at(TokenKind::At) {
                    let (annotation, arguments) = self.parse_annotation();
                    if let Some(annotation) = annotation {
                        self.record_type_annotation_arguments(annotation.span, arguments);
                        // A supertype is not a declared type.
                        self.file.type_annotation_repeat_sites.insert(
                            annotation.span.lo,
                            crate::ast::TypeAnnotationRepeatSite::Unchecked,
                        );
                        supertype_annotations.push(annotation);
                    }
                }
                // Keyed by the annotated reference's span start, which for a supertype is `sup_span`.
                if !supertype_annotations.is_empty() {
                    let annotated = sup_span.lo;
                    self.file
                        .type_annotations
                        .insert(annotated, supertype_annotations);
                }
                // A FUNCTION-TYPE supertype (`class C : () -> R`, `(A) -> R`, `Recv.() -> R`): retain
                // Kotlin's semantic `kotlin/FunctionN` classifier (arity N = value parameters, with an
                // extension receiver folded in as the first). The JVM backend alone maps that identity
                // to `kotlin/jvm/functions/FunctionN`. A suspend function-type supertype maps to a
                // different (`SuspendFunctionN`) shape krusty doesn't model — preserve it for a later
                // semantic rejection instead of encoding a target representation here.
                if self.at_function_type_supertype() {
                    let ft = self.parse_type();
                    let arity = ft.fun_params.len();
                    if ft.fun_suspend() || arity > 22 {
                        // Preserve source-valid suspend and big-arity function supertypes in their
                        // semantic Kotlin shape. Signature collection may reject an unsupported
                        // representation later; parsing must not erase the declared supertype.
                        ifaces.push(ft);
                    } else {
                        let mut targs = ft.fun_params.to_vec();
                        if let Some(ret) = ft.arg.as_deref() {
                            targs.push(ret.clone());
                        }
                        ifaces.push(TypeRef {
                            name: format!("kotlin/Function{arity}"),
                            // Keep the exact semantic function shape beside its classifier. Receiver/
                            // context flags cannot be reconstructed from arity or the classifier name
                            // after parsing.
                            flags: ft
                                .flags
                                .with_nullable(false)
                                .with_definitely_non_null(false),
                            arg: ft.arg.clone(),
                            targs,
                            span: sup_span,
                            fun_params: ft.fun_params.clone(),
                            fun_context_count: ft.fun_context_count,
                            qualifier_arguments: Default::default(),
                        });
                    }
                    if let Some(delegation) = self.parse_interface_delegation(
                        u32::try_from(ifaces.len() - 1).ok(),
                        ifaces[ifaces.len() - 1].name.clone(),
                        false,
                    ) {
                        interface_delegations.push(delegation);
                    }
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                    continue;
                }
                // A nominal supertype may be written in grouping parentheses (`: (Base)`).
                let mut groups = 0;
                let mut inner_annotations = Vec::new();
                while self.eat(TokenKind::LParen) {
                    groups += 1;
                    if self.at(TokenKind::At) {
                        inner_annotations.push(self.parse_leading_type_annotations().lo);
                    }
                }
                // Inside parentheses the entry is anchored at its name, and written from them.
                let written_start = sup_span.lo;
                let sup_span = if groups > 0 {
                    let name = self.tok().span;
                    // Innermost first, so the outer annotations end up ahead of the inner ones.
                    for &annotated in inner_annotations.iter().rev() {
                        self.move_leading_type_annotations(annotated, name.lo);
                    }
                    self.move_leading_type_annotations(written_start, name.lo);
                    name
                } else {
                    sup_span
                };
                let segments = self.parse_qualified_name_segments();
                let callee_span = segments.last().map(|(_, span)| *span);
                self.file
                    .type_segment_spans
                    .record(sup_span, segments.iter().map(|(_, span)| *span).collect());
                let name = segments
                    .into_iter()
                    .map(|(segment, _)| segment)
                    .collect::<Vec<_>>()
                    .join(".");
                let simple = name.rsplit('.').next().unwrap_or(&name).to_string();
                // Fully-qualified name (e.g. java.util.RandomAccess) → JVM internal format.
                let effective = if name.contains('.') {
                    name.replace('.', "/")
                } else {
                    simple.clone()
                };
                // Type arguments (`A<Int, Number>`) are erased in JVM DESCRIPTORS, but kotlinc records them
                // in the class `Signature` attribute (`LOperation<Lkotlin/Result<..>;>;`) so a reader
                // recovers a member's concrete generic return — kept on the interface `TypeRef`. Also note
                // whether any is a non-nullable primitive (`A<Long>` delegation needs substituted bridges).
                let targs: Vec<TypeRef> = if self.at(TokenKind::Lt) {
                    let (targs, list) = self.parse_type_argument_list();
                    if !targs.is_empty() {
                        self.file.type_argument_list_spans.insert(sup_span, list);
                    }
                    targs
                } else {
                    Vec::new()
                };
                for _ in 0..groups {
                    self.expect(TokenKind::RParen, "')'");
                }
                self.record_written_type_span(sup_span, written_start);
                let has_primitive_targ = targs.iter().any(|ta| {
                    !ta.nullable()
                        && matches!(
                            ta.name.as_str(),
                            "Int"
                                | "Long"
                                | "Short"
                                | "Byte"
                                | "Char"
                                | "Boolean"
                                | "Double"
                                | "Float"
                        )
                });
                let mut delegation_supertype = None;
                let opening = self.tok().span;
                if self.eat(TokenKind::LParen) {
                    // constructor call → base class. Arguments may be NAMED (`Base(name = …, addr = …)`);
                    // the per-arg name is recorded so the checker/lowerer reorder to the base ctor order.
                    let (args, arg_names, name_spans) = self.parse_call_argument_list();
                    self.expect(TokenKind::RParen, "')'");
                    let closing = self.t[self.i - 1].span;
                    self.file
                        .supertype_call_spans
                        .insert(sup_span.lo, Span::new(opening.lo, closing.hi));
                    let mut reference = simple_type_ref(&name, sup_span);
                    reference.targs = targs.clone();
                    reference.flags = reference.flags.with_superclass(true);
                    self.file.detached_type_refs.push(reference);
                    if let Some(callee) = callee_span {
                        self.file
                            .base_class_callee_spans
                            .insert(sup_span.lo, callee);
                    }
                    if base.is_some() {
                        // A class has one superclass; a further call stays a listed supertype,
                        // which the checker rejects.
                        ifaces.push(written_supertype(effective.clone(), targs, sup_span));
                    } else {
                        base = Some(effective.clone());
                        base_span = Some(sup_span);
                        base_type_args = targs;
                        if arg_names.iter().any(|n| n.is_some()) {
                            if let Some(first) = args.first() {
                                self.file.base_arg_names.insert(first.0, arg_names);
                                self.file.base_arg_name_spans.insert(first.0, name_spans);
                            }
                        }
                        base_args = args;
                    }
                } else if !effective.is_empty() {
                    ifaces.push(written_supertype(effective.clone(), targs, sup_span));
                    delegation_supertype = u32::try_from(ifaces.len() - 1).ok();
                }
                if let Some(delegation) = self.parse_interface_delegation(
                    delegation_supertype,
                    effective.clone(),
                    has_primitive_targ,
                ) {
                    interface_delegations.push(delegation);
                }
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            let anchor = ifaces
                .iter()
                .map(|reference| reference.span.lo)
                .chain(base_span.map(|span| span.lo))
                .min();
            let mut written = self.t[start..self.i]
                .iter()
                .filter(|token| !matches!(token.kind, TokenKind::Semicolon | TokenKind::Comma));
            if let (Some(anchor), Some(first)) = (anchor, written.next()) {
                let last = written.next_back().unwrap_or(first);
                self.file
                    .written_supertype_lists
                    .insert(anchor, Span::new(first.span.lo, last.span.hi));
            }
        }
        ParsedSupertypes {
            supertypes: ifaces,
            base_class: base,
            base_class_span: base_span,
            base_type_args,
            base_args,
            interface_delegations,
        }
    }
}

/// A nominal supertype as the class header lists it.
fn written_supertype(name: String, targs: Vec<TypeRef>, span: Span) -> TypeRef {
    TypeRef {
        name,
        flags: TrFlags::default()
            .with_nullable(false)
            .with_definitely_non_null(false),
        arg: None,
        targs,
        span,
        fun_params: Box::new([]),
        fun_context_count: 0,
        qualifier_arguments: Default::default(),
    }
}
