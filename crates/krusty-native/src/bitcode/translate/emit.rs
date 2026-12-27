//! The straight-line instructions of a helper's body, as Cranelift instructions.
//!
//! Integers of width 1, 8 and 16 exist only inside a body: an `i1` is an `I8` holding 0 or 1, and
//! none of them crosses a call or a return, where the extension an ABI wants of it would have to
//! be read from the parameter attributes.

use super::super::layout::{field_offset, size_align};
use super::super::module::{
    BinaryOp, Body, CastOp, ConstantValue, Instruction, Module, Predicate, Type, TypeId, ValueId,
    ValueKind,
};
use super::{fail, TranslateError};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{types, InstBuilder, MemFlagsData, Type as ClifType, Value};
use cranelift_frontend::FunctionBuilder;
use std::collections::HashMap;

pub(super) struct Lowering<'a, 'f> {
    pub module: &'a Module,
    pub body: &'a Body,
    pub helper: &'a str,
    pub pointer: ClifType,
    pub builder: &'a mut FunctionBuilder<'f>,
    pub values: HashMap<ValueId, Value>,
}

/// The Cranelift type a value of `ty` has inside a body.
pub(super) fn value_type(
    module: &Module,
    pointer: ClifType,
    helper: &str,
    ty: TypeId,
) -> Result<ClifType, TranslateError> {
    Ok(match module.type_of(ty) {
        Type::Integer(1 | 8) => types::I8,
        Type::Integer(16) => types::I16,
        Type::Integer(32) => types::I32,
        Type::Integer(64) => types::I64,
        Type::Pointer => pointer,
        Type::Float => types::F32,
        Type::Double => types::F64,
        other => return fail(helper, format!("the type {other:?} is not supported yet")),
    })
}

impl Lowering<'_, '_> {
    fn value(&self, id: ValueId) -> Result<Value, TranslateError> {
        match self.values.get(&id) {
            Some(value) => Ok(*value),
            None => fail(
                self.helper,
                "it uses a global or a constant that is not a number, which is not supported yet",
            ),
        }
    }

    fn bits(&self, id: ValueId) -> Option<u32> {
        match self.module.type_of(self.body.values[id as usize].ty) {
            Type::Integer(bits) => Some(*bits),
            _ => None,
        }
    }

    fn is_float(&self, id: ValueId) -> bool {
        matches!(
            self.module.type_of(self.body.values[id as usize].ty),
            Type::Float | Type::Double
        )
    }

    fn define(&mut self, id: ValueId, value: Value) {
        self.values.insert(id, value);
    }

    pub(super) fn instruction(&mut self, instruction: &Instruction) -> Result<(), TranslateError> {
        match instruction {
            Instruction::Binary {
                op,
                left,
                right,
                result,
            } => self.binary(*op, *left, *right, *result),
            Instruction::Cast {
                op,
                value,
                to,
                result,
            } => self.cast(*op, *value, *to, *result),
            Instruction::Compare {
                predicate,
                left,
                right,
                result,
            } => self.compare(*predicate, *left, *right, *result),
            Instruction::Select {
                condition,
                if_true,
                if_false,
                result,
            } => {
                let (condition, if_true, if_false) = (
                    self.value(*condition)?,
                    self.value(*if_true)?,
                    self.value(*if_false)?,
                );
                let selected = self.builder.ins().select(condition, if_true, if_false);
                self.define(*result, selected);
                Ok(())
            }
            Instruction::GetElementPtr {
                source_type,
                base,
                indices,
                result,
            } => self.get_element_ptr(*source_type, *base, indices, *result),
            Instruction::Load {
                ty,
                pointer,
                result,
            } => {
                if matches!(self.module.type_of(*ty), Type::Integer(1)) {
                    return fail(self.helper, "it loads an i1, which is not supported yet");
                }
                let clif = value_type(self.module, self.pointer, self.helper, *ty)?;
                let pointer = self.value(*pointer)?;
                let loaded = self
                    .builder
                    .ins()
                    .load(clif, MemFlagsData::new(), pointer, 0);
                self.define(*result, loaded);
                Ok(())
            }
            Instruction::Store { pointer, value } => {
                if self.bits(*value) == Some(1) {
                    return fail(self.helper, "it stores an i1, which is not supported yet");
                }
                let (pointer, value) = (self.value(*pointer)?, self.value(*value)?);
                self.builder
                    .ins()
                    .store(MemFlagsData::new(), value, pointer, 0);
                Ok(())
            }
            Instruction::Call { .. } | Instruction::Return(_) => {
                unreachable!("calls and returns are lowered by the caller")
            }
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        left: ValueId,
        right: ValueId,
        result: ValueId,
    ) -> Result<(), TranslateError> {
        if self.is_float(left) {
            let (a, b) = (self.value(left)?, self.value(right)?);
            let ins = self.builder.ins();
            let value = match op {
                BinaryOp::Add => ins.fadd(a, b),
                BinaryOp::Sub => ins.fsub(a, b),
                BinaryOp::Mul => ins.fmul(a, b),
                BinaryOp::SDiv => ins.fdiv(a, b),
                _ => {
                    return fail(
                        self.helper,
                        "it does integer arithmetic on floating-point values",
                    )
                }
            };
            self.define(result, value);
            return Ok(());
        }
        let Some(bits) = self.bits(left) else {
            return fail(self.helper, "it does arithmetic on something but a number");
        };
        if bits == 1 && !matches!(op, BinaryOp::And | BinaryOp::Or | BinaryOp::Xor) {
            return fail(
                self.helper,
                "it does arithmetic on an i1, which is not supported yet",
            );
        }
        let (a, b) = (self.value(left)?, self.value(right)?);
        let ins = self.builder.ins();
        let value = match op {
            BinaryOp::Add => ins.iadd(a, b),
            BinaryOp::Sub => ins.isub(a, b),
            BinaryOp::Mul => ins.imul(a, b),
            BinaryOp::UDiv => ins.udiv(a, b),
            BinaryOp::SDiv => ins.sdiv(a, b),
            BinaryOp::URem => ins.urem(a, b),
            BinaryOp::SRem => ins.srem(a, b),
            BinaryOp::Shl => ins.ishl(a, b),
            BinaryOp::LShr => ins.ushr(a, b),
            BinaryOp::AShr => ins.sshr(a, b),
            BinaryOp::And => ins.band(a, b),
            BinaryOp::Or => ins.bor(a, b),
            BinaryOp::Xor => ins.bxor(a, b),
        };
        self.define(result, value);
        Ok(())
    }

    fn compare(
        &mut self,
        predicate: Predicate,
        left: ValueId,
        right: ValueId,
        result: ValueId,
    ) -> Result<(), TranslateError> {
        let (a, b) = (self.value(left)?, self.value(right)?);
        let pointer_or_int = self.bits(left).is_some()
            || matches!(
                self.module.type_of(self.body.values[left as usize].ty),
                Type::Pointer
            );
        let value = if self.is_float(left) {
            let Some(condition) = float_condition(predicate) else {
                return fail(self.helper, "it compares floating-point values as integers");
            };
            self.builder.ins().fcmp(condition, a, b)
        } else if pointer_or_int {
            let Some(condition) = int_condition(predicate) else {
                return fail(self.helper, "it compares integers as floating-point values");
            };
            if self.bits(left) == Some(1) && !matches!(condition, IntCC::Equal | IntCC::NotEqual) {
                return fail(
                    self.helper,
                    "it orders i1 values, which is not supported yet",
                );
            }
            self.builder.ins().icmp(condition, a, b)
        } else {
            return fail(
                self.helper,
                "it compares something but numbers and pointers",
            );
        };
        self.define(result, value);
        Ok(())
    }

    fn cast(
        &mut self,
        op: CastOp,
        value: ValueId,
        to: TypeId,
        result: ValueId,
    ) -> Result<(), TranslateError> {
        let source = self.value(value)?;
        let from = self.builder.func.dfg.value_type(source);
        let target = value_type(self.module, self.pointer, self.helper, to)?;
        let (from_bits, to_bits) = (self.bits(value), self.int_bits(to));
        let converted = match op {
            CastOp::Trunc | CastOp::PtrToInt => {
                let Some(to_bits) = to_bits else {
                    return fail(self.helper, "it truncates to something but an integer");
                };
                let narrowed = if from.bits() > target.bits() {
                    self.builder.ins().ireduce(target, source)
                } else {
                    source
                };
                if to_bits == 1 {
                    self.builder.ins().band_imm_u(narrowed, 1)
                } else {
                    narrowed
                }
            }
            CastOp::ZExt | CastOp::IntToPtr => {
                let source = if from_bits == Some(1) {
                    self.builder.ins().band_imm_u(source, 1)
                } else {
                    source
                };
                if target.bits() > from.bits() {
                    self.builder.ins().uextend(target, source)
                } else {
                    source
                }
            }
            CastOp::SExt => {
                let source = if from_bits == Some(1) {
                    let bit = self.builder.ins().band_imm_u(source, 1);
                    self.builder.ins().ineg(bit)
                } else {
                    source
                };
                if target.bits() > from.bits() {
                    self.builder.ins().sextend(target, source)
                } else {
                    source
                }
            }
            CastOp::Bitcast => {
                if from == target {
                    source
                } else if from.bits() == target.bits() && from.is_int() != target.is_int() {
                    self.builder
                        .ins()
                        .bitcast(target, MemFlagsData::new(), source)
                } else {
                    return fail(self.helper, "it bitcasts between types of different sizes");
                }
            }
            CastOp::FpToSi | CastOp::FpToUi | CastOp::SiToFp | CastOp::UiToFp => {
                let integer = if matches!(op, CastOp::FpToSi | CastOp::FpToUi) {
                    target
                } else {
                    from
                };
                if integer != types::I32 && integer != types::I64 {
                    return fail(
                        self.helper,
                        "it converts a floating-point value to or from an integer narrower than 32 bits, which is not supported yet",
                    );
                }
                match op {
                    CastOp::FpToSi => self.builder.ins().fcvt_to_sint_sat(target, source),
                    CastOp::FpToUi => self.builder.ins().fcvt_to_uint_sat(target, source),
                    CastOp::SiToFp => self.builder.ins().fcvt_from_sint(target, source),
                    _ => self.builder.ins().fcvt_from_uint(target, source),
                }
            }
            CastOp::FpTrunc => self.builder.ins().fdemote(target, source),
            CastOp::FpExt => self.builder.ins().fpromote(target, source),
        };
        self.define(result, converted);
        Ok(())
    }

    fn int_bits(&self, ty: TypeId) -> Option<u32> {
        match self.module.type_of(ty) {
            Type::Integer(bits) => Some(*bits),
            _ => None,
        }
    }

    /// `getelementptr`: the base plus the byte offset its indices name. The first index steps over
    /// whole values of the source type, the later ones go into an array's elements or a struct's
    /// fields, and a struct's index must be a constant.
    fn get_element_ptr(
        &mut self,
        source_type: TypeId,
        base: ValueId,
        indices: &[ValueId],
        result: ValueId,
    ) -> Result<(), TranslateError> {
        let too_big = || fail(self.helper, "a getelementptr over a type it cannot lay out");
        let mut address = self.value(base)?;
        let mut constant = 0i64;
        let mut current = source_type;
        for (position, index) in indices.iter().enumerate() {
            let step = if position == 0 {
                size_align(self.module, current).map(|(size, _)| size)
            } else {
                match self.module.type_of(current).clone() {
                    Type::Array { element, .. } => {
                        current = element;
                        size_align(self.module, element).map(|(size, _)| size)
                    }
                    Type::Struct { .. } => {
                        // LLVM writes the zero of a type as its null constant, not as an integer.
                        let field = match self.body.values[*index as usize].kind {
                            ValueKind::Constant(ConstantValue::Integer(field)) => field,
                            ValueKind::Constant(ConstantValue::Null) => 0,
                            _ => {
                                return fail(
                                    self.helper,
                                    "it indexes a struct with something but a constant",
                                )
                            }
                        };
                        let Some((offset, field_type)) =
                            field_offset(self.module, current, field as u64)
                        else {
                            return too_big();
                        };
                        constant += offset as i64;
                        current = field_type;
                        continue;
                    }
                    _ => {
                        return fail(
                            self.helper,
                            "it indexes into something that has no elements",
                        )
                    }
                }
            };
            let Some(step) = step else {
                return too_big();
            };
            if let ValueKind::Constant(ConstantValue::Integer(number)) =
                self.body.values[*index as usize].kind
            {
                constant += number * step as i64;
                continue;
            }
            let mut scaled = self.value(*index)?;
            let width = self.builder.func.dfg.value_type(scaled);
            if width.bits() < self.pointer.bits() {
                scaled = self.builder.ins().sextend(self.pointer, scaled);
            }
            let scaled = self.builder.ins().imul_imm_s(scaled, step as i64);
            address = self.builder.ins().iadd(address, scaled);
        }
        if constant != 0 {
            address = self.builder.ins().iadd_imm_s(address, constant);
        }
        self.define(result, address);
        Ok(())
    }
}

fn int_condition(predicate: Predicate) -> Option<IntCC> {
    Some(match predicate {
        Predicate::Eq => IntCC::Equal,
        Predicate::Ne => IntCC::NotEqual,
        Predicate::Ugt => IntCC::UnsignedGreaterThan,
        Predicate::Uge => IntCC::UnsignedGreaterThanOrEqual,
        Predicate::Ult => IntCC::UnsignedLessThan,
        Predicate::Ule => IntCC::UnsignedLessThanOrEqual,
        Predicate::Sgt => IntCC::SignedGreaterThan,
        Predicate::Sge => IntCC::SignedGreaterThanOrEqual,
        Predicate::Slt => IntCC::SignedLessThan,
        Predicate::Sle => IntCC::SignedLessThanOrEqual,
        _ => return None,
    })
}

fn float_condition(predicate: Predicate) -> Option<FloatCC> {
    Some(match predicate {
        Predicate::FOeq => FloatCC::Equal,
        Predicate::FOgt => FloatCC::GreaterThan,
        Predicate::FOge => FloatCC::GreaterThanOrEqual,
        Predicate::FOlt => FloatCC::LessThan,
        Predicate::FOle => FloatCC::LessThanOrEqual,
        Predicate::FOne => FloatCC::OrderedNotEqual,
        Predicate::FOrd => FloatCC::Ordered,
        Predicate::FUno => FloatCC::Unordered,
        Predicate::FUeq => FloatCC::UnorderedOrEqual,
        Predicate::FUgt => FloatCC::UnorderedOrGreaterThan,
        Predicate::FUge => FloatCC::UnorderedOrGreaterThanOrEqual,
        Predicate::FUlt => FloatCC::UnorderedOrLessThan,
        Predicate::FUle => FloatCC::UnorderedOrLessThanOrEqual,
        Predicate::FUne => FloatCC::NotEqual,
        _ => return None,
    })
}
