//! The kotlinc-native platform behaviors a body reproduces, decided from its file's quirk profile.

use super::BodyLowering;
use krusty::kotlin_version::Quirk;

impl BodyLowering<'_, '_, '_> {
    /// Whether an array literal reads its spread arrays when the result is filled, after its last
    /// element, as kotlinc-native builds it ([`Quirk::ArrayLiteralReadsSpreadsWhenFilled`]).
    pub(super) fn array_literal_reads_spreads_when_filled(&self) -> bool {
        self.file
            .ir
            .reference
            .has(Quirk::ArrayLiteralReadsSpreadsWhenFilled)
    }
}
