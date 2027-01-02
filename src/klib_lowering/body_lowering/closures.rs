//! Lexical values a closure or local function reads become the capture parameters of its
//! lifted implementation.

use super::super::function_lowering::{
    closure_header, declare_function, CaptureParameter, FunctionHeader,
};
use super::*;
use crate::ir::type_reflection::type_parameters_named_by;
use crate::ir::{
    FunId, IrCapturedDeclaration, IrCapturingCallable, IrParameterIdentity, IrTypeParameter,
    IrValueCapture,
};
use crate::metadata::klib_ir::tree::{
    KlibIrBody, KlibIrExprId, KlibIrFunction, KlibIrFunctionId, KlibIrStatement,
};
use crate::metadata::klib_ir::{KlibIrSymbol, KlibIrSymbolKind};
use crate::types::TyKind;

/// The enclosing values a lifted closure or local function captures, as its capture parameters
/// take them.
#[derive(Default)]
pub(super) struct ClosureInputs {
    pub(super) captures: Vec<CaptureParameter>,
    /// The captured receivers, by the ordinal their capture identities name.
    receivers: Vec<crate::ir::IrCapturedReceiver>,
    /// The element type of the shared cell each capture holds, for a captured `var`.
    pub(super) cells: Vec<Option<Ty>>,
}

impl<'a> BodyLowering<'a> {
    pub(super) fn closure(
        &mut self,
        function: KlibIrFunctionId,
        ty: Ty,
        source_form: Option<&str>,
        bound_values: &[KlibIrExprId],
    ) -> Lowered<ExprId> {
        let TyKind::Fun(signature) = ty.kind() else {
            return unsupported("a closure of a non-function type");
        };
        // The serialized source-form marker owns this distinction. Neither the expression's
        // encoding nor the FunctionN.invoke override proves whether source used `fun` or braces.
        let capturer = match super::super::closure_forms::source_form(source_form) {
            Some(capturer) => capturer,
            None => return unsupported("a closure without a serialized source form"),
        };
        let function = self.arena.function(function);
        let statements = match &function.body {
            Some(KlibIrBody::Block(statements)) => statements,
            Some(KlibIrBody::Synthetic(_)) => return Err(KlibBodyDeclineReason::SyntheticBody),
            None => return Err(KlibBodyDeclineReason::NoBody),
        };
        let mut inputs = self.closure_inputs(function, capturer)?;
        // A bound reference's leading parameters take the values it binds, each evaluated once
        // where the reference is built and held by the closure like a captured value.
        let mut operands = Vec::with_capacity(bound_values.len() + inputs.captures.len());
        let mut bound_function = None;
        if !bound_values.is_empty() {
            if !inputs.captures.is_empty() {
                return unsupported("a bound adapted reference that captures enclosing values");
            }
            // A bound reference's adapter takes the bound values first: its extension receiver,
            // when it declares one, then its regular parameters.
            let leading = function
                .extension_receiver
                .iter()
                .chain(&function.regular_parameters)
                .collect::<Vec<_>>();
            if leading.len() < bound_values.len() {
                return Err(mismatch(
                    "a bound reference has more bound values than parameters",
                ));
            }
            for (ordinal, (parameter, value)) in leading.iter().zip(bound_values).enumerate() {
                let expected = self.semantic(parameter.ty)?;
                let actual = self.ty(self.arena.expr(*value), "bound reference value")?;
                let lowered = self.expression(*value)?;
                let lowered = self
                    .upcast(lowered, actual, expected)
                    .ok_or(KlibBodyDeclineReason::ImplicitConversion)?;
                operands.push(self.typed(lowered, expected));
                inputs.captures.push(CaptureParameter {
                    symbol: parameter.base.symbol.clone(),
                    ty: expected,
                    identity: IrParameterIdentity::captured_value(
                        None,
                        u32::try_from(ordinal).expect("a capture list fits u32"),
                        IrValueCapture {
                            declaration: IrCapturedDeclaration::Variable,
                            capturer,
                            crossinline_parameter: None,
                        },
                    ),
                    receiver: None,
                });
                inputs.cells.push(None);
            }
            let mut remaining = function.clone();
            let bound_regular = if remaining.extension_receiver.take().is_some() {
                bound_values.len() - 1
            } else {
                bound_values.len()
            };
            remaining.regular_parameters.drain(..bound_regular);
            bound_function = Some(remaining);
        }
        for (capture, cell) in inputs
            .captures
            .iter()
            .zip(&inputs.cells)
            .skip(operands.len())
        {
            let symbol = capture.symbol.clone();
            operands.push(self.capture_operand(&symbol, cell.is_some(), capture.ty)?);
        }
        // The closure's parameters and result may name a class private to the body's library,
        // as the body's own expressions do.
        let mut types = self.header.type_parameters().clone();
        super::super::private_signature_classes::bind_with(
            &mut types,
            self.arena,
            function,
            &|signature| self.linker.local_class(signature),
        )?;
        let header = closure_header(
            self.arena,
            bound_function.as_ref().unwrap_or(function),
            types,
            &inputs.captures,
        )?;
        // The closure is invoked with the function type's arguments, so each declared parameter
        // takes a supertype of the type's: Compose declares `$composer` as `Composer?` for the
        // function type's `Composer`.
        let declared = &header.params()[inputs.captures.len()..];
        if declared.len() != signature.params.len()
            || !declared
                .iter()
                .zip(signature.params.iter())
                .all(|(declared, invoked)| {
                    declared == invoked
                        || *declared == crate::types::Ty::nullable(*invoked)
                        || self.is_supertype_of(*declared, *invoked)
                })
            || header.result() != signature.ret
        {
            return Err(mismatch(
                "a closure's declaration disagrees with its function type",
            ));
        }
        let proven_parameters = widened_parameters(function, declared, &signature.params);
        // A suspend lambda's invocation takes its continuation after its parameters; common CPS
        // lowering adds that parameter to the implementation it records as a suspend function.
        let arity = signature
            .params
            .len()
            .checked_add(usize::from(signature.suspend))
            .and_then(|arity| u8::try_from(arity).ok())
            .ok_or_else(|| mismatch("a closure has too many invocation parameters"))?;
        let type_parameters = self.closure_type_parameters(ty)?;
        let captured_type_parameters = self.closure_captured_type_parameters(
            &header.params()[..inputs.captures.len()],
            &type_parameters,
        )?;
        let implementation = declare_function(self.ir, &header);
        self.ir
            .record_lambda_type_parameters(implementation, type_parameters);
        self.ir
            .record_lambda_closure_type_parameters(implementation, captured_type_parameters);
        if signature.suspend {
            self.ir.suspend_funs.push(implementation);
        }
        self.ir.lambda_own_params_from.insert(
            implementation,
            u32::try_from(inputs.captures.len()).expect("a capture list fits u32"),
        );
        self.ir
            .set_method_visibility(implementation, crate::types::Visibility::Private);
        self.publish_capture_facts(implementation, inputs, 0);
        // The body may return from this declaration when the closure is inlined into it, an
        // inline function included: its own inline calls are expanded in its body before any call
        // of it is. An object literal's member is such a declaration, returning its own result; a
        // body whose result is not its declared one stays unsupported.
        let mut enclosing_returns = self.enclosing_returns.clone();
        if let (Some(member), Some(result)) = (&self.member_return, self.member_result) {
            enclosing_returns.push((member.clone(), result));
        } else if !self.header.erases_result() && self.header.body_result() == self.header.result()
        {
            enclosing_returns.push((self.function.symbol.clone(), self.header.result()));
        }
        let body = self.lower_nested_body(
            LoweredFunction {
                symbol: &function.base.symbol,
                function: implementation,
            },
            &header,
            statements,
            enclosing_returns,
            proven_parameters,
        )?;
        self.ir.functions[implementation as usize].body = Some(body);
        let lambda = self.ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity,
            captures: operands,
            sam: None,
            inline_body: None,
        });
        // The scope that declares the closure is the body that writes it, as for a source lambda:
        // a reified operation in it belongs to the template of the declaration that owns that body.
        let enclosure = if self.nested_closure {
            crate::ir::IrEnclosure::Lambda(self.function.function)
        } else {
            crate::ir::IrEnclosure::Function(self.function.function)
        };
        self.ir
            .callable_reference_enclosures
            .insert(lambda, enclosure);
        Ok(lambda)
    }

    /// The enclosing values the lifted closure or local function `function` captures, in the
    /// order its capture parameters take them: what its body and nested closures read from this
    /// frame, and what each local function or class they call or construct captures in turn.
    pub(super) fn closure_inputs(
        &mut self,
        function: &'a KlibIrFunction,
        capturer: IrCapturingCallable,
    ) -> Lowered<ClosureInputs> {
        let mut inputs = ClosureInputs::default();
        let mut seen = HashSet::default();
        let return_value = self
            .constructed_return
            .as_ref()
            .map(|returned| (&returned.target, &returned.instance));
        let references = self
            .arena
            .lexical_references_with_return_value(function, return_value);
        for symbol in self.lexical_inputs(references) {
            if !seen.insert(symbol.clone()) {
                continue;
            }
            let ordinal = u32::try_from(inputs.captures.len()).expect("a capture list fits u32");
            let cell = self.cell_element(&symbol);
            let mut capture = if let Some(local) = self.locals.get(&symbol) {
                if local.mutable && !local.shared {
                    return unsupported("a mutable closure capture");
                }
                CaptureParameter {
                    symbol: symbol.clone(),
                    ty: local.ty,
                    identity: IrParameterIdentity::captured_value(
                        self.locals.name(&symbol),
                        ordinal,
                        IrValueCapture {
                            declaration: IrCapturedDeclaration::Variable,
                            capturer,
                            crossinline_parameter: None,
                        },
                    ),
                    receiver: None,
                }
            } else if let Some(parameter) = self.header.capture_parameter(
                &symbol,
                ordinal,
                capturer,
                &self
                    .ir
                    .facts(self.function.function)
                    .params
                    .as_ref()
                    .expect("a body publishes its parameters")
                    .captured_receivers,
                self.ir
                    .lambda_own_params_from
                    .contains_key(&self.function.function),
            )? {
                parameter
            } else if let Some((ty, receiver)) = self.outer_instance_capture(&symbol)? {
                // An inner class's member reads its outer class's `this` from a field; a closure
                // in it captures that instance as the enclosing class's receiver.
                CaptureParameter {
                    symbol: symbol.clone(),
                    ty,
                    identity: IrParameterIdentity::captured_receiver(0),
                    receiver: Some(receiver),
                }
            } else if let Some(field) = self.captures.get(&symbol).copied() {
                let class = &self.ir.classes[field.class as usize];
                let ty = class.fields[field.index as usize].ty;
                // The object's capture fields and constructor capture prefix share an index.
                let capture = class
                    .ctor_args
                    .get(field.index as usize)
                    .filter(|argument| argument.field_index == Some(field.index))
                    .and_then(|argument| argument.capture.as_ref())
                    .ok_or_else(|| mismatch("an object's capture field has no declaration"))?;
                let declaration = match symbol.kind {
                    KlibIrSymbolKind::ValueParameter | KlibIrSymbolKind::ReceiverParameter => {
                        IrCapturedDeclaration::Parameter
                    }
                    _ => IrCapturedDeclaration::Variable,
                };
                let identity = IrParameterIdentity::captured_value(
                    Some(capture.source_name.to_string()),
                    ordinal,
                    IrValueCapture {
                        declaration,
                        capturer,
                        crossinline_parameter: capture.crossinline_parameter,
                    },
                );
                CaptureParameter {
                    symbol: symbol.clone(),
                    ty,
                    identity,
                    receiver: capture.receiver.clone(),
                }
            } else if let Some((_, initializer)) = self.compiler_alias(&symbol) {
                CaptureParameter {
                    symbol: symbol.clone(),
                    ty: self.ty(self.arena.expr(initializer), "capture")?,
                    identity: IrParameterIdentity::captured_value(
                        None,
                        ordinal,
                        IrValueCapture {
                            declaration: IrCapturedDeclaration::Variable,
                            capturer,
                            crossinline_parameter: None,
                        },
                    ),
                    receiver: None,
                }
            } else {
                // The symbol belongs to this closure or one of its nested declarations. Its own
                // frame authenticates the read; it is not an input from the enclosing frame.
                continue;
            };
            if let Some(receiver) = capture.receiver.take() {
                capture.identity = IrParameterIdentity::captured_receiver(
                    u32::try_from(inputs.receivers.len()).expect("a receiver list fits u32"),
                );
                inputs.receivers.push(receiver);
            }
            inputs.captures.push(capture);
            inputs.cells.push(cell);
        }
        Ok(inputs)
    }

    /// The symbols a body's lexical references make inputs of it: the values each local
    /// function or class among the `callees` captures, then the values it reads.
    pub(super) fn lexical_inputs(
        &self,
        (values, callees): (Vec<&KlibIrSymbol>, Vec<&KlibIrSymbol>),
    ) -> Vec<KlibIrSymbol> {
        let mut inputs = Vec::new();
        for callee in callees {
            if let Some(local) = self.local_classes.get(&callee.signature) {
                inputs.extend(local.captured_symbols().cloned());
            }
            if let Some(local) = self.local_functions.get(&callee.signature) {
                inputs.extend(local.captured_symbols().cloned());
            }
        }
        inputs.extend(values.into_iter().cloned());
        inputs
    }

    /// The value one capture of a lifted closure or local function passes from this frame:
    /// the shared `cell` of a captured `var`, which the callee reads and writes through, or the
    /// captured value at its type `ty`.
    pub(super) fn capture_operand(
        &mut self,
        symbol: &KlibIrSymbol,
        cell: bool,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let read = if cell {
            self.cell_holder(symbol)
                .ok_or_else(|| mismatch("a captured `var` has no shared cell in its frame"))?
                .0
        } else {
            let read = self.read(symbol)?;
            // A prepared enclosing body may read an erased carrier. The callee stores the
            // declaration's value, using the ordinary conversion back to that declared type.
            match self.header.value(symbol) {
                Some(value) if value.erased.is_some() => self.coercion(read, ty),
                _ => read,
            }
        };
        Ok(self.typed(read, ty))
    }

    /// Publishes the capture facts of the lifted `implementation`, whose captures `inputs` take
    /// the parameters from `start`: the cells of captured `var`s and the captured receivers.
    pub(super) fn publish_capture_facts(
        &mut self,
        implementation: FunId,
        inputs: ClosureInputs,
        start: usize,
    ) {
        for (ordinal, cell) in inputs.cells.iter().enumerate() {
            if let Some(element) = cell {
                let position = u32::try_from(start + ordinal).expect("a parameter fits u32");
                self.ir
                    .shared_capture_parameters
                    .insert((implementation, position), *element);
            }
        }
        self.ir
            .facts_mut(implementation)
            .params
            .as_mut()
            .expect("a lifted function publishes its parameters")
            .captured_receivers = inputs.receivers;
    }

    /// Lowers the `statements` of a closure or local function nested in this body into
    /// `function`. The nested body calls the members of the local classes and the local
    /// functions this body declares, and constructs those classes, as this body does.
    pub(super) fn lower_nested_body(
        &mut self,
        function: LoweredFunction<'_>,
        header: &FunctionHeader,
        statements: &[KlibIrStatement],
        enclosing_returns: Vec<(KlibIrSymbol, Ty)>,
        proven_parameters: Vec<KlibIrSymbol>,
    ) -> Lowered<ExprId> {
        let inherited = self.inherited_null_proofs();
        let mut lowering = BodyLowering::new(
            self.arena,
            function,
            header,
            self.builtins,
            self.ir,
            self.linker,
        )?;
        lowering.instance_storage = self
            .instance_storage
            .as_ref()
            .and_then(super::instance_storage::InstanceStorageFrame::nested);
        lowering.constructed_return = self
            .constructed_return
            .as_ref()
            .filter(|constructed| {
                enclosing_returns
                    .iter()
                    .any(|(target, _)| target == &constructed.target)
            })
            .cloned();
        lowering.enclosing_returns = enclosing_returns;
        // A closure inside a returnable block may return to it: expanded where it is called, its
        // body sits inside the block's frame, and the exit it records leaves that frame.
        lowering.returnable_frames = self.returnable_frames.clone();
        lowering.inherited_frames = lowering.returnable_frames.len();
        lowering.proven_parameters = proven_parameters;
        lowering.null_proven = inherited;
        lowering.object_members = self.object_members.clone();
        lowering.local_classes = self.local_classes.clone();
        lowering.local_functions = self.local_functions.clone();
        lowering.nested_closure = true;
        lowering.body(statements)
    }

    /// The declaration-owned formals the closure's function type `ty` names, closed over their
    /// bounds in first-use order, as checked FIR records a source lambda's. The enclosing
    /// declarations bound each of them with its declared bounds and variance.
    pub(super) fn closure_type_parameters(&mut self, ty: Ty) -> Lowered<Vec<IrTypeParameter>> {
        let mut names = Vec::new();
        type_parameters_named_by(ty, &mut names);
        self.close_over_bounds(&mut names, true)
    }

    /// The declarations of the formals the closure's captured values name that its function type
    /// does not, as checked FIR records a source lambda's closure parameters: the callable around
    /// the lambda declares them, and the frame the lambda runs in publishes them. A formal no
    /// enclosing declaration of this body declares is left out.
    fn closure_captured_type_parameters(
        &mut self,
        captured: &[Ty],
        declared: &[IrTypeParameter],
    ) -> Lowered<Vec<IrTypeParameter>> {
        let mut names = Vec::new();
        for &ty in captured {
            type_parameters_named_by(ty, &mut names);
        }
        names.retain(|name| {
            !declared
                .iter()
                .any(|parameter| parameter.semantic_name == *name)
        });
        self.close_over_bounds(&mut names, false)
    }

    /// The declarations of `names`, followed by those their bounds name. `strict` declines a name
    /// no enclosing declaration declares; otherwise such a name is skipped.
    fn close_over_bounds(
        &mut self,
        names: &mut Vec<&'static str>,
        strict: bool,
    ) -> Lowered<Vec<IrTypeParameter>> {
        let header = self.header;
        let types = header.type_parameters();
        let mut parameters = Vec::with_capacity(names.len());
        let mut next = 0;
        while let Some(&name) = names.get(next) {
            next += 1;
            let Some(declared) = types.declared_bounds(name) else {
                if strict {
                    return Err(mismatch(
                        "a closure's function type names a formal no enclosing declaration declares",
                    ));
                }
                continue;
            };
            let mut bounds = Vec::with_capacity(declared.len());
            for &bound in declared {
                type_parameters_named_by(bound, names);
                // A bound naming another type parameter names no classifier.
                let interface = match bound.non_null().kotlin_class_internal() {
                    Some(classifier) => self.linker.is_interface(classifier)?,
                    None => false,
                };
                bounds.push((bound, interface));
            }
            let erased_upper_bound = crate::ir::erased_upper_bound(&bounds);
            parameters.push(IrTypeParameter {
                name: crate::types::type_parameter_source_name(name).to_owned(),
                semantic_name: name.to_owned(),
                bounds,
                variance: types.declared_variance(name),
                // A serialized body with a reified formal is declined where it is bound.
                reified: false,
                captured_from_enclosing: false,
                erased_upper_bound,
            });
        }
        Ok(parameters)
    }
}

/// The parameters of the closure `function` that its function type states non-null although the
/// closure declares them nullable: the function value is invoked only with the type's arguments.
/// A type argument that admits `null` proves nothing.
fn widened_parameters(
    function: &KlibIrFunction,
    declared: &[Ty],
    expected: &[Ty],
) -> Vec<KlibIrSymbol> {
    if function.regular_parameters.len() != declared.len() || declared.len() != expected.len() {
        return Vec::new();
    }
    function
        .regular_parameters
        .iter()
        .zip(declared.iter().zip(expected))
        .filter(|(_, (&declared, &expected))| widens_to_non_null(declared, expected))
        .map(|(parameter, _)| parameter.base.symbol.clone())
        .collect()
}

/// Whether a closure parameter declared `declared` is invoked non-null: the function type states
/// its argument `expected`, which must not admit `null` itself.
fn widens_to_non_null(declared: crate::types::Ty, expected: crate::types::Ty) -> bool {
    declared != expected && declared.is_nullable() && !expected.is_nullable()
}

#[cfg(test)]
mod tests {
    use super::widens_to_non_null;
    use crate::types::Ty;

    #[test]
    fn a_nullable_declaration_over_a_non_null_argument_is_proven() {
        assert!(widens_to_non_null(Ty::nullable(Ty::String), Ty::String));
        assert!(widens_to_non_null(Ty::nullable(Ty::Int), Ty::Int));
    }

    #[test]
    fn an_argument_that_admits_null_proves_nothing() {
        assert!(!widens_to_non_null(
            Ty::nullable(Ty::Int),
            Ty::nullable(Ty::Int)
        ));
        assert!(!widens_to_non_null(
            Ty::nullable(Ty::String),
            Ty::nullable(Ty::Int)
        ));
        assert!(!widens_to_non_null(
            Ty::nullable(Ty::String),
            Ty::nullable(Ty::String)
        ));
    }

    #[test]
    fn a_non_null_declaration_is_not_a_widening() {
        assert!(!widens_to_non_null(Ty::String, Ty::String));
    }
}
