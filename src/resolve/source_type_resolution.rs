//! Semantic resolution of source type references.
//!
//! This module owns function-type syntax, use-site projections, and type-alias application. Its
//! callers provide the lexical classifier table and type-parameter scope; later phases consume the
//! resulting semantic `Ty` and never repeat spelling-based resolution.

use crate::ast::{File, TypeRef};
use crate::diag::DiagSink;
use crate::diag::Span;
use crate::diagnostic_wording::unresolved_type_reference;
use crate::types::FunctionTypeKinds;
use crate::types::{type_name, FnAnnotation, FnAnnotationSite, Ty, TyKind, TypeName};

use super::type_parameter_scope::BoundNames;
use super::{Checker, CheckerScope, ClassNames, ClassifierBindingError, SymbolTable, TParams};

fn default_classifier_internal(name: &str) -> Option<TypeName> {
    let name = name.strip_prefix("kotlin.").unwrap_or(name);
    if Ty::from_name(name).is_some()
        || Ty::primitive_array_element(name).is_some()
        || name == "Array"
    {
        return Some(type_name(&format!("kotlin/{name}")));
    }
    None
}

pub(crate) fn classifier_over_default(name: &str, resolved: Option<TypeName>) -> Option<TypeName> {
    let resolved = resolved?;
    (default_classifier_internal(name) != Some(resolved)).then_some(resolved)
}

/// The classifier identity a written name denotes, including a builtin such as `Array` or
/// `kotlin.Array`. Argument lists are not part of that identity: a missing argument does not make
/// the classifier itself unresolved, and a bare builtin is not rejected for having no arguments.
pub(super) fn parameterized_classifier_identity(
    name: &str,
    resolved: Option<TypeName>,
) -> Option<TypeName> {
    resolved.or_else(|| default_classifier_internal(name))
}

/// A parameterized type is always represented by its classifier plus type arguments, including a
/// default-imported classifier such as `Array<T>`. Bare builtin spellings still fall through to
/// their canonical `Ty` leaf (`Int`, `String`, ...).
pub(super) fn typeref_classifier(
    reference: &TypeRef,
    resolved: Option<TypeName>,
) -> Option<TypeName> {
    if reference.targs.is_empty() {
        classifier_over_default(&reference.name, resolved)
    } else {
        parameterized_classifier_identity(&reference.name, resolved)
    }
}

/// A bound-name → JVM-internal resolver over a `SymbolTable`: the merged class-name map, which binds
/// a bare contract/tparam-bound name to its internal for both module and classpath classes (and
/// already carries the Kotlin built-in → JVM mapping, `CharSequence` → `java/lang/CharSequence`).
/// Borrows only the copied `&SymbolTable`, so a caller can hold it while mutating its own state.
pub(crate) fn class_internal_resolver(
    syms: &SymbolTable,
) -> impl Fn(&str) -> Option<TypeName> + '_ {
    move |name: &str| syms.class_names.get(name)
}

pub(super) fn definitely_non_null_binding(binding: Ty) -> Ty {
    if binding == Ty::Null {
        Ty::obj("kotlin/Any")
    } else {
        binding.non_null()
    }
}

/// One normalized source arrow-function type shape.
#[derive(Clone, Copy)]
pub(super) struct FunctionTypeRefShape<'a> {
    pub(super) params: &'a [TypeRef],
    pub(super) ret: Option<&'a TypeRef>,
    pub(super) context_count: usize,
    pub(super) has_receiver: bool,
    pub(super) suspend: bool,
}

pub(super) fn function_type_ref_shape(ty: &TypeRef) -> Option<FunctionTypeRefShape<'_>> {
    if ty.is_function_type_syntax() {
        return Some(FunctionTypeRefShape {
            params: &ty.fun_params,
            ret: ty.arg.as_deref(),
            context_count: (ty.fun_context_count as usize).min(ty.fun_params.len()),
            has_receiver: ty.fun_has_receiver(),
            suspend: ty.fun_suspend(),
        });
    }

    None
}

/// The type-use annotations a written function type carries, from `annotations_at`: the
/// resolved annotation classifiers filed under a type occurrence. Empty for any other type.
///
/// A type's annotations are filed under its first token, which an annotated function type shares
/// with its extension receiver: `@Ann A.() -> Unit` annotates the function type, while
/// `(@Ann A).() -> Unit` annotates the receiver.
pub(crate) fn function_type_annotations(
    reference: &TypeRef,
    annotations_at: &mut dyn FnMut(&TypeRef) -> Vec<TypeName>,
) -> Vec<FnAnnotation> {
    let Some(shape) = function_type_ref_shape(reference) else {
        return Vec::new();
    };
    let mut written = annotations_at(reference)
        .into_iter()
        .map(|annotation| FnAnnotation {
            site: FnAnnotationSite::Type,
            annotation,
        })
        .collect::<Vec<_>>();
    for (index, component) in shape.params.iter().enumerate() {
        if component.span.lo == reference.span.lo {
            continue;
        }
        written.extend(
            annotations_at(component)
                .into_iter()
                .map(|annotation| FnAnnotation {
                    site: FnAnnotationSite::Parameter(index as u32),
                    annotation,
                }),
        );
    }
    if let Some(component) = shape.ret {
        written.extend(
            annotations_at(component)
                .into_iter()
                .map(|annotation| FnAnnotation {
                    site: FnAnnotationSite::Result,
                    annotation,
                }),
        );
    }
    written
}

/// The type-use annotations a function type written in a file's declarations carries, resolved by
/// that file's name universe.
fn declared_function_annotations(reference: &TypeRef, classes: &ClassNames) -> Vec<FnAnnotation> {
    function_type_annotations(reference, &mut |occurrence| {
        classes.type_use_annotations(occurrence.span.lo).to_vec()
    })
}

/// The type-use annotations a header-streamed function type writes, as bound by Pass 1.
pub(crate) fn bound_function_type_annotations(
    headers: &crate::fir::StreamedHeaderModule,
    table: &SymbolTable,
    source: crate::fir::SourceFileId,
    reference: &TypeRef,
) -> Vec<FnAnnotation> {
    function_type_annotations(reference, &mut |occurrence| {
        headers
            .type_use_annotations
            .at(source, occurrence.span.lo)
            .iter()
            .filter_map(|&span| {
                let annotation = crate::ast::AnnotationRef {
                    name: String::new(),
                    at: span.lo,
                    name_end: span.hi,
                    application_end: span.hi,
                    span,
                    property_site: None,
                };
                table.resolved_annotation(source.raw(), &annotation)
            })
            .collect()
    })
}

/// The phase-independent leaf of a `TypeRef`, resolved identically by signature collection, the
/// checker, and lowering: a function type, builtin scalar/`String`/`Unit`, or primitive array.
/// Classifiers, `Array<T>`, and type parameters remain the caller's name-lookup responsibility;
/// nullability is likewise applied by the phase-specific caller.
pub(crate) fn typeref_leaf(
    reference: &TypeRef,
    recurse: &mut dyn FnMut(&TypeRef) -> Ty,
    annotations: Vec<FnAnnotation>,
    kinds: &FunctionTypeKinds,
) -> Option<Ty> {
    if let Some(shape) = function_type_ref_shape(reference) {
        let mut resolve_component = |component: &TypeRef| {
            if component.is_star_projection() {
                Ty::nullable(Ty::obj("kotlin/Any"))
            } else {
                recurse(component)
            }
        };
        let params = shape.params.iter().map(&mut resolve_component).collect();
        let ret = shape.ret.map(&mut resolve_component).unwrap_or(Ty::Unit);
        return Some(kinds.apply(Ty::fun_annotated(
            params,
            ret,
            shape.context_count,
            shape.has_receiver,
            shape.suspend,
            annotations,
        )));
    }
    if let Some(ty) = Ty::from_name(&reference.name) {
        return Some(ty);
    }
    Ty::primitive_array_element(&reference.name).map(Ty::array)
}

/// Apply one source type argument's projection after its leaf was resolved. A star retains its
/// existential readable upper bound without becoming an explicit `out` projection; metadata and
/// generic-signature consumers need that distinction.
pub(crate) fn projected_typeref_argument(
    argument: &TypeRef,
    resolved: Ty,
    star_upper_bound: Ty,
) -> Ty {
    if argument.is_star_projection() {
        Ty::star_projection(star_upper_bound)
    } else if argument.in_projection() {
        Ty::in_projection(resolved)
    } else if argument.out_projection() {
        Ty::out_projection(resolved)
    } else {
        resolved
    }
}

/// Bind classifier formals while computing use-site star upper bounds. A starred argument uses an
/// existential placeholder so another bound—or its own recursive F-bound—cannot expand that
/// parameter through its declaration bound again.
pub(crate) fn projected_classifier_argument_bindings(
    formals: &[String],
    arguments: &[Option<Ty>],
) -> crate::symbol_resolver::GSigBinds {
    let unbounded_star = Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")));
    formals
        .iter()
        .map(crate::types::TyParamName::from)
        .zip(arguments.iter().copied())
        .map(|(formal, argument)| (formal, argument.unwrap_or(unbounded_star)))
        .collect()
}

fn apply_alias_expansion(
    classes: &ClassNames,
    name: &str,
    resolved: TypeName,
    args: &[Ty],
    import_path: bool,
) -> Ty {
    let base = Ty::obj_args_name(resolved, args);
    // An import path resolves a declaration identity; it is not a use of the alias as a type and
    // therefore supplies no type arguments to the expansion.
    if import_path {
        return base;
    }
    let Some(alias) = classes.alias_expansion(name) else {
        return base;
    };
    // The template describes one classifier: the alias target. A spelling that resolved to a
    // nested/inherited classifier or a same-named class from another package keeps its own shape.
    // Only the use site knows which classifier won the complete lookup.
    if alias.target != resolved {
        return base;
    }
    let Some(expansion) = alias.apply(args) else {
        // The signature pass reports the bad argument count at its written argument list.
        return Ty::Error;
    };
    crate::trace_compiler!(
        "signature",
        "apply typealias spelling={} identity={:?} target={:?} formals={:?} arguments={args:?} template={:?} expansion={expansion:?}",
        name,
        alias.identity,
        alias.target,
        alias.formals,
        alias.expansion,
    );
    expansion
}

/// Resolve the receiver of an associated `companion fun/val Alias.name` declaration. This names a
/// classifier namespace, not an applied value type, so a generic alias needs no use-site arguments
/// and aliases with different fixed arguments associate with the same expanded classifier.
pub(super) fn associated_companion_receiver_ty(
    file: &File,
    receiver: &TypeRef,
    classes: &ClassNames,
    tparams: &TParams,
    diags: &mut DiagSink,
) -> Ty {
    associated_companion_receiver_ty_from_spelling(
        receiver,
        file.alias_spellings.get(&receiver.span),
        classes,
        tparams,
        diags,
    )
}

pub(super) fn associated_companion_receiver_ty_from_spelling(
    receiver: &TypeRef,
    source_spelling: Option<&TypeRef>,
    classes: &ClassNames,
    tparams: &TParams,
    diags: &mut DiagSink,
) -> Ty {
    let spelling = source_spelling.unwrap_or(receiver);
    if spelling.targs.is_empty() {
        if let Some(alias) = classes.alias_expansion(&spelling.name) {
            return Ty::obj_name(alias.target);
        }
    }
    ty_of_ref(receiver, classes, tparams, diags)
}

pub(super) fn ty_of_ref(
    reference: &TypeRef,
    classes: &ClassNames,
    tparams: &TParams,
    diags: &mut DiagSink,
) -> Ty {
    ty_of_ref_with(reference, classes, tparams, diags)
}

pub(super) fn type_argument_of_ref(
    argument: &TypeRef,
    classes: &ClassNames,
    tparams: &TParams,
    diags: &mut DiagSink,
) -> Ty {
    let ty = ty_of_ref_with(argument, classes, tparams, diags);
    projected_typeref_argument(argument, ty, Ty::nullable(Ty::obj("kotlin/Any")))
}

/// Apply a function-type alias template when the spelling has no classifier binding. Class-target
/// aliases are folded into the name map; an alias such as `typealias Listener = (String) -> Unit`
/// has no classifier to fold, so its recorded expansion is substituted here.
fn function_alias_expansion_use(
    reference: &TypeRef,
    classes: &ClassNames,
    tparams: &TParams,
    diags: &mut DiagSink,
) -> Option<Ty> {
    if reference.is_import() {
        return None;
    }
    let alias = classes.alias_expansion(&reference.name)?;
    let args = reference
        .targs
        .iter()
        .map(|argument| type_argument_of_ref(argument, classes, tparams, diags))
        .collect::<Vec<_>>();
    Some(apply_alias_expansion(
        classes,
        &reference.name,
        alias.target,
        &args,
        false,
    ))
}

pub(super) fn ty_of_ref_with(
    reference: &TypeRef,
    classes: &ClassNames,
    tparams: &TParams,
    diags: &mut DiagSink,
) -> Ty {
    let without_package_arguments =
        classes
            .classifier_segment(&reference.name)
            .and_then(|segment| {
                super::package_qualifier_type_arguments::without_package_arguments(
                    reference, segment,
                )
            });
    let reference = without_package_arguments.as_ref().unwrap_or(reference);
    if reference.definitely_non_null() && !tparams.contains(&reference.name) {
        diags.error(
            reference.span,
            "a definitely non-null type must use a type parameter on the left of '& Any'",
        );
        return Ty::Error;
    }
    let (resolved_classifier, failed_binding) = match classes.classifier_binding(&reference.name) {
        Ok(classifier) => (Some(classifier), None),
        Err(failure) => (None, Some(failure)),
    };
    let scoped = if tparams.contains(&reference.name) {
        Some(tparams.bound(&reference.name))
    } else {
        typeref_classifier(reference, resolved_classifier).map(|internal| {
            // A parameterless alias may still expand to a parameterized target whose arguments all
            // come from its right-hand side, so empty use-site arguments still enter this operation.
            let args = reference
                .targs
                .iter()
                .map(|argument| type_argument_of_ref(argument, classes, tparams, diags))
                .collect::<Vec<_>>();
            apply_alias_expansion(
                classes,
                &reference.name,
                internal,
                &args,
                reference.is_import(),
            )
        })
    };
    // Arrow/receiver-function syntax is already a semantic function type. The parser also retains
    // its physical `FunctionN` spelling for metadata/emission, but a real stdlib classifier under
    // that name must not replace the arrow's receiver/context/suspend shape.
    let function_syntax = !reference.fun_params.is_empty() || reference.name == "<fun>";
    let base = if function_syntax {
        typeref_leaf(
            reference,
            &mut |nested| ty_of_ref_with(nested, classes, tparams, diags),
            declared_function_annotations(reference, classes),
            classes.function_type_kinds(),
        )
        .expect("function syntax must produce a semantic function type")
    } else if let Some(ty) = scoped {
        ty
    } else if let Some(ty) = typeref_leaf(
        reference,
        &mut |nested| ty_of_ref_with(nested, classes, tparams, diags),
        declared_function_annotations(reference, classes),
        classes.function_type_kinds(),
    ) {
        ty
    } else if let Some(internal) = resolved_classifier.or_else(|| classes.get(&reference.name)) {
        if let Some(primitive) = internal.strip_prefix("__ty/") {
            Ty::from_name(&primitive).unwrap_or(Ty::Error)
        } else {
            // A classpath alias may name a target with a different argument list (`Lens<S, A>` =
            // `PLens<S, S, A, A>`). Substitute through the recorded template instead of attaching
            // the use-site arguments directly to the target classifier.
            let args = reference
                .targs
                .iter()
                .map(|argument| type_argument_of_ref(argument, classes, tparams, diags))
                .collect::<Vec<_>>();
            apply_alias_expansion(
                classes,
                &reference.name,
                internal,
                &args,
                reference.is_import(),
            )
        }
    } else if let Some(expanded) =
        (!matches!(failed_binding, Some(ClassifierBindingError::Ambiguous(_)),))
            .then(|| function_alias_expansion_use(reference, classes, tparams, diags))
            .flatten()
    {
        // A function-type alias has no classifier, but its source spelling still selects the
        // signature-collection template above. Ambiguous classifier lookup must never reach it.
        expanded
    } else {
        match failed_binding {
            // The signature pass reports an ambiguous classifier with its candidates.
            Some(ClassifierBindingError::Ambiguous(_)) => {}
            Some(ClassifierBindingError::Unresolved(segment)) => {
                diags.report_error(
                    classes.type_segment_span(reference.span, segment.index),
                    unresolved_type_reference(&segment.name),
                );
            }
            None => {
                diags.report_error(reference.span, unresolved_type_reference(&reference.name));
            }
        }
        Ty::Error
    };
    if function_syntax {
        let written = classes.written_type_span(reference.span);
        report_suspend_kind_conflict(classes.function_type_kinds(), base, written, diags);
    }
    let base = if reference.definitely_non_null() {
        match base.kind() {
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => {
                base.with_symbol_bound(bound.non_null())
            }
            _ => base,
        }
    } else {
        base
    };
    if reference.nullable() && base != Ty::Error {
        return Ty::nullable(base);
    }
    base
}

/// Report `reference` when the function type it wrote asks for two kinds.
fn report_suspend_kind_conflict(
    kinds: &FunctionTypeKinds,
    written: Ty,
    span: Span,
    diags: &mut DiagSink,
) {
    let Some(annotation) = kinds.suspend_conflict(written) else {
        return;
    };
    let annotation = annotation.render();
    let name = annotation.rsplit(['/', '.']).next().unwrap_or(&annotation);
    diags.error(
        span,
        format!(
            "multiple function type conversions are prohibited for a single type. \
             Detected type conversions: [suspend, @{name}]"
        ),
    );
}

impl BoundNames for ClassNames {
    fn classifier(&self, name: &str) -> Option<TypeName> {
        // A function type alias is no classifier in the name map; its binding is the alias itself,
        // whose target a checked scope selects for the same spelling.
        self.get(name)
            .or_else(|| self.alias_expansion(name).map(|alias| alias.target))
    }

    fn alias(&self, name: &str, target: TypeName) -> Option<(Vec<String>, Ty)> {
        self.alias_expansion(name)
            .filter(|alias| alias.target == target)
            .map(|alias| (alias.formals.clone(), alias.expansion))
    }

    fn function_annotations(&self, reference: &TypeRef) -> Vec<FnAnnotation> {
        declared_function_annotations(reference, self)
    }

    fn function_type_kinds(&self) -> FunctionTypeKinds {
        ClassNames::function_type_kinds(self).clone()
    }
}

/// How a bound's classifier name binds.
type ClassifierOf<'a> = &'a dyn Fn(&str) -> Option<TypeName>;

/// A written bound read in a checked scope.
pub(super) struct CheckedBoundNames<'a, 'c> {
    checker: &'a Checker<'c>,
    scope: &'a CheckerScope<'a>,
    /// The classifier binding, when it is not the scope's own selection.
    classifier: Option<ClassifierOf<'a>>,
}

impl BoundNames for CheckedBoundNames<'_, '_> {
    fn classifier(&self, name: &str) -> Option<TypeName> {
        match self.classifier {
            Some(classifier) => classifier(name),
            None => self.checker.select_classifier(self.scope, name).found(),
        }
    }

    fn alias(&self, name: &str, _: TypeName) -> Option<(Vec<String>, Ty)> {
        // The alias travels on the classifier binding that won the scope tower.
        let (_, _, alias, _) = self.checker.select_classifier_binding(self.scope, name);
        alias.map(|alias| (alias.formals, alias.expansion))
    }

    fn function_annotations(&self, reference: &TypeRef) -> Vec<FnAnnotation> {
        self.checker
            .written_function_annotations(self.scope, reference)
    }

    fn function_type_kinds(&self) -> FunctionTypeKinds {
        self.checker.native_plugins.function_type_kinds().clone()
    }
}

/// A written bound read in a streamed declaration's header.
pub(super) struct StreamedBoundNames<'a, F, A> {
    pub(super) headers: &'a crate::fir::StreamedHeaderModule,
    pub(super) table: &'a SymbolTable,
    pub(super) source: crate::fir::SourceFileId,
    pub(super) classifier: F,
    pub(super) alias: A,
}

impl<F, A> BoundNames for StreamedBoundNames<'_, F, A>
where
    F: Fn(&str) -> Option<TypeName>,
    A: Fn(&str) -> Option<(TypeName, Vec<String>, Ty)>,
{
    fn classifier(&self, name: &str) -> Option<TypeName> {
        (self.classifier)(name)
    }

    fn alias(&self, name: &str, _: TypeName) -> Option<(Vec<String>, Ty)> {
        // As the checked scope's: the alias travels on the winning classifier binding.
        (self.alias)(name).map(|(_, formals, expansion)| (formals, expansion))
    }

    fn function_annotations(&self, reference: &TypeRef) -> Vec<FnAnnotation> {
        bound_function_type_annotations(self.headers, self.table, self.source, reference)
    }

    fn function_type_kinds(&self) -> FunctionTypeKinds {
        self.table.function_type_kinds().clone()
    }
}

impl<'c> Checker<'c> {
    pub(super) fn bound_names<'a>(
        &'a self,
        scope: &'a CheckerScope<'a>,
    ) -> CheckedBoundNames<'a, 'c> {
        CheckedBoundNames {
            checker: self,
            scope,
            classifier: None,
        }
    }

    /// [`Self::bound_names`] binding classifiers through `classifier`.
    pub(super) fn bound_names_through<'a>(
        &'a self,
        scope: &'a CheckerScope<'a>,
        classifier: ClassifierOf<'a>,
    ) -> CheckedBoundNames<'a, 'c> {
        CheckedBoundNames {
            checker: self,
            scope,
            classifier: Some(classifier),
        }
    }
}

impl Checker<'_> {
    /// A written function type, with its components resolved in `scope` and the type-use
    /// annotations it carries bound by the normal scope and import rules.
    pub(super) fn written_function_type(
        &mut self,
        scope: &CheckerScope<'_>,
        reference: &TypeRef,
    ) -> Option<Ty> {
        let annotations = self.written_function_annotations(scope, reference);
        let kinds = self.native_plugins.function_type_kinds();
        let written = typeref_leaf(
            reference,
            &mut |component| self.type_ref_ty(scope, component),
            annotations,
            &kinds,
        );
        if let Some(ty) = written {
            let span = self.file.written_type_span(reference.span);
            report_suspend_kind_conflict(&kinds, ty, span, self.diags);
        }
        written
    }

    /// [`Self::written_function_type`] for a speculative resolution that reports nothing.
    pub(super) fn written_function_type_silent(
        &self,
        scope: &CheckerScope<'_>,
        reference: &TypeRef,
    ) -> Option<Ty> {
        let annotations = self.written_function_annotations(scope, reference);
        let kinds = self.native_plugins.function_type_kinds();
        typeref_leaf(
            reference,
            &mut |component| self.type_ref_ty_silent(scope, component),
            annotations,
            &kinds,
        )
    }

    fn written_function_annotations(
        &self,
        scope: &CheckerScope<'_>,
        reference: &TypeRef,
    ) -> Vec<FnAnnotation> {
        function_type_annotations(reference, &mut |occurrence| {
            self.file
                .type_annotations
                .get(&occurrence.span.lo)
                .into_iter()
                .flatten()
                .filter_map(|annotation| self.annotation_identity_in_scope(scope, annotation))
                .collect()
        })
    }
}
