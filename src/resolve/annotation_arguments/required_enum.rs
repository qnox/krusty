//! Some platform annotations need enum arguments before the usual annotation argument phase.
//! Kotlin 2.5 reports when that early lookup and ordinary value resolution select different values.

use super::*;
use crate::diag::names::AMBIGUOUS_ANNOTATION_ARGUMENT;
use crate::kotlin_version::KotlinVersion;
use crate::symbol_resolver::ScopedValue;

impl Checker<'_> {
    pub(super) fn required_annotation_enum_parameter(
        &self,
        annotation: TypeName,
    ) -> Option<(&'static str, TypeName)> {
        if !self.file.language.reference.at_least(KotlinVersion::V2_5_0) {
            return None;
        }
        let (parameter, classifier) = if annotation == type_name("kotlin/annotation/Target") {
            ("allowedTargets", "kotlin/annotation/AnnotationTarget")
        } else if annotation == type_name("kotlin/Deprecated") {
            ("level", "kotlin/DeprecationLevel")
        } else if annotation == type_name("java/lang/annotation/Target") {
            ("value", "java/lang/annotation/ElementType")
        } else {
            return None;
        };
        Some((parameter, type_name(classifier)))
    }

    pub(super) fn report_required_enum_argument(&mut self, argument: ExprId, expected: TypeName) {
        let elements = match self.file.expr(argument) {
            Expr::AnnotationArrayLiteral(elements) => Some(elements.as_slice()),
            _ => self.synthetic_vararg_elements(argument),
        };
        if let Some(elements) = elements {
            for &element in elements {
                self.report_required_enum_argument(element, expected);
            }
            return;
        }
        let (written, span, qualified) = match self.file.expr(argument) {
            Expr::Name(name) => (name.as_str(), self.span(argument), false),
            Expr::Member { name, .. } => {
                (name.as_str(), self.member_name_span(argument, name), true)
            }
            _ => return,
        };
        let actual_ty = self.expr_types[argument.0 as usize];
        if actual_ty == Ty::Error || actual_ty.mentions_pending() {
            return;
        }

        let imported = if qualified {
            None
        } else {
            self.resolver()
                .nearest_scope_level_values(written)
                .into_iter()
                .find_map(|value| match value {
                    ScopedValue::EnumEntry { owner, name } if owner == expected => Some(name),
                    _ => None,
                })
        };
        let guessed = imported.or_else(|| {
            self.classifier_has_enum_entry(expected, written)
                .then(|| written.to_owned())
        });

        let actual = if let Some(entry) = self.resolved_enum_entries.get(&argument) {
            if entry.classifier == expected && guessed.as_deref() == Some(entry.name.as_str()) {
                return;
            }
            self.scoped_value_display(&ScopedValue::EnumEntry {
                owner: entry.classifier,
                name: entry.name.clone(),
            })
        } else if let Some(property) = self.required_enum_property_candidate(argument, actual_ty) {
            property
        } else {
            return;
        };
        let mut message = String::from(
            "Resolution of the annotation argument is ambiguous between the following candidates:",
        );
        if let Some(name) = guessed {
            let early = self.scoped_value_display(&ScopedValue::EnumEntry {
                owner: expected,
                name,
            });
            message.push_str(&format!("\n{early}"));
        }
        message.push_str(&format!(
            "\n{actual}\nUse a fully qualified name as argument."
        ));
        self.diags
            .error_named(span, AMBIGUOUS_ANNOTATION_ARGUMENT, message);
    }

    fn required_enum_property_candidate(&self, argument: ExprId, ty: Ty) -> Option<String> {
        // The metadata pass can fold annotations before member accessors have been published.
        // Render property candidates from the ordinary declaration checker, which sees their
        // final types and mutability.
        if self.fragment.publishes_annotation_metadata() {
            return None;
        }
        let (name, mutable, external) = match self.expr_lowers.get(&argument)? {
            ExprLowering::TopLevelPropertyGet(access)
            | ExprLowering::ExtensionPropertyGet { access } => {
                return Some(self.scoped_value_display(&ScopedValue::Property(Box::new(
                    access.property.clone(),
                ))));
            }
            ExprLowering::AssociatedPropertyRead {
                external_identity,
                mutable,
                name,
                ..
            } => (name, *mutable, *external_identity),
            ExprLowering::MemberPropertyRead {
                stable_declaration,
                source_member,
                accessor,
                name,
                ..
            } => (
                name,
                stable_declaration
                    .and_then(|declaration| {
                        let index = self.resolved_index?;
                        Some(
                            index
                                .property(index.property_for_declaration(declaration)?)?
                                .mutable,
                        )
                    })
                    .or_else(|| self.active_enum_argument_property_mutability(*source_member))
                    .unwrap_or(false),
                accessor
                    .as_ref()
                    .and_then(|getter| getter.external_property_identity),
            ),
            _ => return None,
        };
        let ty = ty.platform_lower_bound();
        if let Some(label) = external.and_then(|identity| {
            self.libraries
                .external_property_diagnostic_label(identity, name, ty)
        }) {
            return Some(label);
        }
        let keyword = if mutable { "var" } else { "val" };
        let ty = self.diagnostic_type_name(ty, &[ty]);
        Some(format!("{keyword} {name}: {ty}"))
    }

    fn active_enum_argument_property_mutability(
        &self,
        source: Option<crate::libraries::SourceMember>,
    ) -> Option<bool> {
        let crate::libraries::SourceMember::ClassProperty {
            file,
            owner,
            property,
        } = source?
        else {
            return None;
        };
        if file != self.file_index {
            return None;
        }
        let Decl::Class(class) = self.file.decl(DeclId(owner)) else {
            return None;
        };
        let position = property as usize;
        if let Some(parameter) = class.props.get(position) {
            return Some(parameter.is_var);
        }
        class
            .body_props
            .get(position - class.props.len())
            .map(|property| property.is_var)
    }
}
