//! kotlinc's REPEATED_ANNOTATION: one modifier list may apply an annotation class that is not
//! `@Repeatable` only once to each place its applications land.

use super::super::Checker;
use crate::ast::{AnnotationRef, TypeAnnotationRepeatSite};
use crate::diag::Span;
use crate::fx_hash::{HashMap, HashSet};
use crate::types::{type_name, PropertyAnnotationSites, TypeName};

/// The applications seen so far, by the modifier list that wrote them and the class they apply.
#[derive(Default)]
pub(crate) struct RepeatedAnnotations {
    seen: HashMap<(u32, TypeName), Vec<Application>>,
    reported: HashSet<u32>,
    /// Set while an application is checked only to discover the policies it opens. Such a check
    /// knows no host, and its diagnostics are discarded.
    discovering: bool,
}

#[derive(Clone, Copy)]
struct Application {
    start: u32,
    end: u32,
    at: u32,
    /// The sites of a property application; `None` for a declaration with a single place.
    sites: Option<PropertyAnnotationSites>,
}

impl Application {
    fn shares_a_place_with(self, other: Self) -> bool {
        match (self.sites, other.sites) {
            (Some(sites), Some(others)) => sites.intersects(others),
            _ => true,
        }
    }
}

impl RepeatedAnnotations {
    /// Stop recording applications until [`Self::end_discovery`] restores the returned state.
    pub(crate) fn begin_discovery(&mut self) -> bool {
        std::mem::replace(&mut self.discovering, true)
    }

    pub(crate) fn end_discovery(&mut self, previous: bool) {
        self.discovering = previous;
    }

    /// Record one application and return the spans it newly shows to be repeated: of two
    /// applications that share a place, the one written later.
    fn record(&mut self, key: (u32, TypeName), application: Application) -> Vec<Span> {
        let applications = self.seen.entry(key).or_default();
        if applications
            .iter()
            .any(|seen| seen.start == application.start)
        {
            return Vec::new();
        }
        let mut repeated = Vec::new();
        for seen in applications.iter() {
            if !application.shares_a_place_with(*seen) {
                continue;
            }
            let later = if seen.start > application.start {
                *seen
            } else {
                application
            };
            if self.reported.insert(later.start) {
                repeated.push(Span::new(later.at, later.end));
            }
        }
        applications.push(application);
        repeated
    }
}

/// Where a repetition inside a declared type is reported: the first character of the whole type.
pub(in crate::resolve) fn within_report_span(site: TypeAnnotationRepeatSite) -> Option<Span> {
    match site {
        TypeAnnotationRepeatSite::Within(start) => Some(Span::new(start, start + 1)),
        TypeAnnotationRepeatSite::Unchecked | TypeAnnotationRepeatSite::Written => None,
    }
}

impl Checker<'_> {
    pub(super) fn report_repeated_annotation(
        &mut self,
        annotation: &AnnotationRef,
        internal: TypeName,
        sites: Option<PropertyAnnotationSites>,
    ) {
        if self.applied_annotations.repeated.discovering || self.is_repeatable_annotation(internal)
        {
            return;
        }
        let written_on = self
            .file
            .type_annotation_repeat_sites
            .get(&annotation.span.lo)
            .copied();
        if written_on == Some(TypeAnnotationRepeatSite::Unchecked) {
            return;
        }
        let list = self
            .file
            .annotation_list_continuations
            .get(&annotation.span.lo)
            .copied()
            .unwrap_or(annotation.at);
        let application = Application {
            start: annotation.span.lo,
            end: annotation.span.hi,
            at: annotation.at,
            sites,
        };
        let repeated = self
            .applied_annotations
            .repeated
            .record((list, internal), application);
        if repeated.is_empty() || self.suppresses_diagnostic("REPEATED_ANNOTATION") {
            return;
        }
        for mut span in repeated {
            if let Some(site) = written_on.and_then(within_report_span) {
                span = site;
            }
            self.diags.error_named(
                span,
                crate::diag::names::REPEATED_ANNOTATION,
                "this annotation is not repeatable.".to_string(),
            );
        }
    }

    fn is_repeatable_annotation(&self, internal: TypeName) -> bool {
        let markers = [
            type_name("kotlin/annotation/Repeatable"),
            type_name(super::java_annotations::JAVA_REPEATABLE),
        ];
        self.resolver()
            .classifier(internal)
            .is_some_and(|classifier| {
                classifier
                    .annotations
                    .iter()
                    .any(|meta| markers.contains(&meta.annotation))
            })
    }
}
