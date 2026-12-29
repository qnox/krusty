//! The declaration that supplies the defaults an override inherits: a call leaving such a
//! parameter out reaches the default through that declaration, while the override stays the
//! selected callee.

use super::*;

impl Linker<'_, '_> {
    /// The nearest declaration `callee` overrides that declares a default, when `callee` itself
    /// declares none to leave out.
    pub(super) fn inherited_defaults_supplier(
        &mut self,
        callee: &KlibPublicIdSignature,
    ) -> Result<Option<KlibPublicIdSignature>, KlibBodyDeclineReason> {
        let identity = self.callee_identity(callee)?;
        self.sources
            .bodies
            .inherited_defaults_supplier(&identity)
            .map_err(|reason| KlibBodyDeclineReason::SignatureMismatch(reason.to_owned()))
    }
}
