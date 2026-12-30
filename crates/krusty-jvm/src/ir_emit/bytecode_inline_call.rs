//! A call to a classpath inline function, inlined by the port of kotlinc's `MethodInliner`
//! ([`krusty::jvm::inliner`]): the call-site half of kotlinc's `IrInlineCodegen`.
//!
//! Each argument is evaluated and stored to its temporary as soon as it is evaluated
//! (`genValueAndPut`), unless it is read from the caller local it already lives in, or — for an
//! `@InlineOnly` callee whose body loads its parameters first — evaluated in place where the body
//! loads it (`InplaceArgumentsMethodTransformer`). The inlined body then follows.
//!
//! A call without literal lambda arguments that the port cannot transform remains a legal direct
//! call. A call whose body invokes a literal lambda takes the route [`LambdaCallRoute`] planned for
//! it before emission; the byte splice is never a fallback for either.

use krusty::fx_hash::HashMap;

use super::*;

mod compiled_module_callee;
mod compiled_module_classes;
mod default_bridge;
mod lambda_node;
mod lambda_route;
mod plugin_markers;
use lambda_node::{callable_reference_template, LambdaCapture};
mod regenerated_objects;
use crate::ir_emit::try_emission::split_local_range;
pub(super) use compiled_module_callee::{compile_inline_callees, CompiledInlineCallees};
pub(super) use compiled_module_classes::{write_class, ModuleClassBodies};
use default_bridge::CalleeNodes;
use krusty::jvm::bytecode_passes::coroutines::markers::{
    is_after_inline_marker, is_before_inline_marker, is_inline_marker,
};
use krusty::jvm::inliner::{self, Binding, InlineError, Parameter, Parameters};
use krusty::jvm::method_node::{
    encode_instruction, is_terminal, stack_shapes, word_delta, Category, Insn, MethodNode, Node,
};
use krusty::jvm::source_map::{LineCopier, SourceMap};
pub(super) use lambda_route::LambdaCallRoute;
pub(super) use regenerated_objects::{RegeneratedObjectNames, RegenerationSite};

const ACC_STATIC: u16 = 0x0008;

/// kotlinc's `IrDeclaration.isInlineOnly`: the `@InlineOnly` annotation, which the class file
/// records by making the method private. A public reified function is still mandatory to splice
/// and keeps the lines and locals an `@InlineOnly` body drops.
///
/// A multifile facade (`MapsKt`, `StringsKt`) does not declare the method. The call names the
/// facade; the private method, and the body, live on the part the facade extends. Privacy is the
/// defining class's bit, the same class [`MethodBodies::body`] reads.
pub(super) fn declaration_is_inline_only(
    bodies: &dyn krusty::jvm::inline::MethodBodies,
    owner: &str,
    name: &str,
    descriptor: &str,
    inline: krusty::libraries::InlineKind,
) -> bool {
    if !inline.must_inline() {
        return false;
    }
    if bodies.member_is_private(owner, name, descriptor) {
        return true;
    }
    bodies.body(owner, name, descriptor).is_some_and(|code| {
        code.defining_class != owner
            && bodies.member_is_private(&code.defining_class, name, descriptor)
    })
}

/// A static call the byte splice may absorb. `@InlineOnly` is decided here, from the defining
/// class, so the emitter facade does not assemble that target itself.
pub(super) struct StaticSpliceRequest<'a> {
    pub(super) call_expression: u32,
    pub(super) owner: &'a str,
    pub(super) name: &'a str,
    pub(super) descriptor: &'a str,
    pub(super) args: &'a [u32],
    pub(super) dispatch_receiver: Option<u32>,
    pub(super) inline: krusty::libraries::InlineKind,
    pub(super) reified: &'a krusty::jvm::reified_arguments::ReifiedArguments,
}

/// The clean failure of a reified inline body whose call shape only the byte splice handles: only
/// the MethodNode inliner specializes reified type parameters.
pub(super) const REIFIED_BODY_ON_BYTE_SPLICE: &str =
    "a reified inline body in a call shape only the byte splice handles";

/// The failure of a call whose selected literals its body uses only as values, when the bridge
/// cannot splice the body around them.
const VALUE_USED_LITERAL_UNSPLICED: &str =
    "an inline body that takes a literal lambda as a value cannot be spliced around it";
const VALUE_USED_REFERENCE_UNSPLICED: &str =
    "an inline body that takes a callable reference as a value cannot be spliced around it";
pub(super) const DEFAULT_BRIDGE_REQUIRES_METHOD_INLINER: &str =
    "a default bridge whose lambda requires the byte splice is not supported";

/// The byte-splice routes still consume the class-file body. A default bridge has to use the
/// expanded `MethodNode`; retaining its mask header after the mask operands have been removed would
/// be a miscompile, never a legal fallback.
pub(super) fn ensure_no_unexpanded_default_masks(
    defaults: Option<&krusty::jvm::inliner::DefaultMasks>,
) -> Result<(), &'static str> {
    if defaults.is_some() {
        Err(DEFAULT_BRIDGE_REQUIRES_METHOD_INLINER)
    } else {
        Ok(())
    }
}

/// How the call site supplies one parameter.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Supply {
    /// Evaluated and stored to its temporary before the body.
    Stored,
    /// Stored like [`Supply::Stored`], but its temporary is entered before the argument is
    /// evaluated: an extension receiver the body reads twice (`also`, `apply`, `takeIf`) keeps its
    /// slot below the temporaries the receiver expression allocates.
    StoredAhead,
    /// Evaluated where the body first loads its temporary.
    InPlace,
    /// Read from the caller local the argument lives in.
    CallerLocal,
    /// Evaluated and popped: the body does not read the parameter after its null check.
    Unread,
    /// Omitted by a default bridge call: its temporary is reserved, and the bridge's default code
    /// stores it.
    Omitted,
    /// A default bridge call's mask word or method handle: a constant that resolves the bridge's
    /// header, never evaluated, and no parameter of the inlined body.
    MaskOperand,
}

/// The clean failure of an inline callee whose code the MethodNode reader rejects.
pub(super) const UNREADABLE_INLINE_BODY: &str =
    "an inline callee's code cannot be read as a method node";

/// Refuse the byte splice for a reified inline body: only the MethodNode inliner specializes its
/// reified type parameters. A body that cannot be read is refused too, never spliced unchecked.
pub(super) fn check_byte_splice_body(
    name: &str,
    descriptor: &str,
    body: &krusty::jvm::classreader::MethodCode,
) -> Result<(), &'static str> {
    let callee =
        MethodNode::read(ACC_STATIC, name, descriptor, body).map_err(|_| UNREADABLE_INLINE_BODY)?;
    if inliner::has_reified_markers(&callee) {
        return Err(REIFIED_BODY_ON_BYTE_SPLICE);
    }
    Ok(())
}

impl Emitter<'_> {
    /// kotlinc's inliner maps each checked type argument of an inline call with its own arguments,
    /// `@InlineOnly` callees included, so a nested class that is only an argument (`takeIf` at
    /// `List<Outer.Nested>`) earns its `InnerClasses` row. `key` is the call, or the frame marker
    /// of a call the compiler expanded. Each class is read off the checked type, in the order a
    /// generic signature names them; the signature formatter is not asked, because its internal
    /// checks decline the whole file.
    pub(super) fn map_inline_type_arguments(&mut self, key: ExprId) {
        let Some(arguments) = self.ir.inline_call_type_arguments.get(&key) else {
            return;
        };
        let mut pending = arguments
            .iter()
            .rev()
            .map(|(_, argument)| *argument)
            .collect::<Vec<_>>();
        while let Some(ty) = pending.pop() {
            match ty.kind() {
                krusty::types::TyKind::Obj(_, nested) => {
                    let descriptor = krusty::jvm::names::type_descriptor(ty);
                    self.cw.map_inline_callee_signature(&descriptor);
                    pending.extend(nested.as_slice().iter().rev().copied());
                }
                // A wrapper names no class itself: its bound is what a signature spells.
                krusty::types::TyKind::Nullable(inner)
                | krusty::types::TyKind::PlatformNullable(inner)
                | krusty::types::TyKind::MutabilityFlexible(inner)
                | krusty::types::TyKind::InProjection(inner)
                | krusty::types::TyKind::OutProjection(inner)
                | krusty::types::TyKind::RawProjection(inner) => pending.push(inner),
                // A function type is spelled by its parameters and result.
                krusty::types::TyKind::Fun(function) => {
                    pending.push(function.ret);
                    pending.extend(function.params.iter().rev().copied());
                }
                _ => {}
            }
        }
    }

    /// Splice a static inline call. Privacy for `@InlineOnly` is the defining class's bit, including
    /// a multifile part the facade extends.
    pub(super) fn try_splice_static_inline(
        &mut self,
        request: StaticSpliceRequest<'_>,
        code: &mut CodeBuilder,
    ) -> InlineCallOutcome {
        let StaticSpliceRequest {
            call_expression,
            owner,
            name,
            descriptor,
            args,
            dispatch_receiver,
            inline,
            reified,
        } = request;
        // A `$default` bridge has no `$$forInline` copy: its body is never a state machine.
        let inline_only =
            match self.call_is_inline_only(call_expression, owner, name, descriptor, inline) {
                Ok(inline_only) => inline_only,
                Err(reason) => {
                    self.run.set_inline_bail(reason);
                    return InlineCallOutcome::HandledWithError;
                }
            };
        let for_inline_copy = self.ir.suspend_calls.contains_key(&call_expression)
            && !inline.must_inline()
            && !self.default_call_operands.contains(call_expression);
        if let Some(recv) = dispatch_receiver {
            // kotlinc generates an inlined member's dispatch receiver as its declaring class: a
            // receiver of a subclass is cast to it where it is stored (`this_$iv`).
            let receiver = self.value_ty(recv);
            let receiver = if receiver.obj_internal().is_some() {
                Ty::obj(owner)
            } else {
                receiver
            };
            let recv_desc = type_descriptor(receiver);
            let splice_desc = format!("({}{}", recv_desc, &descriptor[1..]);
            let mut all = Vec::with_capacity(args.len() + 1);
            all.push(recv);
            all.extend(args.iter().copied());
            let target = super::inline_call::InlineStaticTarget {
                owner,
                name,
                descriptor,
                splice_desc: &splice_desc,
                inline_only,
                allow_owner_bridge: true,
                for_inline_copy,
            };
            self.try_inline_static_as(call_expression, target, &all, 1, code, reified)
        } else {
            let has_lambda_arg = args.iter().any(|&argument| {
                matches!(self.ir.expr(argument), IrExpr::Lambda { .. })
                    || callable_reference_template(self.ir, argument).is_some()
                    || self.function_ref_class_and_captures(argument).is_some()
                    || self.property_ref_class_and_captures(argument).is_some()
            });
            let target = super::inline_call::InlineStaticTarget {
                owner,
                name,
                descriptor,
                splice_desc: descriptor,
                inline_only,
                allow_owner_bridge: inline.must_inline() || has_lambda_arg,
                for_inline_copy,
            };
            self.try_inline_static_as(call_expression, target, args, 0, code, reified)
        }
    }

    /// Splice `owner.name` whose REAL (body-fetch) descriptor is `descriptor`, mapping the body's
    /// locals per `splice_desc`. For an ordinary static they are equal; for an INSTANCE inline
    /// method spliced through this path, `splice_desc` PREPENDS the receiver as the first parameter
    /// (`this` = local 0) and `args[0]` is that receiver — so the body's `aload_0`/`aload_1`/… map
    /// to receiver/params.
    ///
    /// [`InlineCallOutcome::NotApplicable`] only before a placement plan is committed: no body, a
    /// body this class cannot reach, a call without inlined literals the port does not cover, or an
    /// unsupported host whose selected literals can all legally be materialized for a real call.
    /// A non-local jump and an `@InlineOnly` target can never take that last decline.
    fn try_inline_static_as(
        &mut self,
        call_expression: u32,
        target: InlineStaticTarget<'_>,
        args: &[u32],
        leading_non_argument_operands: usize,
        code: &mut CodeBuilder,
        reified: &krusty::jvm::reified_arguments::ReifiedArguments,
    ) -> InlineCallOutcome {
        let InlineStaticTarget {
            owner,
            name,
            descriptor,
            splice_desc,
            allow_owner_bridge,
            for_inline_copy,
            ..
        } = target;
        krusty::trace_compiler!(
            "splice",
            "inline target {owner}.{name}{descriptor} splice_descriptor={splice_desc} args={}",
            args.len()
        );
        // Only a callable suspend inline function's `$$forInline` copy is spliced: its `name` body
        // is already the callee's own state machine. Without the copy the call declines (a
        // must-inline one bails), never splicing that machine.
        let for_inline;
        let body_name = if for_inline_copy {
            for_inline = format!("{name}$$forInline");
            for_inline.as_str()
        } else {
            name
        };
        let Some(body) = self.bodies.body(owner, body_name, descriptor) else {
            krusty::trace_compiler!("splice", "no body for {owner}.{body_name}{descriptor}");
            return InlineCallOutcome::NotApplicable;
        };
        // A body that references a PRIVATE member (its own facade's helper or backing field) runs
        // legally only inside the defining class — spliced into the caller, the reference is an
        // IllegalAccessError (kotlinc rewrites it to a synthetic `access$…` bridge, which krusty
        // does not model). Decline: the caller emits a real call, which stays in the class.
        if krusty::jvm::inline::references_private_member(
            &body.code,
            &body.source_cp,
            &body.bootstrap_methods,
            &mut |o, n, d| {
                // A package-scoped member (`this$0` of an inner class, a package-private helper)
                // is legal only from its owner's own package: relocated into a caller elsewhere
                // it is an `IllegalAccessError`, which kotlinc's inliner never produces for a
                // body it accepts.
                self.bodies.member_is_private(o, n, d)
                    || (self.bodies.member_is_package_scoped(o, n, d)
                        && internal_package(o) != internal_package(&self.facade))
            },
            &mut |o, n, d| self.bodies.member_is_publicly_reachable(o, n, d),
            &mut |class| self.bodies.class_is_publicly_reachable(class),
        ) {
            krusty::trace_compiler!(
                "splice",
                "inaccessible relocation dependency in {owner}.{name}{descriptor}"
            );
            return InlineCallOutcome::NotApplicable;
        }
        let body_owner = body.defining_class.as_str();
        if !allow_owner_bridge
            && body_owner != methodref_owner(&body, name, descriptor).unwrap_or(body_owner)
        {
            krusty::trace_compiler!(
                "splice",
                "owner-bridge mismatch for {owner}.{name}{descriptor} (real owner {:?})",
                methodref_owner(&body, name, descriptor)
            );
            return InlineCallOutcome::NotApplicable;
        }
        // Splice the body's locals above BOTH the slot allocator's next free slot and the code's
        // high-water mark, so the spliced temporaries can never collide with a caller local (live
        // or reserved-but-unstored).
        let base = self.frame.size().max(code.max_locals);
        // Descriptor compatibility is an eligibility check, before any literal is selected and
        // this lowering owns the call. Suspend lowering can append a continuation to the physical
        // call while the classpath body still has its declaration descriptor; a public inline
        // method in that shape remains a legal real call. Once a matching call selects literals,
        // every later missing fact or realization failure is an emission error.
        let Some(physical) = parse_descriptor_params(splice_desc)
            .filter(|parameters| parameters.len() == args.len())
        else {
            return InlineCallOutcome::NotApplicable;
        };
        let defaults = match self.default_bridge_masks(
            call_expression,
            args,
            leading_non_argument_operands,
            &physical,
        ) {
            Ok(defaults) => defaults,
            Err(reason) => {
                self.run.set_inline_bail(reason);
                return InlineCallOutcome::HandledWithError;
            }
        };
        let with_plugin_markers = self.reified_with_plugin_markers(call_expression, &body, reified);
        let inline_call = ClasspathInlineCall {
            call_expression,
            target: &target,
            args,
            leading_non_argument_operands,
            body: &body,
            reified: with_plugin_markers.as_ref().unwrap_or(reified),
            defaults: defaults.as_ref(),
        };
        self.inline_call_with_body(&inline_call, base, code)
    }

    /// Inline `inline_call`, whose callee body is in hand: through the ported inliner, or, for a
    /// call whose literal lambdas route planning keeps on the byte splice, that splice above the
    /// frame `base`. [`InlineCallOutcome::NotApplicable`] only before any literal is selected.
    pub(super) fn inline_call_with_body(
        &mut self,
        inline_call: &ClasspathInlineCall<'_, '_>,
        base: u16,
        code: &mut CodeBuilder,
    ) -> InlineCallOutcome {
        let ClasspathInlineCall {
            call_expression,
            args,
            leading_non_argument_operands,
            body,
            ..
        } = *inline_call;
        let has_lambda_arg = args
            .iter()
            .any(|&argument| self.is_inline_lambda_shape(argument));
        if !has_lambda_arg {
            return InlineCallOutcome::declined_or_handled(
                self.try_inline_classpath_body(inline_call, code),
            );
        }
        // kotlinc expands every literal whose parameter is not `noinline`; a `noinline` literal is
        // an ordinary argument, the function object the body receives. A call with only such
        // literals is therefore inlined like one without lambdas.
        if !self.ir.call_inline_modifiers.contains_key(&call_expression) {
            return InlineCallOutcome::NotApplicable;
        }
        let positions = match self.inlined_literal_positions(
            call_expression,
            leading_non_argument_operands,
            args,
        ) {
            Ok(positions) if positions.is_empty() => {
                return InlineCallOutcome::declined_or_handled(
                    self.try_inline_classpath_body(inline_call, code),
                );
            }
            Ok(positions) => positions,
            Err(reason) => {
                self.run.set_inline_bail(reason);
                return InlineCallOutcome::HandledWithError;
            }
        };
        // The literal candidates are selected. Planning may still decline an unsupported host only
        // when every literal can legally become a real callable and the target itself is callable.
        // Otherwise this route owns the call and a failure is an error.
        // If the body INVOKES the lambda parameter (`FunctionN.invoke`), its lambda bodies replace
        // those invokes. If the lambda is used only as a VALUE, passed to the constructor of an
        // anonymous object the body creates (`Continuation(ctx){…}`'s
        // `new …$Continuation$1(ctx, resumeWith)`), the object is regenerated around it.
        let body_invokes_lambda =
            krusty::jvm::inline::disassemble(&body.code).is_some_and(|insns| {
                !krusty::jvm::inline::function_invoke_sites(&insns, &body.source_cp).is_empty()
            });
        if !body_invokes_lambda {
            return self.inline_value_used_lambda_call(inline_call, code);
        }
        let (reason, normalized) = match self.lambda_call_route(inline_call) {
            Ok(LambdaCallRoute::MethodInliner(callee, default_lambdas)) => {
                return match self.inline_classpath_lambda_call(
                    inline_call,
                    &callee,
                    &default_lambdas,
                    LambdaPlacement::Invokes,
                    code,
                ) {
                    Ok(()) => InlineCallOutcome::Handled,
                    Err(reason) => {
                        self.run.set_inline_bail(reason);
                        InlineCallOutcome::HandledWithError
                    }
                };
            }
            Ok(LambdaCallRoute::Splice(reason, normalized)) => (reason, normalized),
            Err(reason) => {
                self.run.set_inline_bail(reason);
                return InlineCallOutcome::HandledWithError;
            }
        };
        krusty::trace_compiler!("splice", "literal-lambda call spliced: {reason:?}");
        let Some(node) = normalized else {
            return self.splice_selected_literals(inline_call, &positions, None, base, code);
        };
        let Some(parameters) = parse_descriptor_params(&node.desc) else {
            self.run
                .set_inline_bail("a normalized default bridge has an invalid descriptor");
            return InlineCallOutcome::HandledWithError;
        };
        let Some(args) = args.get(..parameters.len()) else {
            self.run
                .set_inline_bail("a normalized default bridge has too few arguments");
            return InlineCallOutcome::HandledWithError;
        };
        let omitted: Vec<_> = (0..args.len())
            .filter(|&index| {
                self.default_bridge_supply(call_expression, inline_call.args, index)
                    == Some(Supply::Omitted)
            })
            .collect();
        let mut scratch = ClassWriter::new(&body.defining_class, "java/lang/Object");
        let Some(body) = scratch.reassemble_inline_method(&node, body, Some(&omitted)) else {
            self.run
                .set_inline_bail("cannot assemble a normalized default bridge");
            return InlineCallOutcome::HandledWithError;
        };
        let target = InlineStaticTarget {
            splice_desc: &node.desc,
            ..*inline_call.target
        };
        let normalized_call = ClasspathInlineCall {
            target: &target,
            body: &body,
            args,
            defaults: None,
            ..*inline_call
        };
        self.splice_selected_literals(&normalized_call, &positions, Some(&omitted), base, code)
    }

    /// A call whose literal lambdas the callee's body uses only as values: each is passed to the
    /// constructor of an anonymous object the body creates (`Continuation(ctx){…}`'s
    /// `new …$Continuation$1(ctx, resumeWith)`), and the object is regenerated around it. The
    /// literals are selected, so the call is owned: a failure is an error, never a real call.
    pub(super) fn inline_value_used_lambda_call(
        &mut self,
        inline_call: &ClasspathInlineCall<'_, '_>,
        code: &mut CodeBuilder,
    ) -> InlineCallOutcome {
        // A shape the port does not own yet stays on the byte bridge. A body that constructs no
        // anonymous object takes the literal as an ordinary value (one passed where the parameter
        // is not function-typed, as `map[key] = { … }`).
        match self.lambda_call_route(inline_call) {
            Ok(LambdaCallRoute::MethodInliner(callee, default_lambdas))
                if krusty::jvm::inliner::constructs_regenerated_object(&callee, &self.bodies)
                    || self.inlined_literals_unread(inline_call, &callee) =>
            {
                return match self.inline_classpath_lambda_call(
                    inline_call,
                    &callee,
                    &default_lambdas,
                    LambdaPlacement::Objects,
                    code,
                ) {
                    Ok(()) => InlineCallOutcome::Handled,
                    Err(reason) => {
                        self.run.set_inline_bail(reason);
                        InlineCallOutcome::HandledWithError
                    }
                };
            }
            Ok(LambdaCallRoute::MethodInliner(..)) => {
                krusty::trace_compiler!("splice", "value-used lambda bridged: no object");
            }
            Ok(LambdaCallRoute::Splice(reason, _)) => {
                krusty::trace_compiler!("splice", "value-used lambda bridged: {reason:?}");
            }
            Err(reason) => {
                self.run.set_inline_bail(reason);
                return InlineCallOutcome::HandledWithError;
            }
        }
        // The bridge passes each literal as a function object, which a lambda becomes. A callable
        // reference placed as a literal is only its template: it has no function object to pass.
        if inline_call
            .args
            .iter()
            .any(|&argument| matches!(self.ir.expr(argument), IrExpr::CallableReference(_)))
        {
            self.run.set_inline_bail(VALUE_USED_REFERENCE_UNSPLICED);
            return InlineCallOutcome::HandledWithError;
        }
        if let Err(reason) = ensure_no_unexpanded_default_masks(inline_call.defaults) {
            self.run.set_emit_error(reason.to_string());
            return InlineCallOutcome::HandledWithError;
        }
        if let Err(reason) = check_byte_splice_body(
            inline_call.target.name,
            inline_call.target.splice_desc,
            inline_call.body,
        ) {
            self.run.set_inline_bail(reason);
            return InlineCallOutcome::HandledWithError;
        }
        match self.try_inline_materialized_lambda_body(inline_call, code) {
            Some(()) => InlineCallOutcome::Handled,
            None => {
                self.run
                    .set_emit_error(VALUE_USED_LITERAL_UNSPLICED.to_string());
                InlineCallOutcome::HandledWithError
            }
        }
    }

    /// Temporary migration bridge for a literal lambda the inline body uses as a value (for
    /// example, the implementation object created by `Continuation(context, block)`). The
    /// MethodNode route will own this once anonymous-object regeneration lands. This operation is
    /// deliberately unavailable to no-lambda calls, so it cannot become their fallback again.
    pub(super) fn try_inline_materialized_lambda_body(
        &mut self,
        call: &ClasspathInlineCall<'_, '_>,
        code: &mut CodeBuilder,
    ) -> Option<()> {
        let ClasspathInlineCall {
            call_expression,
            target,
            args,
            leading_non_argument_operands,
            body,
            ..
        } = *call;
        let physical = parse_descriptor_params(target.splice_desc)?;
        if physical.len() != args.len() {
            return None;
        }
        // Every operand is on the stack before the body stores any parameter. A top run of holders
        // can therefore supply the inline frame only when each holder is already at that
        // parameter's exact slot; otherwise the stores could permute or overwrite a value that the
        // expanded caller still reads later.
        let parameters = args
            .iter()
            .zip(&physical)
            .map(|(&argument, &ty)| {
                let holder = match self.ir.expr(argument) {
                    IrExpr::GetValue(value) => Some(*value),
                    _ => None,
                };
                (holder, slot_words(ty))
            })
            .collect::<Vec<_>>();
        let base = self.inline_splice_base(self.frame.aligned_call_operand_base(&parameters));
        let frame = krusty::jvm::inline::spliced_frame(body, target.splice_desc, &[], base)?;
        let probe =
            krusty::jvm::inline::splice_unified(body, target.splice_desc, base, &[], 0, self.cw)?;
        if (!probe.handlers.is_empty() || !probe.external_branches.is_empty())
            && code.stack_height() != 0
        {
            return None;
        }
        self.emit_call_descriptor_operands(
            call_expression,
            leading_non_argument_operands,
            args,
            &physical,
            code,
        )
        .ok()?;
        let argument_words = physical.iter().map(|&ty| i32::from(slot_words(ty))).sum();
        let result_words = descriptor_ret_words(target.descriptor);
        let splice_start = code.bytes.len();
        let rewritten = if probe.needs_relayout {
            krusty::jvm::inline::splice_unified(
                body,
                target.splice_desc,
                base,
                &[],
                splice_start,
                self.cw,
            )?
        } else {
            probe
        };
        bind_inline_handlers(code, &rewritten.handlers);
        let result_words = if rewritten.falls_through {
            result_words
        } else {
            0
        };
        code.splice_inline(InlineSplice {
            bytes: &rewritten.bytes,
            external_branches: &rewritten.external_branches,
            body_stack: body.max_stack,
            top_local: frame.top_local,
            arg_words: argument_words,
            ret_words: result_words,
            falls_through: rewritten.falls_through,
        });
        self.frame.reserve_through(frame.top_local);
        self.record_spliced_lines(
            &rewritten.lines,
            body,
            target.inline_only,
            if rewritten.needs_relayout {
                0
            } else {
                splice_start
            },
            code,
        );
        self.record_spliced_locals(
            &rewritten.locals,
            target.inline_only,
            if rewritten.needs_relayout {
                0
            } else {
                splice_start
            },
            code,
        );
        Some(())
    }

    /// The lines the caller's own source claims in its source map.
    fn claimable_lines(&self) -> u16 {
        u16::try_from(self.ir.source_line_count)
            .unwrap_or(u16::MAX)
            .max(1)
    }

    /// Where an inlined body's frame starts: kotlinc's frame size at the call (`frame_size`),
    /// above every live temporary. Not the method's `max_locals`: a block that ended before the
    /// call has handed its slots back, and the inlined body reuses them as kotlinc's does.
    fn inline_splice_base(&self, frame_size: u16) -> u16 {
        self.temporaries
            .live_to_clear()
            .into_iter()
            .map(|(slot, ty)| slot + slot_words(ty))
            .fold(frame_size, u16::max)
    }

    /// Inline `target`, a call without literal lambda arguments its body invokes, through the
    /// ported inliner. `None` when this path does not cover a live call, which then stays a direct
    /// call; `Some(())` once the inlined code is written, or when the call is already unreachable
    /// and therefore needs no bytecode.
    pub(super) fn try_inline_classpath_body(
        &mut self,
        call: &ClasspathInlineCall<'_, '_>,
        code: &mut CodeBuilder,
    ) -> Option<()> {
        let ClasspathInlineCall { target, args, .. } = *call;
        if code.is_dead() {
            return Some(());
        }
        let CalleeNodes {
            declared,
            callee,
            default_lambdas,
        } = match self.inline_callee_nodes(call) {
            Ok(nodes) => nodes,
            Err(error) => {
                krusty::trace_compiler!("splice", "unified inliner cannot read the body: {error}");
                return None;
            }
        };
        if let Some(shape) = inliner::unsupported_shape(&callee) {
            krusty::trace_compiler!("splice", "unified inliner declines {shape:?}");
            return None;
        }
        let physical = parse_descriptor_params(target.splice_desc)?;
        if physical.len() != args.len() {
            return None;
        }
        let supplies = self.parameter_supplies(call, &physical, &callee, &declared);
        let Some(supplies) = supplies else {
            krusty::trace_compiler!("splice", "unified inliner cannot bind the arguments");
            return None;
        };
        let mut lambdas = Vec::new();
        let mut captured = Vec::new();
        let mut lambda_bindings = HashMap::default();
        let loaded = self
            .load_default_lambdas(call, &default_lambdas, &physical)
            .and_then(|loaded| {
                for (operand, mut lambda) in loaded {
                    default_bridge::append_default_lambda_captures(&mut lambda, &mut captured)?;
                    lambda_bindings.insert(operand, lambdas.len());
                    lambdas.push(lambda);
                }
                Ok(())
            });
        if let Err(error) = loaded {
            krusty::trace_compiler!("splice", "unified inliner declines: {error:?}");
            return None;
        }
        let parameters = self.call_parameters(
            call,
            &supplies,
            &physical,
            &lambda_bindings,
            captured,
            &lambdas,
        );
        let base = self.inline_splice_base(self.frame.size());
        let inlined_call = InlinedCall {
            call: *call,
            physical: &physical,
            supplies: &supplies,
        };
        let inlined = InlinedLambdas {
            lambdas: &lambdas,
            lines: SourceMap::default(),
            captures: &[],
        };
        // The route was settled from the callee's facts before any argument was evaluated: a body
        // the port then cannot inline is an error, never a direct call.
        if let Err(error) =
            self.emit_inlined_call(&inlined_call, &callee, &parameters, inlined, base, code)
        {
            self.run.set_emit_error(format!(
                "the compiled inline body of `{}` cannot be inlined: {error:?}",
                target.name
            ));
        }
        Some(())
    }

    /// Inline a call that route planning gave to the port ([`LambdaCallRoute::MethodInliner`]):
    /// each literal lambda its body invokes is compiled to a node and placed at those `invoke`s.
    /// An error is a broken invariant of that plan and fails the emission; the call is never
    /// retried as a splice.
    ///
    /// When the body only passes its lambdas to the anonymous objects it constructs
    /// (`LambdaPlacement::Objects`), their code is written into the regenerated objects alone, as
    /// kotlinc's is: what compiling them left in the caller's pool and source map is forgotten.
    pub(super) fn inline_classpath_lambda_call(
        &mut self,
        call: &ClasspathInlineCall<'_, '_>,
        callee: &MethodNode,
        default_lambdas: &[inliner::ExtractedDefaultLambda],
        placement: LambdaPlacement,
        code: &mut CodeBuilder,
    ) -> Result<(), &'static str> {
        let ClasspathInlineCall {
            call_expression,
            target,
            args,
            leading_non_argument_operands,
            ..
        } = *call;
        if code.is_dead() {
            return Ok(());
        }
        let physical = parse_descriptor_params(target.splice_desc)
            .ok_or("an inline callee's descriptor cannot be parsed")?;
        let declared = MethodNode::read(ACC_STATIC, target.name, target.splice_desc, call.body)
            .map_err(|_| UNREADABLE_INLINE_BODY)?;
        let supplies = self
            .parameter_supplies(call, &physical, callee, &declared)
            .ok_or("a function-typed argument has no published crossinline/noinline modifier")?;
        let mut lambdas = Vec::new();
        let mut captured = Vec::new();
        let mut captures = Vec::new();
        let mut lambda_bindings = HashMap::default();
        let checkpoint = self.cw.checkpoint();
        if matches!(placement, LambdaPlacement::Invokes) {
            self.cw
                .start_inline_lambda_source_map(self.claimable_lines());
        }
        for (index, &argument) in args.iter().enumerate() {
            if !self.is_inlined_literal(
                call_expression,
                leading_non_argument_operands,
                index,
                argument,
            )? {
                continue;
            }
            let crossinline = index
                .checked_sub(leading_non_argument_operands)
                .and_then(|parameter| {
                    crate::inline_parameters::crossinline_literal_moves(
                        self.ir,
                        call_expression,
                        parameter,
                    )
                })
                .ok_or("an inlined lambda's parameter published no modifier")?;
            // A `crossinline` lambda is placed in an object the callee builds, which casts its
            // result where the object invokes it: only a lambda inlined into the call's own body
            // leaves the cast to the call's generic result.
            let erased_by_callee = !crossinline
                && index
                    .checked_sub(leading_non_argument_operands)
                    .is_some_and(|parameter| {
                        self.lambda_result_erased_by_callee(call_expression, parameter)
                    });
            let argument = self.inline_lambda_node(
                argument,
                target.name,
                crossinline,
                erased_by_callee,
                call_expression,
            )?;
            let start = captured.len();
            for &capture in &argument.captures {
                captured.push(Parameter {
                    category: Category::of_descriptor(&type_descriptor(capture.ty)),
                    binding: self.capture_binding(capture.value, capture.ty),
                });
            }
            captures.extend_from_slice(&argument.captures);
            let mut lambda = argument.lambda;
            lambda.captured = start..captured.len();
            lambda_bindings.insert(index, lambdas.len());
            lambdas.push(lambda);
        }
        let loaded = self
            .load_default_lambdas(call, default_lambdas, &physical)
            .and_then(|loaded| {
                for (operand, mut lambda) in loaded {
                    default_bridge::append_default_lambda_captures(&mut lambda, &mut captured)?;
                    lambda_bindings.insert(operand, lambdas.len());
                    lambdas.push(lambda);
                }
                Ok(())
            });
        loaded.map_err(|error| {
            krusty::trace_compiler!("splice", "a default lambda is not inlined: {error:?}");
            "a default lambda of a planned call cannot be inlined"
        })?;
        // The lambdas' lines are lines of the caller's map as compiling them left it.
        let lambda_lines = self
            .cw
            .source_map_for_inlining(self.claimable_lines())
            .cloned()
            .unwrap_or_default();
        // Route planning keeps every lambda that declares a member of the caller on the bridge;
        // one that still does is a broken plan, never code left in the caller.
        match placement {
            LambdaPlacement::Objects => {
                if !self.cw.rollback(checkpoint) {
                    return Err("an object-only lambda declared a member of the calling class");
                }
            }
            LambdaPlacement::Invokes => {
                // Compiling a literal lambda into its scratch MethodNode may itself inline calls
                // and allocate their source-map ranges. The scratch compile is not source
                // execution order: the enclosing callee maps its own body before it inserts the
                // lambda. Restore the caller's map now; `CallLines::lambda` imports the saved
                // lambda map at the insertion.
                self.cw.restore_source_map(&checkpoint);
            }
        }
        let parameters = self.call_parameters(
            call,
            &supplies,
            &physical,
            &lambda_bindings,
            captured,
            &lambdas,
        );
        let base = self.inline_splice_base(self.frame.size());
        let inlined_call = InlinedCall {
            call: *call,
            physical: &physical,
            supplies: &supplies,
        };
        let inlined = InlinedLambdas {
            lambdas: &lambdas,
            lines: lambda_lines,
            captures: &captures,
        };
        self.emit_inlined_call(&inlined_call, callee, &parameters, inlined, base, code)
            .map_err(|error| {
                krusty::trace_compiler!("splice", "the inliner rejected a planned call: {error:?}");
                self.run.inline_failure.record_detail(format!("{error:?}"));
                "the inliner rejected a call its route planning gave it"
            })
    }

    /// Each parameter's binding: a lambda the callee invokes, a caller local, or a temporary. A
    /// default bridge call's masks and method handle are none of the body's parameters. A function
    /// value the call passes for an inline suspend parameter is recorded as such (kotlinc's
    /// `NonInlineArgumentForInlineSuspendParameter.OTHER`).
    fn call_parameters(
        &self,
        call: &ClasspathInlineCall<'_, '_>,
        supplies: &[Supply],
        physical: &[Ty],
        lambda_bindings: &HashMap<usize, usize>,
        captured: Vec<Parameter>,
        lambdas: &[inliner::Lambda],
    ) -> Parameters {
        let ClasspathInlineCall {
            call_expression,
            args,
            leading_non_argument_operands,
            ..
        } = *call;
        let capture_owners = (0..captured.len())
            .map(|capture| {
                lambdas
                    .iter()
                    .position(|lambda| lambda.captured.contains(&capture))
                    .expect("every captured value belongs to a lambda")
            })
            .collect();
        let mut parameters = Vec::with_capacity(args.len());
        let mut non_inline_suspend = Vec::new();
        for (index, ((supply, &ty), &argument)) in
            supplies.iter().zip(physical).zip(args).enumerate()
        {
            let binding = match (lambda_bindings.get(&index), supply) {
                (_, Supply::MaskOperand) => continue,
                (Some(&lambda), Supply::Omitted) => Binding::DefaultLambda(lambda),
                (Some(&lambda), _) => Binding::Lambda(lambda),
                (None, Supply::CallerLocal) => self.caller_local_binding(argument, ty),
                (None, Supply::Unread) => Binding::Unread,
                (
                    None,
                    Supply::Stored | Supply::StoredAhead | Supply::InPlace | Supply::Omitted,
                ) => Binding::Temporary,
            };
            let suspend_value = !matches!(binding, Binding::Lambda(_) | Binding::DefaultLambda(_))
                && index
                    .checked_sub(leading_non_argument_operands)
                    .and_then(|parameter| {
                        crate::inline_parameters::is_inline_suspend_parameter(
                            self.ir,
                            call_expression,
                            parameter,
                        )
                    })
                    == Some(true);
            if suspend_value {
                non_inline_suspend.push(parameters.len());
            }
            parameters.push(Parameter {
                category: Category::of_descriptor(&type_descriptor(ty)),
                binding,
            });
        }
        Parameters {
            parameters,
            captured,
            capture_owners,
            non_inline_suspend,
        }
    }

    /// Evaluate the call's arguments into their temporaries, then write the inlined body.
    fn emit_inlined_call(
        &mut self,
        call: &InlinedCall<'_, '_>,
        callee: &MethodNode,
        parameters: &Parameters,
        inlined_lambdas: InlinedLambdas<'_>,
        base: u16,
        code: &mut CodeBuilder,
    ) -> Result<(), InlineError> {
        let InlinedLambdas {
            lambdas,
            lines: lambda_lines,
            captures,
        } = inlined_lambdas;
        let InlinedCall {
            call:
                ClasspathInlineCall {
                    call_expression,
                    target,
                    args,
                    leading_non_argument_operands,
                    body,
                    reified,
                    ..
                },
            physical,
            supplies,
        } = *call;
        // kotlinc maps the signature of an inline callee that has a method to call. An
        // `@InlineOnly` callee has none (its body only exists copied into the caller), so the
        // classes its signature names get no `InnerClasses` row from the call.
        if !target.inline_only {
            self.cw.map_inline_callee_signature(target.descriptor);
        }
        self.map_inline_type_arguments(call_expression);
        // The lambda's body is the caller's own code, and kotlinc's type mapper maps the type of
        // each parameter it declares even though the inliner binds it beside copied instructions.
        for lambda in lambdas {
            for descriptor in &lambda.parameter_types {
                self.cw.declare_inline_lambda_parameter_type(descriptor);
            }
        }
        let temporaries = parameters.temporaries();

        // Arguments, in order: each is stored right after it is evaluated.
        let argument_frame = self.frame.mark();
        self.frame.reserve_through(base);
        let origins = self.default_operand_origins(call_expression, args, false);
        let mut inside_run = false;
        let mut leases = Vec::new();
        let mut in_place = HashMap::default();
        for (index, _) in args.iter().enumerate() {
            // A default bridge call's masks and method handle are constants the body was
            // specialized for; they are not evaluated.
            if supplies[index] == Supply::MaskOperand {
                continue;
            }
            // A parameter the body never reads is still evaluated, in order, then dropped. It
            // takes no temporary: the next parameter keeps the slot kotlinc gives it.
            if supplies[index] == Supply::Unread {
                let operand_frame = self.frame.mark();
                self.mark_synthesized_operand_run(
                    Some((call_expression, &origins)),
                    index,
                    &mut inside_run,
                    code,
                );
                self.emit_call_operand(
                    call_expression,
                    leading_non_argument_operands,
                    args,
                    physical,
                    index,
                    code,
                );
                self.frame.rewind_to(operand_frame);
                super::discard(physical[index], code);
                continue;
            }
            // kotlinc's `putClosureParametersOnStack` runs where the lambda's argument stands: a
            // captured value that is not a caller local is evaluated into its temporary there,
            // between the arguments around the lambda, without a line of its own.
            if let Some(lambda) = lambda_at_argument(parameters, supplies, index) {
                for capture in lambdas[lambda].captured.clone() {
                    let Some(temporary) = temporaries[parameters.parameters.len() + capture] else {
                        continue;
                    };
                    let LambdaCapture {
                        value,
                        ty,
                        marks_line,
                    } = captures[capture];
                    let slot = base + temporary;
                    self.frame.reserve_through(slot);
                    let operand_frame = self.frame.mark();
                    // kotlinc reads a lambda's captured variable with no position, whereas a
                    // callable reference's bound receiver is a source expression evaluated into a
                    // temporary ahead of the inline call with its own source line.
                    if !marks_line {
                        code.line_mapper().open_no_line_scope();
                    }
                    self.emit_value(value, code);
                    let evaluated = self.value_ty(value);
                    self.unbox_captured_value_class(evaluated, ty, code);
                    if !marks_line {
                        code.line_mapper().close_no_line_scope();
                    }
                    self.frame.rewind_to(operand_frame);
                    let entered = self.frame.enter_temp(TempRole::InlineArgument, ty);
                    debug_assert_eq!(entered.slot(), slot);
                    store(ty, slot, code);
                    leases.push(self.lease_frame_temporary(entered, ty));
                }
                continue;
            }
            let Some(temporary) = temporaries[index] else {
                continue;
            };
            let slot = base + temporary;
            if supplies[index] == Supply::InPlace {
                in_place.insert(slot, index);
                continue;
            }
            self.frame.reserve_through(slot);
            // An omitted parameter's temporary is entered without a value: the bridge's default
            // code stores it (`frameMap.enterTemp` for `DEFAULT_PARAMETER`).
            if supplies[index] == Supply::Omitted {
                let entered = self
                    .frame
                    .enter_temp(TempRole::InlineArgument, physical[index]);
                debug_assert_eq!(entered.slot(), slot);
                leases.push(self.lease_frame_temporary(entered, physical[index]));
                continue;
            }
            let operand_frame = self.frame.mark();
            if supplies[index] == Supply::StoredAhead {
                self.frame
                    .reserve_through(slot + slot_words(physical[index]));
            }
            self.mark_synthesized_operand_run(
                Some((call_expression, &origins)),
                index,
                &mut inside_run,
                code,
            );
            let omits_line = self.inline_argument_omits_line(
                call_expression,
                leading_non_argument_operands,
                index,
                target.inline_only,
                args[index],
            );
            // The cast kotlinc builds around an erased local states its line where the value is
            // read, ahead of the temporary it is stored to.
            if self.reads_local_through_cast(args[index]) {
                if let Some(line) = self.expression_start_line(call_expression, code) {
                    code.mark_line(line);
                }
            }
            if omits_line {
                code.line_mapper().open_no_line_scope();
            }
            let outer_cast =
                std::mem::replace(&mut self.inline_only_operand_cast, target.inline_only);
            let ahead = supplies[index] == Supply::StoredAhead;
            self.receivers_ahead_evaluating += u32::from(ahead);
            self.emit_call_operand(
                call_expression,
                leading_non_argument_operands,
                args,
                physical,
                index,
                code,
            );
            self.inline_only_operand_cast = outer_cast;
            self.receivers_ahead_evaluating -= u32::from(ahead);
            if index < leading_non_argument_operands {
                self.cast_dispatch_receiver(args[index], physical[index], code);
            }
            if omits_line {
                code.line_mapper().close_no_line_scope();
            }
            self.frame.rewind_to(operand_frame);
            let entered = self
                .frame
                .enter_temp(TempRole::InlineArgument, physical[index]);
            debug_assert_eq!(entered.slot(), slot);
            store(physical[index], slot, code);
            leases.push(self.lease_frame_temporary(entered, physical[index]));
        }

        // Like any call, an inline call states its line once its arguments are evaluated; that line
        // is the call site the body's lines are mapped against. An `@InlineOnly` body whose
        // ordinary arguments are movable evaluates them where the copied body loads them: kotlinc
        // generated that code, with its lines, before the call marked its own, and the call's
        // entry stands ahead of them (see `CodeBuilder::mark_in_place_call_line`).
        let call_mark = self.expression_start_line(call_expression, code);
        let marks_in_place = supplies.contains(&Supply::InPlace);
        let in_place_mark = marks_in_place.then(|| {
            let pc = code.bytes.len().min(usize::from(u16::MAX)) as u16;
            (code.line_entry_count(), pc)
        });
        if !marks_in_place {
            if let Some(line) = call_mark {
                code.mark_line(line);
            }
        }
        let caller_line = match (marks_in_place, call_mark) {
            (true, Some(line)) => Some(line.min(u32::from(u16::MAX)) as u16),
            _ => code.current_line(),
        };
        // A call inside code copied from a same-module inline function is mapped under the
        // outermost expansion's call, as kotlinc's inliner remaps the nested call site when the
        // enclosing body is inlined; the mark above is only that copy's own mapped line.
        let outermost_call_line = self
            .ir
            .inline_copy_provenance(call_expression)
            .and_then(|frames| frames.iter().rev().find_map(|frame| frame.call_line))
            .and_then(|line| u16::try_from(line).ok());
        let call_line = outermost_call_line.or(caller_line).unwrap_or(1);
        let claimable = self.claimable_lines();
        let bodies = self.bodies;
        // The body is numbered from the method's scopes so far, its own scope at the call's line
        // (`currentCallSiteLineNumber = lastLineNumber`).
        let mapped_default_line = self.inline_scopes.is_some_and(|scopes| {
            self.copied_frames
                .open
                .iter()
                .rfind(|frame| frame.default.is_some())
                .is_some_and(|frame| {
                    frame.default_body_scope.is_some()
                        || frame
                            .scopes_numbered
                            .is_some_and(|before| scopes.inlined > before)
                })
        });
        let marker_line = if mapped_default_line {
            // A previously numbered scope keeps the stub's mapped call line. Earlier releases
            // use the first marker's line for the outer call, even if it is in a default body.
            caller_line.or(outermost_call_line)
        } else {
            outermost_call_line.or(caller_line)
        };
        let mut scopes = self.inline_scopes.take().map(|mut scopes| {
            scopes.call_site_line = marker_line.map_or(-1, i32::from);
            scopes
        });
        let enclosing_expansions = self
            .ir
            .inline_copy_provenance(call_expression)
            .map_or(0, <[_]>::len);
        self.map_reified_argument_classes(reified);
        let mut lines = CallLines {
            emitter: self,
            body,
            inline_only: target.inline_only,
            call_line,
            claimable,
            visited: HashMap::default(),
            lambda_lines: &lambda_lines,
            lambda_line_copier: LineCopier::default(),
            default_lambda_visited: HashMap::default(),
        };
        let mut objects =
            lines
                .emitter
                .call_objects(call_expression, target.name, lambda_lines.clone());
        let (classifiers, run, owner, keep_finally_markers) = (
            lines.emitter.classifiers,
            lines.emitter.run,
            lines.emitter.owner.clone(),
            lines.emitter.finally_markers,
        );
        let mut enum_entries = entries_mappings::CallEnumEntries {
            classifiers,
            run,
            owner: &owner,
        };
        let inlined = inliner::inline(
            callee,
            parameters,
            lambdas,
            target.inline_only,
            base,
            reified,
            inliner::InliningContext {
                lines: &mut lines,
                classes: &bodies,
                objects: &mut objects,
                enum_entries: &mut enum_entries,
                scopes: scopes.as_mut(),
                keep_finally_markers,
                // A call inside another expansion's copy is inlined once more for each enclosing
                // expansion; kotlinc suffixes the callee's values with one more `$iv` per level.
                enclosing_expansions,
            },
        );
        self.inline_scopes = scopes;
        let mut inlined = match inlined {
            Ok(inlined) => inlined,
            Err(error) => {
                for lease in leases {
                    self.release_temporary(lease);
                }
                self.frame.rewind_to(argument_frame);
                return Err(error);
            }
        };
        if self.ir.checked_type(call_expression) == Some(Ty::Unit) {
            krusty::jvm::bytecode_passes::coroutines::markers::bind_generic_suspend_call_to_unit(
                &mut inlined.nodes,
            );
        }
        let placement = InlinePlacement {
            call_expression,
            args,
            leading_non_argument_operands,
            physical,
            inline_only: target.inline_only,
            in_place,
            origins: &origins,
        };
        // kotlinc's `inlineCall`: a body with a loop or a try/catch (`requiresEmptyStackOnEntry`)
        // is bracketed by `beforeInlineCall`/`afterInlineCall`, and FixStack saves whatever the
        // caller already pushed into locals there, when the class is written. kotlinc brackets
        // every such body; around an empty stack FixStack only removes the markers, so they are
        // written where there is something to save.
        let spills_operands =
            inliner::requires_empty_stack_on_entry(callee) && code.stack_height() != 0;
        if spills_operands {
            krusty::trace_compiler!(
                "splice",
                "{}.{} saves {} operand word(s) around its body",
                target.owner,
                target.name,
                code.stack_height()
            );
            code.inline_call_marker(true);
        }
        // Inside the bracket the body runs over the empty stack FixStack leaves.
        let saved = code.stack_height();
        if spills_operands {
            code.save_inline_stack_prefix();
        }
        let started_live = code.can_fall_through();
        let left_by_lambda = self.write_inlined_node(&inlined, placement, code);
        for argument in reified.classes.values() {
            if let krusty::jvm::reified_arguments::ReifiedArgument::Class { internal, .. } =
                argument
            {
                self.cw.claim_reified_class(internal);
            }
        }
        if let (Some((index, pc)), Some(line)) = (in_place_mark, call_mark) {
            code.mark_in_place_call_line(index, pc, line);
        }
        if spills_operands {
            code.inline_call_marker(false);
            code.restore_inline_stack_prefix(saved);
        }
        // kotlinc's `markLineNumberAfterInlineIfNeeded`: inside a condition the caller's line is
        // marked again for the jump that follows; elsewhere it is forgotten, so the next mark of
        // any line is written.
        let restores_line = self.restores_line_after_inline();
        // KotlinNothingValueExceptionLowering gives the synthetic throw the call's offsets.
        // An inlined Nothing body can make the throw unreachable while its line still survives.
        if let Some(line) = call_mark.filter(|_| {
            started_live
                && !code.can_fall_through()
                && (left_by_lambda || self.value_ty(call_expression) == Ty::Nothing)
        }) {
            code.line_after_inlined_exit(restores_line, line);
        } else {
            code.line_after_inline(restores_line);
        }

        for lease in leases {
            self.release_temporary(lease);
        }
        self.frame.note_reach(code.max_locals);
        self.frame.rewind_to(argument_frame);
        Ok(())
    }

    /// A source lambda with an inline body, or an unbound constructor reference the inliner places
    /// as that lambda.
    fn is_inline_lambda_shape(&self, argument: u32) -> bool {
        matches!(
            self.ir.expr(argument),
            IrExpr::Lambda {
                inline_body: Some(_),
                ..
            }
        ) || callable_reference_template(self.ir, argument).is_some()
    }

    /// Whether argument `index` of `call_expression` is a literal lambda the inline body's invokes
    /// expand: one passed to an inline parameter ([`crate::inline_parameters`]). A literal for a
    /// `noinline` or non-function parameter is an ordinary argument, the function object the body
    /// receives. An error is a literal the call published no parameter facts for.
    pub(super) fn is_inlined_literal(
        &self,
        call_expression: u32,
        leading_non_argument_operands: usize,
        index: usize,
        argument: u32,
    ) -> Result<bool, &'static str> {
        if !self.is_inline_lambda_shape(argument) {
            return Ok(false);
        }
        index
            .checked_sub(leading_non_argument_operands)
            .and_then(|parameter| {
                crate::inline_parameters::is_inline_parameter(self.ir, call_expression, parameter)
            })
            .ok_or("a lambda argument has no published parameter modifier and declared type")
    }

    /// The positions of `args` holding a literal the inline body's invokes expand, by
    /// [`Self::is_inlined_literal`].
    pub(super) fn inlined_literal_positions(
        &self,
        call_expression: u32,
        leading_non_argument_operands: usize,
        args: &[u32],
    ) -> Result<Vec<usize>, &'static str> {
        let mut positions = Vec::new();
        for (index, &argument) in args.iter().enumerate() {
            if self.is_inlined_literal(
                call_expression,
                leading_non_argument_operands,
                index,
                argument,
            )? {
                positions.push(index);
            }
        }
        Ok(positions)
    }

    /// kotlinc's choice per argument. An `@InlineOnly` callee reads a dispatch receiver or ordinary
    /// argument that is already a local from that local (`genOrGetLocal`), including a local under
    /// a representation-preserving reference coercion; its extension receiver is stored when the
    /// body reads it. A parameter that callee loads only for the null check inlining removes is
    /// evaluated and popped, and takes no slot. An ordinary inline function stores that parameter
    /// anyway, so the caller's `$iv` local exists. When the body loads its parameters first, the
    /// stored arguments are instead evaluated in place.
    ///
    /// `None` only when a function-typed local has no provider-published `crossinline`/`noinline`
    /// modifier. An inline parameter, `crossinline` included, reads that local where it already
    /// lives; a `noinline` parameter is stored like an ordinary value.
    ///
    /// kotlinc asks whether arguments go in place of the body as the class file declares it
    /// (`declared`), before a default bridge's mask header is resolved; every other question is
    /// asked of the body that is inlined (`callee`).
    fn parameter_supplies(
        &self,
        call: &ClasspathInlineCall<'_, '_>,
        physical: &[Ty],
        callee: &MethodNode,
        declared: &MethodNode,
    ) -> Option<Vec<Supply>> {
        let ClasspathInlineCall {
            call_expression,
            target,
            args,
            leading_non_argument_operands,
            defaults,
            ..
        } = *call;
        let function_typed = |argument: u32| {
            let semantic = self
                .ir
                .logical_type(argument)
                .unwrap_or_else(|| self.value_ty(argument));
            semantic.non_null().is_fun()
        };
        let in_place = target.inline_only
            && !args.is_empty()
            && !args.iter().any(|&argument| function_typed(argument))
            && inliner::can_inline_arguments_in_place(declared)
            && in_place_arguments::arguments_movable(self.ir, args, self)
            && !self.inline_arguments_poisoned(call_expression);
        let mut supplies = Vec::with_capacity(args.len());
        for (index, &argument) in args.iter().enumerate() {
            if let Some(supply) =
                defaults.and_then(|_| self.default_bridge_supply(call_expression, args, index))
            {
                supplies.push(supply);
                continue;
            }
            let evaluated = if in_place {
                Supply::InPlace
            } else if self.receiver_read_twice(call, physical, callee, index) {
                Supply::StoredAhead
            } else {
                Supply::Stored
            };
            // kotlinc does not store an inline suspend callee's continuation that is the caller's
            // own continuation local: the body reads that local, as every suspension point in the
            // caller does. An inline lambda's body reads its continuation as a value, which the
            // callee's parameter keeps in a local of its own (`$completion$iv`). A suspend
            // lambda's continuation is the lambda itself, `this` cast where it is read.
            // Suspend lowering records the operand it inserted; with an omitted default argument
            // that is before the `$default` mask and marker, not the last operand.
            let lambda_continuation = index
                .checked_sub(leading_non_argument_operands)
                .is_some_and(|argument_index| {
                    self.default_call_operands
                        .is_continuation(call_expression, argument_index)
                })
                && self.cast_local_operand(argument).is_some();
            let own_continuation =
                self.reads_continuation_local(argument) && !self.continuation_is_lambda_value();
            if own_continuation || lambda_continuation {
                supplies.push(Supply::CallerLocal);
                continue;
            }
            // An `@InlineOnly` body contributes no debug locals. A parameter it loads only for
            // the null check inlining deletes is evaluated and popped, and the next parameter
            // keeps the slot kotlinc gives it. An ordinary inline function still stores that
            // parameter: the caller's table keeps its `$iv` local. An inlined lambda is not a
            // value the body loads.
            match self.is_inlined_literal(
                call_expression,
                leading_non_argument_operands,
                index,
                argument,
            ) {
                Ok(false) if target.inline_only => {
                    let parameter_slot =
                        physical.iter().take(index).map(|ty| slot_words(*ty)).sum();
                    let parameter_read = inliner::reads_local(callee, parameter_slot)
                        || callee.nodes.iter().any(|node| {
                            matches!(
                                node,
                                Node::Insn(Insn::Iinc { slot, .. }) if *slot == parameter_slot
                            )
                        });
                    if !parameter_read {
                        supplies.push(Supply::Unread);
                        continue;
                    }
                }
                Ok(_) => {}
                Err(_) => return None,
            }
            let Some(operand) = self.reference_local_operand(argument) else {
                supplies.push(evaluated);
                continue;
            };
            if !self.local_needs_no_boxing(operand, physical[index]) {
                supplies.push(evaluated);
                continue;
            }
            if self.is_extension_receiver_argument(
                call_expression,
                leading_non_argument_operands,
                index,
            ) {
                supplies.push(evaluated);
                continue;
            }
            // A function value for an inline parameter is read from its local by every inline
            // callee: the body's invokes load it where it lives (`genOrGetLocal`).
            if function_typed(operand) {
                let parameter = index.checked_sub(leading_non_argument_operands)?;
                if crate::inline_parameters::is_inline_parameter(
                    self.ir,
                    call_expression,
                    parameter,
                )? {
                    supplies.push(Supply::CallerLocal);
                    continue;
                }
            }
            if !target.inline_only {
                supplies.push(evaluated);
                continue;
            }
            supplies.push(Supply::CallerLocal);
        }
        Some(supplies)
    }

    /// Whether argument `index` is the extension receiver of an `@InlineOnly` body that reads it
    /// more than once, over an expression that asserts a Java value not null: kotlinc's inliner
    /// keeps the checked value's temporary below what the expression allocates.
    fn receiver_read_twice(
        &self,
        call: &ClasspathInlineCall<'_, '_>,
        physical: &[Ty],
        callee: &MethodNode,
        index: usize,
    ) -> bool {
        let ClasspathInlineCall {
            call_expression,
            target,
            leading_non_argument_operands,
            ..
        } = *call;
        let extension_receiver = self.is_extension_receiver_argument(
            call_expression,
            leading_non_argument_operands,
            index,
        );
        let parameter_slot = physical.iter().take(index).map(|ty| slot_words(*ty)).sum();
        target.inline_only
            && extension_receiver
            && self.operand_runs_extension_receiver_assertion(call.args[index])
            && inliner::loads_local_repeatedly(callee, parameter_slot)
    }

    /// Whether evaluating `operand` runs kotlinc's implicit not-null assertion over an extension
    /// receiver outside any inline call. An inline call inside the operand stores its own
    /// arguments, the checked receiver among them, at its own slots and hands them back, so the
    /// assertion does not move the slot of the enclosing call's argument.
    pub(super) fn operand_runs_extension_receiver_assertion(&self, operand: u32) -> bool {
        if matches!(
            self.ir.expr(operand),
            IrExpr::NotNullAssert { check, .. } if check.guards_extension_receiver()
        ) {
            return true;
        }
        if self.runs_inline_body(operand) {
            return false;
        }
        let mut found = false;
        krusty::ir::for_each_child(&self.ir.exprs, operand, &mut |child| {
            found = found || self.operand_runs_extension_receiver_assertion(child);
        });
        found
    }

    fn runs_inline_body(&self, call: u32) -> bool {
        self.ir.compiled_inline_call(call).is_some()
            || matches!(
                self.ir.expr(call),
                IrExpr::Call { callee, .. }
                    if matches!(&**callee, Callee::Static { inline, .. } if *inline != krusty::libraries::InlineKind::None)
            )
    }

    fn is_extension_receiver_argument(
        &self,
        call_expression: u32,
        leading_non_argument_operands: usize,
        index: usize,
    ) -> bool {
        self.ir
            .static_extension_receivers
            .get(&call_expression)
            .is_some_and(|&position| position as usize + leading_non_argument_operands == index)
    }

    /// Whether kotlinc's `IrInlineCodegen.genValueAndPut` evaluates argument `index` via
    /// `ExpressionCodegen.genOrGetLocal` and obtains a `StackValue.Local` without marking its line.
    pub(super) fn inline_argument_omits_line(
        &self,
        call_expression: u32,
        leading_non_argument_operands: usize,
        index: usize,
        inline_only: bool,
        argument: u32,
    ) -> bool {
        // A suspension's result bound to a temporary before the call is stored into the parameter
        // straight from the resumption: kotlinc has no read of it to give a line.
        self.reads_suspension_result_temporary(argument)
            || inline_only
                && !self.is_extension_receiver_argument(
                    call_expression,
                    leading_non_argument_operands,
                    index,
                )
                && self.gen_or_get_local_operand(argument)
    }

    /// Whether `argument` reads an unnamed local that was declared as the result of a suspension.
    fn reads_suspension_result_temporary(&self, argument: u32) -> bool {
        let IrExpr::GetValue(read) = self.ir.expr(argument) else {
            return false;
        };
        self.ir.exprs.iter().any(|declaration| {
            matches!(
                declaration,
                IrExpr::Variable { index, named: false, init: Some(init), .. }
                    if index == read && self.erased_suspension_point(*init).is_some()
            )
        })
    }

    /// Whether `argument` is a caller local variable (possibly wrapped in a backend-inserted
    /// value-class box/unbox, pass-through block, or non-narrowing widening coercion, never a user
    /// cast or smart cast).
    fn gen_or_get_local_operand(&self, mut current: u32) -> bool {
        loop {
            match self.ir.expr(current) {
                IrExpr::GetValue(value) => return self.slots.contains_key(value),
                IrExpr::Block {
                    stmts,
                    value: Some(inner),
                } if stmts.is_empty()
                    && !crate::line_numbers::marks_line_at_start(self.ir, current)
                    && !crate::line_numbers::is_in_place_expansion(self.ir, current) =>
                {
                    current = *inner;
                }
                IrExpr::Call {
                    callee,
                    dispatch_receiver: None,
                    args,
                } if matches!(callee.as_ref(), Callee::Static { name, .. } if name == "box-impl")
                    && args.len() == 1
                    && self.ir.source_line(current).is_none() =>
                {
                    current = args[0];
                }
                IrExpr::Call {
                    callee,
                    dispatch_receiver: Some(receiver),
                    args,
                } if matches!(callee.as_ref(), Callee::Virtual { name, .. } if name == "unbox-impl")
                    && args.is_empty()
                    && self.ir.source_line(current).is_none() =>
                {
                    match self.ir.expr(*receiver) {
                        IrExpr::TypeOp {
                            op: IrTypeOp::Cast,
                            arg,
                            ..
                        } if self.ir.source_line(*receiver).is_none() => {
                            current = *arg;
                        }
                        _ => return false,
                    }
                }
                IrExpr::Block {
                    stmts,
                    value: Some(when_id),
                } if self.ir.source_line(current).is_none()
                    && stmts.len() == 1
                    && self.ir.jvm_value_class_null_guards.contains(when_id) =>
                {
                    let IrExpr::Variable {
                        init: Some(orig),
                        named: false,
                        ..
                    } = *self.ir.expr(stmts[0])
                    else {
                        return false;
                    };
                    current = orig;
                }
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if type_operand.is_reference()
                    && (type_operand.is_erased_top()
                        || self.reference_view_coercion(*arg, *type_operand))
                    && !(self.value_ty(*arg).is_nullable() && !type_operand.is_nullable()) =>
                {
                    current = *arg;
                }
                _ => return false,
            }
        }
    }

    /// The caller local an argument reads, through coercions that keep the reference as it is.
    ///
    /// `println(message)` widens `String` to `Any?`. That coercion writes no bytecode, so kotlinc's
    /// `genOrGetLocal` still loads the caller's local. A coercion that boxes or unboxes (`Int` to
    /// `Any`) is not this local: the parameter is a different representation.
    fn reference_local_operand(&self, argument: u32) -> Option<u32> {
        let mut current = argument;
        loop {
            match self.ir.expr(current) {
                IrExpr::GetValue(value) if self.slots.contains_key(value) => return Some(current),
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } if self.reference_view_coercion(*arg, *type_operand) => current = *arg,
                _ => return None,
            }
        }
    }

    /// Whether an implicit coercion leaves a reference value in the same JVM representation.
    fn reference_view_coercion(&self, arg: u32, type_operand: Ty) -> bool {
        let source = self.value_ty(arg);
        let target = ir_ty_to_jvm(&stored_value_ty(type_operand));
        source.is_reference()
            && target.is_reference()
            && source.scalar_value_repr().is_none()
            && type_operand.scalar_value_repr().is_none()
    }

    /// Whether `value` is the receiver or a declared parameter of the function being emitted.
    fn is_parameter_of_current_function(&self, value: u32) -> bool {
        let Some(function) = self.function else {
            return false;
        };
        let function = &self.ir.functions[function as usize];
        let receiver = u32::from(function.dispatch_receiver.is_some());
        value < receiver + function.params.len() as u32
    }

    /// Whether `argument` reads a local the platform erased, whose declared type differs from the
    /// slot it lives in: kotlinc reads it through a cast node, which writes nothing when the
    /// consumer takes the erased type.
    fn reads_local_through_cast(&self, argument: u32) -> bool {
        let argument = self.reference_local_operand(argument).unwrap_or(argument);
        let IrExpr::GetValue(value) = self.ir.expr(argument) else {
            return false;
        };
        let Some(&(_, local)) = self.slots.get(value) else {
            return false;
        };
        // Only a parameter of the method being written: the platform erased it. A local an
        // inlined callee declares reads as the callee's own erased bytecode does, with no cast.
        if !self.is_parameter_of_current_function(*value) {
            return false;
        }
        self.ir.logical_type(argument).is_some_and(|logical| {
            let read = ir_ty_to_jvm(&stored_value_ty(logical));
            read.is_reference()
                && logical.scalar_value_repr().is_none()
                && !self.is_value_class_ty(&logical)
                && !krusty::jvm::names::same_type_descriptor(local, read)
        })
    }

    /// kotlinc's `isLocalWithNoBoxing`: the local and the parameter are both primitive or both
    /// references, and no value class is boxed or unboxed between them.
    fn local_needs_no_boxing(&self, argument: u32, parameter: Ty) -> bool {
        let IrExpr::GetValue(value) = self.ir.expr(argument) else {
            return false;
        };
        let Some(&(_, local)) = self.slots.get(value) else {
            return false;
        };
        let primitive = |ty: Ty| !ty.is_reference() && slot_words(ty) > 0;
        if primitive(local) || primitive(parameter) {
            return local == parameter;
        }
        if self.reads_local_through_cast(argument) {
            return false;
        }
        local.scalar_value_repr().is_none() && parameter.scalar_value_repr().is_none()
    }

    /// Whether `argument` is the continuation this emission reads from its own local, rather than
    /// a fake continuation or one the CPS pass bound to a value.
    pub(super) fn reads_continuation_local(&self, argument: u32) -> bool {
        matches!(self.ir.expr(argument), IrExpr::CurrentContinuation)
            && self.continuation_slot.is_some()
            && !self.is_fake_continuation(argument)
    }

    /// The local a cast reads, when `argument` is a cast of a local: a suspend lambda's own
    /// continuation operand, `this` as `Continuation`.
    fn cast_local_operand(&self, argument: u32) -> Option<u32> {
        match self.ir.expr(argument) {
            IrExpr::TypeOp {
                op: IrTypeOp::Cast,
                arg,
                ..
            } if matches!(self.ir.expr(*arg), IrExpr::GetValue(value) if self.slots.contains_key(value)) => {
                Some(*arg)
            }
            _ => None,
        }
    }

    /// The caller local an argument is read from, coerced to the parameter's class as kotlinc's
    /// `StackValue.coerce` does between two reference types.
    /// A lambda's captured value is read from the caller local it lives in, as kotlinc binds a
    /// captured local; any other captured value is evaluated into a temporary of the inline frame.
    fn capture_binding(&self, capture: u32, ty: Ty) -> Binding {
        if self.captures_caller_local(capture, ty) {
            self.caller_local_binding(capture, ty)
        } else {
            Binding::Temporary
        }
    }

    fn captures_caller_local(&self, capture: u32, target: Ty) -> bool {
        self.reads_continuation_local(capture)
            || matches!(
                self.ir.expr(capture),
                IrExpr::GetValue(value)
                    if self.slots.get(value).is_some_and(|&(_, local)| {
                        self.unboxed_value_class(local, target).is_none()
                    })
            )
    }

    fn caller_local_binding(&self, argument: u32, parameter: Ty) -> Binding {
        if self.reads_continuation_local(argument) {
            let slot = self
                .continuation_slot
                .expect("a continuation read binds the continuation slot");
            return Binding::CallerLocal {
                slot,
                category: Category::Reference,
                checkcast: None,
            };
        }
        let argument = self
            .reference_local_operand(argument)
            .or_else(|| self.cast_local_operand(argument))
            .unwrap_or(argument);
        let IrExpr::GetValue(value) = self.ir.expr(argument) else {
            unreachable!("a caller-local argument is a local read");
        };
        let (slot, local) = self.slots[value];
        let category = Category::of_descriptor(&type_descriptor(local));
        let checkcast = (category == Category::Reference
            && !krusty::jvm::names::same_type_descriptor(local, parameter)
            && !super::operand_representation::is_array_widening_to_object_elements(
                &type_descriptor(local),
                &type_descriptor(parameter),
            ))
        .then(|| checkcast_internal(parameter))
        .flatten();
        Binding::CallerLocal {
            slot,
            category,
            checkcast,
        }
    }

    /// Cast a dispatch receiver of a subclass to the inlined member's declaring class, which the
    /// splice descriptor names for it.
    fn cast_dispatch_receiver(&mut self, receiver: u32, declaring: Ty, code: &mut CodeBuilder) {
        let (Some(source), Some(target)) = (
            self.value_ty(receiver).obj_internal(),
            declaring.obj_internal(),
        ) else {
            return;
        };
        if source != target {
            let class = self.cw.class_ref(&target.render());
            code.checkcast(class);
        }
    }

    /// Evaluate one call operand and adapt it to its descriptor type, as
    /// [`Self::emit_call_descriptor_operands`] does for every operand in turn.
    fn emit_call_operand(
        &mut self,
        call_expression: u32,
        leading_non_argument_operands: usize,
        args: &[u32],
        physical: &[Ty],
        index: usize,
        code: &mut CodeBuilder,
    ) {
        // A smart cast on an argument is kotlinc's implicit cast: the argument is materialized at
        // the parameter's own slot, which writes the only `checkcast` and none for an `Object` one.
        // The leading receivers keep theirs, as for an ordinary call.
        let expression = if index < leading_non_argument_operands {
            args[index]
        } else {
            self.slot_operand(args[index])
        };
        // A generic call's result stays in its declaration's erased slot until the parameter's
        // own slot narrows it, as for an ordinary call's operand.
        let source = if ir_ty_to_jvm(&physical[index]).is_jvm_scalar() {
            self.emit_consumed_operand(expression, code)
        } else if let Some(wrapper) = self.emit_retained_array_element(expression, code) {
            wrapper
        } else if let Some(wrapper) = self.emit_retained_wrapper(expression, code) {
            wrapper
        } else {
            self.emit_consumed_operand(expression, code)
        };
        match index.checked_sub(leading_non_argument_operands) {
            Some(argument_index) => self.adapt_physical_call_operand_for(
                call_expression,
                argument_index,
                expression,
                source,
                physical[index],
                code,
            ),
            None => self.adapt_physical_operand_for(expression, source, physical[index], code),
        }
    }

    /// Write an inlined node into the caller: labels become caller labels, jumps and switches are
    /// linked through them, every other instruction is encoded against the caller's pool, line
    /// numbers are mapped into the caller's source map, and an in-place argument is evaluated where
    /// the body loads its temporary.
    fn write_inlined_node(
        &mut self,
        inlined: &MethodNode,
        mut placement: InlinePlacement<'_>,
        code: &mut CodeBuilder,
    ) -> bool {
        let shapes = stack_shapes(inlined).expect("an inlined body's stack was already followed");
        let baseline = code.stack_height();
        let labels: Vec<Label> = (0..inlined.label_count())
            .map(|_| code.new_label())
            .collect();
        let mut bound_at = vec![None; labels.len()];
        let mut bound_dead = vec![false; labels.len()];
        for block in &inlined.try_catch_blocks {
            let catch_type = block
                .catch_type
                .as_deref()
                .map_or(0, |class| self.cw.class_ref(class));
            code.add_exception(
                labels[block.start.index()],
                labels[block.end.index()],
                labels[block.handler.index()],
                catch_type,
            );
        }
        let mut top_local = 0u16;
        let mut duplicating: Option<(u8, u16)> = None;
        // The expanded lambdas' `beforeInlineCall`/`afterInlineCall` brackets that are written:
        // those with operands to save, the caller's or the body's own. FixStack stores them into
        // locals when the class is written, so inside a written bracket the stack holds only what
        // the lambda pushes, as `stack_shapes` follows it.
        let mut brackets: Vec<bool> = Vec::new();
        // A marked return is being written: the protected regions reopen after it.
        let mut returning = None;
        // Where each marked return ran `finally` copies: the locals of this expansion end at the
        // returned value's spill and resume after the return, as kotlinc's inliner splits them.
        let mut finally_gaps: Vec<std::ops::Range<u16>> = Vec::new();
        let mut finally_gap_start = None;
        // A marked return that leaves a loop was written as the jump to it: the return goes.
        let mut jumped = false;
        // A lambda left the inlined body by a non-local `return`, `break` or `continue`.
        let mut left_by_lambda = false;
        let baseline_snapshot = code.stack_snapshot();
        let under = |brackets: &[bool]| {
            if brackets.contains(&true) {
                0
            } else {
                baseline
            }
        };
        let restore_stack_shape =
            |brackets: &[bool], stack: &[Category], code: &mut CodeBuilder| {
                let suffix = stack.iter().map(|category| category.words() as u8);
                if brackets.contains(&true) {
                    code.set_stack_widths(suffix);
                } else {
                    code.restore_stack_with_widths(&baseline_snapshot, suffix);
                }
            };
        let prev_kept_dead_lines = code.set_kept_dead_lines(true);
        for (at, node) in inlined.nodes.iter().enumerate() {
            match node {
                Node::Label(label) => {
                    let caller = labels[label.index()];
                    match &shapes[at] {
                        Some(stack) if code.is_dead() => {
                            code.bind_external_target(caller);
                            restore_stack_shape(&brackets, stack, code);
                        }
                        Some(stack) => {
                            code.bind(caller);
                            restore_stack_shape(&brackets, stack, code);
                        }
                        None => code.bind(caller),
                    }
                    bound_dead[label.index()] = shapes[at].is_none();
                    bound_at[label.index()] = Some(code.bytes.len());
                    code.mark_unnamed_label();
                }
                Node::Line { line, start } => code.copy_inlined_line(*line, labels[start.index()]),
                Node::Insn(_) if is_before_inline_marker(node) => {
                    let saves = shapes[at]
                        .as_ref()
                        .is_some_and(|stack| under(&brackets) + words(stack) > 0);
                    if saves {
                        code.inline_call_marker(true);
                        code.set_stack_height(0);
                    }
                    brackets.push(saves);
                }
                // A non-local return of a lambda stays a return of this code, behind the
                // `finally` blocks active here; the lambda node that holds this code, if it is
                // one, marks it again when it is read back.
                // kotlinc's `generateAndInsertFinallyBlocks` lays the copies out above every
                // local of the inlined code (`frameMap.skipTo(intoNode.maxLocals)`), and marks
                // their lines afresh: the code around them ran under the inlined lines.
                // A marked return that names a loop is a `break` or `continue` of it, behind the
                // `finally` blocks between here and the loop.
                Node::Insn(_) if inliner::is_non_local_return_marker(node) => {
                    code.forget_line();
                    left_by_lambda = true;
                    let mark = self.frame.mark();
                    self.frame.reserve_through(inlined.locals_top());
                    let leaves =
                        inliner::non_local_return_name(node).and_then(Self::inlined_loop_jump);
                    match leaves {
                        Some((position, brk)) => {
                            // A `break` or `continue` that runs `finally` copies ends the
                            // locals the same way a return does.
                            let start = code.bytes.len();
                            if self.emit_inlined_loop_jump(position, brk, code) {
                                if let (Ok(start), Ok(end)) =
                                    (u16::try_from(start), u16::try_from(code.bytes.len()))
                                {
                                    finally_gaps.push(start..end);
                                }
                            }
                            jumped = true;
                        }
                        None => {
                            finally_gap_start =
                                (!self.return_finalizers.is_empty()).then_some(code.bytes.len());
                            returning = Some(self.emit_finalizers_before_return(code));
                        }
                    }
                    self.frame.rewind_to(mark);
                }
                Node::Insn(_) if std::mem::take(&mut jumped) => {}
                Node::Insn(_) if is_after_inline_marker(node) => {
                    if brackets.pop().unwrap_or(false) {
                        code.inline_call_marker(false);
                        if let Some(stack) = shapes.get(at + 1).cloned().flatten() {
                            restore_stack_shape(&brackets, &stack, code);
                        }
                    }
                }
                Node::Insn(insn) => {
                    if let Insn::Var { op, slot } = insn {
                        top_local = top_local.max(slot + var_words(*op));
                        if (0x15..=0x19).contains(op) {
                            if duplicating == Some((*op, *slot)) {
                                code.instruction(
                                    &[if var_words(*op) == 2 { 0x5c } else { 0x59 }],
                                    var_words(*op) as i32,
                                    false,
                                );
                                continue;
                            }
                            if let Some(index) = placement.in_place.remove(slot) {
                                self.emit_in_place_argument(&placement, index, *slot, code);
                                duplicating = Some((*op, *slot));
                                continue;
                            }
                        }
                    }
                    duplicating = None;
                    if let Insn::Iinc { slot, .. } = insn {
                        top_local = top_local.max(slot + 1);
                    }
                    // In a method the local coroutine transformer will rewrite, a suspension's `mark`
                    // stays the stand-in instruction it was read from, without interning
                    // `InlineMarker`. A body kept for inlining keeps the real call for the caller.
                    if self.uses_suspend_marker_stand_ins() && is_inline_marker(node, Some("mark"))
                    {
                        code.suspend_marker_call();
                        continue;
                    }
                    let live = !code.is_dead();
                    self.write_inlined_instruction(insn, &labels, code);
                    if let Some(transfer) = returning.take() {
                        if let Some(start) = finally_gap_start.take() {
                            if let (Ok(start), Ok(end)) =
                                (u16::try_from(start), u16::try_from(code.bytes.len()))
                            {
                                finally_gaps.push(start..end);
                            }
                        }
                        if live && !result_feeds_condition(&inlined.nodes[at + 1..]) {
                            code.mark_inlined_return();
                        }
                        transfer.finish(code);
                        self.reopen_finally_segments(code);
                    }
                }
            }
        }
        code.set_kept_dead_lines(prev_kept_dead_lines);
        code.ensure_locals(top_local);
        if !self.record_locals {
            return left_by_lambda;
        }
        let mut resumed = Vec::new();
        for local in &inlined.local_variables {
            let (Some(start), Some(end)) =
                (bound_at[local.start.index()], bound_at[local.end.index()])
            else {
                continue;
            };
            let (Ok(start), Ok(length)) = (
                u16::try_from(start),
                u16::try_from(end.saturating_sub(start)),
            ) else {
                continue;
            };
            let name = local.name.clone();
            if bound_dead[local.start.index()] && length == 0 {
                code.add_dead_local_entry(local.slot, &name, &local.desc);
            } else {
                // kotlinc writes each local's first segment in place and the segments after a
                // `finally` copy once every local has its own.
                let mut segments =
                    split_local_range(start, Some(length), code.bytes.len(), &finally_gaps)
                        .into_iter();
                if let Some((start, length)) = segments.next() {
                    code.add_local_entry(start, length, local.slot, &name, &local.desc);
                }
                resumed.extend(segments.map(|(resumes, length)| {
                    (
                        resumes,
                        start,
                        length,
                        local.slot,
                        name.clone(),
                        local.desc.clone(),
                    )
                }));
            }
        }
        // The segments after a `finally` copy follow in the order they resume, the locals that
        // resume together in the order they were declared.
        resumed.sort_by_key(|(resumes, declared, ..)| (*resumes, *declared));
        for (start, _, length, slot, name, desc) in resumed {
            code.add_local_entry(start, length, slot, &name, &desc);
        }
        left_by_lambda
    }

    /// kotlinc maps each reified type argument through its type mapper when it expands the call,
    /// so a nested class an argument names gets its `InnerClasses` row even though the only
    /// constant naming it is the copied body's specialized `ldc`.
    fn map_reified_argument_classes(
        &mut self,
        reified: &krusty::jvm::reified_arguments::ReifiedArguments,
    ) {
        let outer = self.cw.set_copying(false);
        for argument in reified.classes.values() {
            if let krusty::jvm::reified_arguments::ReifiedArgument::Class { internal, .. } =
                argument
            {
                self.cw.class_ref(internal);
            }
        }
        self.cw.set_copying(outer);
    }

    fn write_inlined_instruction(&mut self, insn: &Insn, labels: &[Label], code: &mut CodeBuilder) {
        let delta = word_delta(insn).expect("an inlined body's stack was already followed");
        match insn {
            Insn::Jump { op, target } => code.jump(*op, labels[target.index()], delta),
            Insn::TableSwitch {
                low,
                high,
                default,
                labels: targets,
            } => {
                let targets: Vec<Label> = targets.iter().map(|t| labels[t.index()]).collect();
                code.tableswitch(*low, *high, labels[default.index()], &targets);
            }
            Insn::LookupSwitch {
                default,
                keys,
                labels: targets,
            } => {
                let pairs: Vec<(i32, Label)> = keys
                    .iter()
                    .zip(targets)
                    .map(|(&key, t)| (key, labels[t.index()]))
                    .collect();
                code.lookupswitch(labels[default.index()], &pairs);
            }
            _ => {
                let bytes = self
                    .cw
                    .copying(|cw| encode_instruction(insn, cw))
                    .ok()
                    .flatten()
                    .expect("every non-branch instruction has a fixed encoding");
                code.instruction(&bytes, delta, is_terminal(insn));
            }
        }
    }

    fn emit_in_place_argument(
        &mut self,
        placement: &InlinePlacement<'_>,
        index: usize,
        temporary: u16,
        code: &mut CodeBuilder,
    ) {
        // kotlinc evaluated the argument before the body, with the earlier arguments' temporaries
        // already entered into its frame, and moved the code here afterwards.
        let mut inside_run = false;
        let saved = self.frame.mark();
        self.frame.reserve_through(temporary);
        self.mark_synthesized_operand_run(
            Some((placement.call_expression, placement.origins)),
            index,
            &mut inside_run,
            code,
        );
        let omits_line = self.inline_argument_omits_line(
            placement.call_expression,
            placement.leading_non_argument_operands,
            index,
            placement.inline_only,
            placement.args[index],
        );
        if omits_line {
            code.line_mapper().open_no_line_scope();
        }
        let outer_cast =
            std::mem::replace(&mut self.inline_only_operand_cast, placement.inline_only);
        self.emit_call_operand(
            placement.call_expression,
            placement.leading_non_argument_operands,
            placement.args,
            placement.physical,
            index,
            code,
        );
        self.inline_only_operand_cast = outer_cast;
        if omits_line {
            code.line_mapper().close_no_line_scope();
        }
        self.frame.rewind_to(saved);
    }
}

impl Emitter<'_> {
    /// Map a line of an inlined body into the caller's source map (kotlinc's `SourceMapCopier`):
    /// through the dependency's own map when it has one, then as a range of the caller's
    /// `SMAP`. `None` for a line nothing maps: an `@InlineOnly` body's, or one whose file the
    /// dependency does not name.
    pub(super) fn map_inlined_line(
        &mut self,
        body: &krusty::jvm::classreader::MethodCode,
        inline_only: bool,
        line: u16,
        call_line: u16,
        claimable: u16,
    ) -> Option<u16> {
        if inline_only {
            return None;
        }
        let source_file = body.source_file.as_deref()?;
        // The path a line is recorded under is the class the code was READ from — for a multifile
        // facade's function, the part class that holds its body, not the facade the call names.
        let path = body.defining_class.as_str();
        let (name, path, source) = match body.dependency_source_map.as_ref() {
            Some(map) => map.resolve(line)?,
            None => (source_file, path, line),
        };
        self.cw
            .source_map_for_inlining(claimable)
            .and_then(|map| map.map_line(name, path, source, call_line))
    }
}

/// The inlined body's lines, mapped into the caller's source map against the call's line. A line
/// the body revisits keeps the line it was first mapped to (`SourceMapCopier.visitedLines`), even
/// when a range mapped since would extend to cover it.
struct CallLines<'e, 'a, 'b, 'l> {
    emitter: &'e mut Emitter<'a>,
    body: &'b krusty::jvm::classreader::MethodCode,
    inline_only: bool,
    call_line: u16,
    claimable: u16,
    visited: HashMap<u16, u16>,
    /// Source map produced while compiling the call's literal lambdas into scratch methods.
    lambda_lines: &'l SourceMap,
    /// Each scratch output line is copied once, in the order the inline lambda visits it.
    lambda_line_copier: LineCopier,
    /// One `SourceMapCopier` per default lambda class, over that class's own lines.
    default_lambda_visited: HashMap<(String, u16), u16>,
}

impl inliner::SourceLines for CallLines<'_, '_, '_, '_> {
    fn map(&mut self, line: u16) -> Option<u16> {
        if let Some(&mapped) = self.visited.get(&line) {
            return Some(mapped);
        }
        let mapped = self.emitter.map_inlined_line(
            self.body,
            self.inline_only,
            line,
            self.call_line,
            self.claimable,
        )?;
        self.visited.insert(line, mapped);
        Some(mapped)
    }
    fn synthetic(&mut self) -> Option<u16> {
        self.emitter
            .cw
            .source_map_for_inlining(self.claimable)
            .and_then(|map| map.map_synthetic_line(1, None))
    }
    fn call_site(&self) -> Option<u16> {
        Some(self.call_line)
    }

    fn lambda(&mut self, line: u16) -> Option<u16> {
        let map = self.emitter.cw.source_map_for_inlining(self.claimable)?;
        let mapped = self.lambda_line_copier.map(map, self.lambda_lines, line)?;
        u16::try_from(mapped).ok()
    }

    fn default_lambda(&mut self, class: &str, invoke_desc: &str, line: u16) -> Option<u16> {
        let key = (class.to_string(), line);
        if let Some(&mapped) = self.default_lambda_visited.get(&key) {
            return Some(mapped);
        }
        let body = self.emitter.bodies.body(class, "invoke", invoke_desc)?;
        let mapped =
            self.emitter
                .map_inlined_line(&body, false, line, self.call_line, self.claimable)?;
        self.default_lambda_visited.insert(key, mapped);
        Some(mapped)
    }
}

/// Where an inlined body places its lambdas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LambdaPlacement {
    /// The body invokes some of them, so their code lands in the caller.
    Invokes,
    /// The body only passes them to the anonymous objects it constructs, whose copies inline them,
    /// or never reads them at all.
    Objects,
}

/// The compiled lambdas of a call, and the source map their lines are lines of.
/// The inline lambda the call's argument `index` binds: a default bridge call's masks and method
/// handle take no parameter, so the parameters skip them.
fn lambda_at_argument(parameters: &Parameters, supplies: &[Supply], index: usize) -> Option<usize> {
    let parameter = supplies[..index]
        .iter()
        .filter(|supply| **supply != Supply::MaskOperand)
        .count();
    match parameters.parameters.get(parameter)?.binding {
        Binding::Lambda(lambda) => Some(lambda),
        _ => None,
    }
}

struct InlinedLambdas<'a> {
    lambdas: &'a [inliner::Lambda],
    lines: SourceMap,
    /// The values the lambdas captured, aligned with the call's captured parameters. One bound to
    /// a temporary is evaluated into it where its lambda's argument stands.
    captures: &'a [LambdaCapture],
}

/// What writing the inlined node needs to know about the call's arguments.
/// One call to a classpath inline function, as the call dispatch found it.
#[derive(Clone, Copy)]
pub(super) struct ClasspathInlineCall<'a, 't> {
    pub call_expression: u32,
    pub target: &'a InlineStaticTarget<'t>,
    pub args: &'a [u32],
    pub leading_non_argument_operands: usize,
    pub body: &'a krusty::jvm::classreader::MethodCode,
    pub reified: &'a krusty::jvm::reified_arguments::ReifiedArguments,
    /// The masks of a default bridge call, which resolve the bridge's header before it is inlined.
    pub defaults: Option<&'a inliner::DefaultMasks>,
}

/// A call on its way through the port, with what the call site decided per parameter.
#[derive(Clone, Copy)]
struct InlinedCall<'a, 't> {
    call: ClasspathInlineCall<'a, 't>,
    physical: &'a [Ty],
    supplies: &'a [Supply],
}

struct InlinePlacement<'a> {
    call_expression: u32,
    args: &'a [u32],
    leading_non_argument_operands: usize,
    physical: &'a [Ty],
    inline_only: bool,
    /// An in-place argument's temporary → its operand index; removed once evaluated.
    in_place: HashMap<u16, usize>,
    origins: &'a [crate::default_call_operands::DefaultOperandOrigin],
}

fn words(stack: &[Category]) -> i32 {
    stack.iter().map(|category| category.words()).sum()
}

fn var_words(op: u8) -> u16 {
    if matches!(op, 0x16 | 0x18 | 0x37 | 0x39) {
        2
    } else {
        1
    }
}

/// The owner of the `Methodref` named `name` and `descriptor` in an inline body's constant pool.
fn methodref_owner<'a>(body: &'a MethodCode, name: &str, descriptor: &str) -> Option<&'a str> {
    fn utf8(cp: &[C], idx: u16) -> Option<&str> {
        match cp.get(idx as usize)? {
            C::Utf8(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn class_name(cp: &[C], idx: u16) -> Option<&str> {
        match cp.get(idx as usize)? {
            C::Class(name_idx) => utf8(cp, *name_idx),
            _ => None,
        }
    }
    fn name_and_desc(cp: &[C], idx: u16) -> Option<(&str, &str)> {
        match cp.get(idx as usize)? {
            C::NameAndType(name_idx, desc_idx) => {
                Some((utf8(cp, *name_idx)?, utf8(cp, *desc_idx)?))
            }
            _ => None,
        }
    }

    body.source_cp.iter().find_map(|entry| {
        let C::Methodref(class_idx, nt_idx) = entry else {
            return None;
        };
        let (n, d) = name_and_desc(&body.source_cp, *nt_idx)?;
        (n == name && d == descriptor).then(|| class_name(&body.source_cp, *class_idx))?
    })
}

/// The package of an internal class name (`a/b/C` is `a/b`; a class in the root package is ``).
fn internal_package(internal: &str) -> &str {
    internal.rsplit_once('/').map_or("", |(package, _)| package)
}

/// Whether the code after an inlined lambda's return tests the lambda's result (`takeIf`'s
/// `if (predicate(this))`), past the boxing a generic function type's result goes through. The
/// dead test stays behind the return, so no safe-call fold applies to the target after it, as it
/// does where the result is returned or dropped.
fn result_feeds_condition(following: &[Node]) -> bool {
    following
        .iter()
        .find_map(|node| match node {
            Node::Insn(_) if is_inline_marker(node, None) => None,
            Node::Insn(Insn::Type { op: 0xc0, .. }) => None,
            Node::Insn(Insn::Method {
                op: 0xb8 | 0xb6,
                owner,
                name,
                ..
            }) if owner.starts_with("java/lang/") && matches!(&**name, "valueOf" | "booleanValue") => {
                None
            }
            Node::Insn(insn) => Some(insn),
            _ => None,
        })
        .is_some_and(|insn| {
            matches!(insn, Insn::Jump { op, .. } if (0x99..=0xa6).contains(op) || matches!(*op, 0xc6 | 0xc7))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::jvm::classreader::{MethodCode, C};

    /// A static `()V` body over a pool that names `Intrinsics.reifiedOperationMarker(ILjava/lang/String;)V`
    /// at index 6 and the string `T` at index 8.
    fn body(code: Vec<u8>) -> MethodCode {
        MethodCode {
            max_stack: 2,
            max_locals: 0,
            code,
            source_cp: vec![
                C::Other,
                C::Utf8("kotlin/jvm/internal/Intrinsics".to_string()),
                C::Class(1),
                C::Utf8("reifiedOperationMarker".to_string()),
                C::Utf8("(ILjava/lang/String;)V".to_string()),
                C::NameAndType(3, 4),
                C::Methodref(2, 5),
                C::Utf8("T".to_string()),
                C::String(7),
            ]
            .into(),
            stackmap: None,
            handlers: Vec::new(),
            locals: Vec::new(),
            lines: Vec::new(),
            source_file: None,
            defining_class: "Test".to_string(),
            dependency_source_map: None,
            bootstrap_methods: Vec::new(),
            jumps_after_line: Vec::new(),
            dead_lines: Vec::new(),
        }
    }

    #[test]
    fn a_plain_body_may_take_the_byte_splice() {
        let plain = body(vec![0xb1]);
        assert_eq!(check_byte_splice_body("plain", "()V", &plain), Ok(()));
    }

    /// `iconst_1; ldc "T"; invokestatic reifiedOperationMarker; return`.
    #[test]
    fn a_reified_body_never_reaches_the_byte_splice() {
        let reified = body(vec![0x04, 0x12, 8, 0xb8, 0, 6, 0xb1]);
        assert_eq!(
            check_byte_splice_body("reified", "()V", &reified),
            Err(REIFIED_BODY_ON_BYTE_SPLICE)
        );
    }

    /// A `bipush` cut off before its operand: the reader's failure is the refusal, not a pass.
    #[test]
    fn an_unreadable_body_never_reaches_the_byte_splice() {
        let truncated = body(vec![0x10]);
        assert_eq!(
            check_byte_splice_body("truncated", "()V", &truncated),
            Err(UNREADABLE_INLINE_BODY)
        );
    }

    /// A facade names the call. The body, and the private bit, belong to the part class.
    struct FacadePart {
        part: &'static str,
        part_is_private: bool,
    }

    impl krusty::jvm::inline::MethodBodies for FacadePart {
        fn body(&self, owner: &str, _name: &str, _descriptor: &str) -> Option<MethodCode> {
            let mut code = body(vec![0xb1]);
            code.defining_class = if owner == "kotlin/collections/MapsKt" {
                self.part.to_string()
            } else {
                owner.to_string()
            };
            Some(code)
        }

        fn member_is_private(&self, owner: &str, _name: &str, _descriptor: &str) -> bool {
            owner == self.part && self.part_is_private
        }
    }

    #[test]
    fn a_private_part_method_behind_a_facade_is_inline_only() {
        let bodies = FacadePart {
            part: "kotlin/collections/MapsKt__MapsKt",
            part_is_private: true,
        };
        assert!(declaration_is_inline_only(
            &bodies,
            "kotlin/collections/MapsKt",
            "set",
            "(Ljava/util/Map;Ljava/lang/Object;Ljava/lang/Object;)V",
            krusty::libraries::InlineKind::MustInline,
        ));
    }

    #[test]
    fn a_public_reified_method_on_its_owner_is_not_inline_only() {
        let bodies = FacadePart {
            part: "kotlin/collections/MapsKt__MapsKt",
            part_is_private: true,
        };
        assert!(!declaration_is_inline_only(
            &bodies,
            "kotlin/sequences/SequencesKt",
            "filterIsInstance",
            "(Lkotlin/sequences/Sequence;)Lkotlin/sequences/Sequence;",
            krusty::libraries::InlineKind::MustInline,
        ));
    }

    #[test]
    fn a_public_part_method_behind_a_facade_is_not_inline_only() {
        let bodies = FacadePart {
            part: "kotlin/collections/MapsKt__MapsKt",
            part_is_private: false,
        };
        assert!(!declaration_is_inline_only(
            &bodies,
            "kotlin/collections/MapsKt",
            "emptyMap",
            "()Ljava/util/Map;",
            krusty::libraries::InlineKind::MustInline,
        ));
    }

    #[test]
    fn an_optional_inline_method_is_not_inline_only() {
        let bodies = FacadePart {
            part: "kotlin/collections/MapsKt__MapsKt",
            part_is_private: true,
        };
        assert!(!declaration_is_inline_only(
            &bodies,
            "kotlin/collections/MapsKt",
            "set",
            "(Ljava/util/Map;Ljava/lang/Object;Ljava/lang/Object;)V",
            krusty::libraries::InlineKind::CanInline,
        ));
    }
}
