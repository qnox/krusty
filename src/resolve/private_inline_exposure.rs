//! kotlinc's `PRIVATE_TYPE_USED_IN_NON_PRIVATE_INLINE_FUNCTION`.
//!
//! A private inline function or accessor is inlined into each inline function that uses it. When
//! that user is not private, its published body then holds whatever private classes the private
//! body references, so the use is reported.
//!
//! kotlinc judges the body after inlining, so what counts here is what that body still refers to:
//! a lambda or object literal that becomes a class of its own is not part of it, a folded constant
//! refers to nothing, and of a type only the classifier that survives erasure is referenced. Only
//! a call written directly in the published body is reported, not one inside a lambda there.
//!
//! Both bodies are in one file, and the user may be checked first, so the uses are judged once the
//! whole file is checked.

use super::checked_declaration_references::{
    record_expr_lowering_declarations, record_stmt_lowering_declarations,
};
use super::expression_qualifiers::QualifierBinding;
use super::lexical_policies::LexicalPolicy;
use super::*;
use crate::fir::DeclarationId;

/// Which body of a declaration a use runs.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum InlinedBody {
    Function,
    Getter,
    Setter,
}

type InlinedDeclaration = (DeclarationId, InlinedBody);

#[derive(Default)]
pub(super) struct PrivateInlineExposure {
    /// Private inline bodies being checked, innermost last.
    open: Vec<InlinedDeclaration>,
    reaches: HashMap<InlinedDeclaration, Reach>,
    /// Type arguments written in private inline bodies. Erasure keeps only the outer
    /// classifier, so what stands at one of these is not referenced.
    erased_positions: HashSet<(u32, u32)>,
    /// Non-private inline bodies of the file, with the policies in force on each.
    published_bodies: Vec<(Span, Vec<LexicalPolicy>)>,
    /// Function calls written in a non-private inline body.
    published_calls: Vec<(ExprId, DeclarationId, Vec<LexicalPolicy>)>,
}

/// What one private inline body refers to, each with the source position that does.
#[derive(Default)]
struct Reach {
    body: Option<Span>,
    types: Vec<(Span, TypeName)>,
    calls: Vec<(Span, InlinedDeclaration)>,
}

/// Where a body's source is not part of what gets published.
struct Barriers {
    /// Lambdas and object literals that become classes of their own.
    detached: Vec<Span>,
    /// Every lambda and object literal.
    closures: Vec<Span>,
    constants: Vec<Span>,
}

fn within(spans: &[Span], span: Span) -> bool {
    spans
        .iter()
        .any(|outer| outer.lo <= span.lo && span.hi <= outer.hi)
}

/// The classifier a JVM body references for a value or written type `ty`.
fn erased_classifier(ty: Ty) -> Option<TypeName> {
    let ty = ty.non_null();
    ty.array_read_elem()
        .and_then(erased_classifier)
        .or_else(|| ty.obj_internal())
}

impl PrivateInlineExposure {
    /// The first private class `function`'s body refers to, its private inline callees' included.
    fn private_class_reached(
        &self,
        function: InlinedDeclaration,
        barriers: &Barriers,
    ) -> Option<TypeName> {
        let kept = |span: &Span| {
            !within(&barriers.detached, *span)
                && !within(&barriers.constants, *span)
                && !self.erased_positions.contains(&(span.lo, span.hi))
        };
        let mut pending = vec![function];
        let mut seen = HashSet::default();
        while let Some(next) = pending.pop() {
            if !seen.insert(next) {
                continue;
            }
            let Some(reach) = self.reaches.get(&next) else {
                continue;
            };
            if let Some((_, class)) = reach.types.iter().find(|(span, _)| kept(span)) {
                return Some(*class);
            }
            pending.extend(
                reach
                    .calls
                    .iter()
                    .rev()
                    .filter(|(span, _)| kept(span))
                    .map(|(_, callee)| *callee),
            );
        }
        None
    }

    fn reach_containing(&mut self, span: Span) -> Option<&mut Reach> {
        self.reaches.values_mut().find(|reach| {
            reach
                .body
                .is_some_and(|body| body.lo <= span.lo && span.hi <= body.hi)
        })
    }

    /// Remember a non-private inline body, whose direct uses of private inline bodies are judged.
    pub(super) fn note_published_body(&mut self, body: Span, policies: &[LexicalPolicy]) {
        self.published_bodies.push((body, policies.to_vec()));
    }
}

impl Checker<'_> {
    /// Start recording what `declaration`'s body refers to, when it is a private inline one.
    pub(super) fn enter_private_inline_body(
        &mut self,
        declaration: Option<DeclarationId>,
        which: InlinedBody,
        private_inline: bool,
        body: Span,
    ) -> bool {
        let Some(declaration) = declaration.filter(|_| private_inline) else {
            return false;
        };
        let exposure = &mut self.inline_access.exposure;
        exposure
            .reaches
            .entry((declaration, which))
            .or_default()
            .body = Some(body);
        exposure.open.push((declaration, which));
        true
    }

    pub(super) fn leave_private_inline_body(&mut self, entered: bool) {
        if entered {
            self.inline_access.exposure.open.pop();
        }
    }

    /// Types the body being checked refers to at `span`.
    pub(super) fn note_private_inline_use(&mut self, span: Span, types: &[Ty]) {
        let Some(&open) = self.inline_access.exposure.open.last() else {
            return;
        };
        let private = types
            .iter()
            .filter_map(|ty| erased_classifier(*ty))
            .filter_map(|class| self.private_class_referenced_through(class))
            .collect::<Vec<_>>();
        if let Some(reach) = self.inline_access.exposure.reaches.get_mut(&open) {
            reach
                .types
                .extend(private.into_iter().map(|class| (span, class)));
        }
    }

    /// A type the body being checked writes.
    pub(super) fn note_private_inline_written_type(&mut self, written: &TypeRef, ty: Ty) {
        if self.inline_access.exposure.open.is_empty() {
            return;
        }
        let mut pending = vec![written];
        while let Some(next) = pending.pop() {
            let arguments = next
                .targs
                .iter()
                .chain(next.arg.as_deref())
                .chain(next.fun_params.iter());
            for argument in arguments {
                self.inline_access
                    .exposure
                    .erased_positions
                    .insert((argument.span.lo, argument.span.hi));
                pending.push(argument);
            }
        }
        self.note_private_inline_use(written.span, &[ty]);
    }

    /// `Owner.member` reaches `Owner`'s companion through the field the class holds it in, so it
    /// refers to the class though the source names no value of it.
    fn note_private_companion_accesses(&mut self) {
        let mut uses = Vec::new();
        for index in 0..self.file.expr_spans.len() {
            let expression = ExprId(index as u32);
            let Expr::Member { receiver, name } = self.file.expr(expression) else {
                continue;
            };
            let Some(QualifierBinding::Classifier(owner)) = self
                .bound_qualifier_segments
                .get(receiver)
                .map(|segment| segment.binding)
            else {
                continue;
            };
            let Some(class) = self.private_class_referenced_through(owner) else {
                continue;
            };
            let in_companion = self
                .resolver()
                .classifier(owner)
                .and_then(|owner| owner.companion_object.as_ref().map(|(_, ty)| *ty))
                .and_then(|companion| self.resolver().classifier(companion))
                .is_some_and(|companion| companion.declared_callables.contains_key(name));
            if in_companion {
                uses.push((self.span(expression), class));
            }
        }
        for (&expression, lowering) in self.expr_lowers.iter() {
            let ExprLowering::ClassifierPropertyRead { owner, .. } = lowering else {
                continue;
            };
            if let Some(class) = self.private_class_referenced_through(*owner) {
                uses.push((self.span(expression), class));
            }
        }
        for (span, class) in uses {
            if let Some(reach) = self.inline_access.exposure.reach_containing(span) {
                reach.types.push((span, class));
            }
        }
    }

    pub(super) fn note_private_inline_call(
        &mut self,
        call: ExprId,
        callee: Option<DeclarationId>,
        parameters: &[Ty],
    ) {
        let span = self.span(call);
        self.note_private_inline_use(span, parameters);
        let Some(callee) = callee else {
            return;
        };
        let published = self.in_non_private_inline();
        let exposure = &mut self.inline_access.exposure;
        if let Some(reach) = exposure
            .open
            .last()
            .and_then(|open| exposure.reaches.get_mut(open))
        {
            reach.calls.push((span, (callee, InlinedBody::Function)));
        } else if published {
            exposure
                .published_calls
                .push((call, callee, self.active_lexical_policies.clone()));
        }
    }

    /// The private class a reference to `class` names: itself, or the class whose companion it is,
    /// since the companion is reached through it. Only that visibility counts: kotlinc accepts a
    /// public class nested in a private one.
    fn private_class_referenced_through(&self, class: TypeName) -> Option<TypeName> {
        let private = |class: TypeName| {
            !self.exact_anonymous_class_roots.contains(&class)
                && self.resolver().classifier(class).is_some_and(|class| {
                    class.access == crate::libraries::ClassifierAccess::Private
                })
        };
        if private(class) {
            return Some(class);
        }
        let outer = class.nested_owner()?;
        let companion = self
            .resolver()
            .classifier(outer)
            .and_then(|outer| outer.companion_object.as_ref().map(|(_, ty)| *ty));
        (companion == Some(class) && private(outer)).then_some(outer)
    }

    fn private_inline_barriers(&self) -> Barriers {
        let mut barriers = Barriers {
            detached: Vec::new(),
            closures: Vec::new(),
            constants: Vec::new(),
        };
        for index in 0..self.file.expr_spans.len() {
            let expression = ExprId(index as u32);
            let span = self.span(expression);
            if matches!(self.file.expr(expression), Expr::Lambda { .. }) {
                barriers.closures.push(span);
                if self.argument_lambda_inlining.get(&expression) != Some(&true) {
                    barriers.detached.push(span);
                }
            }
        }
        for &object in self.file.anonymous_object_classes.keys() {
            barriers.closures.push(self.span(object));
            barriers.detached.push(self.span(object));
        }
        barriers.constants.extend(
            self.resolved_constants
                .keys()
                .map(|&expression| self.span(expression)),
        );
        for (&expression, lowering) in self.expr_lowers.iter() {
            let mut constant = false;
            record_expr_lowering_declarations(lowering, &mut |declaration| {
                constant |= self.resolved_index.is_some_and(|index| {
                    index
                        .declaration_header(declaration)
                        .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::CONST))
                });
            });
            if constant {
                barriers.constants.push(self.span(expression));
            }
        }
        // An enum entry's `name` is folded to the entry's spelling.
        for index in 0..self.file.expr_spans.len() {
            let expression = ExprId(index as u32);
            if let Expr::Member { receiver, name } = self.file.expr(expression) {
                if name == "name" && self.resolved_enum_entries.contains_key(receiver) {
                    barriers.constants.push(self.span(expression));
                }
            }
        }
        barriers
    }

    pub(super) fn report_private_types_exposed_by_inline(&mut self) {
        self.note_private_companion_accesses();
        let barriers = self.private_inline_barriers();
        // Property reads and writes are selections of their own, found by the declaration they
        // select once every body has been checked.
        let mut accesses = Vec::new();
        for (&expression, lowering) in self.expr_lowers.iter() {
            record_expr_lowering_declarations(lowering, &mut |declaration| {
                accesses.push((
                    self.span(expression),
                    self.call_callee_name_span(expression),
                    (declaration, InlinedBody::Getter),
                ));
            });
        }
        for (&statement, lowering) in self.stmt_lowers.iter() {
            let span = self.file.stmt_spans[statement.0 as usize];
            record_stmt_lowering_declarations(lowering, &mut |declaration| {
                accesses.push((span, span, (declaration, InlinedBody::Setter)));
            });
        }
        accesses.sort_by_key(|(span, ..)| (span.lo, span.hi));
        let mut published = Vec::new();
        for (span, at, access) in accesses {
            let exposure = &mut self.inline_access.exposure;
            if !exposure.reaches.contains_key(&access) {
                continue;
            }
            if let Some(reach) = exposure.reach_containing(span) {
                reach.calls.push((span, access));
            } else if let Some((_, policies)) = exposure
                .published_bodies
                .iter()
                .find(|(body, _)| body.lo <= span.lo && span.hi <= body.hi)
            {
                published.push((span, at, access, policies.clone()));
            }
        }
        for (call, callee, policies) in
            std::mem::take(&mut self.inline_access.exposure.published_calls)
        {
            published.push((
                self.span(call),
                self.call_callee_name_span(call),
                (callee, InlinedBody::Function),
                policies,
            ));
        }
        published.sort_by_key(|(span, ..)| (span.lo, span.hi));
        let mut reported = HashSet::default();
        for (span, at, access, policies) in published {
            if within(&barriers.closures, span) {
                continue;
            }
            let Some(class) = self
                .inline_access
                .exposure
                .private_class_reached(access, &barriers)
            else {
                continue;
            };
            // Inference may check one call more than once.
            if !reported.insert((at.lo, at.hi)) {
                continue;
            }
            let message = format!(
                "non-private inline function accesses a private class '{}'.",
                class.render().replace(['/', '$'], ".")
            );
            let language = &self.file.language;
            let warning = language
                .private_type_exposed_by_inline_warning_format
                .as_ref()
                .map(|format| format.message(&message));
            let forbidden = language.forbid_private_type_exposed_by_inline;
            let outer_policies = std::mem::replace(&mut self.active_lexical_policies, policies);
            if (forbidden || warning.is_none())
                && self.suppresses_diagnostic(
                    crate::diag::names::PRIVATE_TYPE_USED_IN_NON_PRIVATE_INLINE_FUNCTION_ERROR
                        .as_str(),
                )
            {
                self.active_lexical_policies = outer_policies;
                continue;
            }
            self.report_deprecation_error(
                at,
                forbidden,
                warning.as_deref(),
                DeprecationNames {
                    error: crate::diag::names::PRIVATE_TYPE_USED_IN_NON_PRIVATE_INLINE_FUNCTION_ERROR,
                    warning:
                        crate::diag::names::PRIVATE_TYPE_USED_IN_NON_PRIVATE_INLINE_FUNCTION_WARNING,
                },
                &message,
            );
            self.active_lexical_policies = outer_policies;
        }
    }
}
