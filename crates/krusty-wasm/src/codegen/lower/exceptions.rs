//! Authenticated Throwable realization and ordered Kotlin exception handlers.

use krusty::fir::ExternalCallableId;
use krusty::ir::IrCatch;
use krusty::types::TypeName;

use super::objects::any;
use super::*;
use krusty::backend::throwable_storage::{
    is_stack_getter, suppression_list_type, SuppressionAccessor,
};
use krusty::libraries::RuntimeExceptionKind;

/// Whether `classifier` is one of the exception classes the runtime lays out itself.
pub(in crate::codegen) fn runtime_lays_out(classifier: TypeName) -> bool {
    krusty::libraries::RuntimeExceptionKind::of(classifier).is_some()
}

#[cfg(test)]
mod tests;

/// The selected constructor's complete source frame, independent of a target descriptor.
fn constructor_frame(
    internal: TypeName,
    selected: Option<&[Ty]>,
    argument_count: usize,
    kind: krusty::libraries::RuntimeExceptionKind,
    declaration: &krusty::backend::BackendCallableFact,
) -> Result<(), Unsupported> {
    let parameters = declaration.params.as_slice();
    if internal != kind.classifier()
        || declaration.declaration_owner
            != Some(krusty::types::SemanticCallableOwner::Classifier(internal))
        || declaration.kind != krusty::libraries::ExternalCallableKind::Constructor
        || ThrowableOperands::of(declaration).is_none()
        || selected != Some(parameters)
        || argument_count != parameters.len()
        || declaration.ret != Ty::Unit
        || declaration.context_count != 0
        || declaration.source_receiver.is_some()
        || declaration.generic_sig.is_some()
    {
        return Err(
            "an authenticated exception constructor with a mismatched declaration frame".into(),
        );
    }
    Ok(())
}

/// What `Throwable`'s storage receives from the operands of an authenticated runtime exception
/// constructor, read from that declaration's own parameters: `()`, `(message: String?)`,
/// `(cause: Throwable?)`, `(message: String?, cause: Throwable?)`, or `AssertionError`'s
/// `(message: Any?)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ThrowableOperands {
    Nothing,
    Message,
    Cause,
    MessageAndCause,
    ObjectMessage,
}

impl ThrowableOperands {
    /// The operands of `declaration`, when it is a constructor of a runtime exception class.
    pub(super) fn of(declaration: &krusty::backend::BackendCallableFact) -> Option<Self> {
        Self::of_constructor(declaration).map(|(_, operands)| operands)
    }

    /// The runtime exception class `declaration` constructs and the operands it takes. The
    /// declaration is recognized by its exact signature: a constructor declared by one of the
    /// classes the runtime lays out itself, with a parameter list the stdlib declares for it.
    pub(super) fn of_constructor(
        declaration: &krusty::backend::BackendCallableFact,
    ) -> Option<(RuntimeExceptionKind, Self)> {
        if declaration.kind != krusty::libraries::ExternalCallableKind::Constructor {
            return None;
        }
        let Some(krusty::types::SemanticCallableOwner::Classifier(owner)) =
            declaration.declaration_owner
        else {
            return None;
        };
        let kind = RuntimeExceptionKind::of(owner)?;
        let message = Ty::nullable(Ty::String);
        let cause = Ty::nullable(Ty::obj("kotlin/Throwable"));
        let operands = match declaration.params.as_slice() {
            [] => Self::Nothing,
            [only] if *only == message => Self::Message,
            [only] if *only == cause => Self::Cause,
            [only] if kind.takes_object_message(*only) => Self::ObjectMessage,
            [first, second] if *first == message && *second == cause => Self::MessageAndCause,
            _ => return None,
        };
        Some((kind, operands))
    }
}

/// A field the platform's `Throwable` storage holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ThrowableField {
    Message,
    Cause,
    Stack,
    Suppressed,
}

/// A jump out of protected code: the function's `return`, or a `br` to the structured instruction
/// opened at an absolute depth (a loop's `break` or `continue` target).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Transfer {
    Return,
    Branch(u32),
}

/// A `finally` region whose protected code (its `try` body and catch clauses) is being emitted.
///
/// A transfer that leaves the region records itself here, stores its ordinal in `pending` and
/// branches to `exit`, a block outside the region's exception handler. That exit runs one copy of
/// the cleanup and then resumes the recorded transfer, which an enclosing region may intercept
/// again. This is the structured form of kotlinc's per-exit `finally` copies: the cleanup never
/// runs under its own handler, so a throw from it is never cleaned up twice.
pub(super) struct CleanupFrame {
    /// The depth of the region's outermost block: a branch to anything shallower leaves it.
    base: u32,
    exit: u32,
    pending: u32,
    /// The value of the pending `return`, once protected code returns one.
    return_slot: Option<u32>,
    transfers: Vec<Transfer>,
}

impl CleanupFrame {
    fn intercepts(&self, transfer: Transfer) -> bool {
        match transfer {
            Transfer::Return => true,
            Transfer::Branch(target) => target < self.base,
        }
    }
}

// A cleanup frame is only needed when protected code can transfer control. Check the complete
// evaluated subtree before emitting anything, conservatively including nested loops and inline
// bodies; a transfer that stays inside the region records nothing and costs only the exit block.
fn finally_has_transfer(exprs: &[IrExpr], roots: impl IntoIterator<Item = u32>) -> bool {
    let mut pending: Vec<_> = roots.into_iter().collect();
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        if matches!(
            exprs[id as usize],
            IrExpr::Return(_) | IrExpr::Break { .. } | IrExpr::Continue { .. }
        ) {
            return true;
        }
        krusty::ir::for_each_child(exprs, id, &mut |child| pending.push(child));
    }
    false
}

// Validate the actual use, not the logical Nothing type: discarded bottom values may complete.
fn finally_input(
    ir: &IrFile,
    declared: &HashMap<u32, Ty>,
    input: u32,
    discarded: bool,
) -> Result<bool, Unsupported> {
    let endless = |leaf, _: &IrExpr| ir.loop_never_exits(leaf);
    let diverges = if discarded {
        ir.expr_discarding_diverges_by(input, &endless)
    } else {
        ir.expr_diverges_by(input, &endless)
    };
    if expression_type(ir, declared, input)?.is_none() && !diverges {
        return Err("a `finally` region without a proven completion carrier".into());
    }
    Ok(diverges)
}

impl Body<'_> {
    /// Emit the recorded exception for a zero divisor at the top of the stack.
    pub(super) fn emit_zero_divisor_check(
        &mut self,
        operand: ValType,
        check: krusty::ir::ZeroDivisorCheck,
    ) -> Result<(), Unsupported> {
        let identity = check.exception().classifier();
        if self.classifiers.classifier(identity).is_none() {
            return Err("the checked divisor exception has no authenticated ArithmeticException representation".into());
        }
        let is_zero = match operand {
            ValType::I64 => EQZ64,
            ValType::I32 => EQZ32,
            _ => return Err("a checked divisor with a non-integer carrier".into()),
        };
        let structure = self
            .runtime
            .exception_class(self.module, self.classifiers, identity)?;
        let divisor = self.local(operand);
        self.code.local_tee(divisor);
        self.code.op(is_zero);
        self.code.if_(BlockType::Empty);
        let message = check.message().map(|text| {
            self.string_constant(text);
            let local = self.local(STRING);
            self.code.local_set(local);
            local
        });
        self.runtime.exceptions.construct_class(
            &mut self.code,
            structure,
            message,
            self.runtime.string,
        )?;
        self.code.throw(self.runtime.exceptions.tag).end();
        self.code.local_get(divisor);
        Ok(())
    }

    /// A reference assertion keeps its precise heap carrier and evaluates its input once. Its
    /// failed edge throws the authenticated Kotlin NPE through the ordinary exception tag.
    pub(super) fn assert_nonnull_reference(
        &mut self,
        operand: u32,
        reference: ValType,
    ) -> Result<(), Unsupported> {
        self.expression(operand)?;
        self.require_nonnull_reference(reference)
    }

    /// Consume the type test on the stack, throwing the runtime `ClassCastException` through the
    /// Kotlin exception tag when it failed, as kotlinc-wasm's checked cast does.
    pub(super) fn throw_class_cast_unless(&mut self) -> Result<(), Unsupported> {
        let failure = self.runtime.exception_class(
            self.module,
            self.classifiers,
            krusty::libraries::RuntimeExceptionKind::ClassCast.classifier(),
        )?;
        self.code.op(EQZ32).if_(BlockType::Empty);
        self.runtime.exceptions.construct_class(
            &mut self.code,
            failure,
            None,
            self.runtime.string,
        )?;
        self.code.throw(self.runtime.exceptions.tag).end();
        Ok(())
    }

    /// Replace the `reference` value on the stack with itself as a non-null reference; a null
    /// throws the authenticated Kotlin NPE through the ordinary exception tag.
    pub(super) fn require_nonnull_reference(
        &mut self,
        reference: ValType,
    ) -> Result<(), Unsupported> {
        self.require_nonnull_as(reference, RuntimeExceptionKind::NullPointer)
    }

    /// Reject the `null` reference on the stack as `null` decides, keeping the value.
    pub(super) fn reject_null(
        &mut self,
        reference: ValType,
        null: NullOperand,
    ) -> Result<(), Unsupported> {
        match null {
            NullOperand::Passes | NullOperand::Traps => Ok(()),
            NullOperand::NullPointer => {
                self.require_nonnull_as(reference, RuntimeExceptionKind::NullPointer)
            }
            NullOperand::ClassCast => {
                self.require_nonnull_as(reference, RuntimeExceptionKind::ClassCast)
            }
        }
    }

    fn require_nonnull_as(
        &mut self,
        reference: ValType,
        kind: RuntimeExceptionKind,
    ) -> Result<(), Unsupported> {
        let structure =
            self.runtime
                .exception_class(self.module, self.classifiers, kind.classifier())?;
        let value = self.local(reference);
        self.code
            .local_set(value)
            .local_get(value)
            .ref_is_null()
            .if_(BlockType::Empty);
        self.runtime.exceptions.construct_class(
            &mut self.code,
            structure,
            None,
            self.runtime.string,
        )?;
        self.code
            .throw(self.runtime.exceptions.tag)
            .end()
            .local_get(value)
            .ref_as_non_null();
        Ok(())
    }

    /// The guard every read of a `lateinit` property carries, over an operand that produces the
    /// field's raw value.
    pub(super) fn lateinit_check(&mut self, operand: u32, name: &str) -> Result<(), Unsupported> {
        let Some(reference @ ValType::Ref { .. }) = self.carrier_of(operand)? else {
            return Err("a `lateinit` read without a reference carrier".to_string());
        };
        self.expression(operand)?;
        self.guard_lateinit(reference, name)
    }

    /// Guard the raw `lateinit` value on the stack: a null one throws the Kotlin
    /// `UninitializedPropertyAccessException` naming the property, and any other is the read's own
    /// non-null value.
    pub(super) fn guard_lateinit(
        &mut self,
        reference: ValType,
        name: &str,
    ) -> Result<(), Unsupported> {
        let failure = self.runtime.exception_class(
            self.module,
            self.classifiers,
            krusty::libraries::RuntimeExceptionKind::UninitializedPropertyAccess.classifier(),
        )?;
        let value = self.local(reference);
        let message = self.local(ValType::Ref {
            nullable: true,
            heap: HeapType::Concrete(self.runtime.string),
        });
        self.code
            .local_set(value)
            .local_get(value)
            .ref_is_null()
            .if_(BlockType::Empty);
        self.string_constant(&format!(
            "lateinit property {name} has not been initialized"
        ));
        self.code.local_set(message);
        self.runtime.exceptions.construct_class(
            &mut self.code,
            failure,
            Some(message),
            self.runtime.string,
        )?;
        self.code
            .throw(self.runtime.exceptions.tag)
            .end()
            .local_get(value)
            .ref_as_non_null();
        Ok(())
    }

    pub(super) fn new_object(
        &mut self,
        site: u32,
        internal: TypeName,
        args: &[u32],
        params: Option<&[Ty]>,
        external: Option<ExternalCallableId>,
        omitted: super::dependency_exports::OmittedArguments<'_>,
    ) -> Result<(), Unsupported> {
        // The shared default-argument lowering rewrites every construction with omitted
        // arguments it can realize to construct through its constructor's entry.
        if !omitted.ordinals.is_empty() {
            // Only another module's constructor is reached through its own default entry.
            return match external
                .and_then(|target| self.dependency_construction(target, internal, args, omitted))
            {
                Some(constructed) => constructed,
                None => Err("a constructor call with omitted arguments".to_string()),
            };
        }
        let Some((declaration, kind)) = external
            .and_then(|target| self.callables.callable(target))
            .and_then(|fact| ThrowableOperands::of_constructor(fact).map(|(kind, _)| (fact, kind)))
        else {
            if let Some(constructed) = external
                .and_then(|target| self.root_any_construction(target, internal, args, params))
            {
                return constructed;
            }
            if let Some(target) =
                external.filter(|_| super::string_builders::is_string_builder(internal))
            {
                return self.string_builder_construction(target, args);
            }
            if let Some(constructed) = external
                .and_then(|target| self.dependency_construction(target, internal, args, omitted))
            {
                return constructed;
            }
            return self.construction(site, internal, args, params);
        };
        constructor_frame(internal, params, args.len(), kind, declaration)?;
        let operands = ThrowableOperands::of(declaration).ok_or_else(|| {
            "an authenticated exception constructor of another parameter list".to_owned()
        })?;
        let structure = self
            .runtime
            .exception_class(self.module, self.classifiers, internal)?;
        let (message, cause) = self.throwable_fields(operands, args)?;
        self.runtime.exceptions.construct_class_with_cause(
            &mut self.code,
            structure,
            Some(message),
            cause,
            self.runtime.string,
        )?;
        Ok(())
    }

    /// Emit `value?.toString()` for a reference already evaluated into a local.
    fn nullable_object_message(&mut self, value: u32) {
        self.code
            .local_get(value)
            .ref_is_null()
            .if_(BlockType::Value(STRING))
            .ref_null(HeapType::Concrete(self.runtime.string))
            .else_()
            .local_get(value)
            .call(self.runtime.object_strings.any_to_string)
            .end();
    }

    /// Evaluate a runtime exception constructor's `args`, which supply `operands`, in order into
    /// a message local and a cause local, as `Throwable`'s storage receives them. A
    /// lone cause supplies the message as well: the stdlib's `(cause)` constructor delegates with
    /// `cause?.toString()`, which dispatches through the cause's own `toString`. That is the
    /// representation of a class whose storage this target lays out itself, so it runs no stdlib
    /// body; Native's runtime realizes the same constructor in `kt_throwable_new_from_cause`.
    pub(super) fn throwable_fields(
        &mut self,
        operands: ThrowableOperands,
        args: &[u32],
    ) -> Result<(u32, u32), Unsupported> {
        let message_type = Ty::nullable(Ty::String);
        let cause_type = Ty::nullable(Ty::obj("kotlin/Throwable"));
        let message_local = self.local(STRING);
        let cause_local = self.local(REFERENCE);
        let string = HeapType::Concrete(self.runtime.string);
        match (operands, args) {
            (ThrowableOperands::Nothing, []) => {
                self.code.ref_null(string).local_set(message_local);
                self.code.ref_null(HeapType::Eq).local_set(cause_local);
            }
            (ThrowableOperands::Message, [message]) => {
                self.value(*message, message_type)?;
                self.code.local_set(message_local);
                self.code.ref_null(HeapType::Eq).local_set(cause_local);
            }
            (ThrowableOperands::Cause, [cause]) => {
                self.value(*cause, cause_type)?;
                self.code.local_set(cause_local);
                self.nullable_object_message(cause_local);
                self.code.local_set(message_local);
            }
            (ThrowableOperands::ObjectMessage, [message]) => {
                let value = self.local(REFERENCE);
                self.value(*message, Ty::nullable(any()))?;
                self.code.local_set(value);
                if krusty::libraries::null_assertion_message_is_absent(self.ir.reference) {
                    self.nullable_object_message(value);
                } else {
                    self.code
                        .local_get(value)
                        .call(self.runtime.object_strings.any_to_string);
                }
                let throwable = self.runtime.exception_class(
                    self.module,
                    self.classifiers,
                    RuntimeExceptionKind::Throwable.classifier(),
                )?;
                self.code
                    .local_set(message_local)
                    .local_get(value)
                    .ref_test(false, HeapType::Concrete(throwable))
                    .if_(BlockType::Value(REFERENCE))
                    .local_get(value)
                    .else_()
                    .ref_null(HeapType::Eq)
                    .end()
                    .local_set(cause_local);
            }
            (ThrowableOperands::MessageAndCause, [message, cause]) => {
                self.value(*message, message_type)?;
                self.code.local_set(message_local);
                self.value(*cause, cause_type)?;
                self.code.local_set(cause_local);
            }
            _ => {
                return Err(
                    "an authenticated Throwable constructor with malformed operands".into(),
                );
            }
        }
        Ok((message_local, cause_local))
    }

    /// Which `Throwable` field the authenticated getter reads.
    pub(super) fn throwable_field(&self, target: ExternalCallableId) -> Option<ThrowableField> {
        let callable = self.callables.callable(target)?;
        if callable.declared_signature().is_some_and(is_stack_getter) {
            return Some(ThrowableField::Stack);
        }
        if callable
            .declared_signature()
            .and_then(SuppressionAccessor::from_declaration)
            == Some(SuppressionAccessor::Getter)
        {
            return Some(ThrowableField::Suppressed);
        }
        match krusty::backend::class_tables::ThrowableMember::of_declaration(callable)? {
            krusty::backend::class_tables::ThrowableMember::Message => {
                Some(ThrowableField::Message)
            }
            krusty::backend::class_tables::ThrowableMember::Cause => Some(ThrowableField::Cause),
        }
    }

    pub(super) fn throwable_field_property(
        &self,
        target: krusty::fir::ExternalPropertyId,
    ) -> Option<ThrowableField> {
        self.callables
            .property(target)
            .and_then(|property| self.throwable_field(property.getter))
    }

    /// Read `field` of the throwable `receiver`: the runtime's own storage when `own`, which is
    /// what a `super` read of the base's accessor names, and otherwise through the receiver's
    /// table, so a class overriding the accessor answers it.
    pub(super) fn throwable_field_read(
        &mut self,
        field: ThrowableField,
        own: bool,
        receiver: Option<u32>,
        args: &[u32],
        result: Ty,
    ) -> Result<(), Unsupported> {
        let throwable = Ty::obj("kotlin/Throwable");
        let (Some(receiver), []) = (receiver, args) else {
            return Err("an authenticated Throwable field read with malformed operands".into());
        };
        let declared = match field {
            ThrowableField::Message => Ty::nullable(Ty::String),
            ThrowableField::Cause => Ty::nullable(throwable),
            ThrowableField::Stack => Ty::String,
            ThrowableField::Suppressed => suppression_list_type(),
        };
        if result != declared {
            return Err("an authenticated Throwable field read of another result type".into());
        }
        self.value(receiver, throwable)?;
        match (own, field) {
            (true, ThrowableField::Message) => self.runtime.exceptions.message(&mut self.code),
            (true, ThrowableField::Cause) => self.runtime.exceptions.cause(&mut self.code),
            (_, ThrowableField::Stack) => {
                if !self.runtime.exceptions.stack(&mut self.code) {
                    self.string_constant("");
                }
            }
            (_, ThrowableField::Suppressed) => self.runtime.exceptions.suppressed(&mut self.code),
            (false, ThrowableField::Message | ThrowableField::Cause) => {
                let member = match field {
                    ThrowableField::Message => {
                        krusty::backend::class_tables::ThrowableMember::Message
                    }
                    ThrowableField::Cause => krusty::backend::class_tables::ThrowableMember::Cause,
                    ThrowableField::Stack | ThrowableField::Suppressed => {
                        unreachable!("handled above")
                    }
                };
                let this = self.local(REFERENCE);
                self.code.local_tee(this);
                self.runtime.exceptions.call_member(
                    &mut self.code,
                    &self.runtime.objects,
                    this,
                    member,
                );
            }
        }
        Ok(())
    }

    pub(super) fn is_throwable_suppressed_setter(&self, target: ExternalCallableId) -> bool {
        self.callables
            .callable(target)
            .and_then(|callable| callable.declared_signature())
            .and_then(SuppressionAccessor::from_declaration)
            == Some(SuppressionAccessor::Setter)
    }

    pub(super) fn throwable_suppressed_write(
        &mut self,
        receiver: Option<u32>,
        args: &[u32],
        parameters: &[Ty],
        result: Ty,
    ) -> Result<(), Unsupported> {
        let (Some(receiver), [value]) = (receiver, args) else {
            return Err("an authenticated Throwable field write with malformed operands".into());
        };
        let ty = suppression_list_type();
        if parameters != [ty] || result != Ty::Unit {
            return Err("an authenticated Throwable field write of another signature".into());
        }
        self.value(receiver, Ty::obj("kotlin/Throwable"))?;
        self.runtime.exceptions.cast_receiver(&mut self.code);
        self.value(*value, ty)?;
        self.runtime.exceptions.store_suppressed(&mut self.code);
        Ok(())
    }

    /// The failure of an exhaustive `when` no branch of which matched: a thrown
    /// `NoWhenBranchMatchedException`, or a trap when no library declares it.
    pub(super) fn no_when_branch_matched(&mut self) -> Result<(), Unsupported> {
        let identity = krusty::libraries::RuntimeExceptionKind::NoWhenBranchMatched.classifier();
        if self.classifiers.classifier(identity).is_none() {
            self.code.unreachable();
            return Ok(());
        }
        let structure = self
            .runtime
            .exception_class(self.module, self.classifiers, identity)?;
        self.runtime.exceptions.construct_class(
            &mut self.code,
            structure,
            None,
            self.runtime.string,
        )?;
        self.code.throw(self.runtime.exceptions.tag);
        Ok(())
    }

    /// Throw the error for a class or file whose initializer already failed.
    pub(super) fn throw_failed_initialization(
        &mut self,
        message_text: &str,
    ) -> Result<(), Unsupported> {
        let failure = self.runtime.exception_class(
            self.module,
            self.classifiers,
            RuntimeExceptionKind::NoClassDefFound.classifier(),
        )?;
        let message = self.local(ValType::Ref {
            nullable: true,
            heap: HeapType::Concrete(self.runtime.string),
        });
        self.string_constant(message_text);
        self.code.local_set(message);
        self.runtime.exceptions.construct_class(
            &mut self.code,
            failure,
            Some(message),
            self.runtime.string,
        )?;
        self.code.throw(self.runtime.exceptions.tag);
        Ok(())
    }

    /// Propagate the original `Error` or wrap another exception from a first initialization.
    pub(super) fn throw_class_initializer_cause(&mut self, caught: u32) -> Result<(), Unsupported> {
        let error = self.runtime.exception_class(
            self.module,
            self.classifiers,
            RuntimeExceptionKind::Error.classifier(),
        )?;
        let wrapper = self.runtime.exception_class(
            self.module,
            self.classifiers,
            RuntimeExceptionKind::ExceptionInInitializer.classifier(),
        )?;
        self.code
            .local_get(caught)
            .ref_test(false, HeapType::Concrete(error))
            .if_(BlockType::Empty)
            .local_get(caught)
            .throw(self.runtime.exceptions.tag)
            .end();
        self.runtime.exceptions.construct_class_with_cause(
            &mut self.code,
            wrapper,
            None,
            caught,
            self.runtime.string,
        )?;
        self.code.throw(self.runtime.exceptions.tag);
        Ok(())
    }

    pub(super) fn throw_value(&mut self, operand: u32) -> Result<(), Unsupported> {
        self.value(operand, Ty::obj("kotlin/Throwable"))?;
        self.code
            .ref_as_non_null()
            .throw(self.runtime.exceptions.tag);
        Ok(())
    }

    pub(super) fn try_catch(
        &mut self,
        body: u32,
        catches: &[IrCatch],
        finally: Option<u32>,
        result: Ty,
    ) -> Result<(), Unsupported> {
        // Only a reified declaration's own template catches its unsubstituted parameter; every
        // executed expansion catches the call's type argument instead. The template runs only if
        // the declaration were called directly, which kotlinc rejects, so it traps as a template's
        // type test does.
        if catches.iter().any(|catch| {
            catch.ty.non_null().is_ty_param()
                && self
                    .ir
                    .is_reified_template_operation(self.scope, catch.ty.non_null())
        }) {
            self.code.unreachable();
            return Ok(());
        }
        if let Some(cleanup) = finally {
            return self.try_finally(body, catches, cleanup, result);
        }
        if catches.is_empty() {
            return Err("a `try` without a catch".into());
        }
        for catch in catches {
            if catch.ty.obj_internal().is_none() || catch.ty.is_nullable() {
                return Err(format!("a catch of `{}`", describe(catch.ty)));
            }
        }
        let result_block = carrier(result)?.map_or(BlockType::Empty, BlockType::Value);
        self.code.block(result_block);
        let done = self.open();
        self.code.block(BlockType::Value(REFERENCE));
        let handler = self.open();
        self.code.try_table(
            BlockType::Empty,
            self.runtime.exceptions.tag,
            self.relative(handler),
        );
        self.open();
        self.value(body, result)?;
        self.code.br(self.relative(done));
        self.close();
        // Every normal exit above branches past the handler. Only an exception can leave the
        // payload block; traps and foreign host exceptions do not acquire a Kotlin catch.
        self.code.unreachable();
        self.close();
        let caught = self.local(REFERENCE);
        self.code.local_set(caught);
        for catch in catches {
            // The same instance test `is` makes: a catch is a type test of the thrown value, so a
            // library class no unit lays out is tested as `is` tests it.
            self.code.local_get(caught);
            self.reference_type_test(catch.ty, false)?;
            self.code.if_(BlockType::Empty);
            self.open();
            let previous = self.values.insert(catch.var, (caught, catch.ty));
            let answer = self.value(catch.body, result);
            match previous {
                Some(previous) => {
                    self.values.insert(catch.var, previous);
                }
                None => {
                    self.values.remove(&catch.var);
                }
            }
            answer?;
            // A selected handler leaves the whole try expression. Later siblings cannot catch
            // exceptions thrown by a handler or steal a value from an earlier matching clause.
            self.code.br(self.relative(done));
            self.close();
        }
        // No Kotlin handler matched. Re-throw the original payload through the same tag so an
        // enclosing handler observes the original identity; host exceptions never enter here.
        self.code
            .local_get(caught)
            .throw(self.runtime.exceptions.tag);
        self.close();
        Ok(())
    }

    /// Leave the current position by `transfer`. The value of a `return` is on the stack, or in
    /// `parked`, the slot of the region whose cleanup just ran and is now resuming the return.
    pub(super) fn control_transfer(
        &mut self,
        transfer: Transfer,
        parked: Option<u32>,
    ) -> Result<(), Unsupported> {
        let carried = match transfer {
            Transfer::Return => carrier(self.result)?,
            Transfer::Branch(_) => None,
        };
        let intercepted = self
            .cleanups
            .last()
            .is_some_and(|frame| frame.intercepts(transfer));
        if !intercepted {
            match transfer {
                Transfer::Return => {
                    if let (Some(_), Some(parked)) = (carried, parked) {
                        self.code.local_get(parked);
                    }
                    self.code.return_();
                }
                Transfer::Branch(target) => {
                    let depth = self.relative(target);
                    self.code.br(depth);
                }
            }
            return Ok(());
        }
        if let Some(ty) = carried {
            // Each region owns the value of the return it holds pending. A return that a nested
            // region's cleanup starts and then cancels writes only that region's slot, so this
            // region resumes its own value.
            let slot = match self.cleanups.last().and_then(|frame| frame.return_slot) {
                Some(slot) => slot,
                None => {
                    let slot = self.local(ty);
                    self.cleanups
                        .last_mut()
                        .expect("an intercepting frame")
                        .return_slot = Some(slot);
                    slot
                }
            };
            if let Some(parked) = parked {
                self.code.local_get(parked);
            }
            self.code.local_set(slot);
        }
        let frame = self.cleanups.last_mut().expect("an intercepting frame");
        let ordinal = match frame.transfers.iter().position(|known| *known == transfer) {
            Some(ordinal) => ordinal,
            None => {
                frame.transfers.push(transfer);
                frame.transfers.len() - 1
            }
        };
        let (pending, exit) = (frame.pending, frame.exit);
        let depth = self.relative(exit);
        self.code
            .i32_const(ordinal as i32)
            .local_set(pending)
            .br(depth);
        Ok(())
    }

    fn try_finally(
        &mut self,
        body: u32,
        catches: &[IrCatch],
        cleanup: u32,
        result: Ty,
    ) -> Result<(), Unsupported> {
        let transfers = finally_has_transfer(
            &self.ir.exprs,
            std::iter::once(body).chain(catches.iter().map(|catch| catch.body)),
        );
        let carried = carrier(result)?;
        let cleanup_diverges = finally_input(self.ir, &self.declared, cleanup, true)?;
        let mut protected_diverges =
            finally_input(self.ir, &self.declared, body, carried.is_none())?;
        for catch in catches {
            protected_diverges &=
                finally_input(self.ir, &self.declared, catch.body, carried.is_none())?;
        }
        let saved = carried.map(|ty| self.local(ty));
        self.code.block(BlockType::Empty);
        let done = self.open();
        let exit = transfers.then(|| {
            self.code.block(BlockType::Empty);
            (self.open(), self.local(ValType::I32))
        });
        self.code.block(BlockType::Value(REFERENCE));
        let handler = self.open();
        self.code.try_table(
            BlockType::Empty,
            self.runtime.exceptions.tag,
            self.relative(handler),
        );
        self.open();
        if let Some((exit, pending)) = exit {
            self.cleanups.push(CleanupFrame {
                base: done,
                exit,
                pending,
                return_slot: None,
                transfers: Vec::new(),
            });
        }
        let protected = if catches.is_empty() {
            self.value(body, result)
        } else {
            self.try_catch(body, catches, None, result)
        };
        let frame = exit.and_then(|_| self.cleanups.pop());
        protected?;
        if protected_diverges {
            self.code.unreachable();
        }
        if let Some(saved) = saved {
            self.code.local_set(saved);
        }
        self.code.br(self.relative(done));
        self.close();
        self.code.unreachable();
        self.close();
        let caught = self.local(REFERENCE);
        self.code.local_set(caught);
        // Every copy of the cleanup is outside the try_table. A cleanup throw replaces the saved
        // exception; only completed cleanup rethrows the identical original Kotlin payload. Host
        // traps and foreign exceptions do not enter the Kotlin tag handler.
        self.statement(cleanup)?;
        self.code
            .local_get(caught)
            .ref_as_non_null()
            .throw(self.runtime.exceptions.tag);
        if let Some(frame) = frame {
            // Only a recorded transfer reaches the exit block's end.
            self.close();
            if frame.transfers.is_empty() {
                self.code.unreachable();
            } else {
                self.statement(cleanup)?;
                for (ordinal, transfer) in frame.transfers.iter().enumerate() {
                    self.code
                        .local_get(frame.pending)
                        .i32_const(ordinal as i32)
                        .op(EQ32)
                        .if_(BlockType::Empty);
                    self.open();
                    self.control_transfer(*transfer, frame.return_slot)?;
                    self.close();
                }
                self.code.unreachable();
            }
        }
        self.close();
        self.statement(cleanup)?;
        if let Some(saved) = saved {
            self.code.local_get(saved);
        }
        // A structured join must not turn proven noncompletion into a reachable empty stack.
        // Logical Nothing alone is insufficient after inline control-flow rewriting.
        if cleanup_diverges || protected_diverges {
            self.code.unreachable();
        }
        Ok(())
    }
}

/// What a cast does with a `null` operand: its operator decides whether it rejects one, and what
/// common lowering recorded whether that is a `ClassCastException`, as kotlinc-wasm throws, the
/// JVM's `NullPointerException` ([`krusty::ir::IrTypeCheck::null_is_class_cast`]), or a read
/// through the null ([`krusty::ir::IrTypeCheck::nullable_primitive_unbox`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NullOperand {
    Passes,
    NullPointer,
    ClassCast,
    /// Unbox without a null check. A null traps in the read.
    Traps,
}

impl NullOperand {
    /// What the type operation `op`, with the check recorded for Kotlin/Wasm, does with `null`. A
    /// non-null `as` rejects it; a coercion rejects it only where kotlinc-wasm casts a generic
    /// declaration's result to the call's non-null substitution. An unbox of a value whose type
    /// is already the nullable primitive traps while that defect is reproduced, and throws
    /// `NullPointerException` once it is fixed, ahead of the class-cast check a wider `as` uses.
    pub(super) fn of(op: IrTypeOp, check: krusty::ir::IrTypeCheck) -> Self {
        match check.nullable_primitive_unbox {
            krusty::ir::NullablePrimitiveUnbox::Traps => return Self::Traps,
            krusty::ir::NullablePrimitiveUnbox::NullPointer => return Self::NullPointer,
            krusty::ir::NullablePrimitiveUnbox::Other => {}
        }
        match op {
            IrTypeOp::CastNonNull if check.null_passes_to_type_parameter => Self::Passes,
            IrTypeOp::CastNonNull | IrTypeOp::ImplicitCoercion if check.null_is_class_cast => {
                Self::ClassCast
            }
            IrTypeOp::CastNonNull => Self::NullPointer,
            _ => Self::Passes,
        }
    }
}
