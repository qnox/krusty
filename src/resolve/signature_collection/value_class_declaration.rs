//! What a `value class` declaration is on the compilation target, and the shape diagnostics the
//! reference compilers report for it.
//!
//! The JVM makes a single-field `value class` inline only with `@JvmInline`; every other target
//! reads the keyword alone. A multi-field one is a full value class behind `+FullValueClasses` on
//! every target. A legacy `inline class` is inline by its modifier, exactly as a `@JvmInline value
//! class` is by its annotation, and is checked as one. Positions follow the reference compilers: a
//! missing constructor, feature or annotation is reported at the keyword, a wrong parameter count
//! at the primary-constructor parameter list.

use crate::ast::{ClassDecl, File, ModifierKeyword, ValueClassKeyword};
use crate::compilation_target::CompilationTarget;
use crate::diag::{DiagSink, Span};
use crate::fir::DeclarationFlags;
use crate::resolve::ClassFlags;

/// The written shape of one `value class` declaration.
pub(super) struct ValueClassDeclaration {
    pub(super) keyword: ValueClassKeyword,
    pub(super) parameters: Option<Span>,
    pub(super) parameter_count: usize,
    pub(super) jvm_inline: bool,
    pub(super) is_expect: bool,
    /// The actual declaration supplies the representation for this constructorless expect.
    pub(super) constructor_optional: bool,
    pub(super) final_class: bool,
    /// `value object`: a singleton has no primary constructor and is a full value class.
    pub(super) singleton: bool,
}

/// How the declaration is represented once its shape is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ValueClassRepresentation {
    /// Unboxed as its single underlying property.
    Inline,
    /// A boxed full value class with structural `equals`/`hashCode`/`toString`.
    Full,
    /// The common declaration leaves its representation to the actual.
    Expected,
    /// Rejected with a diagnostic; collected as an ordinary class.
    Rejected,
}

impl ValueClassDeclaration {
    /// The written shape of `declaration`, when it is a value class: `parameter_count` primary
    /// constructor parameters and `jvm_inline` when it is annotated `@JvmInline`. The classifier
    /// flags determine its finality and whether it is an expect declaration.
    pub(super) fn of(
        declaration: &ClassDecl,
        file: &File,
        parameter_count: usize,
        jvm_inline: bool,
        flags: (ClassFlags, Option<DeclarationFlags>),
    ) -> Option<Self> {
        let (classifier_flags, declaration_flags) = flags;
        let is_expect = declaration_flags.map_or_else(
            || {
                file.declaration_prefixes
                    .at(declaration.name_span.lo)
                    .is_some_and(|prefix| prefix.modifiers.contains(ModifierKeyword::Expect))
            },
            |flags| flags.has(DeclarationFlags::EXPECT),
        );
        Some(Self {
            keyword: declaration.value_class_keyword(file)?,
            parameters: declaration.primary_constructor_parameters_span,
            parameter_count,
            jvm_inline,
            is_expect,
            constructor_optional: is_expect
                && file
                    .language
                    .expect_value_classes_without_primary_constructor,
            final_class: classifier_flags.has(ClassFlags::FINAL),
            singleton: declaration.is_singleton(),
        })
    }

    /// Constructorless expect declarations are omitted after matching, but their required
    /// source constructor must still be checked in language modes without full value classes.
    pub(super) fn check_excluded_primary_constructor(
        file: &File,
        parser: crate::ast::DeclId,
        diags: &mut DiagSink,
    ) {
        let crate::ast::Decl::Class(class) = file.decl(parser) else {
            return;
        };
        let Some(declaration) = Self::of(
            class,
            file,
            class.props.len(),
            false,
            (crate::resolve::source_class_flags(class), None),
        ) else {
            return;
        };
        let _ = declaration.required_primary_constructor(
            file.language.unsupported_full_value_classes.is_none(),
            diags,
        );
    }

    fn required_primary_constructor(
        &self,
        full_value_classes: bool,
        diags: &mut DiagSink,
    ) -> Option<ValueClassRepresentation> {
        if self.parameters.is_some() {
            return None;
        }
        if self.constructor_optional {
            return Some(ValueClassRepresentation::Expected);
        }
        if full_value_classes {
            return None;
        }
        diags.error(
            self.keyword.span,
            "primary constructor is required for value classes.",
        );
        Some(ValueClassRepresentation::Rejected)
    }

    pub(super) fn representation(
        &self,
        target: CompilationTarget,
        unsupported_full_value_classes: Option<&crate::diag::NamedMessage>,
        diags: &mut DiagSink,
    ) -> ValueClassRepresentation {
        let full_value_classes = unsupported_full_value_classes.is_none();
        if let Some(representation) = self.required_primary_constructor(full_value_classes, diags) {
            return representation;
        }
        let annotation_required = target.inline_value_classes_require_jvm_inline();
        // Only the JVM reads the annotation; elsewhere it is not part of the representation. An
        // `inline` modifier declares the class inline on every target.
        let jvm_inline = self.keyword.declares_inline || (annotation_required && self.jvm_inline);
        let Some(parameters) = self.parameters else {
            let missing = if self.singleton {
                return ValueClassRepresentation::Full;
            } else if jvm_inline {
                "primary constructor is required for @JvmInline value classes."
            } else if self.final_class {
                "primary constructor is required for final value classes."
            } else {
                return ValueClassRepresentation::Full;
            };
            diags.error(self.keyword.span, missing);
            return ValueClassRepresentation::Rejected;
        };
        let wrong_parameter_count = if jvm_inline && full_value_classes {
            "@JvmInline value class must have exactly one primary constructor parameter."
        } else {
            "value class must have exactly one primary constructor parameter."
        };
        match self.parameter_count {
            // A common expect class has no JVM representation of its own. Its actual
            // declaration is checked for @JvmInline when the JVM implementation is collected.
            1 if annotation_required && !self.is_expect && !jvm_inline && !full_value_classes => {
                diags.error(
                    self.keyword.span,
                    "value classes without '@JvmInline' annotation are not yet supported.",
                );
                ValueClassRepresentation::Rejected
            }
            1 if jvm_inline || !full_value_classes => ValueClassRepresentation::Inline,
            1 => ValueClassRepresentation::Full,
            0 if !jvm_inline && full_value_classes => {
                if self.final_class {
                    diags.error(
                        parameters,
                        "final value class must have at least one primary constructor parameter.",
                    );
                    ValueClassRepresentation::Rejected
                } else {
                    ValueClassRepresentation::Full
                }
            }
            0 => {
                diags.error(parameters, wrong_parameter_count);
                ValueClassRepresentation::Rejected
            }
            _ if jvm_inline => {
                diags.error(parameters, wrong_parameter_count);
                ValueClassRepresentation::Rejected
            }
            _ if full_value_classes => ValueClassRepresentation::Full,
            _ => {
                if let Some(report) = unsupported_full_value_classes {
                    diags.report_error(self.keyword.span, report.clone());
                }
                ValueClassRepresentation::Rejected
            }
        }
    }
}
