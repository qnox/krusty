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
        let Some((_, declaration)) = self.sources.bodies.function(&identity) else {
            return Ok(None);
        };
        let mut overridden = Vec::new();
        for symbol in &declaration.overridden {
            let signature =
                crate::klib_libraries::member_signature(&symbol.signature).ok_or_else(|| {
                    KlibBodyDeclineReason::SignatureMismatch(
                        "an override names a declaration that is not a member".to_owned(),
                    )
                })?;
            for found in self
                .sources
                .bodies
                .overridden_closure(&identity.module, &signature)
                .map_err(|reason| KlibBodyDeclineReason::SignatureMismatch(reason.to_owned()))?
            {
                if !overridden.contains(&found) {
                    overridden.push(found);
                }
            }
        }
        for found in overridden {
            let declares = self
                .sources
                .bodies
                .function(&found)
                .is_some_and(|(_, function)| parameter_defaults(function).contains(&true));
            if let (true, KlibDeclarationSignature::Public(public)) = (declares, &found.declaration)
            {
                return Ok(Some(public.clone()));
            }
        }
        Ok(None)
    }
}
