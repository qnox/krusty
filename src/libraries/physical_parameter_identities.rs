//! The parameter identities a dependency declaration's physical parameters carry.
//!
//! A normalized function or property publishes its identities beside the declaration's physical
//! parameter list, with any extension receiver at its ABI position, so a backend can name the
//! parameters of a synthesized accessor without recovering them from a descriptor.

use super::{FunctionInfo, PropKind, PropertyInfo};

impl FunctionInfo {
    /// Physical parameter identities parallel to `self.callable.params` (with any extension
    /// receiver inserted at its ABI position), or `None` if unaligned.
    pub fn physical_parameter_identities(
        &self,
    ) -> Option<Box<[crate::fir::ResolvedParameterIdentity]>> {
        self.call_sig.physical_parameter_identities(
            self.callable.params.len(),
            self.context_count,
            (self.is_extension()
                && self.callable.params.len() == self.call_sig.parameter_identities.len() + 1)
                .then_some(self.context_count),
        )
    }
}

impl PropertyInfo {
    /// Physical parameter identities parallel to `self.getter.params`.
    pub fn physical_getter_parameter_identities(
        &self,
    ) -> Box<[crate::fir::ResolvedParameterIdentity]> {
        let mut identities = self.context_parameter_identities.clone();
        let extension = matches!(self.kind, PropKind::Extension | PropKind::MemberExtension);
        if extension && self.getter.params.len() == identities.len() + 1 {
            identities.insert(
                self.context_count,
                crate::fir::ResolvedParameterIdentity::ExtensionReceiver,
            );
        }
        assert_eq!(
            self.getter.params.len(),
            identities.len(),
            "a normalized dependency property getter publishes every parameter identity"
        );
        identities.into_boxed_slice()
    }

    /// Physical parameter identities parallel to `setter.params` for this property's setter.
    pub fn physical_setter_parameter_identities(
        &self,
    ) -> Option<Box<[crate::fir::ResolvedParameterIdentity]>> {
        let setter = self.setter.as_ref()?;
        let mut identities = self.context_parameter_identities.clone();
        let extension = matches!(self.kind, PropKind::Extension | PropKind::MemberExtension);
        if extension && setter.params.len() == identities.len() + 2 {
            identities.insert(
                self.context_count,
                crate::fir::ResolvedParameterIdentity::ExtensionReceiver,
            );
        }
        identities.push(self.setter_parameter_name.as_deref().map_or(
            crate::fir::ResolvedParameterIdentity::PropertySetterValue,
            |name| crate::fir::ResolvedParameterIdentity::Source(name.into()),
        ));
        assert_eq!(
            setter.params.len(),
            identities.len(),
            "a normalized dependency property setter publishes every parameter identity"
        );
        Some(identities.into_boxed_slice())
    }
}
