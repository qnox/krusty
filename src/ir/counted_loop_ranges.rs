//! Facts about realized counted loops that a backend reads without recovering the loop's shape.

use super::ExprId;

/// kotlinc's `WithIndexLoopHeader` over a counted loop: each iteration binds the index, steps the
/// index when the loop counts its own, then binds the element.
#[derive(Clone, Debug, PartialEq)]
pub struct IrLoopIndex {
    /// The index's `var index = 0` declaration. A backend whose counter starts at constant `0` and
    /// steps by `1` uses this slot as that counter instead of declaring a second one.
    pub declaration: ExprId,
    /// A block of the declarations that read the index, opening each iteration.
    pub bindings: ExprId,
    /// Whether the source binds the element. A loop that does not binds no loop variable.
    pub element_bound: bool,
    /// A block of the declarations that copy the bound element.
    pub element_copies: ExprId,
}

/// The values a realized counted `Int` loop's variable takes, for a backend that proves what its
/// body may skip. While the body runs the variable lies between `first` and `last`, both
/// inclusive: `first` is what `induction` holds on reaching the loop, `last` a constant or the read
/// of a temporary the loop declared, so reading it again has no effect. The loop steps the
/// induction variable by a positive amount when it increases and a negative one when it
/// `decreasing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IrCountedLoopRange {
    /// The slot the loop counts in; on reaching the loop it holds the first value.
    pub induction: u32,
    /// The slot the body reads as the loop variable: `induction` itself, or a copy of it.
    pub variable: u32,
    /// The inclusive last value, a constant or a read that has no effect.
    pub last: ExprId,
    pub decreasing: bool,
}
