//! Checked type-use annotation folding and its stable metadata publication.
//!
//! Pass 1 binds each type-use annotation's classifier while declaration spellings are collected,
//! but an application's arguments are constant expressions (`@Bin(LIMIT)`, `@Moded(Mode.On,
//! Item::class)`) the checker can fold only once signatures and constants are final. This bounded
//! fragment folds every application in the lexical scope of the declaration that contains it, then
//! seals each published spelling: a bound occurrence becomes its checked application, and a
//! `SOURCE`-retained one leaves the record.

use super::annotation_host_kind::AnnotationHostKind;
use super::*;
use crate::spelling::{AnnotationOccurrence, CheckedTypeUseAnnotation, CheckedTypeUseAnnotations};

/// One checked type-use annotation published for a declaration: its path key and source span.
type PublishedTypeUseAnnotation = (
    (
        crate::fir::DeclarationId,
        Box<[u32]>,
        crate::types::TypeName,
    ),
    Span,
);

/// Fold every type-use annotation application of `files` and seal the spellings Pass 1 publishes.
pub(crate) fn publish_checked_type_use_annotations(
    files: &[File],
    index: &mut crate::fir::ResolvedModuleIndex,
    table: &mut SymbolTable,
    diags: &mut DiagSink,
) {
    let mut checked = CheckedTypeUseAnnotations::default();
    for (file_index, file) in files.iter().enumerate() {
        let file_index = file_index as u32;
        let applications = file
            .type_annotations
            .values()
            .flatten()
            .filter(|annotation| table.resolved_annotation(file_index, annotation).is_some())
            .collect::<Vec<_>>();
        if applications.is_empty() {
            continue;
        }
        // This fragment re-enters declaration headers that Pass 2 checks again; only the
        // applications it owns may report here.
        let owned_ranges = applications
            .iter()
            .flat_map(|annotation| {
                // A repetition inside a declared type is reported where that type starts.
                let report = file
                    .type_annotation_repeat_sites
                    .get(&annotation.span.lo)
                    .copied()
                    .and_then(super::annotation_applications::within_report_span);
                std::iter::once(Span::new(annotation.at, annotation.application_end)).chain(report)
            })
            .collect::<Vec<_>>();
        let selected = file
            .decls
            .iter()
            .map(|&declaration| declaration_span(file, declaration))
            .collect::<crate::fx_hash::HashSet<_>>();
        let no_bodies = crate::fx_hash::HashSet::default();
        diags.set_file(file_index);
        let mut info = diags.with_authoritative_ranges(&owned_ranges, |diags| {
            check_file_at_impl_mode_with_index(IndexedFileCheck {
                file,
                file_index,
                source_files: Some(files),
                syms: table,
                declarations: CheckerDeclarationIndex::AnnotationPublication(index),
                diags,
                captures: CaptureDiscovery::Published,
                selected_declarations: Some(&selected),
                selected_body_declarations: Some(&no_bodies),
                active_declarations: None,
                selected_stable_roots: None,
                selected_stable_bodies: None,
                selected_stable_default_containers: None,
                metadata_classifiers: &[],
                fragment: SourceFragmentMode::TypeUseAnnotations,
                streamed_cache: None,
            })
        });
        diags.with_authoritative_ranges(&owned_ranges, |diags| {
            super::annotation_applications::emit_annotation_classifier_uses(
                file,
                file_index,
                std::mem::take(&mut info.applied_annotations.classifier_uses),
                index,
                table,
                diags,
            );
        });
        for annotation in applications {
            let Some(applied) = info.applied_annotation(annotation) else {
                continue;
            };
            let recorded = (applied.retention != crate::types::AnnotationRetention::Source)
                .then(|| applied.resolved());
            let occurrence = AnnotationOccurrence {
                source: file_index,
                span: annotation.span,
            };
            checked.insert(
                occurrence,
                CheckedTypeUseAnnotation {
                    metadata: recorded,
                    unsafe_variance: applied.internal == crate::types::wk::unsafe_variance(),
                },
            );
        }
    }
    let mut annotation_spans = Vec::new();
    for (&declaration, spellings) in &table.stable_declared_spellings {
        collect_annotation_spans(
            declaration,
            &spellings.ret,
            &mut Vec::new(),
            &checked,
            &mut annotation_spans,
        );
    }
    table.type_use_annotation_spans.extend(annotation_spans);

    let mut unchecked = Vec::new();
    for spellings in table.stable_declared_spellings.values_mut() {
        spellings.seal(&checked, &mut unchecked);
    }
    for (spelling, _, _) in table.alias_expansion_spellings.values_mut() {
        spelling.seal(&checked, &mut unchecked);
    }
    for spelling in index.type_alias_spellings_mut() {
        spelling.seal(&checked, &mut unchecked);
    }
    index.seal_deferred_declaration_spellings(&checked, &mut unchecked);
    // A missing value is an application the checker rejected, which it reported. Without such a
    // report the fragment failed to reach an application it was required to fold.
    if !diags.has_errors() {
        for occurrence in unchecked {
            diags.set_file(occurrence.source);
            diags.internal_error(
                occurrence.span,
                "internal error: a type-use annotation application was not checked",
            );
        }
    }
}

fn collect_annotation_spans(
    declaration: crate::fir::DeclarationId,
    spelling: &crate::spelling::Spelled,
    path: &mut Vec<u32>,
    checked: &CheckedTypeUseAnnotations,
    out: &mut Vec<PublishedTypeUseAnnotation>,
) {
    for annotation in spelling
        .annotations
        .iter()
        .chain(&spelling.expansion_annotations)
    {
        let crate::spelling::TypeUseAnnotation::Bound(occurrence) = annotation else {
            continue;
        };
        let Some(application) = checked
            .get(occurrence)
            .and_then(|checked| checked.metadata.as_ref())
        else {
            continue;
        };
        out.push((
            (
                declaration,
                path.clone().into_boxed_slice(),
                application.annotation,
            ),
            occurrence.span,
        ));
    }
    for (ordinal, argument) in spelling.args.iter().enumerate() {
        let Ok(ordinal) = u32::try_from(ordinal) else {
            continue;
        };
        path.push(ordinal);
        collect_annotation_spans(declaration, argument, path, checked, out);
        path.pop();
    }
}

fn declaration_span(file: &File, declaration: DeclId) -> Span {
    match file.decl(declaration) {
        Decl::Fun(function) => function.span,
        Decl::Class(class) => class.span,
        Decl::Property(property) => property.span,
    }
}

fn application_arguments<'f>(file: &'f File, annotation: &AnnotationRef) -> &'f [ExprId] {
    file.type_annotation_arguments
        .get(&(annotation.span.lo, annotation.span.hi))
        .map_or(&[], Vec::as_slice)
}

impl Checker<'_> {
    /// Check the type-use annotation applications whose innermost enclosing checked declaration is
    /// `owner` (`None`: the file scope, which owns top-level typealiases), in `scope`.
    ///
    /// An argument is a constant expression: it may name a constant, an enum entry, or a class of
    /// the enclosing classifiers, but never a value parameter or a type parameter, so a member's
    /// applications fold on its classifier's rung.
    pub(super) fn check_owned_type_use_annotations(
        &mut self,
        scope: &CheckerScope<'_>,
        owner: Option<DeclId>,
    ) {
        let mut occurrences = self
            .file
            .type_annotations
            .iter()
            .filter(|(&offset, _)| self.type_use_annotation_owner(offset) == owner)
            .map(|(&offset, annotations)| (offset, annotations.clone()))
            .collect::<Vec<_>>();
        if occurrences.is_empty() {
            return;
        }
        occurrences.sort_by_key(|(offset, _)| *offset);
        let file = self.file;
        let bound = self
            .bound_annotation_identities
            .keys()
            .copied()
            .collect::<crate::fx_hash::HashSet<_>>();
        for (offset, annotations) in occurrences {
            let include = |annotation: &AnnotationRef| {
                // Both the declaration metadata pass and the type-use pass keep only bound
                // arguments. Opening a policy never rebinds an unresolved annotation.
                bound.contains(&(annotation.span.lo, annotation.span.hi))
            };
            let depth = self.active_lexical_policies.len();
            if let Some(owner) = owner {
                self.open_type_use_declaration_policies(scope, file.decl(owner), offset, &include);
            }
            let arguments = annotations
                .iter()
                .map(|annotation| application_arguments(file, annotation).to_vec())
                .collect::<Vec<_>>();
            self.check_selected_non_property_annotation_applications_in_declaration_scope(
                scope,
                &annotations,
                &arguments,
                AnnotationHostKind::TypeUsage,
                &include,
            );
            self.active_lexical_policies.truncate(depth);
        }
    }

    fn open_type_use_declaration_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: &Decl,
        offset: u32,
        include: &dyn Fn(&AnnotationRef) -> bool,
    ) {
        let contains = |span: Span| span.lo <= offset && offset < span.hi;
        match declaration {
            Decl::Fun(function) => {
                self.open_type_use_function_policies(scope, function, offset, include)
            }
            Decl::Property(property) => {
                self.open_type_use_property_policies(scope, property, offset, include)
            }
            Decl::Class(class) => {
                self.push_selected_declaration_policies(
                    scope,
                    &class.annotations,
                    &class.annotation_args,
                    include,
                );
                if let Some(method) = class.methods.iter().find(|method| contains(method.span)) {
                    self.open_type_use_function_policies(scope, method, offset, include);
                } else if let Some(property) = class
                    .body_props
                    .iter()
                    .find(|property| contains(property.span))
                {
                    self.open_type_use_property_policies(scope, property, offset, include);
                } else if let Some(constructor) = class
                    .secondary_ctors
                    .iter()
                    .find(|constructor| contains(constructor.span))
                {
                    self.push_selected_declaration_policies(
                        scope,
                        &constructor.annotations,
                        &constructor.annotation_args,
                        include,
                    );
                    if let Some(parameter) = constructor
                        .params
                        .iter()
                        .find(|parameter| contains(parameter.span))
                    {
                        self.push_selected_declaration_policies(
                            scope,
                            &parameter.annotations,
                            &parameter.annotation_args,
                            include,
                        );
                    }
                } else if let Some(parameter) = class
                    .props
                    .iter()
                    .find(|parameter| contains(parameter.ty.span))
                {
                    if let Some(annotations) = &class.primary_ctor_annotations {
                        self.push_selected_declaration_policies(
                            scope,
                            annotations,
                            &class.primary_ctor_annotation_args,
                            include,
                        );
                    }
                    self.push_selected_declaration_policies(
                        scope,
                        &parameter.annotations,
                        &parameter.annotation_args,
                        include,
                    );
                }
            }
        }
    }

    fn open_type_use_function_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        function: &FunDecl,
        offset: u32,
        include: &dyn Fn(&AnnotationRef) -> bool,
    ) {
        self.push_selected_declaration_policies(
            scope,
            &function.annotations,
            &function.annotation_args,
            include,
        );
        if let Some(parameter) = function
            .params
            .iter()
            .find(|parameter| parameter.span.lo <= offset && offset < parameter.span.hi)
        {
            self.push_selected_declaration_policies(
                scope,
                &parameter.annotations,
                &parameter.annotation_args,
                include,
            );
        }
    }

    fn open_type_use_property_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &PropDecl,
        offset: u32,
        include: &dyn Fn(&AnnotationRef) -> bool,
    ) {
        use crate::types::PropertyAnnotationSite;
        self.push_selected_declaration_policies(
            scope,
            &property.annotations,
            &property.annotation_args,
            &|annotation| {
                include(annotation)
                    && super::lexical_policies::property_declaration_site(annotation)
            },
        );
        if property
            .getter_span
            .is_some_and(|span| span.lo <= offset && offset < span.hi)
        {
            self.push_selected_accessor_policies(
                scope,
                property,
                PropertyAnnotationSite::Getter,
                include,
            );
        }
        if property
            .setter
            .as_ref()
            .is_some_and(|setter| setter.span.lo <= offset && offset < setter.span.hi)
        {
            self.push_selected_accessor_policies(
                scope,
                property,
                PropertyAnnotationSite::Setter,
                include,
            );
            self.push_selected_accessor_policies(
                scope,
                property,
                PropertyAnnotationSite::SetterParameter,
                include,
            );
        }
    }

    /// The smallest file-level declaration this checker enters that contains `offset`. Local and
    /// anonymous classifiers are entered only through their enclosing body, so their occurrences
    /// belong to the enclosing declaration.
    fn type_use_annotation_owner(&self, offset: u32) -> Option<DeclId> {
        self.file
            .decls
            .iter()
            .copied()
            .filter(|&declaration| {
                !self.file.is_local_declaration(declaration)
                    && !self
                        .anonymous_lexical_scope
                        .belongs_to_anonymous_subtree(declaration)
            })
            .map(|declaration| (declaration, declaration_span(self.file, declaration)))
            .filter(|(_, span)| span.lo <= offset && offset < span.hi)
            .min_by_key(|(_, span)| span.hi - span.lo)
            .map(|(declaration, _)| declaration)
    }
}
