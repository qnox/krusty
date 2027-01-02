//! Class-supertype validity after the frontend has selected the exact superclass identity.

use super::abstract_obligations::{UnimplementedDeclaration, UnimplementedMember};
use super::checker_module_symbols::CheckerModuleSymbols;
use super::{class_declaration_label, declaration_rendering, Checker};
use crate::ast::{ClassDecl, Decl, DeclId, File};
use crate::diag::Span;
use crate::fir::{DeclarationFlags, DeclarationId, StreamedModuleSymbols};
use crate::kotlin_version::KotlinVersion;
use crate::symbol_source::CompositeSource;
use crate::types::{Ty, TypeName};

const FINAL_SUPERTYPE: &str = "this type is final, so it cannot be extended.";
const SUPERTYPE_WITHOUT_PRIMARY: &str =
    "supertype initialization is impossible without a primary constructor.";

impl Checker<'_> {
    /// Report the context clause a class declared although `ContextParameters` is on.
    pub(super) fn check_class_context_clause(&mut self, class: &ClassDecl) {
        if self.discover_anonymous_captures || self.signature_defaults_only {
            return;
        }
        let Some(clause) = &class.rejected_context else {
            return;
        };
        self.diags.error(
            clause.span,
            "context parameters on classes are unsupported.".to_owned(),
        );
        for &span in &clause.unnamed {
            self.diags.error(
                span,
                "context parameters must be named. Use '_' to declare an anonymous context parameter."
                    .to_owned(),
            );
        }
    }

    /// Report mixed function supertypes from the checked types of the written parent references.
    pub(super) fn check_class_function_supertypes(
        &mut self,
        class: &ClassDecl,
        declaration: Option<DeclarationId>,
    ) {
        if self.discover_anonymous_captures || self.signature_defaults_only {
            return;
        }
        let written = class
            .supertypes
            .iter()
            .map(|reference| reference.span)
            .chain(class.base_class_span);
        let Some(span) = written
            .clone()
            .map(|span| span.lo)
            .min()
            .and_then(|anchor| self.file.written_supertype_lists.get(&anchor))
            .copied()
        else {
            return;
        };
        let parents = written.filter_map(|span| {
            let key = (span.lo, span.hi);
            let ty = self.resolved_type_tys.get(&key).copied()?;
            (!ty.mentions_error()).then_some(ty)
        });
        // Expect declarations keep the common hierarchy. Platform diagnostics on every other
        // declaration see the leaf's actualized hierarchy, including classes written in common.
        let mixed = if let (Some(index), CheckerModuleSymbols::Streamed(lexical_module)) =
            (self.resolved_index, &self.module)
        {
            let is_expect = declaration
                .and_then(|declaration| index.declaration_header(declaration))
                .is_some_and(|header| header.flags.has(DeclarationFlags::EXPECT));
            let leaf = index
                .source_fragments()
                .compiled_leaf_source()
                .filter(|_| !is_expect);
            let leaf_module = leaf
                .filter(|&source| source != self.file_index)
                .map(|source| StreamedModuleSymbols::for_file(index, source));
            let module = leaf_module.as_ref().unwrap_or(lexical_module);
            let libraries = leaf.map_or(self.libraries, |source| {
                index
                    .source_fragments()
                    .libraries(source, self.compilation_libraries)
            });
            let source = CompositeSource::new(vec![module, libraries]);
            let project = |parent: Ty| {
                leaf.and_then(|_| parent.kotlin_class_internal())
                    .and_then(|owner| module.expect_actual_alias(owner))
                    .and_then(|alias| alias.apply(parent.type_args()))
                    .unwrap_or(parent)
            };
            mixes_function_supertypes(parents.map(project), |applied| {
                let mut parents = self.body_local_supertypes(applied);
                let inherited = module
                    .checked_written_parents(applied)
                    .unwrap_or_else(|| crate::symbol_resolver::direct_supertypes(&source, applied));
                parents.extend(inherited);
                parents.into_iter().map(project).collect()
            })
        } else {
            mixes_function_supertypes(parents, |applied| {
                crate::assignable::TypeOracle::direct_supertypes(self, applied)
            })
        };
        if mixed {
            self.diags.error_named(
                span,
                crate::diag::names::MIXING_SUSPEND_AND_NON_SUSPEND_SUPERTYPES,
                "Mixing suspend and non-suspend supertypes is not allowed.",
            );
        }
    }

    /// Whether the class has a direct supertype whose obligations are checked here: an abstract
    /// superclass, or an interface of a class whose members are published before its body is
    /// checked, emitted in another unit than this file. A body-local class publishes its member
    /// extensions only when its enclosing body finishes, so its interface obligations wait for
    /// that publication.
    fn has_checked_supertype_emitted_elsewhere(
        &self,
        declaration: DeclId,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) -> bool {
        // A supertype this module declares is checked with its own declaration; the interface
        // obligations checked here are those of an interface whose whole hierarchy a dependency or
        // the platform declares.
        let declared_by_a_dependency = |supertype: TypeName| {
            let source = self.fed_source();
            crate::symbol_resolver::applied_hierarchy(&source, Ty::obj_name(supertype))
                .iter()
                .all(|(owner, _, _)| {
                    self.resolved_type_name(*owner)
                        .is_none_or(|shape| shape.source_file.is_none())
                })
        };
        self.selected_superclass(class, current_owner).is_some_and(
            |(_, superclass, separate_emission)| {
                separate_emission
                    && self
                        .resolver()
                        .classifier(superclass)
                        .is_some_and(|shape| shape.inheritance.is_abstract)
            },
        ) || !(self.file.is_local_declaration(declaration)
            || self.file.is_anonymous_object_class(declaration))
            && current_owner.is_some_and(|owner| {
                // A supertype counts when it names a classifier with the arguments it declares: an
                // argument that does not resolve (`List<Unres>`) leaves the classifier's
                // obligations, a wrong number of arguments (`Comparable`) names no usable type.
                crate::symbol_resolver::direct_supertypes(&self.fed_source(), Ty::obj_name(owner))
                    .into_iter()
                    .filter_map(|supertype| {
                        let internal = supertype.non_null().kotlin_class_internal()?;
                        let shape = self.resolver().classifier(internal)?;
                        (shape.kind == crate::libraries::TypeKind::Interface
                            && supertype.non_null().type_args().len() == shape.type_params.len())
                        .then_some(internal)
                    })
                    .any(declared_by_a_dependency)
            })
    }

    /// The class's own identity, its selected superclass, and whether that superclass is emitted
    /// in another unit than this file.
    fn selected_superclass(
        &self,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) -> Option<(TypeName, TypeName, bool)> {
        let owner = current_owner?;
        class.base_class.as_ref()?;
        let superclass = self
            .applied_declared_supertype(owner)?
            .kotlin_class_internal()?;
        Some((
            owner,
            superclass,
            self.resolved_type_name(superclass)
                .is_none_or(|shape| shape.source_file != Some(self.file_index)),
        ))
    }

    /// Validate the class's selected superclass. The abstract members it leaves unimplemented are
    /// checked here too, unless `abstract_members_later`: a body-local class's methods are
    /// normalized only on its own walk, and a method whose result its body infers implements its
    /// obligation only once that body is checked, so its walk calls
    /// [`Self::check_class_abstract_members`] after the methods instead.
    pub(super) fn validate_class_superclass(
        &mut self,
        declaration: DeclId,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
        abstract_members_later: bool,
    ) {
        if !self.discover_anonymous_captures
            && !self.signature_defaults_only
            && !self.fragment.is_type_use_annotations()
        {
            self.check_local_annotation_class(declaration, class, abstract_members_later);
            self.check_supertype_projections(class);
            self.check_uninitialized_and_singleton_supertypes(declaration, class, current_owner);
        }
        let Some((_, superclass, separate_emission)) =
            self.selected_superclass(class, current_owner)
        else {
            if !abstract_members_later {
                self.check_class_abstract_members(declaration, class, current_owner);
            }
            return;
        };

        let shape = self.resolver().classifier(superclass);
        let inheritance = shape.as_ref().map(|shape| shape.inheritance);
        crate::trace_compiler!(
            "resolve",
            "superclass capability class={} declaration={declaration:?} superclass={} separate_emission={separate_emission} inheritance={inheritance:?}",
            class.name,
            superclass.render(),
        );
        let cyclic_header = self.has_cyclic_supertype_diagnostic(class);
        let diagnostic = match &shape {
            _ if cyclic_header || class.is_enum() => None,
            // An entry's body is the one subclass its enum admits.
            _ if self.file.enum_entry_classes.contains(&declaration) => None,
            // An object is reported with the written supertypes, and so is an interface called
            // as a constructor.
            Some(shape)
                if matches!(
                    shape.kind,
                    crate::libraries::TypeKind::Object | crate::libraries::TypeKind::Interface
                ) =>
            {
                None
            }
            Some(shape) if !shape.inheritance.is_extensible => {
                Some(if shape.kind == crate::libraries::TypeKind::Class {
                    (
                        self.file
                            .written_type_span(class.base_class_span.unwrap_or(class.span)),
                        FINAL_SUPERTYPE.into(),
                    )
                } else {
                    let superclass = superclass.render();
                    (
                        class.span,
                        format!(
                            "krusty: superclass '{superclass}' cannot be subclassed: it is not extensible"
                        ),
                    )
                })
            }
            _ => None,
        };
        if let Some((span, message)) = diagnostic {
            self.diags.error(span, message);
        }
        if !abstract_members_later {
            self.check_class_abstract_members(declaration, class, current_owner);
        }
    }

    fn has_cyclic_supertype_diagnostic(&self, class: &ClassDecl) -> bool {
        self.diags.diags.iter().any(|diagnostic| {
            diagnostic.file == self.file_index
                && class.span.lo <= diagnostic.span.lo
                && diagnostic.span.hi <= class.span.hi
                && diagnostic.name == Some(crate::diag::names::CYCLIC_INHERITANCE_HIERARCHY)
        })
    }

    fn enclosing_classifier(&self, id: DeclId) -> Option<DeclId> {
        self.file.hoisted_classifier_owner(id).or_else(|| {
            self.file
                .local_class_nested
                .iter()
                .find(|(_, nested)| nested.contains(&id))
                .and_then(|(statement, _)| self.file.local_class_decls.get(statement))
                .copied()
        })
    }

    fn is_in_local_classifier_context(&self, declaration: DeclId) -> bool {
        let mut current = Some(declaration);
        while let Some(id) = current {
            if self.file.is_local_declaration(id) || self.file.is_anonymous_object_class(id) {
                return true;
            }
            current = self.enclosing_classifier(id);
        }
        false
    }

    fn is_expect_or_external_classifier_context(
        &self,
        declaration: DeclId,
        current_owner: Option<TypeName>,
    ) -> bool {
        if let Some(owner) = current_owner {
            if let Some(shape) = self.resolver().classifier(owner) {
                if let Some(stable) = shape.stable_declaration {
                    if let Some(header) = self
                        .resolved_index
                        .and_then(|index| index.declaration_header(stable))
                    {
                        if header.flags.has(crate::fir::DeclarationFlags::EXPECT)
                            || header.flags.has(crate::fir::DeclarationFlags::EXTERNAL)
                        {
                            return true;
                        }
                    }
                }
            }
        }
        let mut current = Some(declaration);
        while let Some(id) = current {
            if let Decl::Class(classifier) = self.file.decl(id) {
                if self
                    .file
                    .declaration_prefixes
                    .at(classifier.name_span.lo)
                    .is_some_and(|prefix| {
                        prefix
                            .modifiers
                            .contains(crate::ast::ModifierKeyword::Expect)
                            || prefix
                                .modifiers
                                .contains(crate::ast::ModifierKeyword::External)
                    })
                {
                    return true;
                }
            }
            current = self.enclosing_classifier(id);
        }
        false
    }

    fn requires_superclass_initialization(
        &self,
        declaration: DeclId,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) -> bool {
        !class.is_interface()
            && !class.is_enum()
            && !class.is_annotation()
            && !self.is_expect_or_external_classifier_context(declaration, current_owner)
            && (class.is_singleton()
                || self.file.is_anonymous_object_class(declaration)
                || class.primary_ctor_annotations.is_some()
                || class.secondary_ctors.is_empty())
    }

    fn check_local_annotation_class(
        &mut self,
        declaration: DeclId,
        class: &ClassDecl,
        body_local_class: bool,
    ) {
        if !class.is_annotation() {
            return;
        }
        if body_local_class || self.is_in_local_classifier_context(declaration) {
            self.diags.error_named(
                self.classifier_signature_span(class),
                crate::diag::names::LOCAL_ANNOTATION_CLASS_ERROR,
                "Annotation class cannot be local.",
            );
        }
    }

    fn check_supertype_projections(&mut self, class: &ClassDecl) {
        let mut entries = class
            .supertypes
            .iter()
            .map(|reference| (reference.span, reference.targs.as_slice()))
            .collect::<Vec<_>>();
        if let Some(span) = class.base_class_span.filter(|_| class.base_class.is_some()) {
            entries.push((span, class.base_type_args.as_slice()));
        }
        for (span, arguments) in entries {
            for argument in arguments {
                if argument.is_star_projection()
                    || argument.in_projection()
                    || argument.out_projection()
                {
                    let projection_span = if argument.is_star_projection() {
                        argument.span
                    } else {
                        self.file
                            .type_projection_spans
                            .get(&argument.span)
                            .copied()
                            .unwrap_or(argument.span)
                    };
                    self.diags.error_named(
                        projection_span,
                        crate::diag::names::PROJECTION_IN_IMMEDIATE_ARGUMENT_TO_SUPERTYPE,
                        "Projections for immediate arguments of a supertype are prohibited.",
                    );
                }
            }
            let alias_expansion = self
                .selected_type_alias_applications
                .get(&(span.lo, span.hi))
                .map(|application| application.expansion)
                .or_else(|| {
                    self.resolved_declaration_spellings
                        .get(&(span.lo, span.hi))
                        .and_then(|spelling| spelling.alias)
                        .and_then(|identity| self.source_alias_binding(identity))
                        .map(|binding| binding.expansion)
                });
            if let Some(expansion) = alias_expansion {
                if expansion.non_null().type_args().iter().any(|argument| {
                    matches!(
                        argument.kind(),
                        crate::types::TyKind::StarProjection(_)
                            | crate::types::TyKind::InProjection(_)
                            | crate::types::TyKind::OutProjection(_)
                    )
                }) {
                    self.diags.error_named(
                        span,
                        crate::diag::names::CONSTRUCTOR_OR_SUPERTYPE_ON_TYPEALIAS_WITH_TYPE_PROJECTION_ERROR,
                        "Type alias with type projection ('in', 'out' or '*') in expanded type in constructor call or supertype position. See https://youtrack.jetbrains.com/issue/KT-60305.",
                    );
                }
            }
        }
    }

    fn check_written_supertype_validity(
        &mut self,
        parent: TypeName,
        span: Span,
        has_constructor_call: bool,
        requires_init: bool,
    ) {
        let Some(shape) = self.resolver().classifier(parent) else {
            return;
        };
        if shape.kind == crate::libraries::TypeKind::Object {
            self.diags.error_named(
                span,
                crate::diag::names::SINGLETON_IN_SUPERTYPE,
                "Cannot extend an object.",
            );
            return;
        }
        if !has_constructor_call
            && requires_init
            && shape.kind == crate::libraries::TypeKind::Class
            && !shape.is_annotation()
        {
            self.diags.error_named(
                span,
                crate::diag::names::SUPERTYPE_NOT_INITIALIZED,
                "This type has a constructor, so it must be initialized here.",
            );
        }
    }

    /// An interface extends interfaces only. From 2.5 a typealias may spell `kotlin.Any` there;
    /// `Any` written directly, or through an alias to `Any?`, is still a class.
    fn check_interface_supertype(&mut self, parent: TypeName, span: Span) {
        let Some(shape) = self.resolver().classifier(parent) else {
            return;
        };
        if shape.kind == crate::libraries::TypeKind::Interface {
            return;
        }
        let key = (span.lo, span.hi);
        let aliased_any = parent == crate::types::wk::any()
            && self
                .resolved_type_tys
                .get(&key)
                .is_some_and(|ty| !ty.is_nullable())
            && (self.selected_type_alias_applications.contains_key(&key)
                || self
                    .resolved_declaration_spellings
                    .get(&key)
                    .is_some_and(|spelling| spelling.alias.is_some()));
        if aliased_any && self.file.language.reference.at_least(KotlinVersion::V2_5_0) {
            return;
        }
        self.diags.error_named(
            self.file.written_type_span(span),
            crate::diag::names::INTERFACE_WITH_SUPERCLASS,
            "an interface cannot extend a class.",
        );
    }

    /// Only a typealias can hide the `?` of a supertype; the parser rejects a written one. The
    /// published classifier header holds the type without it.
    fn check_nullable_supertype(&mut self, span: Span) {
        let nullable = self
            .resolved_type_tys
            .get(&(span.lo, span.hi))
            .is_some_and(|ty| ty.is_nullable());
        if nullable {
            self.diags.error_named(
                self.file.written_type_span(span),
                crate::diag::names::NULLABLE_SUPERTYPE_THROUGH_TYPEALIAS_ERROR,
                "Supertypes through typealias cannot be nullable.",
            );
        }
    }

    fn written_supertype_classifier(
        &self,
        span: Span,
        superclass: Option<TypeName>,
    ) -> Option<TypeName> {
        superclass.or_else(|| {
            self.resolved_type_tys
                .get(&(span.lo, span.hi))
                .copied()
                .filter(|ty| !ty.mentions_error())
                .and_then(|ty| {
                    crate::libraries::function_classifiers::supertype_classifier(ty.non_null())
                        .kotlin_class_internal()
                })
        })
    }

    fn check_repeated_supertype(&mut self, seen: &mut Vec<TypeName>, parent: TypeName, span: Span) {
        if seen.contains(&parent) {
            self.diags.error_named(
                self.file.written_type_span(span),
                crate::diag::names::SUPERTYPE_APPEARS_TWICE,
                "A supertype appears twice.",
            );
        } else {
            seen.push(parent);
        }
    }

    fn check_uninitialized_and_singleton_supertypes(
        &mut self,
        declaration: DeclId,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) {
        if self.has_cyclic_supertype_diagnostic(class) {
            return;
        }
        // An enum class extends no class, so none of its supertypes waits for a constructor call.
        let requires_init = !class.is_enum()
            && self.requires_superclass_initialization(declaration, class, current_owner);
        // The supertypes in written order, the superclass among them.
        let mut written = class
            .supertypes
            .iter()
            .map(|reference| (reference.span, None))
            .collect::<Vec<_>>();
        // A superclass without a written span is synthesized as a constructor call, as a
        // script's template is.
        let mut synthesized_call = false;
        let selected = self
            .selected_superclass(class, current_owner)
            .map(|(_, superclass, _)| superclass);
        // A written superclass call is checked whether or not it names a classifier that could be
        // selected: a type parameter is reported at the call.
        match class.base_class_span {
            Some(span) => written.push((span, selected)),
            None if selected.is_some() => {
                synthesized_call = true;
                written.push((class.span, selected));
            }
            None => {}
        }
        written.sort_by_key(|(span, _)| span.lo);
        let call = |span: Span| self.file.supertype_call_spans.get(&span.lo).copied();
        // One constructor call anywhere is the superclass call, so no other class lacks one.
        let initialized = synthesized_call || written.iter().any(|&(span, _)| call(span).is_some());
        let mut classes = 0;
        let mut seen = Vec::new();
        for (span, superclass) in written {
            let ty = self.resolved_type_tys.get(&(span.lo, span.hi)).copied();
            if ty.is_some_and(|ty| ty.non_null().is_ty_param()) {
                self.diags.error_named(
                    self.file.written_type_span(span),
                    crate::diag::names::SUPERTYPE_NOT_A_CLASS_OR_INTERFACE,
                    "supertype is not a class or interface.",
                );
                continue;
            }
            let extension_function = ty.is_some_and(|ty| {
                matches!(ty.non_null().kind(), crate::types::TyKind::Fun(signature)
                    if signature.has_receiver || signature.context_count > 0)
            });
            if extension_function && !self.file.language.extension_function_supertypes {
                self.diags.error_named(
                    self.file.written_type_span(span),
                    crate::diag::names::SUPERTYPE_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE,
                    "extension or contextual function type is not allowed as a supertype.",
                );
            }
            let Some(parent) = self.written_supertype_classifier(span, superclass) else {
                continue;
            };
            let Some(kind) = self.resolver().classifier(parent).map(|shape| shape.kind) else {
                continue;
            };
            let is_class = kind != crate::libraries::TypeKind::Interface;
            if class.is_interface() {
                self.check_interface_supertype(parent, span);
            }
            if is_class {
                classes += 1;
                // `Enum<…>` itself is refused as a class that cannot be extended directly.
                if classes == 1 && class.is_enum() && parent != crate::types::wk::kotlin_enum() {
                    self.diags.error_named(
                        self.file.written_type_span(span),
                        crate::diag::names::CLASS_IN_SUPERTYPE_FOR_ENUM,
                        "enum classes cannot extend classes.",
                    );
                    // An enum class selects no superclass, so its final one is reported here.
                    let extensible = self
                        .resolver()
                        .classifier(parent)
                        .is_some_and(|shape| shape.inheritance.is_extensible);
                    if !extensible && kind != crate::libraries::TypeKind::Object {
                        self.diags
                            .error(self.file.written_type_span(span), FINAL_SUPERTYPE);
                    }
                }
                if classes > 1 {
                    self.diags.error_named(
                        self.file.written_type_span(span),
                        crate::diag::names::MANY_CLASSES_IN_SUPERTYPE_LIST,
                        "Only one class can appear in a supertype list.",
                    );
                }
            }
            self.check_nullable_supertype(span);
            self.check_repeated_supertype(&mut seen, parent, span);
            let arguments = self.file.supertype_call_spans.get(&span.lo).copied();
            if class.is_interface() && arguments.is_some() {
                self.diags.error_named(
                    self.file.written_type_span(span),
                    crate::diag::names::SUPERTYPE_INITIALIZED_IN_INTERFACE,
                    "interfaces cannot initialize supertypes.",
                );
            }
            if let Some(arguments) = arguments.filter(|_| !is_class) {
                self.diags.error_named(
                    arguments,
                    crate::diag::names::NO_CONSTRUCTOR,
                    "this type does not have a constructor.",
                );
            }
            self.check_written_supertype_validity(
                parent,
                self.file.written_type_span(span),
                initialized || classes > 1,
                requires_init,
            );
        }
    }

    /// Report the abstract members of the selected superclass's hierarchy that the concrete class
    /// does not implement.
    pub(super) fn check_class_abstract_members(
        &mut self,
        declaration: DeclId,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) {
        if self.class_abstract_members_are_checked(declaration, class, current_owner) {
            self.report_unimplemented_abstract_members(declaration, class, current_owner);
        }
    }

    /// Whether the class's abstract-member obligations are checked at its own declaration: those
    /// of a supertype emitted elsewhere, and those of a class whose supertypes are all Kotlin
    /// declarations. A Java supertype is left out until the obligation check receives Java's
    /// override equivalence from the provider (a raw supertype's erased slots, a built-in renamed
    /// by its JVM name); the checker would reject programs kotlinc accepts. A body-local class
    /// waits for its methods and is covered by [`Self::check_abstract_members_after_methods`].
    fn class_abstract_members_are_checked(
        &self,
        declaration: DeclId,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) -> bool {
        self.file.enum_entry_classes.contains(&declaration)
            || (class.is_enum() && !self.file.is_local_declaration(declaration))
            || self.has_checked_supertype_emitted_elsewhere(declaration, class, current_owner)
            || !(self.file.is_local_declaration(declaration)
                || self.file.is_anonymous_object_class(declaration))
                && current_owner.is_some_and(|owner| {
                    let source = self.fed_source();
                    crate::symbol_resolver::applied_hierarchy(&source, Ty::obj_name(owner))
                        .iter()
                        .all(|(classifier, _, _)| {
                            crate::types::same(*classifier, crate::types::wk::any())
                                || crate::types::same(*classifier, crate::types::wk::java_object())
                                || self
                                    .resolved_type_name(*classifier)
                                    .is_none_or(|shape| shape.is_kotlin)
                        })
                })
    }

    /// The abstract-member checks that wait for the class's methods: a body-local class's own
    /// check, and the members a rejected override leaves open.
    pub(super) fn check_abstract_members_after_methods(
        &mut self,
        declaration: DeclId,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
        body_local_class: bool,
    ) {
        if body_local_class {
            self.check_class_abstract_members(declaration, class, current_owner);
        }
        self.check_abstract_members_left_by_unmatched_overrides(declaration, class, current_owner);
    }

    /// The abstract members a class leaves unimplemented once an override of its own has been
    /// reported as overriding nothing: the program is rejected either way, and kotlinc reports the
    /// member the wrong signature left open beside it. A class that
    /// [`Self::check_class_abstract_members`] already covered is not reported twice.
    pub(super) fn check_abstract_members_left_by_unmatched_overrides(
        &mut self,
        declaration: DeclId,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) {
        let reported_by_the_class_check =
            self.class_abstract_members_are_checked(declaration, class, current_owner);
        let overrides_nothing = self.diags.diags.iter().any(|diagnostic| {
            diagnostic.file == self.file_index
                && class.span.lo <= diagnostic.span.lo
                && diagnostic.span.hi <= class.span.hi
                && diagnostic.name == Some(crate::diag::names::NOTHING_TO_OVERRIDE)
        });
        if !reported_by_the_class_check && overrides_nothing {
            self.report_unimplemented_abstract_members(declaration, class, current_owner);
        }
    }

    fn render_specialized_abstract_members(&self, members: &[UnimplementedMember]) -> Vec<String> {
        let source = self.fed_source();
        members
            .iter()
            .map(|member| match &member.specialized {
                UnimplementedDeclaration::Function(function) => {
                    declaration_rendering::declared_function(&source, function)
                }
                UnimplementedDeclaration::Property(property) => {
                    declaration_rendering::declared_property(&source, property)
                }
            })
            .collect()
    }

    fn report_enum_entry_abstract_members(
        &mut self,
        span: Span,
        enum_name: &str,
        entry_name: &str,
        rendered: &[String],
    ) {
        if rendered.is_empty() {
            return;
        }
        self.diags.error_named(
            span,
            crate::diag::names::ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY,
            format!(
                "Enum entry '{enum_name}.{entry_name}' does not implement abstract {}:\n{}",
                if rendered.len() == 1 {
                    "member"
                } else {
                    "members"
                },
                rendered.join("\n"),
            ),
        );
    }

    fn report_unimplemented_abstract_members(
        &mut self,
        declaration: DeclId,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) {
        let Some(owner) = current_owner else {
            return;
        };
        if self.file.enum_entry_classes.contains(&declaration) {
            if self.discover_anonymous_captures
                || self.signature_defaults_only
                || self.fragment.is_type_use_annotations()
            {
                return;
            }
            let unimplemented = self
                .unimplemented_abstract_members(owner)
                .into_iter()
                .filter(|member| !member.is_declared_by(owner) && !member.is_invisible_from(owner))
                .collect::<Vec<_>>();
            let rendered = self.render_specialized_abstract_members(&unimplemented);
            let (enum_class, entry_index) = self.file.enum_entry_of_body(declaration);
            let entry = &enum_class.enum_entries[entry_index];
            let span = entry.span;
            let enum_name = class_declaration_label(&enum_class.name).to_owned();
            let entry_name = entry.name.clone();
            self.report_enum_entry_abstract_members(span, &enum_name, &entry_name, &rendered);
            return;
        }
        if class.is_enum() {
            if self.discover_anonymous_captures
                || self.signature_defaults_only
                || self.fragment.is_type_use_annotations()
                || self.file.is_local_declaration(declaration)
            {
                return;
            }
            if class.enum_entries.iter().any(|entry| entry.body.is_none()) {
                let obligations = self
                    .unimplemented_abstract_members(owner)
                    .into_iter()
                    .filter(|member| !member.is_invisible_from(owner))
                    .collect::<Vec<_>>();
                let rendered = self.render_specialized_abstract_members(&obligations);
                let enum_name = class_declaration_label(&class.name);
                for entry in &class.enum_entries {
                    if entry.body.is_none() {
                        self.report_enum_entry_abstract_members(
                            entry.span,
                            enum_name,
                            &entry.name,
                            &rendered,
                        );
                    }
                }
            }
            return;
        }
        let reports_abstract_members = !class.is_enum()
            && !class.is_interface()
            && !class.is_annotation()
            // `sealed` is abstract: its own subclasses discharge members the sealed class leaves
            // open, including members inherited from a superclass emitted in another unit.
            && !class.modality.is_abstract();
        if !reports_abstract_members {
            return;
        }
        // A member the class declares abstract itself is its own diagnostic (`abstract function in
        // non-abstract class`), not an unimplemented inherited one.
        let (invisible, unimplemented): (Vec<_>, Vec<_>) = self
            .unimplemented_abstract_members(owner)
            .into_iter()
            .filter(|member| !member.is_declared_by(owner))
            .partition(|member| member.is_invisible_from(owner));
        let source = self.fed_source();
        // kotlinc reports the members a class declares, then those an interface declares.
        let rendered = [
            (
                false,
                "abstract base class ",
                crate::diag::names::ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED,
            ),
            (
                true,
                "abstract ",
                crate::diag::names::ABSTRACT_MEMBER_NOT_IMPLEMENTED,
            ),
        ]
        .into_iter()
        .filter_map(|(in_interface, kind, name)| {
            let members = unimplemented
                .iter()
                .filter(|member| member.in_interface == in_interface)
                .map(|member| match &member.declaration {
                    UnimplementedDeclaration::Function(function) => {
                        declaration_rendering::declared_function(&source, function)
                    }
                    UnimplementedDeclaration::Property(property) => {
                        declaration_rendering::declared_property(&source, property)
                    }
                })
                .collect::<Vec<_>>();
            (!members.is_empty()).then_some((kind, name, members))
        })
        .collect::<Vec<_>>();
        // kotlinc reports an abstract member no class of this package can implement as inherited
        // but invisible, instead of as unimplemented.
        let invisible = invisible
            .iter()
            .map(|member| match &member.declaration {
                UnimplementedDeclaration::Function(function) => {
                    declaration_rendering::declared_function(&source, function)
                }
                UnimplementedDeclaration::Property(property) => {
                    declaration_rendering::declared_property(&source, property)
                }
            })
            .collect::<Vec<_>>();
        drop(source);
        let label = self.abstract_obligation_label(declaration, class);
        let span = if self.file.is_anonymous_object_class(declaration) {
            class.span
        } else {
            let signature = self.classifier_signature_span(class);
            // kotlinc reports a nameless `companion object` at its `object` keyword.
            match self.file.declaration_prefixes.at(class.name_span.lo) {
                Some(prefix) if prefix.classifier_keyword == Some(class.name_span) => {
                    Span::new(class.name_span.lo, signature.hi)
                }
                _ => signature,
            }
        };
        if !invisible.is_empty() {
            self.diags.error(
                span,
                format!(
                    "'{label}' inherits invisible abstract {}:\n{}",
                    if invisible.len() == 1 {
                        "member"
                    } else {
                        "members"
                    },
                    invisible.join("\n")
                ),
            );
        }
        let declaration_kind = if class.singleton { "Object" } else { "Class" };
        for (kind, name, members) in rendered {
            self.diags.error_named(
                span,
                name,
                format!(
                    "{declaration_kind} '{label}' is not abstract and does not implement {kind}{}:\n{}",
                    if members.len() == 1 {
                        "member"
                    } else {
                        "members"
                    },
                    members.join("\n")
                ),
            );
        }
    }

    /// The class as kotlinc names it in an abstract-obligation diagnostic: a body-local classifier
    /// is named from its outermost body-local container (`L.M`, `<anonymous>.M`), an object
    /// expression is `<anonymous>`, and any other class keeps its nested source name.
    fn abstract_obligation_label(&self, declaration: DeclId, class: &ClassDecl) -> String {
        let body_local = |id: DeclId| {
            self.file.is_local_declaration(id) || self.file.is_anonymous_object_class(id)
        };
        // Innermost first, up to the outermost body-local container.
        let mut chain = Vec::new();
        let mut current = Some(declaration);
        let mut outermost_body_local = None;
        while let Some(id) = current {
            let Decl::Class(classifier) = self.file.decl(id) else {
                break;
            };
            chain.push((id, classifier));
            if body_local(id) {
                outermost_body_local = Some(chain.len());
            }
            // A classifier nested in a local class is hoisted with that class's statement rather
            // than adopted by it.
            current = self.file.hoisted_classifier_owner(id).or_else(|| {
                self.file
                    .local_class_nested
                    .iter()
                    .find(|(_, nested)| nested.contains(&id))
                    .and_then(|(statement, _)| self.file.local_class_decls.get(statement))
                    .copied()
            });
        }
        let Some(length) = outermost_body_local else {
            return class.name.clone();
        };
        chain[..length]
            .iter()
            .rev()
            .map(|&(id, classifier)| {
                if self.file.is_anonymous_object_class(id) {
                    "<anonymous>"
                } else {
                    class_declaration_label(&classifier.name)
                }
            })
            .collect::<Vec<_>>()
            .join(".")
    }

    /// A secondary `this` or `super` call on a class whose header already invoked a constructor
    /// without declaring a primary. That diagnostic is emitted when the header is collected, before
    /// the unresolved supertype. Kotlinc does not also diagnose the delegation.
    pub(super) fn note_supertype_initialization_without_primary(&mut self, class: DeclId) -> bool {
        let Decl::Class(classifier) = self.file.decl(class) else {
            return false;
        };
        header_constructor_call_without_primary(self.file, classifier).is_some()
    }

    /// An omitted superclass call selected the error constructor an illegal header introduces.
    /// That conflict replaces the delegation, so the caller does not record one.
    pub(super) fn omitted_superclass_selects_error_constructor(
        &mut self,
        class: DeclId,
        secondary: usize,
    ) -> bool {
        if !self.header_introduced_error_constructor(class) {
            return false;
        }
        self.report_zero_arg_error_constructor_conflict(class, secondary);
        true
    }

    /// The header wrote a superclass constructor call and declared no primary constructor.
    fn header_introduced_error_constructor(&self, class: DeclId) -> bool {
        let key = match self.file.decl(class) {
            Decl::Class(classifier) => header_constructor_call_key(classifier),
            _ => None,
        };
        key.is_some_and(|key| self.file.base_class_callee_spans.contains_key(&key))
    }

    /// A zero-argument secondary conflicts with the error constructor of an illegal header call.
    /// kotlinc lists that error constructor, then every other zero-argument secondary.
    pub(super) fn report_zero_arg_error_constructor_conflict(
        &mut self,
        class: DeclId,
        secondary: usize,
    ) {
        if !self.header_introduced_error_constructor(class) {
            return;
        }
        let report = match self.file.decl(class) {
            Decl::Class(classifier) => zero_arg_error_constructor_conflict(classifier, secondary),
            _ => None,
        };
        if let Some((span, message)) = report {
            self.diags.report_error(span, message);
        }
    }
}

/// Report a header constructor call on a class that has a secondary constructor and no primary.
/// Kotlinc reports this only once a secondary constructor exists, at the callee, and an unresolved
/// callee name follows it. A header with no secondary constructor is only the unresolved name.
pub(in crate::resolve) fn report_header_constructor_without_primary(
    file: &File,
    class: &ClassDecl,
    diags: &mut crate::diag::DiagSink,
) {
    if class.secondary_ctors.is_empty() {
        return;
    }
    let Some(span) = header_constructor_call_without_primary(file, class) else {
        return;
    };
    if let Some((name, message)) = class_name_error_constructor_conflict(class) {
        diags.report_error(name, message);
    }
    diags.error(span, SUPERTYPE_WITHOUT_PRIMARY);
}

/// The callee of a written superclass constructor call (`: Missing()`) when the class has no
/// primary constructor. A parenless supertype is not a constructor call.
fn header_constructor_call_without_primary(file: &File, class: &ClassDecl) -> Option<Span> {
    let header = header_constructor_call_key(class)?;
    file.base_class_callee_spans.get(&header).copied()
}

fn header_constructor_call_key(class: &ClassDecl) -> Option<u32> {
    if class.primary_ctor_annotations.is_some() {
        return None;
    }
    Some(class.base_class_span?.lo)
}

/// The error constructor is anchored at the class name and lists every zero-argument secondary.
fn class_name_error_constructor_conflict(
    class: &ClassDecl,
) -> Option<(Span, crate::diag::NamedMessage)> {
    let secondaries = class
        .secondary_ctors
        .iter()
        .filter(|constructor| constructor.params.is_empty())
        .count();
    if secondaries == 0 {
        return None;
    }
    let displays = (0..secondaries).map(|_| constructor_conflict_display(class, "constructor"));
    Some((
        class.name_span,
        crate::diagnostic_wording::conflicting_overloads(displays),
    ))
}

/// One zero-argument secondary, listing the error constructor and the other zero-argument
/// secondaries.
fn zero_arg_error_constructor_conflict(
    class: &ClassDecl,
    secondary: usize,
) -> Option<(Span, crate::diag::NamedMessage)> {
    let constructor = class.secondary_ctors.get(secondary)?;
    if !constructor.params.is_empty() {
        return None;
    }
    let mut displays = vec![constructor_conflict_display(class, "error_constructor")];
    displays.extend(
        class
            .secondary_ctors
            .iter()
            .enumerate()
            .filter(|(index, constructor)| *index != secondary && constructor.params.is_empty())
            .map(|_| constructor_conflict_display(class, "constructor")),
    );
    Some((
        constructor.signature_span,
        crate::diagnostic_wording::conflicting_overloads(displays),
    ))
}

/// `constructor(): Child`, `error_constructor<T>(): Box<T>`, or `Outer.constructor(): Outer.Inner`.
fn constructor_conflict_display(class: &ClassDecl, keyword: &str) -> String {
    let names = class.type_parameters.type_params();
    let type_parameters = if names.is_empty() {
        String::new()
    } else {
        format!("<{}>", names.join(", "))
    };
    let (receiver, rendered) = match class.inner_of.as_deref() {
        Some(outer) => (
            format!("{outer}."),
            format!("{outer}.{}{type_parameters}", class.name),
        ),
        None => (String::new(), format!("{}{type_parameters}", class.name)),
    };
    format!("{receiver}{keyword}{type_parameters}(): {rendered}")
}

/// Whether the checked supertypes inherit both suspend and non-suspend function classifiers.
/// Nominal parents and expanded type aliases contribute through the same hierarchy.
fn mixes_function_supertypes(
    parents: impl Iterator<Item = Ty>,
    direct_supertypes: impl Fn(Ty) -> Vec<Ty>,
) -> bool {
    use crate::libraries::function_classifiers::{classifier, supertype_classifier};

    let mut kinds = [false; 2];
    for parent in parents {
        let root = supertype_classifier(parent.non_null());
        for (identity, _, _) in crate::assignable::applied_hierarchy_through(root, |_, applied| {
            direct_supertypes(applied)
                .into_iter()
                .map(|parent| supertype_classifier(parent.non_null()))
                .collect()
        }) {
            if let Some(function) = classifier(identity) {
                kinds[usize::from(function.is_suspend())] = true;
                if kinds == [true, true] {
                    return true;
                }
            }
        }
    }
    false
}
