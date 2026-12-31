//! Compiler plugins' frontend class rules.
//!
//! kotlinc's plugins register FIR checkers of their own: kotlinx.serialization rejects a
//! `@Transient` property without an initializer before any code is generated. krusty runs the
//! same rules here, on the class being checked, so a class a plugin rejects is reported with the
//! plugin's diagnostic and never reaches backend generation.
//!
//! The plugin sees resolved annotation identities, read from the applications this checker has
//! just validated: an import alias or a `typealias` of an annotation is the annotation it names,
//! and an unrelated annotation class with the same simple name is not. This runs while the
//! class's syntax is live, so nothing about the declaration has to survive syntax release to be
//! checked.

use super::*;
use crate::ast::TypeRef;
use crate::plugins::{
    FrontendClassCheckContext, FrontendClassifierUse, FrontendPropertyFacts, FrontendTypeUse,
};
use crate::spelling::{Spelled, TypeUseAnnotation};

/// What in the source writes one node of a property's type.
#[derive(Clone, Copy)]
enum TypeSource<'a> {
    Written(&'a TypeRef),
    /// Supplied by a type alias: `template` is the alias's right-hand side at this node, whose
    /// `formals` stand for the application's written `arguments`.
    Expanded {
        template: Ty,
        formals: &'a [String],
        arguments: &'a [TypeRef],
    },
    /// Inferred from an initializer, which stands for the type but for none of its arguments.
    Inferred(Span),
    Unwritten,
}

impl<'a> TypeSource<'a> {
    /// Argument `index` of an alias's right-hand side node.
    fn expanded(
        template: Ty,
        index: usize,
        formals: &'a [String],
        arguments: &'a [TypeRef],
    ) -> Self {
        template
            .non_null()
            .type_args()
            .get(index)
            .map_or(Self::Unwritten, |&argument| Self::Expanded {
                template: unprojected(argument).0,
                formals,
                arguments,
            })
    }
}

/// The type under a use-site projection, and whether it was `*` (then its parameter's bound).
fn unprojected(argument: Ty) -> (Ty, bool) {
    match argument.kind() {
        crate::types::TyKind::OutProjection(inner) | crate::types::TyKind::InProjection(inner) => {
            (inner, false)
        }
        crate::types::TyKind::StarProjection(bound) => (bound, true),
        _ => (argument, false),
    }
}

/// The reference writing type argument `index` of `reference`.
fn written_argument(reference: &TypeRef, index: usize) -> Option<&TypeRef> {
    match &reference.arg {
        Some(element) if reference.targs.is_empty() => (index == 0).then_some(element.as_ref()),
        _ => reference.targs.get(index),
    }
}

impl Checker<'_> {
    pub(super) fn check_plugin_class_rules(
        &mut self,
        scope: &CheckerScope<'_>,
        cl: &ClassDecl,
        owner: Option<TypeName>,
    ) {
        // Only the authoritative pass reports: capture discovery, type inference on demand and
        // the restricted passes re-enter a class without owning its diagnostics.
        if self.native_plugins.is_empty()
            || self.discover_anonymous_captures
            || self.inference_only
            || !matches!(self.fragment, SourceFragmentMode::Complete)
        {
            return;
        }
        let mut annotations = Vec::with_capacity(cl.annotations.len());
        let mut annotation_class_arguments = Vec::new();
        for annotation in &cl.annotations {
            let Some(identity) = self.annotation_identity_in_scope(scope, annotation) else {
                continue;
            };
            let ordinal = u32::try_from(annotations.len()).expect("annotation count fits u32");
            annotations.push(identity);
            if let Some(applied) = self
                .applied_annotations
                .get(&(annotation.span.lo, annotation.span.hi))
            {
                annotation_class_arguments.extend(applied.values.iter().filter_map(
                    |(_, value)| {
                        match value {
                            crate::types::AnnotationValue::Class(ty) => ty
                                .kotlin_class_internal()
                                .map(|classifier| (ordinal, classifier)),
                            _ => None,
                        }
                    },
                ));
            }
        }
        let constructor_properties = cl
            .props
            .iter()
            .filter(|parameter| parameter.is_property)
            .map(|parameter| FrontendPropertyFacts {
                annotations: self.annotation_identities(scope, &parameter.annotations),
                type_annotations: self.type_use_annotation_identities(scope, Some(&parameter.ty)),
                has_backing_field: true,
                has_initializer: parameter.default.is_some(),
                is_lateinit: false,
                declaration_span: parameter.declaration_span,
                type_use: self.property_type_use(
                    scope,
                    owner,
                    &parameter.name,
                    Some(&parameter.ty),
                    None,
                ),
            })
            .collect::<Vec<_>>();
        let properties = constructor_properties
            .into_iter()
            .chain(cl.body_props.iter().map(|property| FrontendPropertyFacts {
                annotations: self.annotation_identities(scope, &property.annotations),
                type_annotations: self.type_use_annotation_identities(scope, property.ty.as_ref()),
                has_backing_field: !property.is_abstract
                    && !property.is_external
                    && property.delegate.is_none()
                    && (property.getter.is_none()
                        || property.getter_reads_field
                        || property.init.is_some()
                        || property.explicit_backing_field.is_some()),
                has_initializer: property.init.is_some(),
                is_lateinit: property.is_lateinit,
                declaration_span: property.declaration_span,
                type_use: self.property_type_use(
                    scope,
                    owner,
                    &property.name,
                    property.ty.as_ref(),
                    property.init,
                ),
            }))
            .collect::<Vec<_>>();
        let kind = if cl.is_annotation() {
            crate::libraries::TypeKind::Annotation
        } else if cl.is_singleton() {
            crate::libraries::TypeKind::Object
        } else if cl.is_enum() {
            crate::libraries::TypeKind::Enum
        } else if cl.is_interface() {
            crate::libraries::TypeKind::Interface
        } else {
            crate::libraries::TypeKind::Class
        };
        let source = crate::fir::SourceFileId::from_raw(self.file_index);
        let file_annotations = self
            .resolved_index
            .map_or(&[][..], |index| index.file_applied_annotations(source));
        let file_served_classifiers = self
            .resolved_index
            .into_iter()
            .flat_map(|index| index.file_served_classes(source))
            .filter_map(|(_, served)| served.non_null().kotlin_class_internal())
            .collect::<Vec<_>>();
        let context = FrontendClassCheckContext {
            file_annotations,
            file_served_classifiers: &file_served_classifiers,
            kind,
            annotations: &annotations,
            name_span: cl.name_span,
            annotation_class_arguments: &annotation_class_arguments,
            properties: &properties,
        };
        for diagnostic in self
            .native_plugins
            .host(self.session.module_name())
            .check_frontend_class(&context)
        {
            self.diags.frontend_plugin_diagnostic(diagnostic);
        }
    }

    /// The type of the property `name`: as its reference writes it, or else as inferred from
    /// `initializer`.
    fn property_type_use(
        &self,
        scope: &CheckerScope<'_>,
        owner: Option<TypeName>,
        name: &str,
        reference: Option<&TypeRef>,
        initializer: Option<ExprId>,
    ) -> Option<FrontendTypeUse> {
        let ty = self
            .resolver()
            .classifier(owner?)?
            .declared_callables
            .get(name)?
            .properties()
            .first()?
            .ty;
        let source = match (reference, initializer) {
            (Some(reference), _) => TypeSource::Written(reference),
            (None, Some(initializer)) => {
                TypeSource::Inferred(self.file.expr_spans[initializer.0 as usize])
            }
            (None, None) => TypeSource::Unwritten,
        };
        Some(self.type_use(scope, ty, source, None))
    }

    fn type_use(
        &self,
        scope: &CheckerScope<'_>,
        ty: Ty,
        source: TypeSource<'_>,
        spelled: Option<&Spelled>,
    ) -> FrontendTypeUse {
        // A node an alias's right-hand side gives to one of its formals is written by the
        // application's argument, and kotlinc keeps only that argument's annotations.
        let substitution = match source {
            TypeSource::Expanded {
                template,
                formals,
                arguments,
            } => template
                .non_null()
                .ty_param_name()
                .and_then(|name| formals.iter().position(|formal| formal == name))
                .and_then(|index| arguments.get(index)),
            _ => None,
        };
        let (source, spelled) = substitution.map_or((source, spelled), |argument| {
            (TypeSource::Written(argument), None)
        });
        let written = match source {
            TypeSource::Written(reference) => Some(reference),
            _ => None,
        };
        let alias = written.and_then(|reference| {
            self.select_type_classifier_binding(scope, &reference.name)
                .2
        });
        // Those written here, then those a type alias gives this node.
        let annotations = written
            .and_then(|reference| self.file.type_annotations.get(&reference.span.lo))
            .into_iter()
            .flatten()
            .filter_map(|annotation| self.annotation_identity_in_scope(scope, annotation))
            .chain(
                spelled
                    .into_iter()
                    .chain(alias.as_ref().map(|alias| &alias.expansion_spelling))
                    .flat_map(|spelled| {
                        spelled
                            .annotations
                            .iter()
                            .chain(&spelled.expansion_annotations)
                    })
                    .filter_map(|annotation| self.spelled_annotation(scope, annotation)),
            )
            .collect();
        let arguments = ty
            .non_null()
            .type_args()
            .iter()
            .enumerate()
            .map(|(index, argument)| {
                let (argument, star) = unprojected(*argument);
                let source = match (source, &alias) {
                    (TypeSource::Written(reference), Some(alias)) => TypeSource::expanded(
                        alias.expansion,
                        index,
                        &alias.formals,
                        &reference.targs,
                    ),
                    (TypeSource::Written(reference), None) => written_argument(reference, index)
                        .map_or(TypeSource::Unwritten, TypeSource::Written),
                    (
                        TypeSource::Expanded {
                            template,
                            formals,
                            arguments,
                        },
                        _,
                    ) => TypeSource::expanded(template, index, formals, arguments),
                    (TypeSource::Inferred(_) | TypeSource::Unwritten, _) => TypeSource::Unwritten,
                };
                let spelled = alias
                    .as_ref()
                    .map(|alias| &alias.expansion_spelling)
                    .or(spelled)
                    .and_then(|spelled| spelled.args.get(index));
                FrontendTypeUse {
                    star,
                    ..self.type_use(scope, argument, source, spelled)
                }
            })
            .collect();
        FrontendTypeUse {
            star: false,
            ty,
            rendered: self.diagnostic_type_name(ty, &[]),
            span: match source {
                // A projected argument is written from its `out`/`in`.
                TypeSource::Written(reference) => Some(
                    self.file
                        .type_projection_spans
                        .get(&reference.span)
                        .map_or(reference.span, |projection| {
                            Span::new(projection.lo, reference.span.hi)
                        }),
                ),
                TypeSource::Inferred(span) => Some(span),
                TypeSource::Expanded { .. } | TypeSource::Unwritten => None,
            },
            annotations,
            classifier: self.classifier_use(ty),
            arguments,
        }
    }

    fn spelled_annotation(
        &self,
        scope: &CheckerScope<'_>,
        annotation: &TypeUseAnnotation,
    ) -> Option<TypeName> {
        match annotation {
            TypeUseAnnotation::Checked(annotation) => Some(annotation.annotation),
            // Only a body's own type alias is still unsealed, and it is in this file.
            TypeUseAnnotation::Bound(occurrence) => self
                .file
                .type_annotations
                .values()
                .flatten()
                .find(|annotation| annotation.span == occurrence.span)
                .and_then(|annotation| self.annotation_identity_in_scope(scope, annotation)),
        }
    }

    /// What `ty`'s classifier declares about itself; `None` for a type parameter or function type.
    fn classifier_use(&self, ty: Ty) -> Option<FrontendClassifierUse> {
        let ty = ty.non_null();
        if ty.ty_param_name().is_some() || matches!(ty.kind(), crate::types::TyKind::Fun(_)) {
            return None;
        }
        let name = ty.kotlin_class_internal()?;
        let classifier = self.resolver().classifier(name)?;
        let annotations = classifier
            .annotations
            .iter()
            .map(|annotation| annotation.annotation)
            .collect::<Vec<_>>();
        let meta_annotations = annotations
            .iter()
            .filter_map(|&annotation| self.resolver().classifier(annotation))
            .flat_map(|annotation| {
                annotation
                    .annotations
                    .iter()
                    .map(|meta| meta.annotation)
                    .collect::<Vec<_>>()
            })
            .collect();
        Some(FrontendClassifierUse {
            name,
            kind: classifier.kind,
            is_abstract: classifier.inheritance.is_abstract,
            annotations,
            meta_annotations,
        })
    }

    fn annotation_identities(
        &self,
        scope: &CheckerScope<'_>,
        annotations: &[AnnotationRef],
    ) -> Vec<TypeName> {
        annotations
            .iter()
            .filter_map(|annotation| self.annotation_identity_in_scope(scope, annotation))
            .collect()
    }

    /// The type-use annotations written anywhere in `ty`, its arguments' included, in source order.
    fn type_use_annotation_identities(
        &self,
        scope: &CheckerScope<'_>,
        ty: Option<&crate::ast::TypeRef>,
    ) -> Vec<TypeName> {
        let Some(ty) = ty else {
            return Vec::new();
        };
        let mut annotations = self
            .file
            .type_annotations
            .iter()
            .filter(|(&start, _)| ty.span.lo <= start && start < ty.span.hi)
            .flat_map(|(_, annotations)| annotations)
            .collect::<Vec<_>>();
        annotations.sort_by_key(|annotation| annotation.span.lo);
        annotations
            .into_iter()
            .filter_map(|annotation| self.annotation_identity_in_scope(scope, annotation))
            .collect()
    }
}
