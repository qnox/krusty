//! Typealiases whose expansion mentions an error.
//!
//! [`super::ResolvedTy`] rejects an error, so these aliases are not published headers. The symbol
//! provider still projects them: a use expands to the already-diagnosed error instead of reporting
//! the alias name as unresolved. The expansion is read only for that projection.

use crate::types::{ClassifierDeclarationName, Ty, TypeName};

use super::{DeclarationId, ResolvedModuleIndex};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ErrorTypeAlias {
    pub(crate) declaration: DeclarationId,
    pub(crate) identity: TypeName,
    pub(crate) declaration_name: Option<ClassifierDeclarationName>,
    pub(crate) target: TypeName,
    pub(crate) expansion: Ty,
}

impl ResolvedModuleIndex {
    pub(crate) fn record_error_type_alias(&mut self, alias: ErrorTypeAlias) {
        self.error_type_aliases.insert(alias.identity, alias);
    }

    pub(crate) fn error_type_alias(&self, identity: TypeName) -> Option<&ErrorTypeAlias> {
        self.error_type_aliases.get(&identity)
    }

    pub(crate) fn error_type_alias_in_classifier(
        &self,
        owner: TypeName,
        name: &str,
    ) -> Option<&ErrorTypeAlias> {
        let owner = self.classifier_declaration(owner)?;
        self.error_type_aliases.values().find(|alias| {
            self.declaration_header(alias.declaration)
                .is_some_and(|header| header.owner == Some(owner))
                && self.declaration_name(alias.declaration) == Some(name)
        })
    }
}
