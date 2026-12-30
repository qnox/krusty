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
    /// folded into it (`0` otherwise).
    SafeCallGuard { guarded_local: u32, chain_line: u32 },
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
