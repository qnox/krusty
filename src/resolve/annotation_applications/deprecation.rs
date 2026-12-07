//! Report deprecation using the selected annotation classifier and the application's lexical scope.

use super::*;
use crate::resolve::deprecation_usage::{
    classifier_deprecated_use_by_identity, emit_deprecated_use, DeprecatedUse,
};
use crate::resolve::symbol_display::source_declaration_display;

pub(in crate::resolve) struct CheckedAnnotationUse {
    classifier: TypeName,
    span: Span,
    policies: Vec<LexicalPolicy>,
}

impl Checker<'_> {
    pub(super) fn check_annotation_deprecation(&mut self, span: Span, classifier: TypeName) {
        if self.discover_anonymous_captures {
            return;
        }
        if self.fragment.publishes_annotation_metadata() {
            let policies = self.active_lexical_policies.iter().filter(|policy| {
                matches!(policy, LexicalPolicy::Suppress(name) if matches!(name.as_str(), "DEPRECATION" | "DEPRECATION_ERROR"))
            }).cloned().collect();
            self.applied_annotations
                .deprecation_uses
                .push(CheckedAnnotationUse {
                    classifier,
                    span,
                    policies,
                });
        } else if self.fragment == SourceFragmentMode::Complete {
            let used = self.classifier_deprecated_use(classifier);
            self.report_deprecated_use(span, used);
        }
    }
}

/// Declaration checking can visit an annotation use before reading the annotation class. Wait for
/// all checked class annotations, while keeping the lexically scoped suppression of each use.
pub(in crate::resolve) fn emit_annotation_deprecations(
    file: &File,
    file_index: u32,
    uses: Vec<CheckedAnnotationUse>,
    index: &crate::fir::ResolvedModuleIndex,
    table: &SymbolTable,
    diags: &mut DiagSink,
) {
    diags.set_file(file_index);
    let selected = |classifier| -> Option<DeprecatedUse> {
        if let Some(class) = table.classes.get(&classifier) {
            let declaration = class.stable_declaration?;
            if index.binds_expectation(crate::fir::SourceFileId::from_raw(file_index), declaration)
            {
                return None;
            }
            return Some(DeprecatedUse {
                symbol: source_declaration_display(index, declaration)?,
                deprecation: class
                    .applied_annotations
                    .iter()
                    .find_map(crate::types::ResolvedAnnotation::deprecation)?,
            });
        }
        classifier_deprecated_use_by_identity(
            index,
            table.libraries.as_ref(),
            file_index,
            classifier,
        )
    };
    for use_site in uses {
        emit_deprecated_use(
            diags,
            &file.language.deprecation_migrations,
            &use_site.policies,
            use_site.span,
            selected(use_site.classifier),
            None,
        );
    }
}
