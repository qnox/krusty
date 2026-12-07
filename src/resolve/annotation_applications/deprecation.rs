//! Report deprecation using the selected annotation classifier and the application's lexical scope.

use super::*;
use crate::diag::names;
use crate::resolve::deprecation_usage::{
    classifier_deprecated_use_by_identity, emit_deprecated_use,
};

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
            let policies = self
                .active_lexical_policies
                .iter()
                .filter(|policy| deprecation_suppression(policy))
                .cloned()
                .collect();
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
    let file_policies = index
        .file_lexical_policies(crate::fir::SourceFileId::from_raw(file_index))
        .iter()
        .filter(|policy| deprecation_suppression(policy));
    for use_site in uses {
        let used = classifier_deprecated_use_by_identity(
            index,
            table.libraries.as_ref(),
            file_index,
            use_site.classifier,
        );
        let Some(used) = used else {
            continue;
        };
        let mut policies = use_site.policies;
        policies.extend(file_policies.clone().cloned());
        emit_deprecated_use(
            diags,
            &file.language.deprecation_migrations,
            &policies,
            use_site.span,
            Some(used),
            None,
        );
    }
}

fn deprecation_suppression(policy: &LexicalPolicy) -> bool {
    matches!(
        policy,
        LexicalPolicy::Suppress(name)
            if [names::DEPRECATION, names::DEPRECATION_ERROR]
                .iter()
                .any(|diagnostic| name == diagnostic.as_str())
    )
}
