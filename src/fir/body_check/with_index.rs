//! kotlinc's `WithIndexHandler`: a `for` loop that destructures the `IndexedValue`s of a
//! `withIndex()` call in its header iterates the call's receiver instead, and its destructuring
//! reads the index the loop counts and the element it reads.

use super::*;
use crate::fir::{
    FirBuiltinIterableKind, FirConversionKind, FirDestructureEntry, FirExprKind, FirIndexedMembers,
    FirIndexedValueComponent, FirStatementId, FirStatementKind, FirWithIndexLoop, LocalValueId,
};
use crate::libraries::CompilerIntrinsic;
use crate::resolve::ResolvedCall;

impl BodyFirChecker<'_> {
    /// The header of a loop over `receiver.withIndex()` whose variable is destructured in the loop
    /// header, with the loop body that no longer opens with that destructuring. `None` leaves the
    /// loop iterating the `IndexedValue`s: a loop variable declared without destructuring, an
    /// implicit receiver, a receiver no nested loop handles (`NestedHeaderInfoBuilderForWithIndex`),
    /// or an entry that reads neither component.
    pub(super) fn with_index_loop_header(
        &mut self,
        statement: StmtId,
        container: LocalValueId,
        iterable: ExprId,
        checked: FirExprId,
        body: FirExprId,
    ) -> Result<Option<(FirLoopHeader, FirExprId)>, BodyCheckFailure> {
        let Some(&destructure_source) = self.file.destructuring.loops.get(&statement) else {
            return Ok(None);
        };
        let Some(ResolvedCall::Extension(call)) = self.info.resolved_calls.get(&iterable) else {
            return Ok(None);
        };
        if super::calls::selected_extension_intrinsic(call) != Some(CompilerIntrinsic::WithIndex) {
            return Ok(None);
        }
        let declared_receiver = call.receiver;
        let Expr::Call { callee, .. } = self.file.expr(iterable) else {
            return Ok(None);
        };
        let Expr::Member {
            receiver: receiver_source,
            ..
        } = self.file.expr(*callee)
        else {
            return Ok(None);
        };
        let receiver_source = *receiver_source;
        let Some(FirExprKind::Call(call)) = self.body.expr(checked).map(|call| &call.kind) else {
            return Ok(None);
        };
        let Some(receiver) = call.extension_receiver.filter(|receiver| {
            receiver.conversion.is_none_or(|conversion| {
                matches!(
                    conversion.kind,
                    FirConversionKind::SmartCast { .. }
                        | FirConversionKind::NullabilityWidening { .. }
                )
            })
        }) else {
            return Ok(None);
        };
        let Some((destructure, statements, result)) = self.leading_destructure(container, body)
        else {
            return Ok(None);
        };
        let Some(components) = self.indexed_value_components(destructure_source, destructure)
        else {
            return Ok(None);
        };
        let element = self.allocate_local();
        let Some(nested) = self.with_index_nested_header(
            statement,
            receiver_source,
            receiver.value,
            element,
            declared_receiver,
        )?
        else {
            return Ok(None);
        };
        if matches!(nested, FirLoopHeader::Progression { .. })
            && !self.binds_element_as_counted(destructure, &components)
        {
            return Ok(None);
        }
        let index = self.allocate_local();
        let remaining = match (&statements[1..], result) {
            ([], Some(inner)) => inner,
            (rest, _) => {
                if let Some(expression) = self.body.expr_mut(body) {
                    expression.kind = FirExprKind::Block {
                        statements: rest.into(),
                        result,
                    };
                }
                body
            }
        };
        Ok(Some((
            FirLoopHeader::WithIndex(Box::new(FirWithIndexLoop {
                nested,
                index,
                destructure,
                components,
            })),
            remaining,
        )))
    }

    /// The destructuring a checked loop body opens with, when it reads the loop's `container`,
    /// with the body's statements and result.
    fn leading_destructure(
        &self,
        container: LocalValueId,
        body: FirExprId,
    ) -> Option<(FirStatementId, Box<[FirStatementId]>, Option<FirExprId>)> {
        let FirExprKind::Block { statements, result } = &self.body.expr(body)?.kind else {
            return None;
        };
        let destructure = *statements.first()?;
        let FirStatementKind::Destructure { initializer, .. } =
            &self.body.statement(destructure)?.kind
        else {
            return None;
        };
        matches!(
            self.body.expr(*initializer)?.kind,
            FirExprKind::ValueRead(value) if value == container
        )
        .then(|| (destructure, statements.clone(), *result))
    }

    /// The `IndexedValue` component each entry of the destructuring `source` reads
    /// (`gatherLoopVariableInfo`): `componentN` by position, and the `index` and `value`
    /// properties by the selected declaration. An entry that reads anything else, or that reads a
    /// component only to discard it, keeps the loop iterating `IndexedValue`s.
    fn indexed_value_components(
        &self,
        source: StmtId,
        destructure: FirStatementId,
    ) -> Option<Box<[Option<FirIndexedValueComponent>]>> {
        let FirStatementKind::Destructure { entries, .. } = &self.body.statement(destructure)?.kind
        else {
            return None;
        };
        let properties = self.file.destructuring.source_properties.get(&source.0);
        entries
            .iter()
            .enumerate()
            .map(|(position, entry)| match entry {
                FirDestructureEntry::Ignored {
                    component: None, ..
                } => Some(None),
                FirDestructureEntry::Ignored { .. } => None,
                FirDestructureEntry::Binding { .. } => {
                    let by_property = properties
                        .and_then(|properties| properties.get(position))
                        .is_some_and(Option::is_some);
                    if by_property {
                        self.indexed_value_property(source, position).map(Some)
                    } else {
                        match position {
                            0 => Some(Some(FirIndexedValueComponent::Index)),
                            1 => Some(Some(FirIndexedValueComponent::Value)),
                            _ => None,
                        }
                    }
                }
            })
            .collect()
    }

    /// The `IndexedValue` property a name-based entry's selected read is
    /// (`STDLIB_INDEXED_VALUE_GET_INDEX_NAME`, `STDLIB_INDEXED_VALUE_GET_VALUE_NAME`).
    fn indexed_value_property(
        &self,
        source: StmtId,
        position: usize,
    ) -> Option<FirIndexedValueComponent> {
        let ResolvedCall::Member(selected) = self
            .info
            .resolved_destructure_component(source, position)?
            .call
            .as_ref()
        else {
            return None;
        };
        let properties = self.info.indexed_value_properties()?;
        let property = selected.member.external_property_identity?;
        crate::trace_compiler!(
            "resolve",
            "withIndex component {position} reads {property:?} of {properties:?}",
        );
        if property == properties.index {
            Some(FirIndexedValueComponent::Index)
        } else if property == properties.value {
            Some(FirIndexedValueComponent::Value)
        } else {
            None
        }
    }

    /// A counted loop declares its element itself, as the plain value of its counter. An element
    /// binding the loop cannot declare that way (converted, or a `var`) keeps the loop iterating
    /// `IndexedValue`s.
    fn binds_element_as_counted(
        &self,
        destructure: FirStatementId,
        components: &[Option<FirIndexedValueComponent>],
    ) -> bool {
        let Some(FirStatementKind::Destructure { entries, .. }) = self
            .body
            .statement(destructure)
            .map(|statement| &statement.kind)
        else {
            return false;
        };
        entries
            .iter()
            .zip(components)
            .all(|(entry, component)| match entry {
                FirDestructureEntry::Binding {
                    mutable,
                    conversion,
                    ..
                } if *component == Some(FirIndexedValueComponent::Value) => {
                    !mutable && conversion.is_none()
                }
                _ => true,
            })
    }

    /// `NestedHeaderInfoBuilderForWithIndex`: the loop over the receiver of `withIndex()`, in the
    /// order of its handlers. A progression is counted, an array, a `String` or another
    /// `CharSequence` is indexed, and an `Iterable` or a `Sequence` is iterated through the
    /// `iterator()` resolution selected for the receiver. `declared_receiver` is the receiver type
    /// of the selected `withIndex()`.
    fn with_index_nested_header(
        &mut self,
        statement: StmtId,
        receiver_source: ExprId,
        receiver: FirExprId,
        element: LocalValueId,
        declared_receiver: Ty,
    ) -> Result<Option<FirLoopHeader>, BodyCheckFailure> {
        let span = self
            .file
            .stmt_spans
            .get(statement.0 as usize)
            .copied()
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let receiver_ty = self
            .info
            .semantic_ty(receiver_source)
            .platform_lower_bound();
        if receiver_ty.is_unsigned_array() {
            if let Some(element_ty) = receiver_ty.array_read_elem() {
                let element_ty = self.resolved_type(span, element_ty)?;
                let kind = match self.indexed_members(span, receiver_ty.non_null())? {
                    Some(indexing) => FirBuiltinIterableKind::UnsignedArray(Box::new(indexing)),
                    None => FirBuiltinIterableKind::Array,
                };
                return Ok(Some(FirLoopHeader::Iterable {
                    variable: element,
                    element_ty,
                    variable_ty: element_ty,
                    kind,
                    iterable: receiver,
                }));
            }
        }
        let indexed = receiver_ty
            .array_read_elem()
            .map(|element| (element, FirBuiltinIterableKind::Array))
            .or((receiver_ty == Ty::String).then_some((Ty::Char, FirBuiltinIterableKind::String)));
        if let Some((element_ty, kind)) = indexed {
            let element_ty = self.resolved_type(span, element_ty)?;
            return Ok(Some(FirLoopHeader::Iterable {
                variable: element,
                element_ty,
                variable_ty: element_ty,
                kind,
                iterable: receiver,
            }));
        }
        if declared_receiver.obj_internal() == Some(crate::types::wk::char_sequence()) {
            let element_ty = self.resolved_type(span, Ty::Char)?;
            return self
                .indexed_members(span, declared_receiver)?
                .map(|indexing| {
                    Ok(FirLoopHeader::Iterable {
                        variable: element,
                        element_ty,
                        variable_ty: element_ty,
                        kind: FirBuiltinIterableKind::CharSequence(Box::new(indexing)),
                        iterable: receiver,
                    })
                })
                .transpose();
        }
        let Some(mut protocol) = self.info.iterator_protocol(receiver_source).cloned() else {
            return Ok(None);
        };
        // The iterator specialization belongs to a plain loop over the iterable itself; this
        // loop's header is the `withIndex()` receiver's protocol.
        protocol.receiver_next = None;
        let element_ty = self.resolved_type(span, protocol.elem_ty)?;
        if let Some(header) = self.progression_loop_header(
            element,
            element_ty,
            element_ty,
            receiver_source,
            receiver,
        )? {
            return Ok(Some(header));
        }
        self.iterator_loop_header_from_protocol(statement, element, element_ty, receiver, &protocol)
            .map(Some)
    }

    /// The `size`/`length` and `get(Int)` resolution selected for indexing `receiver`. `None`
    /// keeps the enclosing loop form when the library declarations were not selected.
    pub(super) fn indexed_members(
        &self,
        span: crate::diag::Span,
        receiver: Ty,
    ) -> Result<Option<FirIndexedMembers>, BodyCheckFailure> {
        let Some(indexing) = self.info.indexed_members(receiver) else {
            return Ok(None);
        };
        let size = self.property_target_at(
            Some(span),
            None,
            Some(super::properties::ExternalPropertyTarget {
                declaring_receiver: None,
                property: indexing.size.property,
                receiver: Some(receiver),
                parameters: Vec::new(),
                result: indexing.size.ty,
                extension_receiver_parameter: None,

                metadata_constant_read: false,
                semantic_role: None,
            }),
            false,
            &[],
        )?;
        let get = self.selected_call_target(Some(span), Some(&indexing.get))?;
        Ok(Some(FirIndexedMembers {
            size,
            get: get.target,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{checked_function_body_with_platform, jvm_stdlib_semantics};
    use crate::fir::{FirExprKind, FirLoopHeader, FirStatementId, FirStatementKind};

    #[test]
    fn with_index_unwraps_synthetic_destructure_wrapper_from_loop_body() {
        let (body, _) = checked_function_body_with_platform(
            "// WITH_STDLIB\n\
             fun sum(xs: List<Int>): Int {\n\
                 var total = 0\n\
                 for ((i, v) in xs.withIndex()) {\n\
                     val z = i + v\n\
                     total += z\n\
                 }\n\
                 return total\n\
             }\n",
            "sum",
            jvm_stdlib_semantics(),
        );
        let loop_body = (0..body.statement_count())
            .find_map(|raw| {
                match body
                    .statement(FirStatementId::from_raw(raw as u32))
                    .map(|statement| &statement.kind)
                {
                    Some(FirStatementKind::Loop {
                        header: FirLoopHeader::WithIndex(_),
                        body,
                        ..
                    }) => Some(*body),
                    _ => None,
                }
            })
            .expect("withIndex loop in checked FIR");
        let Some(FirExprKind::Block { statements, .. }) =
            body.expr(loop_body).map(|expression| &expression.kind)
        else {
            panic!("withIndex loop body must be a block");
        };
        assert!(
            !statements.is_empty(),
            "stripping the synthetic destructure must unwrap the inner body block rather than leaving an empty wrapper"
        );
        let first_stmt = body.statement(statements[0]).expect("first statement");
        assert!(
            matches!(
                first_stmt.kind,
                FirStatementKind::Local { target, .. }
                    if body.debug_value_name(target) == Some("z")
            ),
            "loop body should start directly with inner `val z`"
        );
    }

    #[test]
    fn unsigned_array_loops_select_external_size_and_get_members() {
        use crate::fir::{FirBuiltinIterableKind, FirCallTarget, FirPropertyTarget};

        let (plain_body, _) = checked_function_body_with_platform(
            "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
             fun sumPlain(xs: UIntArray): UInt {\n\
                 var sum = 0u\n\
                 for (u in xs) {\n\
                     sum += u\n\
                 }\n\
                 return sum\n\
             }\n",
            "sumPlain",
            jvm_stdlib_semantics(),
        );
        let plain_loop = (0..plain_body.statement_count())
            .find_map(|raw| {
                match plain_body
                    .statement(FirStatementId::from_raw(raw as u32))
                    .map(|statement| &statement.kind)
                {
                    Some(FirStatementKind::Loop {
                        header:
                            FirLoopHeader::Iterable {
                                kind: FirBuiltinIterableKind::UnsignedArray(members),
                                ..
                            },
                        ..
                    }) => Some(members),
                    _ => None,
                }
            })
            .expect("plain UIntArray for loop should use UnsignedArray indexing");
        assert!(matches!(
            plain_loop.as_ref(),
            crate::fir::FirIndexedMembers {
                size: FirPropertyTarget::External { .. },
                get: FirCallTarget::External { .. },
            }
        ));

        let (with_index_body, _) = checked_function_body_with_platform(
            "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
             fun sumWithIndex(xs: UIntArray): UInt {\n\
                 var sum = 0u\n\
                 for ((i, u) in xs.withIndex()) {\n\
                     if (i >= 0) sum += u\n\
                 }\n\
                 return sum\n\
             }\n",
            "sumWithIndex",
            jvm_stdlib_semantics(),
        );
        let with_index_loop = (0..with_index_body.statement_count())
            .find_map(|raw| {
                match with_index_body
                    .statement(FirStatementId::from_raw(raw as u32))
                    .map(|statement| &statement.kind)
                {
                    Some(FirStatementKind::Loop {
                        header: FirLoopHeader::WithIndex(with_index),
                        ..
                    }) => match &with_index.nested {
                        FirLoopHeader::Iterable {
                            kind: FirBuiltinIterableKind::UnsignedArray(members),
                            ..
                        } => Some(members),
                        other => panic!("expected UnsignedArray nested header, got {other:?}"),
                    },
                    _ => None,
                }
            })
            .expect("withIndex UIntArray loop should use UnsignedArray indexing");
        assert!(matches!(
            with_index_loop.as_ref(),
            crate::fir::FirIndexedMembers {
                size: FirPropertyTarget::External { .. },
                get: FirCallTarget::External { .. },
            }
        ));
    }
}
