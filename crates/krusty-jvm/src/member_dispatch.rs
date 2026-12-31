//! The class a virtual call names.
//!
//! kotlinc calls an inherited member through the fake override FIR2IR selects in the dispatch
//! receiver's own class (`Leaf.m`, `Leaf.hashCode`, `IntRange.getFirst`). The receiver's class and
//! its supertypes are read through the one classifier model both this module's and the
//! dependencies' classes normalize into, so a module class and a library class take one path.

pub(super) use super::checked_classifiers::{
    CheckedClassifiers as CheckedDispatchClassifiers, MissingClassifier,
};
use krusty::jvm::jvm_class_map::type_names_map_to_same_jvm_internal;
use krusty::types::TypeName;

/// The class and interface-ness a virtual call to a member declared in `declared` names when its
/// dispatch receiver statically has `receiver`. The receiver's class is named when it inherits the
/// member and the call site can name it; the declaration's class otherwise: for a receiver that
/// declares the member itself or is a supertype of the class that does (an enum entry's own member
/// reached through the enum's type), a value class, a package-private base, and an interface
/// receiver reaching a class member (`toString` on an interface stays `Object.toString`).
pub(super) fn call_owner(
    classifiers: &CheckedDispatchClassifiers<'_>,
    declared: TypeName,
    declared_interface: bool,
    receiver: Option<TypeName>,
) -> Result<(TypeName, bool), MissingClassifier> {
    Ok(
        receiver_owner(classifiers, declared, declared_interface, receiver, false)?
            .unwrap_or((declared, declared_interface)),
    )
}

/// Checked dispatch and physical value evidence for one JVM receiver.
#[derive(Clone, Copy, Default)]
pub(super) struct VirtualReceiver {
    pub(super) dispatch: Option<TypeName>,
    pub(super) value_type: Option<krusty::types::Ty>,
    pub(super) annotation_construction: Option<TypeName>,
    pub(super) semantic_role: Option<krusty::types::SemanticCallRole>,
    /// The selected callable's semantic declaration owner, when the provider recorded one.
    pub(super) declaration_owner: Option<krusty::types::SemanticCallableOwner>,
}

/// The class a virtual call names when the receiver's full static type is known.
///
/// An array has no `kotlin/Array` or `kotlin/CharArray` class file. A member it inherits from
/// `Any` is called, as kotlinc calls it, through the array classifier's fake override, whose class
/// is the erased JVM array type: `[C` for `CharArray`, and `[Ljava/lang/Object;` for every
/// `Array<T>`. The array's own `clone()` is realized where its provider declares it
/// (`Object.clone`, kotlinc's `Clone` intrinsic). Naming the Kotlin classifier makes the runtime
/// look up a class that does not exist.
/// A fresh annotation construction retains its interface at an Any-method consumption boundary;
/// declared annotation parameters and ordinary interface receivers keep class-owned invocation.
pub(super) fn virtual_owner(
    classifiers: &CheckedDispatchClassifiers<'_>,
    declared: TypeName,
    declared_interface: bool,
    receiver: VirtualReceiver,
) -> Result<(TypeName, bool), MissingClassifier> {
    let array_class = receiver
        .value_type
        .and_then(|ty| ty.non_null().obj_internal())
        .filter(|&array| {
            krusty::types::Ty::obj_name(array).is_array()
                && !is_value_class(classifiers, array)
                && receiver.declaration_owner
                    != Some(krusty::types::SemanticCallableOwner::Classifier(array))
        })
        .and_then(krusty::jvm::names::array_class_descriptor);
    if let Some(internal) = array_class {
        return Ok((krusty::types::type_name(&internal), false));
    }
    let annotation_object_method = matches!(
        receiver.semantic_role,
        Some(
            krusty::types::SemanticCallRole::KotlinAnyToString
                | krusty::types::SemanticCallRole::KotlinAnyHashCode
                | krusty::types::SemanticCallRole::KotlinAnyEquals
        )
    ) && receiver.annotation_construction.is_some()
        && receiver.annotation_construction == receiver.dispatch;
    Ok(receiver_owner(
        classifiers,
        declared,
        declared_interface,
        receiver.dispatch,
        annotation_object_method,
    )?
    .unwrap_or((declared, declared_interface)))
}

/// Whether `classifier` is declared a value class. An unsigned array is one over a primitive
/// array: it has its own class file, and its members are that class's `-impl` statics rather than
/// operations of the JVM array type that carries it.
pub(super) fn is_value_class(
    classifiers: &CheckedDispatchClassifiers<'_>,
    classifier: TypeName,
) -> bool {
    classifiers
        .classifier(classifier)
        .is_some_and(|class| class.value_class)
}

fn receiver_owner(
    classifiers: &CheckedDispatchClassifiers<'_>,
    declared: TypeName,
    declared_interface: bool,
    receiver: Option<TypeName>,
    annotation_object_method: bool,
) -> Result<Option<(TypeName, bool)>, MissingClassifier> {
    let Some(receiver) = receiver else {
        return Ok(None);
    };
    if type_names_map_to_same_jvm_internal(receiver, declared) {
        return Ok(None);
    }
    // `kotlin/Array` and `kotlin/IntArray` are classifiers, not class files. A caller that only
    // has that name keeps the declaration; [`virtual_owner`] names the JVM array type when the
    // element is known.
    if krusty::types::Ty::obj_name(receiver).is_array() {
        return Ok(None);
    }
    let class = classifiers
        .classifier(receiver)
        .ok_or(MissingClassifier(receiver))?;
    let interface = class.interface;
    if !class.nameable
        || class.value_class
        || (!declared_interface && interface && !annotation_object_method)
    {
        return Ok(None);
    }
    Ok(inherits(classifiers, receiver, declared)?.then_some((receiver, interface)))
}

/// Supertype DFS preorder for JVM fake-override selection: self first, then explicit non-`Any`/
/// `Object` superclass chains before direct interfaces in declaration order, and `Object`/`Any` last.
pub(super) fn supertype_preorder(
    classifiers: &CheckedDispatchClassifiers<'_>,
    root: TypeName,
) -> Result<Vec<TypeName>, MissingClassifier> {
    dfs_supertype_preorder(classifiers, root, true)
}

/// Supertype DFS preorder following exact source declaration order without moving a superclass
/// chain ahead of preceding interfaces, matching `kotlinc`'s `BridgeLowering` traversal.
pub(super) fn declaration_supertype_preorder(
    classifiers: &CheckedDispatchClassifiers<'_>,
    root: TypeName,
) -> Result<Vec<TypeName>, MissingClassifier> {
    dfs_supertype_preorder(classifiers, root, false)
}

fn dfs_supertype_preorder(
    classifiers: &CheckedDispatchClassifiers<'_>,
    root: TypeName,
    superclass_first: bool,
) -> Result<Vec<TypeName>, MissingClassifier> {
    if root.starts_with("[") || krusty::types::Ty::obj_name(root).is_array() {
        return Ok(Vec::new());
    }
    let mut visited = Vec::new();
    let mut pending = vec![root];
    while let Some(current) = pending.pop() {
        if visited
            .iter()
            .any(|&seen| type_names_map_to_same_jvm_internal(seen, current))
        {
            continue;
        }
        let fact = match lookup_classifier(classifiers, current) {
            Ok((fact, _)) => Some(fact),
            Err(_) if krusty::jvm::jvm_class_map::is_jvm_erased_top(current) => None,
            Err(missing) => return Err(missing),
        };
        visited.push(current);
        let Some(fact) = fact else {
            continue;
        };
        if !superclass_first {
            pending.extend(fact.supertypes.iter().copied().rev());
            continue;
        }
        let mut superclasses = Vec::new();
        let mut interfaces = Vec::new();
        let mut tops = Vec::new();
        for &supertype in &fact.supertypes {
            if krusty::jvm::jvm_class_map::is_jvm_erased_top(supertype) {
                tops.push(supertype);
                continue;
            }
            let (super_fact, _) = lookup_classifier(classifiers, supertype)?;
            if super_fact.interface {
                interfaces.push(supertype);
            } else {
                superclasses.push(supertype);
            }
        }
        pending.extend(tops.into_iter().rev());
        pending.extend(interfaces.into_iter().rev());
        pending.extend(superclasses.into_iter().rev());
    }
    Ok(visited)
}

fn lookup_classifier(
    classifiers: &CheckedDispatchClassifiers<'_>,
    current: TypeName,
) -> Result<(super::checked_classifiers::ClassifierFact, Option<TypeName>), MissingClassifier> {
    if let Some(fact) = classifiers.classifier(current) {
        return Ok((fact, None));
    }
    // A mapped Kotlin builtin's JVM class (`java/util/Collection`) can be absent from a JDK-free
    // classpath: its checked facts live under the Kotlin metadata name, and the twins' supertypes
    // correspond modulo the same mapping, so they stand in for the walk.
    if let Some(twin) = krusty::jvm::jvm_class_map::jvm_to_kotlin_builtin_metadata_name(current) {
        if let Some(fact) = classifiers.classifier(twin) {
            return Ok((fact, Some(twin)));
        }
    }
    Err(MissingClassifier(current))
}

/// Whether `class` has `ancestor` among its transitive supertypes, a mapped Kotlin builtin
/// standing for the JVM class it maps to (`kotlin/Any` for `java/lang/Object`).
pub(super) fn inherits(
    classifiers: &CheckedDispatchClassifiers<'_>,
    class: TypeName,
    ancestor: TypeName,
) -> Result<bool, MissingClassifier> {
    let mut pending = vec![class];
    let mut seen = krusty::fx_hash::HashSet::default();
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        let (fact, twin) = match lookup_classifier(classifiers, current) {
            Ok(found) => found,
            Err(_) if krusty::jvm::jvm_class_map::is_jvm_erased_top(current) => continue,
            Err(missing) => return Err(missing),
        };
        if let Some(twin) = twin {
            if !seen.insert(twin) {
                continue;
            }
        }
        if fact
            .supertypes
            .iter()
            .any(|&supertype| type_names_map_to_same_jvm_internal(supertype, ancestor))
        {
            return Ok(true);
        }
        pending.extend(fact.supertypes.iter().copied());
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::backend::{BackendClassifierFact, BackendClassifierSource};
    use krusty::fx_hash::HashMap;
    use krusty::libraries::ClassifierAccess;
    use std::sync::Arc;

    #[derive(Default)]
    struct Facts(HashMap<TypeName, Arc<BackendClassifierFact>>);

    impl BackendClassifierSource for Facts {
        fn classifier(&self, classifier: TypeName) -> Option<Arc<BackendClassifierFact>> {
            self.0.get(&classifier).cloned()
        }
    }

    fn class(supertypes: &[TypeName]) -> Arc<BackendClassifierFact> {
        Arc::new(BackendClassifierFact {
            klib_identity: None,
            runtime_exception: None,
            declaration_name: None,
            access: ClassifierAccess::Public,
            is_kotlin: true,
            mapped_builtin: false,
            source: true,
            outer_instance: None,
            kind: krusty::libraries::TypeKind::Class,
            is_abstract: false,
            is_extensible: true,
            supertypes: supertypes.into(),
            annotations: Box::new([]),
            own_type_parameter_count: 0,
            type_param_variances: Box::new([]),
            own_type_parameter_names: Box::default(),
            own_type_parameter_keys: Box::default(),
            supertype_templates: Box::default(),
            value_underlying: None,
            value_declaration: None,
            role: None,
            companion: None,
            enum_entries_accessor: None,
            creator_field_type: None,
            annotation_constructor: None,
        })
    }

    #[test]
    fn fresh_annotations_keep_interface_dispatch_while_declared_slots_keep_object() {
        use krusty::types::SemanticCallRole;

        let declared = krusty::types::type_name("java/lang/Object");
        let annotation = krusty::types::type_name("review/AnnotationContract");
        let interface = krusty::types::type_name("review/OrdinaryContract");
        let mut facts = Facts::default();
        for (owner, kind) in [
            (annotation, krusty::libraries::TypeKind::Annotation),
            (interface, krusty::libraries::TypeKind::Interface),
        ] {
            let mut fact = (*class(&[declared])).clone();
            fact.kind = kind;
            facts.0.insert(owner, Arc::new(fact));
        }
        let ir = krusty::ir::IrFile::default();
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);
        for role in [
            SemanticCallRole::KotlinAnyToString,
            SemanticCallRole::KotlinAnyHashCode,
            SemanticCallRole::KotlinAnyEquals,
        ] {
            for construction in [Some(annotation), None] {
                assert_eq!(
                    virtual_owner(
                        &classifiers,
                        declared,
                        false,
                        VirtualReceiver {
                            dispatch: Some(annotation),
                            value_type: Some(krusty::types::Ty::obj_name(annotation)),
                            annotation_construction: construction,
                            semantic_role: Some(role),
                            declaration_owner: None,
                        },
                    ),
                    Ok(if construction.is_some() {
                        (annotation, true)
                    } else {
                        (declared, false)
                    }),
                );
            }
            assert_eq!(
                virtual_owner(
                    &classifiers,
                    declared,
                    false,
                    VirtualReceiver {
                        dispatch: Some(interface),
                        value_type: Some(krusty::types::Ty::obj_name(interface)),
                        semantic_role: Some(role),
                        ..VirtualReceiver::default()
                    },
                ),
                Ok((declared, false)),
            );
        }
        assert_eq!(
            virtual_owner(
                &classifiers,
                declared,
                false,
                VirtualReceiver {
                    dispatch: Some(annotation),
                    value_type: Some(krusty::types::Ty::obj_name(annotation)),
                    annotation_construction: Some(annotation),
                    ..VirtualReceiver::default()
                },
            ),
            Ok((declared, false)),
        );
    }

    #[test]
    fn missing_receiver_and_intermediate_facts_fail_closed() {
        let declared = krusty::types::type_name("review/OwnedBase");
        let receiver = krusty::types::type_name("review/OwnedLeaf");
        let ir = krusty::ir::IrFile::default();
        let empty = Facts::default();
        let classifiers = CheckedDispatchClassifiers::new(&ir, &empty);
        assert_eq!(
            call_owner(&classifiers, declared, false, Some(receiver)),
            Err(MissingClassifier(receiver))
        );

        let intermediate = krusty::types::type_name("review/OwnedMiddle");
        let mut facts = Facts::default();
        facts.0.insert(receiver, class(&[intermediate]));
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);
        assert_eq!(
            call_owner(&classifiers, declared, false, Some(receiver)),
            Err(MissingClassifier(intermediate))
        );
    }

    #[test]
    fn inherits_uses_kotlin_metadata_twin_when_jvm_builtin_facts_are_absent() {
        let receiver = krusty::types::type_name("review/UserCollection");
        let jvm_collection = krusty::types::type_name("java/util/Collection");
        let kotlin_collection = krusty::types::type_name("kotlin/collections/Collection");
        let kotlin_iterable = krusty::types::type_name("kotlin/collections/Iterable");
        let kotlin_any = krusty::types::type_name("kotlin/Any");

        let mut facts = Facts::default();
        facts.0.insert(receiver, class(&[jvm_collection]));
        facts.0.insert(kotlin_collection, class(&[kotlin_iterable]));
        facts.0.insert(kotlin_iterable, class(&[]));
        let ir = krusty::ir::IrFile::default();
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);

        assert_eq!(inherits(&classifiers, receiver, jvm_collection), Ok(true));
        assert_eq!(inherits(&classifiers, receiver, kotlin_any), Ok(false));
    }

    #[test]
    fn inherits_still_fails_closed_without_jvm_class_or_twin_facts() {
        let receiver = krusty::types::type_name("review/UserCollection");
        let jvm_collection = krusty::types::type_name("java/util/Collection");

        let mut facts = Facts::default();
        facts.0.insert(receiver, class(&[jvm_collection]));
        let ir = krusty::ir::IrFile::default();
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);

        assert_eq!(
            inherits(
                &classifiers,
                receiver,
                krusty::types::type_name("java/util/List")
            ),
            Err(MissingClassifier(jvm_collection))
        );
    }

    #[test]
    fn intentional_keep_declaration_cases_need_no_classifier_fact() {
        let declared = krusty::types::type_name("review/OwnedBase");
        let ir = krusty::ir::IrFile::default();
        let facts = Facts::default();
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);
        assert_eq!(
            call_owner(&classifiers, declared, false, None),
            Ok((declared, false))
        );
        assert_eq!(
            call_owner(&classifiers, declared, false, Some(declared)),
            Ok((declared, false))
        );
        assert_eq!(
            call_owner(
                &classifiers,
                declared,
                false,
                Some(krusty::types::type_name("kotlin/Array")),
            ),
            Ok((declared, false))
        );
    }

    #[test]
    fn file_local_anonymous_and_generated_classifiers_form_one_checked_hierarchy() {
        let declared = krusty::types::type_name("review/RootInterface");
        let inherited = krusty::types::type_name("review/InheritedInterface");
        let local_interface = krusty::types::type_name("review/box$LocalInterface");
        let anonymous = krusty::types::type_name("review/box$1");
        let generated = krusty::types::type_name("review/box$generated");

        let mut facts = Facts::default();
        let mut root = (*class(&[])).clone();
        root.kind = krusty::libraries::TypeKind::Interface;
        facts.0.insert(declared, Arc::new(root));
        let mut inherited_fact = (*class(&[declared])).clone();
        inherited_fact.kind = krusty::libraries::TypeKind::Interface;
        facts.0.insert(inherited, Arc::new(inherited_fact));

        let mut ir = krusty::ir::IrFile::default();
        let mut interface = krusty::ir::IrClass::synthetic(local_interface);
        interface.is_source_declared = true;
        interface.is_local_class = true;
        interface.is_interface = true;
        interface.interfaces = vec![inherited].into();
        ir.add_class(interface);

        let mut object = krusty::ir::IrClass::synthetic(anonymous);
        object.is_source_declared = true;
        object.is_anonymous_object = true;
        object.interfaces = vec![local_interface].into();
        ir.add_class(object);

        let mut adapter = krusty::ir::IrClass::synthetic(generated);
        adapter.superclass = anonymous;
        ir.add_class(adapter);

        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);
        assert_eq!(
            call_owner(&classifiers, declared, true, Some(anonymous)),
            Ok((anonymous, false))
        );
        assert_eq!(
            call_owner(&classifiers, declared, true, Some(generated)),
            Ok((generated, false))
        );
    }

    #[test]
    fn supertype_preorder_puts_superclass_before_interfaces_and_dfs_before_siblings() {
        fn iface(supertypes: &[TypeName]) -> Arc<BackendClassifierFact> {
            let mut fact = (*class(supertypes)).clone();
            fact.kind = krusty::libraries::TypeKind::Interface;
            Arc::new(fact)
        }

        let object = krusty::types::type_name("java/lang/Object");
        let i = krusty::types::type_name("review/I");
        let b = krusty::types::type_name("review/B");
        let c1 = krusty::types::type_name("review/C1");

        let a = krusty::types::type_name("review/A");
        let b2 = krusty::types::type_name("review/B2");
        let x = krusty::types::type_name("review/X");
        let y = krusty::types::type_name("review/Y");
        let e = krusty::types::type_name("review/E");

        let foo = krusty::types::type_name("review/Foo");
        let foo2 = krusty::types::type_name("review/Foo2");
        let foo3 = krusty::types::type_name("review/Foo3");
        let base = krusty::types::type_name("review/Base");

        let mut facts = Facts::default();
        facts.0.insert(i, iface(&[]));
        facts.0.insert(b, class(&[i, object]));
        facts.0.insert(c1, class(&[i, b]));

        facts.0.insert(a, iface(&[]));
        facts.0.insert(x, iface(&[a]));
        facts.0.insert(y, iface(&[x]));
        facts.0.insert(b2, iface(&[a]));
        facts.0.insert(e, iface(&[y, b2]));

        facts.0.insert(foo, iface(&[]));
        facts.0.insert(foo2, iface(&[foo]));
        facts.0.insert(foo3, iface(&[foo, foo2]));
        facts.0.insert(base, class(&[foo3, object]));

        let ir = krusty::ir::IrFile::default();
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);

        assert_eq!(
            supertype_preorder(&classifiers, c1),
            Ok(vec![c1, b, i, object])
        );
        assert_eq!(
            supertype_preorder(&classifiers, e),
            Ok(vec![e, y, x, a, b2])
        );
        assert_eq!(
            supertype_preorder(&classifiers, base),
            Ok(vec![base, foo3, foo, foo2, object])
        );
        assert_eq!(
            supertype_preorder(&classifiers, krusty::types::type_name("[C")),
            Ok(Vec::new())
        );
        assert_eq!(
            supertype_preorder(
                &classifiers,
                krusty::types::type_name("[Ljava/lang/Object;")
            ),
            Ok(Vec::new())
        );
    }

    #[test]
    fn declaration_supertype_preorder_follows_source_supertype_declaration_order() {
        fn iface(supertypes: &[TypeName]) -> Arc<BackendClassifierFact> {
            let mut fact = (*class(supertypes)).clone();
            fact.kind = krusty::libraries::TypeKind::Interface;
            Arc::new(fact)
        }

        let object = krusty::types::type_name("java/lang/Object");

        // J1 : IAny, D() where D : A() -> declaration DFS visits IAny before D, A;
        // whereas virtual fake-override selection visits D, A before IAny.
        let a = krusty::types::type_name("review/A");
        let b = krusty::types::type_name("review/B");
        let c = krusty::types::type_name("review/C");
        let d = krusty::types::type_name("review/D");
        let e = krusty::types::type_name("review/E");
        let f = krusty::types::type_name("review/F");
        let g = krusty::types::type_name("review/G");
        let h = krusty::types::type_name("review/H");
        let i = krusty::types::type_name("review/I");
        let j = krusty::types::type_name("review/J");
        let i_any = krusty::types::type_name("review/IAny");
        let j1 = krusty::types::type_name("review/J1");

        // Diamond: IB : IA; C1 : IB, IA vs C2 : IA, IB
        let ia = krusty::types::type_name("review/IA");
        let ib = krusty::types::type_name("review/IB");
        let c1 = krusty::types::type_name("review/C1");
        let c2 = krusty::types::type_name("review/C2");

        let mut facts = Facts::default();
        facts.0.insert(i_any, iface(&[]));
        facts.0.insert(a, class(&[object]));
        facts.0.insert(b, iface(&[]));
        facts.0.insert(c, iface(&[]));
        facts.0.insert(d, class(&[a, b, c]));
        facts.0.insert(e, iface(&[]));
        facts.0.insert(f, iface(&[]));
        facts.0.insert(g, class(&[d, e, f]));
        facts.0.insert(h, iface(&[]));
        facts.0.insert(i, iface(&[]));
        facts.0.insert(j, class(&[g, h, i]));
        facts.0.insert(j1, class(&[i_any, d]));

        facts.0.insert(ia, iface(&[]));
        facts.0.insert(ib, iface(&[ia]));
        facts.0.insert(c1, class(&[ib, ia]));
        facts.0.insert(c2, class(&[ia, ib]));

        let ir = krusty::ir::IrFile::default();
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);

        assert_eq!(
            declaration_supertype_preorder(&classifiers, j1),
            Ok(vec![j1, i_any, d, a, object, b, c])
        );
        assert_eq!(
            supertype_preorder(&classifiers, j1),
            Ok(vec![j1, d, a, object, b, c, i_any])
        );

        let deep_order = declaration_supertype_preorder(&classifiers, j).unwrap();
        let pos = |ty| deep_order.iter().position(|&entry| entry == ty).unwrap();
        assert!(pos(a) < pos(b));
        assert!(pos(a) < pos(c));
        assert!(pos(a) < pos(e));
        assert!(pos(a) < pos(f));

        let c1_order = declaration_supertype_preorder(&classifiers, c1).unwrap();
        assert_eq!(c1_order, vec![c1, ib, ia]);
        let c2_order = declaration_supertype_preorder(&classifiers, c2).unwrap();
        assert_eq!(c2_order, vec![c2, ia, ib]);

        // Local IrClass whose `supertypes` stores `[superclass, interfaces...]` while
        // `interfaces_before_superclass` records where `superclass` was written.
        let la = krusty::types::type_name("review/LA");
        let ld = krusty::types::type_name("review/LD");
        let local_name = krusty::types::type_name("review/MainKt$box$Local1");
        facts.0.insert(la, iface(&[]));
        facts.0.insert(ld, class(&[object]));
        let mut local_ir = krusty::ir::IrFile::default();
        let mut local_class = krusty::ir::IrClass::synthetic(local_name);
        local_class.is_source_declared = true;
        local_class.is_local_class = true;
        local_class.superclass = ld;
        local_class.supertypes = vec![
            krusty::types::Ty::obj_name(ld),
            krusty::types::Ty::obj_name(la),
        ];
        local_class.interfaces = vec![la].into();
        local_class.interfaces_before_superclass = 1;
        local_ir.add_class(local_class);
        let local_classifiers = CheckedDispatchClassifiers::new(&local_ir, &facts);
        assert_eq!(
            declaration_supertype_preorder(&local_classifiers, local_name),
            Ok(vec![local_name, la, ld, object])
        );
        assert_eq!(
            supertype_preorder(&local_classifiers, local_name),
            Ok(vec![local_name, ld, object, la])
        );
    }
}
