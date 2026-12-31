//! Kotlin's arithmetic, comparison and numeric-representation rules, lowered.
//!
//! What lives here is every machine decision about a NUMBER: how a value moves between carriers,
//! which width an operation is performed at, and how its answer reaches the type the selected
//! operator declares. That type itself is not decided here: common lowering records the selected
//! operator's result (`Int.plus(Long): Long`, `Char.plus(Int): Char`, `Char.minus(Char): Int`)
//! on every arithmetic node. Kotlin's rules differ from C's at almost every one of these points,
//! and the differences are observable:
//!
//! - `+`, `-`, `*` and unary `-` WRAP; `/` and `%` go through the runtime so division by zero is
//!   Kotlin's `ArithmeticException` rather than a machine trap; shifts mask their count.
//! - Arithmetic on the narrow integer types runs at `Int` width, and an answer the selected
//!   operator declares narrower (`Char.plus(Int): Char`) is narrowed back to it.
//! - `compareTo` on floating point is a TOTAL order, not C's `<`/`>`: every `NaN` above every
//!   other value including itself, `-0.0` below `0.0`. The same operation reached through `<`
//!   keeps IEEE semantics, so the two spellings genuinely differ.
//! - A float-to-integer conversion SATURATES with `NaN` to zero, which is what `fcvt_to_sint_sat`
//!   gives and what the machine's plain conversion does not.

use super::*;
use krusty::types::TyKind;

impl BodyLowering<'_, '_, '_> {
    /// Source `==`/`!=`, realized from the semantic mode fixed by checking.
    ///
    /// Inlining may change an operand's physical carrier. That representation change must not
    /// reclassify structural equality as primitive equality (or the reverse), so this entry point
    /// dispatches only on the recorded mode. Generated `PrimitiveBinOp` comparisons continue
    /// through [`Self::binary`], where their machine-level shape is intentional.
    pub(super) fn equality(
        &mut self,
        op: IrBinOp,
        mode: krusty::ir::EqualityMode,
        lhs: u32,
        rhs: u32,
    ) -> Result<Option<Value>, Unsupported> {
        match mode {
            krusty::ir::EqualityMode::Structural => self.structural_equality(op, lhs, rhs),
            krusty::ir::EqualityMode::Ieee754 => self.ieee_equality(op, lhs, rhs),
            krusty::ir::EqualityMode::Primitive => self.primitive_equality(op, lhs, rhs),
        }
    }

    fn structural_equality(
        &mut self,
        op: IrBinOp,
        lhs: u32,
        rhs: u32,
    ) -> Result<Option<Value>, Unsupported> {
        if let Some(equal) = self.value_class_equality(op, lhs, rhs)? {
            return Ok(equal);
        }
        let against_null = matches!(self.file.ir.expr(lhs), IrExpr::Const(IrConst::Null))
            || matches!(self.file.ir.expr(rhs), IrExpr::Const(IrConst::Null));
        let (left, right) = if against_null {
            (
                self.null_tested_operand(lhs, self.checked_type(lhs))?,
                self.null_tested_operand(rhs, self.checked_type(rhs))?,
            )
        } else {
            (self.reference(lhs)?, self.reference(rhs)?)
        };
        if self.terminated {
            return Ok(None);
        }
        if against_null {
            let condition = comparison(op, true).expect("equality");
            return Ok(Some(self.builder.ins().icmp(condition, left, right)));
        }
        // kotlinc-native asks a non-nullable left operand for its `equals` without testing it; a
        // type parameter is non-nullable when its bounds are
        // ([`krusty::kotlin_version::Quirk::NativeEqualityReceiverIsNotChecked`]).
        let receiver_unchecked = self.file.ir.equality_receiver_is_unchecked.native
            && self.checked_type(lhs).is_some_and(|ty| {
                !ty.admits_null()
                    && !ty.upper_bound_admits_null()
                    && self.carrier(ty) == Carrier::Ref
            });
        let function = if receiver_unchecked {
            "kt_equals_of_receiver"
        } else {
            "kt_equals"
        };
        let equal = self
            .runtime_call(function, &[any(), any()], Ty::Boolean, &[left, right])?
            .expect("the equality function returns a Boolean");
        Ok(Some(if op == IrBinOp::Ne {
            let one = self.builder.ins().iconst(types::I8, 1);
            self.builder.ins().bxor(equal, one)
        } else {
            equal
        }))
    }

    /// `==` of two non-null occurrences of one value class that declares no `equals` of its own:
    /// Kotlin's is the class's generated `equals`, which compares the values by THEIR type's
    /// `equals` — so `NaN` equals itself and the two zeroes differ, as they do in a box. Each
    /// operand is coerced to the class first, which opens one an erased result carried as a box,
    /// and neither is boxed to ask. A class that declares its own `equals` answers by it, through
    /// its box on the general path. `Ok(None)` leaves the comparison to that path;
    /// `Ok(Some(None))` is a terminated body.
    fn value_class_equality(
        &mut self,
        op: IrBinOp,
        lhs: u32,
        rhs: u32,
    ) -> Result<Option<Option<Value>>, Unsupported> {
        let unboxed = |ty: Option<Ty>| {
            ty.filter(|ty| !ty.is_nullable())
                .and_then(|ty| self.file.values.unboxed(ty))
        };
        let (Some(left), Some(right)) = (
            unboxed(self.checked_type(lhs)),
            unboxed(self.checked_type(rhs)),
        ) else {
            return Ok(None);
        };
        if left != right {
            return Ok(None);
        }
        // An address the platform stdlib's pointer class wraps is the whole of its value: its
        // `equals` is `areEqualByValue`, which is the word comparison, and the address is never a
        // heap object a call could be dispatched on.
        let address = krusty::backend::address_carriers::is_declared_address_class(
            self.file.classifiers,
            left,
        );
        if !address && self.declares_its_own_equals(left) {
            return Ok(None);
        }
        let class = Ty::obj_name(left);
        let Some(lhs) = self.coerce(lhs, class)? else {
            return Ok(Some(None));
        };
        let Some(rhs) = self.coerce(rhs, class)? else {
            return Ok(Some(None));
        };
        if self.terminated {
            return Ok(Some(None));
        }
        let equal = if address {
            self.builder.ins().icmp(IntCC::Equal, lhs, rhs)
        } else {
            self.values_equal(lhs, rhs, class)?
        };
        Ok(Some(Some(if op == IrBinOp::Ne {
            let one = self.builder.ins().iconst(types::I8, 1);
            self.builder.ins().bxor(equal, one)
        } else {
            equal
        })))
    }

    fn primitive_equality(
        &mut self,
        op: IrBinOp,
        lhs: u32,
        rhs: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let lhs_physical = self.physical_type(lhs);
        let rhs_physical = self.physical_type(rhs);
        // EqualityMode::Primitive is a checked semantic decision. A generic member may still hand
        // its value back through a reference slot (`Pair<Int, _>.first: T`), while the selected
        // call's logical result records that the value is an Int. Keep both facts: the physical
        // type says whether to unbox, and the logical type says which scalar is inside. Treating
        // the physical slot as the semantic type either declines here or compares two pointers.
        let lhs_scalar = self.scalar_operand_type(lhs);
        let rhs_scalar = self.scalar_operand_type(rhs);
        let Some(left) = self.expression(lhs)? else {
            return Err("a `Unit` primitive-equality operand".into());
        };
        let Some(right) = self.expression(rhs)? else {
            return Err("a `Unit` primitive-equality operand".into());
        };
        if self.terminated {
            return Ok(None);
        }
        let (left, right, _ty, signed, floating) = self.unify_scalars(
            left,
            lhs_physical,
            lhs_scalar,
            right,
            rhs_physical,
            rhs_scalar,
        )?;
        Ok(Some(if floating {
            let condition = float_comparison(op).expect("primitive equality");
            self.builder.ins().fcmp(condition, left, right)
        } else {
            let condition = comparison(op, signed).expect("primitive equality");
            self.builder.ins().icmp(condition, left, right)
        }))
    }

    /// Convert a scalar between carriers, as Kotlin's `toInt()`/`toFloat()`/`toChar()` family and
    /// its widening conversions do: integers extend by the source's signedness or truncate;
    /// integer to float rounds; float to integer SATURATES with `NaN` to zero (`fcvt_to_sint_sat`
    /// is exactly Kotlin's rule, where the machine's plain conversion would trap or produce the
    /// indefinite value); a narrower integer target goes through `Int` first, as `Double.toByte()`
    /// is defined to.
    pub(super) fn resize(&mut self, value: Value, from: Type, signed: bool, to: Type) -> Value {
        if from == to {
            return value;
        }
        match (from.is_float(), to.is_float()) {
            (false, false) => {
                if from.bits() < to.bits() {
                    if signed {
                        self.builder.ins().sextend(to, value)
                    } else {
                        self.builder.ins().uextend(to, value)
                    }
                } else {
                    self.builder.ins().ireduce(to, value)
                }
            }
            (false, true) => {
                if signed {
                    self.builder.ins().fcvt_from_sint(to, value)
                } else {
                    self.builder.ins().fcvt_from_uint(to, value)
                }
            }
            (true, false) => {
                let wide = if to.bits() > 32 {
                    types::I64
                } else {
                    types::I32
                };
                let integer = self.builder.ins().fcvt_to_sint_sat(wide, value);
                if wide == to {
                    integer
                } else {
                    self.builder.ins().ireduce(to, integer)
                }
            }
            (true, true) => {
                if to.bits() > from.bits() {
                    self.builder.ins().fpromote(to, value)
                } else {
                    self.builder.ins().fdemote(to, value)
                }
            }
        }
    }

    /// An operator's operand as the primitive it is: a reference-carried one is a box, opened to
    /// the type its own bound names.
    fn scalar_operand_type(&self, id: u32) -> Option<Ty> {
        self.checked_type(id).and_then(scalar_bound)
    }

    fn unboxed_operand(
        &mut self,
        value: Value,
        physical: Option<Ty>,
        scalar: Option<Ty>,
    ) -> Result<Value, Unsupported> {
        let Some(physical) = physical else {
            return Ok(value);
        };
        if self.carrier(physical) != Carrier::Ref {
            return Ok(value);
        }
        let Some(scalar) = scalar else {
            return Err("an operator on a reference operand".into());
        };
        Ok(self
            .convert(value, Some(any()), scalar)?
            .expect("a scalar target yields a value"))
    }

    /// Two scalar operands brought to one width, as Kotlin's operator overloads do (`Byte + Int`
    /// is `Int + Int`). Returns the values, their common type, whether comparisons are signed, and
    /// whether their checked scalar type is floating-point.
    fn unify(
        &mut self,
        lhs: Value,
        lhs_physical: Option<Ty>,
        lhs_scalar: Option<Ty>,
        rhs: Value,
        rhs_physical: Option<Ty>,
        rhs_scalar: Option<Ty>,
    ) -> Result<(Value, Value, Type, bool, bool), Unsupported> {
        self.unify_scalars(lhs, lhs_physical, lhs_scalar, rhs, rhs_physical, rhs_scalar)
    }

    fn unify_scalars(
        &mut self,
        lhs: Value,
        lhs_physical: Option<Ty>,
        lhs_scalar: Option<Ty>,
        rhs: Value,
        rhs_physical: Option<Ty>,
        rhs_scalar: Option<Ty>,
    ) -> Result<(Value, Value, Type, bool, bool), Unsupported> {
        // Kotlin's arithmetic and comparison operators are the PRIMITIVE ones, so an operand whose
        // type carries as a reference here is a boxed primitive: a value of a generic type whose
        // bound is a number, which the JVM boxes for the same reason. It has to be unboxed before
        // either side's machine type means anything — this function unifies by machine type, and a
        // pointer and an `Int` unify into pointer arithmetic that reads like an answer and is not
        // one.
        let (Some(lhs_scalar), Some(rhs_scalar)) = (lhs_scalar, rhs_scalar) else {
            return Err("an operator whose checked operand names no scalar type".into());
        };
        let lhs = self.unboxed_operand(lhs, lhs_physical, Some(lhs_scalar))?;
        let rhs = self.unboxed_operand(rhs, rhs_physical, Some(rhs_scalar))?;
        let left = self.builder.func.dfg.value_type(lhs);
        let right = self.builder.func.dfg.value_type(rhs);
        let lhs_floating = matches!(lhs_scalar, Ty::Float | Ty::Double);
        let rhs_floating = matches!(rhs_scalar, Ty::Float | Ty::Double);
        if lhs_floating != rhs_floating {
            return Err("an operator mixing integer and floating-point operands".into());
        }
        // `Char` and the four unsigned integers widen by zero-extension; everything else by sign.
        let signed_of = |ty: Ty| !matches!(ty, Ty::Char) && !ty.non_null().is_unsigned();
        let width = if left.bits() >= right.bits() {
            left
        } else {
            right
        };
        let lhs = self.resize(lhs, left, signed_of(lhs_scalar), width);
        let rhs = self.resize(rhs, right, signed_of(rhs_scalar), width);
        // `Char` compares unsigned only against another `Char`: widened to `Int` it is a
        // non-negative `Int` and a signed comparison is the same thing. An UNSIGNED integer
        // compares unsigned at its own width, where the difference is the whole point — the top bit
        // is a value there and a sign everywhere else.
        let unsigned = |ty: Ty| ty.non_null().is_unsigned();
        let both_chars = matches!(lhs_scalar, Ty::Char) && matches!(rhs_scalar, Ty::Char);
        let signed = !(both_chars || unsigned(lhs_scalar) || unsigned(rhs_scalar));
        Ok((lhs, rhs, width, signed, lhs_floating))
    }

    /// `==` and `!=` between two floating-point operands where at least one arrived BOXED.
    ///
    /// Kotlin's `ProperIeee754Comparisons` compares by IEEE rules whenever both static types are
    /// the floating-point type itself — through a type parameter bounded by it and through its
    /// nullable form — so `NaN == NaN` is false and `0.0 == -0.0` is true. `kt_equals` answers the
    /// TOTAL order instead, where those two verdicts are reversed; it becomes the right answer only
    /// once an operand widens to something like `Any`, which is why this cannot go there.
    ///
    /// `null` is not a floating-point value and never reaches the comparison: a reference operand
    /// is checked first, and a null equals only another null. A scalar operand cannot be null and
    /// is asked nothing.
    pub(super) fn ieee_equality(
        &mut self,
        op: IrBinOp,
        lhs: u32,
        rhs: u32,
    ) -> Result<Option<Value>, Unsupported> {
        // The checked type each side unboxes to must be floating-point. Kotlin does not compare a
        // `Double` with a `Float` through `==`, so two different widths here are a shape this has
        // no rule for rather than a conversion.
        let left_physical = self.physical_type(lhs);
        let right_physical = self.physical_type(rhs);
        let (Some(left_ty), Some(right_ty)) =
            (self.scalar_operand_type(lhs), self.scalar_operand_type(rhs))
        else {
            return Err("an IEEE comparison whose operand names no floating-point type".into());
        };
        if !matches!(left_ty, Ty::Float | Ty::Double) || !matches!(right_ty, Ty::Float | Ty::Double)
        {
            return Err("an IEEE comparison whose operand is not floating-point".into());
        }
        if left_ty != right_ty {
            return Err("an IEEE comparison between two floating-point widths".into());
        }
        let Some(left) = self.expression(lhs)? else {
            return Err("a `Unit` operand".into());
        };
        let Some(right) = self.expression(rhs)? else {
            return Err("a `Unit` operand".into());
        };
        if self.terminated {
            return Ok(None);
        }

        let merge = self.builder.create_block();
        self.builder.append_block_param(merge, types::I8);
        let compare = self.builder.create_block();
        let absent = self.builder.create_block();

        let left_null = self.is_null_operand(left, left_physical);
        let right_null = self.is_null_operand(right, right_physical);
        let either = self.builder.ins().bor(left_null, right_null);
        self.builder.ins().brif(either, absent, &[], compare, &[]);

        self.continue_in(absent);
        self.builder.seal_block(absent);
        let both = self.builder.ins().band(left_null, right_null);
        self.builder.ins().jump(merge, &[BlockArg::Value(both)]);

        self.continue_in(compare);
        self.builder.seal_block(compare);
        let left = self
            .convert(left, left_physical, left_ty)?
            .expect("a floating-point target yields a value");
        let right = self
            .convert(right, right_physical, right_ty)?
            .expect("a floating-point target yields a value");
        let equal = self.builder.ins().fcmp(FloatCC::Equal, left, right);
        self.builder.ins().jump(merge, &[BlockArg::Value(equal)]);

        self.continue_in(merge);
        self.builder.seal_block(merge);
        let answer = self.builder.block_params(merge)[0];
        Ok(Some(if op == IrBinOp::Ne {
            let one = self.builder.ins().iconst(types::I8, 1);
            self.builder.ins().bxor(answer, one)
        } else {
            answer
        }))
    }

    /// An operand of `x == null`, as the reference the identity test reads: a nullable value class
    /// carried as its (reference) value is that value, whose `null` is the class's own; any other
    /// operand is the reference it is.
    fn null_tested_operand(
        &mut self,
        operand: u32,
        checked: Option<Ty>,
    ) -> Result<Value, Unsupported> {
        let carried_as_its_value = checked.is_some_and(|ty| {
            ty.is_nullable()
                && self.file.values.unboxed(ty).is_some()
                && self.carrier(self.file.values.project(ty)) == Carrier::Ref
        });
        if !carried_as_its_value {
            return self.reference(operand);
        }
        Ok(match self.expression(operand)? {
            Some(value) => value,
            None => self.builder.ins().iconst(types::I64, 0),
        })
    }

    /// Whether an operand is `null`, as a `Boolean`. A scalar one never is, and says so with a
    /// constant rather than a comparison against a pointer it is not.
    fn is_null_operand(&mut self, value: Value, ty: Option<Ty>) -> Value {
        if ty.map(|ty| self.carrier(ty)) != Some(Carrier::Ref) {
            return self.builder.ins().iconst(types::I8, 0);
        }
        let zero = self.builder.ins().iconst(types::I64, 0);
        self.builder.ins().icmp(IntCC::Equal, value, zero)
    }

    pub(super) fn primitive_binary(
        &mut self,
        id: u32,
        operation: IrExpr,
    ) -> Result<Option<Value>, Unsupported> {
        let IrExpr::PrimitiveBinOp {
            op,
            lhs,
            rhs,
            zero_divisor,
            ..
        } = operation
        else {
            unreachable!("primitive binary operations are dispatched by their expression kind");
        };
        self.binary(id, op, lhs, rhs, zero_divisor)
    }

    /// A relational operator on two built-in signed integers or floating-point numbers, as the one
    /// comparison it stands for. `None` when the operands are anything else, which keeps the
    /// three-way call: an unsigned value orders by different bits than the signed carrier it
    /// shares, and `Char` and `Boolean` orderings are declared calls, not comparison instructions.
    fn direct_relational(
        &mut self,
        direct: krusty::ir::DirectPrimitiveCompare,
    ) -> Result<Option<Option<Value>>, Unsupported> {
        if !matches!(
            direct.operand,
            Ty::Byte | Ty::Short | Ty::Int | Ty::Long | Ty::Float | Ty::Double
        ) || self
            .checked_type(direct.receiver)
            .map(Ty::non_null)
            .is_some_and(|ty| ty.is_unsigned())
        {
            return Ok(None);
        }
        let left = self.coerce(direct.receiver, direct.operand)?;
        let right = self.coerce(direct.argument, direct.operand)?;
        if self.terminated {
            return Ok(Some(None));
        }
        let (Some(left), Some(right)) = (left, right) else {
            return Err("a relational operator on `Unit`".into());
        };
        let value = if matches!(direct.operand, Ty::Float | Ty::Double) {
            let condition = float_comparison(direct.op).expect("a relational operator");
            self.builder.ins().fcmp(condition, left, right)
        } else {
            let condition = comparison(direct.op, true).expect("a relational operator");
            self.builder.ins().icmp(condition, left, right)
        };
        Ok(Some(Some(value)))
    }

    /// The scalars two locals' boxes hold, when the identity test of the boxes is the test of the
    /// scalars. kotlinc-native 2.4.21 folds `a === b` that way where both operands are locals
    /// holding a box it knows the scalar of (a box made from one, or unboxed into one), and a box
    /// that came out of a call, a field or a cast is not folded; 2.5.0 does not fold
    /// (`Quirk::NativeBoxedLocalsAreIdenticalByValue`). A floating-point scalar is folded only
    /// when both boxes hold the same value of this body, which has no NaN or signed-zero question.
    fn boxed_locals_payloads(
        &mut self,
        lhs: u32,
        rhs: u32,
        left: Value,
        right: Value,
    ) -> Option<(Value, Value)> {
        if !self
            .file
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::NativeBoxedLocalsAreIdenticalByValue)
            || !self.reads_a_local(lhs)
            || !self.reads_a_local(rhs)
        {
            return None;
        }
        let &(left_scalar, left_ty) = self.box_payload.get(&self.object_root(left))?;
        let &(right_scalar, right_ty) = self.box_payload.get(&self.object_root(right))?;
        if left_ty != right_ty {
            return None;
        }
        if matches!(left_ty, Ty::Float | Ty::Double) {
            if left_scalar != right_scalar {
                return None;
            }
            let same = self.builder.ins().iconst(types::I8, 0);
            return Some((same, same));
        }
        Some((left_scalar, right_scalar))
    }

    /// Whether `expr` is a read of a local, under the representation coercions a smart cast adds.
    fn reads_a_local(&self, mut expr: u32) -> bool {
        while let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.file.ir.expr(expr)
        {
            expr = *arg;
        }
        matches!(self.file.ir.expr(expr), IrExpr::GetValue(_))
    }

    /// A built-in binary operator, with Kotlin's semantics where the machine's differ.
    pub(super) fn binary(
        &mut self,
        id: u32,
        op: IrBinOp,
        lhs: u32,
        rhs: u32,
        zero_divisor: Option<krusty::ir::ZeroDivisorCheck>,
    ) -> Result<Option<Value>, Unsupported> {
        // `a < b` arrives as the three-way `compareTo` of its operands tested against zero. The test
        // is the whole question, so it is asked of the operands directly, with no helper call
        // between them and no `-1`, `0` or `1` made only to be compared.
        if let Some(direct) = krusty::ir::direct_primitive_compare(
            self.file.ir,
            |expr| self.checked_type(expr).unwrap_or(Ty::Int),
            op,
            lhs,
            rhs,
        ) {
            if let Some(value) = self.direct_relational(direct)? {
                return Ok(value);
            }
        }
        let lhs_physical = self.physical_type(lhs);
        let rhs_physical = self.physical_type(rhs);
        let lhs_checked = self.checked_type(lhs);
        let rhs_checked = self.checked_type(rhs);
        let lhs_scalar = lhs_checked.and_then(scalar_bound);
        let rhs_scalar = rhs_checked.and_then(scalar_bound);

        if matches!(op, IrBinOp::Eq | IrBinOp::Ne) {
            if let Some(equal) = self.value_class_equality(op, lhs, rhs)? {
                return Ok(equal);
            }
            let against_null = matches!(self.file.ir.expr(lhs), IrExpr::Const(IrConst::Null))
                || matches!(self.file.ir.expr(rhs), IrExpr::Const(IrConst::Null));
            // `Unit` counts as a reference here: it is a VALUE in Kotlin, the runtime owns the one
            // instance of it, and `reference` materializes that singleton for an operand that
            // produces no machine value. `println("x") == Unit` is true, and comparing the two
            // through the ordinary reference path is what says so.
            let reference_operand = |ty: Option<Ty>| {
                matches!(
                    ty.map(|ty| self.carrier(ty)),
                    Some(Carrier::Ref | Carrier::Void)
                )
            };
            // A value class answering `equals` itself is asked through its box, whatever it holds.
            let own_equals = [lhs_checked, rhs_checked]
                .into_iter()
                .filter_map(|ty| ty.and_then(|ty| self.file.values.unboxed(ty)))
                .any(|class| self.declares_its_own_equals(class));
            let on_references =
                reference_operand(lhs_physical) || reference_operand(rhs_physical) || own_equals;
            if against_null {
                // `x == null` is `x === null` in Kotlin: no `equals` is ever called. A `V?` that
                // is carried as its value has the value's own `null` for the absent one, so the
                // test reads that value as it is: boxing it first would need a layout of `V` that
                // a class carried as an address, such as `CPointer`, does not have.
                let left = self.null_tested_operand(lhs, lhs_checked)?;
                let right = self.null_tested_operand(rhs, rhs_checked)?;
                let condition = comparison(op, true).expect("equality");
                return Ok(Some(self.builder.ins().icmp(condition, left, right)));
            }
            // A function value is compared like any other reference: through `kt_equals` below,
            // which dispatches `equals` on the receiver's own table. The TABLE is what makes that
            // right, rather than anything this site can see. A callable reference carries
            // `kt_reference_equals`, keyed by the declaration it names and the receiver it binds,
            // so `Foo::bar == Foo::bar` is true though the two are different objects. A property
            // reference carries its own, comparing the type — one per property — and the bound
            // receivers. A lambda carries `kotlin.Any`'s, which is the identity Kotlin gives one.
            //
            // This site used to decline instead, because the static type does not say WHICH of the
            // three produced the value. It does not have to: the object does, at run time.
            // An IEEE comparison where an operand arrived BOXED. Kotlin's
            // `ProperIeee754Comparisons` compares two floating-point operands by IEEE rules — so
            // `NaN == NaN` is false — whenever both static types are the floating-point type
            // itself, INCLUDING through a type parameter bounded by it (`fun <T : Double> f(d:
            // Double, v: T) { d == v }`) and through its nullable form. `kt_equals` is the total
            // order instead, where `NaN` equals `NaN`, and that is the right answer only once an
            // operand widens to something like `Any`.
            //
            // The difference is invisible for two unboxed operands, which take the scalar path
            // below and already compare by IEEE. It shows exactly here, where one side is a
            // reference and the rule still applies, so the box is opened and the comparison made
            // on the numbers themselves.
            if on_references
                && [lhs_checked, rhs_checked]
                    .iter()
                    .all(|ty| ty.is_some_and(is_ieee_operand))
            {
                return self.ieee_equality(op, lhs, rhs);
            }
            if on_references {
                // Kotlin's `==` on references is `equals`, dispatched through the receiver's
                // vtable and null-safe in Kotlin's sense (`null` equals only `null`) — which is
                // exactly what `kt_equals` is. A scalar on either side boxes, because `any == 5`
                // means `any?.equals(5)` there too.
                let left = self.reference(lhs)?;
                let right = self.reference(rhs)?;
                if self.terminated {
                    return Ok(None);
                }
                let equal = self
                    .runtime_call("kt_equals", &[any(), any()], Ty::Boolean, &[left, right])?
                    .expect("`kt_equals` returns a Boolean");
                return Ok(Some(if op == IrBinOp::Ne {
                    let one = self.builder.ins().iconst(types::I8, 1);
                    self.builder.ins().bxor(equal, one)
                } else {
                    equal
                }));
            }
            if lhs_checked.is_none() && rhs_checked.is_none() {
                // Neither a known scalar nor a known reference: either equality would be a guess.
                return Err("an equality on an undetermined operand type".into());
            }
        }
        if matches!(op, IrBinOp::RefEq | IrBinOp::RefNe) {
            // `===` between two values of a primitive type compares the VALUES (Kotlin: identity
            // equality on primitives is `==`, with a deprecation warning); boxing each side and
            // comparing the boxes' addresses would say `0L !== 0L`. Floating-point identity has
            // its own rules (`-0.0`, `NaN`) that nothing here implements yet, so it is declined.
            // Identity is value equality only when each CHECKED type is itself a non-null
            // primitive. A nullable primitive or a type parameter is a reference identity even
            // though its bound names a scalar; conversely, a substituted `Pair<Int>.first` can
            // arrive through a reference while its checked `Int` still selects value identity.
            let both_scalars =
                matches!(lhs_checked.map(machine_carrier), Some(Carrier::Scalar(..)))
                    && matches!(rhs_checked.map(machine_carrier), Some(Carrier::Scalar(..)));
            if both_scalars {
                let Some(left) = self.expression(lhs)? else {
                    return Err("a `Unit` operand".into());
                };
                let Some(right) = self.expression(rhs)? else {
                    return Err("a `Unit` operand".into());
                };
                if self.terminated {
                    return Ok(None);
                }
                let (left, right, _ty, _, floating) = self.unify(
                    left,
                    lhs_physical,
                    lhs_scalar,
                    right,
                    rhs_physical,
                    rhs_scalar,
                )?;
                // On FLOATING-POINT values it is the machine's comparison, not a bit comparison.
                // `===` between primitives is Kotlin's `==` — that is the whole of what the
                // deprecation warning says about it — so it carries IEEE's answers with it: `NaN`
                // is identical to nothing, itself included, and `-0.0` is identical to `0.0`. A bit
                // comparison would answer the opposite of both.
                if floating {
                    let condition = float_comparison(match op {
                        IrBinOp::RefEq => IrBinOp::Eq,
                        _ => IrBinOp::Ne,
                    })
                    .expect("an equality");
                    return Ok(Some(self.builder.ins().fcmp(condition, left, right)));
                }
                let condition = comparison(op, true).expect("identity");
                return Ok(Some(self.builder.ins().icmp(condition, left, right)));
            }
            let left = self.reference(lhs)?;
            let right = self.reference(rhs)?;
            let condition = comparison(op, true).expect("identity");
            if let Some((left, right)) = self.boxed_locals_payloads(lhs, rhs, left, right) {
                return Ok(Some(self.builder.ins().icmp(condition, left, right)));
            }
            return Ok(Some(self.builder.ins().icmp(condition, left, right)));
        }

        let Some(left) = self.expression(lhs)? else {
            return Err("a `Unit` operand".into());
        };
        let Some(right) = self.expression(rhs)? else {
            return Err("a `Unit` operand".into());
        };
        if self.terminated {
            return Ok(None);
        }

        // Shifts take an `Int` count whatever the left operand's width; Cranelift masks the count
        // to the operand width, which is exactly Kotlin's rule (`1 shl 32 == 1`).
        if matches!(op, IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ushr) {
            let Some(lhs_scalar) = lhs_scalar else {
                return Err("a shift whose checked operand names no scalar type".into());
            };
            let Some(rhs_scalar) = rhs_scalar else {
                return Err("a shift whose checked count names no scalar type".into());
            };
            if matches!(lhs_scalar, Ty::Float | Ty::Double) {
                return Err("a shift of a floating-point operand".into());
            }
            let left = self.unboxed_operand(left, lhs_physical, Some(lhs_scalar))?;
            let right = self.unboxed_operand(right, rhs_physical, Some(rhs_scalar))?;
            let left = self.widen_narrow_integer(left, Some(lhs_scalar));
            return Ok(Some(match op {
                IrBinOp::Shl => self.builder.ins().ishl(left, right),
                IrBinOp::Shr => self.builder.ins().sshr(left, right),
                _ => self.builder.ins().ushr(left, right),
            }));
        }

        let (left, right, ty, signed, floating) = self.unify(
            left,
            lhs_physical,
            lhs_scalar,
            right,
            rhs_physical,
            rhs_scalar,
        )?;
        if floating {
            return Ok(Some(match op {
                IrBinOp::Add => self.builder.ins().fadd(left, right),
                IrBinOp::Sub => self.builder.ins().fsub(left, right),
                IrBinOp::Mul => self.builder.ins().fmul(left, right),
                IrBinOp::Div => self.builder.ins().fdiv(left, right),
                // No instruction: `%` on floating point is IEEE's remainder truncated toward
                // zero, which the runtime computes exactly on the significands.
                IrBinOp::Rem => {
                    let suffix = if ty == types::F32 { "float" } else { "double" };
                    let operand = if ty == types::F32 {
                        Ty::Float
                    } else {
                        Ty::Double
                    };
                    let Some(value) = self.runtime_call(
                        &format!("kt_rem_{suffix}"),
                        &[operand, operand],
                        operand,
                        &[left, right],
                    )?
                    else {
                        return Err("a `%` on floating point that yields no value".into());
                    };
                    value
                }
                IrBinOp::Lt
                | IrBinOp::Le
                | IrBinOp::Gt
                | IrBinOp::Ge
                | IrBinOp::Eq
                | IrBinOp::Ne => {
                    let condition = float_comparison(op).expect("comparison");
                    self.builder.ins().fcmp(condition, left, right)
                }
                other => return Err(declined!("`{other:?}` on floating-point operands")),
            }));
        }

        // Arithmetic on the narrow types is `Int` arithmetic; `Boolean` is not narrow arithmetic.
        let arithmetic = !matches!(
            op,
            IrBinOp::Lt
                | IrBinOp::Le
                | IrBinOp::Gt
                | IrBinOp::Ge
                | IrBinOp::Eq
                | IrBinOp::Ne
                | IrBinOp::And
                | IrBinOp::Or
        );
        let (left, right, ty) = if arithmetic && ty.bits() < 32 && lhs_scalar != Some(Ty::Boolean) {
            (
                self.widen_narrow_integer(left, lhs_scalar),
                self.widen_narrow_integer(right, rhs_scalar),
                types::I32,
            )
        } else {
            (left, right, ty)
        };

        // The selected operator's result can be narrower than the width the arithmetic ran at:
        // `Char.plus(Int): Char` is computed at `Int` and narrowed back, the same `i2c` kotlinc
        // emits after the `iadd`. Everything else keeps the width it was computed at.
        let narrow_to = if arithmetic {
            self.narrower_result(id, ty)?
        } else {
            None
        };

        let value = match op {
            // `iadd`/`isub`/`imul` wrap, which is Kotlin's rule; there is nothing to guard.
            IrBinOp::Add => self.builder.ins().iadd(left, right),
            IrBinOp::Sub => self.builder.ins().isub(left, right),
            IrBinOp::Mul => self.builder.ins().imul(left, right),
            // The recorded divisor guard handles the exception. The representation helper
            // handles `MIN_VALUE / -1` without reaching C's undefined overflow.
            IrBinOp::Div | IrBinOp::Rem => {
                let check = zero_divisor.ok_or("an integral operator without its divisor check")?;
                self.emit_zero_divisor_check(right, check)?;
                let (name, kotlin) = if ty == types::I64 {
                    ("long", Ty::Long)
                } else {
                    ("int", Ty::Int)
                };
                let helper = if op == IrBinOp::Div { "div" } else { "rem" };
                let result = self.runtime_call(
                    &format!("kt_{helper}_{name}_nonzero"),
                    &[kotlin, kotlin],
                    kotlin,
                    &[left, right],
                )?;
                result.expect("division returns a value")
            }
            IrBinOp::BitAnd | IrBinOp::And => self.builder.ins().band(left, right),
            IrBinOp::BitOr | IrBinOp::Or => self.builder.ins().bor(left, right),
            IrBinOp::BitXor => self.builder.ins().bxor(left, right),
            IrBinOp::Lt | IrBinOp::Le | IrBinOp::Gt | IrBinOp::Ge | IrBinOp::Eq | IrBinOp::Ne => {
                let condition = comparison(op, signed).expect("comparison");
                self.builder.ins().icmp(condition, left, right)
            }
            IrBinOp::RefEq | IrBinOp::RefNe | IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ushr => {
                unreachable!("handled above")
            }
        };
        Ok(Some(match narrow_to {
            Some(result) => self.builder.ins().ireduce(result, value),
            None => value,
        }))
    }

    /// The machine type of an arithmetic operator's recorded result, when it is narrower than the
    /// integer width `computed` the operation ran at. The result type is the selected operator's,
    /// which common lowering records for every arithmetic node; this only chooses the narrowing.
    fn narrower_result(&self, id: u32, computed: Type) -> Result<Option<Type>, Unsupported> {
        let Some(result) = self.file.ir.checked_type(id) else {
            return Err("an arithmetic operator without its selected result type".into());
        };
        Ok(self
            .carrier(result.non_null())
            .clif()
            .filter(|clif| !clif.is_float() && clif.bits() < computed.bits()))
    }

    /// `Byte`/`Short`/`Char` operands of arithmetic become `Int`, as Kotlin's operators declare.
    fn widen_narrow_integer(&mut self, value: Value, ty: Option<Ty>) -> Value {
        let from = self.builder.func.dfg.value_type(value);
        if from.is_float() || from.bits() >= 32 {
            return value;
        }
        self.resize(value, from, !matches!(ty, Some(Ty::Char)), types::I32)
    }

    /// Unary minus. `-Int.MIN_VALUE` is `Int.MIN_VALUE` in Kotlin, and `ineg` wraps the same way.
    pub(super) fn negate(&mut self, operand: u32, ty: Ty) -> Result<Option<Value>, Unsupported> {
        let Some(value) = self.coerce(operand, ty)? else {
            return Err("a negation of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        Ok(Some(
            if self.carrier(ty).clif().is_some_and(Type::is_float) {
                self.builder.ins().fneg(value)
            } else {
                self.builder.ins().ineg(value)
            },
        ))
    }

    /// `isNaN`, `isInfinite`, `isFinite` — each one comparison on the unboxed value.
    ///
    /// `NaN` is the only value not equal to itself, and `|x| < +infinity` is false for both an
    /// infinity and a `NaN`, which is exactly what "finite" excludes. Neither needs a bit pattern
    /// written down here.
    pub(super) fn float_predicate(
        &mut self,
        predicate: super::super::super::intrinsics::FloatPredicate,
        receiver: u32,
    ) -> Result<Option<Value>, Unsupported> {
        use super::super::super::intrinsics::FloatPredicate;
        let ty = match self.checked_type(receiver).map(Ty::non_null) {
            Some(Ty::Double) => Ty::Double,
            Some(Ty::Float) => Ty::Float,
            _ => return Err("a floating-point question about a value of another type".into()),
        };
        let Some(value) = self.coerce(receiver, ty)? else {
            return Err("a floating-point question about `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        Ok(Some(match predicate {
            FloatPredicate::IsNaN => self.builder.ins().fcmp(FloatCC::NotEqual, value, value),
            other => {
                let magnitude = self.builder.ins().fabs(value);
                let infinity = if ty == Ty::Float {
                    self.builder.ins().f32const(f32::INFINITY)
                } else {
                    self.builder.ins().f64const(f64::INFINITY)
                };
                let condition = if other == FloatPredicate::IsFinite {
                    FloatCC::LessThan
                } else {
                    FloatCC::Equal
                };
                self.builder.ins().fcmp(condition, magnitude, infinity)
            }
        }))
    }
}

impl BodyLowering<'_, '_, '_> {
    /// Whether a value class of this file declares its own `equals`. The one it generates compares
    /// the values themselves, which `==` does directly.
    fn declares_its_own_equals(&self, classifier: TypeName) -> bool {
        self.file
            .ir
            .any_member_overrides(classifier)
            .values()
            .any(|member| *member == krusty::ir::IrValueClassAnyMember::Equals)
    }
}

pub(super) fn scalar_bound(ty: Ty) -> Option<Ty> {
    let mut at = ty.non_null();
    for _ in 0..16 {
        // The MACHINE rule, not the projected one: a value class is no operand of a built-in
        // operator, whatever it wraps.
        if machine_carrier(at) != Carrier::Ref {
            return Some(at);
        }
        match at.kind() {
            TyKind::TyParam(_, bound) => at = bound.non_null(),
            _ => return None,
        }
    }
    None
}

/// Whether a type is one Kotlin compares by IEEE rules under `ProperIeee754Comparisons`: the
/// floating-point type itself, at either nullability and through a type parameter bounded by it.
///
/// A supertype is NOT one — `Any` holding a `Double` compares by `equals`, which is the total
/// order — so the bound is followed only while it stays floating-point.
fn is_ieee_operand(ty: Ty) -> bool {
    match ty.kind() {
        TyKind::DOUBLE | TyKind::FLOAT => true,
        TyKind::Nullable(inner) | TyKind::PlatformNullable(inner) => is_ieee_operand(inner),
        TyKind::TyParam(_, bound) => is_ieee_operand(bound),
        _ => false,
    }
}

/// The integer condition for a Kotlin comparison operator.
fn comparison(op: IrBinOp, signed: bool) -> Option<IntCC> {
    Some(match (op, signed) {
        (IrBinOp::Eq | IrBinOp::RefEq, _) => IntCC::Equal,
        (IrBinOp::Ne | IrBinOp::RefNe, _) => IntCC::NotEqual,
        (IrBinOp::Lt, true) => IntCC::SignedLessThan,
        (IrBinOp::Le, true) => IntCC::SignedLessThanOrEqual,
        (IrBinOp::Gt, true) => IntCC::SignedGreaterThan,
        (IrBinOp::Ge, true) => IntCC::SignedGreaterThanOrEqual,
        (IrBinOp::Lt, false) => IntCC::UnsignedLessThan,
        (IrBinOp::Le, false) => IntCC::UnsignedLessThanOrEqual,
        (IrBinOp::Gt, false) => IntCC::UnsignedGreaterThan,
        (IrBinOp::Ge, false) => IntCC::UnsignedGreaterThanOrEqual,
        _ => return None,
    })
}

/// The floating-point condition for a Kotlin comparison: ordered for `<`/`<=`/`>`/`>=`/`==` (any
/// NaN makes them false) and unordered for `!=` (`NaN != NaN` is true), as IEEE and Kotlin agree.
fn float_comparison(op: IrBinOp) -> Option<FloatCC> {
    Some(match op {
        IrBinOp::Eq => FloatCC::Equal,
        IrBinOp::Ne => FloatCC::NotEqual,
        IrBinOp::Lt => FloatCC::LessThan,
        IrBinOp::Le => FloatCC::LessThanOrEqual,
        IrBinOp::Gt => FloatCC::GreaterThan,
        IrBinOp::Ge => FloatCC::GreaterThanOrEqual,
        _ => return None,
    })
}

impl BodyLowering<'_, '_, '_> {
    /// One of `kotlin.experimental`'s bit operations on a `Byte` or a `Short`.
    ///
    /// Nothing is called: the answer is the machine's, at the receiver's own width, and Kotlin's
    /// own `Int` and `Long` members of the same four names are realized the same way a few lines
    /// up. What separates them is where the library put the declaration, not what it means.
    ///
    /// The width comes from the RESULT rather than from the receiver: `Byte.and(Byte)` answers a
    /// `Byte`, so the declaration already states the width all three operands share, and reading
    /// it there needs no guess about what the receiver arrived carried as.
    pub(super) fn experimental_bitwise(
        &mut self,
        op: super::super::super::intrinsics::BitwiseOp,
        receiver: u32,
        args: &[u32],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        use super::super::super::intrinsics::BitwiseOp;
        let operand = ret.non_null();
        if !matches!(operand, Ty::Byte | Ty::Short) {
            return Err(declined!(
                "a `kotlin.experimental` bit operation answering `{operand:?}`"
            ));
        }
        let Some(left) = self.coerce(receiver, operand)? else {
            return Err("a `Unit` receiver for a bit operation".into());
        };
        let right = match args {
            [] => None,
            [argument] => match self.coerce(*argument, operand)? {
                Some(value) => Some(value),
                None => return Err("a `Unit` operand for a bit operation".into()),
            },
            _ => return Err("a bit operation with more than one operand".into()),
        };
        if self.terminated {
            return Ok(None);
        }
        let produced = match (op, right) {
            (BitwiseOp::And, Some(right)) => self.builder.ins().band(left, right),
            (BitwiseOp::Or, Some(right)) => self.builder.ins().bor(left, right),
            (BitwiseOp::Xor, Some(right)) => self.builder.ins().bxor(left, right),
            (BitwiseOp::Inv, None) => self.builder.ins().bnot(left),
            _ => return Err("a bit operation of the wrong arity".into()),
        };
        self.convert(produced, Some(operand), ret)
    }
}

impl BodyLowering<'_, '_, '_> {
    /// `!b`, with the operand read at its own width rather than through a box.
    pub(super) fn boolean_not(
        &mut self,
        receiver: u32,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(value) = self.coerce(receiver, Ty::Boolean)? else {
            return Err("a `Unit` operand of `Boolean.not`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        let negated = self.builder.ins().bxor_imm_u(value, 1);
        self.convert(negated, Some(Ty::Boolean), ret)
    }
}
