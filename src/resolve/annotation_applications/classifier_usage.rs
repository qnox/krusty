//! Check use of the bound annotation classifier in the application's lexical scope.

use super::*;
use crate::resolve::deprecation_usage::{
    classifier_deprecated_use_by_identity, emit_deprecated_use,
};

pub(in crate::resolve) struct CheckedAnnotationUse {
    classifier: TypeName,
    span: Span,
    policies: Vec<LexicalPolicy>,
}

impl Checker<'_> {
    pub(super) fn check_annotation_classifier_usage(&mut self, span: Span, classifier: TypeName) {
        if self.discover_anonymous_captures {
            return;
        }
        if self.fragment.publishes_annotation_metadata() {
            self.applied_annotations
                .classifier_uses
                .push(CheckedAnnotationUse {
                    classifier,
                    span,
                    policies: self.active_lexical_policies.clone(),
                });
        } else if self.fragment == SourceFragmentMode::Complete {
            let used = self.classifier_deprecated_use(classifier);
            self.report_deprecated_use(span, used);
            self.check_annotation_classifier_opt_in(span, classifier);
        }
    }
}

/// The annotation classifier or its opt-in marker may be declared later in the module.
/// Validate the recorded use once both declarations' checked metadata and file policies exist.
pub(in crate::resolve) fn emit_annotation_classifier_uses(
    file: &File,
    file_index: u32,
    uses: Vec<CheckedAnnotationUse>,
    index: &crate::fir::ResolvedModuleIndex,
    table: &SymbolTable,
    diags: &mut DiagSink,
) {
    if uses.is_empty() {
        return;
    }
    diags.set_file(file_index);
    let mut checker = make_checker_with_index(
        file,
        file_index,
        None,
        table,
        CheckerIndexes {
            resolved_index: Some(index),
            active_declarations: None,
            streamed_cache: None,
        },
        diags,
    );
    checker.push_file_policies(
        index.file_lexical_policies(crate::fir::SourceFileId::from_raw(file_index)),
    );
    let file_depth = checker.active_lexical_policies.len();
    for use_site in uses {
        checker.active_lexical_policies.extend(use_site.policies);
        let used = classifier_deprecated_use_by_identity(
            index,
            table.libraries.as_ref(),
            file_index,
            use_site.classifier,
        );
        emit_deprecated_use(
            checker.diags,
            &file.language.deprecation_migrations,
            &checker.active_lexical_policies,
            use_site.span,
            used,
            None,
        );
        checker.check_annotation_classifier_opt_in(use_site.span, use_site.classifier);
        checker.active_lexical_policies.truncate(file_depth);
    }
}
