//! Compiler-selected built-in operations realized directly by Native lowering.

use super::*;

impl BodyLowering<'_, '_, '_> {
    /// A builtin scalar's `compareTo` at its comparison carrier `operand`: -1, 0 or 1.
    pub(super) fn primitive_compare(
        &mut self,
        operand: Ty,
        receiver: u32,
        argument: u32,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        // The operand type named here is the erased one, which for an unsigned value is the
        // signed number sharing its bits — and ordering is exactly the question that reads those
        // bits differently. The receiver's own checked type decides.
        if let Some(element) = self
            .checked_type(receiver)
            .map(Ty::non_null)
            .filter(|ty| ty.is_unsigned())
        {
            return self.unsigned_compare(element, receiver, argument, ret);
        }
        let Some(suffix) = scalar_suffix(operand) else {
            return Err("`compareTo` on a non-scalar operand".into());
        };
        let left = self.coerce(receiver, operand)?;
        let right = self.coerce(argument, operand)?;
        if self.terminated {
            return Ok(None);
        }
        let (Some(left), Some(right)) = (left, right) else {
            return Err("`compareTo` on `Unit`".into());
        };
        // An integral operand keeps the runtime's comparison; only a floating-point one has an
        // ordered case that the machine answers.
        if !matches!(operand, Ty::Float | Ty::Double) {
            return self.runtime_call(
                &format!("kt_compare_{suffix}"),
                &[operand, operand],
                ret,
                &[left, right],
            );
        }
        // Two ordered operands that differ are -1 or 1 from the machine comparison alone. Only
        // two equal zeros (of either sign) and an unordered pair (a `NaN`) need Kotlin's total
        // order, so only those reach the runtime.
        let merge = self.builder.create_block();
        self.builder.append_block_param(merge, types::I32);
        let ordered = self.builder.create_block();
        let rest = self.builder.create_block();
        let equal = self.builder.create_block();
        let total_order = self.builder.create_block();
        let below = self.builder.ins().fcmp(FloatCC::LessThan, left, right);
        let above = self.builder.ins().fcmp(FloatCC::GreaterThan, left, right);
        let differ = self.builder.ins().bor(below, above);
        self.builder.ins().brif(differ, ordered, &[], rest, &[]);

        self.continue_in(ordered);
        self.builder.seal_block(ordered);
        let above = self.builder.ins().uextend(types::I32, above);
        let below = self.builder.ins().uextend(types::I32, below);
        let answer = self.builder.ins().isub(above, below);
        self.builder.ins().jump(merge, &[BlockArg::Value(answer)]);

        self.continue_in(rest);
        self.builder.seal_block(rest);
        let unordered = self.builder.ins().fcmp(FloatCC::Unordered, left, right);
        let zero = if operand == Ty::Float {
            self.builder.ins().f32const(0.0)
        } else {
            self.builder.ins().f64const(0.0)
        };
        let zeros = self.builder.ins().fcmp(FloatCC::Equal, left, zero);
        let needs_total_order = self.builder.ins().bor(unordered, zeros);
        self.builder
            .ins()
            .brif(needs_total_order, total_order, &[], equal, &[]);

        self.continue_in(equal);
        self.builder.seal_block(equal);
        let same = self.builder.ins().iconst(types::I32, 0);
        self.builder.ins().jump(merge, &[BlockArg::Value(same)]);

        self.continue_in(total_order);
        self.builder.seal_block(total_order);
        let Some(answer) = self.runtime_call(
            &format!("kt_compare_{suffix}"),
            &[operand, operand],
            ret,
            &[left, right],
        )?
        else {
            return Err("the runtime's `compareTo` answered no value".into());
        };
        self.builder.ins().jump(merge, &[BlockArg::Value(answer)]);

        self.continue_in(merge);
        self.builder.seal_block(merge);
        Ok(Some(self.builder.block_params(merge)[0]))
    }

    /// A call of the standard library's `compareValues` whose operands both hold one builtin
    /// scalar type before the call's reference parameters box them: that type's own `compareTo`
    /// of the two scalars, with neither boxed. `None` for any other call, which is the
    /// declaration's body's to answer.
    ///
    /// For two such values the body answers `a.compareTo(b)`: neither is `null`, and its
    /// identity shortcut answers 0 only where `compareTo` does. So the scalars' own order is the
    /// declaration's answer, with the same order of `NaN` and of the two zeros.
    pub(super) fn compare_values_of_scalars(
        &mut self,
        realization: &krusty::backend::BackendCallableFact,
        receiver: Option<u32>,
        args: &[u32],
        ret: Ty,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        if realization.compiler_intrinsic
            != Some(krusty::backend::BackendCompilerIntrinsic::CompareValues)
        {
            return None;
        }
        let (None, [left, right], Ty::Int) = (receiver, args, ret) else {
            return None;
        };
        let scalar = self.scalar_beneath_boxing(*left)?;
        if self.scalar_beneath_boxing(*right) != Some(scalar) {
            return None;
        }
        Some(self.compare_scalars_beneath(scalar, *left, *right, ret))
    }

    /// The expression whose value `operand` answers through block results and implicit
    /// coercions alone.
    fn coerced_source(&self, mut operand: u32) -> u32 {
        loop {
            operand = match self.file.ir.expr(operand) {
                IrExpr::Block {
                    value: Some(value), ..
                } => *value,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => *arg,
                _ => return operand,
            };
        }
    }

    fn scalar_beneath_boxing(&self, operand: u32) -> Option<Ty> {
        let source = self.coerced_source(operand);
        let scalar = self.physical_type(source)?;
        (self.checked_type(source) == Some(scalar) && scalar_suffix(scalar).is_some())
            .then_some(scalar)
    }

    /// `operand` evaluated as the `scalar` it holds beneath its boxing: the statements of each
    /// block on the way run in order, and the value itself is never boxed.
    fn scalar_beneath(&mut self, operand: u32, scalar: Ty) -> Result<Option<Value>, Unsupported> {
        match self.file.ir.expr(operand).clone() {
            IrExpr::Block {
                stmts,
                value: Some(value),
            } => {
                for statement in stmts {
                    self.statement(statement)?;
                    if self.terminated {
                        return Ok(None);
                    }
                }
                self.scalar_beneath(value, scalar)
            }
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.scalar_beneath(arg, scalar),
            _ => self.coerce(operand, scalar),
        }
    }

    /// `compareValues` of two operands that both hold `scalar`: that type's `compareTo`.
    fn compare_scalars_beneath(
        &mut self,
        scalar: Ty,
        left: u32,
        right: u32,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(suffix) = scalar_suffix(scalar) else {
            return Err("`compareValues` of a non-scalar operand".into());
        };
        let left = self.scalar_beneath(left, scalar)?;
        if self.terminated {
            return Ok(None);
        }
        let right = self.scalar_beneath(right, scalar)?;
        if self.terminated {
            return Ok(None);
        }
        let (Some(left), Some(right)) = (left, right) else {
            return Err("`compareValues` of `Unit`".into());
        };
        self.runtime_call(
            &format!("kt_compare_{suffix}"),
            &[scalar, scalar],
            ret,
            &[left, right],
        )
    }

    /// A compiler-selected operation on built-in types, realized by the runtime.
    pub(super) fn intrinsic(
        &mut self,
        operation: IrIntrinsic,
        ret: Ty,
        receiver: Option<u32>,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        match operation {
            // `relational_operator` records that the call came from a `ComparisonCall`, which
            // lets a backend emit a branch instead of materializing the -1/0/1. This one answers
            // the same VALUE either way and leaves that to Cranelift, so the hint is ignored
            // rather than acted on.
            IrIntrinsic::PrimitiveCompare { operand, .. } => {
                let (Some(receiver), [argument]) = (receiver, args) else {
                    return Err("a malformed `compareTo`".into());
                };
                self.primitive_compare(operand, receiver, *argument, ret)
            }
            IrIntrinsic::UnsignedCompare { operand } => {
                let (None, [left, right]) = (receiver, args) else {
                    return Err("a malformed unsigned comparison".into());
                };
                let carrier = operand
                    .scalar_value_repr()
                    .ok_or_else(|| declined!("an unsigned comparison of `{operand:?}`"))?;
                self.unsigned_compare_intrinsic(carrier, *left, *right, ret)
            }
            // `s[i]`, and the read a `for (c in s)` loop is lowered into: common lowering turns
            // that loop into a counted one over `StringLength` and this, so the two arrive
            // together and only one of them was answered.
            //
            // The runtime answers a `Char`; a site that asked for a boxed one — `for (c: Char? in
            // s)` — gets the conversion, which is why the answer is not handed straight back.
            IrIntrinsic::StringGet => {
                let (Some(receiver), [index]) = (receiver, args) else {
                    return Err("a malformed string read".into());
                };
                self.string_get(receiver, *index, ret)
            }
            IrIntrinsic::Ieee754Equals { operand } => {
                let [left, right] = args else {
                    return Err("a malformed IEEE floating-point equality".into());
                };
                let operand = operand.canonical_semantic();
                if !matches!(operand, Ty::Float | Ty::Double) {
                    return Err(declined!(
                        "an IEEE equality whose operand is not floating-point (`{operand:?}`)"
                    ));
                }
                // Each argument's checked type carries its own nullability; the intrinsic carries
                // the common floating declaration type. Physical carriers cannot supply either
                // fact: a nullable float is a reference, and a property read through an interface
                // may have a representation type that is deliberately less specific.
                let left_ty = self.checked_type(*left);
                let right_ty = self.checked_type(*right);
                if [left_ty, right_ty]
                    .into_iter()
                    .any(|ty| ty.and_then(scalar_bound) != Some(operand))
                {
                    return Err(
                        "an IEEE equality whose checked operands do not match its floating type"
                            .into(),
                    );
                }
                self.ieee_equality(IrBinOp::Eq, *left, *right)
            }
            IrIntrinsic::ArrayGet { .. } => {
                let (Some(receiver), [index]) = (receiver, args) else {
                    return Err("a malformed array read".into());
                };
                self.array_get(receiver, *index, ret, IndexCheck::Checked)
            }
            IrIntrinsic::ArraySet => {
                let (Some(receiver), [index, value]) = (receiver, args) else {
                    return Err("a malformed array store".into());
                };
                self.array_set(receiver, *index, *value, IndexCheck::Checked)
            }
            IrIntrinsic::ArraySize => {
                let Some(receiver) = receiver else {
                    return Err("a malformed array size".into());
                };
                self.array_size(receiver)
            }
            // `"$u"`: the frontend names the conversion rather than letting the template reach for
            // `Any.toString()`, because the value it would reach for is the signed number sharing
            // the bits.
            IrIntrinsic::UnsignedToString { source } => {
                let Some(receiver) = receiver else {
                    return Err("a malformed unsigned `toString`".into());
                };
                let Some(realized) = self.unsigned_intrinsic_to_string(source.non_null(), receiver)
                else {
                    return Err(declined!("an unsigned `toString` of `{source:?}`"));
                };
                realized
            }
            IrIntrinsic::StringLength => {
                let Some(receiver) = receiver else {
                    return Err("a malformed `String.length`".into());
                };
                let value = self.reference(receiver)?;
                if self.terminated {
                    return Ok(None);
                }
                self.runtime_call("kt_string_length", &[any()], ret, &[value])
            }
            IrIntrinsic::EnumOrdinal => {
                let (Some(receiver), []) = (receiver, args) else {
                    return Err("a malformed `Enum.ordinal` read".into());
                };
                self.enum_member(krusty::backend::enums::BaseMember::Ordinal, receiver)
            }
            IrIntrinsic::EnumName => {
                let (Some(receiver), []) = (receiver, args) else {
                    return Err("a malformed `Enum.name` read".into());
                };
                self.enum_member(krusty::backend::enums::BaseMember::Name, receiver)
            }
            IrIntrinsic::NullableAnyToString { .. } => {
                let Some(receiver) = receiver else {
                    return Err("a malformed `toString`".into());
                };
                let value = self.reference(receiver)?;
                if self.terminated {
                    return Ok(None);
                }
                self.runtime_call("kt_to_string", &[any()], ret, &[value])
            }
            IrIntrinsic::GeneratedPropertyHash { ty } => {
                let [value] = args else {
                    return Err("a malformed data-class field hash".into());
                };
                self.field_hash(*value, ty)
            }
            IrIntrinsic::GeneratedPropertyEquals { ty } => {
                let [left, right] = args else {
                    return Err("a malformed data-class field comparison".into());
                };
                self.field_equals(*left, *right, ty)
            }
            // A data class rendering an ARRAY property shows its CONTENTS, not the identity an
            // array's own `toString` answers — `data class D(val xs: IntArray)` prints
            // `D(xs=[1, 2])`. That is the same rendering `xs.contentToString()` asks for, and the
            // runtime already answers it for every array it lays out.
            IrIntrinsic::GeneratedPropertyArrayToString { .. } => {
                let [value] = args else {
                    return Err("a malformed data-class array rendering".into());
                };
                let array = self.reference(*value)?;
                if self.terminated {
                    return Ok(None);
                }
                self.runtime_call("kt_array_content_to_string", &[any()], any(), &[array])
            }
            IrIntrinsic::Assert { mode } => self.checked_assertion(mode, args),
            // The shared enum lowering realized `enumEntries<E>()` for every enum this file
            // declares. One still standing here names an enum another file declares, or a reified
            // parameter inline specialization did not replace.
            IrIntrinsic::EnumEntries { classifier } => Err(declined!(
                "`enumEntries` of `{classifier:?}`, which this file does not declare"
            )),
            other => Err(declined!("the `{other:?}` intrinsic")),
        }
    }

    /// Kotlin's `assert(value)` / `assert(value) { message }`.
    ///
    /// The MODE decides before anything is evaluated, which is the whole of what makes this an
    /// intrinsic rather than a call: `always-disable` evaluates NEITHER child, so a condition with
    /// a side effect does not have it — the corpus asks that directly.
    ///
    /// Enabled, the condition is evaluated and branched on, and the message is computed only on
    /// the failing side: `lazyMessage` is lazy exactly there. It crosses as the FUNCTION it is,
    /// invoked by the runtime beside the failure it reports rather than here.
    ///
    /// The `Runtime` mode is the one this target does not answer. Whether assertions are on is a
    /// question about how the program was BUILT, and nothing in this generator can see that yet —
    /// answering it either way would be a guess a program can observe.
    fn checked_assertion(
        &mut self,
        mode: krusty::types::AssertionMode,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        match mode {
            krusty::types::AssertionMode::AlwaysDisabled => Ok(None),
            krusty::types::AssertionMode::Runtime => Err(
                "an `assert` whose enabling is decided at run time, which this target does not \
                 answer yet"
                    .into(),
            ),
            krusty::types::AssertionMode::AlwaysEnabled => {
                let [condition, message @ ..] = args else {
                    return Err("a malformed `assert`".into());
                };
                if message.len() > 1 {
                    return Err("an `assert` with more than a condition and a message".into());
                }
                let Some(value) = self.coerce(*condition, Ty::Boolean)? else {
                    return Ok(None);
                };
                if self.terminated {
                    return Ok(None);
                }
                // The message ARGUMENT is an ordinary argument and is evaluated here, before the
                // branch: `assert(c, xs.filter { … }::message)` filters whether or not the
                // assertion holds, and the corpus asks exactly that. What `lazyMessage` makes lazy
                // is the INVOCATION, which happens beside the failure and nowhere else.
                let lazy = match message {
                    [function] => self.reference(*function)?,
                    _ => self.builder.ins().iconst(types::I64, 0),
                };
                if self.terminated {
                    return Ok(None);
                }
                let failed = self.builder.create_block();
                let passed = self.builder.create_block();
                self.builder.ins().brif(value, passed, &[], failed, &[]);

                self.continue_in(failed);
                self.builder.seal_block(failed);
                self.runtime_call("kt_assertion_failed", &[any()], Ty::Unit, &[lazy])?;
                if !self.terminated {
                    self.builder.ins().jump(passed, &[]);
                }

                self.continue_in(passed);
                self.builder.seal_block(passed);
                Ok(None)
            }
        }
    }
}
