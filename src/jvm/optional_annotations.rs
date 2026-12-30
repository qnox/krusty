//! `@OptionalExpectation` annotation classes published by JVM dependencies.
//!
//! A multiplatform library compiled for the JVM keeps each optional annotation that has no JVM
//! actual (`kotlin.js.JsStatic`, `kotlin.native.CName`, …) in the optional-annotation section of its
//! `META-INF/<module>.kotlin_module` rather than as a class file. kotlinc's
//! `OptionalAnnotationClassesProvider` reads that section from every binary classpath root and
//! publishes the classes below the class-file provider, so a real class of the same identity always
//! wins. The checker then restricts their use to common sources.

use crate::fx_hash::{HashMap, HashSet};
use std::sync::Arc;

use crate::libraries::TypeKind;
use crate::libraries::{CallSig, ClassifierInheritance, LibraryMember, LibraryType, ParamList};
use crate::metadata::semantic;
use crate::types::{type_name, Ty, TypeName, TypeNameList, TypeParameters};

/// One optional annotation class decoded from a classpath entry's module file.
#[derive(Clone)]
pub(super) struct OptionalAnnotationClass {
    identity: TypeName,
    declaration_name: crate::types::ClassifierDeclarationName,
    declaration: Arc<semantic::KotlinClass>,
}

/// Decode the optional annotation classes of one `.kotlin_module` file. kotlinc's
/// `isOptionalAnnotationClass` is the membership rule: an `expect` annotation class annotated with
/// `kotlin.OptionalExpectation`.
pub(super) fn module_optional_annotations(
    bytes: &[u8],
) -> Result<Vec<OptionalAnnotationClass>, semantic::PackageFragmentDecodeError> {
    let package = semantic::parse_module_optional_annotations(bytes)?;
    let marker = type_name("kotlin/OptionalExpectation");
    Ok(package
        .classes
        .into_iter()
        .filter(|(_, declaration)| {
            declaration.kind == TypeKind::Annotation
                && declaration.is_expect
                && declaration
                    .annotations
                    .iter()
                    .any(|annotation| annotation.identity == marker)
        })
        .map(|(internal, declaration)| OptionalAnnotationClass {
            declaration_name: crate::libraries::metadata_declaration_name(&internal),
            identity: type_name(&internal),
            declaration: Arc::new(declaration),
        })
        .collect())
}

/// The optional annotation classes of a whole classpath, by identity.
#[derive(Default)]
pub(super) struct OptionalAnnotationIndex {
    classifiers: HashMap<TypeName, Arc<LibraryType>>,
    /// Every package enclosing one of [`Self::classifiers`]. A JVM classpath may hold no class
    /// file in such a package (`kotlin.native`), yet a qualified reference walks through it.
    packages: HashSet<TypeName>,
}

impl OptionalAnnotationIndex {
    /// Every optional annotation class `classpath` publishes. An unreadable module file fails
    /// platform initialization rather than hiding the classes it declares.
    pub fn load(
        classpath: &super::classpath::Classpath,
    ) -> Result<Self, crate::libraries::PlatformInitializationError> {
        classpath
            .optional_annotation_classes()
            .map(Self::new)
            .map_err(|message| crate::libraries::PlatformInitializationError { message })
    }

    /// `classes` in classpath order. kotlinc keys its provider map by class id while walking the
    /// loaded modules in that order, so a later module's class replaces an earlier one.
    pub(super) fn new(classes: impl IntoIterator<Item = OptionalAnnotationClass>) -> Self {
        let mut classifiers = HashMap::default();
        let mut packages = HashSet::default();
        for class in classes {
            let mut package = class.identity.parent();
            while let Some(current) = package {
                packages.insert(current);
                package = current.parent();
            }
            classifiers.insert(class.identity, Arc::new(annotation_type(&class)));
        }
        Self {
            classifiers,
            packages,
        }
    }

    /// Whether `name` is a package directly inside `parent` that encloses an optional annotation.
    pub(super) fn has_package(&self, parent: TypeName, name: &str) -> bool {
        crate::types::existing_type_name_child(parent, name)
            .is_some_and(|package| self.packages.contains(&package))
    }

    pub(super) fn classifier(&self, internal: TypeName) -> Option<Arc<LibraryType>> {
        self.classifiers.get(&internal).cloned()
    }

    pub(super) fn contains(&self, internal: TypeName) -> bool {
        self.classifiers.contains_key(&internal)
    }
}

fn annotation_type(class: &OptionalAnnotationClass) -> LibraryType {
    let declaration = &class.declaration;
    let bounds = semantic::semantic_bounds(&declaration.type_params, &HashMap::default());
    let type_parameters = TypeParameters::new(
        declaration
            .type_params
            .iter()
            .map(|parameter| parameter.name.clone())
            .collect(),
        declaration
            .type_params
            .iter()
            .map(|parameter| {
                parameter
                    .bounds
                    .iter()
                    .map(|bound| semantic::semantic_ty(bound, &bounds))
                    .collect()
            })
            .collect(),
        declaration
            .type_params
            .iter()
            .map(|parameter| parameter.variance)
            .collect(),
    );
    let supertype_templates = declaration
        .supertype_tys
        .iter()
        .map(|supertype| semantic::semantic_ty(supertype, &bounds))
        .collect::<Vec<_>>();
    let supertypes = declaration
        .supertypes
        .iter()
        .map(|supertype| type_name(supertype))
        .collect::<Vec<_>>()
        .into();
    let mut constructors = Vec::new();
    let mut named_parameter_lists = Vec::new();
    for constructor in &declaration.constructors {
        let params = constructor
            .params
            .iter()
            .map(|parameter| semantic::semantic_ty(parameter, &bounds))
            .collect::<Vec<_>>();
        let mut member = LibraryMember::new(
            "<init>".to_string(),
            params.clone(),
            Ty::Unit,
            String::new(),
        );
        member.visibility = constructor.visibility;
        member.call_sig = CallSig::metadata_member(
            params.len(),
            constructor.param_names.clone(),
            constructor.param_defaults.clone(),
            constructor.vararg,
        );
        constructors.push(member);
        named_parameter_lists.push(ParamList {
            visibility: constructor.visibility,
            names: constructor.param_names.clone(),
            defaults: constructor.param_defaults.as_slice().into(),
            types: params,
            recv_fun: Vec::new().into(),
            vararg: constructor.vararg,
            annotation: None,
        });
    }
    LibraryType {
        klib_identity: None,
        runtime_exception: None,
        declaration_name: Some(class.declaration_name.clone()),
        access: declaration.visibility.into(),
        is_kotlin: true,
        is_data: false,
        is_full_value: false,
        source_file: None,
        stable_declaration: None,
        is_nested: declaration.is_nested,
        outer_instance: None,
        kind: TypeKind::Annotation,
        inheritance: ClassifierInheritance {
            is_abstract: true,
            is_extensible: false,
            has_no_arg_constructor: constructors
                .iter()
                .any(|constructor| constructor.params.is_empty()),
        },
        supertypes,
        supertype_templates,
        constructors,
        hidden_member_properties: Default::default(),
        hidden_constructors: Vec::new(),
        hidden_deprecated_callables: Default::default(),
        declared_callables: Default::default(),
        declared_callable_order: Vec::new(),
        members: Vec::new(),
        methods_as_declarations: false,
        companion: Vec::new(),
        constants: HashMap::default(),
        sam_eligible: false,
        callable_signature: None,
        callable_signatures: Vec::new(),
        companion_object: None,
        qualified_name: None,
        value_underlying: None,
        value_declaration: None,
        alias_target: None,
        own_type_parameter_count: type_parameters.type_params.len(),
        type_parameters,
        sealed_subclasses: TypeNameList::new(),
        enum_entries: Vec::new(),
        enum_entries_accessor: None,
        named_parameter_lists,
        annotations: Vec::new(),
        retention: Some(crate::libraries::declared_retention(&declaration.annotations).to_string()),
        annotation_targets: Some(crate::libraries::declared_targets(&declaration.annotations)),
        mapped_collection: None,
        mapped_builtin: false,
        is_external: false,
        annotation_element_defaults: Vec::new(),
        deprecation: None,
    }
}

#[cfg(test)]
mod tests {
    use crate::fx_hash::HashSet;

    use crate::jvm::classpath::Classpath;
    use crate::types::{type_name, AnnotationTargets, KotlinTarget};

    fn optional_module(segments: &[&str]) -> Vec<u8> {
        use crate::metadata::protobuf::Pb;

        let mut strings = Pb::new();
        let mut names = Pb::new();
        for name in ["projection_optional", "kotlin", "OptionalExpectation"]
            .into_iter()
            .chain(segments.iter().copied())
        {
            strings.field_bytes(1, name.as_bytes());
        }
        for index in 0..3 + segments.len() {
            let mut name = Pb::new();
            name.field_varint(2, index as u64);
            name.field_varint(3, u64::from(index < 2));
            if index == 2 {
                name.field_varint(1, 1);
            } else if index >= 3 {
                name.field_varint(1, if index == 3 { 0 } else { (index - 1) as u64 });
            }
            names.field_message(1, &name);
        }
        let mut module = Pb::new();
        module.field_message(4, &strings);
        module.field_message(5, &names);
        for index in 3..3 + segments.len() {
            let mut class = Pb::new();
            class.field_varint(1, 6 | 1 | (4 << 6) | (1 << 12));
            class.field_varint(3, index as u64);
            let mut annotation = Pb::new();
            annotation.field_varint(1, 2);
            class.field_message(150, &annotation);
            module.field_message(16, &class);
        }
        let mut bytes = Vec::new();
        for word in [3i32, 2, 4, 0, 0] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(module.as_bytes());
        bytes
    }

    #[test]
    fn declaration_name_projections_preserve_optional_metadata_snapshot_ownership() {
        use crate::types::ClassifierDeclarationName;

        let identity = type_name("projection_optional/Literal$Name");
        let top = super::OptionalAnnotationIndex::new(
            super::module_optional_annotations(&optional_module(&["Literal$Name"])).unwrap(),
        )
        .classifier(identity)
        .expect("optional top-level annotation");
        let nested = super::OptionalAnnotationIndex::new(
            super::module_optional_annotations(&optional_module(&["Literal", "Name"])).unwrap(),
        )
        .classifier(identity)
        .expect("optional nested annotation");
        assert_eq!(
            top.declaration_name,
            Some(ClassifierDeclarationName::TopLevel {
                package: type_name("projection_optional"),
                name: "Literal$Name".into(),
            })
        );
        assert_eq!(
            nested.declaration_name,
            Some(ClassifierDeclarationName::Nested {
                owner: type_name("projection_optional/Literal"),
                name: "Name".into(),
            })
        );
        assert_eq!(top.kind, crate::libraries::TypeKind::Annotation);
        assert_eq!(nested.kind, crate::libraries::TypeKind::Annotation);
    }

    #[test]
    fn declaration_name_projections_preserve_selected_stdlib_optional_owners() {
        use crate::types::ClassifierDeclarationName;

        let stdlib = crate::toolchain::stdlib_jar().expect("selected reference stdlib");
        let classes = Classpath::new(vec![stdlib])
            .optional_annotation_classes()
            .unwrap();
        let index = super::OptionalAnnotationIndex::new(classes);
        for (identity, expected) in [
            (
                "kotlin/js/JsStatic",
                ClassifierDeclarationName::TopLevel {
                    package: type_name("kotlin/js"),
                    name: "JsStatic".into(),
                },
            ),
            (
                "kotlin/js/JsExport.Ignore",
                ClassifierDeclarationName::Nested {
                    owner: type_name("kotlin/js/JsExport"),
                    name: "Ignore".into(),
                },
            ),
        ] {
            assert_eq!(
                index
                    .classifier(type_name(identity))
                    .unwrap()
                    .declaration_name,
                Some(expected)
            );
        }
    }

    /// The stdlib publishes its JS- and Native-only optional annotations through
    /// `META-INF/kotlin-stdlib.kotlin_module`, with their declared retention and targets.
    #[test]
    fn the_stdlib_module_publishes_its_optional_annotations() {
        let Some(stdlib) = crate::toolchain::stdlib_jar() else {
            return;
        };
        let classes = Classpath::new(vec![stdlib])
            .optional_annotation_classes()
            .expect("the stdlib module decodes");
        let identities = classes
            .iter()
            .map(|class| class.identity)
            .collect::<HashSet<_>>();
        let expected = [
            "kotlin/js/JsName",
            "kotlin/js/JsSymbol",
            "kotlin/js/JsFileName",
            "kotlin/js/JsExport",
            "kotlin/js/JsExport$Ignore",
            "kotlin/js/JsExport$Default",
            "kotlin/js/JsStatic",
            "kotlin/js/JsNoRuntime",
            "kotlin/native/CName",
            "kotlin/native/FreezingIsDeprecated",
            "kotlin/native/ObjCName",
            "kotlin/native/ObjCEnum",
            "kotlin/native/HidesFromObjC",
            "kotlin/native/HiddenFromObjC",
            "kotlin/native/RefinesInSwift",
            "kotlin/native/ShouldRefineInSwift",
            "kotlin/native/concurrent/ThreadLocal",
            "kotlin/native/concurrent/SharedImmutable",
        ]
        .into_iter()
        .map(type_name)
        .collect::<HashSet<_>>();
        assert_eq!((classes.len(), identities), (expected.len(), expected));

        let index = super::OptionalAnnotationIndex::new(classes);
        let js_static = index
            .classifier(type_name("kotlin/js/JsStatic"))
            .expect("JsStatic is an optional annotation class");
        assert_eq!(
            (js_static.retention.as_deref(), js_static.annotation_targets),
            (
                Some("CLASS"),
                Some(AnnotationTargets::kotlin([
                    KotlinTarget::Function,
                    KotlinTarget::Property,
                    KotlinTarget::PropertyGetter,
                    KotlinTarget::PropertySetter,
                ]))
            )
        );
    }
}
