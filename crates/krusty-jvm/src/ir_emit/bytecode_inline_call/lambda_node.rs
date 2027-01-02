//! A literal lambda passed to an inline function, compiled into the method node kotlinc's inliner
//! receives for it (`IrExpressionLambdaImpl`): the lambda's parameters from slot 0, the values it
//! captures after them, its `$i$a$` marker as its first local, and its body ending in a return of
//! its own type. The inliner places that node at each `invoke` of the lambda.

use super::super::inline_return_frames::LambdaBody;
use super::super::unified_lambda_splice::{generated_trailing_arguments, placed_lambda_parameters};
use super::lambda_route::SpliceReason;
use super::*;
use crate::ir_emit::lambda_body_scope::{record_body_locals, LambdaBodyScope};
use krusty::jvm::classreader::{ExcEntry, MethodLocal};
use krusty::jvm::method_node::{CodeAttribute, LabelId};
use krusty::types::TyKind;

const GETSTATIC: u8 = 0xb2;
const IRETURN: u8 = 0xac;
const ARETURN: u8 = 0xb0;
const RETURN: u8 = 0xb1;
const ALOAD: u8 = 0x19;
const ASTORE: u8 = 0x3a;
const GOTO: u8 = 0xa7;
const NOP: u8 = 0x00;

/// One caller value captured by an inlined lambda or callable reference.
#[derive(Clone, Copy)]
pub(super) struct LambdaCapture {
    pub value: u32,
    pub ty: Ty,
    /// A callable reference's bound receiver is a source expression evaluated into a temporary
    /// with its own source line; captured variable reads carry no line of their own.
    pub marks_line: bool,
}

/// A lambda argument ready for the inliner, and the caller values it captures, in capture order.
pub(super) struct LambdaArgument {
    pub lambda: inliner::Lambda,
    pub captures: Vec<LambdaCapture>,
}

/// Where a lambda's node keeps its values: the parameters from slot 0, then the captured values,
/// then the `$i$a$` marker at `args_size`. `slots` is indexed like `jvm_function_params` (captures
/// first), which is how the body's value indices name them.
struct LambdaFrame {
    slots: Vec<(u16, Ty)>,
    args_size: u16,
}

/// kotlinc's inlined callable reference keeps a declaration parameter that erases to
/// `Object`. An expected `String?` for a declared `Any?` is a contravariant use, not a
/// `checkcast` to `String`. A primitive expected type stays, so `Int` still boxes to `Any`
/// inside the adapter. A different class (`String` for `CharSequence`) stays the expected type.
fn inlined_reference_keeps_declared_object(expected: Ty, declared: Ty) -> bool {
    expected.is_reference()
        && declared.is_reference()
        && !declared.mentions_ty_param()
        && type_descriptor(declared) == "Ljava/lang/Object;"
        && type_descriptor(expected) != type_descriptor(declared)
}

fn lambda_frame(capture_types: &[Ty], parameter_types: &[Ty]) -> LambdaFrame {
    let mut slot = 0u16;
    let mut slots = vec![(0u16, Ty::Error); capture_types.len() + parameter_types.len()];
    for (index, &ty) in parameter_types.iter().enumerate() {
        slots[capture_types.len() + index] = (slot, ty);
        slot += slot_words(ty);
    }
    for (index, &ty) in capture_types.iter().enumerate() {
        slots[index] = (slot, ty);
        slot += slot_words(ty);
    }
    LambdaFrame {
        slots,
        args_size: slot,
    }
}

/// How a value crosses the `Object` an `invoke` passes or returns.
pub(super) enum InvokeCoercion {
    /// A cast, a primitive's wrapper, or nothing.
    Plain,
    /// The unboxed representation of this value class, through its `unbox-impl` and `box-impl`.
    ValueClass(inliner::ValueClassCoercion),
    /// A representation the port does not coerce yet.
    Unported,
}

impl InvokeCoercion {
    fn value_class(&self) -> Option<inliner::ValueClassCoercion> {
        match self {
            InvokeCoercion::ValueClass(coercion) => Some(coercion.clone()),
            InvokeCoercion::Plain | InvokeCoercion::Unported => None,
        }
    }
}

/// The primitive an inlined lambda stores for a non-null unsigned parameter that `invoke` passed
/// as the unsigned box. A nullable unsigned parameter stays that box.
fn unsigned_inline_carrier(semantic: Ty, physical: Ty) -> Option<Ty> {
    if semantic.is_nullable() {
        return None;
    }
    let scalar = semantic.non_null().canonical_semantic();
    if !scalar.is_unsigned() {
        return None;
    }
    let class = scalar.kotlin_class_internal()?;
    let boxed = type_descriptor(physical) == type_descriptor(Ty::nullable(scalar))
        || type_descriptor(physical) == type_descriptor(Ty::obj_name(class));
    boxed.then(|| ir_ty_to_jvm(&scalar))
}

/// `kotlin/UInt` when `carrier` is the primitive an inlined unsigned value is stored as.
fn unsigned_value_class(semantic: Ty, carrier: Ty) -> Option<String> {
    let scalar = semantic.non_null().canonical_semantic();
    if !scalar.is_unsigned() {
        return None;
    }
    let primitive = ir_ty_to_jvm(&scalar);
    (type_descriptor(carrier) == type_descriptor(primitive))
        .then(|| scalar.kotlin_class_internal().map(|class| class.render()))
        .flatten()
}

/// The parts of a literal lambda argument both route planning and compilation read.
struct LiteralLambda {
    impl_fn: u32,
    captures: Vec<u32>,
    inline_body: u32,
    capture_types: Vec<Ty>,
    /// What the inline body carries each parameter as: a value class unboxed, as kotlinc's inlined
    /// lambda takes it, where the implementation method takes it boxed through `invoke`.
    parameter_types: Vec<Ty>,
    /// How each parameter crosses the `Object` of `invoke` (`invokeMethodParameters`).
    parameter_coercions: Vec<InvokeCoercion>,
    /// The checked type of the body's value.
    result_semantic: Ty,
    /// The result type of the literal's function type, which the lambda method returns.
    declared_semantic: Ty,
    /// A suspend lambda returns its value as the `Object` of `invoke`, boxed within its own body.
    suspend: bool,
}

/// A callable reference the bytecode inliner can place as a lambda: its adapter returns one value.
/// The capture prefix is the reference's captures followed by its bound receiver. `None` for a
/// reference that stays a carrier.
pub(super) fn callable_reference_template(
    ir: &IrFile,
    argument: u32,
) -> Option<(u32, Vec<u32>, u32, usize, Ty)> {
    let IrExpr::CallableReference(reference) = ir.expr(argument) else {
        return None;
    };
    let (adapter, captures, inline_body, arity) =
        ir.callable_reference_inline_template(argument)?;
    Some((
        adapter,
        captures,
        inline_body,
        arity,
        reference.function_type,
    ))
}

/// A literal lambda as route planning sees it before compiling it: its parameters, captured
/// values and names, with a body that only returns.
pub(super) struct LambdaShape {
    pub(super) lambda: inliner::Lambda,
    /// The caller values the literal captures, each with its type.
    pub(super) captures: Vec<(u32, Ty)>,
}

impl Emitter<'_> {
    /// The literal lambda `argument` and its source arity, every type read from the checked IR. An
    /// error names the checked fact the literal lacks; the implementation method never stands in
    /// for it.
    fn literal_lambda(&self, argument: u32) -> Result<(LiteralLambda, usize), &'static str> {
        if let Some((impl_fn, captures, inline_body, arity, function_type)) =
            callable_reference_template(self.ir, argument)
        {
            // Cloned before the literal is built: the adapter's parameters stay the expected
            // function type, and only the inlined carrier may use the declaration.
            let declared_parameters = match self.ir.expr(argument) {
                IrExpr::CallableReference(reference) if reference.adaptation.is_none() => {
                    reference.declaration_parameters.clone()
                }
                _ => Box::default(),
            };
            let (mut literal, arity) = self.callable_reference_literal(
                impl_fn,
                captures,
                inline_body,
                arity,
                function_type,
                &declared_parameters,
            )?;
            // kotlinc places a bound reference as a lambda that captures its receiver at the
            // receiver expression's own type, not at the class that declares the member, so a
            // synthetic accessor on the receiver's class takes it without a cast. Keep an erased
            // value-class carrier when the adapter's bound-receiver parameter was unboxed from a
            // value class, so a boxed receiver (for example after `!!` or a smart cast) unboxes
            // into that carrier before the inline frame begins.
            if let IrExpr::CallableReference(reference) = self.ir.expr(argument) {
                let bound_index = reference.captures.len();
                if let (Some(receiver), Some(capture)) = (
                    reference.bound_receiver,
                    literal.capture_types.get_mut(bound_index),
                ) {
                    let unboxed_value_class_capture = self
                        .ir
                        .vc_declared_sigs
                        .get(&impl_fn)
                        .and_then(|(_, params, _)| params.get(bound_index))
                        .is_some_and(|&declared| {
                            self.unboxed_value_class(declared, *capture).is_some()
                        });
                    let receiver = self.value_ty(receiver);
                    if !unboxed_value_class_capture
                        && capture.is_reference()
                        && receiver.is_reference()
                    {
                        *capture = receiver;
                    }
                }
            }
            return Ok((literal, arity));
        }
        let IrExpr::Lambda {
            impl_fn,
            arity,
            captures,
            inline_body: Some(inline_body),
            ..
        } = self.ir.expr(argument).clone()
        else {
            unreachable!("only a literal lambda with an inline body is planned or compiled here");
        };
        let physical = jvm_function_params(self.ir, impl_fn);
        let split = captures.len().min(physical.len());
        let (capture_types, physical_parameters) = physical.split_at(split);
        let arity = usize::from(arity);
        let (semantic, declared_semantic, suspend) = match self
            .ir
            .logical_type(argument)
            .map(|ty| ty.non_null())
            .map(Ty::kind)
        {
            Some(TyKind::Fun(signature)) => (
                placed_lambda_parameters(
                    signature,
                    arity,
                    &generated_trailing_arguments(
                        self.ir,
                        impl_fn,
                        captures.len(),
                        physical_parameters
                            .get(..arity)
                            .unwrap_or(physical_parameters),
                    ),
                )
                .ok_or("a placed lambda has no checked function type with each argument's type")?,
                signature.ret,
                signature.suspend,
            ),
            _ => {
                return Err(
                    "a placed lambda has no checked function type with each argument's type",
                );
            }
        };
        let result_semantic = self
            .ir
            .logical_type(inline_body)
            .ok_or("a placed lambda's body has no checked result type")?;
        let (parameter_types, parameter_coercions) = physical_parameters
            .iter()
            .zip(semantic.iter().chain(std::iter::repeat(&Ty::Error)))
            .map(|(&physical, &semantic)| self.inline_parameter(semantic, physical))
            .unzip();
        Ok((
            LiteralLambda {
                impl_fn,
                captures,
                inline_body,
                capture_types: capture_types.to_vec(),
                parameter_types,
                parameter_coercions,
                result_semantic,
                declared_semantic,
                suspend,
            },
            arity,
        ))
    }

    /// A callable reference as the lambda an inline call places: the adapter's returned call, with
    /// the reference's captures and bound receiver ahead of its function parameters.
    fn callable_reference_literal(
        &self,
        impl_fn: u32,
        captures: Vec<u32>,
        inline_body: u32,
        arity: usize,
        function_type: Ty,
        declared_parameters: &[Ty],
    ) -> Result<(LiteralLambda, usize), &'static str> {
        let TyKind::Fun(signature) = function_type.non_null().kind() else {
            return Err("a callable reference has no function type");
        };
        let physical = jvm_function_params(self.ir, impl_fn);
        let split = captures.len();
        if physical.len() != split + arity {
            return Err("a callable reference adapter does not take its captures and parameters");
        }
        let (capture_types, physical_parameters) = physical.split_at(split);
        // A suspend reference's adapter, like a suspend literal's implementation, takes the
        // continuation its `invoke` is passed after the function type's parameters.
        let semantic = placed_lambda_parameters(signature, arity, &[])
            .ok_or("a callable reference has no checked function type with each argument's type")?;
        let mut carriers = physical_parameters.to_vec();
        if carriers.len() == declared_parameters.len() {
            for (carrier, declared) in carriers.iter_mut().zip(declared_parameters.iter().copied())
            {
                if inlined_reference_keeps_declared_object(*carrier, declared) {
                    *carrier = declared;
                }
            }
        }
        let result_semantic = self.ir.logical_type(inline_body).unwrap_or(signature.ret);
        let (parameter_types, parameter_coercions) = carriers
            .iter()
            .zip(semantic.iter())
            .map(|(&physical, &semantic)| self.inline_parameter(semantic, physical))
            .unzip();
        Ok((
            LiteralLambda {
                impl_fn,
                captures,
                inline_body,
                capture_types: capture_types.to_vec(),
                parameter_types,
                parameter_coercions,
                result_semantic,
                declared_semantic: signature.ret,
                suspend: signature.suspend,
            },
            arity,
        ))
    }

    /// Why the call passing the literal lambda `argument` takes the splice route, if it must: the
    /// lambda shapes the MethodInliner port does not own yet. Decided from the checked IR before
    /// anything of the call is emitted.
    pub(super) fn lambda_splice_reason(
        &mut self,
        argument: u32,
    ) -> Result<Option<SpliceReason>, &'static str> {
        let (lambda, _) = self.literal_lambda(argument)?;
        // The emit-time machine, which takes a function the coroutine transformer declines, needs
        // the splice's state-machine markers around a suspension in the lambda.
        if self.suspends_within(lambda.inline_body) {
            return Ok(Some(SpliceReason::SuspendingLambda));
        }
        self.ir
            .lambda_exit(lambda.inline_body)
            .ok_or("an inline lambda reached emission without its recorded non-local exit")?;
        if lambda
            .parameter_coercions
            .iter()
            .any(|coercion| matches!(coercion, InvokeCoercion::Unported))
        {
            return Ok(Some(SpliceReason::ValueClassAdapter));
        }
        let declared_result = self.ir.functions[lambda.impl_fn as usize].ret;
        let result_semantic = lambda.result_semantic;
        if declared_result.is_jvm_scalar()
            && semantic_scalar_adapter(result_semantic, declared_result) != declared_result
        {
            return Ok(Some(SpliceReason::ValueClassAdapter));
        }
        let frame = lambda_frame(&lambda.capture_types, &lambda.parameter_types);
        let result = self.inline_body_result_ty(lambda.inline_body, &frame.slots);
        if matches!(
            self.invoke_coercion(result_semantic, result),
            InvokeCoercion::Unported
        ) {
            return Ok(Some(SpliceReason::ValueClassAdapter));
        }
        Ok(None)
    }

    /// Whether the literal lambda `argument` leaves by a `break` or `continue` of a loop outside
    /// it or by a return of an inline expansion outside it, which no real call of its function
    /// could carry out.
    pub(in crate::ir_emit) fn literal_jumps_out(&self, argument: u32) -> bool {
        self.literal_lambda(argument).is_ok_and(|(lambda, _)| {
            self.ir
                .lambda_exit(lambda.inline_body)
                .is_some_and(|exit| exit.jumps || exit.frame_returns)
        })
    }

    /// What a lambda's inline body carries its parameter of Kotlin type `semantic` as, which the
    /// implementation method takes as `physical`, and how that crosses `invoke`: a non-null value
    /// class the implementation takes boxed through `invoke`, the inline body takes unboxed.
    fn inline_parameter(&self, semantic: Ty, physical: Ty) -> (Ty, InvokeCoercion) {
        // A non-null unsigned parameter is a native scalar, so it is not a boxed value class, but
        // `FunctionN.invoke` still hands it over as `kotlin/UInt`. The inlined body takes the
        // primitive carrier and the invoke boundary unboxes through `unbox-impl`.
        if let Some(carrier) = unsigned_inline_carrier(semantic, physical) {
            return (carrier, self.invoke_coercion(semantic, carrier));
        }
        let unboxed = self
            .is_value_class_ty(&semantic)
            .then(|| semantic.non_null().obj_internal())
            .flatten()
            .filter(|&class| {
                !semantic.is_nullable()
                    && krusty::jvm::names::same_type_descriptor(physical, Ty::obj_name(class))
            })
            .and_then(|class| crate::value_classes::boxed_value_class_carrier(self.ir, class));
        let carrier = unboxed.map_or(physical, |carrier| ir_ty_to_jvm(&carrier));
        if self.takes_bound_value_class_as_carrier(semantic, carrier) {
            return (carrier, InvokeCoercion::Plain);
        }
        (carrier, self.invoke_coercion(semantic, carrier))
    }

    /// Whether `invoke`'s argument for a lambda parameter of Kotlin type `semantic` is converted
    /// straight to `carrier`, as kotlinc converts it: it takes a type parameter bounded by a value
    /// class for that class's carrier and casts the box to it, which throws `ClassCastException`.
    fn takes_bound_value_class_as_carrier(&self, semantic: Ty, carrier: Ty) -> bool {
        !semantic.is_nullable()
            && semantic.is_ty_param()
            && self
                .ir
                .reference
                .has(krusty::kotlin_version::Quirk::JvmInlinedLambdaBoundValueClassNotUnboxed)
            && self.unboxed_value_class(semantic, carrier).is_some()
    }

    /// `StackValue.coerce` of the `Object` an `invoke` passes to a lambda parameter of Kotlin type
    /// `semantic`, which the implementation takes as `physical`, as the byte splice places it before
    /// the inline body's parameter store: the carrier the body stores.
    pub(in crate::ir_emit) fn coerce_invoke_argument(
        &mut self,
        semantic: Ty,
        physical: Ty,
        code: &mut CodeBuilder,
    ) -> Ty {
        let (carrier, _) = self.inline_parameter(semantic, physical);
        let semantic = if self.takes_bound_value_class_as_carrier(semantic, carrier) {
            carrier
        } else {
            semantic
        };
        if let Some(coercion) = self.unboxed_value_class(semantic, carrier) {
            let box_class = self.cw.class_ref(&coercion.class);
            code.checkcast(box_class);
            let unbox = self.cw.methodref(
                &coercion.class,
                "unbox-impl",
                &format!("(){}", type_descriptor(carrier)),
            );
            // `unbox-impl` is an instance call: a nullable value class carried unboxed (a reference
            // underlying) lets null past it, as `StackValue.coerce` does.
            null_preserving(code, coercion.nullable, |code| {
                code.invokevirtual(unbox, 0, i32::from(slot_words(carrier)));
            });
        } else if carrier.is_jvm_scalar() {
            // `FunctionN.invoke` hands every argument over as `Object`. Select its adapter from the
            // lambda's semantic parameter before using the physical carrier for the local slot;
            // otherwise `UInt` is mistaken for boxed `Int` here.
            unbox_prim_from(
                self.cw,
                code,
                Ty::obj("java/lang/Object"),
                semantic_scalar_adapter(semantic, carrier),
            );
        } else if let Some(internal) = checkcast_internal(carrier) {
            let ci = self.cw.class_ref(&internal);
            code.checkcast(ci);
        }
        carrier
    }

    /// `StackValue.coerce` of a lambda body's reference value `carrier` to the reference class
    /// its method declares as `declared`, at the body's return: the carrier the method returns.
    fn cast_lambda_result(&mut self, declared: Ty, carrier: Ty, code: &mut CodeBuilder) -> Ty {
        let Some((internal, physical)) = self.lambda_result_cast(declared, carrier) else {
            return carrier;
        };
        let class = self.cw.class_ref(&internal);
        code.checkcast(class);
        physical
    }

    /// `StackValue.coerce` of the lambda body's result of Kotlin type `semantic`, which the body
    /// leaves as `carrier`, to the `Object` the replaced `invoke` returns, as the byte splice places
    /// it after the inline body.
    pub(in crate::ir_emit) fn coerce_invoke_result(
        &mut self,
        semantic: Ty,
        carrier: Ty,
        code: &mut CodeBuilder,
    ) {
        if let Some(coercion) = self.unboxed_value_class(semantic, carrier) {
            let boxed = self.cw.methodref(
                &coercion.class,
                "box-impl",
                &format!(
                    "({}){}",
                    type_descriptor(carrier),
                    type_descriptor(Ty::obj(&coercion.class))
                ),
            );
            null_preserving(code, coercion.nullable, |code| {
                code.invokestatic(boxed, i32::from(slot_words(carrier)), 1);
            });
        } else if carrier.is_jvm_scalar() {
            // Reverse the semantic adapter the argument took: `UInt` is not a boxed `Int`.
            box_prim_free(self.cw, code, semantic_scalar_adapter(semantic, carrier));
        }
    }

    /// Unbox a captured value of value-class type `evaluated` (a boxed receiver after `!!`) into
    /// `carrier`, the unboxed representation the lambda's frame captures it as.
    pub(super) fn unbox_captured_value_class(
        &mut self,
        evaluated: Ty,
        carrier: Ty,
        code: &mut CodeBuilder,
    ) {
        let Some(coercion) = self.unboxed_value_class(evaluated, carrier) else {
            return;
        };
        if evaluated.is_nullable() {
            return;
        }
        let unbox = self.cw.methodref(
            &coercion.class,
            "unbox-impl",
            &format!("(){}", type_descriptor(carrier)),
        );
        code.invokevirtual(unbox, 0, i32::from(slot_words(carrier)));
    }

    /// The value class of Kotlin type `semantic` when `carrier` is its unboxed representation.
    pub(super) fn unboxed_value_class(
        &self,
        semantic: Ty,
        carrier: Ty,
    ) -> Option<inliner::ValueClassCoercion> {
        let class = semantic.non_null().obj_internal()?;
        if !self.is_value_class_ty(&semantic) {
            return None;
        }
        let unboxed = crate::value_classes::boxed_value_class_carrier(self.ir, class)?;
        let carried = type_descriptor(carrier);
        let unboxed_matches = carried != type_descriptor(Ty::obj_name(class))
            && carried == type_descriptor(ir_ty_to_jvm(&unboxed));
        if !unboxed_matches {
            return None;
        }
        let nullable = semantic.is_nullable()
            && !crate::value_classes::nullable_value_class_is_boxed(self.ir, class);
        Some(inliner::ValueClassCoercion {
            class: class.render(),
            nullable,
        })
    }

    /// How a lambda's value of Kotlin type `semantic`, which the lambda's node carries as
    /// `carrier`, crosses the `Object` of `invoke`: kotlinc's `StackValue.coerce` over the Kotlin
    /// types.
    fn invoke_coercion(&self, semantic: Ty, carrier: Ty) -> InvokeCoercion {
        if let Some(class) = unsigned_value_class(semantic, carrier) {
            return InvokeCoercion::ValueClass(inliner::ValueClassCoercion {
                class,
                nullable: false,
            });
        }
        if !self.is_value_class_ty(&semantic) {
            return if semantic_scalar_adapter(semantic, carrier) == carrier {
                InvokeCoercion::Plain
            } else {
                InvokeCoercion::Unported
            };
        }
        match self.unboxed_value_class(semantic, carrier) {
            Some(coercion) => InvokeCoercion::ValueClass(coercion),
            None if semantic.non_null().obj_internal().is_some_and(|class| {
                krusty::jvm::names::same_type_descriptor(carrier, Ty::obj_name(class))
            }) =>
            {
                InvokeCoercion::Plain
            }
            None => InvokeCoercion::Unported,
        }
    }

    /// The literal lambda `argument` as route planning sees it before compiling it.
    pub(super) fn lambda_shape(&self, argument: u32) -> Result<LambdaShape, &'static str> {
        let (lambda, _) = self.literal_lambda(argument)?;
        let parameter_types: Vec<String> = lambda
            .parameter_types
            .iter()
            .map(|&ty| type_descriptor(ty))
            .collect();
        let descriptor = format!(
            "({}{})V",
            parameter_types.concat(),
            lambda
                .capture_types
                .iter()
                .map(|&ty| type_descriptor(ty))
                .collect::<String>(),
        );
        let mut node = MethodNode::new(ACC_STATIC, "invoke", &descriptor);
        node.max_locals = lambda
            .parameter_types
            .iter()
            .chain(&lambda.capture_types)
            .map(|&ty| slot_words(ty))
            .sum();
        let start = node.new_label();
        node.nodes = vec![Node::Label(start), Node::Insn(Insn::Op(RETURN))];
        let shape = inliner::Lambda {
            node,
            value_class_parameters: lambda
                .parameter_coercions
                .iter()
                .map(InvokeCoercion::value_class)
                .collect(),
            parameter_types,
            return_type: "V".to_string(),
            value_class_return: None,
            captured: 0..0,
            capture_names: self.capture_names(
                argument,
                lambda.impl_fn,
                lambda.captures.len(),
                lambda.suspend,
            ),
            default_class: None,
            suspend: lambda.suspend,
            // The shape's body is only a `return`; no adapter wrote a landing after it.
            generated_return_landing: false,
        };
        let captures = lambda
            .captures
            .iter()
            .copied()
            .zip(lambda.capture_types.iter().copied())
            .collect();
        Ok(LambdaShape {
            lambda: shape,
            captures,
        })
    }

    /// Whether the literal lambda `argument`'s body reaches a declaration only its own class may,
    /// other than through the accessors a `crossinline` literal's body calls: an `invokespecial`,
    /// or a nested suspend lambda that stays a method of the caller, which an object regenerated
    /// into another class could not reach. Inlined into a regenerated object, kotlinc reaches
    /// those through a synthetic accessor and a class of the lambda's own, which the port does
    /// not generate yet.
    pub(super) fn lambda_reaches_private_members(
        &self,
        argument: u32,
    ) -> Result<bool, &'static str> {
        let (lambda, _) = self.literal_lambda(argument)?;
        let mut pending = vec![lambda.inline_body];
        let mut seen = HashSet::default();
        // The literals an inline call written in the body inlines: their bodies are code of the
        // body itself, never a method of their own.
        let mut inlined = HashSet::default();
        while let Some(expression) = pending.pop() {
            if !seen.insert(expression) {
                continue;
            }
            let private = match self.ir.expr(expression) {
                IrExpr::Call { callee, args, .. } => {
                    inlined.extend(
                        self.inlined_literal_arguments(expression, args.iter().copied().map(Some)),
                    );
                    matches!(&**callee, Callee::Special { .. })
                }
                IrExpr::MethodCall { args, .. } => {
                    inlined
                        .extend(self.inlined_literal_arguments(expression, args.iter().copied()));
                    false
                }
                IrExpr::Lambda { impl_fn, .. } => {
                    self.ir.suspend_funs.contains(impl_fn) && !inlined.contains(&expression)
                }
                _ => false,
            };
            if private {
                return Ok(true);
            }
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                pending.push(child)
            });
        }
        Ok(false)
    }

    /// The literal lambdas among `args`, the operands of the call `call`, that it passes to inline
    /// parameters (`is_inline_parameter`).
    fn inlined_literal_arguments(
        &self,
        call: ExprId,
        args: impl Iterator<Item = Option<ExprId>>,
    ) -> Vec<ExprId> {
        args.enumerate()
            .filter_map(|(parameter, argument)| {
                let argument = argument?;
                (matches!(self.ir.expr(argument), IrExpr::Lambda { .. })
                    && crate::inline_parameters::is_inline_parameter(self.ir, call, parameter)
                        == Some(true))
                .then_some(argument)
            })
            .collect()
    }

    /// Whether every value the lambda `argument` captures can be bound: kotlinc binds a captured
    /// caller local to its slot only without a cast, and evaluates any other value into a
    /// temporary.
    pub(super) fn lambda_captures_bind(&self, argument: u32) -> Result<bool, &'static str> {
        let (lambda, _) = self.literal_lambda(argument)?;
        Ok(lambda
            .captures
            .iter()
            .zip(&lambda.capture_types)
            .all(|(&capture, &ty)| {
                !self.captures_caller_local(capture, ty)
                    || !matches!(
                        self.caller_local_binding(capture, ty),
                        Binding::CallerLocal {
                            checkcast: Some(_),
                            ..
                        }
                    )
            }))
    }

    /// The name of the frame kotlinc 2.5 opens for the adapter of the callable reference
    /// `argument` when its target is an inline function: the adapter's inline body opens that
    /// function's own frame, which common lowering recorded as a frame marker.
    fn inline_reference_frame_name(&self, argument: u32, inline_body: u32) -> Option<String> {
        if !self
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::InlineReferenceTargetOpensItsOwnFrame)
        {
            return None;
        }
        callable_reference_template(self.ir, argument)?;
        let enclosing = self.function?;
        let (callee, name) = self.inline_reference_target(inline_body)?;
        Some(crate::debug_local_names::inline_reference_frame_name(
            self.ir, enclosing, callee, &name,
        ))
    }

    /// The inline function the adapter body calls: its declaration when it is a source function,
    /// and the name it is called by. Looks through the lifted local functions an expansion calls.
    fn inline_reference_target(&self, expression: u32) -> Option<(Option<u32>, String)> {
        let mut pending = vec![expression];
        while let Some(id) = pending.pop() {
            if let IrExpr::Call { callee, .. } = self.ir.expr(id) {
                match &**callee {
                    Callee::Local { function, .. } if self.ir.inline_fns.contains(function) => {
                        return Some((Some(*function), String::new()));
                    }
                    Callee::Static { name, inline, .. } if inline.can_inline() => {
                        return Some((None, name.to_string()));
                    }
                    _ => {}
                }
            }
            krusty::ir::for_each_child(&self.ir.exprs, id, &mut |child| pending.push(child));
        }
        None
    }

    /// Whether the callee declares the function-typed parameter `parameter` of `call` with a
    /// result that is one of its own type parameters. kotlinc compiles the inlined lambda against
    /// the callee's declared function type, so such a lambda returns the erased `Object` and the
    /// call's generic result coercion, after the frame, is the only narrowing.
    pub(super) fn lambda_result_erased_by_callee(&self, call: u32, parameter: usize) -> bool {
        let declared = self
            .ir
            .call_declared_params
            .get(&call)
            .and_then(|parameters| parameters.get(parameter))
            .copied()
            .or_else(|| {
                let function = self.ir.compiled_inline_call(call)?;
                self.ir.functions[function as usize]
                    .params
                    .get(parameter)
                    .copied()
            });
        declared.is_some_and(|declared| match declared.kind() {
            krusty::types::TyKind::Fun(signature) => {
                signature.ret.non_null().ty_param_name().is_some()
            }
            _ => false,
        })
    }

    /// Compile the literal lambda `argument` of a call to the inline function `callee`, which route
    /// planning gave to the MethodInliner port ([`Self::lambda_splice_reason`] found no reason to
    /// splice it). An error is a broken invariant of that plan, never a cue to try another route.
    /// A lambda for a `crossinline` parameter reads the caller's properties through their
    /// accessors, as kotlinc's does: the callee may place it in an object of another class.
    pub(super) fn inline_lambda_node(
        &mut self,
        argument: u32,
        callee: &str,
        crossinline: bool,
        result_erased_by_callee: bool,
        call_expression: u32,
    ) -> Result<LambdaArgument, &'static str> {
        let is_callable_reference = matches!(self.ir.expr(argument), IrExpr::CallableReference(_));
        let bound_receiver_index = match self.ir.expr(argument) {
            IrExpr::CallableReference(reference) => {
                reference.bound_receiver.map(|_| reference.captures.len())
            }
            _ => None,
        };
        let (lambda, _) = self.literal_lambda(argument)?;
        let value_class_parameters = lambda
            .parameter_coercions
            .iter()
            .map(InvokeCoercion::value_class)
            .collect();
        let result_semantic = lambda.result_semantic;
        let declared_semantic = lambda.declared_semantic;
        let LiteralLambda {
            impl_fn,
            captures,
            inline_body,
            capture_types,
            parameter_types,
            suspend,
            ..
        } = lambda;
        let LambdaFrame {
            slots: parameter_slots,
            mut args_size,
        } = lambda_frame(&capture_types, &parameter_types);
        let declared_result = self.ir.functions[impl_fn as usize].ret;
        // A suspension in the body passes on the caller's continuation, which the lambda captures
        // as its last value, as kotlinc's lambda captures `$completion`. A suspend lambda passes on
        // its own `$completion`, its last parameter. Any non-suspend inline lambda placed in a
        // method the coroutine transformer owns (or a `kept_for_inlining` copy that borrows its
        // caller's continuation) captures nothing for it: kotlinc writes its continuation reads as
        // fake continuations, which the caller's coroutine transformer replaces with the
        // machine's own.
        let fake_continuations = if !suspend && self.transformer_owns_method() {
            self.continuation_reads_within(inline_body)
        } else {
            Vec::new()
        };
        let continuation_read = if suspend || !fake_continuations.is_empty() {
            None
        } else {
            self.continuation_read_within(inline_body)
        };
        let placed_machine = self
            .emit_time_machines
            .transformed(impl_fn)
            .filter(|_| suspend)
            .zip(parameter_slots.last().map(|&(slot, _)| slot));
        let continuation_slot = continuation_read.map(|_| {
            let slot = args_size;
            args_size += 1;
            slot
        });
        let own_captures = captures.len();
        let mut capture_types = capture_types;
        let mut captures = captures;
        if let Some(read) = continuation_read {
            capture_types.push(Ty::obj("kotlin/coroutines/Continuation"));
            captures.push(read);
        }

        // The lambda's node is a method of its own: its body's locals are laid out in a frame of
        // their own, above its parameters, captures and marker.
        let caller_frame = std::mem::take(&mut self.frame);
        // Its body is the method's outermost scope: the locals declared directly in it stay open
        // to the method's end, as a function's own locals do, and only nested blocks close theirs.
        let caller_depth = std::mem::replace(&mut self.block_depth, 0);
        let caller_locals = std::mem::take(&mut self.open_locals);
        // A non-local `return` in the body leaves only the body's own `try`s here. The caller's
        // `finally` blocks run ahead of it where the inlined code is written into the caller, and
        // the caller's protected regions are ranges of the caller's code, not of this node.
        let caller_finalizers = std::mem::take(&mut self.return_finalizers);
        let caller_regions = std::mem::take(&mut self.protected_regions);
        // A `break` or `continue` of the caller's loop leaves the body by a marked return.
        let caller_loops = self.enter_lambda_loops();
        // The scratch lambda is a separate method with its own inline-frame identity space.
        let caller_next_inline_frame_identity =
            std::mem::replace(&mut self.next_inline_frame_identity, 0);
        // It numbers its own inline scopes, as kotlinc's lambda method has a codegen of its own.
        let caller_inline_scopes = self.inline_scopes;
        // A lambda written inside an expansion's copy is inlined once more with it, and kotlinc
        // suffixes its own locals with one more `$iv` per such level. One written in the caller's
        // own code, handed through the copy, is not part of it and keeps the names it was written
        // with. The locals its body declares carry that depth already, from the copy; the marker
        // and the parameters are the ones the node itself names.
        let copy_suffix = if caller_inline_scopes.is_some() {
            String::new()
        } else {
            let copies = |expression| {
                self.ir
                    .inline_copy_provenance(expression)
                    .map_or(0, <[_]>::len)
            };
            "$iv".repeat(copies(call_expression).min(copies(argument)))
        };
        self.inline_scopes =
            caller_inline_scopes.map(|caller| krusty::jvm::inliner::InlineScopes {
                reference: caller.reference,
                ..Default::default()
            });
        let caller_inline_scope_units = std::mem::take(&mut self.inline_scope_units);
        let states_before = self.machine_next_ordinal;
        let caller_continuation = match continuation_slot {
            Some(slot) => self.continuation_slot.replace(slot),
            None => self.continuation_slot,
        };
        // kotlinc 2.5 opens a frame of its own for the adapter of a reference to an inline
        // function, ahead of the lambda's marker.
        let reference_frame = self.inline_reference_frame_name(argument, inline_body);
        self.frame
            .reserve_through(args_size + 1 + u16::from(reference_frame.is_some()));
        let mut scratch = CodeBuilder::new(args_size);
        let mut reference_frame_entry = None;
        if let Some(name) = reference_frame {
            scratch.push_int(0, self.cw);
            store(Ty::Int, args_size, &mut scratch);
            let start = u16::try_from(scratch.bytes.len())
                .map_err(|_| "an inline lambda's code is too long")?;
            reference_frame_entry = Some((start, args_size, name));
            args_size += 1;
        }
        scratch.push_int(0, self.cw);
        store(Ty::Int, args_size, &mut scratch);
        let marker_start = u16::try_from(scratch.bytes.len())
            .map_err(|_| "an inline lambda's code is too long")?;
        let caller_machine = placed_machine
            .map(|(machine, completion)| self.arm_placed_suspend_lambda(machine, completion));
        let unmarked_invokes = self.leave_captured_invokes_unmarked(inline_body, &captures);
        let caller_type_parameters = self.type_parameter_function.replace(impl_fn);
        let caller_body_scope = std::mem::replace(
            &mut self.lambda_body_scope,
            LambdaBodyScope::of_template(self.ir, inline_body),
        );
        let caller_fakes = self.enter_placed_fake_continuations(&fake_continuations);
        let brace_depth = self.unit_lambda_brace_depth();
        let caller_in_lambda = self.enter_inline_lambda_body();
        // A lambda nested in a `crossinline` one moves wherever that one does. Its private access
        // goes through synthetic accessors, as the walk planning them found.
        let caller_crossinline = self.crossinline_lambda_body;
        let caller_export = self.export_private_calls;
        self.crossinline_lambda_body |= crossinline;
        self.export_private_calls |= crossinline;
        let mut tail = inline_body;
        while let IrExpr::Block {
            value: Some(value), ..
        } = self.ir.expr(tail)
        {
            tail = *value;
        }
        let omit_end_line = (!is_callable_reference
            && declared_result != Ty::Unit
            && self.ir.checked_type(tail) != Some(Ty::Unit))
        .then_some(tail);
        let caller_omitted_end = std::mem::replace(
            &mut self.operand_lines.omitted_evaluated_result_end,
            omit_end_line,
        );
        // The body numbers its values after its declared parameters. A suspend lambda's
        // `$completion` is the physical parameter after them, which no value of the body names, so
        // it has no entry in the body's value slots and the first local of the body, numbered
        // where `$completion` stands, does not take its slot.
        let value_parameters = parameter_slots.len() - usize::from(suspend);
        // The lambda body is its own codegen in kotlinc, outside the condition its call stands in.
        let caller_condition = std::mem::replace(&mut self.inside_condition, false);
        let caller_folded_safe_call =
            std::mem::replace(&mut self.inside_folded_elvis_safe_call, false);
        let result = self.in_lambda_body(LambdaBody::Method, |emitter| {
            if suspend {
                emitter.emit_suspend_fn_body_inline(
                    inline_body,
                    &parameter_slots[..value_parameters],
                    &mut scratch,
                )
            } else if is_callable_reference {
                emitter.emit_fn_body_inline(
                    inline_body,
                    &parameter_slots[..value_parameters],
                    &mut scratch,
                )
            } else {
                emitter.emit_fn_body_inline_narrowed(
                    inline_body,
                    &parameter_slots[..value_parameters],
                    declared_result,
                    &mut scratch,
                )
            }
        });
        self.inside_condition = caller_condition;
        self.inside_folded_elvis_safe_call = caller_folded_safe_call;
        self.operand_lines.omitted_evaluated_result_end = caller_omitted_end;
        self.crossinline_lambda_body = caller_crossinline;
        self.leave_inline_lambda_body(caller_in_lambda);
        self.export_private_calls = caller_export;
        self.leave_placed_fake_continuations(&fake_continuations, caller_fakes);
        let body_scope_locals =
            std::mem::replace(&mut self.lambda_body_scope, caller_body_scope).into_closed();
        self.type_parameter_function = caller_type_parameters;
        self.restore_inlined_invokes(unmarked_invokes);
        if let Some(caller_machine) = caller_machine {
            self.disarm_placed_suspend_lambda(caller_machine);
        }
        self.return_finalizers = caller_finalizers;
        self.protected_regions = caller_regions;
        let jumps = self.leave_lambda_loops(caller_loops);
        self.frame = caller_frame;
        self.block_depth = caller_depth;
        let body_locals = std::mem::replace(&mut self.open_locals, caller_locals);
        self.next_inline_frame_identity = caller_next_inline_frame_identity;
        self.inline_scopes = caller_inline_scopes;
        self.inline_scope_units = caller_inline_scope_units;
        self.continuation_slot = caller_continuation;
        if self.machine_next_ordinal != states_before {
            return Err("a lambda planned for the inliner started a suspension");
        }
        // kotlinc's lambda method marks its closing brace on the return a `Unit` body falls off
        // its end into, which the inliner turns into the `nop` that keeps that line. A value
        // template's distinct evaluated-result end is already attached to its exact expression
        // in common IR, so it was emitted on the successful path before any local-return join.
        if !scratch.is_dead() {
            if let Some(line) = self.lambda_fallthrough_line(impl_fn) {
                self.mark_expression_line(inline_body, line, &mut scratch);
            }
        }
        // A value class leaving as a supertype is boxed by the lambda method itself, whose
        // return type it is; only a result declared as that value class crosses `invoke`
        // unboxed.
        let upcast = match self.invoke_coercion(result_semantic, result).value_class() {
            Some(coercion)
                if !scratch.is_dead()
                    && !declared_semantic
                        .non_null()
                        .kotlin_class_internal()
                        .is_some_and(|class| class.matches(&coercion.class)) =>
            {
                Some(coercion.class)
            }
            _ => None,
        };
        let (result, result_semantic) = match upcast {
            Some(class) => {
                self.coerce_invoke_result(result_semantic, result, &mut scratch);
                (Ty::obj(&class), declared_semantic)
            }
            None => (result, result_semantic),
        };
        // A suspend lambda's `invoke` returns `Object`: its body boxes a primitive value and returns
        // `Unit.INSTANCE` for a `Unit` one, before its frame ends.
        let result = if suspend && !scratch.is_dead() {
            match type_descriptor(result).as_str() {
                "V" if scratch.stack_height() == 0 => {
                    let unit = self.cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
                    scratch.getstatic(unit, 1);
                }
                "V" => {}
                _ => super::super::scalar_coercion::box_prim_free(self.cw, &mut scratch, result),
            }
            Ty::obj("java/lang/Object")
        } else {
            result
        };
        // kotlinc's lambda method returns its declared result: a reference body value of another
        // class is cast to it inside the lambda's frame (`{ it.values }` for an `Iterable`
        // result), which leaves the callee's own cast after `invoke` redundant.
        let result = if scratch.is_dead() || type_descriptor(result) == "V" {
            result
        } else {
            // The implicit return of a value body carries the line its result ends on, which an
            // inlined call ending the body made the line mapper forget (`{ xs.map { … } }`). A
            // reference's adapter returns on the reference's own line, marked at its start.
            // The body block's own end is the lambda's `}`. A block inside it that the lowering
            // built around the returned expression (a `when` with a subject) ends where that
            // expression does, which its value alone does not record.
            let mut tail = inline_body;
            let mut expression_end = None;
            while let IrExpr::Block {
                stmts,
                value: Some(value),
            } = self.ir.expr(tail)
            {
                // A body with a labeled return stores its result in a frame and reads it back:
                // the returned expression is the stored one, which carries the line it ends on.
                // A body that ends in a labeled return of its own has no tail value to end on.
                tail = self
                    .stored_frame_result(stmts)
                    .map(|(_, stored)| stored)
                    .filter(|stored| {
                        !matches!(self.ir.expr(*stored), IrExpr::Block { value: None, .. })
                    })
                    .unwrap_or(*value);
                expression_end = self.ir.end_line(tail).or(expression_end);
            }
            let end_mark = self
                .ir
                .end_line(tail)
                .or(expression_end)
                .filter(|_| !is_callable_reference);
            if result_erased_by_callee {
                let result = self.cast_lambda_result(declared_result, result, &mut scratch);
                if let Some(line) = end_mark {
                    self.mark_expression_line(tail, line, &mut scratch);
                }
                result
            } else {
                // Any other body is cast to its declared result inside the lambda, ahead of its
                // own closing `nop`: kotlinc's `visitReturn` marks the return's line once the
                // value is coerced, so the cast stays on the line the body's last instruction had.
                let result = self.cast_lambda_result(declared_result, result, &mut scratch);
                if let Some(line) = end_mark {
                    self.mark_expression_line(tail, line, &mut scratch);
                }
                result
            }
        };
        // A `Unit` body may or may not leave `Unit.INSTANCE`; any other body leaves its value. A
        // body that always throws or returns non-locally ends without a return of its own.
        // An expression body that ends in an inlined call has forgotten the line in effect, so
        // the return the lambda's body falls into writes its own end line again: the entry the
        // inliner's `nop` keeps once the lambda is placed. A callable reference's adapter has no
        // closing line of its own.
        if !scratch.is_dead()
            && scratch.line_forgotten()
            && callable_reference_template(self.ir, argument).is_none()
        {
            if let Some(returned) = self.lambda_value_return(impl_fn) {
                self.mark_return(returned, &mut scratch);
            }
        }
        let own_return = scratch.bytes.len();
        let return_type = match type_descriptor(result).as_str() {
            _ if scratch.is_dead() => match type_descriptor(declared_result).as_str() {
                "V" | "Lkotlin/Unit;" => "V".to_string(),
                descriptor => descriptor.to_string(),
            },
            "V" if scratch.stack_height() == 0 => {
                scratch.ret_void();
                "V".to_string()
            }
            "V" => {
                scratch.areturn();
                "Lkotlin/Unit;".to_string()
            }
            descriptor => {
                match Category::of_descriptor(descriptor) {
                    Category::Int => scratch.ireturn(),
                    Category::Long => scratch.lreturn(),
                    Category::Float => scratch.freturn(),
                    Category::Double => scratch.dreturn(),
                    Category::Reference => scratch.areturn(),
                }
                descriptor.to_string()
            }
        };
        // kotlinc closes the outermost scope at the end of the lambda's method, after its return:
        // the marker it declared first, then the body's own locals in declaration order, then the
        // parameters. Parameter destructuring puts the components after the marker and the body
        // locals before it. Nested blocks close earlier, and a body that returns locally closes
        // where the returns join.
        if self.record_locals {
            let end = u16::try_from(scratch.bytes.len())
                .map_err(|_| "an inline lambda's code is too long")?;
            let marker =
                crate::debug_local_names::spliced_lambda_marker_name(self.ir, callee, impl_fn)
                    .or_else(|| {
                        let class =
                            crate::local_class_names::callable_reference_name(self.ir, argument)?;
                        let class = class.segment_ref();
                        (!class.is_empty()).then(|| format!("$i$a$-{callee}-{class}"))
                    })
                    .ok_or("a spliced lambda frame has no realized class provenance")?;
            let mut locals = body_scope_locals;
            for local in &mut locals {
                local.explicit_end = None;
            }
            locals.extend(body_locals.into_iter().map(|mut local| {
                local.explicit_end = None;
                local
            }));
            let marker = format!("{marker}{copy_suffix}");
            let add_marker = |scratch: &mut CodeBuilder| {
                if let Some((start, slot, name)) = &reference_frame_entry {
                    scratch.add_local_entry(*start, Some(end - *start), *slot, name, "I");
                }
                scratch.add_local_entry(
                    marker_start,
                    Some(end - marker_start),
                    args_size,
                    &marker,
                    "I",
                );
            };
            let component = |local: &crate::ir_emit::block_scope::OpenLocal| {
                local.destructured_parameter_component && local.inline_frame.is_none()
            };
            if crate::debug_local_names::destructures_parameter(self.ir, impl_fn) {
                let (parameters, body) = locals.into_iter().partition(component);
                record_body_locals(body, end, &mut scratch);
                add_marker(&mut scratch);
                record_body_locals(parameters, end, &mut scratch);
            } else {
                add_marker(&mut scratch);
                record_body_locals(locals, end, &mut scratch);
            }
            let identities = self
                .ir
                .facts(impl_fn)
                .params
                .as_ref()
                .map(|info| &info.identities);
            let reference_parameters = callable_reference_template(self.ir, argument).is_some();
            let context_local_names = if reference_parameters {
                None
            } else {
                crate::parameter_names::anonymous_context_local_names(
                    self.ir,
                    impl_fn,
                    &self.ir.functions[impl_fn as usize].params,
                )
            };
            for (index, &ty) in parameter_types.iter().enumerate() {
                // A suspend reference's adapter takes its continuation last, as a suspend
                // literal's implementation does, and kotlinc names it the same.
                let continuation = suspend && index + 1 == parameter_types.len();
                let name = if reference_parameters && continuation {
                    crate::parameter_names::local_variable(
                        &krusty::ir::IrParameterIdentity::generated(
                            krusty::ir::IrGeneratedParameterRole::Continuation,
                            None,
                        ),
                        "",
                    )
                } else if reference_parameters {
                    let ordinal = u32::try_from(index)
                        .map_err(|_| "a callable reference has too many parameters")?;
                    crate::debug_local_names::render(
                        self.ir,
                        None,
                        Some(
                            krusty::ir::IrDebugLocalProvenance::InlineCallableReferenceParameter {
                                ordinal,
                            },
                        ),
                    )
                } else {
                    identities
                        .and_then(|identities| identities.get(own_captures + index))
                        .and_then(|identity| match identity.role {
                            // kotlinc names an extension lambda's receiver after the lambda.
                            krusty::ir::IrParameterRole::ExtensionReceiver => {
                                crate::debug_local_names::render(
                                    self.ir,
                                    None,
                                    Some(
                                        krusty::ir::IrDebugLocalProvenance::InlineLambdaReceiver {
                                            implementation: impl_fn,
                                        },
                                    ),
                                )
                            }
                            krusty::ir::IrParameterRole::AnonymousContextParameter { .. } => {
                                context_local_names
                                    .as_ref()
                                    .and_then(|names| names.get(own_captures + index))
                                    .cloned()
                                    .flatten()
                            }
                            _ => crate::parameter_names::local_variable(identity, ""),
                        })
                };
                if let Some(name) = name {
                    let name = format!("{name}{copy_suffix}");
                    let (slot, _) = parameter_slots[own_captures + index];
                    scratch.add_local_entry(0, Some(end), slot, &name, &type_descriptor(ty));
                }
            }
        }
        // A `Unit` frame's early break lands after this return. The return is the closing-brace
        // `nop` once inlined, so the join has to follow it. A branch cannot target the end of the
        // code, so the landing is a `nop` until the body is a node and the inliner's own end label
        // can take the jump.
        let unit_return_landing = self.bind_owned_unit_lambda_braces(brace_depth, &mut scratch);
        if unit_return_landing {
            scratch.nop();
        }
        scratch.link_local_branches();
        if !scratch.external_branches().is_empty() {
            return Err("a lambda planned for the inliner jumps out of its body");
        }

        let descriptor = format!(
            "({}{}){return_type}",
            parameter_types
                .iter()
                .map(|&ty| type_descriptor(ty))
                .collect::<String>(),
            capture_types
                .iter()
                .map(|&ty| type_descriptor(ty))
                .collect::<String>(),
        );
        let mut node = self
            .read_scratch(&scratch, &descriptor)
            .ok_or("an inline lambda's code cannot be read back as a method node")?;
        mark_non_local_returns(&mut node, &scratch.bytes, own_return, &jumps)?;
        let return_type = return_unit_as_void(&mut node, return_type);
        // A `Unit` body that suspends ends on a `nop` of its own, ahead of the one the inliner
        // leaves for the return. Only an unoptimized copy shows both.
        if return_type == "V" && self.calls_suspend_function(inline_body) {
            nop_before_final_return(&mut node);
        }
        let early_returns_land_after_return =
            !unit_return_landing && land_early_returns_after_own_return(&mut node);
        // A suspend lambda returns its `Unit` as the `Object` its continuation signature declares,
        // so a join that early returns branch to is that return, not the `void` one a `Unit`
        // lambda's adapter writes.
        if unit_return_landing && suspend && return_type == "Ljava/lang/Object;" {
            load_unit_landing(&mut node);
        }
        // A branch to the join is a real instruction, and the method must not fall off it.
        // The return this writes is the generated landing: the lambda inliner removes that
        // instruction and leaves the join on its own end label.
        let generated_return_landing = early_returns_land_after_return
            || (unit_return_landing && return_type == "V" && close_unit_return_landing(&mut node));
        Ok(LambdaArgument {
            lambda: inliner::Lambda {
                node,
                parameter_types: parameter_types
                    .iter()
                    .map(|&ty| type_descriptor(ty))
                    .collect(),
                return_type,
                value_class_parameters,
                value_class_return: self.invoke_coercion(result_semantic, result).value_class(),
                captured: 0..0,
                capture_names: {
                    let mut names = self.capture_names(argument, impl_fn, own_captures, suspend);
                    if continuation_read.is_some() {
                        names.push(Some("$completion".to_string()));
                    }
                    names
                },
                default_class: None,
                suspend,
                generated_return_landing,
            },
            captures: captures
                .iter()
                .copied()
                .zip(capture_types.iter().copied())
                .enumerate()
                .map(|(index, (value, ty))| LambdaCapture {
                    value,
                    ty,
                    marks_line: bound_receiver_index == Some(index),
                })
                .collect(),
        })
    }

    /// The closing line of the lambda `impl_fn` when its body falls off its end into the implicit
    /// return of `Unit`.
    /// The `return` of the lambda `impl_fn`'s expression body.
    fn lambda_value_return(&self, impl_fn: u32) -> Option<u32> {
        let body = self.ir.functions[impl_fn as usize].body?;
        let IrExpr::Block { stmts, .. } = self.ir.expr(body) else {
            return None;
        };
        let returned = *stmts.last()?;
        matches!(self.ir.expr(returned), IrExpr::Return(Some(_))).then_some(returned)
    }

    fn lambda_fallthrough_line(&self, impl_fn: u32) -> Option<u32> {
        let body = self.ir.functions[impl_fn as usize].body?;
        let IrExpr::Block { stmts, value: None } = self.ir.expr(body) else {
            return None;
        };
        self.ir.fallthrough_return_line(*stmts.last()?)
    }

    /// The names kotlinc's `capturedVars` give the lambda `impl_fn`'s first `count` parameters, its
    /// captured values: `$x` for a captured local `x`. A callable reference `argument`'s bound
    /// receiver, which its template places after the reference's captures, is `receiver`, the
    /// value kotlinc's `InlineCallableReferenceToLambda` binds it to; a value bound for the
    /// declaration's `i`-th context parameter is `c<i>`. Before Kotlin 2.5 a plain callable
    /// reference keeps the `$receiver` spelling in its capture. A captured receiver of a
    /// literal is the parameter kotlinc lifts it to: `this$0` for the enclosing instance,
    /// `$this_f` for the receiver of `f`.
    fn capture_names(
        &self,
        argument: u32,
        impl_fn: u32,
        count: usize,
        suspend: bool,
    ) -> Vec<Option<String>> {
        let identities = self
            .ir
            .facts(impl_fn)
            .params
            .as_ref()
            .map(|info| &info.identities);
        let bound_receiver = match self.ir.expr(argument) {
            IrExpr::CallableReference(reference) => {
                reference.bound_receiver.map(|_| reference.captures.len())
            }
            _ => None,
        };
        let bound_contexts = match self.ir.expr(argument) {
            IrExpr::CallableReference(reference) => reference.bound_context_slots(),
            _ => 0..0,
        };
        let receiver_name = if !suspend
            && self
                .ir
                .reference
                .has(krusty::kotlin_version::Quirk::InlineCallableReferenceReceiverHasDollarPrefix)
        {
            "$receiver"
        } else {
            "receiver"
        };
        (0..count)
            .map(|index| {
                if bound_contexts.contains(&index) {
                    return Some(format!("c{index}"));
                }
                if bound_receiver == Some(index) {
                    return Some(receiver_name.to_string());
                }
                let identity = identities?.get(index)?;
                if let Some((owner, parameter)) = identity.constructor_receiver() {
                    return Some(
                        crate::capture_names::constructor_receiver(self.ir, owner, parameter)?
                            .field,
                    );
                }
                match identity.role {
                    krusty::ir::IrParameterRole::CapturedValue { .. } => {
                        Some(format!("${}", identity.source_name.as_ref()?))
                    }
                    krusty::ir::IrParameterRole::CapturedReceiver { ordinal } => {
                        crate::capture_names::lifted_receiver_field(
                            self.ir,
                            impl_fn,
                            ordinal as usize,
                        )
                        .map(|(name, _)| name)
                    }
                    _ => None,
                }
            })
            .collect()
    }

    /// A read of the current function's own continuation in `root`'s subtree, which a lambda placed
    /// in that function captures.
    fn continuation_read_within(&self, root: u32) -> Option<u32> {
        self.continuation_slot?;
        let mut pending = vec![root];
        while let Some(expression) = pending.pop() {
            if matches!(self.ir.expr(expression), IrExpr::CurrentContinuation)
                && !self.is_fake_continuation(expression)
            {
                return Some(expression);
            }
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                pending.push(child)
            });
        }
        None
    }

    /// Every continuation read in `root`'s subtree not already written as a fake continuation.
    fn continuation_reads_within(&self, root: u32) -> Vec<u32> {
        let mut reads = Vec::new();
        let mut pending = vec![root];
        while let Some(expression) = pending.pop() {
            if matches!(self.ir.expr(expression), IrExpr::CurrentContinuation)
                && !self.is_fake_continuation(expression)
            {
                reads.push(expression);
            }
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                pending.push(child)
            });
        }
        reads
    }

    /// Whether `root`'s subtree holds one of the current function's suspension points.
    fn suspends_within(&self, root: u32) -> bool {
        if self.machine_suspensions.is_empty() {
            return false;
        }
        let mut pending = vec![root];
        while let Some(expression) = pending.pop() {
            if self.machine_suspensions.contains_key(&expression) {
                return true;
            }
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                pending.push(child)
            });
        }
        false
    }

    /// Whether `root`'s subtree calls a suspend function.
    fn calls_suspend_function(&self, root: u32) -> bool {
        let mut pending = vec![root];
        while let Some(expression) = pending.pop() {
            if self.ir.suspend_calls.contains_key(&expression) {
                return true;
            }
            krusty::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
                pending.push(child)
            });
        }
        false
    }

    fn read_scratch(&self, scratch: &CodeBuilder, descriptor: &str) -> Option<MethodNode> {
        let code_len = scratch.bytes.len();
        let handlers: Vec<ExcEntry> = scratch
            .resolved_exceptions()
            .into_iter()
            .map(|(start_pc, end_pc, handler_pc, catch_type)| ExcEntry {
                start_pc,
                end_pc,
                handler_pc,
                catch_type,
            })
            .collect();
        let locals: Vec<MethodLocal> = scratch
            .named_local_entries()
            .iter()
            .map(|(start, length, slot, name, desc)| {
                let end =
                    length.map_or(code_len, |length| usize::from(*start) + usize::from(length));
                Some(MethodLocal {
                    start_pc: *start,
                    length: u16::try_from(end.min(code_len).checked_sub(usize::from(*start))?)
                        .ok()?,
                    slot: *slot,
                    name: name.clone(),
                    descriptor: desc.clone(),
                })
            })
            .collect::<Option<_>>()?;
        let ranges: Vec<(u16, u16, u16)> = scratch
            .inline_local_ranges()
            .iter()
            .filter_map(|(range, first_local)| {
                Some((
                    u16::try_from(range.start).ok()?,
                    u16::try_from(range.end).ok()?,
                    *first_local,
                ))
            })
            .collect();
        let code = CodeAttribute {
            max_stack: scratch.max_stack,
            max_locals: scratch.max_locals,
            code: &scratch.bytes,
            handlers: &handlers,
            lines: scratch.line_marks(),
            locals: &locals,
            jumps_after_line: &[],
            inline_local_ranges: &ranges,
            dead_lines: &[],
        };
        self.cw
            .read_emitted_code(ACC_STATIC, "invoke", descriptor, &code, scratch)
    }
}

/// Mark each return of the lambda's `node`, read from `code`, except its own return at `own_return`:
/// the body lowers a local return to its value, so every other return leaves the function the
/// lambda is written in (kotlinc's `generateGlobalReturnFlag`), or the loop `jumps` names for the
/// return at its offset.
fn mark_non_local_returns(
    node: &mut MethodNode,
    code: &[u8],
    own_return: usize,
    jumps: &[(usize, String)],
) -> Result<(), &'static str> {
    let mut offsets = Vec::new();
    let mut pc = 0;
    while pc < code.len() {
        offsets.push(pc);
        pc += krusty::jvm::bytecode::instruction_len(code, pc)
            .ok_or("an inline lambda's code has a malformed instruction")?;
    }
    let mut offsets = offsets.into_iter();
    let mut at = 0;
    while at < node.nodes.len() {
        if let Node::Insn(insn) = &node.nodes[at] {
            let offset = offsets
                .next()
                .ok_or("an inline lambda's node has more instructions than its code")?;
            if matches!(insn, Insn::Op(IRETURN..=RETURN)) && offset != own_return {
                let name = jumps
                    .iter()
                    .find(|(jump, _)| *jump == offset)
                    .map_or_else(String::new, |(_, name)| name.clone());
                node.nodes
                    .insert(at, inliner::non_local_return_marker(name));
                at += 1;
            }
        }
        at += 1;
    }
    Ok(())
}

/// kotlinc's lambda method returns where a labeled `return@` stands, and the inliner turns each
/// of those returns into a jump to the end of the inlined body, past the `nop` its own return
/// became. A labeled return of this body instead stores its value in the frame's result slot,
/// reads it back and jumps to the single `areturn` that closes the method, so the jump lands on
/// that `nop`.
///
/// When the result slot only carries the value across such a jump, keep the value on the stack
/// and let the early jumps land after the return, on a generated return the inliner removes.
/// Returns whether it did.
fn land_early_returns_after_own_return(node: &mut MethodNode) -> bool {
    let debug_only = |entry: &Node| matches!(entry, Node::Line { .. } | Node::Label(_));
    let skipped = |entry: &Node| debug_only(entry) || matches!(entry, Node::Insn(Insn::Op(NOP)));
    let Some(ret) = node
        .nodes
        .iter()
        .rposition(|entry| matches!(entry, Node::Insn(_)))
    else {
        return false;
    };
    if !matches!(node.nodes[ret], Node::Insn(Insn::Op(ARETURN)))
        || ret
            .checked_sub(1)
            .is_some_and(|before| inliner::is_non_local_return_marker(&node.nodes[before]))
    {
        return false;
    }
    // The labels the closing return follows, which every labeled return jumps to.
    let mut landing = Vec::new();
    let mut first = ret;
    while let Some(before) = first.checked_sub(1) {
        match node.nodes[before] {
            Node::Label(label) => landing.push(label),
            Node::Line { .. } => {}
            _ => break,
        }
        first = before;
    }
    let next_instruction = |from: usize| {
        node.nodes[from..]
            .iter()
            .position(|entry| !skipped(entry))
            .map(|offset| from + offset)
    };
    let mut pairs = Vec::new();
    let mut slot = None;
    for (index, entry) in node.nodes.iter().enumerate() {
        let Node::Insn(Insn::Var {
            op: ASTORE,
            slot: stored,
        }) = entry
        else {
            continue;
        };
        let (Some(load), true) = (
            next_instruction(index + 1),
            slot.is_none_or(|slot| slot == *stored),
        ) else {
            continue;
        };
        if !matches!(node.nodes[load], Node::Insn(Insn::Var { op: ALOAD, slot: read }) if read == *stored)
        {
            continue;
        }
        let Some(jump) = next_instruction(load + 1) else {
            continue;
        };
        let Node::Insn(Insn::Jump { op: GOTO, target }) = node.nodes[jump] else {
            continue;
        };
        if !landing.contains(&target) {
            continue;
        }
        slot = Some(*stored);
        pairs.push((index, load));
    }
    // The jump into the closing return that the tail value falls through is not early.
    let early_jumps: Vec<usize> = node
        .nodes
        .iter()
        .enumerate()
        .filter(|(index, entry)| {
            matches!(entry, Node::Insn(Insn::Jump { op: GOTO, target }) if landing.contains(target))
                && next_instruction(index + 1) != Some(ret)
        })
        .map(|(index, _)| index)
        .collect();
    // Without a stored result the body has no frame: a branch to the join is no early return.
    let Some(slot) = slot else {
        return false;
    };
    if early_jumps.is_empty()
        || node
            .local_variables
            .iter()
            .any(|variable| variable.slot == slot)
    {
        return false;
    }
    let after = node.new_label();
    for jump in early_jumps {
        if let Node::Insn(Insn::Jump { target, .. }) = &mut node.nodes[jump] {
            *target = after;
        }
    }
    let mut removed = pairs
        .into_iter()
        .flat_map(|(store, load)| [store, load])
        .collect::<Vec<_>>();
    removed.sort_unstable();
    for index in removed.into_iter().rev() {
        node.nodes.remove(index);
    }
    node.nodes.push(Node::Label(after));
    node.nodes.push(Node::Insn(Insn::Op(ARETURN)));
    true
}

/// Turn the after-return join's landing `nop` of a suspend lambda into a return of `Unit`: the
/// join is that `nop`, which falls off the end of the method.
fn load_unit_landing(node: &mut MethodNode) {
    let Some(at) = node
        .nodes
        .iter()
        .rposition(|entry| matches!(entry, Node::Insn(_)))
    else {
        return;
    };
    if matches!(node.nodes[at], Node::Insn(Insn::Op(0x00))) {
        node.nodes.splice(
            at..=at,
            [
                Node::Insn(Insn::Field {
                    op: GETSTATIC,
                    owner: "kotlin/Unit".into(),
                    name: "INSTANCE".into(),
                    desc: "Lkotlin/Unit;".into(),
                }),
                Node::Insn(Insn::Op(ARETURN)),
            ],
        );
    }
}

/// Turn the after-return join's landing `nop` into a `void` return.
///
/// The join is that `nop`, so the branch is inside the method. A `nop` falls off the end, which
/// the inliner rejects; a return does not. Nothing falls through into it: the lambda's own return
/// is the instruction before the join.
fn close_unit_return_landing(node: &mut MethodNode) -> bool {
    let Some(at) = node
        .nodes
        .iter()
        .rposition(|entry| matches!(entry, Node::Insn(_)))
    else {
        return false;
    };
    if !matches!(node.nodes[at], Node::Insn(Insn::Op(0x00))) {
        return false;
    }
    node.nodes[at] = Node::Insn(Insn::Op(RETURN));
    true
}

/// Write a `nop` ahead of the return `node`'s code ends on.
fn nop_before_final_return(node: &mut MethodNode) {
    let last = node
        .nodes
        .iter()
        .rposition(|entry| matches!(entry, Node::Insn(_)));
    if let Some(at) = last.filter(|&at| matches!(node.nodes[at], Node::Insn(Insn::Op(RETURN)))) {
        node.nodes.insert(at, Node::Insn(Insn::Op(NOP)));
    }
}

/// A `Unit` lambda: krusty's body yields `Unit.INSTANCE` for the `Object` `invoke` returns, where
/// kotlinc's lambda returns `void` and the inliner loads `Unit.INSTANCE` after it. When every
/// return is such a load, the lambda is made to return `void`. The load may precede the closing
/// brace's line, which kotlinc places on the `void` return itself; a label no instruction jumps to
/// carries only that line.
fn return_unit_as_void(node: &mut MethodNode, return_type: String) -> String {
    if return_type != "Lkotlin/Unit;" {
        return return_type;
    }
    let loads_unit = |node: &Node| {
        matches!(node, Node::Insn(Insn::Field { op: GETSTATIC, owner, name, desc })
            if owner == "kotlin/Unit" && name == "INSTANCE" && desc == "Lkotlin/Unit;")
    };
    let targets: HashSet<LabelId> = node
        .nodes
        .iter()
        .filter_map(|entry| match entry {
            Node::Insn(insn) => Some(insn.jump_targets()),
            _ => None,
        })
        .flatten()
        .chain(
            node.try_catch_blocks
                .iter()
                .flat_map(|block| [block.start, block.end, block.handler]),
        )
        .collect();
    let debug_only = |entry: &Node| match entry {
        Node::Line { .. } => true,
        Node::Label(label) => !targets.contains(label),
        Node::Insn(_) => false,
    };
    let mut loads = Vec::new();
    for (at, entry) in node.nodes.iter().enumerate() {
        let marked = at
            .checked_sub(1)
            .is_some_and(|before| inliner::is_non_local_return_marker(&node.nodes[before]));
        if marked || !matches!(entry, Node::Insn(Insn::Op(ARETURN))) {
            continue;
        }
        let load = node.nodes[..at]
            .iter()
            .rposition(|entry| !debug_only(entry));
        match load {
            Some(load) if loads_unit(&node.nodes[load]) => loads.push((load, at)),
            _ => return return_type,
        }
    }
    for &(load, at) in loads.iter().rev() {
        node.nodes[at] = Node::Insn(Insn::Op(RETURN));
        node.nodes.remove(load);
    }
    node.desc = format!(
        "{}V",
        &node.desc[..=node.desc.find(')').expect("a method descriptor")]
    );
    "V".to_string()
}

/// Emits `convert` over the reference on the stack, or, when it may be null, branches around it so
/// null stays null: an instance call or a factory would throw on it or wrap it.
fn null_preserving(code: &mut CodeBuilder, nullable: bool, convert: impl FnOnce(&mut CodeBuilder)) {
    if !nullable {
        convert(code);
        return;
    }
    let null_case = code.new_label();
    let done = code.new_label();
    code.dup();
    code.ifnull(null_case);
    convert(code);
    code.goto(done);
    code.bind(null_case);
    code.pop();
    code.aconst_null();
    code.bind(done);
}
