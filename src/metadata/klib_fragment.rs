//! The KLIB carrier of Kotlin metadata: one `PackageFragment` per source file.
//!
//! A KLIB stores the same declaration schema the JVM `@Metadata` annotation does, so the records come
//! from the shared builders ([`super::builder`]). What differs is the carrier, and this module owns
//! exactly that difference:
//!
//! - the fragment carries its own `StringTable` (f1) and `QualifiedNameTable` (f2) instead of `d2`
//!   strings and `StringTableTypes` records;
//! - a container's types live in its `TypeTable` (`Package.type_table` = 30), referenced by id;
//! - each declaration names the file declaring it (`functionFile` = 172, `propertyFile` = 176), and
//!   a `const val` carries its value (`compileTimeValue` = 173), which a JVM class file keeps in a
//!   `ConstantValue` attribute instead;
//! - the fragment names its package twice: `Package.packageFqName` (171) indexes the qualified-name
//!   table, `PackageFragment.fqName` (173) spells it.
//!
//! - the fragment carries the file's classes, nested ones included, each after the classes it is
//!   nested in, and lists their qualified names (`className` = 174). A class keeps its own
//!   `TypeTable` and names its file (`classFile` = 175).
//!
//! Interning orders are the serializer's and are read off fragments `kotlinc-native` writes: the
//! package's members come first, then the package's qualified name, then the classes in order; a
//! member's file name interns after its shared fields and before its constant.

use super::builder::{
    write_package_members, ContractTypeTable, FnMeta, MemberTables, PackageMember, PackageMembers,
    PropMeta, TypeAliasMeta,
};
use super::class_builder::{class_message, ClassDeclaration, KlibCarrier};
use super::protobuf::Pb;
use super::type_encoder::{MetadataTypeLookups, StringTable};
use super::version_requirements::VersionRequirementTable;
use crate::kotlin_version::ReferenceProfile;

/// The top-level declarations of one source file.
pub struct KlibFileMembers {
    /// The file's name as the fragment records it (`lib.kt`), without its directory.
    pub file_name: String,
    pub functions: Vec<FnMeta>,
    pub properties: Vec<PropMeta>,
    /// Parallel to `properties`: a `const val`'s value, which a KLIB records with the property.
    pub constants: Vec<Option<crate::ir::IrConst>>,
    pub aliases: Vec<TypeAliasMeta>,
}

/// One class of the file, as the fragment records it.
pub(crate) struct KlibClass<'a> {
    pub(crate) declaration: ClassDeclaration<'a>,
    /// Parallel to the declaration's properties: a `const val`'s value.
    pub(crate) constants: &'a [Option<crate::ir::IrConst>],
    /// Whether the file declares the class, rather than a compiler plugin generating it.
    pub(crate) in_source_file: bool,
}

/// The `PackageFragment` bytes for one file declaring into `package` (its segments; empty for the
/// root package): its top-level members and `classes`, in fragment order.
#[cfg(test)]
pub(crate) fn package_fragment(
    package: &[&str],
    file: &KlibFileMembers,
    classes: &[KlibClass<'_>],
    annotations_in_metadata: bool,
) -> Vec<u8> {
    package_fragment_with_classifier_applications(
        package,
        file,
        classes,
        annotations_in_metadata,
        ReferenceProfile::default(),
        MetadataTypeLookups::default(),
    )
    .expect("valid metadata fixture declarations")
}

/// Production KLIB fragment emission with the frozen classifier facts its metadata types require.
pub(crate) fn package_fragment_with_classifier_applications(
    package: &[&str],
    file: &KlibFileMembers,
    classes: &[KlibClass<'_>],
    annotations_in_metadata: bool,
    reference: ReferenceProfile,
    lookups: MetadataTypeLookups<'_>,
) -> Result<Vec<u8>, crate::metadata::class_id::ClassIdError> {
    let mut st = StringTable::klib(lookups.classifier_applications);
    st.declaration_names = lookups.declaration_names;
    st.set_klib_annotation_fields(reference);
    if let Some(approximate) = lookups.intersection_approximation {
        st = st.with_intersection_approximation(approximate);
    }
    let mut requirements = VersionRequirementTable::for_reference(reference);
    let mut contract_types = ContractTypeTable::default();
    let mut package_message = Pb::new();
    st.open_type_table();
    write_package_members(
        &mut package_message,
        &mut st,
        PackageMembers {
            functions: &file.functions,
            properties: &file.properties,
            aliases: &file.aliases,
        },
        &mut MemberTables {
            requirements: &mut requirements,
            contract_types: &mut contract_types,
        },
        // A KLIB records no JVM parameter-assertion requirement.
        (false, annotations_in_metadata, reference),
        &mut |st, member, record| match member {
            PackageMember::Function(_) => {
                let file_name = st.local(&file.file_name);
                record.field_varint(172, u64::from(file_name)); // functionFile = 172
            }
            PackageMember::Property(_) => {
                let file_name = st.local(&file.file_name);
                record.field_varint(176, u64::from(file_name)); // propertyFile = 176
            }
            PackageMember::Alias(_) => {}
        },
        &mut |st, member, record| {
            if let PackageMember::Property(index) = member {
                if let Some(Some(constant)) = file.constants.get(index) {
                    let value = super::builder::constant_value_pb(st, constant);
                    record.field_message(173, &value); // compileTimeValue = 173
                }
            }
        },
    );
    if let Some(table) = st.close_type_table() {
        package_message.field_message(30, &table); // Package.type_table = 30
    }
    if let Some(table) = requirements.encode() {
        package_message.field_message(32, &table); // Package.version_requirement_table = 32
    }
    // packageFqName = 171; the root package, which has no qualified name, is written as -1.
    let package_name = st.klib_package(package).map_or(-1_i64, i64::from);
    package_message.field_varint(171, package_name as u64);
    let mut class_messages = Vec::new();
    let mut class_names = Vec::new();
    for class in classes {
        let carrier = KlibCarrier {
            legacy_annotation_fields: st.uses_legacy_klib_annotation_fields(),
            source_file: class.in_source_file.then_some(file.file_name.as_str()),
            constants: class.constants,
        };
        class_messages.push(class_message(&mut st, &class.declaration, &carrier)?);
        class_names.push(u64::from(
            st.declaration_class_id(class.declaration.class_id)?,
        ));
    }

    let mut fragment = Pb::new();
    fragment.field_message(1, &st.string_table()); // PackageFragment.strings = 1
    fragment.field_message(2, &st.qualified_name_table()); // PackageFragment.qualified_names = 2
    fragment.field_message(3, &package_message); // PackageFragment.package = 3
    for class in &class_messages {
        fragment.repeated_message(4, class); // PackageFragment.class = 4
    }
    fragment.field_varint(172, 0); // isEmpty = 172
    fragment.field_bytes(173, package.join(".").as_bytes()); // fqName = 173
    fragment.field_packed_varints(174, &class_names); // className = 174, packed
    Ok(fragment.canonical().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::semantic::{parse_package_fragment_checked, KotlinType};
    use crate::types::Ty;

    fn constant_property(name: &str) -> PropMeta {
        PropMeta {
            spellings: crate::spelling::DeclaredSpellings::default(),
            visibility: crate::types::Visibility::Public,
            name: name.into(),
            ty: Ty::Int,
            is_var: false,
            type_params: Vec::new(),
            semantic_type_params: Vec::new(),
            type_param_bounds: Vec::new(),
            receiver: None,
            context_params: Vec::new(),
            getter: None,
            setter: None,
            setter_parameter_name: None,
            is_const: true,
            has_constant: true,
            has_backing_field: true,
            modifiers: crate::ir::IrPropertyModifiers::default(),
            setter_visibility: crate::types::Visibility::Public,
            annotations: Default::default(),
            annotation_method: None,
            field_annotations: Default::default(),
            companion: false,
            accessor_annotations: Default::default(),
            field_name: None,
            field_desc: None,
            delegate_method: None,
            decl_order: 1,
        }
    }

    fn file_members() -> KlibFileMembers {
        KlibFileMembers {
            file_name: "lib.kt".to_string(),
            functions: vec![FnMeta::plain(
                "answer",
                vec![("x".into(), Ty::Int)],
                Ty::String,
            )],
            properties: vec![constant_property("LIMIT")],
            constants: vec![Some(crate::ir::IrConst::Int(3))],
            aliases: Vec::new(),
        }
    }

    /// The fragment's trailing fields: `isEmpty` (172) is 0 and `fqName` (173) spells the package.
    fn fragment_tail(package: &str) -> Vec<u8> {
        let mut tail = Pb::new();
        tail.field_varint(172, 0);
        tail.field_bytes(173, package.as_bytes());
        tail.into_bytes()
    }

    #[test]
    fn a_fragment_names_its_package_and_reads_back_through_the_klib_reader() {
        let fragment = package_fragment(&["p", "q"], &file_members(), &[], true);
        assert!(fragment.ends_with(&fragment_tail("p.q")));

        let package = parse_package_fragment_checked(&fragment).expect("a decodable fragment");
        assert_eq!(package.classes.len(), 0);
        assert_eq!(package.functions.len(), 1);
        let function = &package.functions[0];
        assert_eq!(function.name, "answer");
        assert_eq!(function.param_names, ["x"]);
        assert_eq!(function.params, [KotlinType::class("kotlin/Int")]);
        assert_eq!(function.ret, KotlinType::class("kotlin/String"));
        assert_eq!(package.properties.len(), 1);
        let property = &package.properties[0];
        assert_eq!(property.name, "LIMIT");
        assert_eq!(property.constant, Some(crate::libraries::LibConst::Int(3)));
    }

    #[test]
    fn a_root_package_fragment_has_an_empty_name() {
        let fragment = package_fragment(&[], &file_members(), &[], true);
        assert!(fragment.ends_with(&fragment_tail("")));
        let package = parse_package_fragment_checked(&fragment).expect("a decodable fragment");
        assert_eq!(package.functions.len(), 1);
        assert_eq!(package.properties.len(), 1);
    }

    #[test]
    fn package_property_annotation_records_match_the_official_klib_producer() {
        let stamp = |text: &str| {
            crate::metadata::MetadataAnnotations::of(&crate::ir::DeclarationAnnotations::new(vec![
                crate::ir::RetainedAnnotation {
                    retention: crate::types::AnnotationRetention::Binary,
                    annotation: crate::ir::AppliedAnnotation {
                        internal: crate::types::type_name("store/Stamp"),
                        written_order: None,
                        values: vec![(
                            "value".into(),
                            crate::ir::AnnoValue::Const(crate::ir::IrConst::String(text.into())),
                        )],
                    },
                    facts: Default::default(),
                },
            ]))
        };
        let mut answer = constant_property("answer");
        answer.annotations = stamp("property");
        answer.field_annotations = stamp("field");
        let mut label = constant_property("label");
        label.ty = Ty::String;
        label.decl_order = 2;
        label.annotations = stamp("string-property");
        label.field_annotations = stamp("string-field");
        let fragment = package_fragment_with_classifier_applications(
            &["store"],
            &KlibFileMembers {
                file_name: "KlibAnnotations.kt".into(),
                functions: Vec::new(),
                properties: vec![answer, label],
                constants: vec![
                    Some(crate::ir::IrConst::Int(42)),
                    Some(crate::ir::IrConst::String("constant".into())),
                ],
                aliases: Vec::new(),
            },
            &[],
            true,
            ReferenceProfile::of_release(crate::kotlin_version::KotlinVersion::new(2, 4, 21)),
            MetadataTypeLookups::default(),
        )
        .expect("valid Kotlin 2.4 metadata fixture declarations");
        let decoded = crate::metadata::decode::decode_package_fragment(&fragment).unwrap();
        assert_eq!(
            decoded.strings,
            [
                "answer",
                "kotlin",
                "Int",
                "KlibAnnotations.kt",
                "store",
                "Stamp",
                "value",
                "property",
                "field",
                "label",
                "String",
                "string-property",
                "string-field",
                "constant"
            ]
        );
        let mut cursor = crate::metadata::decode::Cursor::new(decoded.package.unwrap(), 0);
        let mut records = Vec::new();
        while !cursor.at_end() {
            let (field, wire) = crate::metadata::decode::field(&mut cursor, "package").unwrap();
            if field == 4 && wire == 2 {
                let (record, _) = cursor.length_delimited("property").unwrap();
                records.push(
                    record
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>(),
                );
            } else {
                cursor.skip(wire, "package field").unwrap();
            }
        }
        let reference =
            include_str!("../../tests/fixtures/package_property_annotations/klib-properties.hex");
        assert_eq!(records, reference.lines().collect::<Vec<_>>());
        let semantic = parse_package_fragment_checked(&fragment).unwrap();
        assert_eq!(
            semantic
                .properties
                .iter()
                .map(|property| property.annotations.clone())
                .collect::<Vec<_>>(),
            vec![vec![crate::types::type_name("store/Stamp")]; 2]
        );
    }

    #[test]
    fn lexical_applications_keep_the_existing_klib_argument_policy() {
        let local = crate::types::type_name("fixture/Local");
        let mut members = file_members();
        members.functions[0].ret = Ty::obj_args_name(local, &[Ty::Int, Ty::String]);
        let lexical = |_| {
            Ok(crate::metadata::ClassifierApplication::LexicalCapture {
                own_arguments: 1,
                captured_arguments: 1,
            })
        };
        let direct = |_| Ok(crate::metadata::ClassifierApplication::Direct);
        let actual = package_fragment_with_classifier_applications(
            &["fixture"],
            &members,
            &[],
            true,
            ReferenceProfile::default(),
            MetadataTypeLookups {
                classifier_applications: &lexical,
                ..MetadataTypeLookups::default()
            },
        )
        .unwrap();
        let expected = package_fragment_with_classifier_applications(
            &["fixture"],
            &members,
            &[],
            true,
            ReferenceProfile::default(),
            MetadataTypeLookups {
                classifier_applications: &direct,
                ..MetadataTypeLookups::default()
            },
        )
        .unwrap();
        assert_eq!(actual, expected);
        let package = parse_package_fragment_checked(&actual).unwrap();
        assert_eq!(
            package.functions[0].ret,
            KotlinType::Class {
                internal: "fixture/Local".into(),
                args: vec![
                    KotlinType::class("kotlin/Int"),
                    KotlinType::class("kotlin/String")
                ],
                nullable: false,
                shape: Default::default(),
            }
        );
    }

    #[test]
    fn an_inner_type_round_trips_its_outer_arguments_through_the_fragment() {
        let outer = crate::types::type_name("fixture/Outer");
        let inner = outer.nested_child("Inner");
        let mut members = file_members();
        members.functions[0].ret = Ty::obj_args_name(inner, &[Ty::Int, Ty::String]);
        let lookup = |classifier| {
            if classifier == inner {
                Ok(crate::metadata::ClassifierApplication::Inner(
                    crate::metadata::InnerClassifier {
                        outer,
                        own_arguments: 1,
                    },
                ))
            } else {
                Ok(crate::metadata::ClassifierApplication::Direct)
            }
        };

        let fragment = package_fragment_with_classifier_applications(
            &["fixture"],
            &members,
            &[],
            true,
            ReferenceProfile::default(),
            MetadataTypeLookups {
                classifier_applications: &lookup,
                ..MetadataTypeLookups::default()
            },
        )
        .expect("valid declared metadata class names");
        let package = parse_package_fragment_checked(&fragment).expect("a decodable fragment");
        assert_eq!(
            package.functions[0].ret,
            KotlinType::Class {
                internal: "fixture/Outer.Inner".to_string(),
                args: vec![
                    KotlinType::class("kotlin/Int"),
                    KotlinType::class("kotlin/String")
                ],
                nullable: false,
                shape: Default::default(),
            }
        );
    }

    #[test]
    fn a_type_alias_reads_back_as_a_semantic_declaration() {
        let upper = Ty::nullable(Ty::obj("kotlin/Any"));
        let mut members = file_members();
        members.aliases.push(TypeAliasMeta {
            name: "Boxed".to_string(),
            formals: vec![crate::metadata::builder::TypeAliasFormalMeta {
                source_name: "T".to_string(),
                semantic_name: "T".to_string(),
            }],
            expansion: Ty::obj_args("fixture/Box", &[Ty::ty_param("T", upper)]),
            visibility: crate::types::Visibility::Public,
            expansion_spelling: Default::default(),
            decl_order: 2,
            nested: false,

            annotations: Default::default(),
        });

        let fragment = package_fragment(&["fixture"], &members, &[], true);
        let package = parse_package_fragment_checked(&fragment).expect("a decodable fragment");
        let [alias] = package.type_aliases.as_slice() else {
            panic!("expected exactly one retained type alias");
        };
        assert_eq!(alias.name, "Boxed");
        assert_eq!(alias.visibility, crate::types::Visibility::Public);
        assert_eq!(
            alias
                .formals
                .iter()
                .map(|formal| formal.name.as_str())
                .collect::<Vec<_>>(),
            ["T"]
        );
        assert_eq!(
            alias.expansion,
            KotlinType::Class {
                internal: "fixture/Box".to_string(),
                args: vec![KotlinType::Param {
                    name: "T".to_string(),
                    id: crate::metadata::semantic::KotlinTypeParameterId(0),
                    nullable: false,
                    type_annotations: Box::default(),
                }],
                nullable: false,
                shape: Default::default(),
            }
        );
    }

    #[test]
    fn an_alpha_renamed_type_alias_formal_is_emitted_under_its_source_name() {
        let upper = Ty::nullable(Ty::obj("kotlin/Any"));
        let semantic = "\0tp:fixture:0";
        let mut members = file_members();
        members.aliases.push(TypeAliasMeta {
            name: "Boxed".to_string(),
            formals: vec![crate::metadata::builder::TypeAliasFormalMeta {
                source_name: "T".to_string(),
                semantic_name: semantic.to_string(),
            }],
            expansion: Ty::obj_args("fixture/Box", &[Ty::ty_param(semantic, upper)]),
            visibility: crate::types::Visibility::Public,
            expansion_spelling: Default::default(),
            decl_order: 2,
            nested: false,

            annotations: Default::default(),
        });

        let fragment = package_fragment(&["fixture"], &members, &[], true);
        let package = parse_package_fragment_checked(&fragment).expect("a decodable fragment");
        let [alias] = package.type_aliases.as_slice() else {
            panic!("expected exactly one retained type alias");
        };
        assert_eq!(alias.formals[0].name, "T");
        assert_eq!(
            alias.expansion,
            KotlinType::Class {
                internal: "fixture/Box".to_string(),
                args: vec![KotlinType::Param {
                    name: "T".to_string(),
                    id: crate::metadata::semantic::KotlinTypeParameterId(0),
                    nullable: false,
                    type_annotations: Box::default(),
                }],
                nullable: false,
                shape: Default::default(),
            }
        );
    }

    #[test]
    fn a_class_is_written_after_the_package_and_reads_back_through_the_klib_reader() {
        use crate::metadata::class_builder::{ClassDeclaration, ClassTail};
        let methods = [crate::metadata::class_builder::FnMeta::plain(
            "sum".to_string(),
            Vec::new(),
            Ty::Int,
        )];
        let tail = ClassTail::default();
        let class_id = crate::metadata::class_id::ResolvedClassId::declared(
            crate::types::type_name("p/q/Point"),
            crate::types::type_name("p/q"),
            &["Point"],
        );
        let point = ClassDeclaration {
            name: crate::types::type_name("p/q/Point"),
            class_id: &class_id,
            ctor_params: &[("x".to_string(), Ty::Int)],
            props: &[],
            methods: &methods,
            enum_entries: &[],
            tail: &tail,
        };
        let point = KlibClass {
            declaration: point,
            constants: &[],
            in_source_file: true,
        };
        let fragment = package_fragment(&["p", "q"], &file_members(), &[point], true);
        let package = parse_package_fragment_checked(&fragment).expect("a decodable fragment");
        assert_eq!(package.functions.len(), 1);
        assert_eq!(
            package
                .classes
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["p/q/Point"]
        );
        let class = &package.classes["p/q/Point"];
        assert_eq!(class.constructors.len(), 1);
        assert_eq!(
            class.constructors[0].params,
            [KotlinType::class("kotlin/Int")]
        );
        assert_eq!(
            class
                .members
                .iter()
                .map(|member| (member.name.as_str(), member.is_property, member.ret.clone()))
                .collect::<Vec<_>>(),
            [("sum", false, KotlinType::class("kotlin/Int"))]
        );
    }
}
