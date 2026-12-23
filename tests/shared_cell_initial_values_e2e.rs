//! A captured `var` lives in a `Ref$XxxRef` holder. kotlinc leaves the holder's `element` unset when
//! the initializer is a constant equal to the field's default: zero (positive zero for a
//! floating-point value), `false`, the `'\u0000'` char, or `null` in an object holder. It stores
//! every other initializer, including `-0.0`, an unsigned zero and a boxed zero.

use super::common;

const CELLS: &str =
    include_str!("box_regressions/aSharedCellWithAnUnstoredInitializerRunsLikeKotlinc.kt");

#[test]
fn a_shared_cell_leaves_a_default_initializer_unstored() {
    let pair = common::ModuleClassPair::compile(&[("Cells.kt", CELLS)], "CellsKt");
    let (kotlinc, krusty) = pair.method_code("CellsKt", "cells");
    assert_eq!(krusty, kotlinc);
}
