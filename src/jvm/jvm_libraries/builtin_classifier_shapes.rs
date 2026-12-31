//! Common classifier records for Kotlin builtins without a physical JVM class.

use super::*;

#[cfg(test)]
mod builtin_annotation_target_tests;

/// Minimal classifier signature for a mapped builtin whose physical JVM class is absent.
pub(super) fn mapped_builtin_signature(internal: TypeName) -> Option<LibraryType> {
    // The owner is the receiver's Kotlin identity; the constant-pool boundary supplies its JVM name.
    let members: &[(&str, &str, Ty)] = if internal.matches("kotlin/String") {
        &[("length", "()I", Ty::Int), ("hashCode", "()I", Ty::Int)]
    } else {
        return None;
    };
    let members = members
        .iter()
        .map(|(name, descriptor, ret)| {
            LibraryMember::new((*name).to_string(), vec![], *ret, (*descriptor).to_string())
        })
        .collect();
    Some(LibraryType {
        klib_identity: None,
        runtime_exception: None,
        declaration_name: Some(crate::types::ClassifierDeclarationName::TopLevel {
            package: crate::types::wk::kotlin_package(),
            name: "String".into(),
        }),
        is_kotlin: true,
        is_data: false,
        is_full_value: false,
        access: crate::libraries::ClassifierAccess::Public,
        source_file: None,
        stable_declaration: None,
        is_nested: false,
        outer_instance: None,
        kind: crate::libraries::TypeKind::Class,
        inheritance: Default::default(),
        supertypes: TypeNameList::new(),
        supertype_templates: Vec::new(),
        constructors: Vec::new(),
        hidden_member_properties: Default::default(),
        hidden_constructors: Vec::new(),
        hidden_deprecated_callables: Default::default(),
        declared_callables: Default::default(),
        declared_callable_order: Vec::new(),
        members,
        methods_as_declarations: false,
        companion: Vec::new(),
        constants: Default::default(),
        sam_eligible: false,
        callable_signature: None,
        callable_signatures: Vec::new(),
        companion_object: None,
        qualified_name: None,
        value_underlying: None,
        value_declaration: None,
        alias_target: None,
        type_parameters: crate::types::TypeParameters::default(),
        own_type_parameter_count: 0,
        sealed_subclasses: TypeNameList::new(),
        enum_entries: Vec::new(),
        enum_entries_accessor: None,
        named_parameter_lists: Vec::new(),
        annotations: Vec::new(),
        retention: None,
        annotation_targets: None,
        mapped_collection: None,
        mapped_builtin: false,
        is_external: false,
        annotation_element_defaults: Vec::new(),
        deprecation: None,
    })
}

/// Property/function distinction supplied by Kotlin's mapped built-in signature.
pub(super) fn mapped_builtin_property(internal: TypeName, name: &str) -> bool {
    internal.matches("kotlin/String") && name == "length"
}

pub(super) struct BuiltinGenericShape {
    pub(super) type_params: Vec<String>,
    pub(super) type_param_bounds: Vec<Vec<Ty>>,
    pub(super) type_param_variances: Vec<crate::types::TypeVariance>,
    pub(super) supertype_templates: Vec<Ty>,
}

impl JvmLibraries {
    pub(super) fn builtin_library_type(&self, internal: TypeName) -> Option<LibraryType> {
        let (kind, access, is_nested, class_access) =
            self.cp.builtin_classifier_shape_name(internal)?;
        let signature = self
            .cp
            .builtin_class_signature_name(internal)
            .expect("a decoded builtin classifier shape must retain its generic signature");
        let declaration_name =
            (signature.declaration == internal).then_some(signature.declaration_name);
        let formals = signature.formals;
        let formal_bounds = signature.formal_bounds;
        let supertype_templates = signature.supertypes;
        let variances = self
            .cp
            .builtin_class_variances_name(internal)
            .unwrap_or_else(|| vec![crate::types::TypeVariance::Invariant; formals.len()]);
        let members = self.builtin_members_for_type_name(internal);
        crate::trace_compiler!(
            "resolve",
            "builtin classifier {} members={:?}",
            internal.render(),
            members
                .iter()
                .map(|member| member.name.as_str())
                .collect::<Vec<_>>()
        );
        crate::trace_compiler!(
            "metadata_companions",
            "builtin classifier {} resolved members={:?}",
            internal,
            members
                .iter()
                .map(|member| (member.name.as_str(), member.params.as_slice(), member.ret))
                .collect::<Vec<_>>()
        );
        let mut classifier = builtin_library_type(
            kind,
            access,
            is_nested,
            self.cp.builtin_supertypes_name(internal),
            members,
            self.cp.builtin_constructors_name(internal),
            BuiltinGenericShape {
                type_params: formals,
                type_param_bounds: formal_bounds,
                type_param_variances: variances,
                supertype_templates,
            },
        );
        classifier.declaration_name = declaration_name;
        classifier.companion_object = self.cp.builtin_companion_object(internal);
        classifier.constants = crate::fx_hash::HashMap::default();
        let annotations = self.cp.builtin_class_annotations(internal);
        // The builtin's own annotations, as a class file's attributes would publish them: a classless
        // `kotlin.ExperimentalStdlibApi` is an opt-in marker through its `@RequiresOptIn`.
        classifier.annotations = annotations
            .iter()
            .map(crate::metadata::semantic::AnnotationApplication::to_resolved)
            .collect();
        if kind == crate::libraries::TypeKind::Annotation {
            classifier.retention =
                Some(crate::libraries::declared_retention(&annotations).to_string());
            classifier.annotation_targets = Some(crate::libraries::declared_targets(&annotations));
        }
        classifier.named_parameter_lists = self.cp.builtin_constructor_parameter_lists(internal);
        classifier.enum_entries = self.cp.builtin_enum_entries(internal);
        // The builtin's own modality, as a class file would state it: `kotlin.Throwable` stays
        // open when no JDK supplies `java/lang/Throwable`.
        classifier.inheritance = classifier_inheritance(class_access, &classifier.constructors);
        Some(classifier)
    }
}

/// A classless Kotlin builtin assembled from `.kotlin_builtins` declaration data.
pub(super) fn builtin_library_type(
    kind: crate::libraries::TypeKind,
    access: crate::libraries::ClassifierAccess,
    is_nested: bool,
    supertypes: TypeNameList,
    members: Vec<LibraryMember>,
    constructors: Vec<LibraryMember>,
    generic: BuiltinGenericShape,
) -> LibraryType {
    assert_eq!(
        generic.type_params.len(),
        generic.type_param_bounds.len(),
        "builtin formals and bounds must be normalized together"
    );
    assert_eq!(
        generic.type_params.len(),
        generic.type_param_variances.len(),
        "builtin formals and variances must be normalized together"
    );
    let callable_signatures = generic
        .supertype_templates
        .iter()
        .copied()
        .filter(|supertype| supertype.is_fun())
        .collect::<Vec<_>>();
    let callable_signature = callable_signatures.first().copied();
    LibraryType {
        klib_identity: None,
        runtime_exception: None,
        declaration_name: None,
        is_kotlin: true,
        is_data: false,
        is_full_value: false,
        access,
        source_file: None,
        stable_declaration: None,
        is_nested,
        outer_instance: None,
        kind,
        inheritance: Default::default(),
        supertypes,
        supertype_templates: generic.supertype_templates,
        constructors,
        hidden_member_properties: Default::default(),
        hidden_constructors: Vec::new(),
        hidden_deprecated_callables: Default::default(),
        declared_callables: Default::default(),
        declared_callable_order: Vec::new(),
        members,
        methods_as_declarations: false,
        companion: Vec::new(),
        constants: Default::default(),
        sam_eligible: false,
        callable_signature,
        callable_signatures,
        companion_object: None,
        qualified_name: None,
        value_underlying: None,
        value_declaration: None,
        alias_target: None,
        own_type_parameter_count: generic.type_params.len(),
        type_parameters: crate::types::TypeParameters::new(
            generic.type_params,
            generic.type_param_bounds,
            generic.type_param_variances,
        ),
        sealed_subclasses: TypeNameList::new(),
        enum_entries: Vec::new(),
        enum_entries_accessor: None,
        named_parameter_lists: Vec::new(),
        annotations: Vec::new(),
        retention: None,
        annotation_targets: None,
        mapped_collection: None,
        mapped_builtin: false,
        is_external: false,
        annotation_element_defaults: Vec::new(),
        deprecation: None,
    }
}

/// A classifier's inheritance capabilities from its class-file access flags and its published
/// constructors. A mapped builtin passes its Kotlin declaration's flags, never its JVM class's.
pub(super) fn classifier_inheritance(
    class_access: u16,
    constructors: &[crate::libraries::LibraryMember],
) -> crate::libraries::ClassifierInheritance {
    let is_interface = class_access & crate::jvm::classfile::ACC_INTERFACE != 0;
    crate::libraries::ClassifierInheritance {
        is_abstract: class_access & crate::jvm::classfile::ACC_ABSTRACT != 0 || is_interface,
        is_extensible: class_access & crate::jvm::classfile::ACC_FINAL == 0 && !is_interface,
        has_no_arg_constructor: constructors.iter().any(|constructor| {
            constructor.params.is_empty()
                && matches!(
                    constructor.visibility,
                    crate::types::Visibility::Public | crate::types::Visibility::Protected
                )
        }),
    }
}
