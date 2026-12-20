//! kotlinc's `WithIndexHandler`: a `for` loop that destructures the `IndexedValue`s of a
//! `withIndex()` call in its header iterates the call's receiver instead, and its destructuring
//! reads the index the loop counts and the element it reads.

use super::*;
use crate::fir::{
    FirBuiltinIterableKind, FirCharSequenceIndexing, FirConversionKind, FirDestructureEntry,
    FirExprKind, FirIndexedValueComponent, FirStatementId, FirStatementKind,
    FirUnsignedArrayIndexing, FirWithIndexLoop, LocalValueId,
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
        // `insert_extension_call` records the operand of every `withIndex()` selection; its
        // absence is an inconsistent checked file, not a receiver to guess from the declaration.
        let operand = self
            .info
            .with_index_operand(iterable)
            .map(Ty::platform_lower_bound)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingStableCallTarget))?;
        let receiver_source = crate::ast::explicit_call_receiver(self.file, iterable);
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
            operand,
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
        receiver_source: Option<ExprId>,
        operand: Ty,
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
        // An unsigned array is indexed through its own members, whatever spelling its receiver has.
        if operand.unsigned_array_ty().is_some() {
            let receiver_ty = operand;
            if let Some(indexing) = self.unsigned_array_indexing(span, receiver_ty)? {
                let element_ty = receiver_ty.array_read_elem().ok_or_else(|| {
                    self.failure(Some(span), BodyCheckFailureKind::MissingSourceSpan)
                })?;
                let element_ty = self.resolved_type(span, element_ty)?;
                return Ok(Some(FirLoopHeader::Iterable {
                    variable: element,
                    element_ty,
                    variable_ty: element_ty,
                    kind: FirBuiltinIterableKind::UnsignedArray(Box::new(indexing)),
                    iterable: receiver,
                }));
            }
        }
        let receiver_ty = operand;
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
                .char_sequence_indexing(span, declared_receiver)?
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
        let Some(receiver_source) = receiver_source else {
            return Ok(None);
        };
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

    /// The `length` and `get` of `kotlin.CharSequence` (`char_sequence`) resolution selected for
    /// indexing a `CharSequence`. `None` keeps the loop iterating `IndexedValue`s.
    pub(super) fn char_sequence_indexing(
        &self,
        span: crate::diag::Span,
        char_sequence: Ty,
    ) -> Result<Option<FirCharSequenceIndexing>, BodyCheckFailure> {
        let Some(indexing) = self.info.char_sequence_indexing() else {
            return Ok(None);
        };
        let length = self.property_target_at(
            Some(span),
            None,
            Some(super::properties::ExternalPropertyTarget {
                declaring_receiver: None,
                property: indexing.length.property,
                receiver: Some(char_sequence),
                parameters: Vec::new(),
                result: indexing.length.ty,
                extension_receiver_parameter: None,

                metadata_constant_read: false,
                semantic_role: None,
            }),
            false,
            &[],
        )?;
        let get = self.selected_call_target(Some(span), Some(&indexing.get))?;
        Ok(Some(FirCharSequenceIndexing {
            length,
            get: get.target,
        }))
    }

    /// The `size` and `get` of an unsigned array class (`iterable_ty`) selected for indexing an
    /// unsigned array loop. `None` when `iterable_ty` is not an unsigned array; an unsigned array
    /// whose members the resolver did not select was reported there and fails the body here.
    pub(super) fn unsigned_array_indexing(
        &self,
        span: crate::diag::Span,
        iterable_ty: Ty,
    ) -> Result<Option<FirUnsignedArrayIndexing>, BodyCheckFailure> {
        let Some(array_ty) = iterable_ty.unsigned_array_ty() else {
            return Ok(None);
        };
        let indexing = self.info.unsigned_array_indexing(array_ty).ok_or_else(|| {
            self.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
        })?;
        let size = self.property_target_at(
            Some(span),
            None,
            Some(super::properties::ExternalPropertyTarget {
                declaring_receiver: None,
                property: indexing.size.property,
                receiver: Some(array_ty),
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
        Ok(Some(FirUnsignedArrayIndexing {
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
}
