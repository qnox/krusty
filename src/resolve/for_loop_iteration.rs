//! What a `for` loop iterates through, as checked FIR consumes it: the iterator protocol, selected
//! as ordinary operator calls, for a `kotlin.ranges` progression the `first`, `last` and `step`
//! members kotlinc's `ForLoopsLowering` reads instead of iterating, and for a `CharSequence` the
//! `length` and `get` it indexes with.

use crate::ast::{ExprId, Stmt, StmtId};
use crate::diag::Span;
use crate::fir::{ExternalCallableId, ExternalPropertyId};
use crate::fx_hash::HashMap;
use crate::libraries::TypeEnhancement;
use crate::symbol_source::SymbolSource;
use crate::types::{wk, Ty};

use super::platform_value_narrowing::PlatformNarrowing;
use super::{
    operator_calls::{range_operator, OperatorCall, SelectedBuiltinOperatorAccess},
    scope::ScopeKind,
    Checker, CheckerScope, ForRangeIteratorTarget, IncDecSite, IteratorProtocolTarget,
};

/// The members of a `kotlin.ranges` progression class a counted loop reads, selected from the
/// class's own declarations. Only the class identity is compiler-known (`wk::progression_class`);
/// the element type is the selected `first`'s type.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressionPlan {
    pub class: wk::ProgressionClass,
    pub first: LoopMemberProperty,
    pub last: LoopMemberProperty,
    pub step: LoopMemberProperty,
    /// The comparison a counted loop over unsigned elements orders them with, the declaration
    /// [`super::range_runtime::unsigned_compare`] selects. `None` for a signed or `Char` element.
    pub compare: Option<RuntimeFunction>,
}

/// The progression facts a counted loop reads, keyed by progression class. A class's member plan
/// and the `getProgressionLastElement` overload a `step` over it needs are selected independently,
/// so a loop that never steps does not depend on the helper.
#[derive(Clone, Debug, Default)]
pub struct IterationPlans {
    members: HashMap<Ty, ProgressionPlan>,
    /// The overload a stepped progression of the class moves its `last` with
    /// (`getProgressionLastElementByReturnType`), over the element type, or `Int` for a `Char`
    /// progression.
    last_elements: HashMap<Ty, RuntimeFunction>,
    /// The `IllegalArgumentException(String)` constructor a stepped counted loop throws with when
    /// its step is not positive (`HeaderInfoBuilder`'s `checkStepIsPositive`), selected once.
    step_failure: Option<RuntimeConstruction>,
    /// The own size and `get(Int)` members of each receiver class a loop indexes
    /// (`kotlin.CharSequence`, each unsigned array class), selected once per class.
    indexed_members: HashMap<Ty, IndexedMemberPlan>,
    /// The `index` and `value` properties of `kotlin.collections.IndexedValue`, selected once a
    /// loop destructures a `withIndex()` call.
    indexed_value: Option<IndexedValueProperties>,
    /// The size member each `indices` read is bounded with, keyed by the read, for a counted loop
    /// over it or membership in it.
    indices: HashMap<ExprId, IndicesSize>,
    /// The checked type of the operand each `withIndex()` call was selected on, including an
    /// implicit receiver: the selected declaration receives it as `Iterable<T>` or another view.
    with_index_operands: HashMap<ExprId, Ty>,
}

/// The member kotlinc's `IndicesHandler` bounds a loop over `receiver.indices` with, selected on
/// the class the `indices` declaration receives (`view`): `Collection.size`,
/// `CharSequence.length` or the array's `size`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicesSize {
    pub view: Ty,
    pub size: LoopMemberProperty,
}

/// The properties a name-based destructuring entry of a `withIndex()` loop may read
/// (`STDLIB_INDEXED_VALUE_GET_INDEX_NAME`, `STDLIB_INDEXED_VALUE_GET_VALUE_NAME`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndexedValueProperties {
    pub index: ExternalPropertyId,
    pub value: ExternalPropertyId,
}

/// The members kotlinc's `IndexedGetIterationHandler` and `CharSequenceIterationHandler` index a
/// receiver with: the property that bounds the index (`length` of `kotlin.CharSequence`, `size` of
/// an unsigned array class) and the `get(Int)` that reads each element, both declared by the
/// indexed class itself whatever the receiver's own class.
#[derive(Clone, Debug)]
pub struct IndexedMemberPlan {
    pub size: LoopMemberProperty,
    pub get: Box<super::ResolvedCall>,
}

fn iterator_protocol_indexes_char_sequence(protocol: &IteratorProtocolTarget) -> bool {
    matches!(
        protocol.iterator.call.as_ref(),
        super::ResolvedCall::Extension(call)
            if call.callable.semantic_role
                == Some(crate::types::SemanticCallRole::KotlinCharSequenceIterator)
    )
}

impl IterationPlans {
    /// The selected `first`, `last` and `step` of progression class `class`.
    pub fn plan(&self, class: Ty) -> Option<&ProgressionPlan> {
        self.members.get(&class)
    }

    /// The `getProgressionLastElement` overload a `step` over progression class `class` calls.
    pub fn last_element(&self, class: Ty) -> Option<&RuntimeFunction> {
        self.last_elements.get(&class)
    }

    /// The constructor a stepped counted loop throws its non-positive-step failure with.
    pub fn step_failure(&self) -> Option<&RuntimeConstruction> {
        self.step_failure.as_ref()
    }

    /// The selected size and `get` members of the indexed class `receiver`.
    pub fn indexed_members(&self, receiver: Ty) -> Option<&IndexedMemberPlan> {
        self.indexed_members.get(&receiver)
    }

    /// The operand type `withIndex()` call `call` was selected on.
    pub fn with_index_operand(&self, call: ExprId) -> Option<Ty> {
        self.with_index_operands.get(&call).copied()
    }

    /// The selected `IndexedValue.index` and `IndexedValue.value`.
    pub fn indexed_value(&self) -> Option<IndexedValueProperties> {
        self.indexed_value
    }
}

impl super::TypeInfo {
    pub fn progression_plan(&self, class: Ty) -> Option<&ProgressionPlan> {
        self.iteration_plans.plan(class)
    }

    pub fn progression_last_element(&self, class: Ty) -> Option<&RuntimeFunction> {
        self.iteration_plans.last_element(class)
    }

    pub fn progression_step_failure(&self) -> Option<&RuntimeConstruction> {
        self.iteration_plans.step_failure()
    }

    /// The selected size and `get` members of the indexed class `receiver`
    /// (`kotlin.CharSequence` or an unsigned array class).
    pub fn indexed_members(&self, receiver: Ty) -> Option<&IndexedMemberPlan> {
        self.iteration_plans.indexed_members(receiver)
    }

    /// The operand type `withIndex()` call `call` was selected on.
    pub fn with_index_operand(&self, call: ExprId) -> Option<Ty> {
        self.iteration_plans.with_index_operand(call)
    }

    /// Whether the iterable's selected iterator is the standard `CharSequence.iterator`
    /// declaration. The role is attached by the provider after checking the declaration's full
    /// signature; no receiver name or subtype test is repeated during checked FIR construction.
    pub fn indexes_char_sequence(&self, iterable: ExprId) -> bool {
        matches!(
            self.iterator_protocols.get(&iterable),
            Some(protocol) if iterator_protocol_indexes_char_sequence(protocol)
        )
    }

    pub fn indexed_value_properties(&self) -> Option<IndexedValueProperties> {
        self.iteration_plans.indexed_value()
    }

    /// The size member the `indices` read `read` is bounded with.
    pub fn indices_size(&self, read: ExprId) -> Option<IndicesSize> {
        self.iteration_plans.indices.get(&read).copied()
    }
}

/// Where a loop's `iterator()` and `next()` results carry kotlinc's `EnhancedNullability`, as their
/// declared results substitute the iterable's marks (`hashMap.entries` iterates marked entries).
#[derive(Clone, Debug, Default)]
pub struct ProtocolEnhancement {
    pub iterator: TypeEnhancement,
    pub element: TypeEnhancement,
}

/// A stdlib function a counted loop calls on its own, selected from the provider's declarations.
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeFunction {
    pub function: ExternalCallableId,
    pub parameters: Box<[Ty]>,
    pub result: Ty,
}

/// A stdlib constructor a counted loop calls on its own, selected from the provider's
/// declarations. `classifier` is the class the selected constructor declaration belongs to (the
/// typealias's expansion where the stdlib declares the name as one).
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeConstruction {
    pub classifier: crate::types::TypeName,
    pub constructor: ExternalCallableId,
    pub parameters: Box<[Ty]>,
}

/// A selected member property a counted loop reads on a receiver of the declaring class.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopMemberProperty {
    pub property: ExternalPropertyId,
    /// The selected property's type on the progression receiver.
    pub ty: Ty,
}

use super::selected_external_members::{SelectedExternal, SelectsExternalMembers};

impl SelectsExternalMembers for LoopMemberProperty {
    fn selected_external_members(&self, record: &mut dyn FnMut(SelectedExternal)) {
        record(SelectedExternal::Property(self.property));
    }
}

impl SelectsExternalMembers for ProgressionPlan {
    fn selected_external_members(&self, record: &mut dyn FnMut(SelectedExternal)) {
        for property in [&self.first, &self.last, &self.step] {
            property.selected_external_members(record);
        }
    }
}

impl SelectsExternalMembers for IndicesSize {
    fn selected_external_members(&self, record: &mut dyn FnMut(SelectedExternal)) {
        self.size.selected_external_members(record);
    }
}

impl SelectsExternalMembers for IndexedValueProperties {
    fn selected_external_members(&self, record: &mut dyn FnMut(SelectedExternal)) {
        record(SelectedExternal::Property(self.index));
        record(SelectedExternal::Property(self.value));
    }
}

impl SelectsExternalMembers for IndexedMemberPlan {
    fn selected_external_members(&self, record: &mut dyn FnMut(SelectedExternal)) {
        self.size.selected_external_members(record);
        self.get.selected_external_members(record);
    }
}

impl Checker<'_> {
    /// Report a diagnostic about a `for` loop's iteration protocol at `span`.
    fn report_loop_error(&mut self, span: Span, message: String) {
        self.diags.error(span, message);
    }

    /// Publish the extension call selected for `call` on an operand of type `operand`; a
    /// `withIndex()` keeps that operand, which its declared receiver no longer names.
    pub(super) fn insert_extension_call(
        &mut self,
        call: ExprId,
        resolved: super::ResolvedExtensionCall,
        operand: Ty,
    ) {
        if resolved.callable.compiler_intrinsic
            == Some(crate::libraries::CompilerIntrinsic::WithIndex)
        {
            self.iteration_plans
                .with_index_operands
                .insert(call, operand);
        }
        self.resolved_calls
            .insert(call, super::ResolvedCall::Extension(Box::new(resolved)));
    }

    pub(super) fn stmt_for(&mut self, scope: &CheckerScope<'_>, statement: StmtId) {
        let Stmt::For {
            name,
            range,
            body,
            label,
            ..
        } = self.file.stmt(statement).clone()
        else {
            unreachable!("a counted loop statement")
        };
        let st = self.expr(scope, range.start);
        let et = self.expr(scope, range.end);
        let semantic_st = self.builtin_operator_operand(scope, st);
        let semantic_et = self.builtin_operator_operand(scope, et);
        let convention = range_operator(range.kind);
        self.resolved_stmt_operator_calls
            .remove(&(statement, convention.key));
        self.resolved_stmt_builtin_operator_accesses
            .remove(&(statement, convention.key));
        // The counter type is the (uniform) bound type — `Int`, but also `Long` and the
        // unsigned `UInt`/`ULong` (whose loop the backend emits with unsigned comparison).
        // A `Byte`/`Short` range widens to an `IntRange` (kotlinc's `Short.rangeTo(Short): IntRange`),
        // so the counter is `Int` and the bounds coerce up — exactly like a range *value*.
        let counter = if st == Ty::Nothing {
            semantic_et.range_counter_type()
        } else if et == Ty::Nothing {
            semantic_st.range_counter_type()
        } else {
            Ty::range_counter_type_for(semantic_st, semantic_et)
        };
        let elem = if let Some(counter) = counter {
            // The loop counts over a range class's selected members and helpers.
            self.record_progression_plans();
            let span = self.file.stmt_spans[statement.0 as usize];
            if let Some((_, selected)) = self.resolve_operator_call(OperatorCall {
                scope,
                site: range.start,
                receiver: st,
                operand: Some(range.start),
                name: convention.name,
                arg_tys: &[et],
                arg_exprs: &[range.end],
                span,
                expected_result: None,
            }) {
                if let Some(access) = SelectedBuiltinOperatorAccess::selected(&selected) {
                    self.resolved_stmt_builtin_operator_accesses
                        .insert((statement, convention.key), access);
                }
            }
            counter
        } else {
            let span = self.file.stmt_spans[statement.0 as usize];
            match self.resolve_operator_call(OperatorCall {
                scope,
                site: range.start,
                receiver: st,
                operand: Some(range.start),
                name: convention.name,
                arg_tys: &[et],
                arg_exprs: &[range.end],
                span,
                expected_result: None,
            }) {
                Some((range_ty, range_call)) if range_ty != Ty::Error => {
                    match self.iterator_protocol_target(
                        scope,
                        Some(statement),
                        range_ty,
                        span,
                        true,
                    ) {
                        Ok(Some(protocol)) => {
                            let elem = protocol.elem_ty;
                            self.resolved_stmt_operator_calls
                                .insert((statement, convention.key), range_call.clone());
                            self.resolved_stmt_operator_arg_slots
                                .insert((statement, convention.key), vec![Some(range.end)]);
                            self.for_range_iterator_protocols.insert(
                                statement,
                                ForRangeIteratorTarget {
                                    range: Box::new(range_call),
                                    protocol,
                                },
                            );
                            elem
                        }
                        Ok(None) => {
                            self.report_loop_error(
                                span,
                                format!(
                                    "krusty: 'for' over '{}' is not supported (missing iterator convention)",
                                    range_ty.source_name()
                                ),
                            );
                            Ty::Error
                        }
                        Err(()) => Ty::Error,
                    }
                }
                Some(_) => Ty::Error,
                None => {
                    self.report_loop_error(
                        span,
                        format!(
                            "operator '{}' cannot be applied to '{}' and '{}'",
                            convention.name,
                            st.source_name(),
                            et.source_name()
                        ),
                    );
                    Ty::Error
                }
            }
        };
        let variable_ty = self.resolve_loop_variable_type(scope, statement, elem);
        let body_scope = scope.child(ScopeKind::Block);
        let scope = &body_scope;
        self.declare_loop_variable(scope, &name, variable_ty, true);
        self.record_lexical_declaration(
            scope,
            &name,
            super::lexical_bindings::LexicalValueRole::Statement {
                declaration: self.file.stmt_spans[statement.0 as usize],
                slot: 0,
            },
        ); // mutated by the lowering
        self.check_loop_body(scope, body, &label);
    }

    pub(super) fn stmt_for_each(&mut self, scope: &CheckerScope<'_>, statement: StmtId) {
        let Stmt::ForEach {
            name,
            iterable,
            body,
            label,
            ..
        } = self.file.stmt(statement).clone()
        else {
            unreachable!("an iterating loop statement")
        };
        let it = self.expr(scope, iterable);
        self.record_iteration_plans(scope, statement, iterable);
        // Java collection accessors yield flexible platform types (`Set<E>!`). A `for` loop is a
        // value-consuming operation, so it selects the non-null lower bound exactly as a member call
        // would; source `Set<E>?` remains nullable and is still rejected.
        let iteration_ty = it.platform_lower_bound();
        if let Some(array_ty) = iteration_ty.unsigned_array_ty() {
            self.record_unsigned_array_indexing(self.span(iterable), array_ty);
        }
        // An array element type covers primitive arrays and a boxed `Array<T>`
        // (`Obj("kotlin/Array", [T])`) — iterate either as an array. The variable is a read of
        // that element: `Array<out T>` and `Array<*>` yield `T`, not the projection wrapper.
        let elem = if let Some(element) = iteration_ty.array_read_elem() {
            element
        } else if iteration_ty == Ty::String {
            Ty::Char // iterating a String yields its chars
        } else if iteration_ty == Ty::Error {
            Ty::Error
        } else {
            match self.record_iterator_protocol(scope, Some(statement), iterable, iteration_ty) {
                Ok(Some(elem)) => elem,
                Ok(None) => {
                    self.report_loop_error(self.span(iterable), format!("krusty: 'for' over '{}' is not supported (only arrays, String, and Iterables)", it.source_name()));
                    Ty::Error
                }
                Err(()) => Ty::Error,
            }
        };
        // kotlinc checks an unchecked Java source where the loop stores it: an indexed array or
        // `String`, or the receiver of an extension `iterator()` that rejects `null`. A member
        // `iterator()` is a plain dispatch and is not checked.
        if iteration_ty.array_read_elem().is_some() || iteration_ty == Ty::String {
            self.guard_platform_value(iteration_ty, iterable, PlatformNarrowing::Argument);
        } else if let Some(call) = self.iterator_call(iterable) {
            self.narrow_operator_receiver(iterable, &call);
        }
        let variable_ty = self.resolve_loop_variable_type(scope, statement, elem);
        let body_scope = scope.child(ScopeKind::Block);
        let scope = &body_scope;
        let flow_identity = self.declare_loop_variable(scope, &name, variable_ty, false);
        self.record_lexical_declaration(
            scope,
            &name,
            super::lexical_bindings::LexicalValueRole::Statement {
                declaration: self.file.stmt_spans[statement.0 as usize],
                slot: 0,
            },
        );
        if !self.loop_variable_is_annotated(statement) {
            self.record_enhanced_loop_variable(flow_identity, iterable, elem);
        }
        self.check_loop_body(scope, body, &label);
    }

    /// The type a `for` statement's variable declares (`for (i: Int? in xs)`), if it writes one.
    fn loop_variable_annotation(&self, statement: StmtId) -> Option<crate::ast::TypeRef> {
        match self.file.stmt(statement) {
            Stmt::For { ty, .. } | Stmt::ForEach { ty, .. } => ty.clone(),
            _ => None,
        }
    }

    fn loop_variable_name_span(&self, statement: StmtId) -> Span {
        match self.file.stmt(statement) {
            Stmt::For { name_span, .. } | Stmt::ForEach { name_span, .. } => *name_span,
            _ => self.file.stmt_spans[statement.0 as usize],
        }
    }

    fn loop_variable_is_annotated(&self, statement: StmtId) -> bool {
        self.loop_variable_annotation(statement).is_some()
    }

    fn resolve_loop_variable_type(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        elem: Ty,
    ) -> Ty {
        let Some(annotation) = self.loop_variable_annotation(statement) else {
            return elem;
        };
        let declared = self.type_ref_ty(scope, &annotation);
        if declared == Ty::Error {
            self.report_unresolved_type_ref(&annotation);
            return Ty::Error;
        }
        let name_span = self.loop_variable_name_span(statement);
        self.expect_assignable(declared, elem, name_span, "loop variable");
        declared
    }

    /// A source `for` variable is an immutable local property. The counted-loop lowering mutates
    /// its slot internally, but both loop paths retain the same source-level property provenance.
    fn declare_loop_variable(
        &mut self,
        scope: &CheckerScope<'_>,
        name: &str,
        ty: Ty,
        lowering_mutates: bool,
    ) -> u32 {
        let flow_identity = self.declare(scope, name, ty, lowering_mutates);
        self.local_properties.record(flow_identity, false);
        flow_identity
    }

    pub(super) fn iterator_protocol_target(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: Option<StmtId>,
        iterable_ty: Ty,
        span: Span,
        diagnose: bool,
    ) -> Result<Option<IteratorProtocolTarget>, ()> {
        let Some(iterator) = self.zero_arg_operator_call(
            scope,
            statement.map(IncDecSite::Statement),
            iterable_ty,
            "iterator",
            span,
            diagnose.then_some(span),
        )?
        else {
            return Ok(None);
        };
        let iter_ty = iterator.ret();
        let Some(has_next) = self.zero_arg_operator_call(
            scope,
            statement.map(IncDecSite::Statement),
            iter_ty,
            "hasNext",
            span,
            diagnose.then_some(span),
        )?
        else {
            return Ok(None);
        };
        if has_next.ret() != Ty::Boolean {
            if diagnose {
                self.report_loop_error(
                    span,
                    format!(
                        "the 'iterator().hasNext()' function of the loop range must return \
                         'Boolean', but returns '{}'.",
                        has_next.ret().source_name()
                    ),
                );
            }
            return Err(());
        }
        let Some(next) = self.zero_arg_operator_call(
            scope,
            statement.map(IncDecSite::Statement),
            iter_ty,
            "next",
            span,
            diagnose.then_some(span),
        )?
        else {
            return Ok(None);
        };
        let elem_ty = next.ret();
        let receiver_next = self.receiver_iterator_next(scope, statement, iterable_ty, &iterator);
        Ok(Some(IteratorProtocolTarget {
            iterator: Box::new(iterator),
            has_next: Box::new(has_next),
            next: Box::new(next),
            receiver_next: receiver_next.map(Box::new),
            iter_ty,
            elem_ty,
            enhancement: ProtocolEnhancement::default(),
        }))
    }

    /// kotlinc's `specializeIteratorIfPossible`: a loop whose selected `iterator()` is the
    /// identity `Iterator<T>.iterator()` over a class or interface that is a strict subtype of
    /// `Iterator` iterates the receiver through that classifier's own `next()`, so a more specific
    /// method than `Iterator.next` is called. The member is the classifier's only `next` taking
    /// no arguments; without exactly one, the loop keeps the protocol as selected.
    fn receiver_iterator_next(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: Option<StmtId>,
        iterable_ty: Ty,
        iterator: &super::ResolvedOperatorCall,
    ) -> Option<super::ResolvedOperatorCall> {
        let identity = matches!(
            iterator.call.as_ref(),
            super::ResolvedCall::Extension(call)
                if call.callable.semantic_role
                    == Some(crate::types::SemanticCallRole::KotlinIteratorIdentity)
        );
        let (class, _) = iterable_ty.obj_parts()?;
        if !identity || class == wk::iterator() {
            return None;
        }
        self.zero_arg_member_operator_call(
            scope,
            statement.map(IncDecSite::Statement),
            iterable_ty,
            "next",
        )
    }

    pub(super) fn record_iterator_protocol(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: Option<StmtId>,
        iterable: ExprId,
        iterable_ty: Ty,
    ) -> Result<Option<Ty>, ()> {
        let diagnose = statement.is_some();
        // `iterator()` is a member call on the iterable: a smart-cast value dispatches it through
        // the constituent of its intersection that a call `iterable.iterator()` would.
        let iterable_ty = match self.flow_intersection_member_receiver(scope, iterable, "iterator")
        {
            Some(projected) => self.project_receiver_view(iterable, projected),
            None => iterable_ty,
        };
        let Some(mut target) = self.iterator_protocol_target(
            scope,
            statement,
            iterable_ty,
            self.span(iterable),
            diagnose,
        )?
        else {
            return Ok(None);
        };
        let iterable_marks = self.value_enhancement(iterable);
        // Neither convention takes arguments: an extension's type parameters, as of
        // `Map<K, V>.iterator()`, are inferred from the receiver alone.
        let none = super::SelectedArgumentCommitment::default();
        let iterator = self.call_result_enhancement(
            &target.iterator,
            Some((iterable_ty, iterable_marks)),
            Some(&none),
        );
        let element = self.call_result_enhancement(
            &target.next,
            Some((target.iter_ty, iterator.clone())),
            Some(&none),
        );
        if iterator_protocol_indexes_char_sequence(&target) {
            self.record_char_sequence_indexing(Ty::obj_name(wk::char_sequence()));
        }
        target.enhancement = ProtocolEnhancement { iterator, element };
        if let Some(element) = self.intersection_iteration_element(scope, iterable) {
            target.elem_ty = element;
        }
        let elem = target.elem_ty;
        self.iterator_protocols.insert(iterable, target);
        Ok(Some(elem))
    }

    fn iterator_call(&self, iterable: ExprId) -> Option<super::ResolvedCall> {
        self.iterator_protocols
            .get(&iterable)
            .map(|target| target.iterator.call.as_ref().clone())
    }

    /// What a `for (… in iterable)` loop may iterate through besides the iterable's own iterator:
    /// the members of a progression, and the receiver of a destructured `withIndex()`.
    pub(super) fn record_iteration_plans(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        iterable: ExprId,
    ) {
        self.record_progression_plans();
        self.record_with_index_iteration(scope, statement, iterable);
    }

    /// Publish the selected extension property read `expression`. kotlinc's `IndicesHandler`
    /// counts a loop over an `indices` read, and compares membership in one, from 0 to the
    /// receiver's size: select that size on the class the `indices` declaration receives.
    pub(super) fn record_extension_property_get(
        &mut self,
        expression: ExprId,
        access: Box<super::ResolvedPropertyAccess>,
    ) {
        let size = self.indices_size_plan(&access);
        self.expr_lowers.insert(
            expression,
            super::ExprLowering::ExtensionPropertyGet { access },
        );
        match size {
            Some(size) => {
                self.selected_external_members.record(&size);
                self.iteration_plans.indices.insert(expression, size)
            }
            None => self.iteration_plans.indices.remove(&expression),
        };
    }

    fn indices_size_plan(&self, access: &super::ResolvedPropertyAccess) -> Option<IndicesSize> {
        let crate::libraries::CompilerIntrinsic::Indices(kind) =
            access.property.getter.compiler_intrinsic?
        else {
            return None;
        };
        let view = access.property.receiver?;
        let name = kind.bound_property();
        let size = self
            .resolver()
            .select_member_property(view, name)
            .and_then(|selected| {
                Some(LoopMemberProperty {
                    property: selected.property?.getter.external_property_identity?,
                    ty: selected.ty,
                })
            })
            .filter(|size| size.ty == Ty::Int)?;
        crate::trace_compiler!("resolve", "indices read on {view:?} bounded by {size:?}");
        Some(IndicesSize { view, size })
    }

    /// kotlinc's `WithIndexHandler` iterates the receiver of a `withIndex()` call whose
    /// `IndexedValue` the loop destructures in its header. An `Iterable` or a `Sequence` receiver
    /// is iterated through the `iterator()` of the class the declaration receives it as
    /// (`DefaultIterableHandler`, `DefaultSequenceHandler`), selected here on that receiver type
    /// and recorded for the receiver expression.
    fn record_with_index_iteration(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        iterable: ExprId,
    ) {
        if !self.file.destructuring.loops.contains_key(&statement) {
            return;
        }
        let Some(super::ResolvedCall::Extension(call)) = self.resolved_calls.get(&iterable) else {
            return;
        };
        if call.callable.compiler_intrinsic != Some(crate::libraries::CompilerIntrinsic::WithIndex)
        {
            return;
        }
        let receiver_ty = call.receiver;
        let operand = self.iteration_plans.with_index_operand(iterable);
        self.record_indexed_value_properties();
        // The operand the call was selected on: an unsigned array is a `Collection`, so the
        // selected declaration receives it as `Iterable<T>` and only the operand keeps its class.
        if let Some(array_ty) = operand
            .map(Ty::platform_lower_bound)
            .and_then(Ty::unsigned_array_ty)
        {
            self.record_unsigned_array_indexing(self.span(iterable), array_ty);
            return;
        }
        let class = receiver_ty.obj_internal();
        if class == Some(wk::char_sequence()) {
            self.record_char_sequence_indexing(receiver_ty);
            return;
        }
        if class != Some(wk::iterable()) && class != Some(wk::sequence()) {
            return;
        }
        let Some(receiver) = crate::ast::explicit_call_receiver(self.file, iterable) else {
            return;
        };
        crate::trace_compiler!(
            "resolve",
            "withIndex loop receiver {receiver:?} iterated as {receiver_ty:?}",
        );
        if let Ok(Some(target)) =
            self.iterator_protocol_target(scope, None, receiver_ty, self.span(receiver), false)
        {
            self.iterator_protocols.insert(receiver, target);
        }
    }

    /// Select `index` and `value` on `kotlin.collections.IndexedValue`, once per checked file, so a
    /// name-based entry is matched by the property its read selected rather than by spelling.
    fn record_indexed_value_properties(&mut self) {
        if self.iteration_plans.indexed_value.is_some() {
            return;
        }
        let indexed_value = Ty::obj_name(wk::indexed_value());
        let resolver = self.resolver();
        let property = |name| {
            resolver
                .select_member_property(indexed_value, name)?
                .property?
                .getter
                .external_property_identity
        };
        if let (Some(index), Some(value)) = (
            property(wk::INDEXED_VALUE_INDEX),
            property(wk::INDEXED_VALUE_VALUE),
        ) {
            let properties = IndexedValueProperties { index, value };
            self.selected_external_members.record(&properties);
            self.iteration_plans.indexed_value = Some(properties);
        }
    }

    /// Select `length` and `get(Int)` on `kotlin.CharSequence` (`char_sequence`), once per checked
    /// file: the declarations kotlinc's `CharSequenceIterationHandler` takes from the class itself.
    /// A family that selects no single member leaves the loop iterating `IndexedValue`s.
    fn record_char_sequence_indexing(&mut self, char_sequence: Ty) {
        if self
            .iteration_plans
            .indexed_members
            .contains_key(&char_sequence)
        {
            return;
        }
        let Some(plan) =
            self.indexed_member_plan(char_sequence, wk::CHAR_SEQUENCE_LENGTH, Ty::Char)
        else {
            return;
        };
        crate::trace_compiler!("resolve", "CharSequence indexed through {plan:?}");
        self.selected_external_members.record(&plan);
        self.iteration_plans
            .indexed_members
            .insert(char_sequence, plan);
    }

    /// Select `size` and `get(Int)` on unsigned array class `array_ty`, once per checked file,
    /// matching kotlinc's `IndexedGetIterationHandler` for `UByteArray`/`UShortArray`/`UIntArray`/
    /// `ULongArray`. An unsigned array class whose own members cannot be selected is a classpath
    /// without its standard library declarations, which is reported at the loop.
    fn record_unsigned_array_indexing(&mut self, span: Span, array_ty: Ty) {
        if self.iteration_plans.indexed_members.contains_key(&array_ty) {
            return;
        }
        let selected = array_ty.array_elem().and_then(|element| {
            self.indexed_member_plan(array_ty, "size", element)
                .filter(|plan| {
                    !matches!(
                        plan.get.as_ref(),
                        super::ResolvedCall::Member(resolved) if resolved.member.external_identity.is_none()
                    )
                })
        });
        let Some(plan) = selected else {
            self.report_loop_error(
                span,
                format!(
                    "krusty: 'for' over '{}' needs its `size` property and `get(Int)` operator, \
                     which the classpath does not declare",
                    array_ty.source_name()
                ),
            );
            return;
        };
        crate::trace_compiler!(
            "resolve",
            "Unsigned array {array_ty:?} indexed through {plan:?}"
        );
        self.selected_external_members.record(&plan);
        self.iteration_plans.indexed_members.insert(array_ty, plan);
    }

    /// The `Int` property `size_name` and the `get(Int): element` member `receiver` declares.
    fn indexed_member_plan(
        &self,
        receiver: Ty,
        size_name: &str,
        element: Ty,
    ) -> Option<IndexedMemberPlan> {
        let size = self
            .resolver()
            .select_member_property(receiver, size_name)
            .and_then(|selected| {
                Some(LoopMemberProperty {
                    property: selected.property?.getter.external_property_identity?,
                    ty: selected.ty,
                })
            })
            .filter(|size| size.ty == Ty::Int)?;
        let get = self.indexed_get(receiver, element)?;
        Some(IndexedMemberPlan {
            size,
            get: Box::new(get),
        })
    }

    /// The member `operator fun get(index: Int)` of `receiver` returning `expected_element`,
    /// selected among the class's members by ordinary overload selection over an `Int` argument.
    fn indexed_get(&self, receiver: Ty, expected_element: Ty) -> Option<super::ResolvedCall> {
        let name = wk::INDEXED_GET;
        let (mut functions, _) = self.stable_receiver_callables(receiver, name).into_parts();
        functions
            .overloads
            .retain(|candidate| candidate.kind == crate::libraries::FnKind::Member);
        let callables = crate::libraries::Callables::Functions(functions);
        let crate::symbol_resolver::CandidateSelection::Selected((selected, params, ret)) = self
            .resolver()
            .select_receiver_function_with_params_tracking(
                receiver,
                name,
                crate::symbol_resolver::FamilyArguments::Shared(&[
                    crate::symbol_resolver::CallArgKind::Typed(Ty::Int),
                ]),
                &[],
                &callables,
                None,
            )
        else {
            return None;
        };
        if !selected.flags.operator || selected.context_count != 0 || ret != expected_element {
            return None;
        }
        let mut member = selected.member_with_return(ret);
        member.params = params;
        Some(super::ResolvedCall::Member(
            crate::symbol_resolver::ResolvedMember {
                actualized_expect_member: false,
                receiver,
                declaring_receiver: None,
                physical_params: selected.callable.physical_params.to_vec(),
                context_args: Vec::new(),
                ret,
                member,
                projected_return_hazard: selected.projected_return_hazard,
                suspend: selected.flags.suspend,
                origin: selected.callable.origin.clone(),
            },
        ))
    }

    /// Select the member plan of every well-known progression class, once per checked file. A
    /// counted loop may read any of them: its iterable's own class, a class `step`/`reversed` is
    /// applied to, or the most precise class of a `val` it reads, whatever type the iterable
    /// expression itself was given (`break downTo 1u` is typed `Nothing`).
    pub(super) fn record_progression_plans(&mut self) {
        if self.iteration_plans.step_failure.is_none() {
            self.iteration_plans.step_failure = self.progression_step_failure();
        }
        for class in wk::progression_classes() {
            self.record_progression_plan(Ty::obj_name(class));
        }
    }

    /// Select `first`, `last` and `step` on a `kotlin.ranges` progression class, once per class.
    /// A member the class's declarations do not publish leaves the class without a plan, and a
    /// counted loop that needs one is then rejected by the checker rather than iterated.
    fn record_progression_plan(&mut self, ty: Ty) {
        let ty = ty.platform_lower_bound().non_null();
        if !ty.type_args().is_empty() || self.iteration_plans.members.contains_key(&ty) {
            return;
        }
        let Some(class) = ty.obj_internal().and_then(wk::progression_class) else {
            return;
        };
        let resolver = self.resolver();
        let member = |name| {
            let selected = resolver.select_member_property(ty, name)?;
            Some(LoopMemberProperty {
                property: selected.property?.getter.external_property_identity?,
                ty: selected.ty,
            })
        };
        let (Some(first), Some(last), Some(step)) =
            (member("first"), member("last"), member("step"))
        else {
            return;
        };
        let element = if first.ty == Ty::Char {
            step.ty
        } else {
            first.ty
        };
        if let Some(last_element) = self.progression_last_element(element, step.ty) {
            self.iteration_plans.last_elements.insert(ty, last_element);
        }
        let compare = if first.ty.is_unsigned() {
            match self.unsigned_loop_compare(first.ty) {
                Some(compare) => Some(compare),
                None => return,
            }
        } else {
            None
        };
        let plan = ProgressionPlan {
            class,
            first,
            last,
            step,
            compare,
        };
        self.selected_external_members.record(&plan);
        self.iteration_plans.members.insert(ty, plan);
    }

    /// The `kotlin.internal.getProgressionLastElement` overload a counted loop calls with
    /// `(first, last, step)` of `element`, `element` and the progression's `step` type, selected by
    /// the ordinary top-level overload selector. It must return `element`.
    fn progression_last_element(&self, element: Ty, step: Ty) -> Option<RuntimeFunction> {
        let function = self.select_runtime_function(
            wk::kotlin_internal_package(),
            wk::PROGRESSION_LAST_ELEMENT,
            &[element, element, step],
        )?;
        (function.result == element).then_some(function)
    }

    /// The `kotlin.IllegalArgumentException(String)` constructor a stepped counted loop throws
    /// with, selected by the ordinary constructor overload selector on the classifier the name
    /// denotes in the stdlib (a typealias's expansion on the JVM).
    fn progression_step_failure(&self) -> Option<RuntimeConstruction> {
        let source = self.fed_source();
        let (namespace, name) = crate::symbol_source::SymbolNamespace::classifier_key(
            crate::libraries::RuntimeExceptionKind::IllegalArgument.classifier(),
        );
        let record = source.classifier_symbols(namespace, name);
        let (classifier_name, classifier) = (record.classifier_name?, record.classifier.clone()?);
        let selected = crate::symbol_resolver::select_constructor_declaration_from_type(
            self.libraries,
            &source,
            &classifier,
            &[crate::symbol_resolver::CallArgKind::Typed(Ty::String)],
        )?;
        Some(RuntimeConstruction {
            classifier: classifier_name,
            constructor: selected.external_identity?,
            parameters: selected.params.into_boxed_slice(),
        })
    }

    /// The comparison a counted loop orders two `element` values with: the selection range
    /// membership uses too ([`super::range_runtime::unsigned_compare`]).
    pub(super) fn unsigned_loop_compare(&self, element: Ty) -> Option<RuntimeFunction> {
        let selected = super::range_runtime::unsigned_compare(&self.fed_source(), element)?;
        Some(RuntimeFunction {
            function: selected.function,
            parameters: selected.parameters.into_boxed_slice(),
            result: selected.result,
        })
    }

    /// Selects the stdlib function `name` of `package` a compiler-inserted call with `arguments`
    /// reaches, through the same candidate collection and overload selection as a source call to
    /// it. The call is kotlinc's own, so the declaration's visibility (`@PublishedApi internal`)
    /// does not restrict it; an ambiguous or inapplicable family selects nothing.
    pub(super) fn select_runtime_function(
        &self,
        package: crate::types::TypeName,
        name: &str,
        arguments: &[Ty],
    ) -> Option<RuntimeFunction> {
        let scope = [package];
        let resolver = self.resolver_in_scope(&scope);
        let arguments = arguments
            .iter()
            .map(|argument| crate::symbol_resolver::CallArgKind::Typed(*argument))
            .collect::<Vec<_>>();
        let (_, callable) = resolver.select_top_level_function_candidates_ignoring_visibility(
            name,
            resolver.top_level_candidates(name),
            &arguments,
            &[],
        )?;
        // The selection's applied callable carries the declaration's Kotlin result (`Nothing`),
        // not the platform erasure (`Void`) the provider's raw candidate record keeps.
        Some(RuntimeFunction {
            function: callable.external_identity?,
            parameters: callable.params.to_vec().into_boxed_slice(),
            result: callable.ret,
        })
    }
}
