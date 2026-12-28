//! Loops that run in an unlocked window (`-Xnative-parallel`): a loop that does arithmetic on local
//! scalars and nothing else touches no shared runtime state, so the thread gives up the mutator
//! lock for the whole loop and other threads run Kotlin meanwhile. A window opens before the
//! outermost such loop, its back edges poll the collector's stop flag instead of the lock's
//! request word, and it closes where the loop is left.
//!
//! What qualifies is decided by what the loop can reach. It may declare, read and assign local
//! scalars, compute with the built-in operators that cannot throw, branch, and nest loops of the
//! same kind with their own `break` and `continue`. A call, an allocation, a reference, a heap
//! access, a `return` or an operator that can throw ends the analysis, and the loop keeps the lock.

use cranelift_codegen::isa::CallConv;
use target_lexicon::Architecture;

use krusty::backend::BackendCompilerIntrinsic;

use super::*;

/// What the analysis of one loop has met so far.
struct WindowFacts {
    /// The labels of the loops inside it, the only ones a labeled `break` or `continue` may name.
    labels: Vec<String>,
    /// The scalar variables it declares.
    scalar_slots: Vec<u32>,
}

impl BodyLowering<'_, '_, '_> {
    /// Open a window before the loop `cond`/`body`/`update` form when it qualifies and no window is
    /// open. Answers the thread record this loop opened, so that the loop closes it.
    pub(super) fn open_window_for_loop(
        &mut self,
        cond: u32,
        body: u32,
        update: Option<u32>,
        label: Option<&String>,
    ) -> Result<Option<Value>, Unsupported> {
        if self.window.is_some()
            || !self.file.parallel
            || !self.file.window_target()
            || matches!(
                self.file.ir.expr(cond),
                IrExpr::Const(IrConst::Boolean(true))
            )
        {
            return Ok(None);
        }
        let mut labels = WindowFacts {
            labels: label.into_iter().cloned().collect(),
            scalar_slots: Vec::new(),
        };
        let qualifies = self.runs_in_window(cond, &mut labels)
            && self.runs_in_window(body, &mut labels)
            && update.is_none_or(|update| self.runs_in_window(update, &mut labels));
        if !qualifies {
            return Ok(None);
        }
        let Some(thread) = self.runtime_call_unchecked("kt_window_open", &[], Ty::Long, &[])?
        else {
            return Err("a window opened without a thread record".into());
        };
        self.window = Some(thread);
        Ok(Some(thread))
    }

    /// Close the window `opened` names, at the loop's exit.
    pub(super) fn close_window_of_loop(
        &mut self,
        opened: Option<Value>,
    ) -> Result<(), Unsupported> {
        if let Some(opened) = opened {
            self.window = None;
            if !self.terminated {
                let thread = self.window_thread(opened)?;
                self.runtime_call_unchecked("kt_window_close", &[Ty::Long], Ty::Unit, &[thread])?;
            }
        }
        Ok(())
    }

    /// The poll on a loop's back edge: the lock's request word, or the collector's stop flag when
    /// the loop runs in a window.
    pub(super) fn loop_poll(&mut self) -> Result<(), Unsupported> {
        let Some(opened) = self.window else {
            return self.safepoint_poll();
        };
        let flag = self.file.import_data("kt_world_stopping")?;
        let address = self.data_address(flag);
        let stopping = self.builder.ins().load(types::I32, trusted(), address, 0);
        let park = self.builder.create_block();
        let continuation = self.builder.create_block();
        self.builder.set_cold_block(park);
        self.builder
            .ins()
            .brif(stopping, park, &[], continuation, &[]);
        self.builder.switch_to_block(park);
        self.builder.seal_block(park);
        let thread = self.window_thread(opened)?;
        match self.file.module.isa().triple().architecture {
            Architecture::Riscv64(_) => {
                self.runtime_call_unchecked("kt_window_poll", &[Ty::Long], Ty::Unit, &[thread])?;
            }
            _ => {
                let mut signature = self.file.signature_of(&[Ty::Long], Ty::Unit)?;
                signature.call_conv = CallConv::PreserveAll;
                let id = self
                    .file
                    .import_signature("kt_window_poll_preserved", signature)?;
                let function = self.func_ref(id);
                self.builder.ins().call(function, &[thread]);
            }
        }
        self.builder.ins().jump(continuation, &[]);
        self.builder.switch_to_block(continuation);
        self.builder.seal_block(continuation);
        Ok(())
    }

    /// Whether `id` only computes with local scalars: every path through it stays out of the
    /// runtime, so it can run without the lock. `labels` collects the labels of the loops met on
    /// the way, which are the only ones a labeled `break` or `continue` may name.
    fn runs_in_window(&self, id: u32, labels: &mut WindowFacts) -> bool {
        let scalar = |ty: Option<Ty>| {
            ty.is_some_and(|ty| {
                matches!(
                    ty,
                    Ty::Boolean
                        | Ty::Byte
                        | Ty::Short
                        | Ty::Char
                        | Ty::Int
                        | Ty::Long
                        | Ty::Float
                        | Ty::Double
                )
            })
        };
        let stored_as_scalar = |slot: u32, facts: &WindowFacts| {
            facts.scalar_slots.contains(&slot)
                || scalar(self.declared_value_types.get(&slot).copied())
        };
        match self.file.ir.expr(id) {
            IrExpr::Const(constant) => !matches!(constant, IrConst::String(_)),
            // The slot's own storage must be scalar too: a read or write across a `Any` slot
            // unboxes or boxes, and boxing allocates.
            IrExpr::GetValue(slot) => {
                scalar(self.checked_type(id)) && stored_as_scalar(*slot, labels)
            }
            IrExpr::SetValue { var, value } => {
                stored_as_scalar(*var, labels)
                    && scalar(self.checked_type(*value))
                    && self.runs_in_window(*value, labels)
            }
            IrExpr::Variable {
                index, ty, init, ..
            } => {
                labels.scalar_slots.push(*index);
                scalar(Some(*ty))
                    && init.is_none_or(|init| {
                        scalar(self.checked_type(init)) && self.runs_in_window(init, labels)
                    })
            }
            IrExpr::PrimitiveBinOp {
                lhs,
                rhs,
                zero_divisor: None,
                ..
            } => self.runs_in_window(*lhs, labels) && self.runs_in_window(*rhs, labels),
            IrExpr::PrimitiveNeg { operand, .. } => self.runs_in_window(*operand, labels),
            IrExpr::Equality { lhs, rhs, .. } => {
                scalar(self.checked_type(*lhs))
                    && scalar(self.checked_type(*rhs))
                    && self.runs_in_window(*lhs, labels)
                    && self.runs_in_window(*rhs, labels)
            }
            IrExpr::Block { stmts, value } => {
                stmts.iter().all(|stmt| self.runs_in_window(*stmt, labels))
                    && value.is_none_or(|value| self.runs_in_window(value, labels))
            }
            IrExpr::When { branches, .. } => branches.iter().all(|(condition, body)| {
                condition.is_none_or(|condition| self.runs_in_window(condition, labels))
                    && self.runs_in_window(*body, labels)
            }),
            IrExpr::While {
                cond,
                body,
                update,
                label,
                inline_return_frame: false,
                ..
            } => {
                labels.labels.extend(label.iter().cloned());
                self.runs_in_window(*cond, labels)
                    && self.runs_in_window(*body, labels)
                    && update.is_none_or(|update| self.runs_in_window(update, labels))
            }
            IrExpr::Break {
                label,
                inline_return: false,
            } => label
                .as_ref()
                .is_none_or(|label| labels.labels.contains(label)),
            IrExpr::Continue { label } => label
                .as_ref()
                .is_none_or(|label| labels.labels.contains(label)),
            // A relational operator on scalars (`i < n`) is published as the builtin `compareTo`
            // intrinsic; the target emits it as a comparison.
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(receiver),
                args,
            } if matches!(
                **callee,
                Callee::Intrinsic {
                    operation: IrIntrinsic::PrimitiveCompare {
                        relational_operator: true,
                        ..
                    },
                    ..
                }
            ) =>
            {
                scalar(self.checked_type(*receiver))
                    && self.runs_in_window(*receiver, labels)
                    && args.iter().all(|arg| {
                        scalar(self.checked_type(*arg)) && self.runs_in_window(*arg, labels)
                    })
            }
            // A read of a primitive array held in a variable the loop cannot assign. The array is
            // alive in the frame, where a stopped world finds it, and the collector does not move
            // objects, so the address computed from it stays valid across a park. A failed check
            // closes the window before it raises ([`Self::fail_if`]).
            IrExpr::Call {
                callee,
                dispatch_receiver: Some(receiver),
                args,
                ..
            } if self.is_array_operation(callee, BackendCompilerIntrinsic::ArrayGet) => {
                let [index] = args.as_slice() else {
                    return false;
                };
                self.window_array(*receiver).is_some_and(|element| {
                    self.checked_type(id) == Some(element)
                        && self.checked_type(*index) == Some(Ty::Int)
                        && self.runs_in_window(*index, labels)
                })
            }
            IrExpr::Checked(operation)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**operation
                    && self.is_array_size(*target) =>
            {
                self.window_array(*receiver).is_some()
            }
            // A conversion between scalars changes no storage class.
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } => {
                scalar(Some(*type_operand))
                    && scalar(self.checked_type(*arg))
                    && self.runs_in_window(*arg, labels)
            }
            _ => false,
        }
    }
}

impl BodyLowering<'_, '_, '_> {
    /// Whether `callee` is a call of the dependency declaration the provider realizes as
    /// `intrinsic`, with every argument given.
    fn is_array_operation(&self, callee: &Callee, intrinsic: BackendCompilerIntrinsic) -> bool {
        let Callee::External {
            target, defaults, ..
        } = callee
        else {
            return false;
        };
        defaults.is_empty()
            && self
                .file
                .callables
                .callable(*target)
                .is_some_and(|realization| {
                    realization
                        .compiler_intrinsic
                        .or(realization.member_realization.compiler_intrinsic())
                        == Some(intrinsic)
                })
    }

    /// The element type of the primitive array `id` reads, when `id` is a variable that holds
    /// exactly that array. A window never assigns a reference variable, so the array is the same
    /// for the whole loop.
    fn window_array(&self, id: u32) -> Option<Ty> {
        let IrExpr::GetValue(slot) = self.file.ir.expr(id) else {
            return None;
        };
        let ty = self.checked_type(id)?.non_null();
        let element = ty.array_elem().filter(|_| !ty.is_reference_array())?;
        let declared = self.declared_value_types.get(slot)?.non_null();
        let signed = matches!(
            element,
            Ty::Boolean
                | Ty::Byte
                | Ty::Short
                | Ty::Char
                | Ty::Int
                | Ty::Long
                | Ty::Float
                | Ty::Double
        );
        (signed && declared == ty).then_some(element)
    }
}

impl FileLowering<'_> {
    /// Whether the target has a way to poll from a loop without disturbing its registers.
    pub(super) fn window_target(&self) -> bool {
        matches!(
            self.module.isa().triple().operating_system,
            target_lexicon::OperatingSystem::Linux
        )
    }
}
