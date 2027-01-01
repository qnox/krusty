//! The class-name position a delegated member property reserves for its delegate's property
//! reference.

use super::{
    EnclosingDeclaration, IrLocalClassNameProvenance, IrLocalClassNameRoot, IrLocalClassOwner,
};

impl IrLocalClassNameProvenance {
    /// The position a delegated member property reserves for the property reference its delegate
    /// is passed, the first of the property's chain. kotlinc names that reference in the member
    /// initializer.
    pub(crate) fn delegate_reference(
        source: crate::ir::IrModuleSource,
        class: crate::ir::ClassId,
        property: &str,
    ) -> Self {
        Self {
            source: IrLocalClassNameRoot::Source(source),
            lexical_owner: Some(IrLocalClassOwner::Class(class)),
            segments: Box::new([property.to_owned()]),
            ordinal: Some(1),
            parents: Box::new([EnclosingDeclaration::MemberInitializer]),
        }
    }
}
