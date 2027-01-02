//! Stable source distinctions retained beside otherwise-generic expression nodes.

/// Which declaration a checked enum `valueOf` operation selected. Both name the same lookup by
/// entry name; they are different declarations, and only one of them is `inline`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnumValueOfDeclaration {
    /// The classifier's own implicit member — `E.valueOf(name)`.
    Member,
    /// The standard library's top-level `enumValueOf<E>(name)`, whose body expands at the call.
    StandardLibraryTopLevel,
}

/// One step of how a source string concatenation was written, over the parts of the
/// [`super::IrExpr::StringConcat`] that realizes it. kotlinc's IR keeps this shape and flattens
/// the concatenation only after serialization. The steps are in postfix order: each operation
/// takes the values the steps before it produced.
#[derive(Clone, Debug, PartialEq)]
pub enum IrConcatStep {
    /// The part at this index.
    Part(u32),
    /// A constant operand as the source wrote it, which the parts fold into a neighbouring one.
    Constant(super::IrConst),
    /// A string template over the given number of preceding entries.
    Template(u32),
    /// A `String.plus` over the two preceding values, the receiver then the appended value:
    /// the member, or the `String?` extension the checker selected for a nullable receiver.
    /// `operator` when the source spelled it `+`.
    Plus {
        operator: bool,
        nullable_receiver: bool,
        /// The exact dependency selected before the operands were flattened.
        inline_dependency: Option<crate::fir::ExternalCallableId>,
    },
    /// The `Any?.toString()` extension call over the preceding value, whose receiver the parts
    /// append in its place.
    NullableToString {
        inline_dependency: Option<crate::fir::ExternalCallableId>,
    },
}

/// What a [`super::IrExpr::StringConcat`] records of the source form its parts came from.
#[derive(Clone, Debug, PartialEq)]
pub enum IrConcatForm {
    /// A template the compiler builds, which names no other source form.
    Template,
    /// The source shape over the node's parts as postfix steps.
    Source(Vec<IrConcatStep>),
    /// A source concatenation whose shape was not recorded; it is written as one template over
    /// its parts.
    Flattened,
}

/// The source form an [`super::IrExpr::When`] realizes, kotlinc's origin of the node.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrWhenOrigin {
    /// A source `if`.
    If,
    /// A source `when`.
    When,
    /// A null-guarded selector (`receiver?.selector`) that proves `guarded_local` non-null along
    /// its selector branch. `chain_line` is the line an elvis chain starts on when the guard is the
    /// chain's last link, a safe call selecting a value that is never null that the chain's elvis
    /// folded into it (`0` otherwise). `selector_exit_line` is the elvis's start line when a
    /// head safe call selecting a non-null scalar folded into an elvis (`0` otherwise).
    SafeCallGuard {
        guarded_local: u32,
        chain_line: u32,
        selector_exit_line: u32,
    },
    /// A safe call's guard that a primitive equality was folded into: the null branch answers
    /// `false` where the safe call's own `null` (`null_arm`, which carries its source position)
    /// stood.
    SafeCallEquality { null_arm: u32 },
    /// A branch the compiler builds for another construct, which names no source form.
    Synthesized,
}

/// Source Boolean operator represented by a generic [`super::IrExpr::When`] after common lowering.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrShortCircuitKind {
    And,
    Or,
}

impl super::IrFile {
    /// The two operands of a source `&&`/`||` and which it is, read from the generic `when` the
    /// lowering made of it. A target that branches on a condition tests the operands one after the
    /// other instead of materializing the Boolean the `when` produces. The shape is an IR
    /// invariant: two ordered branches, the second the `else`, and a constant that stands for the
    /// operator's short-circuit result (`false` for `&&`, `true` for `||`) as the other result.
    pub fn short_circuit_operands(
        &self,
        expression: super::ExprId,
    ) -> Option<(super::ExprId, super::ExprId, IrShortCircuitKind)> {
        let kind = *self.short_circuits.get(&expression)?;
        let super::IrExpr::When { branches, .. } = self.expr(expression) else {
            panic!("short-circuit provenance must identify an IrExpr::When");
        };
        let [(Some(first), first_result), (None, else_result)] = branches.as_slice() else {
            panic!("short-circuit provenance must retain two ordered branches");
        };
        let (second, sentinel, expected_sentinel) = match kind {
            IrShortCircuitKind::And => (*first_result, *else_result, false),
            IrShortCircuitKind::Or => (*else_result, *first_result, true),
        };
        let constant = match self.expr(sentinel) {
            super::IrExpr::Const(super::IrConst::Boolean(value)) => Some(*value),
            _ => None,
        };
        assert_eq!(
            constant,
            Some(expected_sentinel),
            "short-circuit sentinel must agree with its recorded operator"
        );
        Some((*first, second, kind))
    }
}

/// A source operator, conversion, indexing or member call the frontend selected as a builtin
/// operation, retained on the node that realizes it. A backend decides how its codegen realizes
/// the call, and so where the call's line goes.
#[derive(Clone, Debug, PartialEq)]
pub struct IrBuiltinCall {
    pub kind: IrBuiltinCallKind,
    /// The call's checked result type.
    pub result: crate::types::Ty,
    /// Each operand's checked type, receiver first.
    pub operands: Vec<crate::types::Ty>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrBuiltinCallKind {
    Unary(crate::fir::FirUnaryOperation),
    Binary(crate::fir::FirBinaryOperation),
    /// An implicit numeric conversion of the one operand to the result type.
    NumericConversion,
    /// A member call the frontend selected as a compiler intrinsic; the node's callee names it.
    Intrinsic,
}
