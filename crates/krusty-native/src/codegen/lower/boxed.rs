//! Members of a primitive, asked of a value that arrived as an OBJECT.
//!
//! Nothing here is about boxing as a representation — that is `convert`'s business, and it already
//! knows how to put an `Int` in a box and take it out. What is here is the case where the CALL
//! cannot be the ordinary instruction: the receiver reaches the generator as a reference, so the
//! member has to reach the value through the box first.
//!
//! Two shapes, and what separates them is who knows which primitive is inside:
//!
//! * `x++` where `x` is an `Int?`. The frontend selected `Int.inc()`, so the owner says what is in
//!   the box and the step is emitted here after an ordinary unbox.
//! * `n.toInt()` where `n` is a `Number`. The owner says only `Number`, so what is in the box is
//!   the DESCRIPTOR's answer and only the runtime can read it; that half lives in the runtime's
//!   `kt_number_to_*`, reached through `intrinsics::scalar_member`. A box of exactly the target
//!   type already holds the answer, so that one case is read in place here.

use super::*;

impl BodyLowering<'_, '_, '_> {
    /// `inc`/`dec` on a primitive reached as an object, or `None` when the member is something
    /// else.
    pub(super) fn boxed_step(
        &mut self,
        owner: super::super::super::intrinsics::DeclarationOwner,
        name: &str,
        params: &[Ty],
        receiver: u32,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let (ty, step) = super::super::super::intrinsics::boxed_step(owner, name, params)?;
        Some(self.step_of(ty, step, receiver))
    }

    /// The numeric `n.toX()` of a `Number`, which is also how an erased generic number is read
    /// (`x as Number`, then the conversion). A box of exactly `X` holds the answer as it is and
    /// is read in place. Anything else is left to the runtime: the cast to `Number`, where the
    /// source has one, and then the conversion the value's own class defines.
    pub(super) fn number_conversion(
        &mut self,
        symbol: &str,
        target: Ty,
        receiver: u32,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let numeric = matches!(
            target,
            Ty::Byte | Ty::Short | Ty::Int | Ty::Long | Ty::Float | Ty::Double
        );
        (numeric && symbol.starts_with("kt_number_to_"))
            .then(|| self.number_read(symbol, target, receiver))
    }

    fn number_read(
        &mut self,
        symbol: &str,
        target: Ty,
        receiver: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let number = Ty::obj_name(krusty::types::wk::number());
        let (operand, cast) = match *self.file.ir.expr(receiver) {
            IrExpr::TypeOp {
                op: IrTypeOp::CastNonNull,
                arg,
                type_operand,
                ..
            } if type_operand == number => (arg, true),
            _ => (receiver, false),
        };
        let Some(object) = self.receiver(operand)? else {
            return Ok(None);
        };
        let descriptor = self
            .file
            .type_descriptor(target)?
            .ok_or_else(|| declined!("a `{target:?}` box with no descriptor"))?;
        let number_descriptor = match cast {
            true => Some(
                self.checked_cast_target(number, None)?
                    .ok_or_else(|| declined!("a cast to `Number` with no descriptor"))?,
            ),
            false => None,
        };
        self.payload_or(object, target, descriptor, |lower| {
            let object = match number_descriptor {
                Some(descriptor) => lower.checked_reference(object, number, descriptor)?,
                None => object,
            };
            lower.runtime_call(
                symbol,
                &[Ty::nullable(Ty::obj("kotlin/Any"))],
                target,
                &[object],
            )
        })
        .map(Some)
    }

    fn step_of(&mut self, ty: Ty, step: i64, receiver: u32) -> Result<Option<Value>, Unsupported> {
        // The receiver is taken as the OWNER's type directly rather than as a reference that is
        // then unboxed. A receiver that is already a scalar must not make the round trip: boxing
        // reads the source's own type and unboxing reads the target's, so a disagreement between
        // them — which is exactly what an unmapped `Long.MAX_VALUE` is — comes back as the wrong
        // bits instead of as a decline.
        let Some(value) = self.coerce(receiver, ty)? else {
            if self.terminated {
                return Ok(None);
            }
            return Err(declined!("a `Unit` receiver of a `{ty:?}` step"));
        };
        if self.terminated {
            return Ok(None);
        }
        Ok(Some(match ty {
            // `Float.inc()` and `Double.inc()` step by one in their own arithmetic; an integer
            // step is the machine's add, which wraps in the operand's own width exactly as
            // Kotlin's `Byte.inc()` does at 127.
            Ty::Float => {
                let one = self.builder.ins().f32const(step as f32);
                self.builder.ins().fadd(value, one)
            }
            Ty::Double => {
                let one = self.builder.ins().f64const(step as f64);
                self.builder.ins().fadd(value, one)
            }
            _ => self.builder.ins().iadd_imm_s(value, step),
        }))
    }
}
