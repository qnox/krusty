//! Kotlin's `%` on `Float` and `Double`: the C `fmod` the JVM defines, which WebAssembly has no
//! instruction for. The result takes the dividend's sign, is exact, and is `NaN` for a zero
//! divisor, an infinite dividend or a `NaN` operand.

use super::encode::{BlockType, Code, Function, Module, ValType};

const F64_EQ: u8 = 0x61;
const F64_NE: u8 = 0x62;
const F64_LT: u8 = 0x63;
const F64_GT: u8 = 0x64;
const F64_GE: u8 = 0x66;
const F64_ABS: u8 = 0x99;
const F64_SUB: u8 = 0xa1;
const F64_MUL: u8 = 0xa2;
const F64_COPYSIGN: u8 = 0xa6;
const F32_DEMOTE_F64: u8 = 0xb6;
const F64_PROMOTE_F32: u8 = 0xbb;
const OR32: u8 = 0x72;

/// The two runtime functions, one per operand width.
pub(super) struct FloatingRemainder {
    pub(super) f32: u32,
    pub(super) f64: u32,
}

impl FloatingRemainder {
    pub(super) fn declare(module: &mut Module) -> Self {
        Self {
            f32: module.declare(),
            f64: module.declare(),
        }
    }

    pub(super) fn define(&self, module: &mut Module) {
        self.define_f64(module);
        self.define_f32(module);
    }

    /// `x % y` over doubles. Subtracting the largest `y * 2^k` that fits keeps every step exact:
    /// the minuend lies within a factor of two above the subtrahend, so the difference is
    /// representable. At most one step runs per binade between the operands.
    fn define_f64(&self, module: &mut Module) {
        const X: u32 = 0;
        const Y: u32 = 1;
        const REMAINDER: u32 = 2;
        const DIVISOR: u32 = 3;
        const SCALED: u32 = 4;
        let ty = module.func_type(vec![ValType::F64; 2], vec![ValType::F64]);
        let mut code = Code::default();
        // A `NaN` operand, a zero divisor or an infinite dividend answers `NaN`.
        code.local_get(X).local_get(X).op(F64_NE);
        code.local_get(Y).local_get(Y).op(F64_NE).op(OR32);
        code.local_get(Y).f64_const(0.0).op(F64_EQ).op(OR32);
        code.local_get(X)
            .op(F64_ABS)
            .f64_const(f64::INFINITY)
            .op(F64_EQ)
            .op(OR32);
        code.if_(BlockType::Empty)
            .f64_const(f64::NAN)
            .return_()
            .end();
        // An infinite divisor leaves a finite dividend as it is.
        code.local_get(Y)
            .op(F64_ABS)
            .f64_const(f64::INFINITY)
            .op(F64_EQ);
        code.if_(BlockType::Empty).local_get(X).return_().end();
        code.local_get(X).op(F64_ABS).local_set(REMAINDER);
        code.local_get(Y).op(F64_ABS).local_set(DIVISOR);
        code.local_get(REMAINDER).local_get(DIVISOR).op(F64_LT);
        code.if_(BlockType::Empty).local_get(X).return_().end();
        code.block(BlockType::Empty);
        code.loop_(BlockType::Empty);
        code.local_get(DIVISOR).local_set(SCALED);
        code.block(BlockType::Empty);
        code.loop_(BlockType::Empty);
        code.local_get(SCALED)
            .f64_const(2.0)
            .op(F64_MUL)
            .local_get(REMAINDER)
            .op(F64_GT)
            .br_if(1);
        code.local_get(SCALED)
            .f64_const(2.0)
            .op(F64_MUL)
            .local_set(SCALED);
        code.br(0).end().end();
        code.local_get(REMAINDER)
            .local_get(SCALED)
            .op(F64_SUB)
            .local_set(REMAINDER);
        code.local_get(REMAINDER)
            .local_get(DIVISOR)
            .op(F64_GE)
            .br_if(0);
        code.end().end();
        // The sign is the dividend's, a zero result included.
        code.local_get(REMAINDER).local_get(X).op(F64_COPYSIGN);
        module.define(
            self.f64,
            Function {
                ty,
                locals: vec![ValType::F64; 3],
                code,
            },
        );
    }

    /// `x % y` over floats: the double remainder of the widened operands, which is exact, so the
    /// narrowing back is exact too.
    fn define_f32(&self, module: &mut Module) {
        let ty = module.func_type(vec![ValType::F32; 2], vec![ValType::F32]);
        let mut code = Code::default();
        code.local_get(0).op(F64_PROMOTE_F32);
        code.local_get(1).op(F64_PROMOTE_F32);
        code.call(self.f64).op(F32_DEMOTE_F64);
        module.define(
            self.f32,
            Function {
                ty,
                locals: Vec::new(),
                code,
            },
        );
    }
}
