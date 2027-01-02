//! Emission-side admission for reading an `@InlineOnly` call's arguments in place.

use krusty::ir::{
    Callee, IrBinOp, IrBindingStability, IrExpr, IrFile, IrIntrinsic, IrTypeOp, NullCheck,
};
use krusty::libraries::InlineKind;
use krusty::types::TyKind;

use super::Emitter;

/// Each expression's marker-stream unit, and the units kotlinc cannot parse.
pub(super) type InlineArgumentUnits = (
    std::collections::HashMap<u32, u32>,
    std::collections::HashSet<u32>,
);

/// The facts about an argument's code that only emission knows: whether a node is written as
/// straight-line code with no local of its own.
pub(super) trait EmittedShape {
    /// A `New` is written as one constructor invoke, not as a guarded construction such as a
    /// nullable SAM wrapper's null check.
    fn plain_construction(&self, construction: u32) -> bool;
    /// A call is written as its operands and one invoke or instruction: it is not spliced from an
    /// inline body and is not a suspension point.
    fn plain_invoke(&self, call: u32) -> bool;
    /// A source `==`/`!=` keeps both operands on the stack: its realization stores neither.
    fn plain_equality(&self, equality: u32) -> bool;
    /// A type operation is written as its operand and its check or cast, with no temporary.
    fn plain_type_operation(&self, operation: u32) -> bool;
    /// A function value's invocation is written as its operands and one `invoke`: it is not a
    /// suspension point and no inline body replaces it.
    fn plain_function_invocation(&self, invocation: u32) -> bool;
    /// A read of the method's own continuation local, the trailing operand of a suspension point:
    /// one load, as kotlinc's `aload $completion`.
    fn plain_continuation_read(&self, read: u32) -> bool;
}

impl EmittedShape for Emitter<'_> {
    fn plain_construction(&self, construction: u32) -> bool {
        !self
            .sam_wrapper_realizations
            .is_nullable_construction(construction)
    }

    fn plain_equality(&self, equality: u32) -> bool {
        !self.equality_stores_operand(equality)
    }

    /// A non-null cast of anything but a stable local checks it through kotlinc's temporary.
    fn plain_type_operation(&self, operation: u32) -> bool {
        match self.ir.expr(operation) {
            IrExpr::TypeOp {
                op: IrTypeOp::CastNonNull,
                arg,
                ..
            } => {
                self.non_null_cast_check(operation, *arg, self.value_ty(*arg))
                    != super::type_operation_emission::NonNullCastCheck::Temporary
            }
            _ => true,
        }
    }

    /// An invocation of a function type beyond the numbered `FunctionN` interfaces passes its
    /// arguments in an array that kotlinc fills through a temporary, so it keeps the stored path.
    fn plain_function_invocation(&self, invocation: u32) -> bool {
        let numbered_arity = match self.ir.expr(invocation) {
            IrExpr::InvokeFunction { args, .. } => {
                args.len() <= krusty::jvm::names::MAX_NUMBERED_FUNCTION_ARITY
            }
            _ => true,
        };
        numbered_arity
            && !self.machine_suspensions.contains_key(&invocation)
            && !self.ir.suspend_calls.contains_key(&invocation)
            && !self.ir.inline_regions.contains(&invocation)
            && self.transformed_result(invocation).is_none()
    }

    fn plain_continuation_read(&self, read: u32) -> bool {
        self.reads_continuation_local(read)
    }

    fn plain_invoke(&self, call: u32) -> bool {
        if self.ir.compiled_inline_call(call).is_some() {
            return false;
        }
        // A suspension point inside a method kotlinc's coroutine transformer rewrites is its
        // operands, the `mark` stand-ins and one invoke: no local is stored until the transformer
        // spills the stack, so kotlinc moves it with the argument like any other call.
        if self.machine_suspensions.contains_key(&call)
            || self.ir.suspend_calls.contains_key(&call)
            || self.transformed_result(call).is_some()
        {
            return self.transformer_owns_method()
                && match self.ir.expr(call) {
                    IrExpr::MethodCall { .. } => true,
                    IrExpr::Call { callee, .. } => matches!(
                        &**callee,
                        Callee::Local { .. }
                            | Callee::ClassStatic { .. }
                            | Callee::CrossFile { .. }
                            | Callee::Virtual { .. }
                            | Callee::Static {
                                inline: InlineKind::None,
                                ..
                            }
                    ),
                    _ => false,
                };
        }
        match self.ir.expr(call) {
            // A member of a class in this file: its receiver, arguments and one invoke. An omitted
            // argument is the `$default` stub's zero, mask and marker constants.
            IrExpr::MethodCall { class, index, .. } => {
                let function = self.ir.classes[*class as usize].methods[*index as usize];
                !self.ir.suspend_funs.contains(&function)
            }
            IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
                ..
            } => match &**callee {
                Callee::Local { function, .. }
                | Callee::LocalDefault(function)
                | Callee::ClassStatic { function, .. } => !self.ir.suspend_funs.contains(function),
                Callee::Static {
                    inline: InlineKind::None,
                    ..
                } => true,
                Callee::Static {
                    owner,
                    name,
                    descriptor,
                    inline,
                } => {
                    // Kotlin evaluates nested in-place arguments before deciding whether the
                    // enclosing argument contains any local stores. A mandatory classpath splice
                    // can move with the argument when neither its operand transport nor its body
                    // writes a local.
                    if dispatch_receiver.is_some()
                        || self.default_call_operands.contains(call)
                        || args.iter().any(|&argument| {
                            self.ir
                                .logical_type(argument)
                                .unwrap_or_else(|| self.value_ty(argument))
                                .non_null()
                                .is_fun()
                        })
                    {
                        return false;
                    }
                    let owner = owner.render();
                    if !super::bytecode_inline_call::declaration_is_inline_only(
                        self.bodies,
                        &owner,
                        name,
                        descriptor,
                        *inline,
                    ) {
                        return false;
                    }
                    self.bodies
                        .body(&owner, name, descriptor)
                        .and_then(|body| {
                            krusty::jvm::method_node::MethodNode::read(
                                0x0008, name, descriptor, &body,
                            )
                            .ok()
                        })
                        .is_some_and(|body| {
                            krusty::jvm::inliner::inline_only_body_moves_with_its_arguments(&body)
                        })
                }
                // A sibling file's function is one `invokestatic`, and a member of a sibling-file
                // or classpath class one `invokevirtual`/`invokeinterface` (or the `invokestatic`
                // of a `@JvmStatic` or access bridge) over its sequenced operands. A `super` call is
                // one `invokespecial`.
                Callee::CrossFile { .. } | Callee::Virtual { .. } | Callee::Special { .. } => true,
                Callee::Intrinsic { operation, .. } => straight_line_intrinsic(operation),
                _ => false,
            },
            IrExpr::InvokeFunction { func, args, .. } => {
                !super::function_invocation::is_high_arity_function(args.len() as u8)
                    && !matches!(
                        self.ir.expr(*func),
                        IrExpr::GetValue(value) if self.inline_lambda_alias(*value).is_some()
                    )
                    && !args
                        .iter()
                        .any(|&argument| self.spills_operand_prefix(argument))
            }
            _ => false,
        }
    }
}

/// An intrinsic the backend writes as its operands and an instruction or invoke, with no
/// temporary: an array or string access, a comparison's `compare`, an enum's `name()`, `values()`,
/// or `entries`, a concrete `enumValueOf`, a `toString` of a nullable or unsigned value, a
/// primitive array's `newarray`, or a nullable floating-point `areEqual`. Reified `enumValueOf<T>`
/// stores its argument before its marker, `assert` throws, and `typeOf` builds a type, so those
/// keep the stored path.
fn straight_line_intrinsic(operation: &IrIntrinsic) -> bool {
    matches!(
        operation,
        IrIntrinsic::ArrayGet { .. }
            | IrIntrinsic::ArraySet { .. }
            | IrIntrinsic::ArraySize
            | IrIntrinsic::StringGet
            | IrIntrinsic::StringLength
            | IrIntrinsic::EnumOrdinal
            | IrIntrinsic::EnumName
            | IrIntrinsic::EnumValues { .. }
            | IrIntrinsic::EnumEntries { .. }
            | IrIntrinsic::NullableAnyToString { .. }
            | IrIntrinsic::PrimitiveCompare { .. }
            | IrIntrinsic::UnsignedCompare { .. }
            | IrIntrinsic::UnsignedToString { .. }
            | IrIntrinsic::PrimitiveArrayNew { .. }
            | IrIntrinsic::Ieee754Equals { .. }
    ) || matches!(
        operation,
        IrIntrinsic::EnumValueOf { classifier }
            if matches!(classifier.non_null().kind(), TyKind::Obj(..))
    )
}

/// Whether every argument's code can be moved to where the body loads it: kotlinc refuses the
/// move for a whole call when any argument's code stores a local or jumps out of itself.
pub(super) fn arguments_movable(ir: &IrFile, arguments: &[u32], shape: &dyn EmittedShape) -> bool {
    arguments
        .iter()
        .all(|&argument| evaluates_without_local_writes(ir, argument, shape))
}

/// Whether an expression's emitted code can neither store a local nor jump outside itself.
/// Deliberately narrow: an unlisted shape retains the ordinary stored-parameter path.
fn evaluates_without_local_writes(ir: &IrFile, expression: u32, shape: &dyn EmittedShape) -> bool {
    match ir.expr(expression) {
        IrExpr::GetValue(_)
        | IrExpr::Const(_)
        | IrExpr::ClassConst { .. }
        | IrExpr::GetStatic(_)
        | IrExpr::ExternalStaticField { .. }
        | IrExpr::ExternalStaticInstance { .. }
        | IrExpr::StaticInstance { .. }
        | IrExpr::SingletonValue { .. }
        | IrExpr::EnumValues { .. }
        | IrExpr::EnumEntries { .. }
        | IrExpr::EnumSwitchKey { .. }
        | IrExpr::UnitInstance => true,
        IrExpr::CurrentContinuation => shape.plain_continuation_read(expression),
        // `new; dup; <arguments>; invokespecial`: a direct construction stores nothing either, and an
        // omitted argument is the `$default` constructor's zero, mask and marker constants.
        IrExpr::New { args, .. } if shape.plain_construction(expression) => {
            arguments_movable(ir, args, shape)
        }
        // An ordinary function or getter invoke stores nothing: kotlinc's `sb.appendLine(word())`
        // keeps `sb` on the stack while `word()` runs where `appendLine`'s body loads its argument.
        IrExpr::Call {
            dispatch_receiver,
            args,
            ..
        } if shape.plain_invoke(expression) => {
            dispatch_receiver
                .is_none_or(|receiver| evaluates_without_local_writes(ir, receiver, shape))
                && arguments_movable(ir, args, shape)
        }
        // `aload g; invokeinterface invoke; checkcast`: a function value's invocation over its
        // operands stores nothing, as kotlinc's `check(g() == 21)` keeps the comparison in place.
        IrExpr::InvokeFunction { func, args, .. }
            if shape.plain_function_invocation(expression) =>
        {
            evaluates_without_local_writes(ir, *func, shape) && arguments_movable(ir, args, shape)
        }
        IrExpr::MethodCall { receiver, args, .. } if shape.plain_invoke(expression) => {
            evaluates_without_local_writes(ir, *receiver, shape)
                && args.iter().all(|argument| {
                    argument
                        .is_none_or(|argument| evaluates_without_local_writes(ir, argument, shape))
                })
        }
        // A statement whose value is discarded before the block's value (`getC().x` of a `const`
        // is `invokestatic getC; pop; bipush 42`) stores nothing while the block declares nothing.
        IrExpr::Block {
            stmts,
            value: Some(value),
        } => {
            arguments_movable(ir, stmts, shape) && evaluates_without_local_writes(ir, *value, shape)
        }
        // A primitive operator is its operands and one instruction, or for a comparison a jump
        // within the argument. kotlinc refuses only a jump that leaves the argument, so
        // `sb.appendLine(a < b)` and `sb.appendLine(if (c) x else y)` stay in place. An eager
        // `And`/`Or` in value position holds its left operand in a `BooleanOperand` temporary
        // (`binary_operation.rs`), so it keeps the stored path; source `&&`/`||` is a `When`.
        IrExpr::PrimitiveBinOp { op, lhs, rhs, .. }
            if !matches!(op, IrBinOp::And | IrBinOp::Or) =>
        {
            evaluates_without_local_writes(ir, *lhs, shape)
                && evaluates_without_local_writes(ir, *rhs, shape)
        }
        // A source `==` is its operands and an `areEqual`, `equals-impl` or a jump within the
        // argument, unless its realization stores an operand: `Int? == Int` keeps the `Int` in a
        // temporary, so kotlinc stores the whole argument as well.
        IrExpr::Equality { lhs, rhs, .. } if shape.plain_equality(expression) => {
            evaluates_without_local_writes(ir, *lhs, shape)
                && evaluates_without_local_writes(ir, *rhs, shape)
        }
        // A template is `String.valueOf`, a `StringBuilder` chain or one `invokedynamic` over
        // its parts.
        IrExpr::StringConcat(parts, ..) => arguments_movable(ir, parts, shape),
        // `invokedynamic` over the captured values: a lambda literal stores nothing, as kotlinc's
        // `error("${items.joinToString { it.name }}")` keeps the exception on the stack while the
        // template is built.
        // A lambda converted to a nullable SAM type goes through a null-checked store.
        IrExpr::Lambda { captures, sam, .. }
            if !sam.as_ref().is_some_and(|target| target.nullable) =>
        {
            arguments_movable(ir, captures, shape)
        }
        IrExpr::KClassLiteral { value, .. } => {
            value.is_none_or(|value| evaluates_without_local_writes(ir, value, shape))
        }
        // `reifiedOperationMarker(4, "T")`, erased class literal, and `Reflection.getOrCreateKotlinClass`
        // leave everything on the stack and declare no locals.
        IrExpr::ReifiedClassMarker { .. } => true,
        IrExpr::PrimitiveNeg { operand, .. } => evaluates_without_local_writes(ir, *operand, shape),
        // `E.valueOf(name)`: the name and one `invokestatic`.
        IrExpr::EnumValueOf { arg, .. } => evaluates_without_local_writes(ir, *arg, shape),
        IrExpr::When { branches, .. } => branches.iter().all(|&(condition, result)| {
            condition.is_none_or(|condition| evaluates_without_local_writes(ir, condition, shape))
                && evaluates_without_local_writes(ir, result, shape)
        }),
        // `getfield`, a property accessor's invoke and a `!!` check store nothing and stay in place:
        // kotlinc's `h.items += F()` evaluates the receiver where `plusAssign`'s body loads it. A
        // `lateinit` field read's guard branches only within the argument, which kotlinc moves too.
        IrExpr::GetField { receiver, .. }
        | IrExpr::EnclosingInstance { receiver, .. }
        | IrExpr::RefGet {
            holder: receiver, ..
        }
        | IrExpr::LateinitCheck {
            operand: receiver, ..
        }
        | IrExpr::LateinitInitialized { receiver, .. }
        | IrExpr::NewArray { size: receiver, .. } => {
            evaluates_without_local_writes(ir, *receiver, shape)
        }
        // A source `!!` is the value, a `dup` and `checkNotNull`. An implicit check over a Java
        // value is lowered through a temporary the argument's code stores, so kotlinc keeps the
        // whole call on the stored path: `String(out.toByteArray())` evaluates the array first.
        IrExpr::NotNullAssert {
            operand,
            check: NullCheck::Source,
        } => evaluates_without_local_writes(ir, *operand, shape),
        // An implicit check over a stable local reads the local again after the check, as a
        // non-null cast does: nothing is stored, so `String(out.toByteArray(), cs)` over a
        // platform-typed `out` keeps `new String` ahead of the argument's code.
        IrExpr::NotNullAssert { operand, check }
            if check.is_implicit()
                && matches!(ir.expr(*operand), IrExpr::GetValue(_))
                && ir.binding_read_stability.get(operand) == Some(&IrBindingStability::Stable) =>
        {
            true
        }
        IrExpr::PropertyRead { receiver, .. }
        | IrExpr::EnumEntry {
            self_receiver: receiver,
            ..
        } => receiver.is_none_or(|receiver| evaluates_without_local_writes(ir, receiver, shape)),
        // A type operation is its operand and a `checkcast`, an `instanceof` or a `TypeIntrinsics`
        // invoke, and an `is T?` branches only within the argument: kotlinc's
        // `sb.appendLine(x as Any)` and `sb.appendLine(x is CharSequence)` stay in place. A
        // non-null cast that checks a value other than a stable local stores it first. An `as?`
        // reaches common IR as its expansion: a `when` over the check, inside a `Block` that
        // declares a temporary for an operand it cannot read twice.
        IrExpr::TypeOp { arg, .. } if shape.plain_type_operation(expression) => {
            evaluates_without_local_writes(ir, *arg, shape)
        }
        // `reifiedOperationMarker` + `instanceof`/`checkcast` (and optional in-place negation) store
        // no locals either; only the operand's own emission decides movability.
        IrExpr::ReifiedTypeOp { arg, .. } => evaluates_without_local_writes(ir, *arg, shape),
        // An empty vararg is `iconst_0; anewarray` (or `newarray`). Nothing is stored, so an
        // `@InlineOnly` body that loads the parameter twice can duplicate the array on the stack.
        // An element makes the builder store the array, and that call keeps its parameter slots.
        IrExpr::Vararg { elements, .. } if elements.is_empty() => true,
        _ => false,
    }
}

impl Emitter<'_> {
    /// Whether kotlinc skips its in-place argument transformation for the unit holding `call`: the
    /// method being emitted, or the body of one lambda an inline call expands (each body is its own
    /// marker stream, transformed before it is spliced). `IrInlineCodegen.genValueAndPut` writes an
    /// argument's END marker once the value is a local read, whether or not the call writes the
    /// matching START and call markers (only a call whose arguments may be placed in place does).
    /// One `@InlineOnly` call that is not placed in place and reads a caller local as an argument
    /// (`println(v)`) leaves a stray END, the marker grammar no longer parses, and
    /// `InplaceArgumentsMethodTransformer` leaves every call of that unit's arguments stored: it
    /// only strips the markers.
    pub(super) fn inline_arguments_poisoned(&self, call: u32) -> bool {
        let (unit_of, poisoned) = self.inline_argument_units.get_or_init(|| {
            let mut unit_of = std::collections::HashMap::new();
            let mut poisoned = std::collections::HashSet::new();
            let Some(root) = self
                .function
                .and_then(|function| self.ir.functions[function as usize].body)
            else {
                return (unit_of, poisoned);
            };
            let mut pending = vec![(root, root)];
            while let Some((expression, unit)) = pending.pop() {
                if unit_of.insert(expression, unit).is_some() {
                    continue;
                }
                if self.leaves_stray_argument_end(expression) {
                    poisoned.insert(unit);
                }
                self.for_each_body_child(expression, &mut |child, expanded| {
                    pending.push((child, if expanded { child } else { unit }));
                });
            }
            (unit_of, poisoned)
        });
        unit_of
            .get(&call)
            .is_some_and(|unit| poisoned.contains(unit))
    }

    /// The children of `expression` whose code lands in the method being emitted, and whether each
    /// starts a unit of its own. A lambda's `inline_body` is its own function's template, in its own
    /// value numbering: it joins this method only where an inline call expands the literal, as a
    /// unit of its own, so any other lambda contributes its captures alone.
    fn for_each_body_child(&self, expression: u32, visit: &mut impl FnMut(u32, bool)) {
        match self.ir.expr(expression) {
            IrExpr::Lambda { captures, .. } => {
                captures.iter().for_each(|&capture| visit(capture, false))
            }
            IrExpr::Block {
                stmts,
                value: Some(value),
            } if stmts
                .iter()
                .any(|&statement| self.opens_lambda_frame(statement)) =>
            {
                stmts.iter().for_each(|&statement| visit(statement, false));
                visit(*value, true);
            }
            IrExpr::Call { args, .. } => {
                krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                    let expanded = args.iter().enumerate().any(|(index, &argument)| {
                        argument == child
                            && (0..=1).any(|leading| {
                                self.is_inlined_literal(expression, leading, index, argument)
                                    == Ok(true)
                            })
                    });
                    visit(child, false);
                    if expanded {
                        if let IrExpr::Lambda {
                            inline_body: Some(body),
                            ..
                        } = self.ir.expr(child)
                        {
                            visit(*body, true);
                        }
                    }
                });
            }
            _ => krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                visit(child, false)
            }),
        }
    }

    /// Whether `statement` is the frame marker an inline expansion opens for a lambda body: the
    /// block's value is then that body, a marker stream of its own.
    fn opens_lambda_frame(&self, statement: u32) -> bool {
        matches!(self.ir.expr(statement), IrExpr::InlineFrameMarker)
            && matches!(
                self.ir.debug_local_provenance(statement),
                Some(krusty::ir::IrDebugLocalProvenance::LambdaFrameMarker { .. })
            )
    }

    /// A classpath `@InlineOnly` static call whose arguments are not placed in place but one of
    /// which (an extension receiver excepted) is a plain caller local.
    fn leaves_stray_argument_end(&self, call: u32) -> bool {
        if matches!(
            self.ir.expr(call),
            IrExpr::InvokeFunction {
                stray_argument_end: true,
                ..
            }
        ) {
            return true;
        }
        let IrExpr::Call {
            callee,
            dispatch_receiver: None,
            args,
        } = self.ir.expr(call)
        else {
            return false;
        };
        let Callee::Static {
            owner,
            name,
            descriptor,
            inline,
        } = &**callee
        else {
            return false;
        };
        if self.default_call_operands.contains(call)
            || !self
                .call_is_inline_only(call, &owner.render(), name, descriptor, *inline)
                .unwrap_or(false)
        {
            return false;
        }
        let function_typed = |argument: u32| {
            self.ir
                .logical_type(argument)
                .unwrap_or_else(|| self.value_ty(argument))
                .non_null()
                .is_fun()
        };
        let placed_in_place = !args.is_empty()
            && !args.iter().any(|&argument| function_typed(argument))
            && self
                .bodies
                .body(&owner.render(), name, descriptor)
                .and_then(|body| {
                    krusty::jvm::method_node::MethodNode::read(0x0008, name, descriptor, &body).ok()
                })
                .is_some_and(|declared| {
                    krusty::jvm::inliner::can_inline_arguments_in_place(&declared)
                });
        !placed_in_place
            && args.iter().enumerate().any(|(index, &argument)| {
                self.inline_argument_omits_line(call, 0, index, true, argument)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{arguments_movable, straight_line_intrinsic, EmittedShape};
    use krusty::ir::{
        EnumValueOfDeclaration, IrBinOp, IrExpr, IrFile, IrIntrinsic, IrSamMethod, IrSamPlacement,
        IrSamTarget, IrTypeOp,
    };
    use krusty::types::{type_name, Ty};

    /// Every construction, invoke and equality is plain: only the operator's own emission is in
    /// question.
    struct Plain;

    impl EmittedShape for Plain {
        fn plain_construction(&self, _: u32) -> bool {
            true
        }
        fn plain_invoke(&self, _: u32) -> bool {
            true
        }
        fn plain_equality(&self, _: u32) -> bool {
            true
        }
        fn plain_type_operation(&self, _: u32) -> bool {
            true
        }
        fn plain_function_invocation(&self, _: u32) -> bool {
            true
        }
        fn plain_continuation_read(&self, _: u32) -> bool {
            true
        }
    }

    struct NonPlainInvoke;

    impl EmittedShape for NonPlainInvoke {
        fn plain_construction(&self, _: u32) -> bool {
            true
        }
        fn plain_invoke(&self, _: u32) -> bool {
            false
        }
        fn plain_equality(&self, _: u32) -> bool {
            true
        }
        fn plain_type_operation(&self, _: u32) -> bool {
            true
        }
        fn plain_function_invocation(&self, _: u32) -> bool {
            false
        }
        fn plain_continuation_read(&self, _: u32) -> bool {
            false
        }
    }

    fn sam_target(nullable: bool) -> IrSamTarget {
        IrSamTarget {
            classifier: type_name("test/Sam"),
            method: "run".to_string(),
            method_target: IrSamMethod::FunctionTypeInvoke,
            parameters: Vec::new(),
            contravariant_parameters: Vec::new(),
            result: Ty::Unit,
            declared_parameters: Vec::new(),
            declared_result: Ty::Unit,
            interface_parameters: Vec::new(),
            interface_result: Ty::Unit,
            context_count: 0,
            has_receiver: false,
            suspend: false,
            source_suspend: false,
            requires_object_dispatch: false,
            class_realization: false,
            overridden_results: Vec::new(),
            dispatch_methods: Vec::new(),
            default_methods: Vec::new(),
            function_adapter: false,
            wraps_function_value: nullable,
            nullable,
            kotlin_interface: true,
            parameter_identities: Vec::new(),
            type_parameters: Vec::new(),
            placement: IrSamPlacement::ThisFile,
        }
    }

    fn operator(op: IrBinOp) -> (IrFile, u32) {
        let mut ir = IrFile::default();
        let lhs = ir.add_expr(IrExpr::GetValue(0));
        let rhs = ir.add_expr(IrExpr::GetValue(1));
        let expression = ir.add_expr(IrExpr::primitive_bin_op(op, lhs, rhs));
        (ir, expression)
    }

    /// Eager `And`/`Or` (range membership, a suspend dispatch) stores its left operand in value
    /// position, so the call keeps its stored arguments. The bitwise `and` stores nothing.
    #[test]
    fn an_eager_boolean_connective_keeps_the_stored_path() {
        for op in [IrBinOp::And, IrBinOp::Or] {
            let (ir, expression) = operator(op);
            assert!(!arguments_movable(&ir, &[expression], &Plain), "{op:?}");
        }
        let (ir, expression) = operator(IrBinOp::BitAnd);
        assert!(arguments_movable(&ir, &[expression], &Plain));
    }

    /// Reified type operations and class markers only store locals if their own operand does,
    /// so `@InlineOnly` arguments like `x is T` stay in place for constant-condition folding.
    #[test]
    fn reified_type_operations_and_class_markers_keep_operand_movability() {
        let mut ir = IrFile::default();
        let param = ir.add_expr(IrExpr::GetValue(0));
        let is_t = ir.add_expr(IrExpr::ReifiedTypeOp {
            op: IrTypeOp::InstanceOf,
            arg: param,
            name: "T".to_string(),
            erased: type_name("kotlin/Any"),
        });
        let class_marker = ir.add_expr(IrExpr::ReifiedClassMarker {
            name: "T".to_string(),
            erased: type_name("kotlin/Any"),
            kclass: true,
        });
        assert!(arguments_movable(&ir, &[is_t, class_marker], &Plain));

        let (mut unmovable, and_expr) = operator(IrBinOp::And);
        let is_t_over_and = unmovable.add_expr(IrExpr::ReifiedTypeOp {
            op: IrTypeOp::InstanceOf,
            arg: and_expr,
            name: "T".to_string(),
            erased: type_name("kotlin/Any"),
        });
        assert!(!arguments_movable(&unmovable, &[is_t_over_and], &Plain));
    }

    #[test]
    fn shared_cell_lateinit_enum_singleton_class_const_and_new_array_stay_in_place() {
        let mut ir = IrFile::default();
        let holder = ir.add_expr(IrExpr::GetValue(0));
        let ref_get = ir.add_expr(IrExpr::RefGet {
            holder,
            elem: krusty::types::Ty::Int,
        });
        let lateinit_check = ir.add_expr(IrExpr::LateinitCheck {
            operand: holder,
            name: "s".to_string(),
        });
        let enum_entry = ir.add_expr(IrExpr::EnumEntry {
            classifier: type_name("E"),
            name: "A".into(),
            self_receiver: None,
        });
        let singleton = ir.add_expr(IrExpr::SingletonValue {
            classifier: type_name("Obj"),
        });
        let static_instance = ir.add_expr(IrExpr::StaticInstance {
            owner: 0,
            ty: 0,
            field: "INSTANCE",
        });
        let class_const = ir.add_expr(IrExpr::ClassConst {
            internal: Some(type_name("java/lang/String")),
        });
        let new_array = ir.add_expr(IrExpr::NewArray {
            array_type: krusty::types::Ty::Int,
            size: holder,
        });
        assert!(arguments_movable(
            &ir,
            &[
                ref_get,
                lateinit_check,
                enum_entry,
                singleton,
                static_instance,
                class_const,
                new_array,
            ],
            &Plain,
        ));

        let (mut unmovable, and_expr) = operator(IrBinOp::And);
        let new_array_over_and = unmovable.add_expr(IrExpr::NewArray {
            array_type: krusty::types::Ty::Int,
            size: and_expr,
        });
        assert!(!arguments_movable(
            &unmovable,
            &[new_array_over_and],
            &Plain
        ));
    }

    #[test]
    fn straight_line_loads_enums_and_class_constants_are_movable() {
        let mut ir = IrFile::default();
        let enum_name = type_name("test/E");
        let zero_operand = [
            ir.add_expr(IrExpr::ClassConst {
                internal: Some(type_name("java/lang/String")),
            }),
            ir.add_expr(IrExpr::EnumEntry {
                classifier: enum_name,
                name: "A".into(),
                self_receiver: None,
            }),
            ir.add_expr(IrExpr::StaticInstance {
                owner: 0,
                ty: 0,
                field: "INSTANCE",
            }),
            ir.add_expr(IrExpr::SingletonValue {
                classifier: type_name("test/Obj"),
            }),
            ir.add_expr(IrExpr::EnumValues {
                classifier: enum_name,
            }),
            ir.add_expr(IrExpr::EnumEntries {
                classifier: enum_name,
            }),
            ir.add_expr(IrExpr::EnumSwitchKey {
                classifier: enum_name,
                name: "A".into(),
            }),
        ];
        assert!(arguments_movable(&ir, &zero_operand, &Plain));
    }

    #[test]
    fn single_operand_straight_line_expressions_follow_their_operand() {
        for (label, over_operand) in [
            (
                "enclosing_instance",
                Box::new(|operand| IrExpr::EnclosingInstance {
                    receiver: operand,
                    inner: type_name("test/Inner"),
                    outer: type_name("test/Outer"),
                }) as Box<dyn Fn(u32) -> IrExpr>,
            ),
            (
                "lateinit_initialized",
                Box::new(|operand| IrExpr::LateinitInitialized {
                    receiver: operand,
                    class: 0,
                    index: 0,
                }),
            ),
            (
                "ref_get",
                Box::new(|operand| IrExpr::RefGet {
                    holder: operand,
                    elem: Ty::Int,
                }),
            ),
            (
                "lateinit_check",
                Box::new(|operand| IrExpr::LateinitCheck {
                    operand,
                    name: "s".to_string(),
                }),
            ),
            (
                "new_array",
                Box::new(|operand| IrExpr::NewArray {
                    array_type: Ty::array(Ty::String),
                    size: operand,
                }),
            ),
            (
                "enum_value_of",
                Box::new(|operand| IrExpr::EnumValueOf {
                    classifier: type_name("test/E"),
                    arg: operand,
                    declaration: EnumValueOfDeclaration::Member,
                }),
            ),
        ] {
            let mut movable = IrFile::default();
            let param = movable.add_expr(IrExpr::GetValue(0));
            let expr = movable.add_expr(over_operand(param));
            assert!(arguments_movable(&movable, &[expr], &Plain), "{label}");

            let (mut unmovable, and_expr) = operator(IrBinOp::And);
            let expr = unmovable.add_expr(over_operand(and_expr));
            assert!(!arguments_movable(&unmovable, &[expr], &Plain), "{label}");
        }
    }

    #[test]
    fn invoke_function_and_lambdas_respect_plain_invoke_and_nullability() {
        let mut ir = IrFile::default();
        let func = ir.add_expr(IrExpr::GetValue(0));
        let arg = ir.add_expr(IrExpr::GetValue(1));
        let invoke = ir.add_expr(IrExpr::InvokeFunction {
            func,
            args: vec![arg],
            params: vec![Ty::Int],
            ret: Ty::String,
            owner: None,
            stray_argument_end: false,
        });
        assert!(arguments_movable(&ir, &[invoke], &Plain));
        assert!(!arguments_movable(&ir, &[invoke], &NonPlainInvoke));

        let plain_lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: 0,
            arity: 0,
            captures: vec![func],
            sam: None,
            inline_body: None,
        });
        let non_null_sam = ir.add_expr(IrExpr::Lambda {
            impl_fn: 0,
            arity: 0,
            captures: vec![func],
            sam: Some(Box::new(sam_target(false))),
            inline_body: None,
        });
        let nullable_sam = ir.add_expr(IrExpr::Lambda {
            impl_fn: 0,
            arity: 0,
            captures: vec![func],
            sam: Some(Box::new(sam_target(true))),
            inline_body: None,
        });
        assert!(arguments_movable(
            &ir,
            &[plain_lambda, non_null_sam],
            &Plain
        ));
        assert!(!arguments_movable(&ir, &[nullable_sam], &Plain));

        let (mut unmovable, and_expr) = operator(IrBinOp::And);
        let unmovable_func = unmovable.add_expr(IrExpr::GetValue(2));
        let invoke_with_and = unmovable.add_expr(IrExpr::InvokeFunction {
            func: unmovable_func,
            args: vec![and_expr],
            params: vec![Ty::Boolean],
            ret: Ty::Unit,
            owner: None,

            stray_argument_end: false,
        });
        assert!(!arguments_movable(&unmovable, &[invoke_with_and], &Plain));
    }

    #[test]
    fn enum_intrinsics_allow_straight_line_forms_and_reject_reified_value_of() {
        let concrete = Ty::obj("test/E");
        let reified = Ty::ty_param("T", Ty::obj("kotlin/Enum"));
        assert!(straight_line_intrinsic(&IrIntrinsic::EnumValues {
            classifier: concrete
        }));
        assert!(straight_line_intrinsic(&IrIntrinsic::EnumValues {
            classifier: reified
        }));
        assert!(straight_line_intrinsic(&IrIntrinsic::EnumEntries {
            classifier: concrete
        }));
        assert!(straight_line_intrinsic(&IrIntrinsic::EnumEntries {
            classifier: reified
        }));
        assert!(straight_line_intrinsic(&IrIntrinsic::EnumValueOf {
            classifier: concrete
        }));
        assert!(!straight_line_intrinsic(&IrIntrinsic::EnumValueOf {
            classifier: reified
        }));
    }
}
