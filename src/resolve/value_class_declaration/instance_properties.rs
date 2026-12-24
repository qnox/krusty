//! Instance property storage checks for a value class.

use super::*;

impl Checker<'_> {
    pub(super) fn check_value_class_instance_properties(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
        owner: Option<TypeName>,
    ) {
        if self.discover_anonymous_captures || !class.is_value {
            return;
        }
        let Some(owner) = owner else {
            return;
        };
        let Some(record) = self.resolver().classifier(owner) else {
            return;
        };
        if self.selected_value_class(owner, &record).is_none() {
            return;
        }
        use std::borrow::Cow;

        let legacy_block_properties = class
            .companion_block_members
            .iter()
            .filter(|_| !self.file.language.companion_blocks_use_static_members)
            .filter_map(|member| match self.file.decl(member.declaration) {
                Decl::Property(property) => {
                    // The parser hoists these beside the class with a synthetic extension
                    // receiver. The legacy feature still checks their storage as a member.
                    let mut property = property.clone();
                    property.receiver = None;
                    Some(Cow::Owned(property))
                }
                _ => None,
            });
        let properties = class
            .body_props
            .iter()
            .map(Cow::Borrowed)
            .chain(legacy_block_properties);
        for property in properties {
            let (span, name, message) = if let Some(delegate) = property.delegate {
                (
                    self.span(delegate),
                    crate::diag::names::DELEGATED_PROPERTY_INSIDE_VALUE_CLASS,
                    "Value class cannot have delegated properties.",
                )
            } else if !property.is_external
                && !property.is_expect
                && (crate::ast::has_instance_backing_field(&property)
                    || property.explicit_backing_field.is_some())
            {
                (
                    Span::new(
                        property.span.lo,
                        property
                            .ty
                            .as_ref()
                            .map_or(property.name_span.hi, |ty| ty.span.hi),
                    ),
                    crate::diag::names::PROPERTY_WITH_BACKING_FIELD_INSIDE_VALUE_CLASS,
                    "Value class cannot have properties with backing fields.",
                )
            } else {
                continue;
            };
            let depth = self.push_declaration_policies(
                scope,
                &property.annotations,
                &property.annotation_args,
            );
            if !self.suppresses_diagnostic(name.as_str()) {
                self.diags.error_named(span, name, message);
            }
            self.active_lexical_policies.truncate(depth);
        }
    }
}
