//! Where the values a checked body produces carry kotlinc's `EnhancedNullability` attribute.
//!
//! A selected declaration states which positions of its declared result are marked
//! ([`TypeEnhancement`], set where a Java result is enhanced from the declarations it overrides).
//! A call's value is that declared result with its type parameters substituted, and FIR keeps an
//! argument's marks through the substitution: a class type parameter takes the marks of the
//! receiver's type argument, seen as the declaring class, and a callable's own type parameter the
//! marks its constraints agree on. `hashMap.entries.iterator().next()` is therefore a marked
//! entry: `entries` marks its element type, `iterator()` returns `MutableIterator<E>` over it, and
//! `next()` returns that `E`. A local whose type is inferred from such a value keeps the marks of
//! its type arguments, not of its head.
//!
//! The marks are read from selected call identities and their committed source-argument mappings
//! after typing, so they never take part in selection or inference;
//! [`super::platform_value_narrowing`] consumes them to decide kotlinc's implicit not-null casts.

mod lambda_inputs;

use super::scope::{NarrowPath, PathRoot};
use super::{
    Checker, CheckerScope, Local, ReceiverFnValueOrigin, ResolvedCall, ResolvedConstructor,
};
use crate::ast::{Expr, ExprId, StmtId};
use crate::fx_hash::HashMap;
use crate::libraries::{GenericSig, TypeEnhancement};
use crate::types::{Ty, TyKind, TypeName};

/// The checker's record of marked values that a later check reads back through a local.
#[derive(Default)]
pub(super) struct EnhancedLocals {
    /// The marks of each local declared with a type inferred from a marked value, by its flow
    /// identity.
    declarations: HashMap<u32, EnhancedLocalDeclaration>,
    /// The marks of each read of such a local.
    reads: HashMap<ExprId, TypeEnhancement>,
    /// Reads of a local declared from a lambda's `this` or parameter, each with the source of its
    /// marks. Those marks are known only once the lambda's call is committed.
    copies: HashMap<ExprId, MarkSource>,
    /// The marks of a checked lambda's terminal result, before the function value is passed to a
    /// generic call. The lambda expression owns this handoff; call substitution consumes it from
    /// the function type's result position without reopening the body.
    lambda_results: HashMap<ExprId, TypeEnhancement>,
    lambda_inputs: lambda_inputs::EnhancedLambdaInputs,
    /// The lambdas handed to a Java functional interface whose method result is a type variable
    /// the call binds to a non-null type. The result is that variable's flexible occurrence, so
    /// the value the body produces is not asserted.
    java_variable_result_lambdas: crate::fx_hash::HashSet<ExprId>,
}

#[derive(Clone)]
struct EnhancedLocalDeclaration {
    /// The semantic storage type this publication fact describes. Mutable-local assignments may
    /// change the value's marks, but they cannot change this inferred declaration type.
    declared: Ty,
    value: LocalMarks,
}

/// Where an inferred local's marks come from.
#[derive(Clone)]
enum LocalMarks {
    /// Read from the initializer when the local was declared.
    Known(TypeEnhancement),
    /// Those of a source that reads a lambda input, asked for when the local is read.
    Deferred(MarkSource),
}

/// What an inferred local takes its value, and so its marks, from.
#[derive(Clone, Copy)]
enum MarkSource {
    Initializer(ExprId),
    /// The entry `index` of the destructuring `statement` over `initializer`.
    Component {
        initializer: ExprId,
        statement: StmtId,
        index: usize,
    },
}

impl Checker<'_> {
    /// Record the marks the local, just declared without a type, takes from its
    /// `initializer`.
    pub(super) fn record_enhanced_local(
        &mut self,
        flow_identity: u32,
        initializer: ExprId,
        declared: Ty,
    ) {
        self.record_local_marks(
            flow_identity,
            MarkSource::Initializer(initializer),
            declared,
        );
    }

    /// Record the marks the destructured local at `index` of `statement`, declared without a type,
    /// takes from its component of `initializer`.
    pub(super) fn record_enhanced_component(
        &mut self,
        flow_identity: u32,
        initializer: ExprId,
        statement: StmtId,
        index: usize,
        declared: Ty,
    ) {
        let source = MarkSource::Component {
            initializer,
            statement,
            index,
        };
        self.record_local_marks(flow_identity, source, declared);
    }

    fn record_local_marks(&mut self, flow_identity: u32, source: MarkSource, declared: Ty) {
        let initializer = match source {
            MarkSource::Initializer(initializer) | MarkSource::Component { initializer, .. } => {
                initializer
            }
        };
        let value = if self.reads_lambda_input(initializer) {
            LocalMarks::Deferred(source)
        } else {
            let marks = self.source_enhancement(source);
            if marks.is_none() {
                self.enhanced_locals.declarations.remove(&flow_identity);
                return;
            }
            LocalMarks::Known(marks)
        };
        self.enhanced_locals
            .declarations
            .insert(flow_identity, EnhancedLocalDeclaration { declared, value });
    }

    /// The marks a local declared from `source` takes.
    fn source_enhancement(&self, source: MarkSource) -> TypeEnhancement {
        match source {
            MarkSource::Initializer(initializer) => self.value_enhancement(initializer),
            MarkSource::Component {
                initializer,
                statement,
                index,
            } => {
                let Some(target) = self
                    .resolved_destructure_components
                    .get(&(statement, index))
                else {
                    return TypeEnhancement::NONE;
                };
                let receiver = (
                    self.expr_types[initializer.0 as usize],
                    self.value_enhancement(initializer),
                );
                // A component takes no arguments, so its type parameters are inferred from the
                // receiver alone, an extension's (`Map.Entry<K, V>.component1()`) included.
                let none = super::SelectedArgumentCommitment::default();
                let arguments = target.operator.arguments.as_deref().unwrap_or(&none);
                self.call_result_enhancement(&target.operator.call, Some(receiver), Some(arguments))
            }
        }
        .declared()
    }

    /// Record the marks the loop variable takes from the elements of `iterable`.
    pub(super) fn record_enhanced_loop_variable(
        &mut self,
        flow_identity: u32,
        iterable: ExprId,
        declared: Ty,
    ) {
        let Some(protocol) = self.iterator_protocols.get(&iterable) else {
            self.enhanced_locals.declarations.remove(&flow_identity);
            return;
        };
        let marks = protocol.enhancement.element.declared();
        if marks.is_none() {
            self.enhanced_locals.declarations.remove(&flow_identity);
            return;
        }
        self.enhanced_locals.declarations.insert(
            flow_identity,
            EnhancedLocalDeclaration {
                declared,
                value: LocalMarks::Known(marks),
            },
        );
    }

    /// Retain the enhancement attributes of a mutable local's inferred declaration across writes.
    /// They belong to the type fixed by the initializer, not to each value later stored in it. That
    /// remains true for a compound write: it may replace or mutate the value, but cannot redeclare
    /// the local. The ordinary data-flow engine owns the current value and its narrowing; this
    /// sidecar only rejects a stale flow identity or a write through a different storage type.
    pub(super) fn update_enhanced_local(&mut self, local: &Local) {
        let valid = matches!(local.origin, ReceiverFnValueOrigin::Local)
            && local.is_var
            && local.write_ty == Some(local.declared_ty)
            && self
                .enhanced_locals
                .declarations
                .get(&local.flow_identity)
                .is_some_and(|fact| fact.declared == local.declared_ty);
        if !valid {
            self.enhanced_locals
                .declarations
                .remove(&local.flow_identity);
        }
    }

    /// Record that `read` reads `local` at its declared type.
    pub(super) fn record_enhanced_local_read(
        &mut self,
        scope: &CheckerScope<'_>,
        read: ExprId,
        local: &Local,
    ) {
        self.enhanced_locals.copies.remove(&read);
        if !matches!(local.origin, ReceiverFnValueOrigin::Local) || local.ty != local.declared_ty {
            self.enhanced_locals.reads.remove(&read);
            return;
        }
        let path = NarrowPath::root_only(PathRoot::Value(local.flow_identity));
        let proven = self.lookup_path_narrowing(scope, &path).is_some();
        let Some(fact) = self
            .enhanced_locals
            .declarations
            .get(&local.flow_identity)
            .filter(|fact| fact.declared == local.declared_ty)
        else {
            self.enhanced_locals.reads.remove(&read);
            self.record_lambda_input_read(read, local.lexical_declaration, local, proven);
            return;
        };
        match &fact.value {
            LocalMarks::Known(marks) => {
                let mut marks = marks.clone();
                if proven {
                    marks = marks.proven_present();
                }
                self.enhanced_locals.reads.insert(read, marks);
            }
            &LocalMarks::Deferred(source) => {
                self.enhanced_locals.reads.remove(&read);
                if !proven {
                    self.enhanced_locals.copies.insert(read, source);
                }
            }
        }
    }

    /// A read of a property typed by its class's type parameter may be `null` according to Java
    /// when the receiver's type argument may (`Box(javaValue()).item`). A getter the provider
    /// already marks carries its own marks.
    pub(super) fn record_property_use_warning(&mut self, read: ExprId, property: &ResolvedCall) {
        let receiver = self.checked_call_receiver(read);
        if self.defer_lambda_input_property(read, receiver, property) {
            self.enhanced_locals.reads.remove(&read);
            return;
        }
        let receiver = receiver.map(|receiver| {
            (
                self.expr_types[receiver.0 as usize],
                self.value_enhancement(receiver),
            )
        });
        if self
            .call_result_enhancement(property, receiver, None)
            .warns_on_use()
        {
            self.enhanced_locals
                .reads
                .insert(read, TypeEnhancement::NONE.with_use_warning(true));
        } else {
            self.enhanced_locals.reads.remove(&read);
        }
    }

    /// Whether the lambda's result is a platform type only because its value is an enhanced Java
    /// result, which kotlinc publishes as that value's type with `EnhancedNullability`.
    pub(super) fn lambda_result_is_enhanced(&self, lambda: ExprId, result: Ty) -> bool {
        result.is_platform_nullable()
            && self
                .enhanced_locals
                .lambda_results
                .get(&lambda)
                .is_some_and(TypeEnhancement::head)
    }

    /// Note that `lambda` is converted to a Java functional interface whose result is a type
    /// variable bound to a non-null type.
    pub(super) fn record_java_variable_result_lambda(
        &mut self,
        lambda: ExprId,
        java_result_variable_enhanced: bool,
    ) {
        // An anonymous function's declared result is its own Kotlin type: the check against it
        // is not the interface's.
        if !java_result_variable_enhanced
            || !matches!(self.file.expr(lambda), Expr::Lambda { .. })
            || self.file.anon_fun_ret.contains_key(&lambda.0)
        {
            return;
        }
        self.enhanced_locals
            .java_variable_result_lambdas
            .insert(lambda);
        // The body may have been checked against the interface's non-null result before the
        // selection reached this argument: that commitment is not kotlinc's.
        if let Expr::Lambda { body, .. } = self.file.expr(lambda) {
            self.platform_narrowings.remove(body);
        }
    }

    /// Whether the value `lambda` produces leaves through a flexible Java variable result, which
    /// kotlinc asserts no value against.
    pub(super) fn lambda_result_is_java_variable(&self, lambda: ExprId) -> bool {
        self.enhanced_locals
            .java_variable_result_lambdas
            .contains(&lambda)
    }

    /// Publish the checked terminal value's marks onto the lambda expression. A `Unit`-coerced
    /// body has no value result, so a previous provisional check must not leave marks behind.
    pub(super) fn record_lambda_result_enhancement(
        &mut self,
        lambda: ExprId,
        body: ExprId,
        coerced_to_unit: bool,
    ) -> bool {
        let result = super::conditional_branch::branch_value_expression(self.file, body);
        let marks = if !coerced_to_unit {
            self.value_enhancement(result)
        } else {
            Default::default()
        };
        let head = marks.head();
        if marks.is_none() {
            self.enhanced_locals.lambda_results.remove(&lambda);
        } else {
            self.enhanced_locals.lambda_results.insert(lambda, marks);
        }
        head
    }

    /// The calls whose value is itself marked, for checks that read a branch's value after
    /// checking.
    pub(super) fn enhanced_value_heads(&self) -> crate::fx_hash::HashSet<ExprId> {
        self.resolved_calls
            .keys()
            .chain(self.resolved_super_calls.keys())
            .copied()
            .filter(|&call| self.value_enhancement(call).head())
            .collect()
    }

    /// The marks of the value `e` produces.
    pub(super) fn value_enhancement(&self, e: ExprId) -> TypeEnhancement {
        if let Some(marks) = self.enhanced_locals.reads.get(&e) {
            return marks.clone();
        }
        if let Some(&source) = self.enhanced_locals.copies.get(&e) {
            return self.source_enhancement(source);
        }
        if let Some(marks) = self
            .lambda_input_enhancement(e)
            .or_else(|| self.lambda_input_property_enhancement(e))
        {
            return marks;
        }
        if let Some(result) = self.enhanced_locals.lambda_results.get(&e) {
            return function_result_enhancement(self.expr_types[e.0 as usize], result);
        }
        // A result read from the lambda's own inputs is marked only once its call is committed.
        if let Expr::Lambda { body, .. } = self.file.expr(e) {
            let result = super::conditional_branch::branch_value_expression(self.file, *body);
            return function_result_enhancement(
                self.expr_types[e.0 as usize],
                &self.value_enhancement(result),
            );
        }
        if let Some(marks) = self.branch_value_enhancement(e) {
            return marks;
        }
        if let Expr::Index { array, .. } = self.file.expr(e) {
            return self.indexed_value_enhancement(e, *array);
        }
        if let Some(constructor) = self.resolved_constructors.get(&e) {
            return self.constructor_result_enhancement(e, constructor);
        }
        if let Some(call) = self.resolved_super_calls.get(&e) {
            return if call.enhanced_result {
                TypeEnhancement::NONE.with_head(true)
            } else {
                TypeEnhancement::NONE
            };
        }
        if let Some(super::ExprLowering::ExtensionPropertyGet { access }) = self.expr_lowers.get(&e)
        {
            return self.extension_property_enhancement(e, &access.property.getter);
        }
        let Some(call) = self.resolved_calls.get(&e) else {
            // A Java getter read as a property produces the getter's result, marked where the
            // declaration is enhanced not-null, as for the call it stands for. A result over the
            // receiver's type parameters takes its marks from the receiver, which this read does
            // not bind. A receiver-less read, as of a Java static field, takes its getter's marks.
            let getter = match self.expr_lowers.get(&e) {
                Some(super::ExprLowering::MemberPropertyRead {
                    accessor: Some(accessor),
                    ..
                }) => Some(accessor.as_ref()),
                Some(super::ExprLowering::TopLevelPropertyGet(access)) => {
                    Some(&access.property.getter)
                }
                _ => None,
            };
            return getter
                .filter(|getter| getter.enhanced_result.declared.is_none())
                .map_or(TypeEnhancement::NONE, |getter| {
                    getter.enhanced_result.marks.clone()
                });
        };
        let receiver = self.receiver_marks(e);
        let explicit_type_arguments = self.has_checked_explicit_type_arguments(e);
        let arguments = (!explicit_type_arguments)
            .then(|| self.resolved_call_arg_slots.get(&e))
            .flatten();
        let marks = self.call_result_enhancement(call, receiver, arguments);
        if self.expr_types[e.0 as usize].is_nullable() {
            marks.declared()
        } else {
            marks
        }
    }

    /// The marks of the value the extension property read `e` produces through `getter`: the
    /// property's own type parameters take theirs from the receiver.
    fn extension_property_enhancement(
        &self,
        e: ExprId,
        getter: &crate::libraries::LibraryCallable,
    ) -> TypeEnhancement {
        let marks = getter.enhanced_result.marks.clone();
        let Some(signature) = getter.generic_sig.as_deref() else {
            return marks;
        };
        let (Some(declared), Some((receiver, receiver_marks))) =
            (signature.receiver, self.receiver_marks(e))
        else {
            return marks;
        };
        // A safe read takes its receiver only where that is not `null`.
        let receiver_marks = match self.file.expr(e) {
            Expr::SafeCall { .. } => receiver_marks.proven_present(),
            _ => receiver_marks,
        };
        let bindings = self.operand_parameter_marks(
            &signature.formals,
            Some((declared, receiver, receiver_marks)),
            &[],
        );
        marks.substitute(signature.ret, &|name| bindings.get(name).cloned())
    }

    /// The marks of `array[...]`: those of the selected `get` on `array`, or of the element where
    /// the array itself is indexed.
    fn indexed_value_enhancement(&self, e: ExprId, array: ExprId) -> TypeEnhancement {
        let receiver = (
            self.expr_types[array.0 as usize],
            self.value_enhancement(array),
        );
        match self.resolved_calls.get(&e) {
            Some(call) => self.call_result_enhancement(call, Some(receiver), None),
            None if receiver.0.non_null().array_elem().is_some() => receiver.1.argument(0).clone(),
            None => TypeEnhancement::NONE,
        }
    }

    /// The marks of a block, `if`, `when` or `try`, `None` for any other expression. A block keeps
    /// its trailing expression's marks. A conditional or `try` preserves `EnhancedNullability` at its
    /// head when its common supertype matches its first non-`Nothing` branch and that branch is
    /// marked, while its value warns on use only when every branch does. An elvis keeps no mark,
    /// as in kotlinc.
    fn branch_value_enhancement(&self, e: ExprId) -> Option<TypeEnhancement> {
        let branches = match self.file.expr(e) {
            Expr::Block { trailing, .. } => {
                return Some(
                    trailing.map_or(TypeEnhancement::NONE, |tail| self.value_enhancement(tail)),
                );
            }
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => vec![*then_branch, *else_branch],
            Expr::When { arms, .. } => arms.iter().map(|arm| arm.body).collect(),
            Expr::Try { body, catches, .. } => std::iter::once(*body)
                .chain(catches.iter().map(|catch| catch.body))
                .collect::<Vec<_>>(),
            _ => return None,
        };
        let warns = !branches.is_empty()
            && branches
                .iter()
                .all(|&branch| self.value_enhancement(branch).warns_on_use());
        let joined = self.expr_types[e.0 as usize];
        let head = !joined.admits_null()
            && !matches!(joined, Ty::Unit | Ty::Nothing | Ty::Error)
            && branches
                .iter()
                .copied()
                .find(|&branch| self.expr_types[branch.0 as usize] != Ty::Nothing)
                .is_some_and(|first| {
                    self.expr_types[first.0 as usize] == joined
                        && self.value_enhancement(first).head()
                });
        Some(
            TypeEnhancement::NONE
                .with_head(head)
                .with_use_warning(warns),
        )
    }

    /// Whether the value passed to `parameter` of the member call `call` is expected at a type
    /// kotlinc marks `EnhancedNullability`: the parameter is declared as a class type parameter
    /// that the receiver binds to a marked type argument (`every { javaGetter() } returns value`).
    /// Such an expected type accepts `null`, so the argument is not guarded.
    pub(super) fn parameter_expectation_is_enhanced(
        &self,
        call: ExprId,
        member: &crate::libraries::LibraryMember,
        parameter: usize,
    ) -> bool {
        let Some(declared) = member
            .declared_params
            .as_deref()
            .filter(|declared| declared.len() == member.params.len())
            .and_then(|declared| declared.get(parameter))
        else {
            return false;
        };
        let TyKind::TyParam(name, _) = declared.kind() else {
            return false;
        };
        let (Some(owner), Some(receiver)) = (member.owner, self.checked_call_receiver(call)) else {
            return false;
        };
        let mut bindings = HashMap::default();
        self.bind_class_parameters(
            owner,
            self.expr_types[receiver.0 as usize],
            &self.value_enhancement(receiver),
            &mut bindings,
        );
        bindings
            .get(name.as_str())
            .is_some_and(|marks| marks.head())
    }

    /// The marks of the object the constructor call `e` creates: its classifier's type arguments
    /// inferred from the arguments take their marks (`Box(entries.firstOf())` is a box of a marked
    /// entry). The created object itself is never marked.
    fn constructor_result_enhancement(
        &self,
        e: ExprId,
        constructor: &ResolvedConstructor,
    ) -> TypeEnhancement {
        let member = match constructor {
            ResolvedConstructor::Plain { member, .. }
            | ResolvedConstructor::PlainSlots { member, .. } => member,
            ResolvedConstructor::Synthetic { ctor, .. } => &ctor.declaration,
            ResolvedConstructor::Source {
                owner,
                declaration_params,
                ..
            } => {
                if self.has_checked_explicit_type_arguments(e) {
                    return TypeEnhancement::NONE;
                }
                let Some(arguments) = self.resolved_call_arg_slots.get(&e) else {
                    return TypeEnhancement::NONE;
                };
                let Some(classifier) = self.resolver().classifier(*owner) else {
                    return TypeEnhancement::NONE;
                };
                let formals = crate::types::TyParamName::all(classifier.type_params());
                let mut bindings = HashMap::default();
                bind_type_parameters(
                    self,
                    &formals,
                    declaration_params,
                    None,
                    &arguments.argument_bindings,
                    &mut bindings,
                );
                let argument_count = self.expr_types[e.0 as usize].type_args().len();
                return TypeEnhancement::new(
                    false,
                    formals
                        .iter()
                        .take(argument_count)
                        .map(|name| bindings.get(name.as_str()).cloned().unwrap_or_default())
                        .collect(),
                );
            }
        };
        let Some(signature) = member.generic_sig.as_ref() else {
            return TypeEnhancement::NONE;
        };
        if self.has_checked_explicit_type_arguments(e) {
            return TypeEnhancement::NONE;
        }
        let Some(arguments) = self.resolved_call_arg_slots.get(&e) else {
            return TypeEnhancement::NONE;
        };
        let mut bindings = HashMap::default();
        bind_callable_parameters(self, signature, None, arguments, &mut bindings);
        TypeEnhancement::NONE.substitute(signature.ret, &|name| bindings.get(name).cloned())
    }

    /// The marks of the value `call` produces on a `receiver` of the given type and marks, its
    /// own type parameters inferred from `arguments` when they were inferred from them alone.
    pub(super) fn call_result_enhancement(
        &self,
        call: &ResolvedCall,
        receiver: Option<(Ty, TypeEnhancement)>,
        arguments: Option<&super::SelectedArgumentCommitment>,
    ) -> TypeEnhancement {
        let target = call.selected_result_target();
        let Some((enhanced, head)) = target.enhancement else {
            return TypeEnhancement::NONE;
        };
        let marks = enhanced.with_head(head);
        let mut bindings = HashMap::default();
        if let (
            Some(super::selected_result_publication::DispatchBinding::Explicit(owner)),
            Some((receiver_ty, receiver_marks)),
        ) = (target.dispatch, &receiver)
        {
            self.bind_class_parameters(owner, *receiver_ty, receiver_marks, &mut bindings);
        }
        if let (Some(signature), Some(arguments)) = (target.signature, arguments) {
            let receiver = receiver.filter(|_| target.receiver_parameter);
            bind_callable_parameters(self, signature, receiver.as_ref(), arguments, &mut bindings);
        }
        if bindings.is_empty() {
            marks
        } else {
            marks.substitute(target.declared, &|name| bindings.get(name).cloned())
        }
    }

    /// Bind the type parameters of `owner` to the marks of the matching type arguments of a
    /// receiver of type `receiver` with `marks`, seen as `owner`.
    pub(super) fn bind_class_parameters(
        &self,
        owner: TypeName,
        receiver: Ty,
        marks: &TypeEnhancement,
        bindings: &mut HashMap<String, TypeEnhancement>,
    ) {
        let Some((_, view)) = self.supertype_view(receiver, marks, owner) else {
            return;
        };
        let Some(class) = self.resolver().classifier(owner) else {
            return;
        };
        for (index, parameter) in class.type_params().iter().enumerate() {
            let argument = view.argument(index);
            if !argument.is_none() {
                bindings.insert(parameter.clone(), argument.clone());
            }
        }
    }

    /// A value of type `actual` with `marks`, seen as its supertype `target`: that supertype as
    /// `actual` applies it, and its marks. A supertype's type arguments are expressions over the
    /// subtype's own parameters, so the marks follow by substituting those parameters' marks.
    fn supertype_view(
        &self,
        actual: Ty,
        marks: &TypeEnhancement,
        target: TypeName,
    ) -> Option<(Ty, TypeEnhancement)> {
        let actual = actual.non_null();
        let class = actual.kotlin_class_internal()?;
        if class == target {
            return Some((actual, marks.clone()));
        }
        let source = self.fed_source();
        let (_, applied, _) = crate::symbol_resolver::applied_hierarchy(&source, actual)
            .into_iter()
            .find(|(owner, _, _)| *owner == target)?;
        if !marks.has_marked_arguments() {
            return Some((applied, marks.with_arguments(Vec::new())));
        }
        let declaration = self.resolver().classifier(class)?;
        let parameters = declaration.type_params();
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let symbolic = Ty::obj_args_name(
            class,
            &parameters
                .iter()
                .map(|parameter| Ty::ty_param(parameter, any))
                .collect::<Vec<_>>(),
        );
        let (_, symbolic_view, _) = crate::symbol_resolver::applied_hierarchy(&source, symbolic)
            .into_iter()
            .find(|(owner, _, _)| *owner == target)?;
        let parameter_marks = |name: &str| {
            parameters
                .iter()
                .position(|parameter| parameter == name)
                .map(|index| marks.argument(index).clone())
        };
        let view_marks = marks.with_arguments(
            symbolic_view
                .type_args()
                .iter()
                .map(|&argument| TypeEnhancement::NONE.substitute(argument, &parameter_marks))
                .collect(),
        );
        Some((applied, view_marks))
    }
}

/// A lambda input the call solved to `solved` for the declared input `declared`: when `declared`
/// is one of the call's `flexible` formals the input is the flexible `solved!`, the way kotlinc
/// types a lambda over the elements of a Java collection, and any other input is unchanged.
pub(super) fn flexible_input(
    declared: Ty,
    solved: Ty,
    flexible: &[crate::types::TyParamName],
) -> Ty {
    match declared.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _)
            if flexible.iter().any(|formal| formal.as_str() == name)
                && !solved.admits_null()
                && !solved.is_platform_nullable() =>
        {
            Ty::platform_nullable(solved)
        }
        _ => solved,
    }
}

/// The inputs of the function type `applied`, declared as `declared`, that
/// [`flexible_function_inputs`] makes flexible, as bits over its parameters.
pub(super) fn flexible_input_bits(
    declared: Ty,
    applied: Ty,
    flexible: &[crate::types::TyParamName],
) -> u32 {
    let (TyKind::Fun(declared), TyKind::Fun(signature)) =
        (declared.non_null().kind(), applied.non_null().kind())
    else {
        return 0;
    };
    declared
        .params
        .iter()
        .zip(&signature.params)
        .enumerate()
        .filter(|&(_, (&declared, &solved))| flexible_input(declared, solved, flexible) != solved)
        .fold(0, |bits, (index, _)| bits | 1 << index.min(31))
}

/// The function type `applied` of a lambda parameter declared as `declared`, with the inputs of
/// the call's `flexible` formals flexible.
pub(super) fn flexible_function_inputs(
    declared: Ty,
    applied: Ty,
    flexible: &[crate::types::TyParamName],
) -> Ty {
    if flexible.is_empty() {
        return applied;
    }
    let (TyKind::Fun(declared), TyKind::Fun(signature)) =
        (declared.non_null().kind(), applied.non_null().kind())
    else {
        return applied;
    };
    if declared.params.len() != signature.params.len() {
        return applied;
    }
    let params = declared
        .params
        .iter()
        .zip(&signature.params)
        .map(|(&declared, &solved)| flexible_input(declared, solved, flexible))
        .collect();
    applied.rewrap_nullability(signature.with_components(params, signature.ret))
}

impl Checker<'_> {
    /// The parameter types the selected call's lambda arguments are checked against once selection
    /// has committed, with the lambda inputs of its flexible formals flexible. A call with named
    /// arguments keeps them as selected: their order is not the declaration's. Each lambda records
    /// which of its inputs carry `EnhancedNullability`.
    pub(super) fn flexible_applied_params(
        &mut self,
        call: ExprId,
        args: &[ExprId],
        selected: &super::SelectedCallable,
    ) -> Vec<Ty> {
        let mut params = selected.applied_params().into_owned();
        let declared = selected.semantic_params();
        let named = self
            .file
            .call_arg_names
            .get(&call.0)
            .is_some_and(|names| names.iter().any(Option::is_some));
        let (Some(generic), Some(receiver), false) = (
            selected.generic_sig.as_ref(),
            self.call_receiver(call),
            named,
        ) else {
            return params;
        };
        let values = declared.get(selected.context_count..).unwrap_or_default();
        let arguments = values
            .iter()
            .copied()
            .zip(args.iter().copied())
            .collect::<Vec<_>>();
        let flexible = self.marked_type_parameters(
            &generic.formals,
            generic.receiver.map(|declared| (declared, receiver)),
            &arguments,
        );
        let applied = params.iter_mut().skip(selected.context_count);
        for ((applied, &declared), &argument) in applied.zip(values).zip(args) {
            let flexible_ty = flexible_function_inputs(declared, *applied, &flexible);
            if matches!(self.file.expr(argument), crate::ast::Expr::Lambda { .. }) {
                let inputs = flexible_input_bits(declared, *applied, &flexible);
                self.update_lambda_info(argument, |info| info.enhanced_inputs = inputs);
            }
            *applied = flexible_ty;
        }
        params
    }

    /// The receiver expression of the written call `receiver.name(..)`.
    pub(super) fn call_receiver(&self, call: ExprId) -> Option<ExprId> {
        let crate::ast::Expr::Call { callee, .. } = self.file.expr(call) else {
            return None;
        };
        let crate::ast::Expr::Member { receiver, .. } = self.file.expr(*callee) else {
            return None;
        };
        Some(*receiver)
    }

    /// The callable's own type parameters that every value constraining them marks, as
    /// `EnhancedNullability`: the receiver and the checked, non-lambda arguments, each paired with
    /// the declared type it is passed to. A lambda's input of such a parameter is flexible
    /// (`Int!`), as kotlinc gives `it` for `javaMap.values.removeAll { .. }`.
    pub(super) fn marked_type_parameters(
        &self,
        formals: &[crate::types::TyParamName],
        receiver: Option<(Ty, ExprId)>,
        arguments: &[(Ty, ExprId)],
    ) -> Vec<crate::types::TyParamName> {
        let receiver = receiver.map(|(declared, value)| {
            let actual = self.expr_types[value.0 as usize];
            (declared, actual, self.value_enhancement(value))
        });
        let marks = self.operand_parameter_marks(formals, receiver, arguments);
        formals
            .iter()
            .filter(|formal| {
                marks
                    .get(formal.as_str())
                    .is_some_and(TypeEnhancement::head)
            })
            .cloned()
            .collect()
    }

    /// The marks the values of a call that are not lambdas give the callee's `formals`, before
    /// its lambdas' own types are known. The receiver is its declared type, its own type and its
    /// marks, as it need not be written.
    pub(super) fn operand_parameter_marks(
        &self,
        formals: &[crate::types::TyParamName],
        receiver: Option<(Ty, Ty, TypeEnhancement)>,
        arguments: &[(Ty, ExprId)],
    ) -> HashMap<String, TypeEnhancement> {
        if formals.is_empty() {
            return HashMap::default();
        }
        let mut constraints: HashMap<String, Vec<TypeEnhancement>> = HashMap::default();
        if let Some((declared, actual, marks)) = receiver {
            if actual != Ty::Error && !actual.mentions_pending() {
                constrain(self, formals, declared, actual, &marks, &mut constraints);
            }
        }
        for &(declared, value) in arguments {
            if matches!(self.file.expr(value), crate::ast::Expr::Lambda { .. }) {
                continue;
            }
            let actual = self.expr_types[value.0 as usize];
            if actual == Ty::Error || actual.mentions_pending() {
                continue;
            }
            let marks = self.value_enhancement(value);
            constrain(self, formals, declared, actual, &marks, &mut constraints);
        }
        constraints
            .into_iter()
            .map(|(name, marks)| {
                let met = marks
                    .iter()
                    .skip(1)
                    .fold(marks[0].clone(), |met, next| met.meet(next));
                (name, met)
            })
            .collect()
    }
}

/// Bind a callable's own type parameters to the marks of the values its declared receiver and
/// value parameters take. A parameter constrained by several values is marked only where all of
/// them are; one constrained by none is left unbound.
fn bind_callable_parameters(
    checker: &Checker<'_>,
    signature: &GenericSig,
    receiver: Option<&(Ty, TypeEnhancement)>,
    arguments: &super::SelectedArgumentCommitment,
    bindings: &mut HashMap<String, TypeEnhancement>,
) {
    bind_type_parameters(
        checker,
        &signature.formals,
        &signature.params,
        receiver
            .zip(signature.receiver.as_ref())
            .map(|(actual, declared)| (*declared, actual)),
        &arguments.argument_bindings,
        bindings,
    );
}

fn bind_type_parameters(
    checker: &Checker<'_>,
    formals: &[crate::types::TyParamName],
    parameters: &[Ty],
    receiver: Option<(Ty, &(Ty, TypeEnhancement))>,
    arguments: &[super::SelectedArgumentBinding],
    bindings: &mut HashMap<String, TypeEnhancement>,
) {
    if formals.is_empty() {
        return;
    }
    let mut constraints: HashMap<String, Vec<TypeEnhancement>> = HashMap::default();
    if let Some((declared, (actual, marks))) = receiver {
        constrain(checker, formals, declared, *actual, marks, &mut constraints);
    }
    for binding in arguments {
        let Some(&parameter) = parameters.get(binding.parameter) else {
            continue;
        };
        let declared = if binding.vararg_element {
            parameter.array_read_elem().unwrap_or(parameter)
        } else {
            parameter
        };
        let actual = checker.expr_types[binding.argument.0 as usize];
        let marks = checker.value_enhancement(binding.argument);
        // What a lambda literal takes comes from the call, so only its result constrains it.
        let lambda = matches!(
            checker.file.expr(binding.argument),
            crate::ast::Expr::Lambda { .. }
        );
        match function_enhancement_positions(declared, actual, &marks) {
            Some(mut positions) if lambda => {
                if let Some((declared, actual, marks)) = positions.pop() {
                    constrain(checker, formals, declared, actual, &marks, &mut constraints);
                }
            }
            _ => constrain(checker, formals, declared, actual, &marks, &mut constraints),
        }
    }
    for (name, marks) in constraints {
        let met = marks
            .iter()
            .skip(1)
            .fold(marks[0].clone(), |met, next| met.meet(next));
        if !met.is_none() {
            bindings.insert(name, met);
        }
    }
}

/// Collect the marks a value of type `actual` with `marks` gives the callable's type parameters
/// occurring in the `declared` parameter type it is passed to.
fn constrain(
    checker: &Checker<'_>,
    formals: &[crate::types::TyParamName],
    declared: Ty,
    actual: Ty,
    marks: &TypeEnhancement,
    constraints: &mut HashMap<String, Vec<TypeEnhancement>>,
) {
    if let Some(positions) = function_enhancement_positions(declared, actual, marks) {
        for (declared, actual, marks) in positions {
            constrain(checker, formals, declared, actual, &marks, constraints);
        }
        return;
    }
    super::selected_result_publication::constrain_parameters(
        formals,
        declared,
        actual,
        marks,
        constraints,
        super::selected_result_publication::StarProjectionPolicy::Stop,
        &mut |actual, marks, owner| {
            let actual = {
                let other = actual.non_null();
                match other.kind() {
                    TyKind::InProjection(inner) | TyKind::OutProjection(inner) => inner,
                    _ => other,
                }
            };
            let (view, view_marks) = checker.supertype_view(actual, marks, owner)?;
            let facts = (0..view.type_args().len())
                .map(|index| view_marks.argument(index).clone())
                .collect();
            Some((view, facts))
        },
    );
}

/// Put a checked lambda result at the result position of its semantic function type. Function
/// parameters have no result-derived marks; the layout follows the same parameter-then-result
/// order used by Kotlin metadata.
fn function_result_enhancement(function: Ty, result: &TypeEnhancement) -> TypeEnhancement {
    let TyKind::Fun(signature) = function.non_null().kind() else {
        return TypeEnhancement::NONE;
    };
    let mut arguments = vec![TypeEnhancement::NONE; signature.params.len()];
    arguments.push(result.clone());
    TypeEnhancement::new(false, arguments)
}

/// Align the enhancement positions of one semantic function argument with the function type a
/// selected generic parameter declares. `Some` means the declared type was a function and owns the
/// result, including an empty vector when the actual function shape cannot be correlated.
fn function_enhancement_positions(
    declared: Ty,
    actual: Ty,
    marks: &TypeEnhancement,
) -> Option<Vec<(Ty, Ty, TypeEnhancement)>> {
    let TyKind::Fun(declared) = declared.non_null().kind() else {
        return None;
    };
    let TyKind::Fun(actual) = actual.non_null().kind() else {
        return Some(Vec::new());
    };
    if declared.suspend != actual.suspend
        || declared.context_count != actual.context_count
        || declared.has_receiver != actual.has_receiver
        || declared.params.len() != actual.params.len()
    {
        return Some(Vec::new());
    }
    let mut positions = declared
        .params
        .iter()
        .copied()
        .zip(actual.params.iter().copied())
        .enumerate()
        .map(|(index, (declared, actual))| (declared, actual, marks.argument(index).clone()))
        .collect::<Vec<_>>();
    positions.push((
        declared.ret,
        actual.ret,
        marks.argument(declared.params.len()).clone(),
    ));
    Some(positions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked() -> TypeEnhancement {
        TypeEnhancement::new(true, Vec::new())
    }

    #[test]
    fn lambda_result_marks_occupy_only_the_function_result_position() {
        let nested = TypeEnhancement::new(false, vec![marked()]);
        let function = Ty::fun(
            vec![Ty::Int],
            Ty::obj_args("kotlin/collections/Set", &[Ty::String]),
        );

        assert_eq!(
            function_result_enhancement(function, &nested),
            TypeEnhancement::new(false, vec![TypeEnhancement::NONE, nested])
        );
    }

    #[test]
    fn generic_function_result_constraint_reads_the_terminal_value_marks() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal = Ty::ty_param("R", any);
        let set = Ty::obj_args("kotlin/collections/Set", &[Ty::String]);
        let nested = TypeEnhancement::new(false, vec![marked()]);
        let marks = function_result_enhancement(Ty::fun(Vec::new(), set), &nested);

        assert_eq!(
            function_enhancement_positions(
                Ty::fun(Vec::new(), formal),
                Ty::fun(Vec::new(), set),
                &marks
            ),
            Some(vec![(formal, set, nested)])
        );
    }
}
