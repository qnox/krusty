//! Checked FIR for `for (v in iterable)` loops: the header chosen for what the iterable is, in
//! the order of kotlinc's `HeaderInfoBuilder`.

use super::*;
use crate::ast::TypeRef;

/// Source inputs for a checked `for (name (: Type)? in iterable) body` loop.
pub(super) struct ForEachLoop<'a> {
    pub(super) name: &'a str,
    pub(super) ty: Option<&'a TypeRef>,
    pub(super) iterable: ExprId,
    pub(super) body: ExprId,
    pub(super) label: &'a Option<String>,
}

impl BodyFirChecker<'_> {
    pub(super) fn loop_variable_type(
        &self,
        ty: Option<&TypeRef>,
        default: ResolvedTy,
    ) -> Result<ResolvedTy, BodyCheckFailure> {
        let Some(annotation) = ty else {
            return Ok(default);
        };
        let declared = self.info.resolved_type(annotation).ok_or_else(|| {
            self.failure(
                Some(annotation.span),
                BodyCheckFailureKind::UnresolvedTypeSyntax,
            )
        })?;
        self.resolved_type(annotation.span, declared)
    }

    pub(super) fn for_each_statement(
        &mut self,
        statement: StmtId,
        origin: OriginId,
        for_each: ForEachLoop<'_>,
    ) -> Result<FirStatementKind, BodyCheckFailure> {
        let ForEachLoop {
            name,
            ty,
            iterable,
            body,
            label,
        } = for_each;
        let target = self.body.add_control_target(FirControlTarget {
            origin,
            kind: FirControlTargetKind::Loop,
        });
        let iteration_ty = self.info.semantic_ty(iterable).platform_lower_bound();
        let element_ty = iteration_ty
            .array_read_elem()
            .or((iteration_ty == Ty::String).then_some(Ty::Char))
            .or_else(|| {
                self.info
                    .iterator_protocol(iterable)
                    .map(|protocol| protocol.elem_ty)
            })
            .ok_or_else(|| {
                self.failure(
                    self.file.stmt_spans.get(statement.0 as usize).copied(),
                    BodyCheckFailureKind::UnsupportedStatement(StatementForm::ForEach),
                )
            })?;
        let span = self
            .file
            .stmt_spans
            .get(statement.0 as usize)
            .copied()
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let element_ty = self.resolved_type(span, element_ty)?;
        let variable_ty = self.loop_variable_type(ty, element_ty)?;
        let variable = self.loop_variable(statement, name);
        // The iterable runs before the body, and a counted loop's header is known from it alone.
        let iterable_expression = self.expression(iterable)?;
        let indexes_char_sequence = self.info.indexes_char_sequence(iterable);
        let progression = if iteration_ty.array_elem().is_some()
            || iteration_ty == Ty::String
            || indexes_char_sequence
        {
            None
        } else {
            self.progression_loop_header(
                variable,
                element_ty,
                variable_ty,
                iterable,
                iterable_expression,
            )?
        };
        if progression.is_some() {
            self.counted_loop_variables.insert(variable);
        }
        let mut body = self.checked_loop_body(
            target,
            label,
            Some((
                name,
                LocalBinding {
                    value: variable,
                    ty: variable_ty,
                    declared_ty: variable_ty,
                    mutable: false,
                    lateinit: false,
                },
            )),
            body,
        )?;
        let header = if let Some((header, consumed)) =
            self.with_index_loop_header(statement, variable, iterable, iterable_expression, body)?
        {
            body = consumed;
            header
        } else if iteration_ty.is_unsigned_array() {
            let kind = match self.indexed_members(span, iteration_ty.non_null())? {
                Some(indexing) => FirBuiltinIterableKind::UnsignedArray(Box::new(indexing)),
                None => FirBuiltinIterableKind::Array,
            };
            FirLoopHeader::Iterable {
                variable,
                element_ty,
                variable_ty,
                kind,
                iterable: iterable_expression,
            }
        } else if iteration_ty.array_elem().is_some() || iteration_ty == Ty::String {
            FirLoopHeader::Iterable {
                variable,
                element_ty,
                variable_ty,
                kind: if iteration_ty == Ty::String {
                    FirBuiltinIterableKind::String
                } else {
                    FirBuiltinIterableKind::Array
                },
                iterable: iterable_expression,
            }
        } else if indexes_char_sequence {
            let indexing = self
                .indexed_members(span, Ty::obj_name(crate::types::wk::char_sequence()))?
                .ok_or_else(|| {
                    self.failure(
                        Some(span),
                        BodyCheckFailureKind::UnsupportedStatement(StatementForm::ForEach),
                    )
                })?;
            FirLoopHeader::Iterable {
                variable,
                element_ty,
                variable_ty,
                kind: FirBuiltinIterableKind::CharSequence(Box::new(indexing)),
                iterable: iterable_expression,
            }
        } else if let Some(header) = progression {
            header
        } else {
            self.iterator_loop_header(
                statement,
                iterable,
                variable,
                variable_ty,
                iterable_expression,
            )?
        };
        Ok(FirStatementKind::Loop {
            target,
            header,
            body,
        })
    }
}
