//! Annotation usage diagnostics from the selected classifier and lexical policies.

use super::*;
use crate::diag::names;
use crate::resolve::deprecation_usage::classifier_deprecated_use_by_identity;

pub(in crate::resolve) struct CheckedAnnotationUse {
    classifier: TypeName,
    span: Span,
    policies: Vec<LexicalPolicy>,
}

impl Checker<'_> {
    pub(super) fn check_annotation_usage(&mut self, span: Span, classifier: TypeName) {
        if self.discover_anonymous_captures {
            return;
        }
        if self.fragment.publishes_annotation_metadata() {
            let policies = self
                .active_lexical_policies
                .iter()
                .filter(|policy| annotation_policy(policy))
                .cloned()
                .collect();
            self.applied_annotations
                .annotation_uses
                .push(CheckedAnnotationUse {
                    classifier,
                    span,
                    policies,
                });
        } else if self.fragment == SourceFragmentMode::Complete {
            let used = self.classifier_deprecated_use(classifier);
            self.report_deprecated_use(span, used);
            self.check_annotation_opt_in(span, classifier);
        }
    }
}

/// Declaration checking can visit an annotation use before reading the annotation class. Wait for
/// all checked class annotations, while keeping the lexical policies of each use.
pub(in crate::resolve) fn emit_annotation_uses(
    files: &[File],
    file_index: u32,
    uses: Vec<CheckedAnnotationUse>,
    index: &crate::fir::ResolvedModuleIndex,
    table: &SymbolTable,
    diags: &mut DiagSink,
) {
    let file = &files[file_index as usize];
    diags.set_file(file_index);
    let file_policies = index.file_lexical_policies(crate::fir::SourceFileId::from_raw(file_index));
    let mut checker = make_checker_with_index(
        file,
        file_index,
        Some(files),
        table,
        CheckerIndexes {
            resolved_index: Some(index),
            active_declarations: None,
            streamed_cache: None,
        },
        diags,
    );
    let file_policies: Vec<_> = file_policies
        .iter()
        .filter(|policy| annotation_policy(policy))
        .cloned()
        .collect();
    checker.push_file_policies(&file_policies);
    let file_depth = checker.active_lexical_policies.len();
    for use_site in uses {
        checker.push_file_policies(&use_site.policies);
        let used = classifier_deprecated_use_by_identity(
            index,
            table.libraries.as_ref(),
            file_index,
            use_site.classifier,
        );
        checker.report_deprecated_use(use_site.span, used);
        checker.check_annotation_opt_in(use_site.span, use_site.classifier);
        checker.active_lexical_policies.truncate(file_depth);
    }
}

fn annotation_policy(policy: &LexicalPolicy) -> bool {
    match policy {
        LexicalPolicy::OptIn(_) => true,
        LexicalPolicy::Suppress(name) => [
            names::DEPRECATION,
            names::DEPRECATION_ERROR,
            names::OPT_IN_USAGE,
            names::OPT_IN_USAGE_ERROR,
            names::API_NOT_AVAILABLE,
        ]
        .iter()
        .any(|diagnostic| name == diagnostic.as_str()),
    }
}
