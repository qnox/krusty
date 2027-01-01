//! A call that omits arguments of a classpath inline function names the function's `$default`
//! bridge, passing a placeholder for each omitted parameter and then constant mask words and a null
//! method handle. kotlinc's `IrInlineCodegen` inlines that bridge without passing any of them: the
//! masks resolve the bridge's header ([`inliner::expand_default_masks`]), the method handle is not a
//! parameter, and an omitted parameter gets its temporary without a value (the bridge's default
//! code stores it, `ValueKind.DEFAULT_PARAMETER`). `@InlineOnly` is the declaration's, which the
//! bridge itself does not record.

use super::*;
use krusty::jvm::inliner::DefaultMasks;

/// A classpath inline callee's node as the class file declares it and as the inliner takes it.
pub(super) struct CalleeNodes {
    pub declared: MethodNode,
    pub callee: MethodNode,
    pub default_lambdas: Vec<inliner::ExtractedDefaultLambda>,
}

impl Emitter<'_> {
    /// The masks a realized default call passes, and where its bridge declares them; `None` for a
    /// call that is not a default bridge call. A recorded plan that no longer matches the operands,
    /// or a mask that is not an integer constant, is a broken realization. An omitted inline lambda
    /// parameter is one whose default the inlined body takes as a lambda.
    pub(super) fn default_bridge_masks(
        &self,
        call_expression: u32,
        args: &[u32],
        leading_non_argument_operands: usize,
        physical: &[Ty],
    ) -> Result<Option<DefaultMasks>, &'static str> {
        if let Some(fact) = self.ir.inline_default_masks.get(&call_expression) {
            return self
                .in_body_default_masks(
                    call_expression,
                    fact,
                    args,
                    leading_non_argument_operands,
                    physical,
                )
                .map(Some);
        }
        let Some(plan) = self.default_call_operands.matching(call_expression, args) else {
            if self.default_call_operands.contains(call_expression) {
                return Err("a default call's operand plan does not match its inlined operands");
            }
            return Ok(None);
        };
        let Some(suffix) = plan.iter().position(|operand| operand.is_abi_suffix()) else {
            return Ok(None);
        };
        let (marker, masks) = args[suffix..]
            .split_last()
            .ok_or("a default call passes no method handle")?;
        if !matches!(self.ir.expr(*marker), IrExpr::Const(IrConst::Null)) {
            return Err("a default call's method handle is not null");
        }
        let masks = masks
            .iter()
            .map(|&mask| match self.ir.expr(mask) {
                IrExpr::Const(IrConst::Int(bits)) => Ok(*bits),
                _ => Err("a default call's mask is not an integer constant"),
            })
            .collect::<Result<Vec<_>, _>>()?;
        if masks.is_empty() {
            return Err("a default call passes no mask");
        }
        let mut start = 0u16;
        let mut parameters = Vec::new();
        let mut omitted = Vec::new();
        let mut inline_lambdas = Vec::new();
        for (index, (operand, &ty)) in plan[..suffix].iter().zip(&physical[..suffix]).enumerate() {
            if let Some(parameter) = operand.source_parameter {
                parameters.push((parameter as usize, start));
                if operand.origin == crate::default_call_operands::DefaultOperandOrigin::Synthesized
                {
                    omitted.push(parameter as usize);
                    let inline_parameter = index
                        .checked_sub(leading_non_argument_operands)
                        .and_then(|operand| {
                            crate::inline_parameters::is_inline_parameter(
                                self.ir,
                                call_expression,
                                operand,
                            )
                        });
                    if inline_parameter == Some(true) {
                        inline_lambdas.push(start);
                    }
                }
            }
            start = start
                .checked_add(slot_words(ty))
                .ok_or("a default call's parameter slots overflow the JVM local range")?;
        }
        let mut expected = masks
            .iter()
            .enumerate()
            .flat_map(|(word, &bits)| {
                (0..32).filter_map(move |bit| {
                    (bits & (1i32 << bit) != 0).then_some(word * 32 + bit as usize)
                })
            })
            .collect::<Vec<_>>();
        expected.sort_unstable();
        omitted.sort_unstable();
        if omitted != expected {
            return Err("a default call's omitted parameters do not match its mask bits");
        }
        Ok(Some(DefaultMasks {
            start,
            masks,
            parameters,
            inline_lambdas,
            handler: true,
        }))
    }

    /// The masks of a call whose inline callee takes its omission mask as an ordinary final
    /// parameter, which its own body tests: the same constants resolve those tests as a bridge's,
    /// but no method handle follows the mask.
    fn in_body_default_masks(
        &self,
        call_expression: u32,
        fact: &krusty::ir::IrInlineDefaultMask,
        args: &[u32],
        leading_non_argument_operands: usize,
        physical: &[Ty],
    ) -> Result<DefaultMasks, &'static str> {
        let mask = *args
            .get(fact.mask as usize)
            .ok_or("a default mask operand is missing from its call")?;
        let IrExpr::Const(IrConst::Int(bits)) = self.ir.expr(mask) else {
            return Err("a default call's mask is not an integer constant");
        };
        let bits = *bits;
        let mut slots = Vec::with_capacity(physical.len());
        let mut slot = 0u16;
        for &ty in physical {
            slots.push(slot);
            slot = slot
                .checked_add(slot_words(ty))
                .ok_or("a default call's parameter slots overflow the JVM local range")?;
        }
        let slot_of = |operand: u32| {
            slots
                .get(operand as usize)
                .copied()
                .ok_or("a default call's parameter mapping names a missing operand")
        };
        let mut parameters = Vec::with_capacity(fact.parameters.len());
        let mut inline_lambdas = Vec::new();
        for (ordinal, &operand) in fact.parameters.iter().enumerate() {
            let slot = slot_of(operand)?;
            parameters.push((ordinal, slot));
            let omitted = ordinal < 32 && bits & (1i32 << ordinal) != 0;
            let inline_parameter = (operand as usize)
                .checked_sub(leading_non_argument_operands)
                .and_then(|operand| {
                    crate::inline_parameters::is_inline_parameter(self.ir, call_expression, operand)
                });
            if omitted && inline_parameter == Some(true) {
                inline_lambdas.push(slot);
            }
        }
        Ok(DefaultMasks {
            start: slot_of(fact.mask)?,
            masks: vec![bits],
            parameters,
            inline_lambdas,
            handler: false,
        })
    }

    /// The callee's body as the inliner takes it, beside the body as the class file declares it,
    /// on which kotlinc decides whether the arguments are evaluated in place, and the omitted
    /// parameters whose default lambdas the body takes inlined.
    pub(super) fn inline_callee_nodes(
        &self,
        call: &ClasspathInlineCall<'_, '_>,
    ) -> Result<CalleeNodes, &'static str> {
        let declared = MethodNode::read(
            ACC_STATIC,
            call.target.name,
            call.target.splice_desc,
            call.body,
        )
        .map_err(|_| UNREADABLE_INLINE_BODY)?;
        let mut callee = declared.clone();
        let default_lambdas = match call.defaults {
            Some(masks) => inliner::expand_default_masks(&mut callee, masks).map_err(|error| {
                krusty::trace_compiler!("splice", "default mask header not expanded: {error:?}");
                "a default bridge's mask header is not the shape kotlinc writes"
            })?,
            None => Vec::new(),
        };
        Ok(CalleeNodes {
            declared,
            callee,
            default_lambdas,
        })
    }

    /// Each extracted default lambda read from its class, by the call operand of its parameter.
    /// Their captured values are not yet among the call's captured parameters
    /// ([`append_default_lambda_captures`]).
    pub(super) fn load_default_lambdas(
        &self,
        call: &ClasspathInlineCall<'_, '_>,
        extracted: &[inliner::ExtractedDefaultLambda],
        physical: &[Ty],
    ) -> Result<Vec<(usize, inliner::Lambda)>, inliner::InlineError> {
        if extracted.is_empty() {
            return Ok(Vec::new());
        }
        let function = match self
            .default_call_operands
            .defaulted_declaration(call.call_expression)
        {
            Ok(Some(declaration)) => declaration.name.as_str(),
            // A body that tests its own mask is the declaration it fills.
            Ok(None)
                if self
                    .ir
                    .inline_default_masks
                    .contains_key(&call.call_expression) =>
            {
                call.target.name
            }
            Ok(None) => {
                return Err(inliner::InlineError::DefaultLambda(
                    "a default lambda of a call that is not a default call",
                ));
            }
            Err(reason) => return Err(inliner::InlineError::DefaultLambda(reason)),
        };
        extracted
            .iter()
            .map(|lambda| {
                let mut slot = 0u16;
                let operand = physical
                    .iter()
                    .position(|&ty| {
                        let found = slot == lambda.slot;
                        slot += slot_words(ty);
                        found
                    })
                    .ok_or(inliner::InlineError::DefaultLambda(
                        "a default lambda's parameter is no operand of the call",
                    ))?;
                let bytes = self.bodies.class_file(&lambda.class).ok_or(
                    inliner::InlineError::DefaultLambda(
                        "a default lambda whose class file is not on the classpath",
                    ),
                )?;
                let class = krusty::jvm::class_node::ClassNode::read(&bytes).map_err(|_| {
                    inliner::InlineError::DefaultLambda("a default lambda class that does not read")
                })?;
                let loaded = inliner::load_default_lambda(&class, lambda, function, call.reified)?;
                Ok((operand, loaded))
            })
            .collect()
    }

    /// kotlinc's `isInlineOnly` for a call: the declaration's `@InlineOnly`, which a default bridge
    /// call reads from the declaration it fills, never from the bridge.
    pub(in crate::ir_emit) fn call_is_inline_only(
        &self,
        call_expression: u32,
        owner: &str,
        name: &str,
        descriptor: &str,
        inline: krusty::libraries::InlineKind,
    ) -> Result<bool, &'static str> {
        Ok(
            match self
                .default_call_operands
                .defaulted_declaration(call_expression)?
            {
                Some(declaration) => declaration_is_inline_only(
                    self.bodies,
                    &declaration.owner.render(),
                    &declaration.name,
                    &declaration.descriptor,
                    inline,
                ),
                None => declaration_is_inline_only(self.bodies, owner, name, descriptor, inline),
            },
        )
    }

    /// How a default bridge call supplies the parameter at `index`: a mask word or the method
    /// handle is no parameter of the inlined body, and an omitted parameter only reserves its
    /// temporary. `None` for an argument the call passes.
    pub(super) fn default_bridge_supply(
        &self,
        call_expression: u32,
        args: &[u32],
        index: usize,
    ) -> Option<Supply> {
        if let Some(fact) = self.ir.inline_default_masks.get(&call_expression) {
            let IrExpr::Const(IrConst::Int(bits)) = self.ir.expr(*args.get(fact.mask as usize)?)
            else {
                return None;
            };
            return if index == fact.mask as usize {
                Some(Supply::MaskOperand)
            } else if fact
                .parameters
                .iter()
                .enumerate()
                .any(|(ordinal, &operand)| {
                    operand as usize == index && ordinal < 32 && bits & (1i32 << ordinal) != 0
                })
            {
                Some(Supply::Omitted)
            } else {
                None
            };
        }
        let plan = self.default_call_operands.matching(call_expression, args)?;
        let operand = plan.get(index)?;
        if operand.is_abi_suffix() {
            Some(Supply::MaskOperand)
        } else if operand.source_parameter.is_some()
            && operand.origin == crate::default_call_operands::DefaultOperandOrigin::Synthesized
        {
            Some(Supply::Omitted)
        } else {
            None
        }
    }
}

/// Append a loaded default lambda's captured values to the call's captured parameters. The
/// inlined body stores them where its default arm constructed the lambda, so they are temporaries
/// no argument evaluates, and they follow every parameter as kotlinc's captured parameters of a
/// default lambda do.
pub(super) fn append_default_lambda_captures(
    lambda: &mut inliner::Lambda,
    captured: &mut Vec<Parameter>,
) -> Result<(), inliner::InlineError> {
    let types = lambda
        .captured_types()
        .ok_or(inliner::InlineError::DefaultLambda(
            "a default lambda's descriptor cannot be parsed",
        ))?;
    let start = captured.len();
    captured.extend(types.iter().map(|ty| Parameter {
        category: Category::of_descriptor(ty),
        binding: Binding::Temporary,
    }));
    lambda.captured = start..captured.len();
    Ok(())
}
