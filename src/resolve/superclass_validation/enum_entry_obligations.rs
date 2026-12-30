//! The abstract members an enum entry leaves unimplemented.
//!
//! An entry is an instance of the enum or of an anonymous subclass written as its body, so it owes
//! every abstract member the enum declares or inherits and does not implement. The members the
//! entry's own body overrides are the override edges frozen for it in Pass 1.

use super::super::abstract_obligations::UnimplementedDeclaration;
use super::super::override_plans::{function_target, property_accessor_target};
use super::super::{declaration_rendering, Checker};
use crate::ast::ClassDecl;
use crate::fir::DeclarationKind;
use crate::types::TypeName;

impl Checker<'_> {
    /// Report, per entry of the enum, the abstract members its body does not implement.
    pub(super) fn report_enum_entries_missing_members(
        &mut self,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) {
        let (Some(owner), Some(index)) = (current_owner, self.resolved_index) else {
            return;
        };
        let Some(enum_declaration) = index.classifier_declaration(owner) else {
            return;
        };
        let obligations = self
            .unimplemented_abstract_members(owner)
            .into_iter()
            .filter(|member| !member.is_invisible_from(owner))
            .collect::<Vec<_>>();
        if obligations.is_empty() {
            return;
        }
        let source = self.fed_source();
        let mut reports = Vec::new();
        for entry in &class.enum_entries {
            let Some(entry_declaration) = index
                .owned_declarations(enum_declaration)
                .iter()
                .copied()
                .find(|&member| {
                    index
                        .declaration_header(member)
                        .is_some_and(|header| header.kind == DeclarationKind::EnumEntry)
                        && index.declaration_name(member) == Some(entry.name.as_str())
                })
            else {
                continue;
            };
            let functions = index.function_overrides(entry_declaration);
            let properties = index.property_overrides(entry_declaration);
            let missing = obligations
                .iter()
                .filter(|member| match &member.declaration {
                    UnimplementedDeclaration::Function(function) => {
                        !function_target(index, function).is_some_and(|target| {
                            functions.iter().any(|edge| edge.overridden == target)
                        })
                    }
                    UnimplementedDeclaration::Property(property) => {
                        !property_accessor_target(index, property, false).is_some_and(|target| {
                            properties.iter().any(|edge| edge.overridden == target)
                        })
                    }
                })
                .map(|member| match &member.declaration {
                    UnimplementedDeclaration::Function(function) => {
                        declaration_rendering::declared_function(&source, function)
                    }
                    UnimplementedDeclaration::Property(property) => {
                        declaration_rendering::declared_property(&source, property)
                    }
                })
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                reports.push((entry.span, entry.name.clone(), missing));
            }
        }
        drop(source);
        for (span, entry, missing) in reports {
            self.diags.error_named(
                span,
                crate::diag::names::ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY,
                format!(
                    "Enum entry '{}.{entry}' does not implement abstract {}:\n{}",
                    class.name,
                    if missing.len() == 1 {
                        "member"
                    } else {
                        "members"
                    },
                    missing.join("\n")
                ),
            );
        }
    }
}
