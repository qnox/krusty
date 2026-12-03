//! Whether common lowering folds a conversion that realizes an inlined call over a constant.

use super::IrFile;
use crate::kotlin_version::Quirk;

impl IrFile {
    /// Whether the reference release folds `Char.code` of a constant
    /// ([`Quirk::CharCodeOfConstantIsFolded`]); from 2.5 its inline getter runs instead.
    pub fn folds_inlined_conversions(&self) -> bool {
        self.reference.has(Quirk::CharCodeOfConstantIsFolded)
    }
}
