//! What kotlinc only reports about nullability a Java declaration states at `warn` level: the types
//! stay flexible, so selection and inference are unaffected.
//!
//! An argument is noted where its selected call commits it and reported once the file is checked,
//! when the call's type arguments are final. A receiver is read back from the checked file: a
//! value a Java declaration marks as possibly `null` keeps its flexible type until data flow
//! proves it, so a receiver still typed that way is one kotlinc reports.

use std::collections::BTreeMap;

use super::conditional_branch::terminal_value_expressions;
use super::selected_argument_commitment::{
    indexed_operator_argument_parameters, CalleeDeclaration,
};
use super::{
    AdaptedRefArgument, CallableReferenceBinding, CallableReferenceTarget, Checker,
    ConstructorReferenceOuter, ExprLowering, ResolvedCall, StmtLowering, SyntheticOperatorCall,
};
use crate::ast::{BinOp, Expr, ExprId, Stmt, StmtId};
use crate::diag::Span;
use crate::fx_hash::HashMap;
use crate::libraries::{FunctionInfo, GenericSig, LibraryCallable};
use crate::types::{Ty, TyKind, TyParamName};

/// The noted arguments by argument expression; a later commitment of one replaces the earlier.
pub(super) type JavaNullableArguments = BTreeMap<u32, JavaNullableArgument>;

/// The node whose selection consumes a receiver.
#[derive(Clone, Copy)]
enum ReceiverUse {
    Expression(ExprId),
    Statement(StmtId),
    /// A `for` loop, by its iterable.
    Loop(ExprId),
}

/// The conventions an operator expression selects on its receiver.
const EXPRESSION_OPERATORS: [SyntheticOperatorCall; 12] = [
    SyntheticOperatorCall::Plus,
    SyntheticOperatorCall::Minus,
    SyntheticOperatorCall::Times,
    SyntheticOperatorCall::Div,
    SyntheticOperatorCall::Rem,
    SyntheticOperatorCall::CompareTo,
    SyntheticOperatorCall::UnaryMinus,
    SyntheticOperatorCall::UnaryPlus,
    SyntheticOperatorCall::Not,
    SyntheticOperatorCall::Inc,
    SyntheticOperatorCall::Dec,
    SyntheticOperatorCall::Contains,
];

pub(super) struct JavaNullableArgument {
    call: ExprId,
    span: Span,
    actual: Ty,
    expected: Ty,
    /// The callee's own type parameters, in the order the call's type arguments are recorded.
    formals: Vec<String>,
    /// A function value, judged by the inputs of the function type it is passed as.
    function_value: bool,
    /// A Java result committed to a declared type, rather than an argument of a Java parameter.
    result: bool,
}

impl Checker<'_> {
    /// Note a value that may be `null` passed to a parameter whose Java declaration asks for a
    /// non-null one. `expected` is the selected parameter type and `actual` the argument's.
    pub(super) fn note_java_nullable_argument(
        &mut self,
        call: ExprId,
        argument: ExprId,
        callee: CalleeDeclaration<'_>,
        actual: Ty,
        expected: Ty,
    ) {
        if actual == Ty::Error || !crate::assignable::can_be_null(self, actual) {
            self.java_nullable_arguments.remove(&argument.0);
            return;
        }
        let signature = match callee {
            CalleeDeclaration::Function(function) => function.generic_sig.as_ref(),
            CalleeDeclaration::Member { member, .. } | CalleeDeclaration::Constructor(member) => {
                member.generic_sig.as_ref()
            }
            CalleeDeclaration::Signature(_) => None,
        };
        let formals = signature
            .map(|signature| {
                signature
                    .formals
                    .iter()
                    .map(|formal| formal.as_str().to_string())
                    .collect()
            })
            .unwrap_or_default();
        self.java_nullable_arguments.insert(
            argument.0,
            JavaNullableArgument {
                call,
                span: self.java_operand_span(call, argument),
                actual,
                expected,
                formals,
                result: false,
                function_value: false,
            },
        );
    }

    /// Note a function value passed to a function parameter of `call`. Which of the parameter's
    /// inputs may be `null` according to Java is known once the call is committed: the report asks.
    pub(super) fn note_java_nullable_function_value(
        &mut self,
        call: ExprId,
        argument: ExprId,
        actual: Ty,
        expected: Ty,
    ) {
        let takes_function = matches!(expected.non_null().kind(), TyKind::Fun(_));
        // An anonymous function states its inputs, so it is a value too.
        let lambda_literal = matches!(self.file.expr(argument), Expr::Lambda { .. })
            && !self.file.anon_fun_lambdas.contains(&argument.0);
        if !takes_function || lambda_literal {
            return;
        }
        // The value may itself be `null` according to Java, which is noted as a result.
        let span = self.java_operand_span(call, argument);
        let noted =
            self.java_nullable_arguments
                .entry(argument.0)
                .or_insert(JavaNullableArgument {
                    call,
                    span,
                    actual,
                    expected,
                    formals: Vec::new(),
                    result: false,
                    function_value: false,
                });
        noted.call = call;
        noted.function_value = true;
    }

    /// The type of the function value `argument` of function type `actual`: a callable reference
    /// that needed no adaptation keeps its reflective type (`KFunction1<String, Int>` or
    /// `KProperty1<String, Int>`).
    fn written_function_value_type(&self, argument: ExprId, actual: Ty) -> Ty {
        let adapted = matches!(
            self.expr_lowers.get(&argument),
            Some(
                super::ExprLowering::AdaptedRef { .. }
                    | super::ExprLowering::AdaptedCallableReference { .. }
                    | super::ExprLowering::AdaptedLocalFunctionRef { .. }
            )
        );
        if adapted || !matches!(self.file.expr(argument), Expr::CallableRef { .. }) {
            return actual;
        }
        if let Some(ExprLowering::CallableReference { binding, target }) =
            self.expr_lowers.get(&argument)
        {
            match target {
                CallableReferenceTarget::Property(property) => {
                    let unbound = matches!(binding, CallableReferenceBinding::Unbound);
                    let args = if unbound {
                        vec![property.reflection_owner, property.prop_ty]
                    } else {
                        vec![property.prop_ty]
                    };
                    return self
                        .libraries
                        .property_reference_type(
                            usize::from(unbound),
                            property.setter.is_some(),
                            &args,
                        )
                        .unwrap_or(actual);
                }
                CallableReferenceTarget::TopLevelProperty(property) => {
                    return self
                        .libraries
                        .property_reference_type(0, property.setter.is_some(), &[property.ty])
                        .unwrap_or(actual);
                }
                CallableReferenceTarget::ClassifierProperty { property, .. } => {
                    return self
                        .libraries
                        .property_reference_type(0, false, &[property.ty])
                        .unwrap_or(actual);
                }
                _ => {}
            }
        }
        self.libraries
            .function_reference_type(actual)
            .unwrap_or(actual)
    }

    /// Whether input `index` of callable reference `argument` comes from one of the referenced
    /// declaration's own type parameters that admits a flexible value as it is.
    fn callable_reference_input_takes_flexible(&self, argument: ExprId, index: usize) -> bool {
        let mapped_slot = |mapping: &[AdaptedRefArgument], target_input: usize| {
            mapping.iter().position(
                |entry| matches!(entry, AdaptedRefArgument::Value(input) if *input == target_input),
            )
        };
        let member_slot = |member: &crate::libraries::LibraryMember,
                           unbound: bool,
                           mapping: Option<&[AdaptedRefArgument]>| {
            if unbound && index == 0 {
                return None;
            }
            match mapping {
                Some(mapping) => mapped_slot(mapping, index),
                None => {
                    let input = if unbound {
                        index.checked_sub(1)?
                    } else {
                        index
                    };
                    Some(member.context_count + input)
                }
            }
        };
        match self.expr_lowers.get(&argument) {
            Some(
                ExprLowering::CallableReference {
                    binding,
                    target: CallableReferenceTarget::Member { member, .. },
                }
                | ExprLowering::AdaptedCallableReference {
                    binding,
                    target: CallableReferenceTarget::Member { member, .. },
                    ..
                },
            ) => {
                let mapping = match self.expr_lowers.get(&argument) {
                    Some(ExprLowering::AdaptedCallableReference {
                        argument_mapping, ..
                    }) => Some(argument_mapping.as_slice()),
                    _ => None,
                };
                let unbound = matches!(binding, CallableReferenceBinding::Unbound);
                let Some(slot) = member_slot(member, unbound, mapping) else {
                    return false;
                };
                if member.call_sig.flexible_formal_params.get(slot) == Some(&true) {
                    return true;
                }
                member
                    .generic_sig
                    .as_ref()
                    .and_then(|generic| {
                        let declared = *generic.params.get(slot)?;
                        Some(declared_is_own_formal(generic, declared))
                    })
                    .unwrap_or(false)
            }
            Some(
                ExprLowering::CallableReference {
                    target: CallableReferenceTarget::Classifier(member),
                    ..
                }
                | ExprLowering::AdaptedCallableReference {
                    target: CallableReferenceTarget::Classifier(member),
                    ..
                },
            ) => {
                let slot = match self.expr_lowers.get(&argument) {
                    Some(ExprLowering::AdaptedCallableReference {
                        argument_mapping, ..
                    }) => mapped_slot(argument_mapping, index),
                    _ => Some(member.context_count + index),
                };
                let Some(slot) = slot else {
                    return false;
                };
                if member.call_sig.flexible_formal_params.get(slot) == Some(&true) {
                    return true;
                }
                member
                    .generic_sig
                    .as_ref()
                    .and_then(|generic| {
                        let declared = *generic.params.get(slot)?;
                        Some(declared_is_own_formal(generic, declared))
                    })
                    .unwrap_or(false)
            }
            Some(ExprLowering::ConstructorRef {
                constructor,
                outer,
                has_outer_instance,
                argument_mapping,
                ..
            }) => {
                let unbound =
                    *has_outer_instance && matches!(outer, ConstructorReferenceOuter::Unbound);
                let Some(slot) = member_slot(constructor, unbound, argument_mapping.as_deref())
                else {
                    return false;
                };
                if constructor.call_sig.flexible_formal_params.get(slot) == Some(&true) {
                    return true;
                }
                constructor
                    .generic_sig
                    .as_ref()
                    .and_then(|generic| {
                        let declared = *generic.params.get(slot)?;
                        Some(declared_is_own_formal(generic, declared))
                    })
                    .unwrap_or(false)
            }
            _ => self
                .callable_reference_declared_input(argument, index)
                .is_some_and(|(generic, declared)| declared_is_own_formal(generic, declared)),
        }
    }

    /// The generic signature of the referenced callable and its declared parameter at input `index`.
    fn callable_reference_declared_input(
        &self,
        argument: ExprId,
        index: usize,
    ) -> Option<(&GenericSig, Ty)> {
        let mapped_slot = |mapping: &[AdaptedRefArgument], target_input: usize| {
            mapping.iter().position(
                |entry| matches!(entry, AdaptedRefArgument::Value(input) if *input == target_input),
            )
        };
        match self.expr_lowers.get(&argument)? {
            ExprLowering::TopLevelFunctionRef(reference) => {
                let generic = reference.target.generic_sig.as_deref()?;
                let slot = reference.target.context_count + index;
                Some((generic, *generic.params.get(slot)?))
            }
            ExprLowering::AdaptedRef {
                target,
                resolved_argument_mapping,
                ..
            } => {
                let generic = target.generic_sig.as_deref()?;
                let slot = mapped_slot(resolved_argument_mapping, index)?;
                Some((generic, *generic.params.get(slot)?))
            }
            ExprLowering::CallableReference { binding, target } => {
                self.target_declared_input(binding, target, index, None)
            }
            ExprLowering::AdaptedCallableReference {
                binding,
                target,
                argument_mapping,
                ..
            } => self.target_declared_input(binding, target, index, Some(argument_mapping)),
            _ => None,
        }
    }

    fn target_declared_input<'a>(
        &self,
        binding: &'a CallableReferenceBinding,
        target: &'a CallableReferenceTarget,
        index: usize,
        argument_mapping: Option<&[AdaptedRefArgument]>,
    ) -> Option<(&'a GenericSig, Ty)> {
        let unbound = matches!(binding, CallableReferenceBinding::Unbound);
        let mapped_slot = |mapping: &[AdaptedRefArgument], target_input: usize| {
            mapping.iter().position(
                |entry| matches!(entry, AdaptedRefArgument::Value(input) if *input == target_input),
            )
        };
        match target {
            CallableReferenceTarget::Extension { callable, .. } => {
                let generic = callable.generic_sig.as_deref()?;
                let context_count = callable.context_count;
                if let Some(mapping) = argument_mapping {
                    let slot = mapped_slot(mapping, index)?;
                    if unbound && slot == context_count {
                        return None;
                    }
                    let param_slot = if unbound && slot > context_count {
                        slot - 1
                    } else {
                        slot
                    };
                    return Some((generic, *generic.params.get(param_slot)?));
                }
                if unbound && index == 0 {
                    return None;
                }
                let input = if unbound {
                    index.checked_sub(1)?
                } else {
                    index
                };
                Some((generic, *generic.params.get(context_count + input)?))
            }
            CallableReferenceTarget::Member { .. }
            | CallableReferenceTarget::Classifier(_)
            | CallableReferenceTarget::Property(_)
            | CallableReferenceTarget::TopLevelProperty(_)
            | CallableReferenceTarget::ClassifierProperty { .. } => None,
        }
    }

    /// `expected`, the function type a value is passed as, with each input that may be `null`
    /// according to Java and that `actual` does not accept `null` in spelled nullable. `None` when
    /// there is no such input.
    fn java_nullable_inputs(
        &self,
        call: ExprId,
        argument: ExprId,
        actual: Ty,
        expected: Ty,
    ) -> Option<Ty> {
        let TyKind::Fun(taken) = expected.non_null().kind() else {
            return None;
        };
        let given_shape = self.functional_parameter_shape(actual).or_else(|| {
            crate::symbol_resolver::classifier_callable_signature(&self.fed_source(), actual)
        })?;
        let TyKind::Fun(given) = given_shape.non_null().kind() else {
            return None;
        };
        let inputs = self.committed_function_inputs(call, argument)?;
        let mut rejected = false;
        let params = taken
            .params
            .iter()
            .enumerate()
            .map(|(index, &input)| {
                let warns = inputs
                    .marks
                    .get(index)
                    .is_some_and(|marks| marks.warns_on_use());
                let accepts = given
                    .params
                    .get(index)
                    .is_none_or(|given| given.admits_null() || given.is_platform_nullable())
                    || self.callable_reference_input_takes_flexible(argument, index);
                if warns && !accepts {
                    rejected = true;
                    Ty::nullable(input.non_null())
                } else {
                    input
                }
            })
            .collect();
        rejected.then(|| taken_with(expected, params))
    }

    /// Note a flexible value that a Java declaration states as possibly `null`, committed to an
    /// `expected` type that rejects `null`.
    pub(super) fn note_java_nullable_result(&mut self, value: ExprId, expected: Ty) {
        let actual = self.expr_types[value.0 as usize];
        // A lambda parameter's marks are known only once its call is committed: the report asks.
        if !actual.is_platform_nullable()
            || !(self.reads_lambda_input(value) || self.value_enhancement(value).warns_on_use())
        {
            return;
        }
        let noted = self.java_nullable_arguments.get(&value.0);
        let passed = noted.filter(|noted| noted.function_value);
        let call = passed.map_or(value, |noted| noted.call);
        let function_value = passed.is_some();
        self.java_nullable_arguments.insert(
            value.0,
            JavaNullableArgument {
                call,
                span: self.file.expr_spans[value.0 as usize],
                actual,
                expected,
                formals: Vec::new(),
                result: true,
                function_value,
            },
        );
    }

    /// [`Self::note_java_nullable_argument`] for the operands of a selected operator convention,
    /// whose argument `i` fills `parameters[i]`. A vararg element is not reported.
    pub(super) fn note_java_nullable_operands(
        &mut self,
        expression: ExprId,
        selected: &FunctionInfo,
        operands: &[ExprId],
        parameters: impl IntoIterator<Item = (usize, Ty)>,
    ) {
        let context_count = selected.context_count;
        for (&operand, (parameter, expected)) in operands.iter().zip(parameters) {
            let declared = parameter + context_count;
            if selected.call_sig.vararg_index != Some(declared)
                && selected.call_sig.java_warning_nonnull_params.get(declared) == Some(&true)
            {
                let actual = self.expr_types[operand.0 as usize];
                self.note_java_nullable_argument(
                    expression,
                    operand,
                    CalleeDeclaration::Function(selected),
                    actual,
                    expected,
                );
            }
        }
    }

    /// Where an operand is reported: at itself, or at the call when it is written before it, as
    /// the subject of a `when` is for an `in` condition.
    fn java_operand_span(&self, call: ExprId, argument: ExprId) -> Span {
        let argument = self.file.expr_spans[argument.0 as usize];
        let call = self.file.expr_spans[call.0 as usize];
        if argument.hi <= call.lo {
            call
        } else {
            argument
        }
    }

    /// [`Self::note_java_nullable_operands`] for `a[i]`, or `a[i] = value` when `set`, whose
    /// value fills the last parameter.
    pub(super) fn note_java_nullable_indexed(
        &mut self,
        expression: ExprId,
        selected: &FunctionInfo,
        params: &[Ty],
        vararg: Option<usize>,
        operands: &[ExprId],
        set: bool,
    ) {
        if let Some(parameters) =
            indexed_operator_argument_parameters(params, vararg, operands.len(), set)
        {
            let parameters = parameters.into_iter().map(|index| (index, params[index]));
            self.note_java_nullable_operands(expression, selected, operands, parameters);
        }
    }

    pub(super) fn report_java_nullability(&mut self) {
        self.report_java_nullable_arguments();
        self.report_java_nullable_receivers();
    }

    fn report_java_nullable_arguments(&mut self) {
        if self.java_nullable_arguments.is_empty() {
            return;
        }
        let mut unreported = self.unreported_conditional_values();
        // kotlinc does not judge the elements of a Kotlin `vararg`.
        unreported.extend(
            self.resolved_call_arg_slots
                .values()
                .flat_map(|commitment| &commitment.argument_bindings)
                .filter(|binding| binding.vararg_element)
                .map(|binding| binding.argument),
        );
        let type_parameter_arguments = self.type_parameter_arguments();
        for (value, noted) in std::mem::take(&mut self.java_nullable_arguments) {
            // A parameter that is the callee's own type parameter takes the value as a receiver
            // does.
            if noted.result && type_parameter_arguments.contains(&ExprId(value)) {
                continue;
            }
            // A declared type reaches into a conditional or a vararg, but kotlinc does not judge
            // their parts.
            let result = noted.result
                && !unreported.contains(&ExprId(value))
                && !(self.reads_lambda_input(ExprId(value))
                    && !self.value_enhancement(ExprId(value)).warns_on_use());
            // Where the value itself is not `null`, its inputs can still reject one.
            if noted.result && !result && !noted.function_value {
                continue;
            }
            let solutions: HashMap<String, Ty> = self
                .selected_generic_calls
                .get(&noted.call)
                .map(|selected| {
                    noted
                        .formals
                        .into_iter()
                        .zip(selected.arguments())
                        .filter_map(|(formal, solution)| Some((formal, (*solution)?)))
                        .collect()
                })
                .unwrap_or_default();
            // Only the solved formals are replaced; every other type parameter stays as written.
            let solved = solutions.keys().cloned().collect::<Vec<_>>();
            let expected =
                crate::types::ty_subst_formals(noted.expected, &solved, &solutions).non_null();
            let function_value = noted.function_value && !result;
            let expected = if function_value {
                let Some(expected) =
                    self.java_nullable_inputs(noted.call, ExprId(value), noted.actual, expected)
                else {
                    continue;
                };
                expected
            } else {
                expected
            };
            let context = [noted.actual, expected];
            let actual_name = match noted.actual.kind() {
                TyKind::Null => "Nothing?".to_string(),
                TyKind::PlatformNullable(_) => self.java_nullable_name(noted.actual),
                _ => {
                    let actual = if function_value {
                        self.written_function_value_type(ExprId(value), noted.actual)
                    } else {
                        noted.actual
                    };
                    self.diagnostic_type_name(actual, &context)
                }
            };
            // The expected type is the parameter's with its own flexibility settled; a platform
            // spelling still shows the flexibility inside it (`(Mutable)List<String!>`).
            let flexible = self.diagnostic_type_name(Ty::platform_nullable(expected), &context);
            let expected_name = flexible.strip_suffix('!').unwrap_or(&flexible);
            self.diags.warning_named(
                noted.span,
                crate::diag::names::TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS,
                format!(
                    "Java type mismatch: inferred type is '{actual_name}', but '{expected_name}' was expected."
                ),
            );
        }
    }

    /// The arguments for a parameter that is one of the callee's own type parameters and takes a
    /// flexible value as it is.
    fn type_parameter_arguments(&self) -> crate::fx_hash::HashSet<ExprId> {
        let mut taken = crate::fx_hash::HashSet::default();
        for (&used, commitment) in &self.resolved_call_arg_slots {
            let Some(signature) = self
                .resolved_calls
                .get(&used)
                .and_then(|call| call.selected_result_target().signature)
            else {
                continue;
            };
            if self.has_checked_explicit_type_arguments(used) {
                continue;
            }
            for binding in &commitment.argument_bindings {
                let Some(TyKind::TyParam(name, bound)) = signature
                    .params
                    .get(binding.parameter)
                    .map(|parameter| parameter.kind())
                else {
                    continue;
                };
                let takes = signature
                    .formals
                    .iter()
                    .position(|formal| *formal == name)
                    .is_some_and(|index| {
                        self.type_parameter_takes_the_value(used, index, name, bound)
                    });
                if takes {
                    taken.insert(binding.argument);
                }
            }
        }
        taken
    }

    /// The values not reported against an expected type: those a conditional produces through its
    /// branches, and a conditional or block as a whole unless it is itself an argument. kotlinc
    /// judges an initializer, assigned or returned conditional by neither, and an argument by its
    /// own value.
    fn unreported_conditional_values(&self) -> crate::fx_hash::HashSet<ExprId> {
        let arguments = self.written_arguments();
        let mut unreported = crate::fx_hash::HashSet::default();
        let mut values = Vec::new();
        for (index, expression) in self.file.expr_arena.iter().enumerate() {
            let whole = ExprId(index as u32);
            match expression {
                Expr::If { .. } | Expr::When { .. } | Expr::Elvis { .. } | Expr::Try { .. } => {
                    terminal_value_expressions(self.file, whole, &|_| true, &mut values);
                    unreported.extend(values.drain(..).filter(|&value| value != whole));
                }
                Expr::Block { .. } => {}
                _ => continue,
            }
            if !arguments.contains(&whole) {
                unreported.insert(whole);
            }
        }
        unreported
    }

    /// The expressions written as the argument of a call or of an operator.
    fn written_arguments(&self) -> crate::fx_hash::HashSet<ExprId> {
        let mut arguments = crate::fx_hash::HashSet::default();
        for expression in &self.file.expr_arena {
            match expression {
                Expr::Call { args, .. } => arguments.extend(args.iter().copied()),
                Expr::SafeCall {
                    args: Some(args), ..
                } => arguments.extend(args.iter().copied()),
                Expr::Index { indices, .. } => arguments.extend(indices.iter().copied()),
                Expr::Binary { lhs, rhs, .. } => arguments.extend([*lhs, *rhs]),
                Expr::InRange { value, .. } => {
                    arguments.insert(*value);
                }
                _ => {}
            }
        }
        for statement in &self.file.stmt_arena {
            match statement {
                Stmt::AssignIndex { indices, value, .. } => {
                    arguments.extend(indices.iter().copied().chain([*value]));
                }
                Stmt::CompoundAssign { value, .. } => {
                    arguments.insert(*value);
                }
                _ => {}
            }
        }
        // An assigned value stays an assignment, also where an assignment plugin selects a call
        // that takes it.
        for statement in &self.file.stmt_arena {
            if let Stmt::Assign { value, .. } | Stmt::AssignMember { value, .. } = statement {
                arguments.remove(value);
            }
        }
        arguments
    }

    /// How kotlinc names a flexible type whose Java declaration states a possible `null`.
    fn java_nullable_name(&self, flexible: Ty) -> String {
        let name = self.diagnostic_type_name(flexible, &[flexible]);
        let name = name.strip_suffix('!').unwrap_or(&name);
        if matches!(flexible.non_null().kind(), TyKind::Fun(_)) {
            format!("({name})?")
        } else {
            format!("{name}?")
        }
    }

    /// Report each receiver, written or implicit, that may be `null` by its Java declaration and is used by a
    /// member, or by an extension whose receiver rejects `null`.
    fn report_java_nullable_receivers(&mut self) {
        let mut uses: BTreeMap<u32, ReceiverUse> = BTreeMap::new();
        let mut callees = crate::fx_hash::HashSet::default();
        for (index, expression) in self.file.expr_arena.iter().enumerate() {
            let used = ExprId(index as u32);
            match expression {
                Expr::Call { callee, .. } => {
                    if let Expr::Member { receiver, .. } = self.file.expr(*callee) {
                        callees.insert(*callee);
                        uses.insert(receiver.0, ReceiverUse::Expression(used));
                    }
                }
                Expr::Index { array, .. } => {
                    uses.insert(array.0, ReceiverUse::Expression(used));
                }
                Expr::Unary { operand, .. } => {
                    uses.insert(operand.0, ReceiverUse::Expression(used));
                }
                // A class literal selects nothing on its receiver.
                Expr::CallableRef {
                    receiver: Some(receiver),
                    name,
                } if name != "class" => {
                    uses.insert(receiver.0, ReceiverUse::Expression(used));
                }
                Expr::Binary { op, lhs, .. }
                    if !matches!(
                        op,
                        BinOp::Eq
                            | BinOp::Ne
                            | BinOp::RefEq
                            | BinOp::RefNe
                            | BinOp::And
                            | BinOp::Or
                    ) =>
                {
                    uses.insert(lhs.0, ReceiverUse::Expression(used));
                }
                _ => {}
            }
        }
        for (index, expression) in self.file.expr_arena.iter().enumerate() {
            let used = ExprId(index as u32);
            if let Expr::Member { receiver, .. } = expression {
                if !callees.contains(&used) {
                    uses.insert(receiver.0, ReceiverUse::Expression(used));
                }
            }
        }
        for (index, statement) in self.file.stmt_arena.iter().enumerate() {
            let used = ReceiverUse::Statement(StmtId(index as u32));
            match statement {
                Stmt::AssignMember {
                    receiver,
                    safe: false,
                    ..
                } => {
                    uses.insert(receiver.0, used);
                }
                Stmt::AssignIndex { array, .. } => {
                    uses.insert(array.0, used);
                }
                Stmt::ForEach { iterable, .. } => {
                    uses.insert(iterable.0, ReceiverUse::Loop(*iterable));
                }
                _ => {}
            }
        }
        for (receiver, used) in uses {
            self.report_java_nullable_receiver(ExprId(receiver), used);
        }
        for (used, ty) in self.java_nullable_receiver_uses() {
            self.warn_unsafe_receiver(used, ty, ReceiverUse::Expression(used));
        }
    }

    fn report_java_nullable_receiver(&mut self, receiver: ExprId, used: ReceiverUse) {
        let ty = self.expr_types[receiver.0 as usize];
        if ty.is_platform_nullable() && self.value_enhancement(receiver).warns_on_use() {
            self.warn_unsafe_receiver(receiver, ty, used);
        }
    }

    /// Warn at `at` that `used` selects on a receiver of type `ty`, unless what it selects accepts
    /// `null`.
    fn warn_unsafe_receiver(&mut self, at: ExprId, ty: Ty, used: ReceiverUse) {
        if self.receiver_use_admits_null(used) {
            return;
        }
        let Some(span) = self.file.expr_span(at) else {
            return;
        };
        let name = self.java_nullable_name(ty);
        let message = crate::diagnostic_wording::unsafe_call(self.file.language.reference, &name);
        self.diags.warning_named(
            span,
            crate::diag::names::RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS,
            message.message,
        );
    }

    /// Whether the selection `used` makes on its receiver is an extension declared on a receiver
    /// that accepts `null`.
    fn receiver_use_admits_null(&self, used: ReceiverUse) -> bool {
        // Written type arguments fix what the receiver accepts; an inferred one follows the value.
        let written = matches!(used, ReceiverUse::Expression(used)
            if self.has_checked_explicit_type_arguments(used));
        let selected_call = std::cell::Cell::new(None);
        let call_receiver = |call: &ResolvedCall| {
            selected_call.set(Some(call.clone()));
            call.extension_receiver_types()
                .map(|(declared, applied)| match declared {
                    Some(declared) if !written => declared,
                    _ => applied,
                })
        };
        let declared = match used {
            ReceiverUse::Expression(used) => match self.resolved_calls.get(&used) {
                Some(call) => call_receiver(call),
                None => match self.expr_lowers.get(&used) {
                    Some(ExprLowering::ExtensionPropertyGet { access }) => {
                        declared_receiver(&access.property.getter, access.property.receiver)
                    }
                    Some(
                        ExprLowering::CallableReference {
                            target: CallableReferenceTarget::Extension { callable, .. },
                            ..
                        }
                        | ExprLowering::AdaptedCallableReference {
                            target: CallableReferenceTarget::Extension { callable, .. },
                            ..
                        },
                    ) => callable
                        .generic_sig
                        .as_ref()
                        .and_then(|signature| signature.receiver)
                        .or(callable.source_receiver),
                    Some(
                        ExprLowering::CallableReference {
                            target: CallableReferenceTarget::Property(property),
                            ..
                        }
                        | ExprLowering::AdaptedCallableReference {
                            target: CallableReferenceTarget::Property(property),
                            ..
                        },
                    ) if property.extension_facade.is_some() => declared_receiver(
                        &property.getter,
                        property.getter.params.get(property.context_count).copied(),
                    ),
                    Some(ExprLowering::MemberExtensionPropertyRead { receiver, .. }) => {
                        Some(*receiver)
                    }
                    _ => EXPRESSION_OPERATORS
                        .iter()
                        .find_map(|&operator| self.resolved_operator_calls.get(&(used, operator)))
                        .and_then(|selected| call_receiver(selected)),
                },
            },
            ReceiverUse::Statement(used) => match self.stmt_lowers.get(&used) {
                Some(StmtLowering::ExtensionPropertyWrite { access }) => {
                    declared_receiver(&access.property.getter, access.property.receiver)
                }
                Some(StmtLowering::MemberExtensionPropertyWrite { receiver, .. }) => {
                    Some(*receiver)
                }
                _ => [SyntheticOperatorCall::Set, SyntheticOperatorCall::Put]
                    .iter()
                    .find_map(|&operator| self.resolved_stmt_operator_calls.get(&(used, operator)))
                    .and_then(|selected| call_receiver(selected)),
            },
            ReceiverUse::Loop(iterable) => self
                .iterator_protocols
                .get(&iterable)
                .and_then(|protocol| call_receiver(&protocol.iterator)),
        };
        let call = selected_call.take();
        declared.is_some_and(|declared| {
            declared.upper_bound_admits_null()
                || !written && self.receiver_takes_the_value(used, call.as_ref(), declared)
        })
    }

    /// Whether `declared`, the receiver `call` declares, is a type parameter of that callee which
    /// takes a flexible value as it is, whatever its bound: kotlinc reports nothing then.
    ///
    /// A parameter whose bound does not mention it does so unless the call's other arguments give
    /// it a type of its own (`maybe().eq(anyValue)`). One whose bound does (`T : Comparable<T>`)
    /// takes it only where every argument is flexible too (`maybe().compare("a")` is reported).
    /// A property or a reference has no call: nothing else solves its parameter.
    fn receiver_takes_the_value(
        &self,
        used: ReceiverUse,
        call: Option<&ResolvedCall>,
        declared: Ty,
    ) -> bool {
        let TyKind::TyParam(name, bound) = declared.kind() else {
            return false;
        };
        let Some(call) = call else {
            return true;
        };
        // A type parameter of an enclosing class is already fixed.
        let Some(index) = call
            .selected_result_target()
            .signature
            .and_then(|signature| signature.formals.iter().position(|formal| *formal == name))
        else {
            return false;
        };
        let ReceiverUse::Expression(used) = used else {
            return true;
        };
        self.type_parameter_takes_the_value(used, index, name, bound)
    }

    /// Whether the callee's type parameter `name`, at `index` of the call `used`, takes a flexible
    /// value as it is: nothing else gives it a type of its own.
    fn type_parameter_takes_the_value(
        &self,
        used: ExprId,
        index: usize,
        name: TyParamName,
        bound: Ty,
    ) -> bool {
        if bound.mentions_open_ty_param(&|other| other != name.as_str()) {
            return self
                .resolved_call_arg_slots
                .get(&used)
                .is_none_or(|arguments| {
                    arguments.argument_bindings.iter().all(|binding| {
                        self.expr_types[binding.argument.0 as usize].is_platform_nullable()
                    })
                });
        }
        self.selected_generic_calls
            .get(&used)
            .and_then(|selected| selected.arguments().get(index).copied().flatten())
            .is_none_or(Ty::is_platform_nullable)
    }
}

/// Whether `declared` is one of `generic`'s own type parameters (including `T & Any`).
fn declared_is_own_formal(generic: &GenericSig, declared: Ty) -> bool {
    let declared = match declared.kind() {
        TyKind::DefinitelyNotNull(inner) => inner,
        _ => declared,
    };
    let TyKind::TyParam(name, _) = declared.kind() else {
        return false;
    };
    generic.formals.contains(&name)
}

/// The function type `expected` over `params`.
fn taken_with(expected: Ty, params: Vec<Ty>) -> Ty {
    let TyKind::Fun(signature) = expected.non_null().kind() else {
        return expected;
    };
    expected.rewrap_nullability(signature.with_components(params, signature.ret))
}

/// The receiver an extension property declares: as its getter's generic signature spells it, or
/// `selected` for one that is not generic.
fn declared_receiver(getter: &LibraryCallable, selected: Option<Ty>) -> Option<Ty> {
    getter
        .generic_sig
        .as_ref()
        .and_then(|signature| signature.receiver)
        .or(selected)
}
