use super::{anonymous_names, enum_entry_bodies, names};
use crate::ir::{
    IrClass, IrClassDeclarationContext as Context, IrFile, IrLocalClassNameProvenance,
    IrLocalClassOwner, IrModuleSource,
};
use crate::metadata::type_encoder::StringTable;
use crate::types::{type_name, ClassifierDeclarationName, Ty, TypeName};

fn member(ir: &mut IrFile, owner: TypeName, name: &str) -> TypeName {
    let classifier = owner.nested_child(name);
    let mut class = IrClass::synthetic(classifier);
    class.declaration_context = Some(Context::Member);
    let owner_id = ir.class_id_by_name(owner).expect("declaring class");
    let owner_class = &ir.classes[owner_id as usize];
    if owner_class.is_local_class || owner_class.is_anonymous_object || owner_class.is_enum_entry {
        class.is_local_class = true;
        let class_id = ir.add_class(class);
        // Local/anonymous owners have no nonlocal declaration-name record in source headers.
        ir.local_class_name_provenance.insert(
            class_id,
            IrLocalClassNameProvenance {
                source: crate::ir::IrLocalClassNameRoot::Source(IrModuleSource {
                    source: crate::fir::SourceFileId::from_raw(0),
                    package: type_name("sample"),
                }),
                lexical_owner: Some(IrLocalClassOwner::Class(owner_id)),
                segments: vec![name.to_owned()].into_boxed_slice(),
                ordinal: None,
                parents: Box::new([]),
            },
        );
        return classifier;
    }
    class.declaration_name = Some(ClassifierDeclarationName::Nested {
        owner,
        name: name.into(),
    });
    ir.add_class(class);
    classifier
}

fn entry(ir: &mut IrFile, name: &str) -> TypeName {
    let owner = type_name("sample/Choice");
    ir.add_class(IrClass::synthetic(owner));
    let classifier = member(ir, owner, name);
    let id = ir.class_id_by_name(classifier).expect("entry class");
    ir.classes[id as usize].is_enum_entry = true;
    classifier
}

fn initializer_object(ir: &mut IrFile, owner: TypeName, property: &str) -> TypeName {
    let classifier = owner.nested_child(property).nested_child("1");
    let mut class = IrClass::synthetic(classifier);
    class.is_anonymous_object = true;
    class.declaration_context = Some(Context::ClassInitializer { owner });
    ir.add_class(class);
    classifier
}

fn encoded_id(ir: &IrFile, classifier: TypeName) -> String {
    let known_inner = |_| Ok(crate::metadata::ClassifierApplication::Direct);
    let mut strings = StringTable::with_local_classifiers(
        &names(ir),
        &enum_entry_bodies(ir),
        &anonymous_names(ir),
        None,
        &known_inner,
    );
    let index = strings.class_id(classifier);
    strings.into_strings().remove(index as usize)
}

#[test]
fn initializer_objects_keep_the_entry_namespace_across_generated_segments() {
    let mut ir = IrFile::default();
    let entry = entry(&mut ir, "ENTRY");
    let object = initializer_object(&mut ir, entry, "storage");
    let inner = member(&mut ir, object, "Inner");
    assert_eq!(encoded_id(&ir, entry), "sample/Choice.ENTRY");
    assert_eq!(
        encoded_id(&ir, inner),
        "sample/Choice.ENTRY.storage.1.Inner"
    );
    let nested_object = initializer_object(&mut ir, inner, "nestedStorage");
    let deep = member(&mut ir, nested_object, "Deep");
    assert_eq!(
        encoded_id(&ir, deep),
        "sample/Choice.ENTRY.storage.1.Inner.nestedStorage.1.Deep"
    );
}

#[test]
fn local_nested_dollar_encodes_as_dot_while_non_local_owner_keeps_dollar() {
    let mut ir = IrFile::default();
    let entry = entry(&mut ir, "ENTRY$part");
    let object = initializer_object(&mut ir, entry, "storage$value");
    let inner = member(&mut ir, object, "Inner$part");
    assert_eq!(
        encoded_id(&ir, inner),
        "sample/Choice.ENTRY.part.storage.value.1.Inner.part"
    );

    let top = crate::types::type_name_child(type_name("sample"), "Host$Top");
    ir.add_class(IrClass::synthetic(top));
    let top_entry = member(&mut ir, top, "ENTRY$part");
    let top_entry_id = ir.class_id_by_name(top_entry).expect("entry class");
    ir.classes[top_entry_id as usize].is_enum_entry = true;
    let top_inner = member(&mut ir, top_entry, "Inner$part");
    assert_eq!(
        encoded_id(&ir, top_inner),
        "sample/Host$Top.ENTRY.part.Inner.part"
    );
}

#[test]
fn a_method_local_class_starts_a_raw_id_even_inside_an_entry() {
    let mut ir = IrFile::default();
    let entry = entry(&mut ir, "ENTRY");
    let local = entry.nested_child("make").nested_child("Local");
    let mut class = IrClass::synthetic(local);
    class.is_local_class = true;
    class.declaration_context = Some(Context::Executable);
    ir.add_class(class);
    let inner = member(&mut ir, local, "Inner");
    assert_eq!(
        encoded_id(&ir, inner),
        "sample/Choice$ENTRY$make$Local.Inner"
    );
    let object = initializer_object(&mut ir, local, "storage");
    let object_inner = member(&mut ir, object, "Nested");
    assert_eq!(
        encoded_id(&ir, object_inner),
        "sample/Choice$ENTRY$make$Local$storage$1.Nested"
    );
}

#[test]
fn an_ordinary_initializer_keeps_its_existing_raw_local_id() {
    let mut ir = IrFile::default();
    let owner = type_name("sample/Holder");
    ir.add_class(IrClass::synthetic(owner));
    let object = initializer_object(&mut ir, owner, "storage");
    let inner = member(&mut ir, object, "Inner");
    assert_eq!(encoded_id(&ir, object), "sample/Holder$storage$1");
    assert_eq!(encoded_id(&ir, inner), "sample/Holder$storage$1.Inner");
}

#[test]
fn anonymous_references_and_declarations_share_the_raw_id_in_either_order() {
    use crate::metadata::class_id::{ClassIdError, ResolvedClassId};

    let mut ir = IrFile::default();
    let entry = entry(&mut ir, "ENTRY");
    let object = initializer_object(&mut ir, entry, "storage");
    let inner = member(&mut ir, object, "Inner");
    let anonymous = ResolvedClassId::anonymous(object);
    let known_inner = |_| Ok(crate::metadata::ClassifierApplication::Direct);
    for reference_first in [true, false] {
        let mut strings = StringTable::with_local_classifiers(
            &names(&ir),
            &enum_entry_bodies(&ir),
            &anonymous_names(&ir),
            None,
            &known_inner,
        );
        let first = if reference_first {
            strings.class_id(object)
        } else {
            strings.declaration_class_id(&anonymous).unwrap()
        };
        assert_eq!(strings.class_id(object), first);
        assert_eq!(strings.declaration_class_id(&anonymous), Ok(first));
        assert_eq!(strings.class_id(inner), 1);
        assert_eq!(strings.class_id(entry), 2);
        assert_eq!(
            strings.into_strings(),
            [
                "sample/Choice$ENTRY$storage$1",
                "sample/Choice.ENTRY.storage.1.Inner",
                "sample/Choice.ENTRY",
            ]
        );
    }
    let mut klib = StringTable::klib(&known_inner);
    assert_eq!(
        klib.declaration_class_id(&anonymous),
        Err(ClassIdError::LocalInKlib(object))
    );
}

#[test]
fn anonymous_provenance_does_not_classify_named_or_enum_entry_declarations() {
    let mut ir = IrFile::default();
    let entry = entry(&mut ir, "ENTRY");
    // Enum-entry bodies are anonymous IR classes with their own declaration namespace.
    let entry_id = ir.class_id_by_name(entry).unwrap();
    ir.classes[entry_id as usize].is_anonymous_object = true;
    let named = member(&mut ir, entry, "storage");
    let generated_looking_name = member(&mut ir, named, "1");
    let object = initializer_object(&mut ir, entry, "other");
    assert_eq!(anonymous_names(&ir), [object].into_iter().collect());
    assert_eq!(encoded_id(&ir, entry), "sample/Choice.ENTRY");
    assert_eq!(
        encoded_id(&ir, generated_looking_name),
        "sample/Choice.ENTRY.storage.1"
    );
    assert_eq!(encoded_id(&ir, object), "sample/Choice$ENTRY$other$1");
}

#[test]
fn nested_serializer_of_local_class_encodes_dollar_as_dot() {
    let mut ir = IrFile::default();
    let local = type_name("sample/MainKt$foo$Local");
    let mut class = IrClass::synthetic(local);
    class.is_local_class = true;
    ir.add_class(class);
    let serializer = member(&mut ir, local, "$serializer");
    assert_eq!(
        encoded_id(&ir, serializer),
        "sample/MainKt$foo$Local..serializer"
    );
}

#[test]
fn continuation_under_callable_reference_or_lambda_inherits_local_status() {
    let mut ir = IrFile::default();
    let facade = type_name("sample/MainKt");
    ir.add_class(IrClass::synthetic(facade));

    let ref_name = type_name("sample/MainKt$box$1$1");
    let mut ref_class = IrClass::synthetic(ref_name);
    ref_class.func_ref = Some(crate::ir::FuncRef {
        adapted: false,
        fun_interface_constructor: false,
        bound: false,
        bound_contexts: 0,
        field_capture_count: 0,
        capture_fields: Vec::new(),
        capture_parameters: Vec::new(),
        arity: 1,
        is_suspend: true,
        declaration_suspend: true,
        module_target: None,
        local_target: None,
        owner_class: None,
        fn_name: "ok".into(),
        flags: 0,
        dispatch: crate::ir::FrDispatch::Static,
        call_owner: None,
        call_name: "ok".into(),
        reflection_name: None,
        reflection_receiver_parameter: false,
        reflection_target_ret_ty: None,
        reflection_target_param_tys: None,
        call_interface: false,
        param_tys: vec![Ty::Unit],
        ret_ty: Ty::String,
        target_param_tys: Vec::new(),
        target_ret_ty: Ty::String,
        unbox_params: Vec::new(),
        unbox_param_nullable: Vec::new(),
        box_ret: None,
        staticbound_recv_unbox: None,
        bound_context_unbox: Vec::new(),
        invoke: None,
        function_type: Ty::String,
        reflection_signature: None,
        reflected: crate::ir::ReflectedCallable::Source,
        reflected_function: None,
        invoke_renamed: false,
    });
    ir.add_class(ref_class);

    let cont = IrClass::synthetic(type_name("sample/MainKt$box$1$1$invoke$1"));
    let cont_id = ir.add_class(cont);

    assert!(super::is_local(&ir, &ir.classes[cont_id as usize]));
    assert!(names(&ir).contains(&type_name("sample/MainKt$box$1$1$invoke$1")));
}
