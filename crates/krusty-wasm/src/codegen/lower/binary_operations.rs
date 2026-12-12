//! Binary operations and equality: the instruction a checked `IrBinOp` over operands of one
//! carrier lowers to, and the comparison of two values of any type.

use super::*;

impl Body<'_> {
    pub(super) fn binary(
        &mut self,
        id: u32,
        op: IrBinOp,
        lhs: u32,
        rhs: u32,
        zero_divisor: Option<krusty::ir::ZeroDivisorCheck>,
    ) -> Result<(), Unsupported> {
        let (Some(left), Some(right)) = (self.type_of(lhs)?, self.type_of(rhs)?) else {
            // An operand that does not complete: emit up to it and stop.
            self.expression(lhs)?;
            if self.type_of(lhs)?.is_some() {
                self.expression(rhs)?;
            }
            return Ok(());
        };
        let Some(result) = self.type_of(id)? else {
            return Err(format!("the operator {op:?} answering `Nothing`"));
        };
        // Generated Elvis and safe-call guards compare an actual null operand by identity;
        // invoking user equals(null) here would change whether the guarded value is present.
        let null_guard = matches!(op, IrBinOp::Eq | IrBinOp::Ne)
            && (matches!(self.ir.expr(lhs), IrExpr::Const(IrConst::Null))
                || matches!(self.ir.expr(rhs), IrExpr::Const(IrConst::Null)));
        // The `Unit` value is the runtime singleton object, so an identity test against it
        // materializes that reference instead of treating the operand as carrier-less.
        let identity_operand = |ty: Ty| -> Result<bool, Unsupported> {
            Ok(ty == Ty::Unit || matches!(carrier(ty)?, Some(ValType::Ref { .. })))
        };
        if matches!(op, IrBinOp::RefEq | IrBinOp::RefNe) || null_guard {
            let (lhs, left) = self.smart_cast_ref_operand(lhs)?.unwrap_or((lhs, left));
            let (rhs, right) = self.smart_cast_ref_operand(rhs)?.unwrap_or((rhs, right));
            let identity = if matches!(op, IrBinOp::RefEq | IrBinOp::RefNe) {
                identity_operand(left)? || identity_operand(right)?
            } else {
                identity_operand(left)? && identity_operand(right)?
            };
            if identity {
                for (operand, ty) in [(lhs, left), (rhs, right)] {
                    if ty == Ty::Unit {
                        self.expression(operand)?;
                        let unit = self.runtime.unit_object(self.module);
                        self.code.global_get(unit);
                    } else {
                        self.value(operand, objects::any())?;
                    }
                }
                self.code.ref_eq();
                if matches!(op, IrBinOp::Ne | IrBinOp::RefNe) {
                    self.code.op(EQZ32);
                }
                return Ok(());
            }
        }
        let shift = matches!(op, IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ushr);
        let unsigned = if shift {
            left.is_unsigned() || result.is_unsigned()
        } else {
            left.is_unsigned() || right.is_unsigned()
        };
        // Equality, shifts and the bitwise connectives are sign-agnostic on the carrier (a shift
        // takes its right-shift kind from `unsigned` below). Addition, subtraction and
        // multiplication have the same bits for a two's-complement unsigned value, so they use
        // those instructions on purpose. Division, remainder and the signed comparisons still
        // need an unsigned instruction this lowering does not select yet.
        if unsigned
            && !matches!(
                op,
                IrBinOp::Eq
                    | IrBinOp::Ne
                    | IrBinOp::Add
                    | IrBinOp::Sub
                    | IrBinOp::Mul
                    | IrBinOp::Shl
                    | IrBinOp::Shr
                    | IrBinOp::Ushr
                    | IrBinOp::BitAnd
                    | IrBinOp::BitOr
                    | IrBinOp::BitXor
            )
        {
            return Err(format!("an ordinary operator on `{}`", describe(left)));
        }
        // The operator's checked result fixes the instruction's operand width; a comparison
        // compares at the wider of its operands' carriers.
        let operand = if is_comparison(op) {
            let (Some(l), Some(r)) = (carrier(left)?, carrier(right)?) else {
                return Err("an operator on `Unit`".into());
            };
            match (rank(l), rank(r)) {
                (Some(a), Some(b)) => Some(if a >= b { l } else { r }),
                _ => return Err(format!("the operator {op:?} on references")),
            }
        } else {
            carrier(result)?
        };
        let Some(operand) = operand else {
            return Err("an operator on `Unit`".into());
        };
        let operand_ty = if result == Ty::Boolean && !is_comparison(op) {
            Ty::Boolean
        } else {
            widened(operand)
        };
        self.value(lhs, operand_ty)?;
        if shift {
            self.value(rhs, Ty::Int)?;
            if operand == ValType::I64 {
                self.code.op(EXTEND_I32_S);
            }
        } else {
            self.value(rhs, operand_ty)?;
        }
        // Unsignedness is a checked semantic fact; the I32/I64 carrier itself deliberately does
        // not encode it. Shifts take an ordinary Int count, so the value (left operand) decides.
        let opcode = opcode(op, operand, unsigned)
            .ok_or_else(|| format!("the operator {op:?} on `{}`", describe(left)))?;
        if let Some(check) = zero_divisor {
            self.emit_zero_divisor_check(operand, check)?;
        }
        match opcode {
            Opcode::Plain(opcode) => {
                self.code.op(opcode);
            }
            Opcode::Call(RuntimeCall::DivideI32) => {
                self.code.call(self.runtime.i32_div);
            }
            Opcode::Call(RuntimeCall::DivideI64) => {
                self.code.call(self.runtime.i64_div);
            }
            Opcode::Call(RuntimeCall::RemainderF32) => {
                self.code.call(self.runtime.floating_remainder.f32);
            }
            Opcode::Call(RuntimeCall::RemainderF64) => {
                self.code.call(self.runtime.floating_remainder.f64);
            }
        }
        // `Char`, `UByte` and `UShort` arithmetic stays inside the value's own width.
        self.mask_narrow_bits(result);
        Ok(())
    }

    /// Keep a narrow `i32` result in its own bits. `UInt` and `ULong` already fill their carrier.
    pub(super) fn mask_narrow_bits(&mut self, result: Ty) {
        let mask = match result {
            Ty::Char | Ty::UShort => Some(0xffff),
            Ty::UByte => Some(0xff),
            _ => None,
        };
        if let Some(mask) = mask {
            self.code.i32_const(mask).op(AND32);
        }
    }

    pub(super) fn equality(
        &mut self,
        op: IrBinOp,
        mode: EqualityMode,
        lhs: u32,
        rhs: u32,
    ) -> Result<(), Unsupported> {
        let left = self.carrier_of(lhs)?;
        let right = self.carrier_of(rhs)?;
        let negate = matches!(op, IrBinOp::Ne | IrBinOp::RefNe);
        match (left, right) {
            (Some(STRING), Some(STRING)) => {
                self.expression(lhs)?;
                self.expression(rhs)?;
                if matches!(op, IrBinOp::RefEq | IrBinOp::RefNe) {
                    self.code.ref_eq();
                } else {
                    self.code.call(self.runtime.string_equals);
                }
            }
            (Some(l), Some(r)) if rank(l).is_some() && rank(r).is_some() => {
                let wide = if rank(l) >= rank(r) { l } else { r };
                let ty = widened(wide);
                self.value(lhs, ty)?;
                self.value(rhs, ty)?;
                if matches!(wide, ValType::F32 | ValType::F64) && mode != EqualityMode::Ieee754 {
                    // Structural equality of two floating values is `Double.equals`, not IEEE.
                    let right = self.local(wide);
                    let left = self.local(wide);
                    self.code.local_set(right).local_set(left);
                    crate::boxes::total_order_equality(&mut self.code, wide, left, right);
                    if negate {
                        self.code.op(EQZ32);
                    }
                    return Ok(());
                }
                let opcode = match wide {
                    ValType::I32 => EQ32,
                    ValType::I64 => EQ64,
                    ValType::F32 => 0x5b,
                    _ => 0x61,
                };
                self.code.op(opcode);
            }
            (Some(ValType::Ref { .. }), Some(ValType::Ref { .. }))
                if matches!(op, IrBinOp::RefEq | IrBinOp::RefNe) =>
            {
                self.expression(lhs)?;
                self.expression(rhs)?;
                self.code.ref_eq();
            }
            (Some(ValType::Ref { .. }), Some(ValType::Ref { .. })) => {
                self.object_equality(lhs, rhs)?
            }
            // `Unit` has one value, so two `Unit` operands are equal, by identity as well.
            (None, None) => {
                self.statement(lhs)?;
                self.statement(rhs)?;
                self.code.i32_const(1);
            }
            // `Unit` against a reference: its instance, compared as any object is.
            (None, Some(ValType::Ref { .. })) | (Some(ValType::Ref { .. }), None)
                if matches!(op, IrBinOp::RefEq | IrBinOp::RefNe) =>
            {
                self.value(lhs, objects::any())?;
                self.value(rhs, objects::any())?;
                self.code.ref_eq();
            }
            (None, Some(ValType::Ref { .. })) | (Some(ValType::Ref { .. }), None) => {
                self.object_equality(lhs, rhs)?
            }
            // `any == 3`: the primitive side is boxed and the left value's `equals` decides, as
            // kotlinc's `Intrinsics.areEqual` does. IEEE-754 equality of a nullable floating
            // value is a different relation and stays unsupported.
            (Some(ValType::Ref { .. }), Some(scalar))
            | (Some(scalar), Some(ValType::Ref { .. }))
                if rank(scalar).is_some()
                    && matches!(op, IrBinOp::Eq | IrBinOp::Ne)
                    && mode != EqualityMode::Ieee754 =>
            {
                self.object_equality(lhs, rhs)?
            }
            _ => {
                return Err("an equality between values of these types".into());
            }
        }
        if negate {
            self.code.op(EQZ32);
        }
        Ok(())
    }
}

pub(super) fn is_comparison(op: IrBinOp) -> bool {
    matches!(
        op,
        IrBinOp::Lt
            | IrBinOp::Le
            | IrBinOp::Gt
            | IrBinOp::Ge
            | IrBinOp::Eq
            | IrBinOp::Ne
            | IrBinOp::RefEq
            | IrBinOp::RefNe
    )
}

pub(super) enum RuntimeCall {
    DivideI32,
    DivideI64,
    RemainderF32,
    RemainderF64,
}

pub(super) enum Opcode {
    Plain(u8),
    Call(RuntimeCall),
}

/// The instruction realizing `op` over operands carried as `operand`.
pub(super) fn opcode(op: IrBinOp, operand: ValType, unsigned: bool) -> Option<Opcode> {
    use IrBinOp::*;
    let plain = match (operand, op) {
        (ValType::I32, Add) => ADD32,
        (ValType::I32, Sub) => SUB32,
        (ValType::I32, Mul) => MUL32,
        (ValType::I32, Div) => return Some(Opcode::Call(RuntimeCall::DivideI32)),
        (ValType::I32, Rem) => REM_S32,
        (ValType::I32, Lt) => LT_S32,
        (ValType::I32, Le) => LE_S32,
        (ValType::I32, Gt) => GT_S32,
        (ValType::I32, Ge) => GE_S32,
        (ValType::I32, Eq | RefEq) => EQ32,
        (ValType::I32, Ne | RefNe) => NE32,
        (ValType::I32, And | BitAnd) => AND32,
        (ValType::I32, Or | BitOr) => OR32,
        (ValType::I32, BitXor) => XOR32,
        (ValType::I32, Shl) => SHL32,
        (ValType::I32, Shr) if unsigned => SHR_U32,
        (ValType::I32, Shr) => SHR_S32,
        (ValType::I32, Ushr) => SHR_U32,
        (ValType::I64, Add) => ADD64,
        (ValType::I64, Sub) => SUB64,
        (ValType::I64, Mul) => MUL64,
        (ValType::I64, Div) => return Some(Opcode::Call(RuntimeCall::DivideI64)),
        (ValType::I64, Rem) => REM_S64,
        (ValType::I64, Lt) => LT_S64,
        (ValType::I64, Le) => LE_S64,
        (ValType::I64, Gt) => GT_S64,
        (ValType::I64, Ge) => GE_S64,
        (ValType::I64, Eq | RefEq) => EQ64,
        (ValType::I64, Ne | RefNe) => NE64,
        (ValType::I64, BitAnd) => AND64,
        (ValType::I64, BitOr) => OR64,
        (ValType::I64, BitXor) => XOR64,
        (ValType::I64, Shl) => SHL64,
        (ValType::I64, Shr) if unsigned => SHR_U64,
        (ValType::I64, Shr) => SHR_S64,
        (ValType::I64, Ushr) => SHR_U64,
        (ValType::F32, Add) => 0x92,
        (ValType::F32, Sub) => 0x93,
        (ValType::F32, Mul) => 0x94,
        (ValType::F32, Div) => 0x95,
        (ValType::F32, Rem) => return Some(Opcode::Call(RuntimeCall::RemainderF32)),
        (ValType::F32, Eq) => 0x5b,
        (ValType::F32, Ne) => 0x5c,
        (ValType::F32, Lt) => 0x5d,
        (ValType::F32, Gt) => 0x5e,
        (ValType::F32, Le) => 0x5f,
        (ValType::F32, Ge) => 0x60,
        (ValType::F64, Add) => 0xa0,
        (ValType::F64, Sub) => 0xa1,
        (ValType::F64, Mul) => 0xa2,
        (ValType::F64, Div) => 0xa3,
        (ValType::F64, Rem) => return Some(Opcode::Call(RuntimeCall::RemainderF64)),
        (ValType::F64, Eq) => 0x61,
        (ValType::F64, Ne) => 0x62,
        (ValType::F64, Lt) => 0x63,
        (ValType::F64, Gt) => 0x64,
        (ValType::F64, Le) => 0x65,
        (ValType::F64, Ge) => 0x66,
        _ => return None,
    };
    Some(Opcode::Plain(plain))
}
