//! The source operator a checked convention call was written as.

/// The arithmetic source operators whose selected convention call keeps its operator form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirArithmeticOperator {
    Plus,
    Minus,
    Times,
    Div,
    Rem,
}
